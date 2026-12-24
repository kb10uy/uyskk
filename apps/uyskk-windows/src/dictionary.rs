mod server;

pub(crate) use server::ensure_running as ensure_server_running;

use std::{
    io::{self, ErrorKind},
    sync::{Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

use uyskk_core::{Candidate, Dictionary, DictionaryError, LookupKey};
use uyskk_protocol::{
    FrontendSettings, Request, Response,
    pipe::{self, Client},
};

const FOCUS_TIMEOUT: Duration = Duration::from_millis(50);
const CONNECT_TIMEOUT: Duration = Duration::from_millis(200);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(1);

#[derive(Default)]
struct Link {
    client: Option<Client>,
    settings: Option<FrontendSettings>,
    last_focus: Option<Instant>,
}

pub struct ServerDictionary {
    name: Result<String, DictionaryError>,
    link: Mutex<Link>,
}

impl ServerDictionary {
    pub fn new() -> Self {
        Self::named(pipe::default_name())
    }

    fn named(name: io::Result<String>) -> Self {
        Self {
            name: name.map_err(failure),
            link: Mutex::default(),
        }
    }

    pub fn refresh_on_focus(&self) {
        let mut link = self.link();
        if link.last_focus.is_some_and(|at| at.elapsed() < FOCUS_TIMEOUT) {
            return;
        }
        link.last_focus = Some(Instant::now());
        drop(link);
        let _ = self.refresh_with_timeout(FOCUS_TIMEOUT);
    }

    pub fn refresh(&self) -> Result<(), DictionaryError> {
        self.refresh_with_timeout(REQUEST_TIMEOUT)
    }

    fn refresh_with_timeout(&self, timeout: Duration) -> Result<(), DictionaryError> {
        let deadline = Instant::now() + timeout;
        let name = self.name.as_ref().map_err(Clone::clone)?;
        let mut link = self.link();
        if let Some(existing) = &mut link.client {
            match existing.request(&Request::Settings, timeout) {
                Ok(Response::Settings(settings)) => {
                    link.settings = Some(settings);
                    return Ok(());
                }
                Ok(Response::Error(message)) => return Err(DictionaryError::new(message)),
                Ok(_) => {
                    link.client = None;
                    return Err(DictionaryError::new("dictionary server: unexpected response"));
                }
                Err(error) => {
                    link.client = None;
                    if error.kind() == ErrorKind::TimedOut {
                        return Err(failure(error));
                    }
                }
            }
        }
        client(name, &mut link, deadline).map(|_| ()).map_err(failure)
    }

    pub fn reload(&self) -> Result<(), DictionaryError> {
        self.change(Request::Reload)?;
        self.refresh()
    }

    pub fn update(&self) -> Result<(), DictionaryError> {
        self.change(Request::Update)
    }

    pub fn take_settings(&self) -> Option<FrontendSettings> {
        self.link().settings.take()
    }

    fn link(&self) -> MutexGuard<'_, Link> {
        self.link.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Default for ServerDictionary {
    fn default() -> Self {
        Self::new()
    }
}

fn failure(error: io::Error) -> DictionaryError {
    DictionaryError::new(format!("dictionary server: {error}"))
}

fn client<'a>(name: &str, link: &'a mut Link, deadline: Instant) -> io::Result<&'a mut Client> {
    if link.client.is_none() {
        let mut client = Client::connect(
            name,
            CONNECT_TIMEOUT.min(deadline.saturating_duration_since(Instant::now())),
        )?;
        match client.request(&Request::Settings, deadline.saturating_duration_since(Instant::now()))? {
            Response::Settings(settings) => link.settings = Some(settings),
            _ => return Err(io::Error::new(ErrorKind::InvalidData, "unexpected response")),
        }
        link.client = Some(client);
    }
    link.client.as_mut().ok_or_else(|| ErrorKind::NotConnected.into())
}

fn ask(name: &str, link: &mut Link, request: &Request) -> io::Result<Response> {
    client(name, link, Instant::now() + CONNECT_TIMEOUT + REQUEST_TIMEOUT)?.request(request, REQUEST_TIMEOUT)
}

impl ServerDictionary {
    fn exchange(&self, request: &Request) -> Result<Response, DictionaryError> {
        let name = self.name.as_ref().map_err(Clone::clone)?;
        let mut link = self.link();
        let reused = link.client.is_some();
        let mut answer = ask(name, &mut link, request);
        if reused && answer.as_ref().is_err_and(|error| error.kind() != ErrorKind::TimedOut) {
            link.client = None;
            answer = ask(name, &mut link, request);
        }
        match answer {
            Ok(Response::Error(message)) => Err(DictionaryError::new(message)),
            Ok(response) => Ok(response),
            Err(error) => {
                link.client = None;
                Err(failure(error))
            }
        }
    }

    fn change(&self, request: Request) -> Result<(), DictionaryError> {
        match self.exchange(&request)? {
            Response::Done => Ok(()),
            _ => Err(self.unexpected()),
        }
    }

    fn unexpected(&self) -> DictionaryError {
        self.link().client = None;
        DictionaryError::new("dictionary server: unexpected response")
    }
}

impl Dictionary for ServerDictionary {
    fn lookup(&self, key: &LookupKey<'_>) -> Result<Vec<Candidate>, DictionaryError> {
        match self.exchange(&Request::Lookup(key.into()))? {
            Response::Candidates(candidates) => Ok(candidates),
            _ => Err(self.unexpected()),
        }
    }

    fn learn(&self, key: &LookupKey<'_>, candidate: &Candidate) -> Result<(), DictionaryError> {
        self.change(Request::Learn {
            key: key.into(),
            text: candidate.text.clone(),
            source: candidate.source.clone(),
        })
    }

    fn forget(&self, key: &LookupKey<'_>, candidate: &Candidate) -> Result<(), DictionaryError> {
        self.change(Request::Forget {
            key: key.into(),
            text: candidate.text.clone(),
            source: candidate.source.clone(),
        })
    }

    fn complete(&self, prefix: &str) -> Result<Vec<String>, DictionaryError> {
        let request = Request::Complete {
            prefix: prefix.to_owned(),
        };
        match self.exchange(&request)? {
            Response::Readings(readings) => Ok(readings),
            _ => Err(self.unexpected()),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{
        fs::File,
        process,
        sync::atomic::{AtomicU32, Ordering},
        thread::{self, JoinHandle},
    };

    use uyskk_protocol::{VERSION, pipe::Listener, read_frame, write_frame};

    use super::*;

    fn unique_name() -> String {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        format!(r"\\.\pipe\uyskk-windows-test-{}-{number}", process::id())
    }

    fn settings() -> FrontendSettings {
        FrontendSettings {
            inline: 2,
            page_size: 5,
            labels: vec!["12345".to_owned()],
            chip_on_focus: false,
            functions: vec![("commit".to_owned(), vec!["C-j".to_owned()])],
            conversion_points: vec![('+', ';')],
            rules: Vec::new(),
            candidate_font_size: 20,
            ..FrontendSettings::default()
        }
    }

    fn answer(stream: &mut File, respond: &impl Fn(&str) -> Response) -> io::Result<()> {
        let response = match Request::decode(&read_frame(stream)?)? {
            Request::Hello { .. } => Response::Hello { version: VERSION },
            Request::Lookup(lookup) => respond(&lookup.stem),
            Request::Learn { key, text, source } => {
                respond(&format!("{} {text}{}", key.stem, source.unwrap_or_default()))
            }
            Request::Forget { key, text, .. } => respond(&format!("forget {} {text}", key.stem)),
            Request::Settings => Response::Settings(settings()),
            Request::Reload => respond("reload"),
            Request::Update => respond("update"),
            Request::Complete { prefix } => respond(&format!("complete {prefix}")),
        };
        write_frame(stream, &response.encode(VERSION))
    }

    fn serve(
        name: &str,
        lookups_per_connection: &'static [usize],
        respond: impl Fn(&str) -> Response + Send + 'static,
    ) -> JoinHandle<()> {
        let mut listener = Listener::bind(name).unwrap();
        thread::spawn(move || {
            for lookups in lookups_per_connection {
                let mut stream = listener.accept().unwrap();
                for _ in 0..lookups + 2 {
                    answer(&mut stream, &respond).unwrap();
                }
            }
        })
    }

    fn lookup(dictionary: &ServerDictionary, stem: &str) -> Result<Vec<Candidate>, DictionaryError> {
        dictionary.lookup(&LookupKey {
            stem,
            okuri: None,
            numbers: &[],
        })
    }

    #[test]
    fn looks_words_up_and_reconnects_when_the_connection_is_gone() {
        let name = unique_name();
        let server = serve(&name, &[2, 1], |stem| {
            Response::Candidates(vec![Candidate::new(stem.to_uppercase())])
        });
        let dictionary = ServerDictionary::named(Ok(name));
        for stem in ["a", "b", "c"] {
            assert_eq!(lookup(&dictionary, stem), Ok(vec![Candidate::new(stem.to_uppercase())]));
        }
        server.join().unwrap();
    }

    #[test]
    fn reports_the_error_of_the_server_and_keeps_the_connection() {
        let name = unique_name();
        let server = serve(&name, &[2], |stem| Response::Error(format!("no {stem}")));
        let dictionary = ServerDictionary::named(Ok(name));
        assert_eq!(lookup(&dictionary, "a"), Err(DictionaryError::new("no a")));
        assert_eq!(lookup(&dictionary, "b"), Err(DictionaryError::new("no b")));
        server.join().unwrap();
    }

    #[test]
    fn tells_the_server_what_was_chosen() {
        let name = unique_name();
        let server = serve(&name, &[5], |request| match request {
            "かんじ 漢字" | "forget かんじ 漢字" | "3かい ３回#1回" => Response::Done,
            "かんじ 感じ" => Response::Error("read-only".to_owned()),
            _ => Response::Candidates(Vec::new()),
        });
        let dictionary = ServerDictionary::named(Ok(name));
        let key = LookupKey {
            stem: "かんじ",
            okuri: None,
            numbers: &[],
        };
        assert_eq!(dictionary.learn(&key, &Candidate::new("漢字")), Ok(()));
        assert_eq!(dictionary.forget(&key, &Candidate::new("漢字")), Ok(()));
        let generated = Candidate {
            source: Some("#1回".to_owned()),
            ..Candidate::new("３回")
        };
        let numeric = LookupKey {
            stem: "3かい",
            okuri: None,
            numbers: &[],
        };
        assert_eq!(dictionary.learn(&numeric, &generated), Ok(()));
        assert_eq!(
            dictionary.learn(&key, &Candidate::new("感じ")),
            Err(DictionaryError::new("read-only"))
        );
        assert_eq!(
            dictionary.learn(&key, &Candidate::new("幹事")),
            Err(DictionaryError::new("dictionary server: unexpected response"))
        );
        server.join().unwrap();
    }

    #[test]
    fn asks_the_server_to_complete_a_reading() {
        let name = unique_name();
        let server = serve(&name, &[2], |request| match request {
            "complete かん" => Response::Readings(vec!["かんじ".to_owned()]),
            _ => Response::Done,
        });
        let dictionary = ServerDictionary::named(Ok(name));
        assert_eq!(dictionary.complete("かん"), Ok(vec!["かんじ".to_owned()]));
        assert_eq!(
            dictionary.complete("に"),
            Err(DictionaryError::new("dictionary server: unexpected response"))
        );
        server.join().unwrap();
    }

    #[test]
    fn coalesces_focus_notifications_but_always_reloads_explicitly() {
        let name = unique_name();
        let server = serve(&name, &[2], |_| Response::Done);
        let dictionary = ServerDictionary::named(Ok(name));
        dictionary.refresh().unwrap();
        dictionary.take_settings();
        dictionary.link().last_focus = Some(Instant::now());
        dictionary.refresh_on_focus();
        assert!(dictionary.take_settings().is_none());
        dictionary.reload().unwrap();
        assert_eq!(dictionary.take_settings(), Some(settings()));
        server.join().unwrap();
    }

    #[test]
    fn asks_for_the_settings_again_and_hands_them_over_once() {
        let name = unique_name();
        let dictionary = ServerDictionary::named(Ok(name.clone()));
        assert!(dictionary.refresh().is_err());
        assert_eq!(dictionary.take_settings(), None);
        let server = serve(&name, &[1, 0], |_| Response::Done);
        dictionary.refresh().unwrap();
        assert_eq!(dictionary.take_settings(), Some(settings()));
        assert_eq!(dictionary.take_settings(), None);
        dictionary.refresh().unwrap();
        assert_eq!(dictionary.take_settings(), Some(settings()));
        dictionary.refresh().unwrap();
        assert_eq!(dictionary.take_settings(), Some(settings()));
        server.join().unwrap();
    }

    #[test]
    fn has_the_server_read_its_configuration_again_and_takes_the_settings() {
        let name = unique_name();
        let server = serve(&name, &[2], |request| {
            assert_eq!(request, "reload");
            Response::Done
        });
        let dictionary = ServerDictionary::named(Ok(name));
        assert_eq!(dictionary.reload(), Ok(()));
        assert_eq!(dictionary.take_settings(), Some(settings()));
        server.join().unwrap();
    }

    #[test]
    fn reports_a_disconnect_after_reload_before_settings_arrive() {
        let name = unique_name();
        let server = serve(&name, &[1], |_| Response::Done);
        let dictionary = ServerDictionary::named(Ok(name));
        assert!(dictionary.reload().is_err());
        server.join().unwrap();
    }

    #[test]
    fn reports_why_the_configuration_could_not_be_read_again() {
        let name = unique_name();
        let server = serve(&name, &[1], |_| Response::Error("config.toml: malformed".to_owned()));
        let dictionary = ServerDictionary::named(Ok(name));
        assert_eq!(dictionary.reload(), Err(DictionaryError::new("config.toml: malformed")));
        server.join().unwrap();
    }

    #[test]
    fn fails_without_a_server_and_recovers_once_it_runs() {
        let name = unique_name();
        let dictionary = ServerDictionary::named(Ok(name.clone()));
        let error = lookup(&dictionary, "a").unwrap_err();
        assert!(error.to_string().starts_with("dictionary server: "), "{error}");
        let server = serve(&name, &[1], |_| Response::Candidates(Vec::new()));
        assert_eq!(lookup(&dictionary, "a"), Ok(Vec::new()));
        server.join().unwrap();
    }

    #[test]
    fn fails_without_a_pipe_name() {
        let dictionary = ServerDictionary::named(Err(io::Error::other("no token")));
        let error = lookup(&dictionary, "a").unwrap_err();
        assert_eq!(error, DictionaryError::new("dictionary server: no token"));
    }
}

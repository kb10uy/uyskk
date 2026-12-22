use std::{
    io::{self, ErrorKind},
    sync::{Mutex, PoisonError},
    time::Duration,
};

use uyskk_core::{Candidate, Dictionary, DictionaryError, LookupKey};
use uyskk_protocol::{
    Request, Response,
    pipe::{self, Client},
};

const CONNECT_TIMEOUT: Duration = Duration::from_millis(200);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(1);

pub struct ServerDictionary {
    name: Result<String, DictionaryError>,
    client: Mutex<Option<Client>>,
}

impl ServerDictionary {
    pub fn new() -> Self {
        Self::named(pipe::default_name())
    }

    fn named(name: io::Result<String>) -> Self {
        Self {
            name: name.map_err(failure),
            client: Mutex::new(None),
        }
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

fn ask(name: &str, client: &mut Option<Client>, request: &Request) -> io::Result<Response> {
    let client = match client {
        Some(client) => client,
        None => client.insert(Client::connect(name, CONNECT_TIMEOUT)?),
    };
    client.request(request, REQUEST_TIMEOUT)
}

impl ServerDictionary {
    fn exchange(&self, request: &Request) -> Result<Response, DictionaryError> {
        let name = self.name.as_ref().map_err(Clone::clone)?;
        let mut client = self.client.lock().unwrap_or_else(PoisonError::into_inner);
        let reused = client.is_some();
        let mut answer = ask(name, &mut client, request);
        if reused && answer.as_ref().is_err_and(|error| error.kind() != ErrorKind::TimedOut) {
            *client = None;
            answer = ask(name, &mut client, request);
        }
        match answer {
            Ok(Response::Error(message)) => Err(DictionaryError::new(message)),
            Ok(response) => Ok(response),
            Err(error) => {
                *client = None;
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
        *self.client.lock().unwrap_or_else(PoisonError::into_inner) = None;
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
        })
    }

    fn forget(&self, key: &LookupKey<'_>, candidate: &Candidate) -> Result<(), DictionaryError> {
        self.change(Request::Forget {
            key: key.into(),
            text: candidate.text.clone(),
        })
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

    fn answer(stream: &mut File, respond: &impl Fn(&str) -> Response) -> io::Result<()> {
        let response = match Request::decode(&read_frame(stream)?)? {
            Request::Hello { .. } => Response::Hello { version: VERSION },
            Request::Lookup(lookup) => respond(&lookup.stem),
            Request::Learn { key, text } => respond(&format!("{} {text}", key.stem)),
            Request::Forget { key, text } => respond(&format!("forget {} {text}", key.stem)),
        };
        write_frame(stream, &response.encode())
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
                for _ in 0..=*lookups {
                    answer(&mut stream, &respond).unwrap();
                }
            }
        })
    }

    fn lookup(dictionary: &ServerDictionary, stem: &str) -> Result<Vec<Candidate>, DictionaryError> {
        dictionary.lookup(&LookupKey { stem, okuri: None })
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
        let server = serve(&name, &[4], |request| match request {
            "かんじ 漢字" | "forget かんじ 漢字" => Response::Done,
            "かんじ 感じ" => Response::Error("read-only".to_owned()),
            _ => Response::Candidates(Vec::new()),
        });
        let dictionary = ServerDictionary::named(Ok(name));
        let key = LookupKey {
            stem: "かんじ",
            okuri: None,
        };
        assert_eq!(dictionary.learn(&key, &Candidate::new("漢字")), Ok(()));
        assert_eq!(dictionary.forget(&key, &Candidate::new("漢字")), Ok(()));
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

use std::io::{self, Read, Write};

use uyskk_core::{Candidate, Dictionary};
use uyskk_protocol::{FrontendSettings, MAX_FRAME, Request, Response, VERSION, read_frame, write_frame};
use uyskk_shelf::Shelf;

pub trait Service {
    fn dictionary(&self) -> &dyn Dictionary;

    fn settings(&self) -> FrontendSettings;

    fn reload(&self) -> Result<(), String>;

    fn update(&self) -> Result<(), String>;
}

impl Service for Shelf {
    fn dictionary(&self) -> &dyn Dictionary {
        self
    }

    fn settings(&self) -> FrontendSettings {
        Shelf::settings(self)
    }

    fn reload(&self) -> Result<(), String> {
        Shelf::reload(self)
    }

    fn update(&self) -> Result<(), String> {
        Shelf::update(self)
    }
}

pub fn serve(mut reader: impl Read, mut writer: impl Write, service: &impl Service) -> io::Result<()> {
    let dictionary = service.dictionary();
    let mut spoken = VERSION;
    loop {
        let response = match Request::decode_version(&read_frame(&mut reader)?, spoken)? {
            Request::Hello { version } => {
                spoken = version.min(VERSION);
                Response::Hello { version: spoken }
            }
            Request::Lookup(lookup) => match dictionary.lookup(&lookup.key()) {
                Ok(candidates) => Response::Candidates(candidates),
                Err(error) => Response::Error(error.to_string()),
            },
            Request::Learn { key, text, source } => done(dictionary.learn(&key.key(), &chosen(text, source))),
            Request::Forget { key, text, source } => done(dictionary.forget(&key.key(), &chosen(text, source))),
            Request::Settings => Response::Settings(service.settings()),
            Request::Reload => done(service.reload()),
            Request::Update => done(service.update()),
            Request::Complete { prefix } if prefix.is_empty() => Response::Readings(Vec::new()),
            Request::Complete { prefix } => match dictionary.complete(&prefix) {
                Ok(readings) => Response::Readings(readings),
                Err(error) => Response::Error(error.to_string()),
            },
        };
        let mut body = response.encode(spoken);
        if body.len() > MAX_FRAME {
            body = Response::Error("the answer is too long".to_owned()).encode(spoken);
        }
        write_frame(&mut writer, &body)?;
    }
}

fn chosen(text: String, source: Option<String>) -> Candidate {
    Candidate {
        source,
        ..Candidate::new(text)
    }
}

fn done(result: Result<(), impl ToString>) -> Response {
    match result {
        Ok(()) => Response::Done,
        Err(error) => Response::Error(error.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use std::{env, fs, io::ErrorKind, process, sync::Mutex, time::Duration};

    use uyskk_core::{DictionaryError, LookupKey, MemoryDictionary};
    use uyskk_protocol::{Lookup, OkuriText, RomajiRule};
    use uyskk_shelf::Directories;

    use super::*;

    struct Failing;

    impl Dictionary for Failing {
        fn lookup(&self, _key: &LookupKey<'_>) -> Result<Vec<Candidate>, DictionaryError> {
            Err(DictionaryError::new("out of order"))
        }

        fn learn(&self, _key: &LookupKey<'_>, _candidate: &Candidate) -> Result<(), DictionaryError> {
            Err(DictionaryError::new("read-only"))
        }

        fn complete(&self, _prefix: &str) -> Result<Vec<String>, DictionaryError> {
            Err(DictionaryError::new("out of order"))
        }
    }

    #[derive(Default)]
    struct Recording(Mutex<Vec<String>>);

    impl Dictionary for Recording {
        fn lookup(&self, _key: &LookupKey<'_>) -> Result<Vec<Candidate>, DictionaryError> {
            Ok(Vec::new())
        }

        fn learn(&self, key: &LookupKey<'_>, candidate: &Candidate) -> Result<(), DictionaryError> {
            let kana = key.okuri.map_or("", |okuri| okuri.kana);
            self.0
                .lock()
                .unwrap()
                .push(format!("{} {kana} {}", key.stem, candidate.text));
            Ok(())
        }

        fn forget(&self, key: &LookupKey<'_>, candidate: &Candidate) -> Result<(), DictionaryError> {
            let source = candidate.source.as_deref().unwrap_or("");
            let forgotten = format!("forget {} {} {source}", key.stem, candidate.text);
            self.0.lock().unwrap().push(forgotten);
            Ok(())
        }
    }

    fn learn(stem: &str, okuri: Option<(char, &str)>, text: &str) -> Request {
        let Request::Lookup(key) = lookup(stem, okuri) else {
            unreachable!();
        };
        Request::Learn {
            key,
            text: text.to_owned(),
            source: None,
        }
    }

    fn lookup(stem: &str, okuri: Option<(char, &str)>) -> Request {
        Request::Lookup(Lookup {
            stem: stem.to_owned(),
            okuri: okuri.map(|(consonant, kana)| OkuriText {
                consonant,
                kana: kana.to_owned(),
            }),
        })
    }

    fn settings() -> FrontendSettings {
        FrontendSettings {
            inline: 2,
            page_size: 5,
            labels: vec!["12345".to_owned()],
            chip_on_focus: false,
            functions: vec![("commit".to_owned(), vec!["C-j".to_owned(), "C-RET".to_owned()])],
            conversion_points: vec![('+', ';')],
            rules: vec![RomajiRule {
                input: "ng".to_owned(),
                output: "ん".to_owned(),
                next: "g".to_owned(),
            }],
            candidate_font: "Meiryo UI".to_owned(),
            chip_duration: 800,
            ..FrontendSettings::default()
        }
    }

    struct Fixed<'a>(&'a dyn Dictionary, Mutex<Vec<Result<(), String>>>);

    impl<'a> Fixed<'a> {
        fn new(dictionary: &'a dyn Dictionary) -> Self {
            Self(dictionary, Mutex::default())
        }
    }

    impl Service for Fixed<'_> {
        fn dictionary(&self) -> &dyn Dictionary {
            self.0
        }

        fn settings(&self) -> FrontendSettings {
            settings()
        }

        fn reload(&self) -> Result<(), String> {
            self.1.lock().unwrap().pop().unwrap()
        }

        fn update(&self) -> Result<(), String> {
            self.1.lock().unwrap().pop().unwrap()
        }
    }

    fn answers(requests: &[Request], dictionary: &dyn Dictionary) -> (Vec<Response>, io::Error) {
        answers_of(requests, &Fixed::new(dictionary))
    }

    fn answers_of(requests: &[Request], service: &Fixed<'_>) -> (Vec<Response>, io::Error) {
        let mut input = Vec::new();
        for request in requests {
            write_frame(&mut input, &request.encode()).unwrap();
        }
        let mut output = Vec::new();
        let error = serve(input.as_slice(), &mut output, service).unwrap_err();
        let mut reader = output.as_slice();
        let mut responses = Vec::new();
        while !reader.is_empty() {
            responses.push(Response::decode(&read_frame(&mut reader).unwrap()).unwrap());
        }
        (responses, error)
    }

    #[test]
    fn answers_requests_until_the_stream_ends() {
        let mut dictionary = MemoryDictionary::new();
        dictionary.insert("かんじ", &["漢字", "感じ"]);
        dictionary.insert("おくr", &["送"]);
        let requests = [
            Request::Hello { version: VERSION },
            lookup("かんじ", None),
            lookup("おく", Some(('r', "り"))),
            lookup("ない", None),
        ];
        let (responses, error) = answers(&requests, &dictionary);
        let expected = [
            Response::Hello { version: VERSION },
            Response::Candidates(vec![Candidate::new("漢字"), Candidate::new("感じ")]),
            Response::Candidates(vec![Candidate::new("送")]),
            Response::Candidates(Vec::new()),
        ];
        assert_eq!(responses, expected);
        assert_eq!(error.kind(), ErrorKind::UnexpectedEof);
    }

    #[test]
    fn completes_readings() {
        let mut dictionary = MemoryDictionary::new();
        dictionary.insert("かんじ", &["漢字"]);
        dictionary.insert("かんたん", &["簡単"]);
        let complete = |prefix: &str| Request::Complete {
            prefix: prefix.to_owned(),
        };
        let (responses, _) = answers(&[complete("かん"), complete("に"), complete("")], &dictionary);
        let readings = vec!["かんじ".to_owned(), "かんたん".to_owned()];
        let none = Response::Readings(Vec::new());
        assert_eq!(responses, [Response::Readings(readings), none.clone(), none]);
        assert_eq!(dictionary.complete("").unwrap().len(), 2);
        let (responses, _) = answers(&[complete("かん")], &Failing);
        assert_eq!(responses, [Response::Error("out of order".to_owned())]);
    }

    #[test]
    fn reports_lookup_errors_and_keeps_serving() {
        let requests = [lookup("かんじ", None), lookup("かんじ", None)];
        let (responses, _) = answers(&requests, &Failing);
        let failure = Response::Error("out of order".to_owned());
        assert_eq!(responses, [failure.clone(), failure]);
    }

    #[test]
    fn an_answer_that_does_not_fit_in_a_frame_is_an_error_and_the_next_one_is_answered() {
        let mut dictionary = MemoryDictionary::new();
        dictionary.insert("ながい", &["長".repeat(MAX_FRAME / 3).as_str()]);
        dictionary.insert("かんじ", &["漢字"]);
        let (responses, _) = answers(&[lookup("ながい", None), lookup("かんじ", None)], &dictionary);
        let expected = [
            Response::Error("the answer is too long".to_owned()),
            Response::Candidates(vec![Candidate::new("漢字")]),
        ];
        assert_eq!(responses, expected);
    }

    #[test]
    fn answers_with_the_settings_of_the_frontend() {
        let (responses, _) = answers(&[Request::Settings], &MemoryDictionary::new());
        assert_eq!(responses, [Response::Settings(settings())]);
    }

    #[test]
    fn reads_the_configuration_again_and_says_how_it_went() {
        let dictionary = MemoryDictionary::new();
        let service = Fixed::new(&dictionary);
        *service.1.lock().unwrap() = vec![Err("config.toml: malformed".to_owned()), Ok(())];
        let (responses, _) = answers_of(&[Request::Reload, Request::Reload], &service);
        let failure = Response::Error("config.toml: malformed".to_owned());
        assert_eq!(responses, [Response::Done, failure]);
        assert!(service.1.lock().unwrap().is_empty());
    }

    #[test]
    fn fetches_the_dictionaries_again_and_says_whether_it_started() {
        let dictionary = MemoryDictionary::new();
        let service = Fixed::new(&dictionary);
        *service.1.lock().unwrap() = vec![Err("no dictionary has a `url`".to_owned()), Ok(())];
        let (responses, _) = answers_of(&[Request::Update, Request::Update], &service);
        let failure = Response::Error("no dictionary has a `url`".to_owned());
        assert_eq!(responses, [Response::Done, failure]);
        assert!(service.1.lock().unwrap().is_empty());
    }

    #[test]
    fn a_client_has_the_shelf_read_its_configuration_again() {
        let directory = env::temp_dir().join(format!("uyskk-server-test-{}-client", process::id()));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(directory.join("config")).unwrap();
        let directories = Directories {
            config: directory.join("config"),
            data: directory.join("data"),
            cache: directory.join("cache"),
        };
        let shelf = Shelf::open(directories, Duration::from_secs(60), |warning| panic!("{warning}"));
        let defaults = shelf.settings();
        fs::write(
            directory.join("config").join("config.toml"),
            "[view]\ncandidate_page_size = 3\n",
        )
        .unwrap();
        let mut input = Vec::new();
        for request in [Request::Settings, Request::Reload, Request::Settings] {
            write_frame(&mut input, &request.encode()).unwrap();
        }
        let mut output = Vec::new();
        serve(input.as_slice(), &mut output, &shelf).unwrap_err();
        let mut reader = output.as_slice();
        let mut answer = || Response::decode(&read_frame(&mut reader).unwrap()).unwrap();
        let read_again = FrontendSettings {
            page_size: 3,
            ..defaults.clone()
        };
        assert_eq!(answer(), Response::Settings(defaults));
        assert_eq!(answer(), Response::Done);
        assert_eq!(answer(), Response::Settings(read_again));
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn answers_an_earlier_client_with_the_settings_it_knows() {
        let mut input = Vec::new();
        for request in [Request::Hello { version: 3 }, Request::Settings] {
            write_frame(&mut input, &request.encode()).unwrap();
        }
        let mut output = Vec::new();
        let dictionary = MemoryDictionary::new();
        serve(input.as_slice(), &mut output, &Fixed::new(&dictionary)).unwrap_err();
        let mut reader = output.as_slice();
        let hello = Response::Hello { version: 3 };
        assert_eq!(Response::decode(&read_frame(&mut reader).unwrap()).unwrap(), hello);
        let answer = Response::Settings(settings());
        assert_eq!(read_frame(&mut reader).unwrap(), answer.encode(3));
        assert_ne!(answer.encode(3), answer.encode(VERSION));
    }

    #[test]
    fn answers_with_the_highest_version_both_sides_speak() {
        let requests = [1, VERSION, VERSION + 1].map(|version| Request::Hello { version });
        let (responses, _) = answers(&requests, &MemoryDictionary::new());
        let expected = [1, VERSION, VERSION].map(|version| Response::Hello { version });
        assert_eq!(responses, expected);
    }

    #[test]
    fn passes_what_was_chosen_to_the_dictionary() {
        let dictionary = Recording::default();
        let Request::Learn { key, text, .. } = learn("かんじ", None, "感じ") else {
            unreachable!();
        };
        let requests = [
            learn("かんじ", None, "漢字"),
            learn("おく", Some(('r', "り")), "送"),
            Request::Forget {
                key,
                text,
                source: Some("#1感じ".to_owned()),
            },
        ];
        let (responses, _) = answers(&requests, &dictionary);
        assert_eq!(responses, [Response::Done, Response::Done, Response::Done]);
        let expected = ["かんじ  漢字", "おく り 送", "forget かんじ 感じ #1感じ"];
        assert_eq!(*dictionary.0.lock().unwrap(), expected);
        let (responses, _) = answers(&requests[..1], &Failing);
        assert_eq!(responses, [Response::Error("read-only".to_owned())]);
    }

    #[test]
    fn stops_at_a_malformed_request() {
        let mut input = Vec::new();
        write_frame(&mut input, &[0xff]).unwrap();
        write_frame(&mut input, &lookup("かんじ", None).encode()).unwrap();
        let mut output = Vec::new();
        let dictionary = MemoryDictionary::new();
        let error = serve(input.as_slice(), &mut output, &Fixed::new(&dictionary)).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidData);
        assert!(output.is_empty());
    }
}

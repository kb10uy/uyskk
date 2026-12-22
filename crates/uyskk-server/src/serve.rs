use std::io::{self, Read, Write};

use uyskk_core::Dictionary;
use uyskk_protocol::{Request, Response, VERSION, read_frame, write_frame};

pub fn serve(mut reader: impl Read, mut writer: impl Write, dictionary: &dyn Dictionary) -> io::Result<()> {
    loop {
        let response = match Request::decode(&read_frame(&mut reader)?)? {
            Request::Hello { .. } => Response::Hello { version: VERSION },
            Request::Lookup(lookup) => match dictionary.lookup(&lookup.key()) {
                Ok(candidates) => Response::Candidates(candidates),
                Err(error) => Response::Error(error.to_string()),
            },
        };
        write_frame(&mut writer, &response.encode())?;
    }
}

#[cfg(test)]
mod tests {
    use std::io::ErrorKind;

    use uyskk_core::{Candidate, DictionaryError, LookupKey, MemoryDictionary};
    use uyskk_protocol::{Lookup, OkuriText};

    use super::*;

    struct Failing;

    impl Dictionary for Failing {
        fn lookup(&self, _key: &LookupKey<'_>) -> Result<Vec<Candidate>, DictionaryError> {
            Err(DictionaryError::new("out of order"))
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

    fn answers(requests: &[Request], dictionary: &dyn Dictionary) -> (Vec<Response>, io::Error) {
        let mut input = Vec::new();
        for request in requests {
            write_frame(&mut input, &request.encode()).unwrap();
        }
        let mut output = Vec::new();
        let error = serve(input.as_slice(), &mut output, dictionary).unwrap_err();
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
            Request::Hello { version: VERSION + 1 },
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
    fn reports_lookup_errors_and_keeps_serving() {
        let requests = [lookup("かんじ", None), lookup("かんじ", None)];
        let (responses, _) = answers(&requests, &Failing);
        let failure = Response::Error("out of order".to_owned());
        assert_eq!(responses, [failure.clone(), failure]);
    }

    #[test]
    fn stops_at_a_malformed_request() {
        let mut input = Vec::new();
        write_frame(&mut input, &[0xff]).unwrap();
        write_frame(&mut input, &lookup("かんじ", None).encode()).unwrap();
        let mut output = Vec::new();
        let error = serve(input.as_slice(), &mut output, &MemoryDictionary::new()).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidData);
        assert!(output.is_empty());
    }
}

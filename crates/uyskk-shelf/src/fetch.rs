use std::{
    fs,
    io::{self, ErrorKind, Read},
    path::{Path, PathBuf},
    time::Duration,
};

use flate2::read::MultiGzDecoder;
use sha2::{Digest, Sha256};
use ureq::{
    Agent,
    http::{HeaderMap, StatusCode, header},
    tls::{RootCerts, TlsConfig, TlsProvider},
};

const LIMIT: u64 = 64 << 20;
const TIMEOUT: Duration = Duration::from_secs(120);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const GZIP: [u8; 2] = [0x1f, 0x8b];
const USER_AGENT: &str = concat!("uyskk/", env!("CARGO_PKG_VERSION"));

pub fn is_allowed(url: &str) -> bool {
    url.starts_with("https://") || cfg!(test) && url.starts_with("http://127.0.0.1:")
}

pub fn cache_path(directory: &Path, url: &str) -> PathBuf {
    let name: String = Sha256::digest(url).iter().map(|byte| format!("{byte:02x}")).collect();
    directory.join("dictionaries").join(name)
}

fn sibling(cache: &Path, extension: &str) -> PathBuf {
    let mut name = cache.file_name().unwrap_or_default().to_owned();
    name.push(extension);
    cache.with_file_name(name)
}

pub fn agent() -> Agent {
    let tls = TlsConfig::builder()
        .provider(TlsProvider::NativeTls)
        .root_certs(RootCerts::PlatformVerifier)
        .build();
    let config = Agent::config_builder()
        .https_only(!cfg!(test))
        .user_agent(USER_AGENT)
        .timeout_global(Some(TIMEOUT))
        .timeout_connect(Some(CONNECT_TIMEOUT))
        .tls_config(tls)
        .build();
    config.into()
}

fn gunzip(body: Vec<u8>) -> io::Result<Vec<u8>> {
    if !body.starts_with(&GZIP) {
        return Ok(body);
    }
    let mut text = Vec::new();
    MultiGzDecoder::new(body.as_slice())
        .take(LIMIT + 1)
        .read_to_end(&mut text)?;
    if text.len() as u64 > LIMIT {
        return Err(io::Error::new(ErrorKind::InvalidData, "the dictionary is too large"));
    }
    Ok(text)
}

fn validators(headers: &HeaderMap) -> String {
    let value = |name| {
        headers
            .get(name)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
    };
    format!("{}\n{}\n", value(header::ETAG), value(header::LAST_MODIFIED))
}

pub fn fetch(agent: &Agent, url: &str, cache: &Path) -> io::Result<bool> {
    let noted = sibling(cache, ".validators");
    let mut request = agent.get(url);
    if cache.exists()
        && let Ok(known) = fs::read_to_string(&noted)
    {
        let mut lines = known.lines();
        for name in [header::IF_NONE_MATCH, header::IF_MODIFIED_SINCE] {
            if let Some(value) = lines.next().filter(|value| !value.is_empty()) {
                request = request.header(name, value);
            }
        }
    }
    let mut response = request.call().map_err(io::Error::other)?;
    match response.status() {
        StatusCode::OK => {}
        StatusCode::NOT_MODIFIED => return Ok(false),
        status => return Err(io::Error::other(format!("the server answered {status}"))),
    }
    let noting = validators(response.headers());
    let body = response.body_mut().with_config().limit(LIMIT).read_to_vec();
    let text = gunzip(body.map_err(io::Error::other)?)?;
    if text.is_empty() {
        return Err(io::Error::new(ErrorKind::InvalidData, "the dictionary is empty"));
    }
    let changed = fs::read(cache).ok().is_none_or(|cached| cached != text);
    if changed {
        if let Some(parent) = cache.parent() {
            fs::create_dir_all(parent)?;
        }
        let part = sibling(cache, ".part");
        fs::write(&part, text)?;
        fs::rename(part, cache)?;
    }
    fs::write(noted, noting)?;
    Ok(changed)
}

#[cfg(test)]
pub mod testing {
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
        sync::{Arc, Mutex},
        thread,
    };

    pub struct Answer {
        pub status: &'static str,
        pub headers: &'static str,
        pub body: Vec<u8>,
    }

    impl Answer {
        pub fn ok(body: impl Into<Vec<u8>>) -> Self {
            Self {
                status: "200 OK",
                headers: "",
                body: body.into(),
            }
        }
    }

    pub struct Site {
        pub origin: String,
        pub requests: Arc<Mutex<Vec<String>>>,
    }

    impl Site {
        pub fn count(&self) -> usize {
            self.requests.lock().unwrap().len()
        }
    }

    pub fn site(respond: impl Fn(&str) -> Answer + Send + 'static) -> Site {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let requests = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&requests);
        thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else {
                    return;
                };
                let mut request = String::new();
                let mut reader = BufReader::new(&stream);
                while reader.read_line(&mut request).is_ok_and(|read| read > 2) {}
                let answer = respond(&request);
                seen.lock().unwrap().push(request);
                let head = format!(
                    "HTTP/1.1 {}\r\nContent-Length: {}\r\nConnection: close\r\n{}\r\n",
                    answer.status,
                    answer.body.len(),
                    answer.headers
                );
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(&answer.body);
            }
        });
        Site { origin, requests }
    }
}

#[cfg(test)]
mod tests {
    use std::{env, io::Write, process};

    use flate2::{Compression, write::GzEncoder};

    use super::{
        testing::{Answer, site},
        *,
    };

    fn scratch(name: &str) -> PathBuf {
        let directory = env::temp_dir().join(format!("uyskk-fetch-test-{}-{name}", process::id()));
        let _ = fs::remove_dir_all(&directory);
        directory
    }

    fn gzip(text: &str) -> Vec<u8> {
        let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(text.as_bytes()).unwrap();
        encoder.finish().unwrap()
    }

    #[test]
    fn only_https_is_fetched_and_every_url_has_a_file_of_its_own() {
        assert!(is_allowed("https://example.com/SKK-JISYO.L.gz"));
        for url in [
            "http://example.com/SKK-JISYO.L",
            "file:///etc/passwd",
            "SKK-JISYO.L",
            "",
        ] {
            assert!(!is_allowed(url), "{url}");
        }
        let directory = Path::new("cache");
        let named = |url: &str| {
            let path = cache_path(directory, url);
            assert_eq!(path.parent().unwrap(), directory.join("dictionaries"));
            path.file_name().unwrap().to_str().unwrap().to_owned()
        };
        assert_eq!(
            named("abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        let name = named("https://example.com/a/..%2F..\\evil:name*/SKK-JISYO.L.gz?raw=1#top");
        assert_eq!(name.len(), 64);
        assert!(name.bytes().all(|byte| byte.is_ascii_hexdigit()), "{name}");
        assert_ne!(
            name,
            named("https://example.org/a/..%2F..\\evil:name*/SKK-JISYO.L.gz?raw=1#top")
        );
    }

    #[test]
    fn a_dictionary_is_written_once_it_has_arrived_whole() {
        let directory = scratch("whole");
        let site = site(|request| {
            if request.starts_with("GET /plain ") {
                Answer::ok("かんじ /漢字/\n")
            } else if request.starts_with("GET /packed.gz ") {
                Answer::ok(gzip("かんじ /感じ/\n"))
            } else if request.starts_with("GET /empty ") {
                Answer::ok("")
            } else if request.starts_with("GET /broken.gz ") {
                Answer::ok([0x1f, 0x8b, 0x08, 0x00, 0x01])
            } else {
                Answer {
                    status: "404 Not Found",
                    headers: "",
                    body: b"nothing here".to_vec(),
                }
            }
        });
        let agent = agent();
        let fetched = |name: &str| {
            let url = format!("{}/{name}", site.origin);
            let cache = cache_path(&directory, &url);
            (fetch(&agent, &url, &cache), cache)
        };

        let (changed, cache) = fetched("plain");
        assert!(changed.unwrap());
        assert_eq!(fs::read_to_string(&cache).unwrap(), "かんじ /漢字/\n");
        let (changed, _) = fetched("plain");
        assert!(!changed.unwrap());

        let (changed, cache) = fetched("packed.gz");
        assert!(changed.unwrap());
        assert_eq!(fs::read_to_string(&cache).unwrap(), "かんじ /感じ/\n");

        for name in ["empty", "broken.gz", "absent"] {
            let (changed, cache) = fetched(name);
            assert!(changed.is_err(), "{name}");
            assert!(!cache.exists(), "{name}");
        }
        let left: Vec<_> = fs::read_dir(directory.join("dictionaries"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .filter(|name| name.ends_with(".part"))
            .collect();
        assert_eq!(left, [""; 0]);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_dictionary_that_has_not_changed_is_not_sent_again() {
        let directory = scratch("validators");
        let site = site(|request| {
            let asked = request.to_ascii_lowercase();
            if asked.contains("if-none-match: \"v1\"") && asked.contains("if-modified-since: yesterday") {
                Answer {
                    status: "304 Not Modified",
                    headers: "",
                    body: Vec::new(),
                }
            } else {
                Answer {
                    headers: "ETag: \"v1\"\r\nLast-Modified: yesterday\r\n",
                    ..Answer::ok("かんじ /漢字/\n")
                }
            }
        });
        let agent = agent();
        let url = format!("{}/SKK-JISYO.test", site.origin);
        let cache = cache_path(&directory, &url);
        assert!(fetch(&agent, &url, &cache).unwrap());
        assert!(!fetch(&agent, &url, &cache).unwrap());
        assert_eq!(site.count(), 2);
        let requests = site.requests.lock().unwrap().clone();
        assert!(!requests[0].to_ascii_lowercase().contains("if-none-match"));
        let named = format!("user-agent: uyskk/{}\r\n", env!("CARGO_PKG_VERSION"));
        assert!(requests[0].to_ascii_lowercase().contains(&named), "{}", requests[0]);

        fs::remove_file(&cache).unwrap();
        assert!(fetch(&agent, &url, &cache).unwrap());
        assert_eq!(fs::read_to_string(&cache).unwrap(), "かんじ /漢字/\n");
        fs::remove_dir_all(directory).unwrap();
    }
}

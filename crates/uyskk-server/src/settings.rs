use std::{
    fs,
    io::{self, ErrorKind},
    path::{Path, PathBuf},
};

use etcetera::base_strategy::{BaseStrategy, choose_base_strategy};
use serde::Deserialize;
use uyskk_dictionary::{DictionaryStack, SkkDictionary};

#[derive(Debug, Default, PartialEq, Eq, Deserialize)]
pub struct Settings {
    #[serde(default)]
    pub dictionaries: Vec<DictionaryFile>,
    pub personal_dictionary: Option<PersonalFile>,
}

#[derive(Debug, PartialEq, Eq, Deserialize)]
pub struct PersonalFile {
    pub path: PathBuf,
}

#[derive(Debug, PartialEq, Eq, Deserialize)]
pub struct DictionaryFile {
    pub path: PathBuf,
    pub encoding: Option<String>,
}

pub struct Directories {
    pub config: PathBuf,
    pub data: PathBuf,
}

impl Directories {
    pub fn find() -> io::Result<Self> {
        let base = choose_base_strategy().map_err(io::Error::other)?;
        Ok(Self {
            config: base.config_dir().join("uySKK"),
            data: base.data_dir().join("uySKK"),
        })
    }
}

impl Settings {
    pub fn load(directory: &Path) -> io::Result<Self> {
        match fs::read_to_string(directory.join("config.toml")) {
            Ok(text) => toml::from_str(&text).map_err(|error| io::Error::new(ErrorKind::InvalidData, error)),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error),
        }
    }

    pub fn personal_path(&self, directories: &Directories) -> PathBuf {
        match &self.personal_dictionary {
            Some(file) => directories.config.join(&file.path),
            None => directories.data.join("personal.dic"),
        }
    }

    pub fn open_dictionaries(&self, directory: &Path, mut warn: impl FnMut(String)) -> DictionaryStack {
        let mut stack = DictionaryStack::default();
        for file in &self.dictionaries {
            let path = directory.join(&file.path);
            let loaded = SkkDictionary::load(&path, file.encoding.as_deref(), |line, reason| {
                warn(format!("{}:{line}: {reason}", path.display()));
            });
            match loaded {
                Ok(dictionary) => stack.push(dictionary),
                Err(error) => warn(format!("{}: {error}", path.display())),
            }
        }
        stack
    }
}

#[cfg(test)]
mod tests {
    use std::{env, process};

    use uyskk_core::{Candidate, Dictionary, LookupKey};

    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let directory = env::temp_dir().join(format!("uyskk-server-test-{}-{name}", process::id()));
        fs::create_dir_all(&directory).unwrap();
        directory
    }

    fn texts(stack: &DictionaryStack, stem: &str) -> Vec<String> {
        let candidates = stack.lookup(&LookupKey { stem, okuri: None }).unwrap();
        candidates.into_iter().map(|Candidate { text, .. }| text).collect()
    }

    #[test]
    fn a_missing_file_means_no_dictionaries() {
        let directory = scratch("missing");
        assert_eq!(Settings::load(&directory).unwrap(), Settings::default());
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn dictionaries_are_read_in_order_and_other_settings_are_ignored() {
        let directory = scratch("order");
        let text = concat!(
            "unrelated = true\n",
            "[[dictionaries]]\n",
            "path = \"C:/dictionaries/SKK-JISYO.L\"\n",
            "encoding = \"euc-jp\"\n",
            "[[dictionaries]]\n",
            "path = \"personal.utf8\"\n",
            "[personal_dictionary]\n",
            "path = \"learned.dic\"\n",
        );
        fs::write(directory.join("config.toml"), text).unwrap();
        let settings = Settings::load(&directory).unwrap();
        let expected = [
            DictionaryFile {
                path: "C:/dictionaries/SKK-JISYO.L".into(),
                encoding: Some("euc-jp".to_owned()),
            },
            DictionaryFile {
                path: "personal.utf8".into(),
                encoding: None,
            },
        ];
        assert_eq!(settings.dictionaries, expected);
        let directories = Directories {
            config: directory.clone(),
            data: "elsewhere".into(),
        };
        assert_eq!(settings.personal_path(&directories), directory.join("learned.dic"));
        assert_eq!(
            Settings::default().personal_path(&directories),
            PathBuf::from("elsewhere").join("personal.dic")
        );
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_malformed_file_is_an_error() {
        let directory = scratch("malformed");
        fs::write(directory.join("config.toml"), "[[dictionaries]]\nencoding = 1\n").unwrap();
        assert_eq!(Settings::load(&directory).unwrap_err().kind(), ErrorKind::InvalidData);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn later_files_take_priority_and_unreadable_ones_are_skipped() {
        let directory = scratch("open");
        fs::write(directory.join("base.utf8"), "かんじ /漢字/幹事/\nbroken\n").unwrap();
        fs::write(directory.join("personal.utf8"), "かんじ /感じ/\n").unwrap();
        let file = |path: PathBuf| DictionaryFile { path, encoding: None };
        let settings = Settings {
            dictionaries: vec![
                file("base.utf8".into()),
                file("absent.utf8".into()),
                file(directory.join("personal.utf8")),
            ],
            personal_dictionary: None,
        };
        let mut warnings = Vec::new();
        let stack = settings.open_dictionaries(&directory, |warning| warnings.push(warning));
        assert_eq!(texts(&stack, "かんじ"), ["感じ", "漢字", "幹事"]);
        assert_eq!(warnings.len(), 2, "{warnings:?}");
        assert!(warnings[0].contains("base.utf8:2: "), "{warnings:?}");
        assert!(warnings[1].contains("absent.utf8: "), "{warnings:?}");
        fs::remove_dir_all(directory).unwrap();
    }
}

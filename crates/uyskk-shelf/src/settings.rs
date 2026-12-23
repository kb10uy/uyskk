use std::{
    collections::BTreeMap,
    fs,
    io::{self, ErrorKind},
    path::{Path, PathBuf},
};

use etcetera::base_strategy::{BaseStrategy, choose_base_strategy};
use serde::Deserialize;
use uyskk_core::CandidateList;
use uyskk_dictionary::{DictionaryStack, SkkDictionary};
use uyskk_lua::LuaCode;
use uyskk_protocol::{FrontendSettings, RomajiRule};

#[derive(Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub dictionaries: Vec<DictionaryFile>,
    pub personal_dictionary: Option<PersonalFile>,
    pub candidate_list: CandidateListSettings,
    pub mode_chip: ModeChipSettings,
    pub keymap: KeymapSettings,
    pub romaji: RomajiSettings,
}

#[derive(Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct KeymapSettings {
    pub functions: BTreeMap<String, Vec<String>>,
    pub conversion_points: BTreeMap<char, char>,
}

#[derive(Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct RomajiSettings {
    pub remove: Vec<String>,
    pub rules: BTreeMap<String, RuleSettings>,
}

#[derive(Debug, PartialEq, Eq, Deserialize)]
#[serde(untagged, expecting = "a string or a table with `output` and `next`")]
pub enum RuleSettings {
    Output(String),
    Continued {
        output: String,
        #[serde(default)]
        next: String,
    },
}

#[derive(Debug, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct CandidateListSettings {
    pub inline: u32,
    pub page_size: u32,
    pub labels: Vec<String>,
}

impl Default for CandidateListSettings {
    fn default() -> Self {
        let list = CandidateList::default();
        Self {
            inline: list.inline as u32,
            page_size: list.page_size as u32,
            labels: list.labels,
        }
    }
}

#[derive(Debug, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct ModeChipSettings {
    pub on_focus: bool,
}

impl Default for ModeChipSettings {
    fn default() -> Self {
        Self { on_focus: true }
    }
}

#[derive(Debug, PartialEq, Eq, Deserialize)]
pub struct PersonalFile {
    pub path: PathBuf,
}

#[derive(Debug, PartialEq, Eq, Deserialize)]
pub struct DictionaryFile {
    pub path: PathBuf,
    pub encoding: Option<String>,
    pub lua: Option<PathBuf>,
}

fn rule((input, rule): (&String, &RuleSettings)) -> RomajiRule {
    let (output, next) = match rule {
        RuleSettings::Output(output) => (output, ""),
        RuleSettings::Continued { output, next } => (output, next.as_str()),
    };
    RomajiRule {
        input: input.clone(),
        output: output.clone(),
        next: next.to_owned(),
    }
}

pub struct Directories {
    pub config: PathBuf,
    pub data: PathBuf,
    pub cache: PathBuf,
}

impl Directories {
    pub fn find() -> io::Result<Self> {
        let base = choose_base_strategy().map_err(io::Error::other)?;
        Ok(Self {
            config: base.config_dir().join("uySKK"),
            data: base.data_dir().join("uySKK"),
            cache: base.cache_dir().join("uySKK"),
        })
    }
}

impl Settings {
    pub fn load(directory: &Path) -> io::Result<Self> {
        match fs::read_to_string(directory.join("config.toml")) {
            Ok(text) => {
                let settings: Self =
                    toml::from_str(&text).map_err(|error| io::Error::new(ErrorKind::InvalidData, error))?;
                settings.frontend().config()?;
                Ok(settings)
            }
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error),
        }
    }

    pub fn frontend(&self) -> FrontendSettings {
        FrontendSettings {
            inline: self.candidate_list.inline,
            page_size: self.candidate_list.page_size,
            labels: self.candidate_list.labels.clone(),
            chip_on_focus: self.mode_chip.on_focus,
            functions: self.keymap.functions.clone().into_iter().collect(),
            conversion_points: self.keymap.conversion_points.clone().into_iter().collect(),
            removed_rules: self.romaji.remove.clone(),
            rules: self.romaji.rules.iter().map(rule).collect(),
        }
    }

    pub fn personal_path(&self, directories: &Directories) -> PathBuf {
        let mut path = match &self.personal_dictionary {
            Some(file) => directories.config.join(&file.path),
            None => directories.data.join("personal.dic"),
        };
        if cfg!(debug_assertions) {
            path.add_extension("dev");
        }
        path
    }

    /// Open what can be read, and say why the rest cannot.
    pub fn open_dictionaries(&self, directory: &Path, warn: fn(String)) -> (DictionaryStack, Vec<String>) {
        let mut stack = DictionaryStack::default();
        let mut unread = Vec::new();
        for file in &self.dictionaries {
            let path = directory.join(&file.path);
            let loaded = SkkDictionary::load(&path, file.encoding.as_deref(), |line, reason| {
                warn(format!("{}:{line}: {reason}", path.display()));
            });
            match loaded {
                Ok(mut dictionary) => {
                    if let Some(lua) = &file.lua {
                        let lua = directory.join(lua);
                        match LuaCode::load(&lua, warn) {
                            Ok(code) => dictionary.set_code(code),
                            Err(error) => warn(format!("{}: {error}", lua.display())),
                        }
                    }
                    stack.push(dictionary);
                }
                Err(error) => {
                    let reason = format!("{}: {error}", path.display());
                    warn(reason.clone());
                    unread.push(reason);
                }
            }
        }
        (stack, unread)
    }
}

#[cfg(test)]
mod tests {
    use std::{env, process, sync::Mutex};

    use uyskk_core::{Candidate, Dictionary, LookupKey};

    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let directory = env::temp_dir().join(format!("uyskk-settings-test-{}-{name}", process::id()));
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
            "lua = \"personal.lua\"\n",
            "[personal_dictionary]\n",
            "path = \"learned.dic\"\n",
        );
        fs::write(directory.join("config.toml"), text).unwrap();
        let settings = Settings::load(&directory).unwrap();
        let expected = [
            DictionaryFile {
                path: "C:/dictionaries/SKK-JISYO.L".into(),
                encoding: Some("euc-jp".to_owned()),
                lua: None,
            },
            DictionaryFile {
                path: "personal.utf8".into(),
                encoding: None,
                lua: Some("personal.lua".into()),
            },
        ];
        assert_eq!(settings.dictionaries, expected);
        let directories = Directories {
            config: directory.clone(),
            data: "elsewhere".into(),
            cache: "nowhere".into(),
        };
        assert_eq!(
            settings.personal_path(&directories),
            directory.join(if cfg!(debug_assertions) {
                "learned.dic.dev"
            } else {
                "learned.dic"
            })
        );
        assert_eq!(
            Settings::default().personal_path(&directories),
            PathBuf::from("elsewhere").join(if cfg!(debug_assertions) {
                "personal.dic.dev"
            } else {
                "personal.dic"
            })
        );
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn frontend_settings_default_to_those_of_the_engine() {
        let directory = scratch("frontend");
        let defaults = FrontendSettings {
            inline: 4,
            page_size: 7,
            labels: vec!["asdfjkl".to_owned(), "1234567".to_owned()],
            chip_on_focus: true,
            functions: Vec::new(),
            conversion_points: Vec::new(),
            removed_rules: Vec::new(),
            rules: Vec::new(),
        };
        assert_eq!(Settings::load(&directory).unwrap().frontend(), defaults);
        fs::write(directory.join("config.toml"), "[candidate_list]\ninline = 0\n").unwrap();
        let expected = FrontendSettings {
            inline: 0,
            ..defaults.clone()
        };
        assert_eq!(Settings::load(&directory).unwrap().frontend(), expected);
        let text = concat!(
            "[candidate_list]\n",
            "page_size = 9\n",
            "labels = [\"123456789\"]\n",
            "[mode_chip]\n",
            "on_focus = false\n",
        );
        fs::write(directory.join("config.toml"), text).unwrap();
        let expected = FrontendSettings {
            inline: 4,
            page_size: 9,
            labels: vec!["123456789".to_owned()],
            chip_on_focus: false,
            ..defaults
        };
        assert_eq!(Settings::load(&directory).unwrap().frontend(), expected);
        fs::write(directory.join("config.toml"), "[candidate_list]\ninline = -1\n").unwrap();
        assert_eq!(Settings::load(&directory).unwrap_err().kind(), ErrorKind::InvalidData);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn the_keymap_and_the_romaji_table_reach_the_frontend_as_changes() {
        let directory = scratch("keymap");
        let text = concat!(
            "[keymap.functions]\n",
            "next_candidate = [\"SPC\", \"TAB\"]\n",
            "hiragana_mode = [\"Henkan\"]\n",
            "direct_mode = [\"Muhenkan\"]\n",
            "[keymap.conversion_points]\n",
            "\"+\" = \";\"\n",
            "[romaji]\n",
            "remove = [\"zl\", \"zh\"]\n",
            "[romaji.rules]\n",
            "\";\" = \"っ\"\n",
            "ng = { output = \"ん\", next = \"g\" }\n",
            "la = { output = \"ぁ\" }\n",
        );
        fs::write(directory.join("config.toml"), text).unwrap();
        let settings = Settings::load(&directory).unwrap().frontend();
        let rule = |input: &str, output: &str, next: &str| RomajiRule {
            input: input.to_owned(),
            output: output.to_owned(),
            next: next.to_owned(),
        };
        let functions = [
            ("direct_mode".to_owned(), vec!["Muhenkan".to_owned()]),
            ("hiragana_mode".to_owned(), vec!["Henkan".to_owned()]),
            ("next_candidate".to_owned(), vec!["SPC".to_owned(), "TAB".to_owned()]),
        ];
        assert_eq!(settings.functions, functions);
        assert_eq!(settings.conversion_points, [('+', ';')]);
        assert_eq!(settings.removed_rules, ["zl", "zh"]);
        let rules = [rule(";", "っ", ""), rule("la", "ぁ", ""), rule("ng", "ん", "g")];
        assert_eq!(settings.rules, rules);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_keymap_or_a_romaji_table_that_the_engine_cannot_follow_is_an_error() {
        let directory = scratch("unusable");
        let rejected = [
            ("[keymap.functions]\njump = [\"a\"]\n", "unknown function: jump"),
            ("[keymap.functions]\ncommit = [\"Ctrl-j\"]\n", "invalid key: Ctrl-j"),
            ("[keymap.functions]\ncommit = \"C-j\"\n", "expected a sequence"),
            (
                "[keymap.functions]\ncommit = [\"C-j\"]\nenter = [\"C-j\"]\n",
                "C-j is bound to more than one function in the same state",
            ),
            (
                "[keymap.conversion_points]\nSS = \"s\"\n",
                "too many characters in string",
            ),
            ("[romaji.rules]\n\"\" = \"ん\"\n", "a romaji rule has an empty input"),
            (
                "[romaji.rules]\nng = [\"ん\", \"g\"]\n",
                "a string or a table with `output` and `next`",
            ),
            (
                "[romaji.rules]\nng = { next = \"g\" }\n",
                "a string or a table with `output` and `next`",
            ),
        ];
        for (text, reason) in rejected {
            fs::write(directory.join("config.toml"), text).unwrap();
            let error = Settings::load(&directory).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::InvalidData, "{text}");
            assert!(error.to_string().contains(reason), "{text}: {error}");
        }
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
        fs::write(directory.join("personal.utf8"), "かんじ /感じ/(lua kanji)/\n").unwrap();
        fs::write(
            directory.join("good.lua"),
            "return { kanji = function() return '監事' end }",
        )
        .unwrap();
        fs::write(directory.join("broken.lua"), "return {").unwrap();
        let file = |path: PathBuf, lua: Option<&str>| DictionaryFile {
            path,
            encoding: None,
            lua: lua.map(PathBuf::from),
        };
        let settings = Settings {
            dictionaries: vec![
                file("base.utf8".into(), Some("broken.lua")),
                file("absent.utf8".into(), None),
                file(directory.join("personal.utf8"), Some("good.lua")),
            ],
            ..Settings::default()
        };
        static WARNINGS: Mutex<Vec<String>> = Mutex::new(Vec::new());
        let stack = settings
            .open_dictionaries(&directory, |warning| WARNINGS.lock().unwrap().push(warning))
            .0;
        assert_eq!(texts(&stack, "かんじ"), ["感じ", "監事", "漢字", "幹事"]);
        let warnings = WARNINGS.lock().unwrap();
        assert_eq!(warnings.len(), 3, "{warnings:?}");
        assert!(warnings[0].contains("base.utf8:2: "), "{warnings:?}");
        assert!(warnings[1].contains("broken.lua: "), "{warnings:?}");
        assert!(warnings[2].contains("absent.utf8: "), "{warnings:?}");
        fs::remove_dir_all(directory).unwrap();
    }
}

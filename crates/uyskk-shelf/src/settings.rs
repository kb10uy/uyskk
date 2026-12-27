use std::{
    fs,
    io::{self, ErrorKind},
    path::{Path, PathBuf},
};

use etcetera::base_strategy::{BaseStrategy, choose_base_strategy};
use serde::Deserialize;
use uyskk_core::{Behavior, CandidateList, Config, InputMode, RomajiTable, SelectionBackspace};
use uyskk_dictionary::{DictionaryStack, Katakana, SkkDictionary};
use uyskk_lua::LuaCode;
use uyskk_protocol::FrontendSettings;

use crate::{
    fetch,
    rule::{self, Rule},
};

#[derive(Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub dictionaries: Vec<DictionaryFile>,
    pub personal_dictionary: Option<PersonalFile>,
    pub rule: Option<String>,
    pub behavior: BehaviorSettings,
    pub view: ViewSettings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Hiragana,
    Katakana,
    HalfwidthKatakana,
    FullwidthAscii,
    Direct,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackspaceInSelection {
    #[default]
    Commit,
    Previous,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OkuriganaMatch {
    #[default]
    Precede,
    Strict,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Punctuation {
    #[default]
    Jp,
    En,
    JpEn,
    EnJp,
}

impl Punctuation {
    fn apply(self, romaji: &mut RomajiTable) {
        let (period, comma) = match self {
            Self::Jp => return,
            Self::En => ("．", "，"),
            Self::JpEn => ("。", "，"),
            Self::EnJp => ("．", "、"),
        };
        let rules = romaji.rules().filter_map(|(input, output, next)| {
            let mark = match output {
                "。" => period,
                "、" => comma,
                _ => return None,
            };
            Some((input.to_owned(), mark, next.to_owned()))
        });
        for (input, mark, next) in rules.collect::<Vec<_>>() {
            romaji.insert(&input, mark, &next);
        }
    }
}

#[derive(Debug, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct BehaviorSettings {
    pub initial_mode: Option<Mode>,
    pub auto_start_conversion: Vec<String>,
    pub commit_unique_candidate: bool,
    pub backspace_in_selection: BackspaceInSelection,
    pub delete_okuri_on_cancel: bool,
    pub okurigana_match: OkuriganaMatch,
    pub katakana_candidate: bool,
    pub learning: bool,
    pub punctuation: Punctuation,
}

impl Default for BehaviorSettings {
    fn default() -> Self {
        Self {
            initial_mode: None,
            auto_start_conversion: Vec::new(),
            commit_unique_candidate: false,
            backspace_in_selection: BackspaceInSelection::Commit,
            delete_okuri_on_cancel: false,
            okurigana_match: OkuriganaMatch::Precede,
            katakana_candidate: false,
            learning: true,
            punctuation: Punctuation::Jp,
        }
    }
}

#[derive(Debug, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct ViewSettings {
    pub candidate_inline: u32,
    pub candidate_page_size: u32,
    pub candidate_labels: Vec<String>,
    pub candidate_font: Option<String>,
    pub candidate_font_size: u32,
    pub candidate_max_width: u32,
    pub candidate_annotations: bool,
    pub chip_on_focus: bool,
    pub chip_on_mode_change: bool,
    pub chip_duration_ms: u32,
}

impl Default for ViewSettings {
    fn default() -> Self {
        let frontend = FrontendSettings::default();
        Self {
            candidate_inline: frontend.inline,
            candidate_page_size: frontend.page_size,
            candidate_labels: frontend.labels,
            candidate_font: None,
            candidate_font_size: frontend.candidate_font_size,
            candidate_max_width: frontend.candidate_max_width,
            candidate_annotations: frontend.candidate_annotations,
            chip_on_focus: frontend.chip_on_focus,
            chip_on_mode_change: frontend.chip_on_mode_change,
            chip_duration_ms: frontend.chip_duration,
        }
    }
}

#[derive(Debug, PartialEq, Eq, Deserialize)]
pub struct PersonalFile {
    pub path: PathBuf,
}

#[derive(Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct DictionaryFile {
    pub path: Option<PathBuf>,
    pub url: Option<String>,
    pub encoding: Option<String>,
    pub lua: Option<PathBuf>,
}

impl DictionaryFile {
    fn check(&self) -> Result<(), String> {
        match (&self.path, &self.url) {
            (Some(_), None) => Ok(()),
            (None, Some(url)) if !fetch::is_allowed(url) => Err(format!("{url}: only an `https` URL is fetched")),
            (None, Some(url)) if self.lua.is_some() => Err(format!("{url}: a dictionary with `url` cannot have `lua`")),
            (None, Some(_)) => Ok(()),
            _ => Err("a dictionary needs either `path` or `url`".to_owned()),
        }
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
    pub fn load(directory: &Path) -> io::Result<(Self, FrontendSettings)> {
        let path = directory.join("config.toml");
        let named = |kind: ErrorKind, reason: String| io::Error::new(kind, format!("{}: {reason}", path.display()));
        let settings: Self = match fs::read_to_string(&path) {
            Ok(text) => toml::from_str(&text).map_err(|error| named(ErrorKind::InvalidData, error.to_string()))?,
            Err(error) if error.kind() == ErrorKind::NotFound => Self::default(),
            Err(error) => return Err(named(error.kind(), error.to_string())),
        };
        for file in &settings.dictionaries {
            file.check().map_err(|reason| named(ErrorKind::InvalidData, reason))?;
        }
        let frontend = settings.frontend(directory)?;
        Ok((settings, frontend))
    }

    fn frontend(&self, directory: &Path) -> io::Result<FrontendSettings> {
        let Rule { keymap, mut romaji } = Rule::load(self.rule.as_deref().unwrap_or(rule::DEFAULT), directory)?;
        let Self { behavior, view, .. } = self;
        behavior.punctuation.apply(&mut romaji);
        let config = Config {
            romaji,
            keymap,
            candidate_list: CandidateList {
                inline: view.candidate_inline as usize,
                page_size: view.candidate_page_size as usize,
                labels: view.candidate_labels.clone(),
            },
            behavior: Behavior {
                auto_start_conversion: behavior.auto_start_conversion.clone(),
                commit_unique_candidate: behavior.commit_unique_candidate,
                backspace_in_selection: match behavior.backspace_in_selection {
                    BackspaceInSelection::Commit => SelectionBackspace::Commit,
                    BackspaceInSelection::Previous => SelectionBackspace::Previous,
                },
                delete_okuri_on_cancel: behavior.delete_okuri_on_cancel,
            },
        };
        Ok(FrontendSettings {
            chip_on_focus: view.chip_on_focus,
            initial_mode: behavior.initial_mode.map(|mode| match mode {
                Mode::Hiragana => InputMode::Hiragana,
                Mode::Katakana => InputMode::Katakana,
                Mode::HalfwidthKatakana => InputMode::HalfwidthKatakana,
                Mode::FullwidthAscii => InputMode::FullwidthAscii,
                Mode::Direct => InputMode::Direct,
            }),
            candidate_font: view.candidate_font.clone().unwrap_or_default(),
            candidate_font_size: view.candidate_font_size,
            candidate_max_width: view.candidate_max_width,
            candidate_annotations: view.candidate_annotations,
            chip_on_mode_change: view.chip_on_mode_change,
            chip_duration: view.chip_duration_ms,
            ..FrontendSettings::new(&config)
        })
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
    pub fn urls(&self) -> impl Iterator<Item = &str> {
        self.dictionaries.iter().filter_map(|file| file.url.as_deref())
    }

    pub fn open_dictionaries(&self, directories: &Directories, warn: fn(String)) -> (DictionaryStack, Vec<String>) {
        let directory = &directories.config;
        let mut stack = DictionaryStack::default();
        let mut unread = Vec::new();
        if self.behavior.katakana_candidate {
            stack.push(Katakana);
        }
        for file in &self.dictionaries {
            let (path, name) = match &file.url {
                Some(url) => (fetch::cache_path(&directories.cache, url), url.clone()),
                None => {
                    let path = directory.join(file.path.as_deref().unwrap_or(Path::new("")));
                    let name = path.display().to_string();
                    (path, name)
                }
            };
            if file.url.is_some() && !path.exists() {
                continue;
            }
            let loaded = SkkDictionary::load(&path, file.encoding.as_deref(), |line, reason| {
                warn(format!("{name}:{line}: {reason}"));
            });
            match loaded {
                Ok(mut dictionary) => {
                    dictionary.set_strict(self.behavior.okurigana_match == OkuriganaMatch::Strict);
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
                    let reason = format!("{name}: {error}");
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

    use uyskk_core::{Candidate, Dictionary, LookupKey, Okuri};

    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let directory = env::temp_dir().join(format!("uyskk-settings-test-{}-{name}", process::id()));
        fs::create_dir_all(directory.join("rules")).unwrap();
        directory
    }

    fn around(directory: &Path) -> Directories {
        Directories {
            config: directory.to_owned(),
            data: directory.join("data"),
            cache: directory.join("cache"),
        }
    }

    fn texts(stack: &DictionaryStack, stem: &str, okuri: Option<Okuri<'_>>) -> Vec<String> {
        let candidates = stack
            .lookup(&LookupKey {
                stem,
                okuri,
                numbers: &[],
            })
            .unwrap();
        candidates.into_iter().map(|Candidate { text, .. }| text).collect()
    }

    fn frontend(directory: &Path, config: &str) -> FrontendSettings {
        fs::write(directory.join("config.toml"), config).unwrap();
        Settings::load(directory).unwrap().1
    }

    #[test]
    fn a_missing_file_means_no_dictionaries_and_the_defaults_of_the_engine() {
        let directory = scratch("missing");
        let loaded = Settings::load(&directory).unwrap();
        assert_eq!(loaded, (Settings::default(), FrontendSettings::default()));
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
            "[[dictionaries]]\n",
            "url = \"https://example.com/SKK-JISYO.L.gz\"\n",
            "encoding = \"euc-jp\"\n",
            "[personal_dictionary]\n",
            "path = \"learned.dic\"\n",
        );
        fs::write(directory.join("config.toml"), text).unwrap();
        let (settings, frontend) = Settings::load(&directory).unwrap();
        assert_eq!(frontend, FrontendSettings::default());
        let expected = [
            DictionaryFile {
                path: Some("C:/dictionaries/SKK-JISYO.L".into()),
                encoding: Some("euc-jp".to_owned()),
                ..DictionaryFile::default()
            },
            DictionaryFile {
                path: Some("personal.utf8".into()),
                lua: Some("personal.lua".into()),
                ..DictionaryFile::default()
            },
            DictionaryFile {
                url: Some("https://example.com/SKK-JISYO.L.gz".to_owned()),
                encoding: Some("euc-jp".to_owned()),
                ..DictionaryFile::default()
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
    fn the_view_reaches_the_frontend() {
        let directory = scratch("view");
        let expected = FrontendSettings {
            inline: 0,
            ..FrontendSettings::default()
        };
        assert_eq!(frontend(&directory, "[view]\ncandidate_inline = 0\n"), expected);
        let text = concat!(
            "[view]\n",
            "candidate_page_size = 9\n",
            "candidate_labels = [\"123456789\"]\n",
            "candidate_font = \"Meiryo UI\"\n",
            "candidate_font_size = 20\n",
            "candidate_max_width = 480\n",
            "candidate_annotations = false\n",
            "chip_on_focus = false\n",
            "chip_on_mode_change = false\n",
            "chip_duration_ms = 800\n",
        );
        let expected = FrontendSettings {
            page_size: 9,
            labels: vec!["123456789".to_owned()],
            candidate_font: "Meiryo UI".to_owned(),
            candidate_font_size: 20,
            candidate_max_width: 480,
            candidate_annotations: false,
            chip_on_focus: false,
            chip_on_mode_change: false,
            chip_duration: 800,
            ..FrontendSettings::default()
        };
        assert_eq!(frontend(&directory, text), expected);
        fs::write(directory.join("config.toml"), "[view]\ncandidate_inline = -1\n").unwrap();
        assert_eq!(Settings::load(&directory).unwrap_err().kind(), ErrorKind::InvalidData);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn the_behavior_reaches_the_frontend_and_the_dictionaries() {
        let directory = scratch("behavior");
        let text = concat!(
            "[behavior]\n",
            "initial_mode = \"halfwidth_katakana\"\n",
            "auto_start_conversion = [\"を\", \"、\"]\n",
            "commit_unique_candidate = true\n",
            "backspace_in_selection = \"previous\"\n",
            "delete_okuri_on_cancel = true\n",
            "okurigana_match = \"strict\"\n",
            "katakana_candidate = true\n",
            "learning = false\n",
        );
        let expected = FrontendSettings {
            behavior: Behavior {
                auto_start_conversion: vec!["を".to_owned(), "、".to_owned()],
                commit_unique_candidate: true,
                backspace_in_selection: SelectionBackspace::Previous,
                delete_okuri_on_cancel: true,
            },
            initial_mode: Some(InputMode::HalfwidthKatakana),
            ..FrontendSettings::default()
        };
        assert_eq!(frontend(&directory, text), expected);
        let settings = Settings::load(&directory).unwrap().0;
        assert!(!settings.behavior.learning);

        fs::write(directory.join("base.utf8"), "おおk /大/[く/多/]/[き/巨/]/\n").unwrap();
        let open = |behavior: &str| {
            let text = format!("[[dictionaries]]\npath = \"base.utf8\"\n[behavior]\n{behavior}");
            fs::write(directory.join("config.toml"), text).unwrap();
            let settings = Settings::load(&directory).unwrap().0;
            let opened = settings.open_dictionaries(&around(&directory), |warning| panic!("{warning}"));
            opened.0
        };
        let okuri = Some(Okuri {
            consonant: 'k',
            kana: "く",
        });
        let plain = open("");
        assert_eq!(texts(&plain, "おお", okuri), ["多", "大", "巨"]);
        assert_eq!(texts(&plain, "てすと", None), [""; 0]);
        let switched = open("okurigana_match = \"strict\"\nkatakana_candidate = true\n");
        assert_eq!(texts(&switched, "おお", okuri), ["多", "大"]);
        assert_eq!(texts(&switched, "てすと", None), ["テスト"]);

        for text in [
            "initial_mode = \"kana\"\n",
            "punctuation = \"jp-en\"\n",
            "learning = 1\n",
        ] {
            fs::write(directory.join("config.toml"), format!("[behavior]\n{text}")).unwrap();
            let error = Settings::load(&directory).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::InvalidData, "{text}");
            assert!(error.to_string().contains("config.toml: "), "{error}");
        }
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn the_rule_that_is_named_reaches_the_frontend_whole() {
        let directory = scratch("rule");
        let text = concat!(
            "include = [\"default\"]\n",
            "[romaji]\n",
            "remove = [\"zl\"]\n",
            "[romaji.rules]\n",
            "\";\" = \"っ\"\n",
            "ng = { output = \"ん\", next = \"g\" }\n",
            "[keymap.functions]\n",
            "hiragana_mode = [\"Henkan\"]\n",
            "direct_mode = [\"l\", \"Muhenkan\"]\n",
            "[keymap.conversion_points]\n",
            "\"+\" = \";\"\n",
        );
        fs::write(directory.join("rules").join("mine.toml"), text).unwrap();
        let settings = frontend(&directory, "rule = \"mine\"\n");
        let defaults = FrontendSettings::default();
        let keys = |name: &str| {
            settings
                .functions
                .iter()
                .find(|(function, _)| function == name)
                .unwrap()
        };
        assert_eq!(keys("hiragana_mode").1, ["Henkan"]);
        assert_eq!(keys("direct_mode").1, ["Muhenkan", "l"]);
        assert_eq!(keys("commit").1, ["C-j"]);
        assert_eq!(settings.functions.len(), defaults.functions.len());
        assert_eq!(settings.conversion_points.len(), defaults.conversion_points.len() + 1);
        assert!(settings.conversion_points.contains(&('+', ';')));
        assert_eq!(settings.rules.len(), defaults.rules.len());
        let rule = |input: &str| settings.rules.iter().find(|rule| rule.input == input);
        assert_eq!(rule("zl"), None);
        assert_eq!(rule(";").unwrap().output, "っ");
        assert_eq!(rule("ng").unwrap().next, "g");
        settings.config().unwrap();

        fs::write(directory.join("config.toml"), "rule = \"absent\"\n").unwrap();
        let error = Settings::load(&directory).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidData);
        assert!(error.to_string().contains("absent.toml: "), "{error}");
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn punctuation_replaces_the_marks_that_the_rule_writes() {
        let directory = scratch("punctuation");
        let text = "include = [\"default\"]\n[romaji.rules]\n\"z.\" = \"。\"\n\"z,\" = \"・\"\n";
        fs::write(directory.join("rules").join("mine.toml"), text).unwrap();
        let rows = [
            ("jp", ["、", "。", "。", "・"]),
            ("en", ["，", "．", "．", "・"]),
            ("jp_en", ["，", "。", "。", "・"]),
            ("en_jp", ["、", "．", "．", "・"]),
        ];
        for (style, expected) in rows {
            let config = format!("rule = \"mine\"\n[behavior]\npunctuation = \"{style}\"\n");
            let settings = frontend(&directory, &config);
            let output = |input: &str| {
                let rule = settings.rules.iter().find(|rule| rule.input == input).unwrap();
                rule.output.as_str()
            };
            assert_eq!([",", ".", "z.", "z,"].map(output), expected, "{style}");
        }
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_malformed_file_is_an_error() {
        let directory = scratch("malformed");
        fs::write(directory.join("config.toml"), "[[dictionaries]]\nencoding = 1\n").unwrap();
        let error = Settings::load(&directory).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidData);
        assert!(error.to_string().contains("config.toml: "), "{error}");
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_dictionary_has_a_path_or_a_url_that_can_be_fetched() {
        let directory = scratch("source");
        let rejected = [
            ("encoding = \"utf-8\"\n", "a dictionary needs either `path` or `url`"),
            (
                "path = \"base.dic\"\nurl = \"https://example.com/base.dic\"\n",
                "a dictionary needs either `path` or `url`",
            ),
            (
                "url = \"http://example.com/base.dic\"\n",
                "http://example.com/base.dic: only an `https` URL is fetched",
            ),
            ("url = \"base.dic\"\n", "base.dic: only an `https` URL is fetched"),
            (
                "url = \"https://example.com/base.dic\"\nlua = \"base.lua\"\n",
                "https://example.com/base.dic: a dictionary with `url` cannot have `lua`",
            ),
        ];
        for (text, reason) in rejected {
            fs::write(directory.join("config.toml"), format!("[[dictionaries]]\n{text}")).unwrap();
            let error = Settings::load(&directory).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::InvalidData, "{text}");
            assert!(
                error.to_string().ends_with(&format!("config.toml: {reason}")),
                "{error}"
            );
        }
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_dictionary_with_a_url_is_read_from_the_cache_once_it_is_there() {
        let directory = scratch("cached");
        let url = "https://example.com/dict/SKK-JISYO.test.gz";
        let text = format!("[[dictionaries]]\npath = \"base.utf8\"\n[[dictionaries]]\nurl = \"{url}\"\n");
        fs::write(directory.join("config.toml"), text).unwrap();
        fs::write(directory.join("base.utf8"), "かんじ /漢字/\n").unwrap();
        let settings = Settings::load(&directory).unwrap().0;
        assert_eq!(settings.urls().collect::<Vec<_>>(), [url]);
        let directories = around(&directory);
        let (stack, unread) = settings.open_dictionaries(&directories, |warning| panic!("{warning}"));
        assert_eq!(texts(&stack, "かんじ", None), ["漢字"]);
        assert_eq!(unread, [""; 0]);

        let cache = fetch::cache_path(&directories.cache, url);
        fs::create_dir_all(cache.parent().unwrap()).unwrap();
        fs::write(cache, "かんじ /感じ/\nbroken\n").unwrap();
        static WARNINGS: Mutex<Vec<String>> = Mutex::new(Vec::new());
        let (stack, unread) =
            settings.open_dictionaries(&directories, |warning| WARNINGS.lock().unwrap().push(warning));
        assert_eq!(texts(&stack, "かんじ", None), ["感じ", "漢字"]);
        assert_eq!(unread, [""; 0]);
        let warnings = WARNINGS.lock().unwrap();
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(warnings[0].starts_with(&format!("{url}:2: ")), "{warnings:?}");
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
            path: Some(path),
            lua: lua.map(PathBuf::from),
            ..DictionaryFile::default()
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
            .open_dictionaries(&around(&directory), |warning| WARNINGS.lock().unwrap().push(warning))
            .0;
        assert_eq!(texts(&stack, "かんじ", None), ["感じ", "監事", "漢字", "幹事"]);
        let warnings = WARNINGS.lock().unwrap();
        assert_eq!(warnings.len(), 3, "{warnings:?}");
        assert!(warnings[0].contains("base.utf8:2: "), "{warnings:?}");
        assert!(warnings[1].contains("broken.lua: "), "{warnings:?}");
        assert!(warnings[2].contains("absent.utf8: "), "{warnings:?}");
        fs::remove_dir_all(directory).unwrap();
    }
}

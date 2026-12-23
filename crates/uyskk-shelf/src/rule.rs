use std::{
    collections::{BTreeMap, HashMap},
    fs,
    io::{self, ErrorKind},
    path::Path,
};

use serde::Deserialize;
use uyskk_core::{Config, Function, KeyEvent, Keymap, RomajiTable};

pub const DEFAULT: &str = "default";

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct RuleFile {
    include: Vec<String>,
    keymap: KeymapSettings,
    romaji: RomajiSettings,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct KeymapSettings {
    functions: BTreeMap<String, Vec<String>>,
    conversion_points: BTreeMap<char, char>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct RomajiSettings {
    remove: Vec<String>,
    rules: BTreeMap<String, RuleSettings>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged, expecting = "a string or a table with `output` and `next`")]
enum RuleSettings {
    Output(String),
    Continued {
        output: String,
        #[serde(default)]
        next: String,
    },
}

fn invalid(reason: impl ToString) -> io::Error {
    io::Error::new(ErrorKind::InvalidData, reason.to_string())
}

pub struct Rule {
    pub keymap: Keymap,
    pub romaji: RomajiTable,
}

impl Rule {
    pub fn load(name: &str, directory: &Path) -> io::Result<Self> {
        let mut rule = Self {
            keymap: Keymap::empty(),
            romaji: RomajiTable::empty(),
        };
        rule.include(name, directory, &mut Vec::new())?;
        Ok(rule)
    }

    fn include(&mut self, name: &str, directory: &Path, including: &mut Vec<String>) -> io::Result<()> {
        if name == DEFAULT {
            self.add_defaults();
            return Ok(());
        }
        let path = directory.join("rules").join(format!("{name}.toml"));
        let named = |reason: String| invalid(format!("{}: {reason}", path.display()));
        if including.iter().any(|other| other == name) {
            return Err(named("the rule includes itself".to_owned()));
        }
        let text = fs::read_to_string(&path).map_err(|error| named(error.to_string()))?;
        let file: RuleFile = toml::from_str(&text).map_err(|error| named(error.to_string()))?;
        including.push(name.to_owned());
        for parent in &file.include {
            self.include(parent, directory, including)?;
        }
        including.pop();
        self.apply(&file).map_err(|error| named(error.to_string()))
    }

    fn add_defaults(&mut self) {
        let defaults = Config::default();
        for function in Function::ALL {
            for key in defaults.keymap.keys(function) {
                self.keymap.bind(key, function);
            }
        }
        for (key, romaji) in defaults.keymap.conversion_points() {
            self.keymap.set_conversion_point(key, romaji);
        }
        for (input, output, next) in defaults.romaji.rules() {
            self.romaji.insert(input, output, next);
        }
    }

    fn apply(&mut self, file: &RuleFile) -> io::Result<()> {
        for input in &file.romaji.remove {
            self.romaji.remove(input);
        }
        for (input, rule) in &file.romaji.rules {
            if input.is_empty() {
                return Err(invalid("a romaji rule has an empty input"));
            }
            let (output, next) = match rule {
                RuleSettings::Output(output) => (output, ""),
                RuleSettings::Continued { output, next } => (output, next.as_str()),
            };
            self.romaji.insert(input, output, next);
        }

        let mut bindings = Vec::new();
        for (name, keys) in &file.keymap.functions {
            let function: Function = name.parse().map_err(invalid)?;
            self.keymap.unbind(function);
            for token in keys {
                bindings.push((token, token.parse::<KeyEvent>().map_err(invalid)?, function));
            }
        }
        let mut bound: HashMap<KeyEvent, Vec<Function>> = HashMap::new();
        for (token, key, function) in bindings {
            let functions = bound.entry(key).or_default();
            if functions
                .iter()
                .any(|&other| other != function && other.overlaps(function))
            {
                return Err(invalid(format!(
                    "{token} is bound to more than one function in the same state"
                )));
            }
            functions.push(function);
            self.keymap.bind(key, function);
        }
        for (key, romaji) in &file.keymap.conversion_points {
            self.keymap.set_conversion_point(*key, *romaji);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::{env, path::PathBuf, process};

    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let directory = env::temp_dir().join(format!("uyskk-rule-test-{}-{name}", process::id()));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(directory.join("rules")).unwrap();
        directory
    }

    fn write(directory: &Path, name: &str, text: &str) {
        fs::write(directory.join("rules").join(format!("{name}.toml")), text).unwrap();
    }

    fn key(token: &str) -> KeyEvent {
        token.parse().unwrap()
    }

    fn kana(rule: &Rule, input: &str) -> String {
        let mut pending = String::new();
        let mut output: String = input.chars().map(|ch| rule.romaji.feed(&mut pending, ch)).collect();
        output.push_str(&pending);
        output
    }

    #[test]
    fn the_default_rule_is_the_configuration_of_the_engine() {
        let directory = scratch("default");
        write(&directory, "default", "[romaji.rules]\nka = \"x\"\n");
        let rule = Rule::load("default", &directory).unwrap();
        let defaults = Config::default();
        assert_eq!(rule.romaji.rules().count(), defaults.romaji.rules().count());
        assert_eq!(kana(&rule, "gakkou"), "がっこう");
        for function in Function::ALL {
            let keys = |keymap: &Keymap| {
                let mut keys: Vec<String> = keymap.keys(function).map(|key| key.to_string()).collect();
                keys.sort_unstable();
                keys
            };
            assert_eq!(keys(&rule.keymap), keys(&defaults.keymap), "{function:?}");
        }
        assert_eq!(rule.keymap.conversion_points().count(), 23);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_rule_that_spells_out_the_defaults_is_the_default_rule() {
        let directory = scratch("spelled");
        let defaults = Config::default();
        let keys = |keymap: &Keymap, function: Function| {
            let mut keys: Vec<String> = keymap.keys(function).map(|key| key.to_string()).collect();
            keys.sort_unstable();
            keys
        };
        let mut text = String::from("[keymap.functions]\n");
        for function in Function::ALL {
            let tokens: Vec<String> = keys(&defaults.keymap, function)
                .iter()
                .map(|token| format!("{token:?}"))
                .collect();
            text.push_str(&format!("{} = [{}]\n", function.name(), tokens.join(", ")));
        }
        write(&directory, "spelled", &text);
        let rule = Rule::load("spelled", &directory).unwrap();
        for function in Function::ALL {
            assert_eq!(
                keys(&rule.keymap, function),
                keys(&defaults.keymap, function),
                "{function:?}"
            );
        }
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_rule_changes_what_it_includes() {
        let directory = scratch("include");
        let text = concat!(
            "include = [\"default\"]\n",
            "[romaji]\n",
            "remove = [\"zl\", \"absent\"]\n",
            "[romaji.rules]\n",
            "kk = \"きん\"\n",
            "\";\" = \"っ\"\n",
            "ng = { output = \"ん\", next = \"g\" }\n",
            "[keymap.functions]\n",
            "toggle_kana = [\"[\"]\n",
            "purge_candidate = []\n",
            "next_candidate = [\"SPC\", \"TAB\"]\n",
            "[keymap.conversion_points]\n",
            "\"+\" = \";\"\n",
        );
        write(&directory, "azik", text);
        let rule = Rule::load("azik", &directory).unwrap();
        assert_eq!(kana(&rule, "kka;ngo"), "きんあっんご");
        assert_eq!(kana(&rule, "zl"), "l");
        assert_eq!(kana(&rule, "zh"), "←");
        let bound = [
            ("[", &[Function::ToggleKana][..]),
            ("q", &[]),
            ("X", &[]),
            ("SPC", &[Function::NextCandidate]),
            ("TAB", &[Function::NextCandidate]),
            ("C-j", &[Function::Commit]),
        ];
        for (token, functions) in bound {
            assert_eq!(rule.keymap.functions(&key(token)), functions, "{token}");
        }
        assert_eq!(rule.keymap.conversion_point('+'), Some(';'));
        assert_eq!(rule.keymap.conversion_point('K'), Some('k'));

        write(
            &directory,
            "mine",
            "include = [\"azik\"]\n[romaji.rules]\nkk = \"っk\"\n[keymap.functions]\ncancel = [\"[\"]\n",
        );
        let rule = Rule::load("mine", &directory).unwrap();
        assert_eq!(kana(&rule, "kk;"), "っkっ");
        assert_eq!(rule.keymap.functions(&key("[")), [Function::Cancel]);
        assert_eq!(rule.keymap.functions(&key("C-g")), []);
        assert_eq!(rule.keymap.keys(Function::ToggleKana).count(), 0);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_rule_that_includes_nothing_has_only_what_it_defines() {
        let directory = scratch("bare");
        write(
            &directory,
            "bare",
            "[romaji.rules]\na = \"あ\"\n[keymap.functions]\ncommit = [\"RET\"]\n",
        );
        let rule = Rule::load("bare", &directory).unwrap();
        assert_eq!(kana(&rule, "aka"), "あkあ");
        assert_eq!(rule.keymap.functions(&key("RET")), [Function::Commit]);
        assert_eq!(rule.keymap.functions(&key("C-j")), []);
        assert_eq!(rule.keymap.conversion_points().count(), 0);

        write(&directory, "late", "include = [\"bare\", \"default\"]\n");
        let rule = Rule::load("late", &directory).unwrap();
        assert_eq!(kana(&rule, "aka"), "あか");
        assert_eq!(rule.keymap.functions(&key("RET")), [Function::Enter]);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_rule_that_cannot_be_followed_is_an_error_that_names_its_file() {
        let directory = scratch("rejected");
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
            ("include = [\"broken\"]\n", "the rule includes itself"),
            ("include = [\"absent\"]\n", "absent.toml: "),
        ];
        for (text, reason) in rejected {
            write(&directory, "broken", text);
            let error = Rule::load("broken", &directory).err().unwrap();
            assert_eq!(error.kind(), ErrorKind::InvalidData, "{text}");
            let message = error.to_string();
            assert!(message.contains(reason), "{text}: {message}");
            assert!(message.contains(".toml: "), "{text}: {message}");
        }
        let error = Rule::load("absent", &directory).err().unwrap();
        assert_eq!(error.kind(), ErrorKind::InvalidData);

        write(
            &directory,
            "shared",
            "include = [\"default\"]\n[keymap.functions]\nnext_page = [\"TAB\"]\ncomplete = [\"TAB\"]\n",
        );
        let rule = Rule::load("shared", &directory).unwrap();
        assert_eq!(
            rule.keymap.functions(&key("TAB")),
            [Function::Complete, Function::NextPage]
        );
        fs::remove_dir_all(directory).unwrap();
    }
}

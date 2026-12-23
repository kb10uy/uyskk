use std::{error::Error, fmt, str::FromStr};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Key {
    Char(char),
    Space,
    Enter,
    Tab,
    Backspace,
    Delete,
    Escape,
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    PageUp,
    PageDown,
    Henkan,
    Muhenkan,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Modifiers {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct KeyEvent {
    pub key: Key,
    pub modifiers: Modifiers,
}

impl KeyEvent {
    pub fn new(key: Key) -> Self {
        Self {
            key,
            modifiers: Modifiers::default(),
        }
    }

    pub fn ctrl(key: Key) -> Self {
        Self {
            key,
            modifiers: Modifiers {
                ctrl: true,
                ..Modifiers::default()
            },
        }
    }

    pub fn shift(key: Key) -> Self {
        Self {
            key,
            modifiers: Modifiers {
                shift: true,
                ..Modifiers::default()
            },
        }
    }

    pub(crate) fn text(&self) -> Option<char> {
        match self.key {
            Key::Char(ch) if !self.modifiers.ctrl && !self.modifiers.alt => Some(ch),
            Key::Space if self.modifiers == Modifiers::default() => Some(' '),
            _ => None,
        }
    }
}

impl From<Key> for KeyEvent {
    fn from(key: Key) -> Self {
        Self::new(key)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseKeyError(String);

impl fmt::Display for ParseKeyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid key: {}", self.0)
    }
}

impl Error for ParseKeyError {}

impl FromStr for KeyEvent {
    type Err = ParseKeyError;

    fn from_str(token: &str) -> Result<Self, Self::Err> {
        let mut modifiers = Modifiers::default();
        let mut name = token;
        loop {
            let mut chars = name.chars();
            let flag = match (chars.next(), chars.next(), chars.next()) {
                (Some('S'), Some('-'), Some(_)) => &mut modifiers.shift,
                (Some('C'), Some('-'), Some(_)) => &mut modifiers.ctrl,
                (Some('A'), Some('-'), Some(_)) => &mut modifiers.alt,
                _ => break,
            };
            *flag = true;
            name = &name[2..];
        }

        let key = match name {
            "SPC" => Key::Space,
            "RET" => Key::Enter,
            "TAB" => Key::Tab,
            "DEL" => Key::Backspace,
            "ESC" => Key::Escape,
            "Delete" => Key::Delete,
            "Left" => Key::Left,
            "Right" => Key::Right,
            "Up" => Key::Up,
            "Down" => Key::Down,
            "Home" => Key::Home,
            "End" => Key::End,
            "PageUp" => Key::PageUp,
            "PageDown" => Key::PageDown,
            "Henkan" => Key::Henkan,
            "Muhenkan" => Key::Muhenkan,
            _ => {
                let mut chars = name.chars();
                match (chars.next(), chars.next()) {
                    (Some(ch), None) if !modifiers.shift => Key::Char(ch),
                    _ => return Err(ParseKeyError(token.to_owned())),
                }
            }
        };
        Ok(Self { key, modifiers })
    }
}

impl fmt::Display for KeyEvent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Modifiers { shift, ctrl, alt } = self.modifiers;
        for (held, prefix) in [(ctrl, "C-"), (alt, "A-"), (shift, "S-")] {
            if held {
                f.write_str(prefix)?;
            }
        }
        f.write_str(match self.key {
            Key::Char(ch) => return write!(f, "{ch}"),
            Key::Space => "SPC",
            Key::Enter => "RET",
            Key::Tab => "TAB",
            Key::Backspace => "DEL",
            Key::Escape => "ESC",
            Key::Delete => "Delete",
            Key::Left => "Left",
            Key::Right => "Right",
            Key::Up => "Up",
            Key::Down => "Down",
            Key::Home => "Home",
            Key::End => "End",
            Key::PageUp => "PageUp",
            Key::PageDown => "PageDown",
            Key::Henkan => "Henkan",
            Key::Muhenkan => "Muhenkan",
        })
    }
}

pub fn parse_key_sequence(sequence: &str) -> Result<Vec<KeyEvent>, ParseKeyError> {
    sequence.split_whitespace().map(str::parse).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_characters_and_named_keys() {
        assert_eq!("a".parse(), Ok(KeyEvent::new(Key::Char('a'))));
        assert_eq!("A".parse(), Ok(KeyEvent::new(Key::Char('A'))));
        assert_eq!("-".parse(), Ok(KeyEvent::new(Key::Char('-'))));
        assert_eq!("あ".parse(), Ok(KeyEvent::new(Key::Char('あ'))));
        assert_eq!("SPC".parse(), Ok(KeyEvent::new(Key::Space)));
        assert_eq!("DEL".parse(), Ok(KeyEvent::new(Key::Backspace)));
        assert_eq!("Delete".parse(), Ok(KeyEvent::new(Key::Delete)));
        assert_eq!("Henkan".parse(), Ok(KeyEvent::new(Key::Henkan)));
        assert_eq!("Muhenkan".parse(), Ok(KeyEvent::new(Key::Muhenkan)));
    }

    #[test]
    fn parses_modifiers() {
        assert_eq!("C-j".parse(), Ok(KeyEvent::ctrl(Key::Char('j'))));
        assert_eq!("C--".parse(), Ok(KeyEvent::ctrl(Key::Char('-'))));
        assert_eq!(
            "C-A-S-SPC".parse(),
            Ok(KeyEvent {
                key: Key::Space,
                modifiers: Modifiers {
                    shift: true,
                    ctrl: true,
                    alt: true,
                },
            })
        );
    }

    #[test]
    fn keys_are_written_as_the_tokens_that_parse_to_them() {
        let tokens = [
            "a",
            "A",
            "-",
            "あ",
            "SPC",
            "RET",
            "TAB",
            "DEL",
            "ESC",
            "Delete",
            "Left",
            "Right",
            "Up",
            "Down",
            "Home",
            "End",
            "PageUp",
            "PageDown",
            "Henkan",
            "Muhenkan",
            "C-j",
            "C--",
            "A-x",
            "S-TAB",
            "C-A-S-SPC",
        ];
        for token in tokens {
            assert_eq!(token.parse::<KeyEvent>().unwrap().to_string(), token);
        }
    }

    #[test]
    fn rejects_unknown_tokens() {
        assert!("".parse::<KeyEvent>().is_err());
        assert!("ab".parse::<KeyEvent>().is_err());
        assert!("X-a".parse::<KeyEvent>().is_err());
        assert!("C-".parse::<KeyEvent>().is_err());
        assert!("S-a".parse::<KeyEvent>().is_err());
        assert!("C-S-a".parse::<KeyEvent>().is_err());
    }

    #[test]
    fn parses_sequences() {
        assert_eq!(
            parse_key_sequence("K a SPC C-j"),
            Ok(vec![
                KeyEvent::new(Key::Char('K')),
                KeyEvent::new(Key::Char('a')),
                KeyEvent::new(Key::Space),
                KeyEvent::ctrl(Key::Char('j')),
            ])
        );
        assert_eq!(parse_key_sequence(""), Ok(Vec::new()));
        assert!(parse_key_sequence("a bc").is_err());
    }

    #[test]
    fn text_excludes_shortcuts() {
        assert_eq!(KeyEvent::new(Key::Char('a')).text(), Some('a'));
        assert_eq!(KeyEvent::new(Key::Space).text(), Some(' '));
        assert_eq!(KeyEvent::ctrl(Key::Char('a')).text(), None);
        assert_eq!("S-SPC".parse::<KeyEvent>().unwrap().text(), None);
        assert_eq!(KeyEvent::new(Key::Enter).text(), None);
    }
}

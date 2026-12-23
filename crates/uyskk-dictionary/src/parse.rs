use std::fmt::{self, Write};

use uyskk_core::Candidate;

#[derive(Default)]
pub struct Entry {
    pub candidates: Vec<Candidate>,
    pub blocks: Vec<(String, Vec<Candidate>)>,
}

fn write_text(f: &mut fmt::Formatter<'_>, text: &str) -> fmt::Result {
    let plain = !text.contains(['/', ';', '\n', '\r'])
        && !text.starts_with(['[', ']'])
        && literal(text).is_ok_and(|read| read.as_deref() == Some(text));
    if plain {
        return f.write_str(text);
    }
    f.write_str("(concat \"")?;
    for c in text.chars() {
        match c {
            '\\' | '"' => write!(f, "\\{c}")?,
            '/' | ';' | '\n' | '\r' => write!(f, "\\{:03o}", u32::from(c))?,
            _ => f.write_char(c)?,
        }
    }
    f.write_str("\")")
}

fn write_candidates(f: &mut fmt::Formatter<'_>, candidates: &[Candidate]) -> fmt::Result {
    for candidate in candidates {
        match candidate.source {
            Some(_) => f.write_str(&candidate.text)?,
            None => write_text(f, &candidate.text)?,
        }
        if let Some(annotation) = &candidate.annotation {
            f.write_char(';')?;
            write_text(f, annotation)?;
        }
        f.write_char('/')?;
    }
    Ok(())
}

impl fmt::Display for Entry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_char('/')?;
        write_candidates(f, &self.candidates)?;
        for (kana, candidates) in &self.blocks {
            write!(f, "[{kana}/")?;
            write_candidates(f, candidates)?;
            f.write_str("]/")?;
        }
        Ok(())
    }
}

type ParseResult<T> = Result<T, &'static str>;

pub fn entry(line: &str) -> ParseResult<(&str, Entry)> {
    let (key, values) = line.split_once([' ', '\t']).ok_or("missing separator")?;
    if key.is_empty() {
        return Err("empty key");
    }
    let values = values
        .trim_start()
        .strip_prefix('/')
        .and_then(|s| s.strip_suffix('/'))
        .ok_or("expected slash-delimited candidates")?;
    let mut entry = Entry::default();
    let mut fields = values.split('/');
    while let Some(field) = fields.next() {
        if let Some(kana) = field.strip_prefix('[').filter(|s| !s.is_empty() && !s.ends_with(']')) {
            let mut block = Vec::new();
            loop {
                let field = fields.next().ok_or("unterminated okurigana block")?;
                if field == "]" {
                    break;
                }
                push_candidate(field, &mut block)?;
            }
            entry.blocks.push((kana.to_owned(), block));
        } else {
            push_candidate(field, &mut entry.candidates)?;
        }
    }
    Ok((key, entry))
}

fn push_candidate(field: &str, candidates: &mut Vec<Candidate>) -> ParseResult<()> {
    let (text, annotation) = field.split_once(';').unwrap_or((field, ""));
    if text.is_empty() {
        return Err("empty candidate");
    }
    let (text, source) = match call(text)? {
        Some(_) => (text.to_owned(), Some(text.to_owned())),
        None => match literal(text)? {
            Some(text) => (text, None),
            None => return Ok(()),
        },
    };
    let annotation = literal(annotation)?.filter(|s| !s.is_empty());
    candidates.push(Candidate {
        text,
        annotation,
        source,
    });
    Ok(())
}

/// The function and the arguments of a `(lua …)` call.
pub fn call(value: &str) -> ParseResult<Option<(&str, Vec<String>)>> {
    let Some(body) = value
        .strip_prefix("(lua")
        .and_then(|s| s.strip_suffix(')'))
        .filter(|s| s.starts_with(char::is_whitespace))
    else {
        return Ok(None);
    };
    let body = body.trim_start();
    let (function, arguments) = body.split_once(char::is_whitespace).unwrap_or((body, ""));
    let identifier = function.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && function.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    if !identifier {
        return Ok(None);
    }
    Ok(strings(arguments)?.map(|arguments| (function, arguments)))
}

fn literal(value: &str) -> ParseResult<Option<String>> {
    let Some(args) = value
        .strip_prefix("(concat")
        .and_then(|s| s.strip_suffix(')'))
        .filter(|s| s.is_empty() || s.starts_with([' ', '"']))
    else {
        return Ok((!is_lisp(value)).then(|| value.to_owned()));
    };
    Ok(strings(args)?.map(|strings| strings.concat()).filter(|s| !s.is_empty()))
}

fn strings(args: &str) -> ParseResult<Option<Vec<String>>> {
    let mut args = args.trim();
    let mut strings = Vec::new();
    while !args.is_empty() {
        let Some(string) = args.strip_prefix('"') else {
            return Ok(None);
        };
        let mut result = String::new();
        let mut chars = string.chars();
        loop {
            match chars.next().ok_or("unterminated concat string")? {
                '"' => break,
                '\\' => match chars.next().ok_or("missing escape")? {
                    c @ ('\\' | '"') => result.push(c),
                    c @ '0'..='7' => {
                        let mut code = c.to_digit(8).unwrap();
                        for _ in 0..2 {
                            let Some(digit) = chars.as_str().chars().next().and_then(|c| c.to_digit(8)) else {
                                break;
                            };
                            chars.next();
                            code = code * 8 + digit;
                        }
                        result.push(char::from_u32(code).unwrap());
                    }
                    _ => return Err("unsupported concat escape"),
                },
                c => result.push(c),
            }
        }
        strings.push(result);
        args = chars.as_str().trim_start();
    }
    Ok(Some(strings))
}

fn is_lisp(value: &str) -> bool {
    let Some(body) = value.strip_prefix('(').and_then(|s| s.strip_suffix(')')) else {
        return false;
    };
    let (symbol, args) = body.split_once(char::is_whitespace).unwrap_or((body, ""));
    symbol.starts_with(|c: char| c.is_ascii_lowercase())
        && symbol
            .chars()
            .all(|c| c.is_ascii_graphic() && !matches!(c, '(' | ')' | '"'))
        && (symbol.contains('-') || !args.trim().is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_concat_drops_lisp_and_keeps_other_parentheses() {
        let line = concat!(
            r#"io /(concat "I\057" "O");(concat "a\073b\\\"")/(concat (foo))/(skk-today)/(lua today "x")/"#,
            r#"(T_T);(for) all/(株)/(c)/(#)/(x);(skk-today)/"#,
        );
        let (_, entry) = entry(line).unwrap();
        let texts: Vec<_> = entry.candidates.iter().map(|c| c.text.as_str()).collect();
        assert_eq!(
            texts,
            ["I/O", r#"(lua today "x")"#, "(T_T)", "(株)", "(c)", "(#)", "(x)"]
        );
        assert_eq!(entry.candidates[0].annotation.as_deref(), Some("a;b\\\""));
        assert_eq!(entry.candidates[1].source.as_deref(), Some(r#"(lua today "x")"#));
        assert_eq!(entry.candidates[2].annotation.as_deref(), Some("(for) all"));
        assert_eq!(entry.candidates[6].annotation, None);
    }

    #[test]
    fn reads_lua_calls_with_string_arguments() {
        assert_eq!(
            call(r#"(lua today "%d\057%m" "")"#),
            Ok(Some(("today", vec!["%d/%m".to_owned(), String::new()])))
        );
        assert_eq!(call("(lua today)"), Ok(Some(("today", vec![]))));
        assert_eq!(call("(lua 1x)"), Ok(None));
        assert_eq!(call("(lua today x)"), Ok(None));
        assert_eq!(call("(luac today)"), Ok(None));
        assert_eq!(call(r#"(lua today "x)"#), Err("unterminated concat string"));
        let (_, entry) = entry("x /(lua 1x)/(lua)/").unwrap();
        assert_eq!(entry.candidates, [Candidate::new("(lua)")]);
    }

    #[test]
    fn rejects_lines_with_unsupported_concat_escapes() {
        assert_eq!(
            entry(r#"x /ok/(concat "a\n")/"#).err(),
            Some("unsupported concat escape")
        );
    }
}

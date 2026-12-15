//! Helpers that run inside the worker and need no port: JSON, Valve's
//! KeyValues (VDF/ACF), DateTime text.

use rhai::{Dynamic, Engine, EvalAltResult, Map, INT};

use crate::convert::{from_json, holds_capability, to_json};
use crate::engine::throw;
use crate::error::HostError;

pub fn register(engine: &mut Engine) {
    engine.register_fn("json_parse", |text: &str| -> Result<Dynamic, Box<EvalAltResult>> {
        serde_json::from_str::<serde_json::Value>(text).map(|v| from_json(&v)).map_err(|e| throw(HostError::parse(format!("JSON: {e}"))))
    });
    engine.register_fn("json_string", |value: Dynamic| -> Result<String, Box<EvalAltResult>> {
        let v = to_json(&value).map_err(throw)?;
        if holds_capability(&v) {
            return Err(throw(HostError::invalid("a capability has no JSON text")));
        }
        Ok(v.to_string())
    });
    engine.register_fn("vdf_parse", |text: &str| -> Result<Map, Box<EvalAltResult>> { vdf(text).map_err(|e| throw(HostError::parse(format!("VDF: {e}")))) });
    engine.register_fn("unix_to_datetime", |seconds: INT| -> Result<String, Box<EvalAltResult>> {
        // Years 1..=9999, which format 7's DateTime text can hold.
        if !(-62_135_596_800..=253_402_300_799).contains(&seconds) {
            return Err(throw(HostError::invalid(format!("{seconds} is out of range"))));
        }
        Ok(eengine_core::value::format_datetime(seconds * 1000))
    });
}

#[derive(Debug, PartialEq)]
enum Token {
    Text(String),
    Open,
    Close,
}

fn tokens(text: &str) -> Result<Vec<Token>, String> {
    let mut out = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            c if c.is_whitespace() => {}
            '{' => out.push(Token::Open),
            '}' => out.push(Token::Close),
            '/' if chars.peek() == Some(&'/') => {
                for c in chars.by_ref() {
                    if c == '\n' {
                        break;
                    }
                }
            }
            '"' => {
                let mut s = String::new();
                loop {
                    match chars.next() {
                        None => return Err("an unterminated string".into()),
                        Some('"') => break,
                        Some('\\') => match chars.next() {
                            Some('n') => s.push('\n'),
                            Some('t') => s.push('\t'),
                            Some(other) => s.push(other),
                            None => return Err("an unterminated string".into()),
                        },
                        Some(c) => s.push(c),
                    }
                }
                out.push(Token::Text(s));
            }
            c => {
                let mut s = String::from(c);
                while let Some(&n) = chars.peek() {
                    if n.is_whitespace() || n == '{' || n == '}' || n == '"' {
                        break;
                    }
                    s.push(n);
                    chars.next();
                }
                out.push(Token::Text(s));
            }
        }
    }
    Ok(out)
}

/// KeyValues text to nested maps of strings.
pub(crate) fn vdf(text: &str) -> Result<Map, String> {
    let toks = tokens(text)?;
    let mut stack: Vec<(Option<String>, Map)> = vec![(None, Map::new())];
    let mut i = 0;
    while i < toks.len() {
        match &toks[i] {
            Token::Text(key) => match toks.get(i + 1) {
                Some(Token::Text(value)) => {
                    stack.last_mut().expect("the root").1.insert(key.as_str().into(), Dynamic::from(value.clone()));
                    i += 2;
                }
                Some(Token::Open) => {
                    if stack.len() > crate::convert::MAX_DEPTH {
                        return Err(format!("nested deeper than {}", crate::convert::MAX_DEPTH));
                    }
                    stack.push((Some(key.clone()), Map::new()));
                    i += 2;
                }
                _ => return Err(format!("the key {key} has no value")),
            },
            Token::Close => {
                if stack.len() < 2 {
                    return Err("a } without {".into());
                }
                let (key, map) = stack.pop().expect("checked");
                stack.last_mut().expect("the root").1.insert(key.unwrap_or_default().as_str().into(), Dynamic::from_map(map));
                i += 1;
            }
            Token::Open => return Err("a { without a key".into()),
        }
    }
    if stack.len() != 1 {
        return Err("a { without }".into());
    }
    Ok(stack.pop().expect("the root").1)
}

#[cfg(test)]
mod tests {
    use super::vdf;

    #[test]
    fn reads_keyvalues() {
        let m = vdf("// c\n\"AppState\"\n{\n\t\"appid\"\t\t\"10\"\n\t\"name\" \"Say \\\"hi\\\"\"\n\tUserConfig { language english }\n}\n").unwrap();
        let app = m["AppState"].read_lock::<rhai::Map>().unwrap().clone();
        assert_eq!(app["appid"].to_string(), "10");
        assert_eq!(app["name"].to_string(), "Say \"hi\"");
        let cfg = app["UserConfig"].read_lock::<rhai::Map>().unwrap().clone();
        assert_eq!(cfg["language"].to_string(), "english");
    }

    #[test]
    fn refuses_deep_nesting() {
        let deep = format!("{}{}", "\"a\" {".repeat(100), "}".repeat(100));
        assert!(vdf(&deep).unwrap_err().contains("deeper"));
        let ok = format!("{}{}", "\"a\" {".repeat(10), "}".repeat(10));
        assert!(vdf(&ok).is_ok());
    }

    #[test]
    fn refuses_broken_text() {
        assert!(vdf("\"a\" {").is_err());
        assert!(vdf("}").is_err());
        assert!(vdf("\"a\"").is_err());
        assert!(vdf("\"a").is_err());
    }
}

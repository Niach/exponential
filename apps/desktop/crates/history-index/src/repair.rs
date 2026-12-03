//! LINE REPAIR (`history-index.json` PROJECTION, REPAIR first): one raw
//! line in, the JSON records it holds out.

use serde_json::Value;

/// What one raw line held.
#[derive(Debug, Default, PartialEq)]
pub struct Repaired {
    pub records: Vec<Value>,
    /// The line needed fixing and still gave records.
    pub repaired: bool,
    /// The line gave nothing (a record cut by a crash).
    pub skipped: bool,
}

/// Parse one raw line (without its newline): NULs and a trailing CR are
/// stripped, invalid UTF-8 replaced; a line that is not one JSON value is
/// read as a stream of values, resuming at the next `{"` after a stretch
/// that does not parse.
pub fn repair_line(raw: &[u8]) -> Repaired {
    let text = String::from_utf8_lossy(raw);
    let mut fixed = matches!(text, std::borrow::Cow::Owned(_));
    let mut line: &str = &text;
    let stripped;
    if line.contains('\0') {
        stripped = line.replace('\0', "");
        line = &stripped;
        fixed = true;
    }
    let line = line.strip_suffix('\r').unwrap_or(line);
    if line.trim().is_empty() {
        return Repaired::default();
    }
    if let Ok(value) = serde_json::from_str::<Value>(line) {
        return Repaired { records: vec![value], repaired: fixed, skipped: false };
    }
    let mut records = Vec::new();
    let mut pos = 0usize;
    while pos < line.len() {
        let rest = &line[pos..];
        let mut stream = serde_json::Deserializer::from_str(rest).into_iter::<Value>();
        let failed_at = loop {
            match stream.next() {
                Some(Ok(value)) => records.push(value),
                // The failing value starts after the last good one.
                Some(Err(_)) => break Some(stream.byte_offset()),
                None => break None,
            }
        };
        let Some(failed_at) = failed_at else { break };
        // Resume at the next `{"` after the failing value's start.
        let from = pos + failed_at + 1;
        let next = line.as_bytes().get(from..).and_then(|tail| tail.windows(2).position(|w| w == b"{\""));
        match next {
            Some(next) => pos = from + next,
            None => break,
        }
    }
    let records: Vec<Value> = records.into_iter().filter(Value::is_object).collect();
    let skipped = records.is_empty();
    Repaired { repaired: !skipped, skipped, records }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clean_line_is_one_record() {
        let r = repair_line(br#"{"a":1}"#);
        assert_eq!(r.records.len(), 1);
        assert!(!r.repaired && !r.skipped);
    }

    #[test]
    fn invalid_utf8_is_replaced_and_counted() {
        let r = repair_line(b"{\"a\":\"\xff\"}");
        assert_eq!(r.records.len(), 1);
        assert!(r.repaired);
    }

    #[test]
    fn a_stream_attempt_keeps_values_parsed_before_the_break() {
        let r = repair_line(br#"{"a":1}{"b":2}{"c"#);
        assert_eq!(r.records.len(), 2);
        assert!(r.repaired);
    }
}

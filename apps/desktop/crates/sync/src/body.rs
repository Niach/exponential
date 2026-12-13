//! #ERR-54 (desktop half): one shape response, spooled and then decoded a
//! message at a time.
//!
//! An Electric response is a chunk of up to ~10.5 MB of JSON, and after a
//! handle rotation every shape re-snapshots at once. The transport used to
//! read each body whole (`bytes()`, then a `to_vec()` copy), parse it into one
//! `serde_json::Value` tree and then into one `Vec<ShapeMessage>`: a few
//! times the chunk per shape thread, all alive at once while the threads
//! queued for the store's single writer.
//!
//! Now the transport spools the body (a small one stays in memory, a big one
//! goes to an anonymous temp file) so the network read never holds the
//! writer, and [`for_each_message`] hands the client ONE message at a time,
//! which it applies [`APPLY_BATCH`] at a time inside the response's ONE
//! transaction. What a shape thread holds is O(one batch), whatever the size
//! of the chunk.

use std::fs::File;
use std::io::{self, BufReader, Cursor, Read, Seek, SeekFrom, Write};

use serde::de::{DeserializeSeed, Deserializer as _, IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde_json::Value;

use crate::protocol::{parse_message, ShapeMessage};

/// A body up to this size stays in memory; a larger one is spooled to a file.
pub const SPOOL_IN_MEMORY_BYTES: usize = 256 * 1024;

/// How many messages one write applies at a time (all in the response's
/// one transaction). Android's value (#166).
pub const APPLY_BATCH: usize = 500;

/// A response body: in memory when small, else an anonymous temp file (the
/// OS frees it when the handle drops, a crash included).
pub enum ResponseBody {
    Memory(Vec<u8>),
    File(File),
}

impl std::fmt::Debug for ResponseBody {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ResponseBody::Memory(bytes) => write!(f, "ResponseBody::Memory({} bytes)", bytes.len()),
            ResponseBody::File(_) => write!(f, "ResponseBody::File"),
        }
    }
}

impl From<Vec<u8>> for ResponseBody {
    fn from(bytes: Vec<u8>) -> Self {
        ResponseBody::Memory(bytes)
    }
}

impl ResponseBody {
    /// Reads `source` to its end: the first [`SPOOL_IN_MEMORY_BYTES`] in
    /// memory, and the whole body to a temp file once it outgrows that.
    pub fn spool(mut source: impl Read) -> io::Result<ResponseBody> {
        let mut head = Vec::new();
        let mut buffer = [0u8; 16 * 1024];
        loop {
            let n = match source.read(&mut buffer) {
                Ok(n) => n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            };
            if n == 0 {
                return Ok(ResponseBody::Memory(head));
            }
            head.extend_from_slice(&buffer[..n]);
            if head.len() > SPOOL_IN_MEMORY_BYTES {
                break;
            }
        }
        let mut file = tempfile::tempfile()?;
        file.write_all(&head)?;
        drop(head);
        io::copy(&mut source, &mut file)?;
        file.seek(SeekFrom::Start(0))?;
        Ok(ResponseBody::File(file))
    }

    /// Whether the body was spooled to a file.
    pub fn is_spooled(&self) -> bool {
        matches!(self, ResponseBody::File(_))
    }

    /// A buffered reader over the whole body, from its start.
    pub fn reader(&mut self) -> io::Result<Box<dyn Read + '_>> {
        match self {
            ResponseBody::Memory(bytes) => Ok(Box::new(Cursor::new(bytes.as_slice()))),
            ResponseBody::File(file) => {
                file.seek(SeekFrom::Start(0))?;
                Ok(Box::new(BufReader::with_capacity(64 * 1024, file)))
            }
        }
    }
}

/// What a whole streamed body held besides its messages.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct StreamSummary {
    /// Array elements read (messages, controls and dropped items alike).
    pub elements: usize,
    /// The body carried a `snapshot-end` control (which [`parse_message`]
    /// drops; the refetch path needs it to tell an empty snapshot from a bad
    /// body — see [`crate::protocol::contains_snapshot_end`]).
    pub snapshot_end: bool,
}

/// Why [`for_each_message`] stopped.
#[derive(Debug)]
pub enum DecodeError<E> {
    /// The body broke after its first element (a cut connection, a truncated
    /// file): what was handed out so far must roll back.
    Json(String),
    /// The sink refused a message.
    Sink(E),
}

/// Hands every message of an Electric response body (a JSON array) to
/// `sink`, in order, one at a time, holding one element in memory.
///
/// Tolerance matches [`crate::protocol::parse_messages`] where nothing was
/// read yet: an empty, blank, non-JSON or non-array body is an empty stream.
/// A body that breaks after its first element is a [`DecodeError::Json`]
/// (the whole-body parser read that as "no messages" and let the cursor move
/// past rows it never applied).
pub fn for_each_message<R: Read, E>(
    reader: R,
    composite_keys: bool,
    mut sink: impl FnMut(ShapeMessage) -> Result<(), E>,
) -> Result<StreamSummary, DecodeError<E>> {
    let mut summary = StreamSummary::default();
    let mut refused: Option<E> = None;
    let mut de = serde_json::Deserializer::from_reader(reader);
    let read = de.deserialize_any(BodyVisitor {
        composite_keys,
        sink: &mut sink,
        summary: &mut summary,
        refused: &mut refused,
    });
    if let Some(e) = refused {
        return Err(DecodeError::Sink(e));
    }
    let read = read.and_then(|()| de.end());
    match read {
        Ok(()) => Ok(summary),
        Err(_) if summary.elements == 0 => Ok(StreamSummary::default()),
        Err(e) => Err(DecodeError::Json(e.to_string())),
    }
}

struct BodyVisitor<'a, F, E> {
    composite_keys: bool,
    sink: &'a mut F,
    summary: &'a mut StreamSummary,
    refused: &'a mut Option<E>,
}

impl<'de, F, E> Visitor<'de> for BodyVisitor<'_, F, E>
where
    F: FnMut(ShapeMessage) -> Result<(), E>,
{
    type Value = ();

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("an array of shape messages")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
        while let Some(item) = seq.next_element_seed(ElementSeed)? {
            self.summary.elements += 1;
            if is_snapshot_end(&item) {
                self.summary.snapshot_end = true;
                continue;
            }
            if let Some(msg) = parse_message(item, self.composite_keys) {
                if let Err(e) = (self.sink)(msg) {
                    *self.refused = Some(e);
                    return Err(serde::de::Error::custom("sink refused a message"));
                }
            }
        }
        Ok(())
    }

    // Not an array: an empty stream (whole-body parser parity).
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
        while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
        Ok(())
    }
    fn visit_bool<Er>(self, _: bool) -> Result<(), Er> {
        Ok(())
    }
    fn visit_i64<Er>(self, _: i64) -> Result<(), Er> {
        Ok(())
    }
    fn visit_u64<Er>(self, _: u64) -> Result<(), Er> {
        Ok(())
    }
    fn visit_f64<Er>(self, _: f64) -> Result<(), Er> {
        Ok(())
    }
    fn visit_str<Er>(self, _: &str) -> Result<(), Er> {
        Ok(())
    }
    fn visit_unit<Er>(self) -> Result<(), Er> {
        Ok(())
    }
}

struct ElementSeed;

impl<'de> DeserializeSeed<'de> for ElementSeed {
    type Value = Value;
    fn deserialize<D: serde::Deserializer<'de>>(self, d: D) -> Result<Value, D::Error> {
        serde::Deserialize::deserialize(d)
    }
}

fn is_snapshot_end(item: &Value) -> bool {
    matches!(
        item.get("headers").and_then(|h| h.get("control")),
        Some(Value::String(control)) if control == "snapshot-end"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::parse_messages;

    fn collect(body: &[u8]) -> Result<(Vec<ShapeMessage>, StreamSummary), DecodeError<()>> {
        let mut out = Vec::new();
        let summary = for_each_message(body, false, |m| {
            out.push(m);
            Ok::<(), ()>(())
        })?;
        Ok((out, summary))
    }

    fn rows(n: usize) -> String {
        let items: Vec<String> = (0..n)
            .map(|i| format!(r#"{{"headers":{{"operation":"insert"}},"key":"\"public\".\"issues\"/\"i{i}\"","value":{{"id":"i{i}","teamId":"t"}}}}"#))
            .collect();
        format!("[{},{{\"headers\":{{\"control\":\"up-to-date\"}}}}]", items.join(","))
    }

    #[test]
    fn streams_the_same_messages_as_the_whole_body_parser() {
        let body = rows(1_234);
        let (streamed, summary) = collect(body.as_bytes()).unwrap();
        assert_eq!(streamed, parse_messages(body.as_bytes(), false));
        assert_eq!(summary.elements, 1_235);
        assert!(!summary.snapshot_end);
    }

    #[test]
    fn a_body_nothing_was_read_from_is_an_empty_stream() {
        for body in [&b""[..], b"   ", b"[]", b"not json", b"{\"headers\":{}}", b"[", b"42"] {
            let (msgs, summary) = collect(body).unwrap();
            assert!(msgs.is_empty(), "{:?}", String::from_utf8_lossy(body));
            assert_eq!(summary.elements, 0);
        }
    }

    #[test]
    fn snapshot_end_is_reported_not_handed_out() {
        let (msgs, summary) = collect(br#"[{"headers":{"control":"snapshot-end"}}]"#).unwrap();
        assert!(msgs.is_empty());
        assert!(summary.snapshot_end);
    }

    #[test]
    fn a_body_that_breaks_half_way_is_an_error() {
        let body = rows(10);
        let cut = &body.as_bytes()[..body.len() / 2];
        assert!(matches!(collect(cut), Err(DecodeError::Json(_))));
        let trailing = format!("{body} garbage");
        assert!(matches!(collect(trailing.as_bytes()), Err(DecodeError::Json(_))));
    }

    #[test]
    fn a_refusing_sink_stops_the_stream() {
        let body = rows(10);
        let mut seen = 0;
        let result = for_each_message(body.as_bytes(), false, |_| {
            seen += 1;
            if seen == 3 { Err("stop") } else { Ok(()) }
        });
        assert!(matches!(result, Err(DecodeError::Sink("stop"))));
        assert_eq!(seen, 3);
    }

    #[test]
    fn small_bodies_stay_in_memory_and_large_ones_spool_to_a_file() {
        let small = ResponseBody::spool(&b"[1,2,3]"[..]).unwrap();
        assert!(!small.is_spooled());

        let body = rows(5_000);
        assert!(body.len() > SPOOL_IN_MEMORY_BYTES);
        let mut large = ResponseBody::spool(body.as_bytes()).unwrap();
        assert!(large.is_spooled());
        let mut back = Vec::new();
        large.reader().unwrap().read_to_end(&mut back).unwrap();
        assert_eq!(back, body.as_bytes());
        // A second reader starts from the beginning again.
        let (msgs, _) = {
            let mut out = Vec::new();
            let s = for_each_message(large.reader().unwrap(), false, |m| {
                out.push(m);
                Ok::<(), ()>(())
            })
            .unwrap();
            (out, s)
        };
        assert_eq!(msgs.len(), 5_001);
    }
}

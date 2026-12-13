//! The CBOR subset the display wire uses (RFC 8949): unsigned and negative
//! integers, text strings and definite-length arrays, every head in its
//! shortest form. Small enough to decode on a microcontroller with a
//! hand-written reader; byte-exact, so the fixtures lock it.

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    Int(i64),
    Text(String),
    Array(Vec<Value>),
}

fn head(out: &mut Vec<u8>, major: u8, n: u64) {
    let m = major << 5;
    match n {
        0..=23 => out.push(m | n as u8),
        24..=0xff => out.extend_from_slice(&[m | 24, n as u8]),
        0x100..=0xffff => {
            out.push(m | 25);
            out.extend_from_slice(&(n as u16).to_be_bytes());
        }
        0x1_0000..=0xffff_ffff => {
            out.push(m | 26);
            out.extend_from_slice(&(n as u32).to_be_bytes());
        }
        _ => {
            out.push(m | 27);
            out.extend_from_slice(&n.to_be_bytes());
        }
    }
}

pub fn int(out: &mut Vec<u8>, v: i64) {
    if v >= 0 {
        head(out, 0, v as u64);
    } else {
        head(out, 1, (-1 - v) as u64);
    }
}

pub fn text(out: &mut Vec<u8>, s: &str) {
    head(out, 3, s.len() as u64);
    out.extend_from_slice(s.as_bytes());
}

pub fn array(out: &mut Vec<u8>, len: usize) {
    head(out, 4, len as u64);
}

/// The encoded size of an integer.
pub fn int_len(v: i64) -> usize {
    let n = if v >= 0 { v as u64 } else { (-1 - v) as u64 };
    match n {
        0..=23 => 1,
        24..=0xff => 2,
        0x100..=0xffff => 3,
        0x1_0000..=0xffff_ffff => 5,
        _ => 9,
    }
}

pub fn encode(v: &Value, out: &mut Vec<u8>) {
    match v {
        Value::Int(i) => int(out, *i),
        Value::Text(s) => text(out, s),
        Value::Array(items) => {
            array(out, items.len());
            for item in items {
                encode(item, out);
            }
        }
    }
}

/// Decode ONE item; `Err` on anything outside the subset or truncated.
pub fn decode(bytes: &[u8]) -> Result<(Value, usize), String> {
    let mut at = 0;
    let v = item(bytes, &mut at, 0)?;
    Ok((v, at))
}

fn arg(bytes: &[u8], at: &mut usize, info: u8) -> Result<u64, String> {
    let take = |at: &mut usize, n: usize| -> Result<u64, String> {
        let s = bytes.get(*at..*at + n).ok_or("truncated")?;
        *at += n;
        Ok(s.iter().fold(0u64, |a, b| (a << 8) | *b as u64))
    };
    match info {
        0..=23 => Ok(info as u64),
        24 => take(at, 1),
        25 => take(at, 2),
        26 => take(at, 4),
        27 => take(at, 8),
        _ => Err(format!("unsupported additional info {info}")),
    }
}

fn item(bytes: &[u8], at: &mut usize, depth: u32) -> Result<Value, String> {
    if depth > 8 {
        return Err("nested too deep".into());
    }
    let b = *bytes.get(*at).ok_or("truncated")?;
    *at += 1;
    let (major, info) = (b >> 5, b & 0x1f);
    let n = arg(bytes, at, info)?;
    match major {
        0 => Ok(Value::Int(n as i64)),
        1 => Ok(Value::Int(-1 - n as i64)),
        3 => {
            let s = bytes.get(*at..*at + n as usize).ok_or("truncated text")?;
            *at += n as usize;
            Ok(Value::Text(String::from_utf8(s.to_vec()).map_err(|_| "text is not UTF-8")?))
        }
        4 => {
            let mut items = Vec::with_capacity(n.min(1024) as usize);
            for _ in 0..n {
                items.push(item(bytes, at, depth + 1)?);
            }
            Ok(Value::Array(items))
        }
        _ => Err(format!("unsupported major type {major}")),
    }
}

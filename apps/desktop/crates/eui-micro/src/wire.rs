//! The display wire (`docs/micro-display.md` § Messages): a frame becomes
//! one or more DISPLAY messages, each a CBOR array of at most
//! [`MAX_MESSAGE`] bytes:
//!
//! ```text
//! [1, flags, frame, part, parts, assets, patch…]
//! patch = [x, y, w, h, background, op…]
//! ```
//!
//! With flag [`FLAG_INPUT`] the last element is the input table instead of a
//! patch (`[surface, [el, x, y, w, h, flags]…]`): what a tap can hit. Only a
//! frame's last part carries one.
//!
//! A patch is a rectangle the painter repaints from scratch: fill it with
//! `background`, then replay its ops clipped to it. A keyframe's patches
//! tile the whole screen from (0, 0), so their extent is the size the sender
//! laid out for; a diff's cover only what changed since the
//! previous frame ([`dirty`]). Every message is paintable on its own, so the
//! painter draws each as it arrives and presents after part `parts − 1`.

use crate::cbor;
use crate::display::{DisplayList, Op, Rect, CLIP};

/// The wire version (message element 0).
pub const VERSION: i64 = 1;
/// A reassembled link message's ceiling (#ARC-3: ≤ 4096 B).
pub const MAX_MESSAGE: usize = 4096;
/// flags bit 0: a keyframe (the patches cover the whole screen).
pub const FLAG_KEY: i64 = 1;
/// flags bit 1: the message's last element is the input table.
pub const FLAG_INPUT: i64 = 2;
/// An element's flags bit 0: the device's action key taps it.
pub const ELEMENT_PRIMARY: i64 = 1;
/// An element's flags bit 1: every press of it counts, the device doesn't
/// wait for one to be taken before the next (#ARC-3 amendments 36).
pub const ELEMENT_REPEAT: i64 = 2;
/// The most elements an input table has.
pub const MAX_ELEMENTS: usize = 32;

/// One op as it travels: a drawing op or a clip change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WireOp {
    Draw(Op),
    /// `None` = back to the patch rectangle.
    Clip(Option<Rect>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Patch {
    pub rect: Rect,
    pub background: u32,
    pub ops: Vec<WireOp>,
}

/// One element of the input table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Element {
    /// Its number in this table, what a tap names.
    pub el: u16,
    /// The hit rectangle, clipped.
    pub rect: Rect,
    pub primary: bool,
    pub repeat: bool,
}

/// What a tap can hit, in paint order (the last one under the finger wins).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputTable {
    /// The surface a tap names; never 0.
    pub surface: u32,
    pub elements: Vec<Element>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub key: bool,
    pub frame: u16,
    pub part: u16,
    pub parts: u16,
    pub assets: u32,
    pub patches: Vec<Patch>,
    /// Only on a frame's last part; `None` = the table didn't change.
    pub input: Option<InputTable>,
}

/// The patch for `rect`: every item touching it, in order, with the clip
/// changes between them.
pub fn patch(list: &DisplayList, rect: Rect) -> Patch {
    let mut ops = Vec::new();
    let mut clip: Option<Rect> = None;
    for item in list.items.iter().filter(|i| i.bounds.intersects(&rect)) {
        if item.clip != clip {
            clip = item.clip;
            ops.push(WireOp::Clip(clip));
        }
        ops.push(WireOp::Draw(item.op.clone()));
    }
    Patch { rect, background: list.background, ops }
}

fn encode_op(op: &WireOp, out: &mut Vec<u8>) {
    let ints = |out: &mut Vec<u8>, v: &[i64]| {
        cbor::array(out, v.len());
        for x in v {
            cbor::int(out, *x);
        }
    };
    match op {
        WireOp::Clip(None) => ints(out, &[CLIP as i64]),
        WireOp::Clip(Some(r)) => ints(out, &[CLIP as i64, r.x as i64, r.y as i64, r.w as i64, r.h as i64]),
        WireOp::Draw(Op::Fill { rect, r, color }) => ints(out, &[1, rect.x as i64, rect.y as i64, rect.w as i64, rect.h as i64, *r as i64, *color as i64]),
        WireOp::Draw(Op::Stroke { rect, r, width, color }) => ints(out, &[2, rect.x as i64, rect.y as i64, rect.w as i64, rect.h as i64, *r as i64, *width as i64, *color as i64]),
        WireOp::Draw(Op::Arc { cx, cy, r, width, start, sweep, color }) => ints(out, &[3, *cx as i64, *cy as i64, *r as i64, *width as i64, *start as i64, *sweep as i64, *color as i64]),
        WireOp::Draw(Op::Text { x, baseline, font, color, text }) => {
            cbor::array(out, 6);
            for v in [4, *x as i64, *baseline as i64, *font as i64, *color as i64] {
                cbor::int(out, v);
            }
            cbor::text(out, text);
        }
        WireOp::Draw(Op::Icon { x, y, icon, size, color }) => ints(out, &[5, *x as i64, *y as i64, *icon as i64, *size as i64, *color as i64]),
        WireOp::Draw(Op::Image { rect, r, pic }) => ints(out, &[7, rect.x as i64, rect.y as i64, rect.w as i64, rect.h as i64, *r as i64, *pic as i64]),
    }
}

fn encode_patch(p: &Patch, out: &mut Vec<u8>) {
    cbor::array(out, 5 + p.ops.len());
    for v in [p.rect.x, p.rect.y, p.rect.w, p.rect.h] {
        cbor::int(out, v as i64);
    }
    cbor::int(out, p.background as i64);
    for op in &p.ops {
        encode_op(op, out);
    }
}

fn encode_table(t: &InputTable, out: &mut Vec<u8>) {
    cbor::array(out, 1 + t.elements.len());
    cbor::int(out, t.surface as i64);
    for e in &t.elements {
        cbor::array(out, 6);
        let flags = if e.primary { ELEMENT_PRIMARY } else { 0 } | if e.repeat { ELEMENT_REPEAT } else { 0 };
        for v in [e.el as i64, e.rect.x as i64, e.rect.y as i64, e.rect.w as i64, e.rect.h as i64, flags] {
            cbor::int(out, v);
        }
    }
}

pub fn encode(m: &Message) -> Vec<u8> {
    let mut out = Vec::new();
    cbor::array(&mut out, 6 + m.patches.len() + m.input.is_some() as usize);
    let flags = if m.key { FLAG_KEY } else { 0 } | if m.input.is_some() { FLAG_INPUT } else { 0 };
    for v in [VERSION, flags, m.frame as i64, m.part as i64, m.parts as i64, m.assets as i64] {
        cbor::int(&mut out, v);
    }
    for p in &m.patches {
        encode_patch(p, &mut out);
    }
    if let Some(t) = &m.input {
        encode_table(t, &mut out);
    }
    out
}

/// The worst case of a message's array head and fixed fields (version,
/// flags, frame, part, parts, assets).
const HEADER_MAX: usize = 3 + 1 + 1 + 3 + 3 + 3 + 5;

fn patch_len(p: &Patch) -> usize {
    let mut out = Vec::new();
    encode_patch(p, &mut out);
    out.len()
}

fn table_len(t: &InputTable) -> usize {
    let mut out = Vec::new();
    encode_table(t, &mut out);
    out.len()
}

/// Whether the table fits a message of `limit` bytes on its own (it can't be
/// split). At the link's 4096 a full one always does.
pub fn table_fits(t: &InputTable, limit: usize) -> bool {
    HEADER_MAX + table_len(t) <= limit
}

/// Split `rect`'s patch until every piece fits one message: halves across
/// the longer edge.
fn fitting(list: &DisplayList, rect: Rect, limit: usize, out: &mut Vec<Patch>) {
    let p = patch(list, rect);
    if HEADER_MAX + patch_len(&p) <= limit || (rect.w <= 1 && rect.h <= 1) {
        out.push(p);
        return;
    }
    let (a, b) = if rect.h >= rect.w {
        let h = rect.h / 2;
        (Rect::new(rect.x, rect.y, rect.w, h), Rect::new(rect.x, rect.y + h, rect.w, rect.h - h))
    } else {
        let w = rect.w / 2;
        (Rect::new(rect.x, rect.y, w, rect.h), Rect::new(rect.x + w, rect.y, rect.w - w, rect.h))
    };
    fitting(list, a, limit, out);
    fitting(list, b, limit, out);
}

/// The messages that paint `rects` of `list` (a keyframe: `[list.screen.rect()]`),
/// patches packed greedily, none over `limit` bytes ([`MAX_MESSAGE`]; a
/// patch too big alone splits in halves until it fits). `input` goes at the
/// end of the last part, or into a part of its own when it doesn't fit there;
/// without any patch it is one message.
pub fn messages(list: &DisplayList, rects: &[Rect], key: bool, frame: u16, assets: u32, limit: usize, input: Option<InputTable>) -> Vec<Message> {
    let mut patches = Vec::new();
    for r in rects {
        let r = r.intersect(&list.screen.rect());
        if !r.is_empty() {
            fitting(list, r, limit, &mut patches);
        }
    }
    let mut groups: Vec<Vec<Patch>> = Vec::new();
    let mut size = HEADER_MAX;
    for p in patches {
        let len = patch_len(&p);
        match groups.last_mut() {
            Some(g) if size + len <= limit => {
                g.push(p);
                size += len;
            }
            _ => {
                groups.push(vec![p]);
                size = HEADER_MAX + len;
            }
        }
    }
    if let Some(t) = &input {
        if groups.is_empty() || size + table_len(t) > limit {
            groups.push(Vec::new());
        }
    }
    if groups.is_empty() {
        // Nothing changed: no message at all (the caller sends none).
        return Vec::new();
    }
    let parts = groups.len() as u16;
    let mut out: Vec<Message> = groups.into_iter().enumerate().map(|(i, patches)| Message { key, frame, part: i as u16, parts, assets, patches, input: None }).collect();
    if let Some(last) = out.last_mut() {
        last.input = input;
    }
    out
}

/// What changed between two frames: the bounds of every item only one of
/// them has, plus those whose paint order changed, merged into a few
/// rectangles. A new background or size = the whole screen.
pub fn dirty(prev: &DisplayList, next: &DisplayList) -> Vec<Rect> {
    if prev.background != next.background || prev.screen != next.screen {
        return vec![next.screen.rect()];
    }
    let mut rects: Vec<Rect> = Vec::new();
    // Multiset match, in order: an item of `next` takes the first unmatched
    // equal item of `prev`.
    let mut taken = vec![false; prev.items.len()];
    let mut pairs: Vec<(usize, usize)> = Vec::new();
    for (j, item) in next.items.iter().enumerate() {
        match prev.items.iter().enumerate().position(|(i, p)| !taken[i] && p == item) {
            Some(i) => {
                taken[i] = true;
                pairs.push((i, j));
            }
            None => rects.push(item.bounds),
        }
    }
    for (i, item) in prev.items.iter().enumerate() {
        if !taken[i] {
            rects.push(item.bounds);
        }
    }
    // Paint order: the matched items not on the longest run kept in order
    // (an LIS over their `prev` positions) moved relative to the others.
    for &k in &out_of_order(&pairs) {
        rects.push(next.items[pairs[k].1].bounds);
    }
    merge(rects)
}

/// Indices into `pairs` (sorted by the `next` position) whose `prev`
/// position is not on a longest increasing subsequence.
fn out_of_order(pairs: &[(usize, usize)]) -> Vec<usize> {
    let n = pairs.len();
    if n == 0 {
        return Vec::new();
    }
    let mut len = vec![1usize; n];
    let mut from = vec![usize::MAX; n];
    for k in 0..n {
        for m in 0..k {
            if pairs[m].0 < pairs[k].0 && len[m] + 1 > len[k] {
                len[k] = len[m] + 1;
                from[k] = m;
            }
        }
    }
    let mut keep = vec![false; n];
    let mut k = (0..n).max_by_key(|&k| (len[k], usize::MAX - k)).unwrap_or(0);
    loop {
        keep[k] = true;
        if from[k] == usize::MAX {
            break;
        }
        k = from[k];
    }
    (0..n).filter(|&k| !keep[k]).collect()
}

/// Merge rectangles that touch (within 4 px) or whose union is barely
/// bigger than the two, until none do; then at most [`MAX_RECTS`] (the rest
/// fold into one).
pub fn merge(mut rects: Vec<Rect>) -> Vec<Rect> {
    rects.retain(|r| !r.is_empty());
    loop {
        let mut merged = false;
        'outer: for i in 0..rects.len() {
            for j in i + 1..rects.len() {
                let (a, b) = (rects[i], rects[j]);
                let u = a.union(&b);
                if a.inflate(4).intersects(&b) || u.area() * 4 <= (a.area() + b.area()) * 5 {
                    rects[i] = u;
                    rects.remove(j);
                    merged = true;
                    break 'outer;
                }
            }
        }
        if !merged {
            break;
        }
    }
    if rects.len() > MAX_RECTS {
        let rest = rects.split_off(MAX_RECTS - 1);
        let folded = rest.iter().fold(Rect::default(), |a, r| a.union(r));
        rects.push(folded);
        return merge(rects);
    }
    rects.sort_by_key(|r| (r.y, r.x));
    rects
}

/// The most patches one diff carries before they fold together.
pub const MAX_RECTS: usize = 8;

// ---------------------------------------------------------------------------
// Decoding (the reference painter, the tests, a firmware author's oracle)
// ---------------------------------------------------------------------------

fn as_int(v: &cbor::Value) -> Result<i64, String> {
    match v {
        cbor::Value::Int(i) => Ok(*i),
        _ => Err("expected an integer".into()),
    }
}

fn ints(items: &[cbor::Value]) -> Result<Vec<i64>, String> {
    items.iter().map(as_int).collect()
}

fn decode_op(v: &cbor::Value) -> Result<WireOp, String> {
    let cbor::Value::Array(items) = v else { return Err("an op is not an array".into()) };
    let code = items.first().map(as_int).transpose()?.ok_or("empty op")?;
    let n = |k: usize| -> Result<i32, String> { items.get(k).map(as_int).transpose()?.map(|v| v as i32).ok_or_else(|| format!("op {code}: missing field {k}")) };
    let c = |k: usize| -> Result<u32, String> { n(k).map(|v| v as u32) };
    Ok(match code {
        6 if items.len() == 1 => WireOp::Clip(None),
        6 => WireOp::Clip(Some(Rect::new(n(1)?, n(2)?, n(3)?, n(4)?))),
        1 => WireOp::Draw(Op::Fill { rect: Rect::new(n(1)?, n(2)?, n(3)?, n(4)?), r: n(5)?, color: c(6)? }),
        2 => WireOp::Draw(Op::Stroke { rect: Rect::new(n(1)?, n(2)?, n(3)?, n(4)?), r: n(5)?, width: n(6)?, color: c(7)? }),
        3 => WireOp::Draw(Op::Arc { cx: n(1)?, cy: n(2)?, r: n(3)?, width: n(4)?, start: n(5)?, sweep: n(6)?, color: c(7)? }),
        4 => {
            let text = match items.get(5) {
                Some(cbor::Value::Text(s)) => s.clone(),
                _ => return Err("text op without its string".into()),
            };
            WireOp::Draw(Op::Text { x: n(1)?, baseline: n(2)?, font: n(3)? as u8, color: c(4)?, text })
        }
        5 => WireOp::Draw(Op::Icon { x: n(1)?, y: n(2)?, icon: n(3)? as u16, size: n(4)? as u8, color: c(5)? }),
        7 => {
            let rect = Rect::new(n(1)?, n(2)?, n(3)?, n(4)?);
            let edge = 1..=crate::picture::MAX_EDGE;
            if !edge.contains(&rect.w) || !edge.contains(&rect.h) {
                return Err(format!("a {} × {} picture", rect.w, rect.h));
            }
            WireOp::Draw(Op::Image { rect, r: n(5)?, pic: c(6)? })
        }
        other => return Err(format!("unknown op {other}")),
    })
}

/// The input table. Room to grow: unknown element flags, extra fields at an
/// element's end and items that aren't arrays are ignored.
fn decode_table(v: &cbor::Value) -> Result<InputTable, String> {
    let cbor::Value::Array(items) = v else { return Err("the input table is not an array".into()) };
    let surface = items.first().map(as_int).transpose()?.ok_or("the input table has no surface")?;
    let surface = u32::try_from(surface).ok().filter(|s| *s != 0).ok_or_else(|| format!("input surface {surface}"))?;
    let mut elements = Vec::new();
    for e in &items[1..] {
        let cbor::Value::Array(e) = e else { continue };
        if e.len() < 6 {
            return Err("an input element has fewer than 6 fields".into());
        }
        let v = ints(&e[..6])?;
        let el = u16::try_from(v[0]).map_err(|_| format!("input element {}", v[0]))?;
        elements.push(Element { el, rect: Rect::new(v[1] as i32, v[2] as i32, v[3] as i32, v[4] as i32), primary: v[5] & ELEMENT_PRIMARY != 0, repeat: v[5] & ELEMENT_REPEAT != 0 });
    }
    if elements.len() > MAX_ELEMENTS {
        return Err(format!("{} input elements (at most {MAX_ELEMENTS})", elements.len()));
    }
    Ok(InputTable { surface, elements })
}

pub fn decode(bytes: &[u8]) -> Result<Message, String> {
    let (v, used) = cbor::decode(bytes)?;
    if used != bytes.len() {
        return Err("trailing bytes".into());
    }
    let cbor::Value::Array(items) = v else { return Err("a message is not an array".into()) };
    if items.len() < 6 {
        return Err("a message has fewer than 6 elements".into());
    }
    let head = ints(&items[..6])?;
    if head[0] != VERSION {
        return Err(format!("wire version {} (this reads {VERSION})", head[0]));
    }
    let (body, input) = match items[6..].split_last() {
        Some((table, patches)) if head[1] & FLAG_INPUT != 0 => (patches, Some(decode_table(table)?)),
        None if head[1] & FLAG_INPUT != 0 => return Err("the input table is missing".into()),
        _ => (&items[6..], None),
    };
    if input.is_some() && head[3] + 1 != head[4] {
        return Err("an input table before the frame's last part".into());
    }
    let mut patches = Vec::new();
    for p in body {
        let cbor::Value::Array(p) = p else { return Err("a patch is not an array".into()) };
        if p.len() < 5 {
            return Err("a patch has fewer than 5 elements".into());
        }
        let h = ints(&p[..5])?;
        let ops = p[5..].iter().map(decode_op).collect::<Result<Vec<_>, _>>()?;
        patches.push(Patch { rect: Rect::new(h[0] as i32, h[1] as i32, h[2] as i32, h[3] as i32), background: h[4] as u32, ops });
    }
    Ok(Message { key: head[1] & FLAG_KEY != 0, frame: head[2] as u16, part: head[3] as u16, parts: head[4] as u16, assets: head[5] as u32, patches, input })
}

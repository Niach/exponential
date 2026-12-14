//! #EXP-2740: annotate a picture of an answerable card ×4
//! (`packages/domain-contract/src/annotation.ts`'s twin, iOS ExpCore
//! `Annotation.swift`, Android `domain/Annotation.kt`). Byte-locked by
//! `fixtures/annotation.json` (its `$comment` = the behaviour and look);
//! pure. ONE model (normalised marks on a source picture) and ONE transport
//! (the flattened PNG among the answer's attachments + `annotations`).

use std::sync::LazyLock;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

runtime_fixture! { const ANNOTATION_JSON = "annotation.json"; }

pub type Point = [f64; 2];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Mark {
    Pen { color: String, points: Vec<Point> },
    Arrow { color: String, from: Point, to: Point },
    Box { color: String, from: Point, to: Point },
    Note { color: String, n: u32, at: Point, text: String },
}

impl Mark {
    pub fn color(&self) -> &str {
        match self {
            Mark::Pen { color, .. } | Mark::Arrow { color, .. } | Mark::Box { color, .. } | Mark::Note { color, .. } => color,
        }
    }

    fn points(&self) -> Vec<Point> {
        match self {
            Mark::Pen { points, .. } => points.clone(),
            Mark::Arrow { from, to, .. } | Mark::Box { from, to, .. } => vec![*from, *to],
            Mark::Note { at, .. } => vec![*at],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Source {
    pub attachment_id: String,
    pub label: Option<String>,
}

/// One annotated picture as sent and stored (`answerAnnotations`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Annotation {
    /// The flattened PNG: one of the answer's `attachmentIds`.
    pub attachment_id: String,
    pub source: Source,
    pub width: f64,
    pub height: f64,
    pub marks: Vec<Mark>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ToolCopy {
    pub pen: String,
    pub arrow: String,
    #[serde(rename = "box")]
    pub box_: String,
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnnotationCopy {
    pub annotate: String,
    pub add_to_answer: String,
    pub cancel: String,
    pub notes: String,
    pub note_placeholder: String,
    pub delete_note: String,
    pub undo: String,
    pub redo: String,
    pub discard_title: String,
    pub discard: String,
    pub keep: String,
    pub flatten_failed: String,
    pub tools: ToolCopy,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct AnnotationIcons {
    pub annotate: String,
    pub pen: String,
    pub arrow: String,
    #[serde(rename = "box")]
    pub box_: String,
    pub note: String,
    pub undo: String,
    pub redo: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct AnnotationTestIds {
    pub annotate: String,
    pub toolbar: String,
    pub tool: String,
    pub swatch: String,
    pub undo: String,
    pub redo: String,
    pub done: String,
    pub cancel: String,
    pub notes: String,
    pub note: String,
    pub badge: String,
    pub closed: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Swatch {
    pub name: String,
    pub hex: String,
    pub on: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Limits {
    pub max_annotations: usize,
    pub max_marks: usize,
    pub max_points: usize,
    pub max_note_chars: usize,
    pub max_long_side: f64,
    pub max_label_fraction: f64,
    pub simplify_tolerance: f64,
    pub min_extent: f64,
    pub decimals: i32,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GeometrySpec {
    pub stroke_fraction: f64,
    pub min_stroke: f64,
    pub head_fraction: f64,
    pub head_strokes: f64,
    pub head_angle: f64,
    pub pin_fraction: f64,
    pub min_pin: f64,
    pub pin_ring: f64,
    pub font_scale: f64,
    pub label_pad_fraction: f64,
    pub label_gap_fraction: f64,
    pub label_radius_fraction: f64,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Toolbar {
    pub button: f32,
    pub gap: f32,
    pub padding: f32,
    pub radius: f32,
    pub swatch: f32,
    pub swatch_ring: f32,
    pub bottom: f32,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Layout {
    pub toolbar: Toolbar,
    pub notes_width: f32,
    pub notes_min_width: f32,
    pub badge: f32,
    pub closed_thumb: f32,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnswerTextSpec {
    pub header: String,
    pub picture_labeled: String,
    pub picture_unlabeled: String,
    pub mark_one: String,
    pub mark_many: String,
    pub mark_line: String,
    pub note: String,
    pub pen: String,
    #[serde(rename = "box")]
    pub box_: String,
    pub arrow: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Specimen {
    pub attachment: String,
    pub label: String,
    pub width: f64,
    pub height: f64,
    pub tool: String,
    pub color: String,
    pub editing: u32,
    pub marks: Vec<Mark>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnnotationSpec {
    pub copy: AnnotationCopy,
    pub icons: AnnotationIcons,
    pub test_ids: AnnotationTestIds,
    pub tools: Vec<String>,
    pub swatches: Vec<Swatch>,
    pub limits: Limits,
    pub geometry: GeometrySpec,
    pub layout: Layout,
    pub answer_text: AnswerTextSpec,
    pub specimen: Specimen,
}

pub static ANNOTATION: LazyLock<AnnotationSpec> =
    LazyLock::new(|| serde_json::from_str(ANNOTATION_JSON).expect("annotation.json parses"));

/// Round half up (⌊v + 0.5⌋; every client agrees on non-negative values).
fn round_half_up(value: f64) -> f64 {
    (value + 0.5).floor()
}

pub fn pct(value: f64) -> i64 {
    round_half_up(value * 100.0) as i64
}

/// A coordinate clamped to the picture, `limits.decimals` places.
pub fn quantize(value: f64) -> f64 {
    let scale = 10f64.powi(ANNOTATION.limits.decimals);
    round_half_up(value.clamp(0.0, 1.0) * scale) / scale
}

pub fn swatch(color: &str) -> &'static Swatch {
    ANNOTATION.swatches.iter().find(|s| s.name == color).unwrap_or(&ANNOTATION.swatches[0])
}

fn segment_distance(p: Point, a: Point, b: Point) -> f64 {
    let dx = b[0] - a[0];
    let dy = b[1] - a[1];
    let length = (dx * dx + dy * dy).sqrt();
    if length == 0.0 {
        return ((p[0] - a[0]).powi(2) + (p[1] - a[1]).powi(2)).sqrt();
    }
    (dx * (a[1] - p[1]) - (a[0] - p[0]) * dy).abs() / length
}

/// Ramer–Douglas–Peucker, then at most `max` points evenly sampled.
pub fn simplify_points(points: &[Point], tolerance: f64, max: usize) -> Vec<Point> {
    if points.len() < 3 {
        return points.to_vec();
    }
    let mut keep = vec![false; points.len()];
    keep[0] = true;
    keep[points.len() - 1] = true;
    let mut stack = vec![(0usize, points.len() - 1)];
    while let Some((start, end)) = stack.pop() {
        let mut farthest = None;
        let mut distance = 0.0;
        for i in start + 1..end {
            let d = segment_distance(points[i], points[start], points[end]);
            if d > distance {
                distance = d;
                farthest = Some(i);
            }
        }
        if let Some(i) = farthest.filter(|_| distance > tolerance) {
            keep[i] = true;
            stack.push((start, i));
            stack.push((i, end));
        }
    }
    let kept: Vec<Point> = points.iter().zip(&keep).filter(|(_, k)| **k).map(|(p, _)| *p).collect();
    if kept.len() <= max {
        return kept;
    }
    let n = kept.len();
    (0..max).map(|i| kept[(i * (n - 1)) / (max - 1)]).collect()
}

/// `simplify_points` with the fixture's tolerance and cap.
pub fn simplify(points: &[Point]) -> Vec<Point> {
    simplify_points(points, ANNOTATION.limits.simplify_tolerance, ANNOTATION.limits.max_points)
}

/// (x0, y0, x1, y1) of a mark's points.
pub fn mark_bounds(mark: &Mark) -> [f64; 4] {
    let points = mark.points();
    let mut b = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
    for p in points {
        b[0] = b[0].min(p[0]);
        b[1] = b[1].min(p[1]);
        b[2] = b[2].max(p[0]);
        b[3] = b[3].max(p[1]);
    }
    b
}

pub fn is_degenerate(mark: &Mark) -> bool {
    match mark {
        Mark::Note { .. } => false,
        Mark::Pen { points, .. } if points.len() < 2 => true,
        _ => {
            let [x0, y0, x1, y1] = mark_bounds(mark);
            (x1 - x0).max(y1 - y0) < ANNOTATION.limits.min_extent
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Geometry {
    pub stroke: f64,
    pub head: f64,
    pub pin: f64,
    pub font: f64,
    pub label_pad: f64,
    pub label_gap: f64,
    pub label_radius: f64,
}

/// Stroke, arrow head, pin and label sizes in pixels of the FLATTENED size.
pub fn geometry(width: f64, height: f64) -> Geometry {
    let g = &ANNOTATION.geometry;
    let short = width.min(height);
    let stroke = g.min_stroke.max(round_half_up(short * g.stroke_fraction));
    let pin = g.min_pin.max(round_half_up(short * g.pin_fraction));
    Geometry {
        stroke,
        head: round_half_up((stroke * g.head_strokes).max(short * g.head_fraction)),
        pin,
        font: round_half_up(pin * g.font_scale),
        label_pad: round_half_up(pin * g.label_pad_fraction),
        label_gap: round_half_up(pin * g.label_gap_fraction),
        label_radius: round_half_up(pin * g.label_radius_fraction),
    }
}

/// The PNG's size: the source scaled so its long side ≤ `maxLongSide`.
pub fn flatten_size(width: f64, height: f64) -> (f64, f64) {
    let scale = (ANNOTATION.limits.max_long_side / width.max(height)).min(1.0);
    (round_half_up(width * scale), round_half_up(height * scale))
}

/// The arrow head's two line ends (pixels), the `+headAngle` one first.
pub fn arrow_head(from: Point, to: Point, head: f64) -> [Point; 2] {
    let theta = (to[1] - from[1]).atan2(to[0] - from[0]);
    let a = ANNOTATION.geometry.head_angle.to_radians();
    let end = |angle: f64| [to[0] - head * angle.cos(), to[1] - head * angle.sin()];
    [end(theta + a), end(theta - a)]
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// Where a note's burned-in label goes (pixels): right of its pin, else
/// left, else right clamped inside; vertically centred, clamped inside.
pub fn label_rect(pin_at: Point, text: (f64, f64), picture: (f64, f64), pin: f64, label_pad: f64, label_gap: f64) -> Rect {
    let width = text.0 + 2.0 * label_pad;
    let height = (text.1 + 2.0 * label_pad).max(pin);
    let right = pin_at[0] + pin / 2.0 + label_gap;
    let left = pin_at[0] - pin / 2.0 - label_gap - width;
    let x = if right + width <= picture.0 {
        right
    } else if left >= 0.0 {
        left
    } else {
        right.max(0.0).min((picture.0 - width).max(0.0))
    };
    let y = (pin_at[1] - height / 2.0).max(0.0).min((picture.1 - height).max(0.0));
    Rect { x, y, width, height }
}

pub fn next_note(marks: &[Mark]) -> u32 {
    marks.iter().filter_map(|m| if let Mark::Note { n, .. } = m { Some(*n) } else { None }).max().unwrap_or(0) + 1
}

/// Note `n` removed; the later notes renumber down by one.
pub fn remove_note(marks: &[Mark], n: u32) -> Vec<Mark> {
    marks
        .iter()
        .filter(|m| !matches!(m, Mark::Note { n: k, .. } if *k == n))
        .map(|m| match m {
            Mark::Note { color, n: k, at, text } if *k > n => Mark::Note { color: color.clone(), n: k - 1, at: *at, text: text.clone() },
            other => other.clone(),
        })
        .collect()
}

/// The note whose pin a press at `point` hits (radius in picture pixels).
pub fn note_at(marks: &[Mark], point: Point, picture: (f64, f64), radius: f64) -> Option<u32> {
    let mut best: Option<(u32, f64)> = None;
    for mark in marks {
        let Mark::Note { n, at, .. } = mark else { continue };
        let d = ((at[0] - point[0]) * picture.0).hypot((at[1] - point[1]) * picture.1);
        if d > radius {
            continue;
        }
        if best.is_none_or(|(bn, bd)| d < bd || (d == bd && *n > bn)) {
            best = Some((*n, d));
        }
    }
    best.map(|(n, _)| n)
}

/// The marks as sent: degenerate marks and blank notes dropped, note texts
/// trimmed, notes renumbered 1… in order.
pub fn final_marks(marks: &[Mark]) -> Vec<Mark> {
    let mut n = 0;
    let mut out = Vec::new();
    for mark in marks {
        if is_degenerate(mark) {
            continue;
        }
        match mark {
            Mark::Note { color, at, text, .. } => {
                let text = text.trim();
                if text.is_empty() {
                    continue;
                }
                n += 1;
                out.push(Mark::Note { color: color.clone(), n, at: *at, text: text.to_owned() });
            }
            other => out.push(other.clone()),
        }
    }
    out
}

/// One mark as the agent reads it.
pub fn mark_text(mark: &Mark) -> String {
    let t = &ANNOTATION.answer_text;
    match mark {
        Mark::Note { n, at, text, .. } => t
            .note
            .replace("{n}", &n.to_string())
            .replace("{x}", &pct(at[0]).to_string())
            .replace("{y}", &pct(at[1]).to_string())
            .replace("{text}", &text.split_whitespace().collect::<Vec<_>>().join(" ")),
        Mark::Arrow { color, from, to } => t
            .arrow
            .replace("{color}", color)
            .replace("{x0}", &pct(from[0]).to_string())
            .replace("{y0}", &pct(from[1]).to_string())
            .replace("{x1}", &pct(to[0]).to_string())
            .replace("{y1}", &pct(to[1]).to_string()),
        Mark::Pen { color, .. } | Mark::Box { color, .. } => {
            let [x0, y0, x1, y1] = mark_bounds(mark);
            let template = if matches!(mark, Mark::Pen { .. }) { &t.pen } else { &t.box_ };
            template
                .replace("{color}", color)
                .replace("{x0}", &pct(x0).to_string())
                .replace("{x1}", &pct(x1).to_string())
                .replace("{y0}", &pct(y0).to_string())
                .replace("{y1}", &pct(y1).to_string())
        }
    }
}

/// The answer text's `Annotations:` paragraph ("" = none). `Image #n` = the
/// PNG's 1-based place among the answer's images (`attachments` = the
/// card's `answerAttachments`).
pub fn annotations_paragraph(annotations: &[Annotation], attachments: &[Value]) -> String {
    let t = &ANNOTATION.answer_text;
    let images: Vec<&str> = attachments
        .iter()
        .filter(|a| a.get("image").and_then(Value::as_bool) == Some(true))
        .filter_map(|a| a.get("id").and_then(Value::as_str))
        .collect();
    let mut blocks = Vec::new();
    for annotation in annotations {
        let Some(index) = images.iter().position(|id| *id == annotation.attachment_id) else { continue };
        if annotation.marks.is_empty() {
            continue;
        }
        let count = if annotation.marks.len() == 1 {
            t.mark_one.clone()
        } else {
            t.mark_many.replace("{n}", &annotation.marks.len().to_string())
        };
        let head = match &annotation.source.label {
            Some(label) => t.picture_labeled.replace("{n}", &(index + 1).to_string()).replace("{label}", label),
            None => t.picture_unlabeled.replace("{n}", &(index + 1).to_string()).replace("{source}", &annotation.source.attachment_id),
        }
        .replace("{count}", &count);
        let mut block = vec![head];
        block.extend(annotation.marks.iter().map(|m| t.mark_line.replace("{mark}", &mark_text(m))));
        blocks.push(block.join("\n"));
    }
    if blocks.is_empty() {
        return String::new();
    }
    let mut out = vec![t.header.clone()];
    out.extend(blocks);
    out.join("\n")
}

fn read_point(value: &Value) -> Option<Point> {
    let items = value.as_array()?;
    if items.len() != 2 {
        return None;
    }
    Some([items[0].as_f64()?, items[1].as_f64()?])
}

fn read_mark(raw: &Value) -> Option<Mark> {
    let color = raw.get("color")?.as_str()?.to_owned();
    match raw.get("kind")?.as_str()? {
        "pen" => {
            let points: Vec<Point> = raw.get("points")?.as_array()?.iter().filter_map(read_point).collect();
            (!points.is_empty()).then_some(Mark::Pen { color, points })
        }
        "arrow" => Some(Mark::Arrow { color, from: read_point(raw.get("from")?)?, to: read_point(raw.get("to")?)? }),
        "box" => Some(Mark::Box { color, from: read_point(raw.get("from")?)?, to: read_point(raw.get("to")?)? }),
        "note" => Some(Mark::Note {
            color,
            n: raw.get("n")?.as_f64()? as u32,
            at: read_point(raw.get("at")?)?,
            text: raw.get("text")?.as_str()?.to_owned(),
        }),
        _ => None,
    }
}

/// A stored card's `answerAnnotations`, read tolerantly.
pub fn read_annotations(value: Option<&Value>) -> Vec<Annotation> {
    let Some(list) = value.and_then(Value::as_array) else { return Vec::new() };
    list.iter()
        .filter_map(|raw| {
            let source = raw.get("source")?;
            Some(Annotation {
                attachment_id: raw.get("attachmentId")?.as_str()?.to_owned(),
                source: Source {
                    attachment_id: source.get("attachmentId")?.as_str()?.to_owned(),
                    label: source.get("label").and_then(Value::as_str).map(str::to_owned),
                },
                width: raw.get("width")?.as_f64()?,
                height: raw.get("height")?.as_f64()?,
                marks: raw.get("marks").and_then(Value::as_array).map(|m| m.iter().filter_map(read_mark).collect()).unwrap_or_default(),
            })
        })
        .collect()
}

/// The answer input's `annotations` entry (the wire shape).
pub fn annotation_json(annotation: &Annotation) -> Value {
    json!(annotation)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &str = include_str!("../../../../../packages/domain-contract/fixtures/annotation.json");

    fn fixture() -> Value {
        serde_json::from_str(FIXTURE).unwrap()
    }
    fn cases(key: &str) -> Vec<Value> {
        fixture()[key].as_array().unwrap().clone()
    }
    fn marks(value: &Value) -> Vec<Mark> {
        serde_json::from_value(value.clone()).unwrap()
    }
    fn point(value: &Value) -> Point {
        read_point(value).unwrap()
    }
    fn points(value: &Value) -> Vec<Point> {
        value.as_array().unwrap().iter().map(point).collect()
    }

    #[test]
    fn spec_parses() {
        assert_eq!(ANNOTATION.tools, vec!["pen", "arrow", "box", "note"]);
        assert_eq!(ANNOTATION.copy.add_to_answer, "Add to answer");
    }

    #[test]
    fn quantize_cases() {
        for case in cases("quantizeCases") {
            assert_eq!(quantize(case["value"].as_f64().unwrap()), case["expected"].as_f64().unwrap(), "{case}");
        }
    }

    #[test]
    fn simplify_cases() {
        for case in cases("simplifyCases") {
            let got = simplify_points(&points(&case["points"]), case["tolerance"].as_f64().unwrap(), case["max"].as_u64().unwrap() as usize);
            assert_eq!(got, points(&case["expected"]), "{}", case["name"]);
        }
    }

    #[test]
    fn degenerate_cases() {
        for case in cases("degenerateCases") {
            let mark: Mark = serde_json::from_value(case["mark"].clone()).unwrap();
            assert_eq!(is_degenerate(&mark), case["expected"].as_bool().unwrap(), "{case}");
        }
    }

    #[test]
    fn geometry_cases() {
        for case in cases("geometryCases") {
            let g = geometry(case["width"].as_f64().unwrap(), case["height"].as_f64().unwrap());
            let e = &case["expected"];
            let got = json!({"stroke": g.stroke, "head": g.head, "pin": g.pin, "font": g.font, "labelPad": g.label_pad, "labelGap": g.label_gap, "labelRadius": g.label_radius});
            for key in ["stroke", "head", "pin", "font", "labelPad", "labelGap", "labelRadius"] {
                assert_eq!(got[key].as_f64(), e[key].as_f64(), "{key} {case}");
            }
        }
    }

    #[test]
    fn flatten_size_cases() {
        for case in cases("flattenSizeCases") {
            let (w, h) = flatten_size(case["width"].as_f64().unwrap(), case["height"].as_f64().unwrap());
            assert_eq!([w, h], point(&case["expected"]), "{case}");
        }
    }

    #[test]
    fn arrow_head_cases() {
        for case in cases("arrowHeadCases") {
            let got = arrow_head(point(&case["from"]), point(&case["to"]), case["head"].as_f64().unwrap());
            let expected = points(&case["expected"]);
            for (g, e) in got.iter().zip(&expected) {
                assert!((g[0] - e[0]).abs() < 0.01 && (g[1] - e[1]).abs() < 0.01, "{} {g:?} {e:?}", case["name"]);
            }
        }
    }

    #[test]
    fn label_rect_cases() {
        for case in cases("labelRectCases") {
            let g = &case["geometry"];
            let text = point(&case["text"]);
            let picture = point(&case["picture"]);
            let r = label_rect(
                point(&case["pin"]),
                (text[0], text[1]),
                (picture[0], picture[1]),
                g["pin"].as_f64().unwrap(),
                g["labelPad"].as_f64().unwrap(),
                g["labelGap"].as_f64().unwrap(),
            );
            let e = &case["expected"];
            assert_eq!(
                [r.x, r.y, r.width, r.height],
                [e["x"].as_f64().unwrap(), e["y"].as_f64().unwrap(), e["width"].as_f64().unwrap(), e["height"].as_f64().unwrap()],
                "{}",
                case["name"]
            );
        }
    }

    #[test]
    fn note_cases() {
        for case in cases("noteCases") {
            let m = marks(&case["marks"]);
            match case["op"].as_str().unwrap() {
                "next" => assert_eq!(next_note(&m) as u64, case["expected"].as_u64().unwrap(), "{}", case["name"]),
                "remove" => assert_eq!(remove_note(&m, case["n"].as_u64().unwrap() as u32), marks(&case["expected"]), "{}", case["name"]),
                "at" => {
                    let picture = point(&case["picture"]);
                    let got = note_at(&m, point(&case["point"]), (picture[0], picture[1]), case["radius"].as_f64().unwrap());
                    assert_eq!(got.map(u64::from), case["expected"].as_u64(), "{}", case["name"]);
                }
                _ => assert_eq!(final_marks(&m), marks(&case["expected"]), "{}", case["name"]),
            }
        }
    }

    #[test]
    fn mark_text_cases() {
        for case in cases("markTextCases") {
            let mark: Mark = serde_json::from_value(case["mark"].clone()).unwrap();
            assert_eq!(mark_text(&mark), case["expected"].as_str().unwrap());
        }
    }

    #[test]
    fn paragraph_cases() {
        for case in cases("paragraphCases") {
            let annotations = read_annotations(Some(&case["annotations"]));
            let attachments = case["attachments"].as_array().unwrap().clone();
            assert_eq!(annotations_paragraph(&annotations, &attachments), case["expected"].as_str().unwrap(), "{}", case["name"]);
        }
    }

    #[test]
    fn read_cases() {
        for case in cases("readCases") {
            let got = read_annotations(Some(&case["value"]));
            let expected: Vec<Annotation> = serde_json::from_value(case["expected"].clone()).unwrap();
            assert_eq!(got, expected, "{}", case["name"]);
        }
    }
}

//! Limits for an SVG before `usvg` parses it: how deep it is nested, and how
//! much it becomes once everything in it that is used more than once (patterns,
//! masks, symbols …) is counted each time. The parser and the renderer call
//! themselves for each level and have no such limits. It follows `usvg`'s
//! parser and rounds up: what may be used counts as used.

use std::cell::Cell;
use std::collections::HashMap;

use roxmltree::{Document, Node, ParsingOptions};
use simplecss::{AttributeOperator, Declaration, DeclarationTokenizer, PseudoClass, Selector, StyleSheet};

use super::memory::MAX_DEPTH;

/// The levels that using a pattern, a mask and the like takes.
const USE_DEPTH: u32 = 20;
/// The most elements that may come from using them again, about.
pub const MAX_USED: u64 = 100_000;
/// The most elements and texts written in an SVG.
const MAX_NODES: u32 = 500_000;
/// The most bytes its entities may become.
const MAX_ENTITIES: usize = 50_000_000;
/// The most steps that reading its style and giving it to the elements may
/// take. One is a few nanoseconds.
pub const MAX_STEPS: u64 = 30_000_000;
/// The most parts of a selector, where `>` and `+` count as two.
const MAX_PARTS: usize = 40;
/// The most declarations in memory: a rule has its own for each selector.
const MAX_DECLARATIONS: u64 = 5_000_000;
/// The most namespaces it may declare, and bytes in the name of one.
const MAX_NAMESPACES: usize = 1000;
const MAX_NAMESPACE_NAME: usize = 100;
/// The most checks of a name against them.
const MAX_NAMES: usize = 50_000_000;
/// The most attributes of an element.
const MAX_ATTRIBUTES: usize = 1000;
/// The most characters of text, where each element in a text counts as some:
/// laying them out takes the longer the more there are.
pub const MAX_LETTERS: u64 = 20_000;
const ELEMENT_LETTERS: u64 = 10;
/// The largest number in a size or a path: an arc becomes the more curves the
/// larger it is.
const MAX_NUMBER: f64 = 1e7;
/// The most rows or columns of a filter's matrix.
const MAX_ORDER: f64 = 100.0;
/// An element counts once more for each of these bytes in its attributes, and
/// of these in a picture's.
const BYTES: usize = 64;
const PICTURE_BYTES: usize = 1024;

const SHAPES_WITH_MARKERS: [&str; 4] = ["path", "line", "polyline", "polygon"];

/// What an SVG is once everything is used.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Size {
    pub depth: u32,
    /// All of it, and the part that is written in the file.
    pub all: u64,
    pub written: u64,
    /// Its text, in characters.
    pub letters: u64,
    /// What its style takes.
    pub steps: u64,
}

/// `None` = no SVG, or beyond a limit.
pub fn size(svg: &[u8]) -> Option<Size> {
    let text = std::str::from_utf8(svg).ok()?;
    readable(text)?;
    let xml = Document::parse_with_options(text, ParsingOptions { allow_dtd: true, nodes_limit: MAX_NODES, ..Default::default() }).ok()?;
    let mut walk = Walk::new(&xml)?;
    let root = walk.count(xml.root_element())?;
    let steps = walk.sheet.saturating_add(root.steps);
    (steps <= MAX_STEPS).then_some(Size { depth: root.depth, all: root.all, written: walk.written, letters: root.letters, steps })
}

/// What the XML parser itself has no limit for. No entity may have elements or
/// other entities in it, nor become too long: looked at wherever one stands, as
/// it depends on the parser what is a comment in a document type.
fn readable(text: &str) -> Option<()> {
    let mut longest = 0;
    for (at, _) in text.match_indices("<!ENTITY") {
        // The first quote after it starts its value, which ends at the next.
        let rest = &text[at + 1..];
        let quote = rest.find(['"', '\'', '<']).filter(|i| rest.as_bytes()[*i] != b'<')?;
        let (value, from) = (&rest[quote + 1..], char::from(rest.as_bytes()[quote]));
        let value = &value[..value.find([from, '<']).filter(|i| value.as_bytes()[*i] != b'<')?];
        if value.replace("&#", "").contains('&') {
            return None;
        }
        longest = longest.max(value.len());
    }
    let names = text.bytes().filter(|b| *b == b'&').count();
    if names.saturating_mul(longest) > MAX_ENTITIES {
        return None;
    }
    // Each element with one gets a list of all that are around it.
    let declared = text.matches("xmlns").count();
    let named = text.bytes().filter(|b| matches!(b, b'<' | b':')).count();
    let short = |rest: &str| rest.bytes().take_while(|b| !matches!(b, b'=' | b'<' | b' ' | b'\t' | b'\r' | b'\n')).count() <= MAX_NAMESPACE_NAME;
    if declared > MAX_NAMESPACES || declared * named > MAX_NAMES || !text.split("xmlns:").skip(1).all(short) {
        return None;
    }
    // No value has a `<` in it: between two of them is one element at most.
    let attributes = |element: &str| element.split('=').skip(1).filter(|v| v.trim_start().starts_with(['"', '\''])).count();
    text.split('<').all(|element| attributes(element) <= MAX_ATTRIBUTES).then_some(())
}

#[derive(Clone, Copy, PartialEq)]
enum How {
    /// A copy of it, in its place (`use`).
    Copy,
    /// By the element itself.
    Once,
    /// By everything in the element.
    Inherited,
    /// By every corner of every path in the element.
    Corners,
}

#[derive(Clone, Copy)]
struct Ref<'a> {
    how: How,
    id: &'a str,
}

#[derive(Clone, Copy, Default)]
struct Cost {
    /// The elements and texts in it, copies included, and the corners of its
    /// paths: how often it uses what it inherits.
    nodes: u64,
    corners: u64,
    /// With everything they use.
    all: u64,
    letters: u64,
    /// Giving them their style: what is copied gets it again.
    steps: u64,
    depth: u32,
}

/// What can be counted.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Thing<'a> {
    /// An element where it is written or copied to.
    Element(Node<'a, 'a>),
    /// An element as it is used from elsewhere: it inherits from where it is
    /// written.
    Definition(Node<'a, 'a>),
    /// What an id names, copied or used, with the levels that takes. The
    /// parser takes the first of two with the same one or the last: here it is
    /// the larger.
    Copied(&'a str),
    Used(&'a str),
}

/// `Open` while it is being counted, so needing it again means that it uses
/// itself.
#[derive(Clone, Copy)]
enum Known {
    Open,
    Is(Cost),
}

struct Walk<'a> {
    ids: HashMap<&'a str, Vec<Node<'a, 'a>>>,
    refs: HashMap<usize, Vec<Ref<'a>>>,
    known: HashMap<Thing<'a>, Known>,
    written: u64,
    /// The steps to read the style sheets, and to give each element its style.
    sheet: u64,
    steps: HashMap<usize, u64>,
}

impl<'a> Walk<'a> {
    fn new(xml: &'a Document<'a>) -> Option<Self> {
        let left = Steps(Cell::new(MAX_STEPS));
        let css = style_sheet(xml, &left)?;
        let mut walk = Walk { ids: HashMap::new(), refs: HashMap::new(), known: HashMap::new(), written: 0, sheet: MAX_STEPS - left.0.get(), steps: HashMap::new() };
        for node in xml.root_element().descendants() {
            if node.ancestors().nth(MAX_DEPTH as usize + 1).is_some() {
                return None;
            }
            walk.written += weight(node);
            if !node.is_element() {
                continue;
            }
            if !sizes(node) || node.tag_name().name() == "tref" {
                return None;
            }
            let mut refs = Vec::new();
            let before = left.0.get();
            for attribute in node.attributes() {
                match attribute.name() {
                    "id" => walk.ids.entry(attribute.value()).or_default().push(node),
                    "href" => refs.extend(href(node, attribute.value())),
                    "style" => {
                        if !left.take(reading(attribute.value())) {
                            return None;
                        }
                        for d in DeclarationTokenizer::from(attribute.value()) {
                            if !left.take(setting(&d)) {
                                return None;
                            }
                            property(d.name, d.value, &mut refs)?;
                        }
                    }
                    name => property(name, attribute.value(), &mut refs)?,
                }
            }
            for rule in &css.rules {
                if left.take(1) && rule.selector.matches(&Element(node, &left)) {
                    for d in &rule.declarations {
                        if !left.take(setting(d)) {
                            return None;
                        }
                        // Borrowed from the sheet, which borrows from `xml`.
                        property(d.name, d.value, &mut refs)?;
                    }
                }
            }
            if left.0.get() == 0 {
                return None;
            }
            walk.steps.insert(node.id().get_usize(), before - left.0.get());
            if matches!(node.tag_name().name(), "linearGradient" | "radialGradient" | "stop") {
                // Nothing in them is painted.
                refs.retain(|r| r.how == How::Once && is_href(node, r.id));
            }
            if !refs.is_empty() {
                walk.refs.insert(node.id().get_usize(), refs);
            }
        }
        Some(walk)
    }

    /// It doesn't call itself: how deep it gets is what it finds out.
    fn count(&mut self, root: Node<'a, 'a>) -> Option<Cost> {
        let mut open = vec![Thing::Element(root)];
        while let Some(thing) = open.last().copied() {
            if let Some(Known::Is(cost)) = self.known.get(&thing) {
                if open.len() == 1 {
                    return Some(*cost);
                }
                open.pop();
                continue;
            }
            let mut missing = Vec::new();
            let cost = self.cost(thing, &mut missing);
            if missing.is_empty() {
                if cost.depth > MAX_DEPTH || cost.all > self.written + MAX_USED || cost.letters > MAX_LETTERS || cost.steps > MAX_STEPS {
                    return None;
                }
                self.known.insert(thing, Known::Is(cost));
            } else {
                self.known.insert(thing, Known::Open);
                if missing.iter().any(|m| self.known.contains_key(m)) {
                    return None;
                }
                open.append(&mut missing);
            }
        }
        None
    }

    /// Of no meaning if something for it is `missing`.
    fn cost(&self, thing: Thing<'a>, missing: &mut Vec<Thing<'a>>) -> Cost {
        let mut get = |thing| match self.known.get(&thing) {
            Some(Known::Is(cost)) => *cost,
            _ => {
                missing.push(thing);
                Cost::default()
            }
        };
        let named = |id| self.ids.get(id).into_iter().flatten().copied();
        match thing {
            Thing::Element(node) => {
                let mut cost = Cost { nodes: 1, corners: corners(node), all: weight(node), letters: letters(node), steps: self.steps.get(&node.id().get_usize()).copied().unwrap_or_default(), depth: 0 };
                for child in node.children() {
                    cost.add(if child.is_element() {
                        get(Thing::Element(child))
                    } else {
                        Cost { nodes: weight(child), all: weight(child), letters: letters(child), ..Cost::default() }
                    });
                }
                for copy in self.refs(node, |how| how == How::Copy) {
                    cost.add(get(Thing::Copied(copy.id)));
                }
                for used in self.refs(node, |how| how != How::Copy) {
                    cost.uses(used.how, get(Thing::Used(used.id)));
                }
                cost.depth = cost.depth.saturating_add(1);
                cost
            }
            Thing::Definition(node) => {
                let mut cost = get(Thing::Element(node));
                if !is_gradient(node) {
                    for above in node.ancestors().skip(1) {
                        for used in self.refs(above, |how| matches!(how, How::Inherited | How::Corners)) {
                            cost.uses(used.how, get(Thing::Used(used.id)));
                        }
                    }
                }
                cost
            }
            Thing::Copied(id) => named(id).fold(Cost::default(), |most, node| most.larger(get(Thing::Element(node)), 1)),
            Thing::Used(id) => named(id).fold(Cost::default(), |most, node| {
                let levels = if is_gradient(node) { 1 } else { USE_DEPTH };
                most.larger(get(Thing::Definition(node)), levels)
            }),
        }
    }

    fn refs(&self, node: Node<'a, 'a>, which: impl Fn(How) -> bool) -> Vec<Ref<'a>> {
        self.refs.get(&node.id().get_usize()).into_iter().flatten().filter(|r| which(r.how)).copied().collect()
    }
}

impl Cost {
    /// With `other` in it.
    fn add(&mut self, other: Cost) {
        self.nodes = self.nodes.saturating_add(other.nodes);
        self.corners = self.corners.saturating_add(other.corners);
        self.all = self.all.saturating_add(other.all);
        self.letters = self.letters.saturating_add(other.letters);
        self.steps = self.steps.saturating_add(other.steps);
        self.depth = self.depth.max(other.depth);
    }

    /// With `other`, as often as `how` says.
    fn uses(&mut self, how: How, other: Cost) {
        let times = match how {
            How::Inherited => self.nodes,
            How::Corners => self.corners,
            How::Copy | How::Once => 1,
        };
        self.all = self.all.saturating_add(other.all.saturating_mul(times));
        self.letters = self.letters.saturating_add(other.letters.saturating_mul(times));
        self.depth = self.depth.saturating_add(other.depth);
    }

    /// The larger of the two, `other` with more `levels`.
    fn larger(self, other: Cost, levels: u32) -> Cost {
        Cost {
            nodes: self.nodes.max(other.nodes),
            corners: self.corners.max(other.corners),
            all: self.all.max(other.all),
            letters: self.letters.max(other.letters),
            steps: self.steps.max(other.steps),
            depth: self.depth.max(other.depth.saturating_add(levels)),
        }
    }
}

fn is_gradient(node: Node) -> bool {
    matches!(node.tag_name().name(), "linearGradient" | "radialGradient")
}

/// How much parsing an element or a text takes, about, without what is in it.
fn weight(node: Node) -> u64 {
    if let (true, Some(text)) = (node.is_text(), node.text()) {
        // Its style is looked up for the text and up to three lines at it.
        return 4 + (text.len() / 4) as u64;
    }
    let picture = node.tag_name().name() == "image";
    let bytes = |a: roxmltree::Attribute| a.value().len() / if picture && a.name() == "href" { PICTURE_BYTES } else { BYTES };
    1 + node.attributes().map(bytes).sum::<usize>() as u64
}

/// The characters of a text in a `<text>`, or what one of its elements counts.
fn letters(node: Node) -> u64 {
    let inside = |node: Node| matches!(node.tag_name().name(), "text" | "tspan" | "textPath" | "a");
    if !node.ancestors().skip(usize::from(node.is_text())).take_while(|n| inside(*n)).any(|n| n.tag_name().name() == "text") {
        return 0;
    }
    match node.text() {
        Some(text) if node.is_text() => text.chars().count() as u64,
        _ => ELEMENT_LETTERS,
    }
}

/// Whether the numbers an arc is made from are small enough, in whatever unit,
/// and those of a filter's matrix.
fn sizes(node: Node) -> bool {
    use svgtypes::{Length, LengthUnit as Unit, PathParser, PathSegment as S};
    let name = node.tag_name().name();
    // What a share of the drawing's size is a share of.
    let frame = matches!(name, "svg" | "symbol" | "use");
    let root = node.parent_element().is_none();
    let small = |n: f64| n.abs() <= MAX_NUMBER;
    node.attributes().all(|a| match a.name() {
        "d" => PathParser::from(a.value()).map_while(Result::ok).all(|segment| match segment {
            S::MoveTo { x, y, .. } | S::LineTo { x, y, .. } | S::SmoothQuadratic { x, y, .. } => small(x) && small(y),
            S::HorizontalLineTo { x, .. } => small(x),
            S::VerticalLineTo { y, .. } => small(y),
            S::CurveTo { x1, y1, x2, y2, x, y, .. } => [x1, y1, x2, y2, x, y].into_iter().all(small),
            S::SmoothCurveTo { x2: x1, y2: y1, x, y, .. } | S::Quadratic { x1, y1, x, y, .. } => [x1, y1, x, y].into_iter().all(small),
            S::EllipticalArc { rx, ry, x_axis_rotation, x, y, .. } => [rx, ry, x_axis_rotation, x, y].into_iter().all(small),
            S::ClosePath { .. } => true,
        }),
        "viewBox" => a.value().parse::<svgtypes::ViewBox>().map_or(true, |v| [v.x, v.y, v.w, v.h].into_iter().all(small)),
        "r" | "rx" | "ry" | "width" | "height" => a.value().parse::<Length>().map_or(true, |length| {
            let relative = match length.unit {
                // They multiply from one element to the next.
                Unit::Em | Unit::Ex => !(root || name != "circle" && name != "ellipse" && name != "rect" && !frame),
                Unit::Percent => frame && !root && length.number.abs() > 100.0,
                _ => false,
            };
            small(length.number) && !relative
        }),
        "order" => svgtypes::NumberListParser::from(a.value()).map_while(Result::ok).all(|n| n.abs() <= MAX_ORDER),
        _ => true,
    })
}

/// The corners of a shape that may have markers.
fn corners(node: Node) -> u64 {
    let name = node.tag_name().name();
    if !SHAPES_WITH_MARKERS.contains(&name) {
        return 0;
    }
    let all = |name: &'static str| node.attributes().filter(move |a| a.name() == name).map(|a| a.value());
    let path = all("d").map(|d| svgtypes::SimplifyingPathParser::from(d).take_while(Result::is_ok).count()).sum::<usize>();
    // Three bytes at least for each.
    let points = all("points").map(|p| p.len() / 3).sum::<usize>();
    (2 + path + points) as u64
}

/// What an element's `href` names, if the parser follows it.
fn href<'a>(node: Node, value: &'a str) -> Option<Ref<'a>> {
    let how = match node.tag_name().name() {
        "use" => How::Copy,
        "pattern" | "feImage" | "filter" | "mask" | "clipPath" | "linearGradient" | "radialGradient" | "textPath" => How::Once,
        _ => return None,
    };
    Some(Ref { how, id: iri(value)? })
}

fn iri(value: &str) -> Option<&str> {
    svgtypes::IRI::from_str(value).ok().map(|iri| iri.0)
}

fn is_href(node: Node, id: &str) -> bool {
    node.attributes().any(|a| a.name() == "href" && iri(a.value()) == Some(id))
}

/// What a property uses. `None` = one that is inherited only when asked to
/// is asked to: nobody does that, and it isn't counted.
fn property<'a>(name: &str, value: &'a str, refs: &mut Vec<Ref<'a>>) -> Option<()> {
    let hows: &[How] = match name {
        "fill" | "stroke" | "marker-start" | "marker-end" => &[How::Inherited],
        "marker-mid" => &[How::Corners],
        "marker" => &[How::Inherited, How::Inherited, How::Corners],
        "mask" | "clip-path" | "filter" => &[How::Once],
        _ => return Some(()),
    };
    if hows == [How::Once] && value.trim() == "inherit" {
        return None;
    }
    for url in value.split("url(").skip(1) {
        let url = url.trim_start();
        let quote = url.chars().next().filter(|c| matches!(c, '"' | '\''));
        let Some(id) = url.trim_start_matches(['"', '\'']).trim_start().strip_prefix('#') else { continue };
        // Exactly as the parser reads it: an id may end with any other space.
        let id = match quote {
            Some(quote) => id.split(quote).next().unwrap_or_default().trim_end(),
            None => id.split([' ', ')']).next().unwrap_or_default(),
        };
        refs.extend(hows.iter().map(|how| Ref { how: *how, id }));
    }
    Some(())
}

/// How many steps are left.
struct Steps(Cell<u64>);

impl Steps {
    /// `false` = not that many, and then none.
    fn take(&self, steps: u64) -> bool {
        let left = self.0.get().saturating_sub(steps);
        self.0.set(left);
        left > 0
    }
}

/// All its style sheets as one, if reading and keeping them doesn't take too
/// much.
fn style_sheet<'a>(xml: &'a Document<'a>, left: &Steps) -> Option<StyleSheet<'a>> {
    let texts: Vec<&str> = xml.root_element().descendants().filter(|n| n.tag_name().name() == "style").filter_map(|n| n.text()).collect();
    let all = |of: u8| texts.iter().flat_map(|t| t.bytes()).filter(|b| *b == of).count() as u64;
    let (commas, sets) = (all(b','), all(b'{'));
    // All rules are sorted again after each of the texts.
    let sorted = (commas + sets).saturating_mul(texts.len() as u64);
    if commas.saturating_mul(all(b':')) > MAX_DECLARATIONS || !left.take(sorted) || !texts.iter().all(|t| left.take(reading(t))) {
        return None;
    }
    let mut css = StyleSheet::new();
    texts.iter().for_each(|text| css.parse_more(text));
    css.rules.iter().all(|rule| parts(&rule.selector) <= MAX_PARTS).then_some(css)
}

/// The parts of a selector: matching calls itself for each.
fn parts(selector: &Selector) -> usize {
    1 + selector.to_string().bytes().filter(|b| matches!(b, b' ' | b'[' | b':')).count()
}

/// The steps to read a style. Its parser looks for the line and the column at
/// the end of each value and number, from the start.
fn reading(css: &str) -> u64 {
    let (mut start, mut widest, mut before, mut bytes) = (0, 0, b' ', 0u64);
    for (at, byte) in css.bytes().enumerate() {
        widest = widest.max(at - start);
        let ends = match byte {
            b':' | b'{' | b'@' | b'#' => true,
            // Before a letter they begin a name.
            b'+' | b'-' | b'.' => !css.as_bytes().get(at + 1).is_some_and(|next| next.is_ascii_alphabetic() || *next == b'_' || !next.is_ascii()),
            b'0'..=b'9' => !(before.is_ascii_alphanumeric() || matches!(before, b'#' | b'+' | b'-' | b'.')),
            _ => false,
        };
        if ends {
            bytes += (widest + at / 8) as u64;
            widest = at - start;
        }
        if byte == b'\n' {
            start = at;
        }
        before = byte;
    }
    (bytes + (widest + css.len() / 8) as u64) / 16
}

/// The steps to give an element a property: each gets its own copy.
fn setting(d: &Declaration) -> u64 {
    let times = match d.name {
        // It sets up to 18.
        "font" => 18,
        "marker" => 3,
        _ => 1,
    };
    times * (16 + d.value.len() as u64 / 2)
}

/// As `usvg` shows an element to the style sheet, as long as there are steps
/// left.
struct Element<'a, 'i, 's>(Node<'a, 'i>, &'s Steps);

impl simplecss::Element for Element<'_, '_, '_> {
    fn parent_element(&self) -> Option<Self> {
        if self.1.take(1) { self.0.parent_element().map(|node| Element(node, self.1)) } else { None }
    }

    fn prev_sibling_element(&self) -> Option<Self> {
        // Comments and texts are passed one by one.
        let mut before = self.0.prev_siblings().take_while(|_| self.1.take(1)).skip(1);
        before.find(|node| node.is_element()).map(|node| Element(node, self.1))
    }

    fn has_local_name(&self, name: &str) -> bool {
        self.1.take(1) && self.0.tag_name().name() == name
    }

    fn attribute_matches(&self, name: &str, operator: AttributeOperator) -> bool {
        let value = self.0.attribute(name);
        let bytes = value.map_or(0, str::len);
        self.1.take((1 + self.0.attributes().len() / 4 + bytes / 8) as u64) && value.is_some_and(|value| operator.matches(value))
    }

    fn pseudo_class_matches(&self, class: PseudoClass) -> bool {
        matches!(class, PseudoClass::FirstChild) && self.prev_sibling_element().is_none()
    }
}

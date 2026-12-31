//! The theme loader and resolver (VAPP-92), a line-by-line port of
//! `src/theme.ts` + `src/theme-types.ts`. A theme is data, never code: one
//! JSON file of token VALUES per mode plus component RECIPES.
//! [`validate_theme`] turns a theme file into readable issues (never a
//! panic), [`load_theme`] flattens its `extends` chain into a
//! [`ResolvedTheme`] and [`resolve_recipe`] answers a painter's question for
//! one mode with concrete values.
//!
//! Precedence a painter applies ([`resolve_node_style`]): the native's own
//! recipe < the node's style < the macro part's recipe < the node style's
//! AUTHORED keys (VAPP-163: the style written on the macro node, listed in
//! `recipe.authored` by the expander).
//!
//! Source objects are `serde_json::Value`s in SOURCE order (`preserve_order`),
//! so issues come out in the TS order.
//!
//! Round 1 (docs/round-1-contract.md §5): `breakpoint` (px), `ease` (cubic
//! bezier control points) and `density` (multipliers) token groups, a
//! high-contrast `contrast` overlay per mode, recipe keys for per-side
//! borders, text styling and motion, [`resolve_mode`] / [`apply_density`] /
//! [`apply_contrast`] for the surface settings, and [`resolve_condition_key`]
//! (a `$breakpoint` inside a media key resolves to px).

use std::fmt;
use std::sync::{Arc, LazyLock};

use indexmap::IndexMap;
use serde::ser::SerializeStruct;
use serde::{Deserialize, Serialize, Serializer};
use serde_json::{Map, Value};

use crate::catalog::{parse_token_ref, CatalogView, TOKEN_GROUPS};
use crate::json;
use crate::recipes::{RecipeIndex, RECIPE_KEYS, RECIPE_STATES};
use crate::types::{PartSpec, Props, UiNode};

pub use crate::generated::themes::THEME_SCHEMA_ID;

// ---------------------------------------------------------------------------
// Types
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Light,
    Dark,
}

static HOST_LIGHT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The appearance the host app draws in, for this process: dark until
/// [`set_host_mode`]. A painter's surface without a mode of its own uses it.
pub fn host_mode() -> Mode {
    if HOST_LIGHT.load(std::sync::atomic::Ordering::Relaxed) {
        Mode::Light
    } else {
        Mode::Dark
    }
}

/// The host app switched its appearance (its person's Light / Dark / System).
pub fn set_host_mode(mode: Mode) {
    HOST_LIGHT.store(mode == Mode::Light, std::sync::atomic::Ordering::Relaxed);
}

impl Mode {
    pub const ALL: [Mode; 2] = [Mode::Light, Mode::Dark];
    pub fn as_str(self) -> &'static str {
        match self {
            Mode::Light => "light",
            Mode::Dark => "dark",
        }
    }
    pub fn parse(s: &str) -> Option<Mode> {
        match s {
            "light" => Some(Mode::Light),
            "dark" => Some(Mode::Dark),
            _ => None,
        }
    }
}

/// The mode names, in resolution order.
pub const MODES: [&str; 2] = ["light", "dark"];

/// One shadow layer. Numbers serialize in the JS number model (`1`, not `1.0`).
#[derive(Clone, PartialEq, Debug, Deserialize)]
pub struct Shadow {
    pub x: f64,
    pub y: f64,
    pub blur: f64,
    pub spread: f64,
    pub color: String,
}

impl Serialize for Shadow {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut st = s.serialize_struct("Shadow", 5)?;
        st.serialize_field("x", &json::number(self.x))?;
        st.serialize_field("y", &json::number(self.y))?;
        st.serialize_field("blur", &json::number(self.blur))?;
        st.serialize_field("spread", &json::number(self.spread))?;
        st.serialize_field("color", &self.color)?;
        st.end()
    }
}

fn ser_nums<S: Serializer>(m: &IndexMap<String, f64>, s: S) -> Result<S::Ok, S::Error> {
    s.collect_map(m.iter().map(|(k, v)| (k, json::number(*v))))
}

fn ser_curves<S: Serializer>(m: &IndexMap<String, Vec<f64>>, s: S) -> Result<S::Ok, S::Error> {
    s.collect_map(m.iter().map(|(k, v)| (k, v.iter().map(|n| json::number(*n)).collect::<Vec<_>>())))
}

fn ser_opt_nums<S: Serializer>(v: &Option<Vec<f64>>, s: S) -> Result<S::Ok, S::Error> {
    match v {
        Some(list) => s.collect_seq(list.iter().map(|n| json::number(*n))),
        None => s.serialize_none(),
    }
}

/// The per-mode values: colours and shadows.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct ThemeMode {
    pub color: IndexMap<String, String>,
    pub shadow: IndexMap<String, Vec<Shadow>>,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct Modes {
    pub light: ThemeMode,
    pub dark: ThemeMode,
}

impl Modes {
    pub fn get(&self, mode: Mode) -> &ThemeMode {
        match mode {
            Mode::Light => &self.light,
            Mode::Dark => &self.dark,
        }
    }
    pub fn get_mut(&mut self, mode: Mode) -> &mut ThemeMode {
        match mode {
            Mode::Light => &mut self.light,
            Mode::Dark => &mut self.dark,
        }
    }
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct TypeTokens {
    #[serde(serialize_with = "ser_nums")]
    pub size: IndexMap<String, f64>,
    #[serde(rename = "lineHeight", serialize_with = "ser_nums")]
    pub line_height: IndexMap<String, f64>,
    #[serde(serialize_with = "ser_nums")]
    pub weight: IndexMap<String, f64>,
    /// Family NAMES (`Inter`); `fonts` describes how the host registers them.
    pub family: IndexMap<String, String>,
}

impl TypeTokens {
    fn numbers(&self, sub: &str) -> Option<&IndexMap<String, f64>> {
        match sub {
            "size" => Some(&self.size),
            "lineHeight" => Some(&self.line_height),
            "weight" => Some(&self.weight),
            _ => None,
        }
    }
    fn numbers_mut(&mut self, sub: &str) -> Option<&mut IndexMap<String, f64>> {
        match sub {
            "size" => Some(&mut self.size),
            "lineHeight" => Some(&mut self.line_height),
            "weight" => Some(&mut self.weight),
            _ => None,
        }
    }
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct ThemeTokens {
    #[serde(serialize_with = "ser_nums")]
    pub spacing: IndexMap<String, f64>,
    #[serde(serialize_with = "ser_nums")]
    pub radius: IndexMap<String, f64>,
    pub r#type: TypeTokens,
    #[serde(serialize_with = "ser_nums")]
    pub control: IndexMap<String, f64>,
    #[serde(serialize_with = "ser_nums")]
    pub opacity: IndexMap<String, f64>,
    #[serde(serialize_with = "ser_nums")]
    pub border: IndexMap<String, f64>,
    /// Milliseconds.
    #[serde(serialize_with = "ser_nums")]
    pub motion: IndexMap<String, f64>,
    /// Surface widths in px the style conditions may name (`$breakpoint.md`).
    #[serde(default, serialize_with = "ser_nums")]
    pub breakpoint: IndexMap<String, f64>,
    /// `cubic-bezier(x1, y1, x2, y2)` control points.
    #[serde(default, serialize_with = "ser_curves")]
    pub ease: IndexMap<String, Vec<f64>>,
    /// Multipliers over `control` and `spacing` for the non-default densities.
    #[serde(default, serialize_with = "ser_nums")]
    pub density: IndexMap<String, f64>,
    /// Round 2: backdrop blur radii in px (`backdropBlur: $blur.md`).
    #[serde(default, serialize_with = "ser_nums")]
    pub blur: IndexMap<String, f64>,
    /// EXP-1259: the motion scale multipliers painters read (`press` = a
    /// pressed button, `popoverFrom` = a popover's enter scale).
    #[serde(default, serialize_with = "ser_nums")]
    pub scale: IndexMap<String, f64>,
}

/// The numeric groups directly under `tokens`, in overlay order.
const NUMBER_GROUPS: [&str; 10] = ["spacing", "radius", "control", "opacity", "border", "motion", "breakpoint", "density", "blur", "scale"];
/// Token groups whose values are cubic-bezier tuples.
const TUPLE_GROUPS: [&str; 1] = ["ease"];
const TYPE_SUBS: [&str; 4] = ["size", "lineHeight", "weight", "family"];

impl ThemeTokens {
    /// A numeric group by its flattened name (`spacing`, `type.size`, …).
    pub fn numbers(&self, group: &str) -> Option<&IndexMap<String, f64>> {
        match group {
            "spacing" => Some(&self.spacing),
            "radius" => Some(&self.radius),
            "control" => Some(&self.control),
            "opacity" => Some(&self.opacity),
            "border" => Some(&self.border),
            "motion" => Some(&self.motion),
            "breakpoint" => Some(&self.breakpoint),
            "density" => Some(&self.density),
            "blur" => Some(&self.blur),
            "scale" => Some(&self.scale),
            g => g.strip_prefix("type.").and_then(|sub| self.r#type.numbers(sub)),
        }
    }
    fn numbers_mut(&mut self, group: &str) -> Option<&mut IndexMap<String, f64>> {
        match group {
            "spacing" => Some(&mut self.spacing),
            "radius" => Some(&mut self.radius),
            "control" => Some(&mut self.control),
            "opacity" => Some(&mut self.opacity),
            "border" => Some(&mut self.border),
            "motion" => Some(&mut self.motion),
            "breakpoint" => Some(&mut self.breakpoint),
            "density" => Some(&mut self.density),
            "blur" => Some(&mut self.blur),
            "scale" => Some(&mut self.scale),
            g => g.strip_prefix("type.").and_then(|sub| self.r#type.numbers_mut(sub)),
        }
    }
}

/// How a host registers a family the theme names.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct FontSpec {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallback: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none", serialize_with = "ser_opt_nums")]
    pub weights: Option<Vec<f64>>,
    /// `system` | `host`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

/// One rule: applies when every `when` entry matches; rules merge in order.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct RecipeRule {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when: Option<Map<String, Value>>,
    #[serde(default)]
    pub style: Map<String, Value>,
}

/// Component → part → rules.
pub type ThemeRecipes = IndexMap<String, IndexMap<String, Vec<RecipeRule>>>;

/// What a painter receives: complete, flat, `extends` gone.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct ResolvedTheme {
    pub id: String,
    pub name: String,
    /// The chain this theme was built from, root first.
    pub chain: Vec<String>,
    pub modes: Modes,
    /// The high-contrast overlays per mode (partial tables, may be empty).
    #[serde(default)]
    pub contrast: Modes,
    pub tokens: ThemeTokens,
    pub fonts: IndexMap<String, FontSpec>,
    pub recipes: ThemeRecipes,
}

#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct ThemeIssue {
    pub path: String,
    pub message: String,
}

fn issue(path: impl Into<String>, message: impl Into<String>) -> ThemeIssue {
    ThemeIssue { path: path.into(), message: message.into() }
}

/// Every issue of a theme that failed to load.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ThemeError {
    pub id: String,
    pub issues: Vec<ThemeIssue>,
}

impl fmt::Display for ThemeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Theme \"{}\" is invalid:", self.id)?;
        for i in &self.issues {
            write!(f, "\n  {}: {}", i.path, i.message)?;
        }
        Ok(())
    }
}

impl std::error::Error for ThemeError {}

/// What an `extends` may name: a theme source or an already resolved theme.
#[derive(Clone, Debug)]
pub enum ThemeRef {
    Source(Value),
    Resolved(Arc<ResolvedTheme>),
}

impl ThemeRef {
    /// The theme's id (`None` for a source without a string id).
    pub fn id(&self) -> Option<&str> {
        match self {
            ThemeRef::Source(v) => v.get("id").and_then(Value::as_str),
            ThemeRef::Resolved(t) => Some(&t.id),
        }
    }
}

static CORE_VIEW: LazyLock<Arc<CatalogView>> = LazyLock::new(CatalogView::core);

/// The registry an `extends` resolves against and the catalog view recipes
/// are validated against.
#[derive(Clone, Copy)]
pub struct ThemeOptions<'a> {
    pub themes: &'a [ThemeRef],
    pub view: &'a CatalogView,
}

impl<'a> ThemeOptions<'a> {
    /// The given registry over the core catalog.
    pub fn core(themes: &'a [ThemeRef]) -> ThemeOptions<'a> {
        ThemeOptions { themes, view: &CORE_VIEW }
    }
}

impl Default for ThemeOptions<'static> {
    fn default() -> Self {
        ThemeOptions { themes: &[], view: &CORE_VIEW }
    }
}

/// The question a painter asks.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct RecipeQuery {
    pub component: String,
    pub part: String,
    #[serde(default)]
    pub props: Props,
    #[serde(default)]
    pub states: Vec<String>,
}

impl RecipeQuery {
    pub fn new(component: impl Into<String>, part: impl Into<String>, props: Props, states: Vec<String>) -> RecipeQuery {
        RecipeQuery { component: component.into(), part: part.into(), props, states }
    }
}

// ---------------------------------------------------------------------------
// Constants
// ---------------------------------------------------------------------------

/// Token groups whose values are per-mode (under `modes`), not under `tokens`.
const MODE_GROUPS: [&str; 2] = ["color", "shadow"];
const STRING_GROUPS: [&str; 1] = ["type.family"];
/// Which token groups each recipe key accepts.
const KEY_GROUPS: &[(&str, &[&str])] = &[
    ("backgroundColor", &["color"]),
    ("color", &["color"]),
    ("borderColor", &["color"]),
    ("borderWidth", &["border", "control"]),
    ("borderTopWidth", &["border", "control"]),
    ("borderRightWidth", &["border", "control"]),
    ("borderBottomWidth", &["border", "control"]),
    ("borderLeftWidth", &["border", "control"]),
    ("borderRadius", &["radius", "spacing"]),
    ("borderStyle", &[]),
    ("padding", &["spacing"]),
    ("paddingHorizontal", &["spacing"]),
    ("paddingVertical", &["spacing"]),
    ("gap", &["spacing"]),
    ("width", &["control", "spacing", "border"]),
    ("height", &["control", "spacing", "border"]),
    ("minWidth", &["control", "spacing"]),
    ("minHeight", &["control", "spacing"]),
    ("fontSize", &["type.size"]),
    ("fontWeight", &["type.weight"]),
    ("lineHeight", &["type.lineHeight"]),
    ("fontFamily", &["type.family"]),
    ("letterSpacing", &[]),
    ("textDecoration", &[]),
    ("textTransform", &[]),
    ("fontStyle", &[]),
    ("boxShadow", &["shadow"]),
    ("opacity", &["opacity"]),
    ("transition", &["motion"]),
    ("transitionEasing", &["ease"]),
    ("transform", &[]),
    ("backdropBlur", &["blur"]),
    ("animation", &[]),
    // #VAPP-258: Markdown heading / listItem margins.
    ("marginTop", &["spacing"]),
    ("marginBottom", &["spacing"]),
    // #EDE-65: a macro box's leading top corner and its width cap (MessageBubble/bubble).
    ("borderTopLeftRadius", &["radius", "spacing"]),
    ("maxWidth", &["control", "spacing"]),
    // #EXP-1629: recipe-only (`padding-box` = the fill paints inside the border).
    ("backgroundClip", &[]),
    // #EXP-1765: a part's one-sided inset (the pill popup's search row).
    ("paddingTop", &["spacing"]),
    ("paddingBottom", &["spacing"]),
    // #EXP-1765: a text part's alignment (the pill popup's centred `empty`).
    ("textAlign", &[]),
    // #EXP-1629: a joined Select multi row squares the corners it shares.
    ("borderTopRightRadius", &["radius", "spacing"]),
    ("borderBottomRightRadius", &["radius", "spacing"]),
    ("borderBottomLeftRadius", &["radius", "spacing"]),
    // #EXP-1876: a glyph part's sheen (with `backgroundClip: text`, the mark button).
    ("backgroundGradient", &["color"]),
];
/// #EDE-65: the recipe keys that also take a percentage of the parent (`"62%"`).
const PERCENT_KEYS: [&str; 1] = ["maxWidth"];

fn is_percent(value: &Value) -> bool {
    let Some(n) = value.as_str().and_then(|s| s.strip_suffix('%')) else { return false };
    let (int, frac) = n.split_once('.').unwrap_or((n, "0"));
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    digits(int) && digits(frac) && n.parse::<f64>().is_ok_and(|v| v <= 100.0)
}
/// #EXP-1629: the values of the recipe-only `backgroundClip` (#EXP-1876
/// `text` = on a glyph part the `backgroundGradient` paints the glyph).
pub const BACKGROUND_CLIPS: [&str; 3] = ["border-box", "padding-box", "text"];
const COLOR_KEYS: [&str; 3] = ["backgroundColor", "color", "borderColor"];
const TOKEN_ONLY_KEYS: [&str; 5] = ["fontFamily", "boxShadow", "transition", "transitionEasing", "backdropBlur"];
const ENUM_KEYS: [&str; 6] = ["borderStyle", "textDecoration", "textTransform", "fontStyle", "animation", "textAlign"];
const THEME_KEYS: [&str; 10] = ["$schema", "$comment", "id", "name", "extends", "modes", "contrast", "tokens", "fonts", "recipes"];

/// The enum a style key takes (`borderStyle` → solid|dashed|dotted).
fn style_key_enum(key: &str) -> Vec<Value> {
    crate::style_check::STYLE_SPECS.get(key).and_then(|s| s.enum_.clone()).unwrap_or_default()
}

fn key_groups(key: &str) -> &'static [&'static str] {
    KEY_GROUPS.iter().find(|(k, _)| *k == key).map(|(_, g)| *g).unwrap_or(&[])
}

fn known<S: AsRef<str>>(names: &[S]) -> String {
    names.iter().map(AsRef::as_ref).collect::<Vec<_>>().join("|")
}

fn token_names(group: &str) -> Option<&'static Vec<String>> {
    TOKEN_GROUPS.get(group)
}

/// The token groups in SOURCE order. `catalog::TOKEN_GROUPS` parses the
/// nested `type` object through a sorted `Value`, so its `type.*` entries
/// come out alphabetically; the generated name list keeps tokens.json order.
fn token_groups_in_order() -> impl Iterator<Item = (&'static str, &'static Vec<String>)> {
    crate::generated::catalog::TOKEN_GROUPS.iter().filter_map(|g| TOKEN_GROUPS.get(*g).map(|names| (*g, names)))
}

fn names_include(names: &[String], name: &str) -> bool {
    names.iter().any(|n| n == name)
}

/// `#rrggbb` or `#rrggbbaa`, lowercase (`color.ts` `isThemeHex`).
pub fn is_theme_hex(value: &Value) -> bool {
    let Some(s) = value.as_str() else { return false };
    let Some(hex) = s.strip_prefix('#') else { return false };
    (hex.len() == 6 || hex.len() == 8) && hex.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn is_kebab_id(s: &str) -> bool {
    let mut bytes = s.bytes();
    matches!(bytes.next(), Some(b) if b.is_ascii_lowercase()) && bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn is_finite_number(v: &Value) -> Option<f64> {
    v.as_f64().filter(|n| n.is_finite())
}

// ---------------------------------------------------------------------------
// Validation (one file, no chain knowledge beyond "does the parent exist")
// ---------------------------------------------------------------------------

fn check_number_map(value: &Value, path: &str, names: &[String], issues: &mut Vec<ThemeIssue>, range: Option<(f64, f64)>) {
    let Some(obj) = value.as_object() else {
        issues.push(issue(path, "expected an object of token values"));
        return;
    };
    for (name, v) in obj {
        let at = format!("{path}.{name}");
        if !names_include(names, name) {
            issues.push(issue(at, format!("unknown token; known: {}", known(names))));
        } else if let Some(n) = is_finite_number(v) {
            if let Some((lo, hi)) = range {
                if n < lo || n > hi {
                    issues.push(issue(at, format!("expected {}–{}", json::number_to_string(lo), json::number_to_string(hi))));
                }
            }
        } else {
            issues.push(issue(at, "expected a number"));
        }
    }
}

fn check_easing_map(value: &Value, path: &str, names: &[String], issues: &mut Vec<ThemeIssue>) {
    let Some(obj) = value.as_object() else {
        issues.push(issue(path, "expected an object of easing curves"));
        return;
    };
    for (name, v) in obj {
        let at = format!("{path}.{name}");
        if !names_include(names, name) {
            issues.push(issue(at, format!("unknown token; known: {}", known(names))));
        } else if !v.as_array().is_some_and(|a| a.len() == 4 && a.iter().all(|n| is_finite_number(n).is_some())) {
            issues.push(issue(at, "expected [x1, y1, x2, y2]"));
        }
    }
}

fn check_shadow(value: &Value, path: &str, issues: &mut Vec<ThemeIssue>) {
    let Some(layers) = value.as_array() else {
        issues.push(issue(path, "expected a list of shadow layers"));
        return;
    };
    for (i, layer) in layers.iter().enumerate() {
        let at = format!("{path}[{i}]");
        let Some(layer) = layer.as_object() else {
            issues.push(issue(at, "expected {x, y, blur, spread, color}"));
            continue;
        };
        for k in ["x", "y", "blur", "spread"] {
            if !layer.get(k).is_some_and(Value::is_number) {
                issues.push(issue(format!("{at}.{k}"), "expected a number"));
            }
        }
        if !layer.get("color").is_some_and(is_theme_hex) {
            issues.push(issue(format!("{at}.color"), "expected #rrggbb or #rrggbbaa"));
        }
    }
}

fn check_mode(value: &Value, path: &str, issues: &mut Vec<ThemeIssue>) {
    let Some(obj) = value.as_object() else {
        issues.push(issue(path, "expected {color, shadow}"));
        return;
    };
    for (group, entries) in obj {
        if !MODE_GROUPS.contains(&group.as_str()) {
            issues.push(issue(format!("{path}.{group}"), "unknown mode group; known: color|shadow"));
            continue;
        }
        let Some(entries) = entries.as_object() else {
            issues.push(issue(format!("{path}.{group}"), "expected an object of token values"));
            continue;
        };
        let names = token_names(group).map(Vec::as_slice).unwrap_or(&[]);
        for (name, v) in entries {
            let at = format!("{path}.{group}.{name}");
            if !names_include(names, name) {
                issues.push(issue(at, format!("unknown token; known: {}", known(names))));
            } else if group == "color" && !is_theme_hex(v) {
                issues.push(issue(at, "expected #rrggbb or #rrggbbaa (lowercase); the builder converts oklch/hsl on import"));
            } else if group == "shadow" {
                check_shadow(v, &at, issues);
            }
        }
    }
}

fn check_modes(value: &Value, path: &str, issues: &mut Vec<ThemeIssue>) {
    let Some(modes) = value.as_object() else {
        issues.push(issue(path, "expected {light, dark}"));
        return;
    };
    for (mode, v) in modes {
        if Mode::parse(mode).is_none() {
            issues.push(issue(format!("{path}.{mode}"), "unknown mode; known: light|dark"));
        } else {
            check_mode(v, &format!("{path}.{mode}"), issues);
        }
    }
}

fn check_tokens(value: &Value, path: &str, issues: &mut Vec<ThemeIssue>) {
    let Some(obj) = value.as_object() else {
        issues.push(issue(path, "expected the token groups"));
        return;
    };
    for (group, entries) in obj {
        let at = format!("{path}.{group}");
        if group == "type" {
            let Some(subs) = entries.as_object() else {
                issues.push(issue(at, "expected {size, lineHeight, weight, family}"));
                continue;
            };
            for (sub, map) in subs {
                let g = format!("type.{sub}");
                let Some(names) = token_names(&g) else {
                    issues.push(issue(format!("{at}.{sub}"), "unknown type group; known: size|lineHeight|weight|family"));
                    continue;
                };
                if STRING_GROUPS.contains(&g.as_str()) {
                    let Some(map) = map.as_object() else {
                        issues.push(issue(format!("{at}.{sub}"), "expected an object of family names"));
                        continue;
                    };
                    for (name, v) in map {
                        if !names_include(names, name) {
                            issues.push(issue(format!("{at}.{sub}.{name}"), format!("unknown token; known: {}", known(names))));
                        } else if v.as_str().is_none_or(str::is_empty) {
                            issues.push(issue(format!("{at}.{sub}.{name}"), "expected a font family name"));
                        }
                    }
                } else {
                    check_number_map(map, &format!("{at}.{sub}"), names, issues, None);
                }
            }
            continue;
        }
        if MODE_GROUPS.contains(&group.as_str()) {
            issues.push(issue(at, format!("{group} values live under modes.light / modes.dark")));
            continue;
        }
        let Some(names) = token_names(group) else {
            let groups: Vec<&str> = token_groups_in_order()
                .map(|(g, _)| g)
                .filter(|g| !g.starts_with("type.") && !MODE_GROUPS.contains(g))
                .collect();
            issues.push(issue(at, format!("unknown token group; known: {}|type", known(&groups))));
            continue;
        };
        if TUPLE_GROUPS.contains(&group.as_str()) {
            check_easing_map(entries, &at, names, issues);
            continue;
        }
        let range = match group.as_str() {
            "opacity" => Some((0.0, 1.0)),
            "density" => Some((0.5, 2.0)),
            "scale" => Some((0.5, 1.5)),
            _ => None,
        };
        check_number_map(entries, &at, names, issues, range);
    }
}

fn check_fonts(value: &Value, path: &str, issues: &mut Vec<ThemeIssue>) {
    let Some(obj) = value.as_object() else {
        issues.push(issue(path, "expected an object keyed by family name"));
        return;
    };
    for (family, spec) in obj {
        let at = format!("{path}.{family}");
        let Some(spec) = spec.as_object() else {
            issues.push(issue(at, "expected {fallback?, weights?, source?}"));
            continue;
        };
        for key in spec.keys() {
            if !["fallback", "weights", "source"].contains(&key.as_str()) {
                issues.push(issue(format!("{at}.{key}"), "unknown font key; known: fallback|weights|source"));
            }
        }
        if spec.get("fallback").is_some_and(|v| !v.is_string()) {
            issues.push(issue(format!("{at}.fallback"), "expected a string"));
        }
        if let Some(w) = spec.get("weights") {
            if !w.as_array().is_some_and(|a| a.iter().all(Value::is_number)) {
                issues.push(issue(format!("{at}.weights"), "expected a list of numbers"));
            }
        }
        if let Some(s) = spec.get("source") {
            if s.as_str() != Some("system") && s.as_str() != Some("host") {
                issues.push(issue(format!("{at}.source"), "expected system|host"));
            }
        }
    }
}

/// #EXP-1876: a recipe gradient: style.json's shape, a stop colour a
/// literal hex (themes keep literals) or a known `$color.*` token.
fn is_theme_gradient(value: &Value) -> bool {
    let Some(g) = value.as_object() else { return false };
    if !g.get("angle").and_then(Value::as_f64).is_some_and(f64::is_finite) || g.keys().any(|k| k != "angle" && k != "stops") {
        return false;
    }
    let Some(stops) = g.get("stops").and_then(Value::as_array) else { return false };
    stops.len() >= 2
        && stops.iter().all(|stop| {
            let offset_ok = stop.get("offset").and_then(Value::as_f64).is_some_and(|o| (0.0..=1.0).contains(&o));
            let color = stop.get("color").cloned().unwrap_or(Value::Null);
            let color_ok = match parse_token_ref(&color) {
                Some((group, name)) => group == "color" && token_names("color").is_some_and(|names| names_include(names, &name)),
                None => is_theme_hex(&color),
            };
            offset_ok && color_ok
        })
}

fn check_recipe_value(key: &str, value: &Value, path: &str, issues: &mut Vec<ThemeIssue>) {
    if key == "native" {
        if !value.is_boolean() {
            issues.push(issue(path, "expected true|false"));
        }
        return;
    }
    if key == "backgroundClip" {
        if !value.as_str().is_some_and(|v| BACKGROUND_CLIPS.contains(&v)) {
            issues.push(issue(path, format!("expected {}", known(&BACKGROUND_CLIPS))));
        }
        return;
    }
    if key == "backgroundGradient" {
        if !is_theme_gradient(value) {
            issues.push(issue(path, "expected {angle, stops: [{color, offset 0..1}, …]} with two or more stops, each colour #rrggbb, #rrggbbaa or $color.<name>"));
        }
        return;
    }
    if ENUM_KEYS.contains(&key) {
        let allowed = style_key_enum(key);
        if !allowed.iter().any(|a| json::strict_eq(a, value)) {
            let names: Vec<String> = allowed.iter().map(json::to_js_string).collect();
            issues.push(issue(path, format!("expected {}", known(&names))));
        }
        return;
    }
    if key == "transform" {
        if !value.as_str().is_some_and(crate::style_check::is_transform) {
            issues.push(issue(path, "expected translate(Xpx, Ypx), scale(N) and/or rotate(Ndeg)"));
        }
        return;
    }
    let groups = key_groups(key);
    if let Some((group, name)) = parse_token_ref(value) {
        if !groups.contains(&group.as_str()) {
            if groups.is_empty() {
                issues.push(issue(path, "expected a number, not a token"));
            } else {
                issues.push(issue(path, format!("expected a ${} token, got ${group}", groups.join("|$"))));
            }
        } else if !token_names(&group).is_some_and(|names| names_include(names, &name)) {
            let names = token_names(&group).map(Vec::as_slice).unwrap_or(&[]);
            issues.push(issue(path, format!("unknown token {}; known: {}", value.as_str().unwrap_or(""), known(names))));
        }
        return;
    }
    if COLOR_KEYS.contains(&key) {
        if !is_theme_hex(value) {
            issues.push(issue(path, "expected #rrggbb, #rrggbbaa or $color.<name>"));
        }
        return;
    }
    if TOKEN_ONLY_KEYS.contains(&key) {
        issues.push(issue(path, format!("expected a ${}.<name> token", groups.first().copied().unwrap_or(""))));
        return;
    }
    if PERCENT_KEYS.contains(&key) {
        if is_percent(value) {
            return;
        }
        if is_finite_number(value).is_none() {
            issues.push(issue(path, format!("expected a number, a percentage 0–100% or a ${} token", groups.join("|$"))));
            return;
        }
    }
    let weights = style_key_enum("fontWeight");
    match is_finite_number(value) {
        None if groups.is_empty() => issues.push(issue(path, "expected a number")),
        None => issues.push(issue(path, format!("expected a number or a ${} token", groups.join("|$")))),
        Some(n) if key == "opacity" && !(0.0..=1.0).contains(&n) => issues.push(issue(path, "expected 0–1")),
        Some(n) if key == "fontWeight" && !weights.iter().any(|w| w.as_f64() == Some(n)) => {
            let names: Vec<String> = weights.iter().map(json::to_js_string).collect();
            issues.push(issue(path, format!("expected {} or $type.weight.<name>", known(&names))))
        }
        Some(_) => {}
    }
}

fn check_rule(rule: &Value, path: &str, spec: &PartSpec, issues: &mut Vec<ThemeIssue>) {
    let Some(rule) = rule.as_object() else {
        issues.push(issue(path, "expected {when?, style}"));
        return;
    };
    for key in rule.keys() {
        if key != "when" && key != "style" {
            issues.push(issue(format!("{path}.{key}"), "unknown rule key; known: when|style"));
        }
    }
    if let Some(when) = rule.get("when") {
        match when.as_object() {
            None => issues.push(issue(format!("{path}.when"), "expected an object of recipe props")),
            Some(when) => {
                for (k, v) in when {
                    let at = format!("{path}.when.{k}");
                    if k == "state" {
                        let states: Vec<&Value> = match v {
                            Value::Array(a) => a.iter().collect(),
                            other => vec![other],
                        };
                        for s in states {
                            if !s.as_str().is_some_and(|s| RECIPE_STATES.contains(&s)) {
                                issues.push(issue(at.clone(), format!("unknown state; known: {}", known(RECIPE_STATES))));
                            }
                        }
                    } else if !names_include(&spec.props, k) {
                        let mut names = vec!["state".to_string()];
                        names.extend(spec.props.iter().cloned());
                        issues.push(issue(at, format!("not a recipe prop of this part; known: {}", known(&names))));
                    } else {
                        let ok = |x: &Value| x.is_string() || x.is_number() || x.is_boolean();
                        if !(ok(v) || v.as_array().is_some_and(|a| a.iter().all(ok))) {
                            issues.push(issue(at, "expected a value or a list of values"));
                        }
                    }
                }
            }
        }
    }
    let Some(style) = rule.get("style").and_then(Value::as_object) else {
        issues.push(issue(format!("{path}.style"), "expected a style object"));
        return;
    };
    for (key, value) in style {
        let at = format!("{path}.style.{key}");
        if !RECIPE_KEYS.contains(&key.as_str()) {
            issues.push(issue(at, format!("not a recipe key; known: {}", known(RECIPE_KEYS))));
        } else {
            check_recipe_value(key, value, &at, issues);
        }
    }
}

fn check_recipes(value: &Value, path: &str, parts: &IndexMap<String, PartSpec>, issues: &mut Vec<ThemeIssue>) {
    let Some(obj) = value.as_object() else {
        issues.push(issue(path, "expected an object keyed by component"));
        return;
    };
    for (component, by_part) in obj {
        let at = format!("{path}.{component}");
        let Some(spec) = parts.get(component) else {
            issues.push(issue(at, "unknown component"));
            continue;
        };
        let Some(by_part) = by_part.as_object() else {
            issues.push(issue(at, format!("expected an object keyed by part; known: {}", known(&spec.parts))));
            continue;
        };
        for (part, rules) in by_part {
            let at_part = format!("{at}.{part}");
            if !names_include(&spec.parts, part) {
                issues.push(issue(at_part, format!("unknown part; known: {}", known(&spec.parts))));
                continue;
            }
            let Some(rules) = rules.as_array() else {
                issues.push(issue(at_part, "expected a list of rules [{when?, style}]"));
                continue;
            };
            for (i, rule) in rules.iter().enumerate() {
                check_rule(rule, &format!("{at_part}[{i}]"), spec, issues);
            }
        }
    }
}

/// The recipe index for the options' view (the cached core one when the
/// view is the core).
fn index_for(view: &CatalogView) -> Arc<RecipeIndex> {
    if std::ptr::eq(view, &**CORE_VIEW) {
        RecipeIndex::core()
    } else {
        Arc::new(RecipeIndex::new(view))
    }
}

/// Every problem in ONE theme file, each with a path and a readable
/// message. Never panics: a non-object is one issue.
pub fn validate_theme(source: &Value, options: &ThemeOptions) -> Vec<ThemeIssue> {
    let mut issues = Vec::new();
    let Some(src) = source.as_object() else {
        return vec![issue("theme", "expected a theme object {id, name, modes, tokens, recipes}")];
    };
    // Round 4 (VAPP-103): the schema id is READ: a theme written for
    // another (or no) format version is refused outright.
    if src.get("$schema").and_then(Value::as_str) != Some(THEME_SCHEMA_ID) {
        issues.push(issue("$schema", format!("expected \"{THEME_SCHEMA_ID}\"")));
    }
    if !src.get("id").and_then(Value::as_str).is_some_and(is_kebab_id) {
        issues.push(issue("id", "expected a kebab-case id"));
    }
    if src.get("name").and_then(Value::as_str).is_none_or(str::is_empty) {
        issues.push(issue("name", "expected a name"));
    }
    for key in src.keys() {
        if !THEME_KEYS.contains(&key.as_str()) {
            issues.push(issue(key.clone(), "unknown theme key; known: id|name|extends|modes|contrast|tokens|fonts|recipes"));
        }
    }
    if let Some(ext) = src.get("extends") {
        let parents: Vec<&str> = options.themes.iter().map(|t| t.id().unwrap_or("")).collect();
        match ext.as_str() {
            None => issues.push(issue("extends", "expected a theme id")),
            Some(e) if !parents.contains(&e) => issues.push(issue("extends", format!("unknown theme \"{e}\"; known: {}", known(&parents)))),
            Some(e) if src.get("id").and_then(Value::as_str) == Some(e) => issues.push(issue("extends", "a theme cannot extend itself")),
            Some(_) => {}
        }
    }
    if let Some(modes) = src.get("modes") {
        check_modes(modes, "modes", &mut issues);
    }
    if let Some(contrast) = src.get("contrast") {
        check_modes(contrast, "contrast", &mut issues);
    }
    if let Some(tokens) = src.get("tokens") {
        check_tokens(tokens, "tokens", &mut issues);
    }
    if let Some(fonts) = src.get("fonts") {
        check_fonts(fonts, "fonts", &mut issues);
    }
    if let Some(recipes) = src.get("recipes") {
        check_recipes(recipes, "recipes", &index_for(options.view).parts, &mut issues);
    }
    issues
}

// ---------------------------------------------------------------------------
// Resolution: flatten the chain, check completeness
// ---------------------------------------------------------------------------

fn empty_theme(source: &Map<String, Value>) -> ResolvedTheme {
    ResolvedTheme {
        id: source.get("id").and_then(Value::as_str).unwrap_or_default().to_string(),
        name: source.get("name").and_then(Value::as_str).unwrap_or_default().to_string(),
        ..ResolvedTheme::default()
    }
}

fn overlay_mode_source(tm: &mut ThemeMode, m: Option<&Value>) {
    let Some(m) = m else { return };
    for (name, v) in m.get("color").and_then(Value::as_object).into_iter().flatten() {
        tm.color.insert(name.clone(), v.as_str().unwrap_or_default().to_string());
    }
    for (name, v) in m.get("shadow").and_then(Value::as_object).into_iter().flatten() {
        let layers: Vec<Shadow> = serde_json::from_value(v.clone()).unwrap_or_default();
        tm.shadow.insert(name.clone(), layers);
    }
}

fn overlay_mode(tm: &mut ThemeMode, from: &ThemeMode) {
    for (k, v) in &from.color {
        tm.color.insert(k.clone(), v.clone());
    }
    for (k, v) in &from.shadow {
        tm.shadow.insert(k.clone(), v.clone());
    }
}

/// Merge a VALIDATED source over the target (TS `overlay`).
fn overlay(target: &mut ResolvedTheme, source: &Value) {
    for mode in Mode::ALL {
        overlay_mode_source(target.modes.get_mut(mode), source.get("modes").and_then(|ms| ms.get(mode.as_str())));
        overlay_mode_source(target.contrast.get_mut(mode), source.get("contrast").and_then(|ms| ms.get(mode.as_str())));
    }
    if let Some(t) = source.get("tokens") {
        for group in NUMBER_GROUPS {
            let table = target.tokens.numbers_mut(group).expect("number group");
            for (name, v) in t.get(group).and_then(Value::as_object).into_iter().flatten() {
                table.insert(name.clone(), v.as_f64().unwrap_or_default());
            }
        }
        for (name, v) in t.get("ease").and_then(Value::as_object).into_iter().flatten() {
            let curve: Vec<f64> = v.as_array().map(|a| a.iter().filter_map(Value::as_f64).collect()).unwrap_or_default();
            target.tokens.ease.insert(name.clone(), curve);
        }
        for sub in TYPE_SUBS {
            let entries = t.get("type").and_then(|ty| ty.get(sub)).and_then(Value::as_object);
            for (name, v) in entries.into_iter().flatten() {
                if sub == "family" {
                    target.tokens.r#type.family.insert(name.clone(), v.as_str().unwrap_or_default().to_string());
                } else if let Some(table) = target.tokens.r#type.numbers_mut(sub) {
                    table.insert(name.clone(), v.as_f64().unwrap_or_default());
                }
            }
        }
    }
    for (family, spec) in source.get("fonts").and_then(Value::as_object).into_iter().flatten() {
        let spec: FontSpec = serde_json::from_value(spec.clone()).unwrap_or_default();
        target.fonts.insert(family.clone(), spec);
    }
    for (component, by_part) in source.get("recipes").and_then(Value::as_object).into_iter().flatten() {
        let parts = target.recipes.entry(component.clone()).or_default();
        for (part, rules) in by_part.as_object().into_iter().flatten() {
            let rules: Vec<RecipeRule> = serde_json::from_value(rules.clone()).unwrap_or_default();
            parts.entry(part.clone()).or_default().extend(rules);
        }
    }
}

fn overlay_resolved(target: &mut ResolvedTheme, parent: &ResolvedTheme) {
    for mode in Mode::ALL {
        overlay_mode(target.modes.get_mut(mode), parent.modes.get(mode));
        overlay_mode(target.contrast.get_mut(mode), parent.contrast.get(mode));
    }
    target.tokens = parent.tokens.clone();
    target.fonts = parent.fonts.clone();
    target.recipes = parent.recipes.clone();
}

/// The token names the merged theme still lacks, as issues.
fn completeness(theme: &ResolvedTheme) -> Vec<ThemeIssue> {
    let mut issues = Vec::new();
    for (group, names) in token_groups_in_order() {
        for name in names {
            if MODE_GROUPS.contains(&group) {
                for mode in Mode::ALL {
                    let m = theme.modes.get(mode);
                    let present = if group == "color" { m.color.contains_key(name) } else { m.shadow.contains_key(name) };
                    if !present {
                        issues.push(issue(format!("modes.{}.{group}.{name}", mode.as_str()), format!("missing value for ${group}.{name}")));
                    }
                }
                continue;
            }
            let present = if group == "type.family" {
                theme.tokens.r#type.family.contains_key(name)
            } else if group == "ease" {
                theme.tokens.ease.contains_key(name)
            } else {
                theme.tokens.numbers(group).is_some_and(|t| t.contains_key(name))
            };
            if !present {
                issues.push(issue(format!("tokens.{group}.{name}"), format!("missing value for ${group}.{name}")));
            }
        }
    }
    for family in theme.tokens.r#type.family.values() {
        if !theme.fonts.contains_key(family) {
            issues.push(issue(format!("fonts.{family}"), "family named by tokens.type.family has no fonts entry"));
        }
    }
    issues
}

enum Link<'a> {
    Source(&'a Value),
    Resolved(&'a ResolvedTheme),
}

/// The links a chain needs, root first; an issue when a link is missing.
fn chain_of<'a>(source: &'a Value, options: &ThemeOptions<'a>) -> Result<Vec<Link<'a>>, ThemeIssue> {
    let id_of = |v: &Value| v.get("id").and_then(Value::as_str).unwrap_or("").to_string();
    let mut chain = vec![Link::Source(source)];
    let mut seen = vec![id_of(source)];
    let mut current = source;
    while let Some(parent_id) = current.get("extends").and_then(Value::as_str).filter(|s| !s.is_empty()) {
        let Some(parent) = options.themes.iter().find(|t| t.id() == Some(parent_id)) else {
            return Err(issue("extends", format!("unknown theme \"{parent_id}\"")));
        };
        let pid = parent.id().unwrap_or("").to_string();
        if seen.contains(&pid) {
            seen.push(pid);
            return Err(issue("extends", format!("cycle: {}", seen.join(" → "))));
        }
        seen.push(pid);
        match parent {
            ThemeRef::Resolved(t) => {
                chain.insert(0, Link::Resolved(t));
                break;
            }
            ThemeRef::Source(v) => {
                chain.insert(0, Link::Source(v));
                current = v;
            }
        }
    }
    Ok(chain)
}

/// Validate + flatten, returning issues instead of failing loudly.
pub fn try_load_theme(source: &Value, options: &ThemeOptions) -> Result<ResolvedTheme, Vec<ThemeIssue>> {
    let issues = validate_theme(source, options);
    if !issues.is_empty() {
        return Err(issues);
    }
    let src = source.as_object().expect("validated");
    let chain = chain_of(source, options).map_err(|i| vec![i])?;
    let mut theme = empty_theme(src);
    let last = chain.len() - 1;
    for (i, link) in chain.iter().enumerate() {
        match link {
            Link::Resolved(parent) => {
                overlay_resolved(&mut theme, parent);
                theme.chain.extend(parent.chain.iter().cloned());
            }
            Link::Source(v) => {
                let id = v.get("id").and_then(Value::as_str).unwrap_or("").to_string();
                if i != last {
                    let parent_issues = validate_theme(v, options);
                    if !parent_issues.is_empty() {
                        return Err(parent_issues
                            .into_iter()
                            .map(|p| issue(format!("extends({id}).{}", p.path), p.message))
                            .collect());
                    }
                }
                overlay(&mut theme, v);
                theme.chain.push(id);
            }
        }
    }
    derive_colors(&mut theme);
    let missing = completeness(&theme);
    if !missing.is_empty() {
        return Err(missing);
    }
    Ok(theme)
}

/// `#rrggbb[aa]` with its alpha scaled by `factor` (rounded to a byte).
fn with_alpha(hex: &str, factor: f64) -> String {
    let alpha = hex.get(7..9).and_then(|a| u8::from_str_radix(a, 16).ok()).unwrap_or(255);
    format!("{}{:02x}", &hex[..7.min(hex.len())], (f64::from(alpha) * factor).round() as u8)
}

/// #VAPP-258 (catalog/tokens.json `color.link`): a colour token appended
/// after themes shipped takes a sibling's value when the chain sets none, so
/// every older theme stays complete: `link` = `primary`, #EDE-65
/// `borderStrong` = `border`, #EXP-1629 `ghostHover` = `accent`,
/// `strokeActive` = `ring`, `destructiveHover` = `destructive` at 10 %
/// alpha in light and 20 % in dark (web's destructive menu item highlight,
/// `bg-destructive/10` / `dark:bg-destructive/20`); #EXP-2419
/// `secondaryFill` = `secondary`, `destructiveFill` = `destructive`; #EXP-2420
/// `strokeSection` = `border`; #EXP-2941 `switchTrack` = `accent`,
/// `switchThumb` = `foreground`; #EXP-2455 `destructiveBorder` /
/// `destructiveSubtle` = `destructive` at 50 % / 10 % alpha.
fn derive_colors(theme: &mut ResolvedTheme) {
    for mode in Mode::ALL {
        let m = theme.modes.get_mut(mode);
        if !m.color.contains_key("destructiveHover") {
            if let Some(value) = m.color.get("destructive").cloned() {
                let factor = if mode == Mode::Dark { 0.2 } else { 0.1 };
                m.color.insert("destructiveHover".to_string(), with_alpha(&value, factor));
            }
        }
        // #EXP-2455: the quiet error stroke and wash = `destructive` at 50 % / 10 % alpha.
        for (name, factor) in [("destructiveBorder", 0.5), ("destructiveSubtle", 0.1)] {
            if !m.color.contains_key(name) {
                if let Some(value) = m.color.get("destructive").cloned() {
                    m.color.insert(name.to_string(), with_alpha(&value, factor));
                }
            }
        }
        // #EDE-95: search marks = `warning` at 30 % / 60 % alpha when the chain sets none.
        for (name, factor) in [("match", 0.3), ("matchCurrent", 0.6)] {
            if !m.color.contains_key(name) {
                if let Some(value) = m.color.get("warning").cloned() {
                    m.color.insert(name.to_string(), with_alpha(&value, factor));
                }
            }
        }
        for (name, from) in [("link", "primary"), ("borderStrong", "border"), ("ghostHover", "accent"), ("strokeActive", "ring"), ("bubbleOwn", "popover"), ("sheenFrom", "foreground"), ("sheenTo", "foreground"), ("secondaryFill", "secondary"), ("destructiveFill", "destructive"), ("strokeSection", "border"), ("dialog", "popover"), ("switchTrack", "accent"), ("switchThumb", "foreground")] {
            if !m.color.contains_key(name) {
                if let Some(value) = m.color.get(from).cloned() {
                    m.color.insert(name.to_string(), value);
                }
            }
        }
        // #EXP-2421: a filled Button's hover tints only its fill (the app's
        // `bg-primary/90`, `bg-secondary/80`, `bg-destructive/90`), never the label.
        for (name, from, factor) in [("primaryHover", "primary", 0.9), ("secondaryFillHover", "secondaryFill", 0.8), ("destructiveFillHover", "destructiveFill", 0.9)] {
            if !m.color.contains_key(name) {
                if let Some(value) = m.color.get(from).cloned() {
                    m.color.insert(name.to_string(), with_alpha(&value, factor));
                }
            }
        }
        // #EXP-1760: `shadow.popoverRing` = `popover` when the chain sets none.
        if !m.shadow.contains_key("popoverRing") {
            if let Some(value) = m.shadow.get("popover").cloned() {
                m.shadow.insert("popoverRing".to_string(), value);
            }
        }
    }
}

/// A theme file → the flat theme a painter uses, or ONE error listing every issue.
pub fn load_theme(source: &Value, options: &ThemeOptions) -> Result<ResolvedTheme, ThemeError> {
    try_load_theme(source, options).map_err(|issues| ThemeError {
        id: source.get("id").and_then(Value::as_str).unwrap_or("?").to_string(),
        issues,
    })
}

// ---------------------------------------------------------------------------
// Resolving values for one mode
// ---------------------------------------------------------------------------

fn numbers_value(m: &IndexMap<String, f64>) -> Value {
    Value::Object(m.iter().map(|(k, v)| (k.clone(), json::number(*v))).collect())
}

/// `$color.primary` in `dark` → `"#e5e5e5"`; `$spacing.md` → `12`;
/// `$shadow.sm` → the layers; `$type.family.sans` → `"Inter"`. `None` when
/// not a token (or not one this theme has).
pub fn resolve_token(theme: &ResolvedTheme, reference: &Value, mode: Mode) -> Option<Value> {
    let (group, name) = parse_token_ref(reference)?;
    let m = theme.modes.get(mode);
    match group.as_str() {
        "color" => m.color.get(&name).map(|c| Value::String(c.clone())),
        "shadow" => m.shadow.get(&name).map(|l| serde_json::to_value(l).expect("shadow")),
        "type.family" => theme.tokens.r#type.family.get(&name).map(|f| Value::String(f.clone())),
        "ease" => theme.tokens.ease.get(&name).map(|c| Value::Array(c.iter().map(|n| json::number(*n)).collect())),
        // `$type.size` names a whole sub-table, like the TS lookup does.
        "type" => match name.as_str() {
            "family" => serde_json::to_value(&theme.tokens.r#type.family).ok(),
            sub => theme.tokens.r#type.numbers(sub).map(numbers_value),
        },
        g => theme.tokens.numbers(g).and_then(|t| t.get(&name)).map(|v| json::number(*v)),
    }
}

/// A media key with its `$breakpoint.<name>` replaced by the theme's px
/// (`resolveConditionKey`); any other key passes.
pub fn resolve_condition_key(theme: &ResolvedTheme, key: &str) -> String {
    let Some(condition) = crate::conditions::parse_media_condition(key) else { return key.to_string() };
    let Some(name) = crate::conditions::breakpoint_ref(&condition.value) else { return key.to_string() };
    match theme.tokens.breakpoint.get(name) {
        Some(px) => key.replace(&condition.value, &format!("{}px", json::number_to_string(*px))),
        None => key.to_string(),
    }
}

fn resolve_style_value(theme: &ResolvedTheme, value: &Value, mode: Mode) -> Value {
    match value {
        Value::Array(items) => Value::Array(items.iter().map(|v| resolve_style_value(theme, v, mode)).collect()),
        Value::Object(nested) => Value::Object(resolve_style_values(theme, nested, mode)),
        Value::String(s) if s.starts_with('$') => resolve_token(theme, value, mode).unwrap_or_else(|| value.clone()),
        other => other.clone(),
    }
}

/// Every token reference in a style object replaced by its value for the
/// mode (nested condition blocks, gradients and arrays included, and the
/// `$breakpoint` tokens inside media keys); other values pass through.
pub fn resolve_style_values(theme: &ResolvedTheme, style: &Props, mode: Mode) -> Props {
    let mut out = Props::new();
    for (key, value) in style {
        out.insert(resolve_condition_key(theme, key), resolve_style_value(theme, value, mode));
    }
    out
}

// ---------------------------------------------------------------------------
// Surface settings: mode, density, contrast (round 1)
// ---------------------------------------------------------------------------

/// What a host asks for: a mode, or `system` = the platform's preference.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ModeSetting {
    Light,
    Dark,
    #[default]
    System,
}

impl ModeSetting {
    pub fn parse(s: &str) -> Option<ModeSetting> {
        match s {
            "light" => Some(ModeSetting::Light),
            "dark" => Some(ModeSetting::Dark),
            "system" => Some(ModeSetting::System),
            _ => None,
        }
    }
}

/// `system` → what the platform prefers; a mode stays itself.
pub fn resolve_mode(setting: ModeSetting, system_prefers_dark: bool) -> Mode {
    match setting {
        ModeSetting::Light => Mode::Light,
        ModeSetting::Dark => Mode::Dark,
        ModeSetting::System => {
            if system_prefers_dark {
                Mode::Dark
            } else {
                Mode::Light
            }
        }
    }
}

/// The surface density; `default` = the tokens as written.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Density {
    Compact,
    #[default]
    Default,
    Comfortable,
}

impl Density {
    pub fn parse(s: &str) -> Option<Density> {
        match s {
            "compact" => Some(Density::Compact),
            "default" => Some(Density::Default),
            "comfortable" => Some(Density::Comfortable),
            _ => None,
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Density::Compact => "compact",
            Density::Default => "default",
            Density::Comfortable => "comfortable",
        }
    }
}

fn scaled(table: &IndexMap<String, f64>, factor: f64) -> IndexMap<String, f64> {
    table.iter().map(|(k, v)| (k.clone(), crate::expr::js_round(v * factor))).collect()
}

/// The theme a surface of this density runs with: `control` and `spacing`
/// scaled by the theme's `$density.<name>` multiplier and rounded to whole
/// px; `default` (or a theme without the multiplier) returns it unchanged.
/// Done once per surface, so every resolver and fixture stays
/// density-agnostic.
pub fn apply_density(theme: &ResolvedTheme, density: Density) -> ResolvedTheme {
    let Some(factor) = (density != Density::Default).then(|| theme.tokens.density.get(density.as_str()).copied()).flatten() else {
        return theme.clone();
    };
    let mut out = theme.clone();
    out.tokens.control = scaled(&theme.tokens.control, factor);
    out.tokens.spacing = scaled(&theme.tokens.spacing, factor);
    out
}

/// The theme with its high-contrast overlays merged into the modes (the
/// platform asked for more contrast). A theme without overlays is unchanged.
pub fn apply_contrast(theme: &ResolvedTheme) -> ResolvedTheme {
    let mut out = theme.clone();
    for mode in Mode::ALL {
        overlay_mode(out.modes.get_mut(mode), theme.contrast.get(mode));
    }
    out
}

/// An easing as CSS `cubic-bezier(…)`.
pub fn easing_css(curve: &[f64]) -> String {
    format!("cubic-bezier({})", curve.iter().map(|n| json::number_to_string(*n)).collect::<Vec<_>>().join(", "))
}

fn matches(rule: &RecipeRule, props: &Props, states: &[String]) -> bool {
    let Some(when) = &rule.when else { return true };
    for (key, want) in when {
        if key == "state" {
            let needed: Vec<&Value> = match want {
                Value::Array(a) => a.iter().collect(),
                other => vec![other],
            };
            if !needed.iter().all(|s| s.as_str().is_some_and(|s| states.iter().any(|x| x == s))) {
                return false;
            }
            continue;
        }
        let ok = match props.get(key) {
            None => false,
            Some(actual) => match want {
                Value::Array(list) => list.iter().any(|w| json::strict_eq(w, actual)),
                w => json::strict_eq(w, actual),
            },
        };
        if !ok {
            return false;
        }
    }
    true
}

/// The matching rules' styles merged in order (token refs kept).
/// How specific a rule is: one point per `when` condition (a `state` list
/// counts each state). VAPP-90: rules merge in SPECIFICITY order, like the
/// CSS the web renderer compiles them to — a base rule (no `when`) never
/// shadows a `checked`/`focus`/`variant` rule that sits before it, which is
/// what a child theme's appended base override used to do under plain
/// source order. Ties keep source order (later wins). Mirrors
/// `ruleSpecificity` in `packages/exponential-ui/src/theme.ts`.
pub fn rule_specificity(rule: &RecipeRule) -> usize {
    let Some(when) = &rule.when else { return 0 };
    when.iter()
        .map(|(key, want)| match (key.as_str(), want) {
            ("state", Value::Array(list)) => list.len(),
            _ => 1,
        })
        .sum()
}

pub fn recipe_style(theme: &ResolvedTheme, query: &RecipeQuery) -> Props {
    let mut out = Props::new();
    let Some(rules) = theme.recipes.get(&query.component).and_then(|p| p.get(&query.part)) else { return out };
    let mut ordered: Vec<(usize, &RecipeRule)> = rules.iter().enumerate().collect();
    // A stable sort: ties keep source order.
    ordered.sort_by_key(|(_, r)| rule_specificity(r));
    for (_, rule) in ordered {
        if matches(rule, &query.props, &query.states) {
            for (k, v) in &rule.style {
                out.insert(k.clone(), v.clone());
            }
        }
    }
    out
}

/// Does the query's recipe change under interaction `state` (`hover`)? True
/// when a rule names the state in `when.state` and every other `when` key
/// matches the query's props (the rule's OTHER states are not required: a
/// `[hover, checked]` rule counts while unchecked). Painters ask it to know
/// which nodes to track the pointer over.
pub fn recipe_reacts_to(theme: &ResolvedTheme, query: &RecipeQuery, state: &str) -> bool {
    let Some(rules) = theme.recipes.get(&query.component).and_then(|p| p.get(&query.part)) else { return false };
    rules.iter().any(|rule| {
        let Some(when) = &rule.when else { return false };
        let names_state = match when.get("state") {
            Some(Value::Array(list)) => list.iter().any(|s| s.as_str() == Some(state)),
            Some(v) => v.as_str() == Some(state),
            None => false,
        };
        names_state
            && when.iter().filter(|(k, _)| k.as_str() != "state").all(|(key, want)| match query.props.get(key) {
                None => false,
                Some(actual) => match want {
                    Value::Array(list) => list.iter().any(|w| json::strict_eq(w, actual)),
                    w => json::strict_eq(w, actual),
                },
            })
    })
}

/// A part's concrete visuals for one mode (`theme-recipes.json` locks it).
pub fn resolve_recipe(theme: &ResolvedTheme, query: &RecipeQuery, mode: Mode) -> Props {
    resolve_style_values(theme, &recipe_style(theme, query), mode)
}

/// The recipe query a NORMALIZED node answers to: its macro part, or the
/// native's root with its own recipe props.
pub fn node_recipe_query(node: &UiNode, index: &RecipeIndex) -> RecipeQuery {
    if let Some(r) = &node.recipe {
        return RecipeQuery::new(r.macro_.clone(), r.part.clone(), r.props.clone(), Vec::new());
    }
    RecipeQuery::new(node.component.clone(), "root", index.native_recipe_props(&node.component, &node.props), Vec::new())
}

/// What a painter paints a node with: native recipe < node style < macro
/// part recipe < the node style's authored keys, token references
/// resolved, condition blocks kept nested.
pub fn resolve_node_style(theme: &ResolvedTheme, node: &UiNode, mode: Mode, states: &[String], index: &RecipeIndex) -> Props {
    let own_query = RecipeQuery::new(node.component.clone(), "root", index.native_recipe_props(&node.component, &node.props), states.to_vec());
    let mut out = resolve_recipe(theme, &own_query, mode);
    let style = node.style.as_ref().map(|s| resolve_style_values(theme, s, mode)).unwrap_or_default();
    out.extend(style.clone());
    if let Some(recipe) = &node.recipe {
        let mut q = node_recipe_query(node, index);
        q.states = states.to_vec();
        out.extend(resolve_recipe(theme, &q, mode));
        for authored in &recipe.authored {
            let key = resolve_condition_key(theme, authored);
            if let Some(v) = style.get(&key) {
                out.insert(key, v.clone());
            }
        }
    }
    out
}

/// The shadow layers as one CSS `box-shadow` string (for web painters).
pub fn shadow_css(layers: &[Shadow]) -> String {
    if layers.is_empty() {
        return "none".into();
    }
    let n = json::number_to_string;
    layers
        .iter()
        .map(|l| format!("{}px {}px {}px {}px {}", n(l.x), n(l.y), n(l.blur), n(l.spread), l.color))
        .collect::<Vec<_>>()
        .join(", ")
}

// VAPP-106: these exercise `neutral` and `playful`, which only embed with
// the default-on `builtin-themes` feature (tests/generated_drift.rs covers
// the other state).
#[cfg(all(test, feature = "builtin-themes"))]
mod tests {
    /// VAPP-90: a conditioned rule wins over a LATER base rule (a child
    /// theme's appended override used to shadow every `checked`/`focus`
    /// rule under plain source order); ties keep source order.
    #[test]
    fn recipe_rules_merge_by_specificity() {
        use serde_json::json;
        let theme = crate::themes::builtin_theme("exponential").unwrap();
        let props = |checked: bool| crate::types::Props::from_iter([("checked".to_string(), json!(checked)), ("disabled".to_string(), json!(false))]);
        let on = super::resolve_recipe(&theme, &super::RecipeQuery::new("Switch", "track", props(true), vec!["checked".into()]), super::Mode::Dark);
        let off = super::resolve_recipe(&theme, &super::RecipeQuery::new("Switch", "track", props(false), vec![]), super::Mode::Dark);
        let color = |name: &str| theme.modes.dark.color.get(name).cloned().map(serde_json::Value::String);
        assert_eq!(on.get("backgroundColor").cloned(), color("primary"));
        assert_eq!(off.get("backgroundColor").cloned(), color("accent"));
        let playful = crate::themes::builtin_theme("playful").unwrap();
        let track = super::resolve_recipe(&playful, &super::RecipeQuery::new("Switch", "track", props(true), vec!["checked".into()]), super::Mode::Dark);
        assert_eq!(track.get("width").and_then(serde_json::Value::as_f64), Some(44.0));
        assert_eq!(super::rule_specificity(&super::RecipeRule { when: Some(serde_json::Map::from_iter([("state".to_string(), json!(["hover", "focus"])), ("variant".to_string(), json!("ghost"))])), style: Default::default() }), 3);
    }

    use super::*;
    use crate::themes::{builtin_refs, builtin_theme, builtin_themes, BUILTIN_THEME_IDS};
    use serde_json::json;

    fn q(component: &str, part: &str, props: Value, states: &[&str]) -> RecipeQuery {
        RecipeQuery::new(component, part, props.as_object().cloned().unwrap_or_default(), states.iter().map(|s| s.to_string()).collect())
    }

    #[test]
    fn the_four_built_ins_load_neutral_is_the_root() {
        assert_eq!(BUILTIN_THEME_IDS, ["neutral", "exponential", "playful", "orange"]);
        for theme in builtin_themes() {
            assert_eq!(theme.chain[0], "neutral");
            assert_eq!(theme.modes.light.color.len(), theme.modes.dark.color.len());
        }
        assert_eq!(builtin_theme("playful").unwrap().chain, ["neutral", "playful"]);
        assert_eq!(builtin_theme("exponential").unwrap().chain, ["neutral", "exponential"]);
        assert_eq!(builtin_theme("orange").unwrap().chain, ["neutral", "exponential", "orange"]);
    }

    #[test]
    fn the_exponential_theme_carries_the_apps_values() {
        let t = builtin_theme("exponential").unwrap();
        assert_eq!(t.tokens.spacing["md"], 12.0);
        assert_eq!(t.tokens.radius["lg"], 12.0);
        assert_eq!(t.tokens.r#type.family["sans"], "Inter");
        // #EXP-2419: the app's Button ladder (shadcn h-8/h-9/h-10, icon size-9).
        assert_eq!([t.tokens.control["buttonSm"], t.tokens.control["buttonMd"], t.tokens.control["buttonLg"], t.tokens.control["buttonIcon"]], [32.0, 36.0, 40.0, 36.0]);
        assert_eq!(t.modes.dark.color["destructiveFill"], "#ff646799");
        assert_eq!(t.modes.dark.color["background"], "#0a0a0a");
        assert_eq!(t.modes.light.color["background"], "#ffffff");
        let card = &t.modes.dark.color["card"];
        assert!(card.starts_with("#ffffff") && card.len() == 9);
    }

    #[test]
    fn playful_differs_from_neutral_where_it_says_so_and_inherits_the_rest() {
        let neutral = builtin_theme("neutral").unwrap();
        let playful = builtin_theme("playful").unwrap();
        assert_ne!(playful.tokens.radius["md"], neutral.tokens.radius["md"]);
        assert_eq!(playful.tokens.spacing, neutral.tokens.spacing);
        assert_eq!(playful.tokens.r#type.family["sans"], "Nunito");
        let button = |id: &str| resolve_recipe(&builtin_theme(id).unwrap(), &q("Button", "root", json!({"variant": "default", "size": "default"}), &[]), Mode::Light);
        assert_eq!(button("playful")["borderRadius"], json!(9999));
        assert_eq!(button("neutral")["borderRadius"], json!(8));
        assert_eq!(button("playful")["backgroundColor"], json!("#7c3aed"));
    }

    #[test]
    fn tokens_resolve_per_mode() {
        let n = builtin_theme("neutral").unwrap();
        assert_eq!(resolve_token(&n, &json!("$color.primary"), Mode::Light), Some(json!("#171717")));
        assert_eq!(resolve_token(&n, &json!("$color.primary"), Mode::Dark), Some(json!("#e5e5e5")));
        assert_eq!(resolve_token(&n, &json!("$spacing.md"), Mode::Light), Some(json!(12)));
        assert_eq!(resolve_token(&n, &json!("$type.family.sans"), Mode::Light), Some(json!("Geist")));
        assert_eq!(resolve_token(&n, &json!("$shadow.none"), Mode::Light), Some(json!([])));
        assert_eq!(resolve_token(&n, &json!("nope"), Mode::Light), None);
    }

    fn has(style: &Props, expected: Value) {
        for (k, v) in expected.as_object().unwrap() {
            assert!(style.get(k).is_some_and(|s| json::equal(s, v)), "{k}: {:?} != {v}", style.get(k));
        }
    }

    #[test]
    fn rules_merge_in_order_variant_size_and_state_compose() {
        let n = builtin_theme("neutral").unwrap();
        let r = |props: Value, states: &[&str]| resolve_recipe(&n, &q("Button", "root", props, states), Mode::Light);
        has(&r(json!({"variant": "default", "size": "default"}), &[]), json!({"height": 36, "backgroundColor": "#171717", "color": "#fafafa", "borderRadius": 8}));
        has(&r(json!({"variant": "outline", "size": "sm"}), &[]), json!({"height": 32, "borderWidth": 1, "borderColor": "#e5e5e5", "backgroundColor": "#ffffff"}));
        has(&r(json!({"variant": "outline", "size": "sm"}), &["hover"]), json!({"backgroundColor": "#f5f5f5"}));
        has(&r(json!({"variant": "ghost", "size": "icon"}), &[]), json!({"width": 36, "height": 36, "backgroundColor": "#00000000", "boxShadow": []}));
        // #EXP-1629: icon-xs = a 24 round square; a muted tone keeps its colour under the ghost hover fill.
        has(&r(json!({"variant": "ghost", "size": "icon-xs"}), &[]), json!({"width": 24, "height": 24, "borderRadius": 9999, "paddingHorizontal": 0}));
        has(&r(json!({"variant": "ghost", "size": "icon-xs", "tone": "muted"}), &[]), json!({"color": "#737373", "backgroundColor": "#00000000"}));
        has(&r(json!({"variant": "ghost", "size": "icon-xs", "tone": "muted"}), &["hover"]), json!({"color": "#737373", "backgroundColor": "#f5f5f5"}));
        has(&r(json!({"variant": "default", "size": "default"}), &["disabled"]), json!({"opacity": 0.5}));
        // #EXP-2421: hover tints only the fill (primary at 90 %), never the label.
        has(&r(json!({"variant": "default", "size": "default"}), &["hover"]), json!({"backgroundColor": "#171717e6", "color": "#fafafa"}));
        assert!(r(json!({"variant": "default", "size": "default"}), &["hover"]).get("opacity").is_none());
    }

    #[test]
    fn a_state_rule_needs_every_listed_state_a_list_value_matches_any() {
        let n = builtin_theme("neutral").unwrap();
        let style = resolve_recipe(&n, &q("Badge", "icon", json!({"variant": "outline"}), &[]), Mode::Dark);
        assert_eq!(style["color"], json!("#fafafa"));
    }

    #[test]
    fn node_precedence_native_recipe_then_node_style_then_macro_part_recipe() {
        // The Badge label node as the reducer emits it (Text + the Badge/label part).
        let n = builtin_theme("neutral").unwrap();
        let index = RecipeIndex::core();
        let mut label = UiNode::new("b.label", "Text");
        label.props = json!({"text": "New", "variant": "caption"}).as_object().cloned().unwrap();
        label.recipe = Some(crate::types::Recipe { macro_: "Badge".into(), part: "label".into(), props: json!({"variant": "destructive"}).as_object().cloned().unwrap(), authored: Vec::new() });
        let query = node_recipe_query(&label, &index);
        assert_eq!(query, q("Badge", "label", json!({"variant": "destructive"}), &[]));
        let style = resolve_node_style(&n, &label, Mode::Light, &[], &index);
        assert_eq!(style["fontSize"], json!(12));
        assert_eq!(style["color"], json!(n.modes.light.color["destructiveForeground"]));
        assert_eq!(style["fontWeight"], json!(500));
    }

    #[test]
    fn an_authors_style_on_a_plain_native_wins_over_its_recipe() {
        let n = builtin_theme("neutral").unwrap();
        let mut text = UiNode::new("t", "Text");
        text.props = json!({"text": "x", "variant": "muted"}).as_object().cloned().unwrap();
        text.style = json!({"color": "#ff0000"}).as_object().cloned();
        assert_eq!(resolve_node_style(&n, &text, Mode::Light, &[], &RecipeIndex::core())["color"], json!("#ff0000"));
    }

    fn expand(node: Value) -> UiNode {
        use crate::catalog::CORE_CATALOG_ID;
        use crate::reducer::{reduce_nested, ReduceOptions};
        reduce_nested(&serde_json::from_value(node).unwrap(), &ReduceOptions::new(CORE_CATALOG_ID)).root
    }

    #[test]
    fn vapp163_the_expander_lists_the_authors_keys_sorted() {
        let heading = expand(json!({"id": "h", "component": "Heading", "props": {"text": "Hi", "level": "h1"}, "style": {"fontSize": 40, "color": "$color.primaryForeground"}}));
        assert_eq!(heading.recipe.as_ref().unwrap().authored, vec!["color".to_string(), "fontSize".to_string()]);
        let plain = expand(json!({"id": "h", "component": "Heading", "props": {"text": "Hi"}}));
        assert!(plain.recipe.as_ref().unwrap().authored.is_empty());
        assert!(serde_json::to_value(plain.recipe.unwrap()).unwrap().get("authored").is_none());
    }

    #[test]
    fn vapp163_an_authors_style_on_a_heading_wins_over_its_part_recipe() {
        let index = RecipeIndex::core();
        let heading = expand(json!({"id": "h", "component": "Heading", "props": {"text": "Hi", "level": "h1"}, "style": {"fontSize": 40, "color": "$color.primaryForeground"}}));
        for id in ["playful", "neutral"] {
            let t = builtin_theme(id).unwrap();
            let style = resolve_node_style(&t, &heading, Mode::Light, &[], &index);
            assert_eq!(style["fontSize"], json!(40), "{id}");
            assert_eq!(style["color"], json!(t.modes.light.color["primaryForeground"]), "{id}");
            let recipe = resolve_recipe(&t, &q("Heading", "root", json!({"level": "h1"}), &[]), Mode::Light);
            assert_eq!(style["fontWeight"], recipe["fontWeight"], "{id}");
        }
    }

    #[test]
    fn vapp163_badge_author_background_wins_template_structure_still_loses() {
        let index = RecipeIndex::core();
        let badge = expand(json!({"id": "b", "component": "Badge", "props": {"text": "New"}, "style": {"backgroundColor": "#123456"}}));
        assert_eq!(badge.recipe.as_ref().unwrap().authored, vec!["backgroundColor".to_string()]);
        let neutral = builtin_theme("neutral").unwrap();
        assert_eq!(resolve_node_style(&neutral, &badge, Mode::Light, &[], &index)["backgroundColor"], json!("#123456"));
        let playful = builtin_theme("playful").unwrap();
        let style = resolve_node_style(&playful, &badge, Mode::Light, &[], &index);
        assert_eq!(style["backgroundColor"], json!("#123456"));
        assert!(badge.style.as_ref().unwrap().contains_key("borderRadius"));
        let recipe = resolve_recipe(&playful, &q("Badge", "root", json!({"variant": "default"}), &[]), Mode::Light);
        assert_eq!(style["borderRadius"], recipe["borderRadius"]);
    }

    #[test]
    fn vapp163_an_authored_condition_block_wins_with_its_media_key_resolved() {
        let playful = builtin_theme("playful").unwrap();
        let node = expand(json!({"id": "h", "component": "Heading", "props": {"text": "Hi"}, "style": {"@media (min-width: $breakpoint.md)": {"color": "#00ff00"}}}));
        assert_eq!(node.recipe.as_ref().unwrap().authored, vec!["@media (min-width: $breakpoint.md)".to_string()]);
        let style = resolve_node_style(&playful, &node, Mode::Light, &[], &RecipeIndex::core());
        let key = format!("@media (min-width: {}px)", json::number_to_string(playful.tokens.breakpoint["md"]));
        assert_eq!(style[&key], json!({"color": "#00ff00"}));
    }

    #[test]
    fn border_strong_is_the_ides_stroke_strong_in_exponential_and_border_elsewhere() {
        // #EDE-65 (catalog/tokens.json `color.borderStrong`).
        let exp = builtin_theme("exponential").unwrap();
        assert_eq!(exp.modes.dark.color["borderStrong"], "#ffffff1f");
        assert_eq!(exp.modes.light.color["borderStrong"], "#0000002e");
        assert_eq!(builtin_theme("orange").unwrap().modes.dark.color["borderStrong"], "#ffffff1f");
        for id in ["neutral", "playful"] {
            let t = builtin_theme(id).unwrap();
            assert_eq!(t.modes.light.color["borderStrong"], t.modes.light.color["border"]);
            assert_eq!(t.modes.dark.color["borderStrong"], t.modes.dark.color["border"]);
        }
    }

    #[test]
    fn popover_ring_is_gpui_components_popover_surface_in_exponential_and_popover_elsewhere() {
        // #EXP-1760 (catalog/tokens.json `shadow.popoverRing`): the 1 px ring
        // of the foreground at 10 % outside the box, then shadcn's md.
        let exp = builtin_theme("exponential").unwrap();
        let ring = &exp.modes.dark.shadow["popoverRing"];
        assert_eq!(ring.len(), 3);
        assert_eq!((ring[0].blur, ring[0].spread), (0.0, 1.0));
        for id in ["neutral", "playful"] {
            let t = builtin_theme(id).unwrap();
            assert_eq!(t.modes.light.shadow["popoverRing"], t.modes.light.shadow["popover"]);
            assert_eq!(t.modes.dark.shadow["popoverRing"], t.modes.dark.shadow["popover"]);
        }
    }

    #[test]
    fn ghost_hover_is_gpui_components_ghost_hover_in_exponential_and_accent_elsewhere() {
        // #EXP-1629 (catalog/tokens.json `color.ghostHover`).
        let exp = builtin_theme("exponential").unwrap();
        assert_eq!(exp.modes.dark.color["ghostHover"], "#ffffff0e");
        assert_eq!(exp.modes.light.color["ghostHover"], "#0000000a");
        for id in ["neutral", "playful"] {
            let t = builtin_theme(id).unwrap();
            assert_eq!(t.modes.light.color["ghostHover"], t.modes.light.color["accent"]);
            assert_eq!(t.modes.dark.color["ghostHover"], t.modes.dark.color["accent"]);
        }
    }

    #[test]
    fn a_destructive_menu_item_is_webs_destructive_dropdown_item() {
        // #EXP-1629 (catalog/tokens.json `color.destructiveHover`, recipes.json Menu `destructive`).
        for id in ["neutral", "exponential", "playful"] {
            let t = builtin_theme(id).unwrap();
            assert_eq!(t.modes.light.color["destructiveHover"], format!("{}1a", &t.modes.light.color["destructive"][..7]));
            assert_eq!(t.modes.dark.color["destructiveHover"], format!("{}33", &t.modes.dark.color["destructive"][..7]));
        }
    }

    #[test]
    fn stroke_active_is_the_glass_active_stroke_in_exponential_and_ring_elsewhere() {
        // catalog/tokens.json `color.strokeActive` (a focused box Input's stroke).
        let exp = builtin_theme("exponential").unwrap();
        assert_eq!(exp.modes.dark.color["strokeActive"], "#ffffff29");
        assert_eq!(exp.modes.light.color["strokeActive"], "#00000073");
        for id in ["neutral", "playful"] {
            let t = builtin_theme(id).unwrap();
            assert_eq!(t.modes.light.color["strokeActive"], t.modes.light.color["ring"]);
            assert_eq!(t.modes.dark.color["strokeActive"], t.modes.dark.color["ring"]);
        }
    }

    #[test]
    fn an_off_switch_is_a_solid_grey_in_exponential_light_and_the_accent_elsewhere() {
        // #EXP-2941 (catalog/tokens.json `color.switchTrack` / `switchThumb`).
        let exp = builtin_theme("exponential").unwrap();
        assert_eq!(exp.modes.dark.color["switchTrack"], exp.modes.dark.color["accent"]);
        assert_eq!(exp.modes.dark.color["switchThumb"], exp.modes.dark.color["foreground"]);
        assert_eq!(exp.modes.light.color["switchTrack"], "#8a8a90");
        assert_eq!(exp.modes.light.color["switchThumb"], "#ffffff");
        let t = builtin_theme("neutral").unwrap();
        assert_eq!(t.modes.light.color["switchTrack"], t.modes.light.color["accent"]);
        assert_eq!(t.modes.dark.color["switchThumb"], t.modes.dark.color["foreground"]);
    }

    #[test]
    fn the_exponential_message_bubble_is_the_ides_message_bubble() {
        // #EDE-65: crates/ui session_chat::message_bubble.
        let exp = builtin_theme("exponential").unwrap();
        let bubble = |side: &str| resolve_recipe(&exp, &q("MessageBubble", "bubble", json!({"side": side}), &[]), Mode::Dark);
        let boxed = json!({"borderRadius": 16, "borderTopLeftRadius": 16, "paddingHorizontal": 14, "paddingVertical": 10, "maxWidth": "62%", "borderWidth": 1});
        has(&bubble("in"), boxed.clone());
        has(&bubble("in"), json!({"backgroundColor": exp.modes.dark.color["popover"], "borderColor": "#ffffff1a"}));
        // #FEED-239: the viewer's own bubble has no leading inset.
        let mut own = boxed;
        own["maxWidth"] = json!("100%");
        has(&bubble("out"), own);
        // #EXP-1864: the own bubble's token, the same hairline.
        has(&bubble("out"), json!({"backgroundColor": "#132034", "borderColor": "#ffffff1a"}));
        assert_eq!(builtin_theme("neutral").unwrap().modes.dark.color["bubbleOwn"], builtin_theme("neutral").unwrap().modes.dark.color["popover"]);
        assert_eq!(resolve_recipe(&exp, &q("MessageBubble", "time", json!({}), &[]), Mode::Dark)["fontSize"], json!(10));
        assert!(resolve_recipe(&builtin_theme("neutral").unwrap(), &q("MessageBubble", "bubble", json!({"side": "in"}), &[]), Mode::Dark).get("maxWidth").is_none());
    }

    #[test]
    fn max_width_takes_a_percentage_and_border_top_left_radius_a_radius() {
        let refs = builtin_refs();
        let issues = |style: Value| -> Vec<String> {
            validate_theme(&json!({"$schema": THEME_SCHEMA_ID, "id": "t", "name": "T", "extends": "neutral", "recipes": {"MessageBubble": {"bubble": [{"style": style}]}}}), &ThemeOptions::core(&refs))
                .into_iter()
                .map(|i| i.message)
                .collect()
        };
        assert!(issues(json!({"maxWidth": "62%", "borderTopLeftRadius": "$radius.xl"})).is_empty());
        assert!(issues(json!({"maxWidth": 320})).is_empty());
        assert!(issues(json!({"maxWidth": "$spacing.xl"})).is_empty());
        for bad in ["120%", "62", "wide", ".5%", "62 %"] {
            assert!(issues(json!({"maxWidth": bad}))[0].starts_with("expected a number, a percentage"), "{bad}");
        }
        assert!(issues(json!({"borderTopLeftRadius": "16%"}))[0].starts_with("expected a number or a $radius|$spacing token"));
    }

    #[test]
    fn a_theme_that_changes_primary_and_the_button_radius_works_everywhere() {
        let refs = builtin_refs();
        let brand = load_theme(
            &json!({"$schema": THEME_SCHEMA_ID, "id": "brand", "name": "Brand", "extends": "neutral", "modes": {"light": {"color": {"primary": "#2563eb"}}}, "recipes": {"Button": {"root": [{"style": {"borderRadius": "$radius.full"}}]}}}),
            &ThemeOptions::core(&refs),
        )
        .unwrap();
        assert_eq!(brand.chain, ["neutral", "brand"]);
        assert_eq!(brand.modes.light.color["primary"], "#2563eb");
        assert_eq!(brand.modes.dark.color["primary"], "#e5e5e5");
        assert_eq!(brand.modes.light.color["secondary"], "#f5f5f5");
        has(&resolve_recipe(&brand, &q("Button", "root", json!({"variant": "default", "size": "sm"}), &[]), Mode::Light), json!({"backgroundColor": "#2563eb", "borderRadius": 9999, "height": 32}));
        assert_eq!(resolve_recipe(&brand, &q("Badge", "root", json!({"variant": "default"}), &[]), Mode::Light)["backgroundColor"], json!("#2563eb"));
        assert_eq!(resolve_recipe(&brand, &q("Text", "root", json!({"variant": "title", "tone": "primary"}), &[]), Mode::Light)["color"], json!("#2563eb"));
    }

    #[test]
    fn chains_of_chains_and_resolved_parents() {
        let refs = [ThemeRef::Resolved(builtin_theme("playful").unwrap())];
        let child = load_theme(&json!({"$schema": THEME_SCHEMA_ID, "id": "c", "name": "C", "extends": "playful", "tokens": {"spacing": {"md": 20}}}), &ThemeOptions::core(&refs)).unwrap();
        assert_eq!(child.chain, ["neutral", "playful", "c"]);
        assert_eq!(child.tokens.spacing["md"], 20.0);
        assert_eq!(child.tokens.radius["md"], 14.0);
    }

    #[test]
    fn source_chains_and_cycles() {
        let refs = [
            ThemeRef::Source(json!({"$schema": THEME_SCHEMA_ID, "id": "a", "name": "A", "extends": "b"})),
            ThemeRef::Source(json!({"$schema": THEME_SCHEMA_ID, "id": "b", "name": "B", "extends": "a"})),
        ];
        let err = try_load_theme(&json!({"$schema": THEME_SCHEMA_ID, "id": "c", "name": "C", "extends": "a"}), &ThemeOptions::core(&refs)).unwrap_err();
        assert_eq!(err, [issue("extends", "cycle: c → a → b → a")]);
    }

    #[test]
    fn an_invalid_theme_fails_with_every_issue_listed_never_a_crash() {
        let refs = builtin_refs();
        let opts = ThemeOptions::core(&refs);
        let e = load_theme(&Value::Null, &opts).unwrap_err();
        assert_eq!(e.id, "?");
        assert!(load_theme(&json!(42), &ThemeOptions::default()).unwrap_err().to_string().contains("expected a theme object"));
        let bad = json!({"$schema": THEME_SCHEMA_ID, "id": "bad", "name": "Bad", "extends": "neutral", "tokens": {"spacing": {"huge": 1}}, "recipes": {"Button": {"root": [{"style": {"display": "flex"}}]}}});
        let e = load_theme(&bad, &opts).unwrap_err();
        let paths: Vec<&str> = e.issues.iter().map(|i| i.path.as_str()).collect();
        assert_eq!(paths, ["tokens.spacing.huge", "recipes.Button.root[0].style.display"]);
        let msg = e.to_string();
        assert!(msg.contains("Theme \"bad\" is invalid:"));
        assert!(msg.contains("not a recipe key"));
        let err = try_load_theme(&json!({"$schema": THEME_SCHEMA_ID, "id": "x", "name": "X", "extends": "nope"}), &opts).unwrap_err();
        assert!(err[0].message.contains("unknown theme \"nope\""));
        assert_eq!(validate_theme(&json!("neutral"), &ThemeOptions::default()).len(), 1);
    }

    #[test]
    fn a_root_theme_must_give_every_token_a_value() {
        let issues = try_load_theme(&json!({"$schema": THEME_SCHEMA_ID, "id": "bare", "name": "Bare", "modes": {}, "tokens": {}, "recipes": {}}), &ThemeOptions::default()).unwrap_err();
        assert!(issues.len() > 100);
        assert!(issues[0].message.starts_with("missing value for $color."));
    }

    #[test]
    fn shadow_css_prints_js_numbers() {
        let n = builtin_theme("neutral").unwrap();
        assert_eq!(shadow_css(&n.modes.light.shadow["none"]), "none");
        assert_eq!(shadow_css(&n.modes.light.shadow["sm"]), "0px 1px 2px 0px #0000000d");
    }

    #[test]
    fn hex_and_id_checks() {
        assert!(is_theme_hex(&json!("#a1b2c3")));
        assert!(is_theme_hex(&json!("#a1b2c3d4")));
        assert!(!is_theme_hex(&json!("#A1B2C3")));
        assert!(!is_theme_hex(&json!("#abc")));
        assert!(is_kebab_id("a-1"));
        assert!(!is_kebab_id("1a"));
        assert!(!is_kebab_id(""));
    }
}

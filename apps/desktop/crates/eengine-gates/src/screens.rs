//! Gate 9: the screen gates for every screen template. Tokens (no free
//! colour, size or shadow in `style`; the dataset generator's gate 3, same
//! rules) run here; layout and accessibility need a renderer, so they come
//! from a [`ScreenGates`] the caller plugs in, or from the caller itself
//! on the emitted messages ([`crate::Options::emit_screens`]). Without
//! them the gate fails on token problems and is otherwise `skipped`: a
//! pass needs all three to have run.

use std::collections::BTreeMap;

use serde_json::{json, Value as Json};

use crate::{GateResult, Reason, ScreenGates};

/// The catalog app screens compile against (a2ui-express `compile_app`).
pub const CORE_CATALOG_ID: &str = "https://ui.exponential.at/catalogs/core/v1";

/// Each template's A2UI messages (`createSurface`), as the compiler made
/// them and the decompiler reads them back.
pub fn screen_messages(body: &Json) -> BTreeMap<String, Vec<Json>> {
    let catalog = body.get("catalogId").and_then(Json::as_str).unwrap_or(CORE_CATALOG_ID);
    let mut out = BTreeMap::new();
    if let Some(t) = body.get("templates").and_then(Json::as_object) {
        for (id, tpl) in t {
            let mut cs = serde_json::Map::new();
            cs.insert("surfaceId".into(), json!(id));
            cs.insert("catalogId".into(), json!(catalog));
            cs.insert("components".into(), tpl.get("components").cloned().unwrap_or(json!([])));
            if let Some(d) = tpl.get("data") {
                cs.insert("dataModel".into(), d.clone());
            }
            out.insert(id.clone(), vec![json!({"version": "1.0", "createSurface": cs})]);
        }
    }
    out
}

const COLOR_KEYS: [&str; 6] = ["color", "backgroundColor", "borderColor", "outlineColor", "fill", "stroke"];
const LENGTH_PREFIXES: [&str; 12] = ["padding", "margin", "gap", "rowGap", "columnGap", "borderRadius", "fontSize", "lineHeight", "letterSpacing", "width", "height", "inset"];
const LENGTH_EXACT: [&str; 8] = ["minWidth", "minHeight", "maxWidth", "maxHeight", "top", "right", "bottom", "left"];
const LENGTH_WORDS: [&str; 6] = ["auto", "100%", "50%", "fit-content", "min-content", "max-content"];

fn is_token(v: &Json) -> bool {
    v.as_str().is_some_and(|s| s.starts_with('$'))
}

fn is_length_key(k: &str) -> bool {
    LENGTH_EXACT.contains(&k) || LENGTH_PREFIXES.iter().any(|p| k.starts_with(p))
}

fn check_style(id: &str, style: &Json, out: &mut Vec<String>) {
    let Some(o) = style.as_object() else { return };
    for (k, v) in o {
        if k.starts_with('@') || k.starts_with(':') {
            check_style(id, v, out);
            continue;
        }
        if COLOR_KEYS.contains(&k.as_str()) {
            if !(is_token(v) || matches!(v.as_str(), Some("transparent" | "currentColor" | "inherit"))) {
                out.push(format!("`{id}` style.{k} = {v}: a free colour"));
            }
        } else if k == "backgroundGradient" {
            for stop in v.get("stops").and_then(Json::as_array).into_iter().flatten() {
                if let Some(c) = stop.get("color") {
                    if !is_token(c) {
                        out.push(format!("`{id}` gradient stop {c}: a free colour"));
                    }
                }
            }
        } else if is_length_key(k) {
            let ok = is_token(v) || v.as_f64() == Some(0.0) || v.as_str().is_some_and(|s| LENGTH_WORDS.contains(&s) || s.ends_with('%'));
            if !ok {
                out.push(format!("`{id}` style.{k} = {v}: a free size"));
            }
        } else if k == "boxShadow" && !is_token(v) && v.as_str() != Some("none") {
            out.push(format!("`{id}` style.{k} = {v}: a free shadow"));
        }
    }
}

/// Token problems of one screen's components.
pub fn check_tokens(components: &[Json]) -> Vec<String> {
    let mut out = Vec::new();
    for c in components {
        let id = c.get("id").and_then(Json::as_str).unwrap_or("?");
        if let Some(style) = c.get("style") {
            check_style(id, style, &mut out);
        }
        if c.get("component").and_then(Json::as_str) == Some("Icon") {
            if let Some(color) = c.get("color").filter(|x| x.as_str().is_some_and(|s| s.starts_with('#') || s.starts_with("rgb"))) {
                out.push(format!("`{id}`.color = {color}: a free colour"));
            }
        }
    }
    out
}

pub fn run(screens: &BTreeMap<String, Vec<Json>>, hook: Option<&mut dyn ScreenGates>) -> GateResult {
    let mut g = GateResult::new(9);
    g.stats.insert("screens".into(), screens.len() as u64);
    for (id, msgs) in screens {
        let comps: Vec<Json> = msgs.iter().filter_map(|m| m.pointer("/createSurface/components").and_then(Json::as_array)).flatten().cloned().collect();
        for p in check_tokens(&comps) {
            g.reasons.push(Reason::with("tokens", format!("/templates/{id}"), p));
        }
    }
    match hook {
        Some(h) => {
            for (id, msgs) in screens {
                g.reasons.extend(h.check(id, msgs));
            }
        }
        None => {
            if g.reasons.is_empty() && !screens.is_empty() {
                return GateResult::skipped(9, Reason::with("noRenderer", "", "tokens passed; layout and a11y need the caller's screen gates"));
            }
        }
    }
    g.settle()
}

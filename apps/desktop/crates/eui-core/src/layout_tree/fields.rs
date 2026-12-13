//! The form controls (a themed surface expands each into its recipe parts):
//! Input/Textarea, Select (the combobox, its popup a LAYER), DatePicker and
//! DateRangePicker (one calendar layer), TimePicker (a list layer),
//! NumberField (steppers), ChipInput (chips + suggestions layer), FileUpload
//! (drop zone + files), Checkbox/Switch, Radio, Slider and the Form that
//! collects them. A field's failed checks (after a refused submit) show
//! under it as `<field id>.error` and put its parts in the `invalid` state.

use serde_json::{json, Map, Value};

use super::{bool_prop, js, str_prop, Builder, FieldErrors, LNode, LayerPlacement, NodeKind};
use crate::overlay::{OverlayAlign, OverlaySide};
use crate::theme::RecipeQuery;
use crate::types::UiNode;

/// Calendar arithmetic for the pickers (proleptic Gregorian, no clock).
pub mod dates {
    pub fn is_leap(y: i32) -> bool {
        (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
    }

    pub fn days_in_month(y: i32, m: u32) -> u32 {
        match m {
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            4 | 6 | 9 | 11 => 30,
            _ => {
                if is_leap(y) {
                    29
                } else {
                    28
                }
            }
        }
    }

    /// 0 = Sunday … 6 = Saturday (Sakamoto).
    pub fn weekday(y: i32, m: u32, d: u32) -> u32 {
        const T: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
        let y = if m < 3 { y - 1 } else { y };
        ((y + y / 4 - y / 100 + y / 400 + T[(m - 1) as usize] + d as i32).rem_euclid(7)) as u32
    }

    /// `yyyy-mm-dd` → (y, m, d).
    pub fn parse(s: &str) -> Option<(i32, u32, u32)> {
        let b = s.get(0..10)?;
        let mut it = b.split('-');
        let y = it.next()?.parse().ok()?;
        let m: u32 = it.next()?.parse().ok()?;
        let d: u32 = it.next()?.parse().ok()?;
        ((1..=12).contains(&m) && d >= 1 && d <= days_in_month(y, m)).then_some((y, m, d))
    }

    pub fn format(y: i32, m: u32, d: u32) -> String {
        format!("{y:04}-{m:02}-{d:02}")
    }

    /// The month after/before.
    pub fn shift_month(y: i32, m: u32, delta: i32) -> (i32, u32) {
        let total = y * 12 + (m as i32 - 1) + delta;
        (total.div_euclid(12), (total.rem_euclid(12) + 1) as u32)
    }

    /// The day `n` days after (y, m, d).
    pub fn add_days(y: i32, m: u32, d: u32, n: i32) -> (i32, u32, u32) {
        let (mut y, mut m, mut d) = (y, m, d as i32 + n);
        while d < 1 {
            let (py, pm) = shift_month(y, m, -1);
            y = py;
            m = pm;
            d += days_in_month(y, m) as i32;
        }
        while d > days_in_month(y, m) as i32 {
            d -= days_in_month(y, m) as i32;
            let (ny, nm) = shift_month(y, m, 1);
            y = ny;
            m = nm;
        }
        (y, m, d as u32)
    }

    pub const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    pub const WEEKDAYS_SHORT: [&str; 7] = ["Su", "Mo", "Tu", "We", "Th", "Fr", "Sa"];

    /// `Oct 7, 2026` (the `en` medium date; natives format in the surface
    /// locale from the ISO value).
    pub fn label(s: &str) -> String {
        match parse(s) {
            Some((y, m, d)) => format!("{} {d}, {y}", &MONTHS[(m - 1) as usize][..3]),
            None => s.to_string(),
        }
    }
}

/// #VAPP-282: a DatePicker's `marks` → the tone of each day's dot: the
/// FIRST mark of a day wins, no tone = `primary` (fixtures/month-grid.json).
pub fn mark_tones(marks: Option<&Value>) -> std::collections::HashMap<String, String> {
    let mut out = std::collections::HashMap::new();
    for m in marks.and_then(Value::as_array).into_iter().flatten() {
        let Some(date) = m.get("date").and_then(Value::as_str).and_then(|d| d.get(0..10)) else { continue };
        if dates::parse(date).is_none() || out.contains_key(date) {
            continue;
        }
        let tone = m.get("tone").and_then(Value::as_str).filter(|t| !t.is_empty()).unwrap_or("primary");
        out.insert(date.to_string(), tone.to_string());
    }
    out
}

/// `HH:mm` → minutes since midnight.
pub fn parse_time(s: &str) -> Option<u32> {
    let (h, m) = s.split_once(':')?;
    let h: u32 = h.parse().ok()?;
    let m: u32 = m.get(0..2)?.parse().ok()?;
    (h < 24 && m < 60).then_some(h * 60 + m)
}

pub fn format_time(minutes: u32) -> String {
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

/// Round a plain non-negative decimal string (`123.4567`, no exponent) to
/// `p` fraction digits, ties AWAY from zero (a next digit ≥ 5 rounds up).
fn round_decimal(s: &str, p: usize) -> String {
    let (int, frac) = s.split_once('.').unwrap_or((s, ""));
    let mut digits: Vec<u8> = int.bytes().chain(frac.bytes().chain(std::iter::repeat(b'0')).take(p)).collect();
    if frac.as_bytes().get(p).copied().unwrap_or(b'0') >= b'5' {
        let mut k = digits.len();
        loop {
            if k == 0 {
                digits.insert(0, b'1');
                break;
            }
            k -= 1;
            if digits[k] == b'9' {
                digits[k] = b'0';
            } else {
                digits[k] += 1;
                break;
            }
        }
    }
    let split = digits.len() - p;
    let mut out = String::from_utf8_lossy(&digits[..split]).into_owned();
    if out.is_empty() {
        out.push('0');
    }
    if p > 0 {
        out.push('.');
        out.push_str(&String::from_utf8_lossy(&digits[split..]));
    }
    out
}

/// JavaScript's `String(n)` ([`crate::json::number_to_string`]).
pub fn js_number_string(n: f64) -> String {
    crate::json::number_to_string(n)
}

/// The reference's `decimalsOf(step)`: the digits after the `.` of
/// `String(step)`.
pub fn decimals_of(n: f64) -> u32 {
    let s = js_number_string(n);
    s.find('.').map(|i| (s.len() - i - 1) as u32).unwrap_or(0)
}

/// JavaScript's `n.toFixed(p)`: the EXACT binary value rounded half away
/// from zero (`(2.5).toFixed(0)` = `3`, `(1.005).toFixed(2)` = `1.00`).
pub fn to_fixed(n: f64, p: u32) -> String {
    if !n.is_finite() || n.abs() >= 1e21 {
        return js_number_string(n);
    }
    let p = p.min(100) as usize;
    // Every f64 has at most 1074 fraction digits: this is the exact value.
    let exact = format!("{:.1100}", n.abs());
    let body = round_decimal(&exact, p);
    // `(-0.04).toFixed(1)` = "-0.0"; `(-0).toFixed(1)` = "0.0".
    if n < 0.0 {
        format!("-{body}")
    } else {
        body
    }
}

/// A NumberField's value as it shows: `Intl.NumberFormat("en", {minimum +
/// maximumFractionDigits: precision})`: the SHORTEST round-trip decimal
/// rounded half away from zero (`1.005` → `1.01`, `2.5` → `3`), grouped.
pub fn format_number_value(n: f64, precision: u32) -> String {
    if !n.is_finite() {
        return js_number_string(n);
    }
    let shortest = format!("{}", n.abs());
    let rounded = round_decimal(&shortest, precision.min(100) as usize);
    let (int, frac) = rounded.split_once('.').unwrap_or((&rounded, ""));
    let mut out = String::new();
    if n.is_sign_negative() {
        out.push('-');
    }
    let len = int.len();
    for (i, c) in int.chars().enumerate() {
        if i > 0 && (len - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    if !frac.is_empty() {
        out.push('.');
        out.push_str(frac);
    }
    out
}

/// A NumberField's step (`step || 1`) and precision (`precision`, else the
/// step's decimals), as the reference reads them.
pub fn number_step_precision(props: &crate::types::Props) -> (f64, u32) {
    let step = props.get("step").map(crate::json::to_number).filter(|s| *s != 0.0 && s.is_finite()).unwrap_or(1.0);
    let precision = match props.get("precision") {
        Some(p) => crate::json::to_number(p).max(0.0).floor().min(100.0) as u32,
        None => decimals_of(step),
    };
    (step, precision)
}

/// A numeric NumberField prop the reference's way (`num`): numbers and
/// numeric strings; absent, null or `""` = none.
pub fn number_prop(props: &crate::types::Props, key: &str) -> Option<f64> {
    match props.get(key)? {
        Value::Number(n) => n.as_f64(),
        Value::String(s) if !s.trim().is_empty() => s.trim().parse::<f64>().ok().filter(|v| v.is_finite()).or(Some(0.0)),
        Value::Null => None,
        Value::String(_) => None,
        _ => Some(0.0),
    }
}

/// The reference's `clamp`: into `[min, max]`, then `Number(v.toFixed(p))`.
pub fn clamp_number_value(v: f64, min: Option<f64>, max: Option<f64>, precision: u32) -> f64 {
    let mut v = v;
    if let Some(m) = min {
        v = v.max(m);
    }
    if let Some(m) = max {
        v = v.min(m);
    }
    to_fixed(v, precision).parse().unwrap_or(v)
}

/// A byte count as the web shows it (`Intl` `style: "unit"`, short): 1024
/// steps, at most one fraction digit, through [`Formatter::bytes`]
/// (`47.1 kB` in the English fallback).
///
/// [`Formatter::bytes`]: crate::format::Formatter::bytes
pub fn format_bytes_with(formatter: &dyn crate::format::Formatter, n: f64) -> String {
    use crate::format::ByteUnit;
    const UNITS: [ByteUnit; 4] = [ByteUnit::Byte, ByteUnit::Kilobyte, ByteUnit::Megabyte, ByteUnit::Gigabyte];
    let mut v = n.max(0.0);
    let mut i = 0;
    while v >= 1024.0 && i < UNITS.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    formatter.bytes((v * 10.0).round() / 10.0, UNITS[i])
}

/// [`format_bytes_with`] through the English formatter.
pub fn format_bytes(n: f64) -> String {
    format_bytes_with(&crate::format::EnglishFormatter, n)
}

impl Builder<'_, '_> {
    /// The column frame every labelled field shares: label first.
    fn field_open(&mut self, index: u32) -> LNode {
        self.field_open_with(index, true)
    }

    /// [`Self::field_open`]; `label: false` leaves the label to the control
    /// (a `row` Select paints it inside its trigger, a `row` Input inside its field).
    fn field_open_with(&mut self, index: u32, label: bool) -> LNode {
        self.style_default(index, &[("display", json!("flex")), ("flexDirection", json!("column")), ("gap", json!("$spacing.xs"))]);
        self.nodes[index as usize].kind = NodeKind::Container;
        let owner = self.nodes[index as usize].clone();
        if let Some(text) = str_prop(&owner.props, "label").filter(|_| label) {
            self.text_part(index, &owner, "label", text, "label", "");
        }
        owner
    }

    /// The failed `error` a field shows (round 9 §6.6: ONE; every refused
    /// file of a FileUpload) plus an authored `error`.
    fn field_errors(&self, owner: &LNode) -> Vec<String> {
        let mut out: Vec<String> = match self.ctx.local.errors.get(&owner.id) {
            Some(FieldErrors { shown: Some(s), .. }) if s.severity == "error" => vec![s.message.clone()],
            Some(FieldErrors { shown: None, messages, .. }) => messages.clone(),
            _ => vec![],
        };
        if let Some(e) = str_prop(&owner.props, "error") {
            out.push(e.to_string());
        }
        out
    }

    /// The field's `error` part: its errors in the `invalid` state, else an
    /// advisory `warning` / `info` in that recipe state (round 9 §6.6). The
    /// part's index, and whether the field is invalid.
    fn field_message(&mut self, index: u32, owner: &LNode) -> Option<(u32, bool)> {
        let errors = self.field_errors(owner);
        if !errors.is_empty() {
            let e = self.text_part(index, owner, "error", &errors.join("\n"), "caption", "");
            self.add_state(e, "invalid");
            self.field_message_live(e, "alert", "assertive");
            return Some((e, true));
        }
        let advisory = self.ctx.local.errors.get(&owner.id).and_then(|e| e.shown.clone())?;
        let e = self.text_part(index, owner, "error", &advisory.message, "caption", "");
        self.add_state(e, &advisory.severity);
        self.field_message_live(e, "status", "polite");
        Some((e, false))
    }

    /// Round 9 §6.6: an error reads as an alert, an advisory as a status.
    fn field_message_live(&mut self, part: u32, role: &str, live: &str) {
        self.default_a11y(part, "role", json!(role));
        self.nodes[part as usize].live = Some(live.into());
    }

    /// Description and error lines under the control; `control` (the part
    /// that IS the control) gets the `invalid` state.
    fn field_close(&mut self, owner: &LNode, control: Option<u32>) {
        // #EXP-1629: a `row` Select's description sits in its trigger.
        // #EXP-2668: a `subtle` one shows none (the pill rule); a `readOnly`
        // one's is its tooltip (the a11y description).
        let row_select = owner.component == "Select" && (matches!(owner.props.get("triggerVariant").and_then(Value::as_str), Some("row" | "subtle")) || bool_prop(&owner.props, "readOnly"));
        if let Some(d) = str_prop(&owner.props, "description").filter(|_| !row_select) {
            self.text_part(owner.index, owner, "description", d, "muted", "");
        }
        if let (Some((_, true)), Some(c)) = (self.field_message(owner.index, owner), control) {
            self.add_state(c, "invalid");
        }
    }

    /// Props for a field's control part: the owner's minus the frame's.
    fn control_props(owner: &LNode) -> Value {
        let mut props = owner.props.clone();
        for k in ["label", "description", "style", "checks", "error"] {
            props.shift_remove(k);
        }
        Value::Object(props)
    }

    /// Input / Textarea: label, the host-measured field, description, error.
    pub(crate) fn field(&mut self, index: u32) {
        // #EXP-1629: a `row` Input IS a Group row: the label leads inside it.
        // A `bare`/`code` Input and a `row`/`code` Textarea draw no label:
        // it stays the field's accessible name.
        let node = &self.nodes[index as usize];
        let variant = node.props.get("variant").and_then(Value::as_str).unwrap_or("field");
        let row = node.component == "Input" && variant == "row";
        let unlabelled = variant != "field" && !row;
        let code = variant == "code";
        let owner = self.field_open_with(index, !row && !unlabelled);
        let mut props = Self::control_props(&owner);
        if let Some(label) = str_prop(&owner.props, "label").filter(|_| row) {
            props["label"] = json!(label);
        }
        // #EXP-2549: a `search` Input leads with the `Input.search` glyph (its
        // `icon` part's size and ink, the field's recipe `gap` to the text),
        // as a Select's and a SearchList's search field do.
        if owner.component == "Input" && !row && !code && str_prop(&owner.props, "type") == Some("search") {
            props["icon"] = json!(super::builtin_icon("Input.search").unwrap_or("search"));
        }
        let f = self.part(&owner, "field", &owner.component, NodeKind::Leaf, json!({"alignSelf": "stretch"}), props);
        self.nodes[f as usize].pressable = !bool_prop(&owner.props, "disabled");
        // #EXP-1787 (interactions-round1 `fieldInk`): the node's own `color`
        // colours the TYPED text: it lands on the field part as an AUTHORED
        // key (VAPP-163), so it wins over the `field` recipe and becomes the
        // field's ink; the placeholder and caret inks are the painters' own.
        if let Some(color) = owner.base_style.get("color").filter(|c| !c.is_object()).cloned() {
            let n = &mut self.nodes[f as usize];
            n.base_style.insert("color".into(), color);
            n.authored_keys.push("color".into());
        }
        if let Some(label) = str_prop(&owner.props, "label").filter(|l| unlabelled && !l.is_empty()) {
            self.default_a11y(f, "label", json!(label));
        }
        self.field_close(&owner, Some(f));
    }

    /// A trigger part that opens the owner's popup layer.
    fn trigger(&mut self, owner: &LNode, text: &str, placeholder: bool, glyph: &str) -> u32 {
        let mut props = Self::control_props(owner);
        props["text"] = json!(text);
        props["placeholder"] = json!(placeholder);
        props["icon"] = json!(super::builtin_icon(glyph).unwrap_or("ui-selector"));
        // #EXP-1765: a `pill` Select's capsule sizes to its content.
        // #EXP-1629: so does an `inline` one (the chromeless text trigger).
        // #EXP-2668: and a `subtle` one (the context row's quiet trigger).
        let pill = owner.component == "Select" && matches!(owner.props.get("triggerVariant").and_then(Value::as_str), Some("pill" | "inline" | "subtle"));
        // #EXP-2668: a `subtle` one never outgrows its Select (whose own
        // `minWidth` is 0): in a tight row its value ellipsizes.
        let subtle = owner.component == "Select" && owner.props.get("triggerVariant").and_then(Value::as_str) == Some("subtle");
        let style = if subtle { json!({"alignSelf": "flex-start", "maxWidth": "100%", "minWidth": 0}) } else { json!({"alignSelf": if pill { "flex-start" } else { "stretch" }}) };
        let t = self.part(owner, "trigger", &owner.component, NodeKind::Leaf, style, props);
        let disabled = bool_prop(&owner.props, "disabled");
        self.nodes[t as usize].pressable = !disabled;
        self.nodes[t as usize].trigger_for = Some(owner.id.clone());
        if self.is_open(&owner.id, &Map::new(), false) {
            self.add_state(t, "open");
        }
        t
    }

    /// The anchored popup of a field: its layer root (`part`), placed under
    /// the trigger, at least as wide.
    fn popup(&mut self, owner: &LNode, part: &str, anchor: u32, style: Value) -> (u32, u32) {
        let (layer, root) = self.layer_root(owner, part, style);
        let _ = anchor;
        (layer, root)
    }

    /// Select = the combobox: trigger; open → a layer with an optional
    /// search field, the (filtered) options and `empty`.
    pub(crate) fn select(&mut self, index: u32) {
        // #EXP-1629: a `row` trigger IS a Group row: the label leads inside it.
        let variant = self.nodes[index as usize].props.get("triggerVariant").and_then(Value::as_str).unwrap_or("field").to_string();
        let row = variant == "row";
        // #EXP-1765: a `pill` trigger is a capsule (the field trigger's parts,
        // the `Select.dropdown` glyph); its label stays the accessible name.
        let pill = variant == "pill";
        // #EXP-1778: a `button` trigger is the outline small Button (the
        // field trigger's parts, the `Select.dropdown` glyph, the label the
        // accessible name), its popup the IDE's pointer menu.
        let button = variant == "button";
        // #EXP-1629: an `inline` trigger is web's inline picker word: no
        // chrome, the value then the `Select.dropdown` glyph, hugging its
        // content; the label names it; its popup is the field's.
        let inline = variant == "inline";
        // #EXP-2668 (select-picker.json (12)): a `subtle` trigger is the
        // context row's quiet one: chrome-less as a pill (no label, no hint),
        // the chosen option's `icon` leading a single value as a button's.
        let subtle = variant == "subtle";
        // #EXP-2668 (13): `readOnly` = the trigger at rest without the
        // chevron, never a press, a tab stop or a popup; static text named
        // `<label>: <text>` (`select_picker::read_only`), its `description`
        // the a11y description (a field keeps its visible label, hidden from
        // AT since the name holds it; no hint line).
        let read_only = bool_prop(&self.nodes[index as usize].props, "readOnly");
        if subtle {
            self.style_default(index, &[("minWidth", json!(0))]);
        }
        let owner = self.field_open_with(index, !row && !pill && !button && !inline && !subtle);
        if read_only {
            if let Some(label) = self.slot_of_id(&format!("{}.label", owner.id)) {
                self.nodes[label as usize].accessibility = Some(json!({"hidden": true}));
            }
        }
        // VAPP-103: only OBJECT options paint (`options: [null]` skips the entry).
        let options: Vec<Value> = owner.props.get("options").and_then(Value::as_array).map(|a| a.iter().filter(|o| o.is_object()).cloned().collect()).unwrap_or_default();
        let multiple = bool_prop(&owner.props, "multiple");
        let value = owner.props.get("value").map(js).unwrap_or_default();
        let label_of = |v: &str| options.iter().find(|o| o.get("value").map(js).as_deref() == Some(v)).and_then(|o| o.get("label")).map(js);
        // VAPP-146: "" is an ordinary single value: an option holding it (an
        // unseeded value reads as "") is the one chosen.
        let chosen: Vec<String> = if multiple { value.split(',').filter(|s| !s.is_empty()).map(str::to_string).collect() } else { vec![value.clone()].into_iter().filter(|v| !v.is_empty() || label_of(v).is_some()).collect() };
        // #EXP-2625: a chosen option reads its `selectedLabel` in the trigger.
        let trigger_of = |v: &str| options.iter().find(|o| o.get("value").map(js).as_deref() == Some(v)).and_then(|o| o.get("selectedLabel").filter(|l| l.as_str().is_some_and(|l| !l.is_empty())).or_else(|| o.get("label"))).map(js);
        let shown: Vec<String> = chosen.iter().map(|v| trigger_of(v).unwrap_or_else(|| v.clone())).collect();
        let placeholder = str_prop(&owner.props, "placeholder").map(str::to_string).unwrap_or_else(|| self.string("choose"));
        // #EXP-2625: a checked preset names the pick (`All teams`).
        // #EXP-2625: past one pick a multiple reads `countLabel` (`2 teams`).
        let preset_label = multiple.then(|| crate::select_picker::checked_preset_label(&owner.props, &options, &chosen)).flatten().or_else(|| {
            let template = str_prop(&owner.props, "countLabel").filter(|t| !t.is_empty())?;
            let count = chosen.iter().filter(|v| label_of(v).is_some()).count();
            (multiple && count > 1).then(|| template.replace("{count}", &count.to_string()))
        });
        let (text, is_placeholder) = match preset_label {
            Some(label) => (label, false),
            None if shown.is_empty() => (placeholder.clone(), true),
            None => (shown.join(", "), false),
        };
        // #EXP-2668: a read-only Select's text and name: the core's rule.
        let read_only_shown = read_only.then(|| {
            let picker: Vec<crate::select_picker::PickerOption> = options
                .iter()
                .map(|o| crate::select_picker::PickerOption {
                    value: o.get("value").map(js).unwrap_or_default(),
                    label: o.get("label").map(js),
                    selected_label: o.get("selectedLabel").map(js).filter(|l| !l.is_empty()),
                    disabled: o.get("disabled").and_then(Value::as_bool).unwrap_or(false),
                    image: None,
                })
                .collect();
            let presets: Vec<crate::select_picker::SelectPreset> = owner
                .props
                .get("presets")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter(|p| p.is_object())
                        .map(|p| crate::select_picker::SelectPreset {
                            label: p.get("label").map(js).unwrap_or_default(),
                            values: p.get("values").and_then(Value::as_array).map(|v| v.iter().map(js).collect()),
                            disabled: p.get("disabled").and_then(Value::as_bool).unwrap_or(false),
                        })
                        .collect()
                })
                .unwrap_or_default();
            let known = chosen.iter().any(|v| picker.iter().any(|o| &o.value == v));
            let (text, name) = crate::select_picker::read_only(multiple, &picker, &chosen, &presets, str_prop(&owner.props, "countLabel"), Some(placeholder.as_str()), str_prop(&owner.props, "label"));
            (text, name, !known)
        });
        let (text, is_placeholder) = match &read_only_shown {
            Some((t, _, ph)) => (t.clone(), *ph),
            None => (text, is_placeholder),
        };
        // #EXP-1764: `triggerIcon` = a row leads its value with the chosen
        // option's `icon` (the IDE Account row's agent mark); one value only.
        let value_icon = (row && bool_prop(&owner.props, "triggerIcon") && chosen.len() == 1)
            .then(|| options.iter().find(|o| o.get("value").map(js).as_deref() == Some(chosen[0].as_str())).and_then(|o| o.get("icon")).and_then(Value::as_str).filter(|i| !i.is_empty()).map(str::to_string))
            .flatten();
        let (trigger, value_node) = if row { self.row_trigger(&owner, &text, is_placeholder, value_icon.as_deref()) } else { (self.trigger(&owner, &text, is_placeholder, if pill || button || inline || subtle { "Select.dropdown" } else { "Select.trigger" }), None) };
        // #EXP-1629: the chosen option's `iconColor` tints its `valueIcon`.
        if value_icon.is_some() {
            let color = options.iter().find(|o| o.get("value").map(js).as_deref() == Some(chosen[0].as_str())).and_then(|o| o.get("iconColor")).cloned();
            if let Some(index) = self.slot_of_id(&format!("{}.valueIcon", owner.id)) {
                self.tint(index, color.as_ref());
            }
        }
        // #EXP-1629: a `button` trigger leads with the picked option's own
        // glyph (web's PR trigger): the one source is the option, no prop.
        // #EXP-2668: a `subtle` single Select's too.
        if (button || (subtle && !multiple)) && chosen.len() == 1 {
            if let Some(option) = options.iter().find(|o| o.get("value").map(js).as_deref() == Some(chosen[0].as_str())) {
                if let Some(icon) = option.get("icon").filter(|i| i.as_str().is_some_and(|i| !i.is_empty())).cloned() {
                    let color = option.get("iconColor").filter(|c| c.is_string()).cloned();
                    let props = &mut self.nodes[trigger as usize].props;
                    props.insert("valueIcon".to_string(), icon);
                    if let Some(color) = color {
                        props.insert("iconColor".to_string(), color);
                    }
                }
            }
        }
        if let Some((_, name, _)) = read_only_shown {
            self.read_only_trigger(&owner, trigger, &name);
        }
        if let Some(label) = str_prop(&owner.props, "label").filter(|l| (pill || button || inline || subtle) && !l.is_empty()) {
            self.default_a11y(trigger, "label", json!(label));
        }
        self.field_close(&owner, Some(trigger));
        // #EXP-2668: a read-only Select never opens (a bound `open` too).
        if read_only {
            return;
        }
        // #EXP-2625: a bound `open` opens it from the host (a shortcut).
        if !self.is_open(&owner.id, &owner.props, false) {
            return;
        }
        // #EXP-1629: `align` (row: end), `popupWidth` (row: the layout's
        // selectRowPopupWidth; a field without one: at least the trigger).
        let align = owner.props.get("align").and_then(Value::as_str).and_then(OverlayAlign::parse).unwrap_or(OverlayAlign::Start);
        // `popupMinWidth`: the popup fits its options, at least that wide
        // (the IDE's non-searchable picker: content-fit, 168 px minimum).
        let min_width = owner.props.get("popupMinWidth").and_then(Value::as_f64).filter(|w| w.is_finite() && *w > 0.0);
        // #EXP-1778: a `button`'s pointer menu fits its options, at least the
        // layout's `selectButtonPopupMinWidth`.
        let min_width = min_width.or_else(|| button.then_some(crate::layout::SELECT_BUTTON_POPUP_MIN_WIDTH as f64));
        let width = owner.props.get("popupWidth").and_then(Value::as_f64).filter(|w| w.is_finite() && *w > 0.0).or_else(|| ((row || pill) && min_width.is_none()).then_some(crate::layout::SELECT_ROW_POPUP_WIDTH as f64));
        // #EXP-2625 (select-picker.json): on a touch phone the popup is the
        // bottom sheet, exactly where a press Menu is (the Drawer chrome).
        let sheet = self.ctx.menu_sheet;
        // The IDE picker: 4 under the search field, eight rows before the list scrolls.
        let mut style = if sheet {
            json!({"display": "flex", "flexDirection": "column", "gap": "$spacing.md", "padding": "$spacing.lg", "width": "100%"})
        } else {
            json!({"display": "flex", "flexDirection": "column", "gap": "$spacing.xs", "padding": "$spacing.xs", "borderRadius": "$radius.md", "maxHeight": 320})
        };
        if sheet {
        } else if let Some(w) = width {
            style["width"] = json!(w);
        } else if let Some(w) = min_width {
            style["minWidth"] = json!(w);
        }
        let (layer, root) = self.popup(&owner, "content", trigger, style);
        if sheet {
            let props = self.ctx.recipes.native_recipe_props("Drawer", &super::obj(json!({"side": "bottom", "dismissible": true})));
            self.nodes[root as usize].part_query = Some(RecipeQuery::new("Drawer", "content", props, vec!["open".into()]));
            self.nodes[root as usize].macro_query = None;
            let h = self.part_in(root, &owner, "handle", "Box", NodeKind::Container, json!({"width": 40, "height": 4, "borderRadius": "$radius.full", "alignSelf": "center", "flexShrink": 0}), json!({}), "");
            self.nodes[h as usize].part_query = Some(RecipeQuery::new("Drawer", "handle", crate::types::Props::new(), Vec::new()));
            self.nodes[h as usize].macro_query = None;
            // #EXP-2628: `title` = the sheet's title row (the Drawer's `title`).
            if let Some(title) = str_prop(&owner.props, "title").filter(|t| !t.is_empty()).map(str::to_string) {
                let t = self.part_in(root, &owner, "title", "Text", NodeKind::Leaf, json!({"flexShrink": 0}), json!({"text": title, "variant": "title", "lines": 1}), "");
                self.nodes[t as usize].part_query = Some(RecipeQuery::new("Drawer", "title", crate::types::Props::new(), Vec::new()));
                self.nodes[t as usize].macro_query = None;
            }
        }
        let query = self.ctx.local.query.get(&owner.id).cloned().unwrap_or_default();
        // #EXP-2625: the field shows past `SELECT_SEARCH_AFTER` options too;
        // #EXP-2628: a `createLabel` shows it (the create row reads its query).
        let create_label = str_prop(&owner.props, "createLabel").filter(|t| !t.is_empty()).map(str::to_string);
        if crate::select_picker::shows_search(bool_prop(&owner.props, "searchable") || create_label.is_some(), options.len()) {
            // #EXP-1765: `searchPlaceholder` (else the built-in "Search…").
            let hint = str_prop(&owner.props, "searchPlaceholder").filter(|h| !h.is_empty()).map(str::to_string).unwrap_or_else(|| self.string("search"));
            let search = self.part_in(root, &owner, "search", "Select", NodeKind::Leaf, json!({"alignSelf": "stretch", "flexShrink": 0}), json!({"placeholder": hint, "value": query, "icon": super::builtin_icon("Select.search")}), "");
            self.nodes[search as usize].pressable = true;
        }
        // #EXP-1629: the list sits in a relative `body` that carries the
        // bottom `fade` while more options sit below (SearchList's).
        let body = self.part_in(root, &owner, "body", "Box", NodeKind::Container, json!({"display": "flex", "flexDirection": "column", "position": "relative", "flexShrink": 1, "minHeight": 0}), json!({}), "");
        self.nodes[body as usize].part_query = None;
        let list = self.part_in(body, &owner, "list", "Box", NodeKind::Container, if sheet { json!({"display": "flex", "flexDirection": "column", "flexShrink": 1, "minHeight": 0, "overflowY": "scroll", "gap": 0.0}) } else { json!({"display": "flex", "flexDirection": "column", "flexShrink": 1, "minHeight": 0, "overflowY": "scroll", "maxHeight": 256, "gap": if button { crate::layout::SELECT_BUTTON_ITEM_GAP } else { 0.0 }}) }, json!({}), "");
        self.nodes[list as usize].part_query = None;
        // #EXP-1765: while `loading` the list holds the Skeleton's rows (its
        // own recipe, the item row's height) in place of the options.
        if bool_prop(&owner.props, "loading") {
            let skeleton = self.part_in(list, &owner, "skeleton", "Skeleton", NodeKind::Leaf, json!({"alignSelf": "stretch", "flexShrink": 0}), json!({"rows": crate::layout::SELECT_LOADING_ROWS}), "");
            self.skeleton_rows(skeleton);
            self.finish_select_popup(&owner, layer, root, sheet, multiple, value_node.unwrap_or(trigger), align, width.is_none() && min_width.is_none(), list, pill, button, value_node.is_some());
            return;
        }
        let needle = query.trim().to_lowercase();
        // The SHOWN options (#EXP-2628 `option_matches`: the label, the
        // identifier or the hint holds the query), #EXP-2161: in section
        // order (the unsectioned first).
        let field = |o: &Value, k: &str| o.get(k).map(js).unwrap_or_default();
        let shown: Vec<(usize, &Value)> = section_order(&options).into_iter().filter(|(_, o)| crate::select_picker::option_matches(&field(o, "label"), &field(o, "identifier"), &field(o, "hint"), &query)).collect();
        let picked: Vec<bool> = shown.iter().map(|(_, o)| chosen.contains(&o.get("value").map(js).unwrap_or_default())).collect();
        // #EXP-2161: the heading over each shown run of a section (web's
        // picker group heading): text only, never pressable.
        let headed: Vec<Option<String>> = shown.iter().enumerate().map(|(position, (_, o))| {
            let section = option_section(o);
            (!section.is_empty() && (position == 0 || option_section(shown[position - 1].1) != section)).then_some(section)
        }).collect();
        let shown_any = !shown.is_empty();
        // #EXP-2625: a multiple Select's presets: radio rows over the
        // options (All / Only <team>), then the Menu's hairline.
        let picker_options: Vec<crate::select_picker::PickerOption> = options
            .iter()
            .map(|o| crate::select_picker::PickerOption {
                value: o.get("value").map(js).unwrap_or_default(),
                label: o.get("label").map(js),
                selected_label: None,
                disabled: o.get("disabled").and_then(Value::as_bool).unwrap_or(false),
                image: o.get("image").map(js),
            })
            .collect();
        let presets: Vec<crate::select_picker::SelectPreset> = if multiple {
            owner.props.get("presets").and_then(Value::as_array).map(|a| {
                a.iter()
                    .filter(|p| p.is_object())
                    .map(|p| crate::select_picker::SelectPreset {
                        label: p.get("label").map(js).unwrap_or_default(),
                        values: p.get("values").and_then(Value::as_array).map(|v| v.iter().map(js).collect()),
                        disabled: p.get("disabled").and_then(Value::as_bool).unwrap_or(false),
                    })
                    .collect()
            }).unwrap_or_default()
        } else {
            Vec::new()
        };
        if !presets.is_empty() && needle.is_empty() {
            let states = crate::select_picker::preset_states(&presets, &picker_options, &chosen);
            let raw = owner.props.get("presets").and_then(Value::as_array).cloned().unwrap_or_default();
            for (k, (preset, (checked, disabled))) in presets.iter().zip(states).enumerate() {
                let set = crate::select_picker::preset_set(preset, &picker_options).join(",");
                let mut props = json!({"text": preset.label, "value": set, "preset": true, "lines": 1, "selected": checked, "disabled": disabled});
                if let Some(icon) = raw.get(k).and_then(|p| p.get("icon")).filter(|i| i.as_str().is_some_and(|i| !i.is_empty())) {
                    props["icon"] = icon.clone();
                }
                if checked {
                    props["check"] = json!(super::builtin_icon("Select.check"));
                }
                let item = self.part_in(list, &owner, "item", "Text", NodeKind::Leaf, json!({"display": "flex", "flexDirection": "row", "alignItems": "center", "flexShrink": 0}), props, &format!(".preset{k}"));
                self.nodes[item as usize].pressable = !disabled;
                self.default_a11y(item, "role", json!("menuitemradio"));
                if checked {
                    self.add_state(item, "selected");
                }
                if disabled {
                    self.add_state(item, "disabled");
                }
            }
            let sep = self.part_in(list, &owner, "separator", "Box", NodeKind::Container, json!({"height": 1, "marginVertical": "$spacing.xs", "flexShrink": 0}), json!({}), "");
            self.nodes[sep as usize].part_query = Some(RecipeQuery::new("Menu", "separator", crate::types::Props::new(), Vec::new()));
            self.nodes[sep as usize].macro_query = None;
        }
        // #EXP-2625: any option with `image` = every row leads with an avatar.
        let avatars = crate::select_picker::avatars(&picker_options);
        let mut heading_count = 0;
        for (position, &(i, option)) in shown.iter().enumerate() {
            if let Some(section) = &headed[position] {
                let mut style = json!({"flexShrink": 0});
                if position > 0 {
                    style["marginTop"] = json!(crate::layout::SELECT_SECTION_GAP);
                }
                let heading = self.part_in(list, &owner, "sectionHeading", "Text", NodeKind::Leaf, style, json!({"text": section, "lines": 1}), &format!(".{heading_count}"));
                self.nodes[heading as usize].pressable = false;
                heading_count += 1;
            }
            let label = option.get("label").map(js).unwrap_or_default();
            let v = option.get("value").map(js).unwrap_or_default();
            let selected = picked[position];
            // A `multiple` run of adjacent picked SHOWN rows is ONE block
            // (web's Picker, the IDE's `multi_row_edges`): a picked row
            // `joinTop` under a picked row, `joinBottom` over one; #EXP-2161:
            // a section heading between them splits it.
            let join_top = multiple && selected && position > 0 && picked[position - 1] && headed[position].is_none();
            let join_bottom = multiple && selected && picked.get(position + 1).copied().unwrap_or(false) && headed.get(position + 1).is_some_and(Option::is_none);
            let disabled = option.get("disabled").and_then(Value::as_bool).unwrap_or(false);
            // #EXP-1629: an option's `trailing` reads on after its label in
            // the item's own style (the IDE branch picker's `main · default`);
            // the search still matches the label alone.
            // #EXP-1765: a `mono` option sets its label in the mono type and
            // keeps the `trailing` its own muted run in the item's type (the
            // IDE repo branch picker's `main` … `default`).
            let mono = option.get("mono").and_then(Value::as_bool).unwrap_or(false);
            let trailing = option.get("trailing").map(js).filter(|t| !t.is_empty());
            let text = match &trailing {
                Some(trailing) if !mono => format!("{label} {trailing}"),
                _ => label,
            };
            let suffix = format!(".{i}");
            let icon = option.get("icon").and_then(Value::as_str).filter(|n| !n.is_empty()).map(str::to_string);
            let description = option.get("description").map(js).filter(|d| !d.is_empty());
            let hint = option.get("hint").map(js).filter(|h| !h.is_empty());
            let avatar = avatars.get(i).cloned().flatten();
            // #EXP-2628: an issue row's mono `identifier` leads its label.
            let identifier = option.get("identifier").map(js).filter(|s| !s.is_empty());
            let item = if icon.is_some() || description.is_some() || hint.is_some() || avatar.is_some() || identifier.is_some() {
                // #EXP-1629: an option with a glyph or a `description` is a
                // row of parts (the IDE picker's row): the `itemIcon`, the
                // `itemText` column (`itemLabel` over the muted
                // `itemDescription`), then the chosen one's `check`.
                // #EXP-2420: a row keeps its height in the scrolling list
                // (the IDE picker's rows at rem 16 overflow its 256).
                let mut style = json!({"display": "flex", "flexDirection": "row", "alignItems": "center", "flexShrink": 0});
                if mono {
                    style["fontFamily"] = json!("$type.family.mono");
                }
                let item = self.part_in(list, &owner, "item", "Box", NodeKind::Container, style, json!({"text": text, "value": v, "selected": selected, "disabled": disabled}), &suffix);
                if let Some((src, _)) = &avatar {
                    let mut props = json!({"name": option.get("label").map(js).unwrap_or_default(), "size": "sm"});
                    if let Some(src) = src {
                        props["src"] = json!(src);
                    }
                    self.part_in(item, &owner, "itemAvatar", "Avatar", NodeKind::Leaf, json!({"flexShrink": 0, "width": 20.0, "height": 20.0}), props, &suffix);
                } else if let Some(icon) = icon {
                    let glyph = self.part_in(item, &owner, "itemIcon", "Icon", NodeKind::Leaf, json!({"flexShrink": 0}), json!({"name": icon}), &suffix);
                    self.tint(glyph, option.get("iconColor"));
                }
                // #EXP-2628: the Menu's `identifier` (its recipe: muted mono).
                if let Some(identifier) = identifier {
                    let n = self.part_in(item, &owner, "itemIdentifier", "Text", NodeKind::Leaf, json!({"flexShrink": 0}), json!({"text": identifier, "lines": 1}), &suffix);
                    self.nodes[n as usize].part_query = Some(RecipeQuery::new("Menu", "identifier", crate::types::Props::new(), Vec::new()));
                    self.nodes[n as usize].macro_query = None;
                    self.nodes[n as usize].lines = Some(1);
                }
                let column = self.part_in(item, &owner, "itemText", "Box", NodeKind::Container, json!({"display": "flex", "flexDirection": "column", "flexGrow": 1, "flexShrink": 1, "minWidth": 0}), json!({}), &suffix);
                self.part_in(column, &owner, "itemLabel", "Text", NodeKind::Leaf, json!({}), json!({"text": text, "lines": 1}), &suffix);
                if let Some(description) = description {
                    self.part_in(column, &owner, "itemDescription", "Text", NodeKind::Leaf, json!({}), json!({"text": description, "lines": 1}), &suffix);
                }
                // #EXP-1629: web's picker hint: a small muted run at the row's end.
                if let Some(hint) = hint {
                    self.part_in(item, &owner, "itemHint", "Text", NodeKind::Leaf, json!({"flexShrink": 0}), json!({"text": hint, "lines": 1}), &suffix);
                }
                if selected {
                    self.part_in(item, &owner, "check", "Icon", NodeKind::Leaf, json!({"flexShrink": 0}), json!({"name": super::builtin_icon("Select.check")}), &suffix);
                }
                item
            } else {
                let mut props = json!({"text": text, "value": v, "lines": 1, "selected": selected, "disabled": disabled});
                if mono {
                    props["mono"] = json!(true);
                    if let Some(trailing) = trailing {
                        props["trailing"] = json!(trailing);
                    }
                }
                if let Some(icon) = option.get("icon") {
                    props["icon"] = icon.clone();
                }
                if selected {
                    props["check"] = json!(super::builtin_icon("Select.check"));
                }
                // #EXP-1778: a `button`'s menu row holds the check on the
                // chosen row only (no slot on the others: the IDE menu).
                if button {
                    props["checkSlot"] = json!("chosen");
                }
                let mut style = json!({"display": "flex", "flexDirection": "row", "alignItems": "center", "flexShrink": 0});
                if mono {
                    style["fontFamily"] = json!("$type.family.mono");
                }
                self.part_in(list, &owner, "item", "Text", NodeKind::Leaf, style, props, &suffix)
            };
            self.nodes[item as usize].pressable = !disabled;
            if join_top {
                self.query_prop(item, "joinTop", Value::Bool(true));
            }
            if join_bottom {
                self.query_prop(item, "joinBottom", Value::Bool(true));
            }
            if selected {
                self.add_state(item, "selected");
            }
            if disabled {
                self.add_state(item, "disabled");
            }
        }
        // #EXP-2628: the create row follows the options (a row the cursor
        // reaches; a press fires `create {query}`).
        let create = crate::select_picker::create_row(create_label.as_deref(), &query, &picker_options);
        if let Some(text) = &create {
            let props = json!({"text": text, "value": "", "create": true, "query": query.trim(), "lines": 1, "selected": false, "disabled": false, "icon": super::builtin_icon("Select.create")});
            let item = self.part_in(list, &owner, "item", "Text", NodeKind::Leaf, json!({"display": "flex", "flexDirection": "row", "alignItems": "center", "flexShrink": 0}), props, ".create");
            self.nodes[item as usize].pressable = true;
        }
        if !shown_any && create.is_none() {
            let empty = owner.props.get("emptyText").map(js).unwrap_or_else(|| self.string("noResults"));
            self.text_part(list, &owner, "empty", &empty, "muted", "");
        }
        if self.ctx.local.select_fade.contains(&owner.id) {
            self.part_in(body, &owner, "fade", "Box", NodeKind::Container, json!({"position": "absolute", "left": 0, "right": 0, "bottom": 0, "height": crate::layout::SEARCH_LIST_FADE}), json!({}), "");
        }
        // #EXP-1629: a row's popup hangs off its VALUE (the IDE's picker
        // popover: under the value, starting with it, fitted to the view).
        self.finish_select_popup(&owner, layer, root, sheet, multiple, value_node.unwrap_or(trigger), align, width.is_none() && min_width.is_none(), list, pill, button, value_node.is_some());
    }

    /// #EXP-2668 (select-picker.json (13)): a `readOnly` Select's trigger:
    /// no press, no tab stop, no popup (`trigger_for` unset), no `open`; the
    /// static text named `name` (gpui: a label role), its `description` the
    /// a11y description (the pointer tooltip has no gpui mechanism here).
    fn read_only_trigger(&mut self, owner: &LNode, trigger: u32, name: &str) {
        let n = &mut self.nodes[trigger as usize];
        n.pressable = false;
        n.trigger_for = None;
        for q in [&mut n.part_query, &mut n.macro_query].into_iter().flatten() {
            q.states.retain(|s| s != "open");
        }
        n.props.insert("readOnly".to_string(), json!(true));
        n.props.shift_remove("icon");
        self.default_a11y(trigger, "label", json!(name));
        if let Some(d) = str_prop(&owner.props, "description").filter(|d| !d.is_empty()) {
            self.default_a11y(trigger, "description", json!(d));
        }
    }

    /// Push the Select's popup layer: anchored at the trigger (its value on
    /// a `row`), or #EXP-2625 the bottom sheet on a touch phone (Drawer
    /// chrome; a `multiple` pins `$string.done` at its bottom).
    #[allow(clippy::too_many_arguments)]
    fn finish_select_popup(&mut self, owner: &LNode, layer: u32, root: u32, sheet: bool, multiple: bool, anchor: u32, align: OverlayAlign, fit: bool, list: u32, pill: bool, button: bool, row: bool) {
        if sheet {
            if multiple {
                let label = self.string("done");
                let done = self.part_in(root, owner, "done", "Button", NodeKind::Leaf, json!({"alignSelf": "stretch", "flexShrink": 0}), json!({"label": label, "variant": "default"}), "");
                self.nodes[done as usize].pressable = true;
                // The default Button's own recipe (its fill), as FileUpload's Browse.
                self.nodes[done as usize].own_query = Some(RecipeQuery::new("Button", "root", self.ctx.recipes.native_recipe_props("Button", &self.nodes[done as usize].props.clone()), Vec::new()));
            }
            self.push_layer(layer, root, owner, LayerPlacement::Edge(OverlaySide::Bottom), true, true, false, Some(list));
            if let Some(spec) = self.layers.last_mut() {
                spec.kind = "Drawer".into();
            }
            return;
        }
        self.push_layer(layer, root, owner, LayerPlacement::Anchored { anchor, side: OverlaySide::Bottom, align }, false, true, fit, Some(list));
        self.place_select_popup(pill, button, row);
    }

    /// The just-pushed Select popup's placement: a `row`'s hangs off its
    /// value (#EXP-1629), a `pill`'s a hairline outside the pill (#EXP-1765).
    fn place_select_popup(&mut self, pill: bool, button: bool, row: bool) {
        let Some(spec) = self.layers.last_mut() else { return };
        if button {
            // #EXP-1778: the IDE pointer menu's popover, its ring outside.
            spec.offset = Some(crate::layout::SELECT_BUTTON_POPUP_OFFSET);
            spec.margin = Some(crate::layout::SELECT_ROW_POPUP_MARGIN);
            spec.inset = Some(crate::layout::SELECT_PILL_POPUP_INSET);
        } else if row {
            spec.offset = Some(crate::layout::SELECT_ROW_POPUP_OFFSET);
            spec.margin = Some(crate::layout::SELECT_ROW_POPUP_MARGIN);
        } else if pill {
            spec.offset = Some(crate::layout::SELECT_PILL_POPUP_OFFSET);
            spec.margin = Some(crate::layout::SELECT_ROW_POPUP_MARGIN);
            spec.inset = Some(crate::layout::SELECT_PILL_POPUP_INSET);
        }
    }

    /// #EXP-1629: a `row` Select's trigger: a Group row of parts (the
    /// leading `label`, a spacer, and the `button` holding the `value`
    /// (else `placeholder`) and the `chevron`), so its popup can hang off
    /// the value. The trigger itself carries the text for its accessible
    /// value.
    fn row_trigger(&mut self, owner: &LNode, text: &str, placeholder: bool, icon: Option<&str>) -> (u32, Option<u32>) {
        let label = str_prop(&owner.props, "label").map(str::to_string);
        let t = self.part(owner, "trigger", "Box", NodeKind::Container, json!({"alignSelf": "stretch", "display": "flex", "flexDirection": "row", "alignItems": "center"}), json!({"text": text, "placeholder": placeholder, "label": label}));
        self.nodes[t as usize].pressable = !bool_prop(&owner.props, "disabled");
        self.nodes[t as usize].trigger_for = Some(owner.id.clone());
        if self.is_open(&owner.id, &Map::new(), false) {
            self.add_state(t, "open");
        }
        // #EXP-1629: a `description` stacks under the label in the `labels`
        // column, which shrinks so the hint wraps; the value and chevron then
        // sit end-aligned in the `control` column (its recipe `minWidth`).
        let Some(description) = str_prop(&owner.props, "description") else {
            if let Some(label) = label {
                self.part_in(t, owner, "label", "Text", NodeKind::Leaf, json!({"flexShrink": 0}), json!({"text": label, "lines": 1}), "");
            }
            self.part_in(t, owner, "spacer", "Box", NodeKind::Container, json!({"flexGrow": 1, "minWidth": 0}), json!({}), "");
            return (t, Some(self.row_value(t, owner, text, placeholder, icon)));
        };
        let labels = self.part_in(t, owner, "labels", "Box", NodeKind::Container, json!({"display": "flex", "flexDirection": "column", "minWidth": 0, "flexShrink": 1}), json!({}), "");
        if let Some(label) = label {
            self.part_in(labels, owner, "label", "Text", NodeKind::Leaf, json!({}), json!({"text": label}), "");
        }
        let d = self.part_in(labels, owner, "description", "Text", NodeKind::Leaf, json!({"maxWidth": crate::layout::SELECT_ROW_DESCRIPTION_MAX_WIDTH}), json!({"text": description, "variant": "muted"}), "");
        self.nodes[d as usize].lines = None;
        let control = self.part_in(t, owner, "control", "Box", NodeKind::Container, json!({"display": "flex", "flexDirection": "row", "alignItems": "center", "justifyContent": "flex-end", "flexGrow": 1, "flexShrink": 1, "flexBasis": 0}), json!({}), "");
        (t, Some(self.row_value(control, owner, text, placeholder, icon)))
    }

    /// #EXP-1629: an option's `iconColor` (`$color.<name>`, or the host's
    /// resolved colour bound from data) as its glyph's own colour, over any
    /// recipe (a status picker's tinted glyphs).
    fn tint(&mut self, index: u32, color: Option<&Value>) {
        let Some(color) = color.and_then(Value::as_str).filter(|c| !c.is_empty()) else { return };
        let n = &mut self.nodes[index as usize];
        n.base_style.insert("color".to_string(), json!(color));
        n.authored_keys.push("color".to_string());
    }

    /// A `row` trigger's `button` (the IDE picker's ghost value button: the
    /// one box its hover fills) holding the `value` (else `placeholder`) and
    /// the `chevron`, under `parent`; #EXP-1764: `icon` (the chosen
    /// option's, `triggerIcon`) leads as the `valueIcon`.
    fn row_value(&mut self, parent: u32, owner: &LNode, text: &str, placeholder: bool, icon: Option<&str>) -> u32 {
        let button = self.part_in(parent, owner, "button", "Box", NodeKind::Container, json!({"display": "flex", "flexDirection": "row", "alignItems": "center", "minWidth": 0, "flexShrink": 1}), json!({}), "");
        if let Some(icon) = icon {
            self.part_in(button, owner, "valueIcon", "Icon", NodeKind::Leaf, json!({"flexShrink": 0}), json!({"name": icon}), "");
        }
        let value = self.part_in(button, owner, if placeholder { "placeholder" } else { "value" }, "Text", NodeKind::Leaf, json!({"minWidth": 0, "flexShrink": 1, "maxWidth": crate::layout::SELECT_ROW_VALUE_MAX_WIDTH}), json!({"text": text, "lines": 1}), "");
        // #EXP-2668: a `readOnly` row shows no chevron.
        if !bool_prop(&owner.props, "readOnly") {
            self.part_in(button, owner, "chevron", "Icon", NodeKind::Leaf, json!({"flexShrink": 0}), json!({"name": super::builtin_icon("Select.chevron")}), "");
        }
        value
    }

    /// A `yyyy-mm-dd` as the surface formatter's medium date (the raw
    /// value when unreadable).
    pub(crate) fn date_label(&self, iso: &str) -> String {
        match crate::format::format_date_value(self.ctx.formatter, &json!(iso), &crate::format::DateOptions::default()) {
            s if s.is_empty() => iso.to_string(),
            s => s,
        }
    }

    /// A `yyyy-mm-dd` through a TR35 pattern of the surface formatter.
    pub(crate) fn date_pattern(&self, iso: &str, pattern: &str) -> String {
        crate::format::format_date_value(self.ctx.formatter, &json!(iso), &crate::format::DateOptions { format: Some(pattern.to_string()), ..Default::default() })
    }

    /// DatePicker / DateRangePicker: trigger; open → one calendar layer:
    /// header (previous, the month title, next), the weekday row, six weeks
    /// of `day` cells from the week start (`firstDayOfWeek`, else the
    /// locale's). #VAPP-282: a DatePicker `inline: true` builds the same
    /// `calendar` IN FLOW (no trigger, no layer, start-aligned); `today`
    /// (else the host's) rings a day (recipe prop `isToday`), outside days
    /// carry `outside`, `marks` put a `mark` tone on their days
    /// (fixtures/month-grid.json).
    pub(crate) fn date_picker(&mut self, index: u32) {
        let owner = self.field_open(index);
        let range = owner.component == "DateRangePicker";
        let inline = !range && bool_prop(&owner.props, "inline");
        let (start, end) = if range {
            (owner.props.get("start").and_then(Value::as_str).unwrap_or("").to_string(), owner.props.get("end").and_then(Value::as_str).unwrap_or("").to_string())
        } else {
            (owner.props.get("value").and_then(Value::as_str).unwrap_or("").to_string(), String::new())
        };
        let placeholder = str_prop(&owner.props, "placeholder").map(str::to_string).unwrap_or_else(|| self.string("choose"));
        let text = match (range, start.is_empty()) {
            (_, true) => placeholder.clone(),
            (false, false) => self.date_label(&start),
            (true, false) => format!("{} – {}", self.date_label(&start), if end.is_empty() { "…".to_string() } else { self.date_label(&end) }),
        };
        let glyph = format!("{}.trigger", owner.component);
        let trigger = if inline { None } else { Some(self.trigger(&owner, &text, start.is_empty(), &glyph)) };
        if !inline {
            self.field_close(&owner, trigger);
        }
        if !inline && !self.is_open(&owner.id, &Map::new(), false) {
            return;
        }
        let today = owner.props.get("today").and_then(Value::as_str).filter(|t| dates::parse(t).is_some()).map(str::to_string).or_else(|| self.today());
        let marks = mark_tones(owner.props.get("marks"));
        let (y, m) = self.ctx.local.month.get(&owner.id).copied().or_else(|| dates::parse(&start).map(|(y, m, _)| (y, m))).or_else(|| today.as_deref().and_then(dates::parse).map(|(y, m, _)| (y, m))).or_else(|| owner.props.get("min").and_then(Value::as_str).and_then(dates::parse).map(|(y, m, _)| (y, m))).unwrap_or((2026, 1));
        let first_dow = owner.props.get("firstDayOfWeek").and_then(Value::as_u64).map(|d| (d % 7) as u32).unwrap_or_else(|| crate::locale::week_start(self.ctx.locale) as u32);
        // #VAPP-282: the web reference's geometry (web/base-css.ts
        // `.xui-calendar-*`): header 28 tall (28 x 28 steppers), `sm` to the
        // grid; the grid = the weekday row (24 tall, narrow names) and six
        // weeks, `xxs` apart; a day = a 32-wide column, its label centred.
        let calendar_style = json!({"display": "flex", "flexDirection": "column", "gap": "$spacing.sm", "padding": "$spacing.sm", "borderRadius": "$radius.md"});
        let (layer, root) = match trigger {
            Some(t) => self.popup(&owner, "calendar", t, calendar_style),
            None => {
                let mut style = calendar_style;
                style["alignSelf"] = json!("flex-start");
                (0, self.part(&owner, "calendar", "Box", NodeKind::Container, style, json!({})))
            }
        };
        let header = self.part_in(root, &owner, "header", "Box", NodeKind::Container, json!({"display": "flex", "flexDirection": "row", "alignItems": "center", "justifyContent": "space-between", "gap": "$spacing.xs"}), json!({}), "");
        self.nodes[header as usize].part_query = None;
        let button = |b: &mut Self, parent: u32, part: &str, glyph: &str, label_id: &str| {
            let label = b.string(label_id);
            let n = b.part_in(parent, &owner, part, "Button", NodeKind::Leaf, json!({"flexShrink": 0, "width": 28, "height": 28, "borderRadius": "$radius.sm"}), json!({"icon": super::builtin_icon(glyph), "label": label, "variant": "ghost", "size": "icon"}), "");
            b.nodes[n as usize].pressable = true;
            b.nodes[n as usize].own_query = Some(RecipeQuery::new("Button", "root", b.ctx.recipes.native_recipe_props("Button", &b.nodes[n as usize].props.clone()), Vec::new()));
            n
        };
        button(self, header, "previous", &format!("{}.previousMonth", "DatePicker"), "previousMonth");
        // Round 2: month and weekday names through the surface formatter.
        let title = self.date_pattern(&dates::format(y, m, 1), "MMMM yyyy");
        let t = self.part_in(header, &owner, "title", "Text", NodeKind::Leaf, json!({"flexGrow": 1, "textAlign": "center", "fontWeight": "$type.weight.medium"}), json!({"text": title, "variant": "label", "month": m, "year": y}), "");
        self.nodes[t as usize].live = Some("polite".into());
        button(self, header, "next", "DatePicker.nextMonth", "nextMonth");
        let week_style = json!({"display": "flex", "flexDirection": "row", "gap": "$spacing.xxs"});
        let day_h = self.ctx.menu_row;
        let cell_style = json!({"flexGrow": 1, "flexBasis": 0, "minWidth": 32, "height": day_h, "lineHeight": day_h, "textAlign": "center"});
        let weekday_style = json!({"flexGrow": 1, "flexBasis": 0, "minWidth": 32, "height": 24, "lineHeight": 24, "textAlign": "center", "fontSize": "$type.size.xs", "color": "$color.mutedForeground"});
        let grid = self.part_in(root, &owner, "grid", "Box", NodeKind::Container, json!({"display": "flex", "flexDirection": "column", "gap": "$spacing.xxs"}), json!({}), "");
        self.nodes[grid as usize].part_query = None;
        let weekdays = self.part_in(grid, &owner, "weekdays", "Box", NodeKind::Container, week_style.clone(), json!({}), "");
        self.nodes[weekdays as usize].part_query = None;
        for c in 0..7u32 {
            let dow = (first_dow + c) % 7;
            // 2026-01-04 is a Sunday: the column head = the narrow name
            // (`EEEEE`), its accessible name the short one (`EEE`).
            let iso = dates::format(2026, 1, 4 + dow);
            let (name, short) = (self.date_pattern(&iso, "EEEEE"), self.date_pattern(&iso, "EEE"));
            let w = self.part_in(weekdays, &owner, "weekday", "Text", NodeKind::Leaf, weekday_style.clone(), json!({"text": name, "variant": "caption", "weekday": dow}), &format!(".{c}"));
            self.nodes[w as usize].part_query = None;
            self.default_a11y(w, "label", json!(short));
        }
        let lead = (dates::weekday(y, m, 1) + 7 - first_dow) % 7;
        let (sy, sm, sd) = dates::add_days(y, m, 1, -(lead as i32));
        let min = owner.props.get("min").and_then(Value::as_str).unwrap_or("").to_string();
        let max = owner.props.get("max").and_then(Value::as_str).unwrap_or("").to_string();
        let anchor = self.ctx.local.range_anchor.get(&owner.id).cloned();
        let (lo, hi) = match (&anchor, range) {
            (Some(a), true) => (a.clone(), String::new()),
            _ => (start.clone(), end.clone()),
        };
        for r in 0..6 {
            let week = self.part_in(grid, &owner, "week", "Box", NodeKind::Container, week_style.clone(), json!({}), &format!(".{r}"));
            self.nodes[week as usize].part_query = None;
            for c in 0..7 {
                let (dy, dm, dd) = dates::add_days(sy, sm, sd, r * 7 + c);
                let date = dates::format(dy, dm, dd);
                let outside = dm != m;
                let disabled = (!min.is_empty() && date < min) || (!max.is_empty() && date > max);
                let is_start = !lo.is_empty() && date == lo;
                let is_end = range && !hi.is_empty() && date == hi;
                let in_range = range && !lo.is_empty() && !hi.is_empty() && date > lo && date < hi;
                let selected = is_start || is_end;
                let is_today = today.as_deref() == Some(date.as_str());
                let mut props = json!({"text": dd.to_string(), "date": date, "outside": outside, "disabled": disabled, "selected": selected, "inRange": in_range, "rangeStart": range && is_start, "rangeEnd": is_end, "today": is_today});
                if let Some(tone) = marks.get(&date) {
                    props["mark"] = json!(tone);
                }
                let day = self.part_in(week, &owner, "day", "Text", NodeKind::Leaf, cell_style.clone(), props, &format!(".{r}.{c}"));
                // The cell's name = the full localized date (the reference's
                // `{weekday: long, year, month: long, day}`).
                let label = crate::format::format_date_value(self.ctx.formatter, &json!(date), &crate::format::DateOptions { style: Some(crate::format::DateStyle::Full), ..Default::default() });
                self.default_a11y(day, "label", json!(label));
                self.nodes[day as usize].pressable = !disabled;
                if selected {
                    self.add_state(day, "selected");
                }
                if disabled {
                    self.add_state(day, "disabled");
                }
                if in_range {
                    self.query_prop(day, "inRange", Value::Bool(true));
                }
                if is_today {
                    self.query_prop(day, "isToday", Value::Bool(true));
                }
                if outside {
                    self.query_prop(day, "outside", Value::Bool(true));
                }
            }
        }
        match trigger {
            Some(anchor) => self.push_layer(layer, root, &owner, LayerPlacement::Anchored { anchor, side: OverlaySide::Bottom, align: OverlayAlign::Start }, false, true, false, None),
            None => self.field_close(&owner, None),
        }
    }

    /// The host's notion of today (`SurfaceSettings.today`), if set.
    fn today(&self) -> Option<String> {
        self.ctx.today.clone()
    }

    /// TimePicker: trigger; open → a scrolling list layer every `step`
    /// minutes from `min` to `max`.
    pub(crate) fn time_picker(&mut self, index: u32) {
        let owner = self.field_open(index);
        let value = owner.props.get("value").and_then(Value::as_str).unwrap_or("").to_string();
        let placeholder = str_prop(&owner.props, "placeholder").map(str::to_string).unwrap_or_else(|| "--:--".to_string());
        let trigger = self.trigger(&owner, if value.is_empty() { &placeholder } else { &value }, value.is_empty(), "TimePicker.trigger");
        self.field_close(&owner, Some(trigger));
        // #EXP-2625: a bound `open` opens it from the host (a shortcut).
        if !self.is_open(&owner.id, &owner.props, false) {
            return;
        }
        let step = owner.props.get("step").and_then(Value::as_f64).unwrap_or(15.0).max(1.0) as u32;
        let min = owner.props.get("min").and_then(Value::as_str).and_then(parse_time).unwrap_or(0);
        let max = owner.props.get("max").and_then(Value::as_str).and_then(parse_time).unwrap_or(23 * 60 + 59);
        let (layer, root) = self.popup(&owner, "list", trigger, json!({"display": "flex", "flexDirection": "column", "padding": "$spacing.xs", "borderRadius": "$radius.md", "maxHeight": 240, "overflowY": "scroll"}));
        let mut t = min;
        let mut i = 0;
        while t <= max && i < 24 * 60 {
            let label = format_time(t);
            let selected = label == value;
            let item = self.part_in(root, &owner, "item", "Text", NodeKind::Leaf, json!({}), json!({"text": label, "value": label, "lines": 1, "selected": selected}), &format!(".{i}"));
            self.nodes[item as usize].pressable = true;
            if selected {
                self.add_state(item, "selected");
            }
            t += step;
            i += 1;
        }
        self.push_layer(layer, root, &owner, LayerPlacement::Anchored { anchor: trigger, side: OverlaySide::Bottom, align: OverlayAlign::Start }, false, true, true, Some(root));
    }

    /// NumberField: the bordered `field` box holds decrement, the host text
    /// `input`, the unit and increment.
    pub(crate) fn number_field(&mut self, index: u32) {
        let owner = self.field_open(index);
        let value = number_prop(&owner.props, "value");
        let min = number_prop(&owner.props, "min");
        let max = number_prop(&owner.props, "max");
        let (_, precision) = number_step_precision(&owner.props);
        let disabled = bool_prop(&owner.props, "disabled");
        let field = self.part(&owner, "field", "Box", NodeKind::Container, json!({"display": "flex", "flexDirection": "row", "alignItems": "center", "alignSelf": "stretch", "gap": "$spacing.xxs"}), json!({}));
        // The reference's `part('field', disabled && 'disabled')`: the whole
        // frame dims (its recipe's `disabled` opacity), not only the value.
        if disabled {
            self.add_state(field, "disabled");
        }
        let stepper = |b: &mut Self, part: &str, at_limit: bool| {
            let label = b.string(part);
            let glyph = format!("NumberField.{part}");
            let n = b.part_in(field, &owner, part, "Button", NodeKind::Leaf, json!({"flexShrink": 0}), json!({"icon": super::builtin_icon(&glyph), "label": label, "variant": "ghost", "size": "icon", "disabled": disabled || at_limit}), "");
            b.nodes[n as usize].pressable = !(disabled || at_limit);
            if disabled || at_limit {
                b.add_state(n, "disabled");
            }
            n
        };
        stepper(self, "decrement", value.zip(min).is_some_and(|(v, m)| v <= m));
        let text = value.map(|v| self.ctx.formatter.number(v, crate::format::NumberOptions { decimals: Some(precision), grouping: true })).unwrap_or_default();
        let mut props = Self::control_props(&owner);
        props["text"] = json!(text);
        let input = self.part_in(field, &owner, "input", "NumberField", NodeKind::Leaf, json!({"flexGrow": 1, "flexBasis": 0, "minWidth": 40}), props, "");
        self.nodes[input as usize].pressable = !disabled;
        if let Some(unit) = str_prop(&owner.props, "unit") {
            self.text_part(field, &owner, "unit", unit, "muted", "");
        }
        stepper(self, "increment", value.zip(max).is_some_and(|(v, m)| v >= m));
        self.field_close(&owner, Some(field));
    }

    /// ChipInput: the `field` box wraps the chips (label + remove) and the
    /// host text `input`; typed text offers matching suggestions in a layer.
    pub(crate) fn chip_input(&mut self, index: u32) {
        let owner = self.field_open(index);
        let values: Vec<String> = owner.props.get("values").and_then(Value::as_array).map(|a| a.iter().map(js).collect()).unwrap_or_default();
        let disabled = bool_prop(&owner.props, "disabled");
        let field = self.part(&owner, "field", "Box", NodeKind::Container, json!({"display": "flex", "flexDirection": "row", "flexWrap": "wrap", "alignItems": "center", "alignSelf": "stretch", "gap": "$spacing.xs"}), json!({}));
        if disabled {
            self.add_state(field, "disabled");
        }
        for (i, v) in values.iter().enumerate() {
            let suffix = format!(".{i}");
            let chip = self.part_in(field, &owner, "chip", "Box", NodeKind::Container, json!({"display": "flex", "flexDirection": "row", "alignItems": "center", "gap": "$spacing.xxs", "flexShrink": 0}), json!({"value": v}), &suffix);
            let _ = chip;
            self.part_in(chip, &owner, "chipLabel", "Text", NodeKind::Leaf, json!({}), json!({"text": v, "lines": 1}), &suffix);
            if !disabled {
                let label = self.string_with("removeItem", &[("name", v)]);
                let r = self.part_in(chip, &owner, "remove", "Icon", NodeKind::Leaf, json!({"flexShrink": 0}), json!({"name": super::builtin_icon("ChipInput.remove"), "size": "sm", "label": label, "value": v}), &suffix);
                self.nodes[r as usize].pressable = true;
            }
        }
        let query = self.ctx.local.query.get(&owner.id).cloned().unwrap_or_default();
        let at_max = owner.props.get("max").and_then(Value::as_f64).is_some_and(|m| values.len() as f64 >= m);
        let placeholder = if values.is_empty() { str_prop(&owner.props, "placeholder").unwrap_or("").to_string() } else { String::new() };
        let input = self.part_in(field, &owner, "input", "ChipInput", NodeKind::Leaf, json!({"flexGrow": 1, "flexBasis": 80, "minWidth": 80}), json!({"text": query, "placeholder": placeholder, "disabled": disabled || at_max}), "");
        self.nodes[input as usize].pressable = !disabled;
        self.field_close(&owner, Some(field));
        let needle = query.trim().to_lowercase();
        if needle.is_empty() || disabled || at_max {
            return;
        }
        let suggestions: Vec<Value> = owner
            .props
            .get("suggestions")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter(|o| o.get("label").map(js).is_some_and(|l| l.to_lowercase().contains(&needle)) && !values.contains(&o.get("value").map(js).unwrap_or_default())).cloned().collect())
            .unwrap_or_default();
        if suggestions.is_empty() {
            return;
        }
        let (layer, root) = self.popup(&owner, "suggestions", field, json!({"display": "flex", "flexDirection": "column", "padding": "$spacing.xs", "borderRadius": "$radius.md", "maxHeight": 240, "overflowY": "scroll"}));
        for (i, o) in suggestions.iter().enumerate() {
            let item = self.part_in(root, &owner, "suggestion", "Text", NodeKind::Leaf, json!({}), json!({"text": o.get("label").map(js).unwrap_or_default(), "value": o.get("value").map(js).unwrap_or_default(), "lines": 1}), &format!(".{i}"));
            self.nodes[item as usize].pressable = true;
        }
        self.push_layer(layer, root, &owner, LayerPlacement::Anchored { anchor: field, side: OverlaySide::Bottom, align: OverlayAlign::Start }, false, true, true, Some(root));
    }

    /// FileUpload: the dashed `dropzone` (icon, hint, browse) and one row
    /// per attached file (name, size, remove).
    pub(crate) fn file_upload(&mut self, index: u32) {
        let owner = self.field_open(index);
        let disabled = bool_prop(&owner.props, "disabled");
        let zone = self.part(&owner, "dropzone", "Box", NodeKind::Container, json!({"display": "flex", "flexDirection": "column", "alignItems": "center", "gap": "$spacing.xs", "padding": "$spacing.md", "alignSelf": "stretch"}), json!({"accept": owner.props.get("accept").cloned().unwrap_or(Value::Null), "multiple": bool_prop(&owner.props, "multiple")}));
        self.nodes[zone as usize].pressable = !disabled;
        self.icon_part(zone, &owner, "icon", "FileUpload.icon", "");
        let title = self.string("dropFiles");
        let t = self.text_part(zone, &owner, "title", &title, "label", "");
        // The title's weight (the web's `.xui-FileUpload-title`); a
        // `FileUpload/title` recipe overrides it.
        self.style_default(t, &[("fontWeight", json!("$type.weight.medium"))]);
        if let Some(hint) = str_prop(&owner.props, "hint") {
            self.text_part(zone, &owner, "hint", hint, "muted", "");
        }
        let browse_label = self.string("browse");
        // EXP-1563: Browse carries no `disabled` of its own (inert through
        // `pressable` alone): the disabled dropzone already dims it once,
        // web's look; the Button's own disabled state on top drew it at a
        // quarter on the natives.
        let browse = self.part_in(zone, &owner, "browse", "Button", NodeKind::Leaf, json!({"flexShrink": 0}), json!({"label": browse_label, "variant": "outline", "size": "sm"}), "");
        self.nodes[browse as usize].pressable = !disabled;
        self.nodes[browse as usize].own_query = Some(RecipeQuery::new("Button", "root", self.ctx.recipes.native_recipe_props("Button", &self.nodes[browse as usize].props.clone()), Vec::new()));
        let files = owner.props.get("files").and_then(Value::as_array).cloned().unwrap_or_default();
        for (i, f) in files.iter().enumerate() {
            let suffix = format!(".{i}");
            let name = f.get("name").map(js).unwrap_or_default();
            let row = self.part_in(owner.index, &owner, "file", "Box", NodeKind::Container, json!({"display": "flex", "flexDirection": "row", "alignItems": "center", "gap": "$spacing.sm"}), json!({"name": name}), &suffix);
            self.icon_part(row, &owner, "fileIcon", "FileUpload.file", &suffix);
            self.part_in(row, &owner, "fileName", "Text", NodeKind::Leaf, json!({"flexGrow": 1, "flexShrink": 1, "minWidth": 0}), json!({"text": name, "lines": 1}), &suffix);
            if let Some(size) = f.get("size").and_then(Value::as_f64) {
                let meta = format_bytes_with(self.ctx.formatter, size);
                self.text_part(row, &owner, "fileMeta", &meta, "muted", &suffix);
            }
            if !disabled {
                let label = self.string_with("removeItem", &[("name", &name)]);
                let r = self.part_in(row, &owner, "remove", "Icon", NodeKind::Leaf, json!({"flexShrink": 0}), json!({"name": super::builtin_icon("FileUpload.remove"), "size": "sm", "label": label, "file": name}), &suffix);
                self.nodes[r as usize].pressable = true;
            }
        }
        self.field_close(&owner, Some(zone));
    }

    /// Checkbox / Switch: the control box beside label + description.
    pub(crate) fn check(&mut self, index: u32) {
        let owner = self.nodes[index as usize].clone();
        self.style_default(index, &[("display", json!("flex")), ("flexDirection", json!("row")), ("alignItems", json!("center")), ("gap", json!("$spacing.sm"))]);
        self.nodes[index as usize].kind = NodeKind::Container;
        self.nodes[index as usize].pressable = !bool_prop(&owner.props, "disabled");
        let control_part = if owner.component == "Switch" { "track" } else { "box" };
        let checked = bool_prop(&owner.props, "checked");
        let invalid = !self.field_errors(&owner).is_empty();
        // Round 9 §6.6: a Checkbox's message sits in the text column, under
        // its label (the web's `.xui-field-text`).
        let body_message = owner.component == "Checkbox" && (invalid || self.ctx.local.errors.get(&owner.id).is_some_and(|e| e.shown.is_some()));
        if body_message {
            self.nodes[index as usize].base_style.insert("alignItems".into(), json!("flex-start"));
        }
        let mut control_props = json!({"checked": checked, "disabled": bool_prop(&owner.props, "disabled")});
        if owner.component == "Switch" {
            control_props["size"] = json!(str_prop(&owner.props, "size").unwrap_or("default"));
        }
        // Round 8: the mixed box (recipes `indeterminate`: the checked look
        // with the dash; painters draw `Checkbox.check.indeterminate`).
        if owner.component == "Checkbox" {
            control_props["indeterminate"] = json!(bool_prop(&owner.props, "indeterminate"));
        }
        let control = |b: &mut Self, parent: u32| {
            let c = b.part_in(parent, &owner, control_part, &owner.component, NodeKind::Leaf, json!({"flexShrink": 0}), control_props.clone(), "");
            // Two lines beside it: the box stays on the first (`xxs` = the
            // web's half-leading of the 16px box on the 20px label).
            if body_message {
                b.nodes[c as usize].base_style.insert("marginTop".into(), json!("$spacing.xxs"));
            }
            if checked {
                b.add_state(c, "checked");
            }
            if invalid {
                b.add_state(c, "invalid");
            }
            c
        };
        let text = |b: &mut Self, parent: u32| {
            let has_desc = str_prop(&owner.props, "description").is_some();
            if has_desc || body_message {
                let col = b.part_in(parent, &owner, "body", "Box", NodeKind::Container, json!({"display": "flex", "flexDirection": "column", "gap": "$spacing.xxs", "flexGrow": 1, "minWidth": 0}), json!({}), "");
                if let Some(label) = str_prop(&owner.props, "label") {
                    b.text_part(col, &owner, "label", label, "body", "");
                }
                if let Some(d) = str_prop(&owner.props, "description") {
                    b.text_part(col, &owner, "description", d, "muted", "");
                }
                return Some(col);
            } else if owner.component == "Switch" && str_prop(&owner.props, "label") == Some("") {
                // VAPP-280: a label-less Switch (a SettingsRow's control,
                // `label: ""`) keeps the web's empty `body` column, which
                // grows and holds the track at the end; no empty label part.
                b.part_in(parent, &owner, "body", "Box", NodeKind::Container, json!({"display": "flex", "flexDirection": "column", "flexGrow": 1, "minWidth": 0}), json!({}), "");
            } else if let Some(label) = str_prop(&owner.props, "label") {
                let l = b.text_part(parent, &owner, "label", label, "body", "");
                b.nodes[l as usize].base_style.insert("flexGrow".into(), json!(1));
                b.nodes[l as usize].base_style.insert("minWidth".into(), json!(0));
            }
            None
        };
        let body = if owner.component == "Switch" {
            let body = text(self, index);
            control(self, index);
            body
        } else {
            control(self, index);
            text(self, index)
        };
        if let Some(col) = body.filter(|_| body_message) {
            self.field_message(col, &owner);
            return;
        }
        if let Some((e, _)) = self.field_message(index, &owner) {
            self.nodes[e as usize].base_style.insert("flexBasis".into(), json!("100%"));
            self.style_default(index, &[("flexWrap", json!("wrap"))]);
        }
    }

    pub(crate) fn radio(&mut self, index: u32) {
        let owner = self.nodes[index as usize].clone();
        let horizontal = str_prop(&owner.props, "orientation") == Some("horizontal");
        // The gap is the `Radio/root` recipe's ($spacing.sm, round 2 §7).
        self.style_default(index, &[("display", json!("flex")), ("flexDirection", json!("column"))]);
        self.nodes[index as usize].kind = NodeKind::Container;
        if let Some(label) = str_prop(&owner.props, "label") {
            self.text_part(index, &owner, "label", label, "label", "");
        }
        let items = self.part(&owner, "items", "Box", NodeKind::Container, json!({"display": "flex", "flexDirection": if horizontal { "row" } else { "column" }, "gap": "$spacing.sm", "flexWrap": "wrap"}), json!({}));
        let value = owner.props.get("value").map(js);
        // VAPP-103: only OBJECT options paint (`options: [null]` skips the entry).
        let options: Vec<Value> = owner.props.get("options").and_then(Value::as_array).map(|a| a.iter().filter(|o| o.is_object()).cloned().collect()).unwrap_or_default();
        for (i, option) in options.iter().enumerate() {
            let v = option.get("value").map(js).unwrap_or_default();
            let checked = value.as_deref() == Some(v.as_str());
            // VAPP-90: the ROW is a plain option row (no recipe — the
            // `Radio/item` recipe is the 16 px circle); the `.dot` LEAF wears
            // the `item` circle recipe and the painter draws `dot` inside it.
            let row = self.part_in(items, &owner, "item", "Box", NodeKind::Container, json!({"display": "flex", "flexDirection": "row", "alignItems": "center", "gap": "$spacing.sm"}), json!({"value": v, "checked": checked}), &format!(".{i}"));
            let disabled = bool_prop(&owner.props, "disabled") || option.get("disabled").and_then(Value::as_bool).unwrap_or(false);
            self.nodes[row as usize].pressable = !disabled;
            self.nodes[row as usize].part_query = None;
            let dot = self.part_in(row, &owner, "dot", "Radio", NodeKind::Leaf, json!({"flexShrink": 0}), json!({"checked": checked}), &format!(".{i}"));
            self.nodes[dot as usize].pressable = !disabled;
            let mut circle = RecipeQuery::new("Radio", "item", self.ctx.recipes.native_recipe_props("Radio", &owner.props), Vec::new());
            if checked {
                circle.states.push("checked".into());
            }
            self.nodes[dot as usize].part_query = Some(circle);
            let label = option.get("label").map(js).unwrap_or_default();
            self.text_part(row, &owner, "label", &label, "body", &format!(".{i}"));
        }
        self.field_message(index, &owner);
    }

    /// ChoiceTiles (EXP-1280): a grid of `columns` (1–4) equal tiles, one
    /// per option: `tile.<i>` (pressable, `selected` when its value is in
    /// `value`, comma-joined when `type: multiple`) holding `picture.<i>`
    /// (an Image, `aspectRatio` 1.6, cover; EVERY tile has one once any
    /// option has an `image`, so a row keeps one height: a missing picture
    /// paints the Image fallback), `label.<i>` and `description.<i>`.
    pub(crate) fn choice_tiles(&mut self, index: u32) {
        let owner = self.nodes[index as usize].clone();
        let columns = owner.props.get("columns").and_then(Value::as_f64).filter(|c| c.is_finite()).unwrap_or(2.0).round().clamp(1.0, 4.0) as u32;
        // The gap is the `ChoiceTiles/root` recipe's.
        self.style_default(index, &[("display", json!("grid")), ("gridTemplateColumns", json!(format!("repeat({columns}, minmax(0, 1fr))"))), ("alignItems", json!("stretch"))]);
        self.nodes[index as usize].kind = NodeKind::Container;
        let picked = choice_values(&owner.props);
        let options: Vec<Value> = owner.props.get("options").and_then(Value::as_array).map(|a| a.iter().filter(|o| o.is_object()).cloned().collect()).unwrap_or_default();
        let pictures = options.iter().any(|o| o.get("image").and_then(Value::as_str).is_some_and(|s| !s.is_empty()));
        let all_disabled = bool_prop(&owner.props, "disabled");
        let invalid = !self.field_errors(&owner).is_empty();
        for (i, option) in options.iter().enumerate() {
            let suffix = format!(".{i}");
            let v = option.get("value").map(js).unwrap_or_default();
            let selected = picked.contains(&v);
            let disabled = all_disabled || option.get("disabled").and_then(Value::as_bool).unwrap_or(false);
            let label = option.get("label").map(js).unwrap_or_default();
            let tile = self.part_in(index, &owner, "tile", "Box", NodeKind::Container, json!({"display": "flex", "flexDirection": "column", "minWidth": 0}), json!({"value": v, "label": label, "selected": selected, "disabled": disabled}), &suffix);
            self.nodes[tile as usize].pressable = !disabled;
            for (on, state) in [(selected, "selected"), (disabled, "disabled"), (invalid, "invalid")] {
                if on {
                    self.add_state(tile, state);
                }
            }
            if pictures {
                let src = option.get("image").and_then(Value::as_str).filter(|s| !s.is_empty());
                let mut props = json!({"alt": "", "fit": "cover", "aspectRatio": CHOICE_PICTURE_ASPECT});
                if let Some(src) = src {
                    props["src"] = json!(src);
                }
                let pic = self.part_in(tile, &owner, "picture", "Image", NodeKind::Leaf, json!({"alignSelf": "stretch", "aspectRatio": CHOICE_PICTURE_ASPECT, "flexShrink": 0, "minWidth": 0}), props, &suffix);
                let _ = pic;
            }
            self.text_part(tile, &owner, "label", &label, "body", &suffix);
            if let Some(d) = option.get("description").map(js).filter(|d| !d.is_empty()) {
                self.text_part(tile, &owner, "description", &d, "muted", &suffix);
            }
        }
        if let Some((e, _)) = self.field_message(index, &owner) {
            // The error spans every column.
            self.nodes[e as usize].base_style.insert("gridColumn".into(), json!("1 / -1"));
        }
    }

    pub(crate) fn slider(&mut self, index: u32) {
        let owner = self.nodes[index as usize].clone();
        self.style_default(index, &[("display", json!("flex")), ("flexDirection", json!("column")), ("gap", json!("$spacing.xs"))]);
        self.nodes[index as usize].kind = NodeKind::Container;
        if owner.props.get("label").is_some() {
            let head = self.part(&owner, "header", "Box", NodeKind::Container, json!({"display": "flex", "flexDirection": "row", "alignItems": "center", "justifyContent": "space-between"}), json!({}));
            if let Some(label) = str_prop(&owner.props, "label") {
                self.text_part(head, &owner, "label", label, "label", "");
            }
            // #VAPP-286: `showValue: false` prints no value above the track.
            let show_value = owner.props.get("showValue").and_then(Value::as_bool).unwrap_or(true);
            if let Some(v) = owner.props.get("value").filter(|_| show_value) {
                let text = js(v);
                self.text_part(head, &owner, "value", &text, "muted", "");
            }
        }
        let mut props = owner.props.clone();
        props.shift_remove("label");
        // #VAPP-286: a leading `icon` and/or an `endLabel` put the track in a
        // `row` (centred, gap sm): the icon (iconSm), the track (grows from a
        // zero basis), the end label (end-aligned; its min width = the recipe).
        let icon = str_prop(&owner.props, "icon").filter(|s| !s.is_empty()).map(str::to_string);
        let end = owner.props.get("endLabel").filter(|v| !v.is_null()).map(js).filter(|s| !s.is_empty());
        let track = if icon.is_some() || end.is_some() {
            let row = self.part(&owner, "row", "Box", NodeKind::Container, json!({"display": "flex", "flexDirection": "row", "alignItems": "center", "gap": "$spacing.sm", "alignSelf": "stretch"}), json!({}));
            if let Some(name) = icon {
                self.part_in(row, &owner, "icon", "Icon", NodeKind::Leaf, json!({"flexShrink": 0}), json!({"name": name, "size": "sm"}), "");
            }
            let track = self.part_in(row, &owner, "track", "Slider", NodeKind::Leaf, json!({"flexGrow": 1, "flexShrink": 1, "flexBasis": 0, "minWidth": 0}), Value::Object(props), "");
            if let Some(text) = end {
                self.part_in(row, &owner, "end", "Text", NodeKind::Leaf, json!({"flexShrink": 0, "textAlign": "end"}), json!({"text": text, "variant": "muted", "lines": 1}), "");
            }
            track
        } else {
            self.part_in(index, &owner, "track", "Slider", NodeKind::Leaf, json!({"alignSelf": "stretch"}), Value::Object(props), "")
        };
        self.nodes[track as usize].pressable = !bool_prop(&owner.props, "disabled");
    }

    /// Form: a column of its children; `summary` lists every failed check
    /// above them after a refused submit (a live region).
    pub(crate) fn form(&mut self, index: u32, node: &UiNode, scope: &str) {
        self.style_default(index, &[("display", json!("flex")), ("flexDirection", json!("column")), ("gap", json!("$spacing.md"))]);
        let owner = self.nodes[index as usize].clone();
        self.forms.insert(owner.id.clone(), (bool_prop(&owner.props, "disabled"), bool_prop(&owner.props, "busy")));
        if bool_prop(&owner.props, "summary") {
            let mut messages: Vec<String> = Vec::new();
            for field in self.form_fields_of(node) {
                if let Some(e) = self.ctx.local.errors.get(&field) {
                    messages.extend(e.messages.iter().cloned());
                }
            }
            if !messages.is_empty() {
                let s = self.text_part(index, &owner, "summary", &messages.join("\n"), "body", "");
                self.nodes[s as usize].live = Some("assertive".into());
                self.add_state(s, "invalid");
            }
        }
        self.children_of(index, node, scope, false);
    }

    /// #EDE-65 R: a Composer's `leading` and `trailing` slots. The Composer
    /// stays ONE measured leaf (its painter draws the field, the attach
    /// control and the send disc); the core lays out a `bar` row at the
    /// bottom of its content box, the send disc's height: `leading` at the
    /// start edge, a spacer, `trailing`, then the send disc's square
    /// (`sendSpace`, never painted). A painter draws the attach control
    /// before `trailing` (its frame's width + the bar's gap further from
    /// send). A leaf with children lays them out at its measured size
    /// (`engine.rs`). #EXP-2696: a FLAT one's `trailing` and `sendSpace` sit
    /// in an `end` group that wraps under the field when the row is too
    /// narrow (below).
    ///
    /// #EXP-1762: `above` = ONE child over the field, inside the card: an
    /// `above` column FIRST (the content box's full width, at its top), the
    /// bar last (`space-between` keeps it at the bottom). Unlike the row's
    /// slots it SIZES the composer: the engine adds its height + the root's
    /// gap to the measure (`View::above_extra`); a painter puts the field
    /// below it. #EDE-65: a hidden child (`visible` falsy) = no slot at all:
    /// no column, no gap, no top offset.
    pub(crate) fn composer_slots(&mut self, index: u32, node: &UiNode, layer: u32, scope: &str) {
        let Some(slots) = &node.slots else { return };
        let owner = self.nodes[index as usize].clone();
        let above = slots.get("above").filter(|n| self.visible(n, scope));
        let justify = if above.is_some() { "space-between" } else { "flex-end" };
        self.style_default(index, &[("display", json!("flex")), ("flexDirection", json!("column")), ("justifyContent", json!(justify))]);
        if let Some(slot) = above {
            let wrap = self.part(&owner, "above", "Box", NodeKind::Container, json!({"display": "flex", "flexDirection": "column", "alignItems": "stretch", "alignSelf": "stretch", "flexShrink": 0, "minWidth": 0}), json!({}));
            self.add(slot, Some(wrap), layer, scope, false);
        }
        // #EXP-2696: a FLAT row WRAPS (web's `flex-wrap`, packages/ui
        // composer.tsx): `leading` + the field (the spacer, at least
        // [`crate::measure::COMPOSER_FLAT_FIELD_MIN`]) on the first line;
        // when the `end` group (`trailing` at its own width, the attach
        // control and send: ONE item, it never splits) does not fit beside
        // them it wraps onto a second line, right-aligned, where `trailing`
        // still gives way (shrinks, clipped) before send. The attach
        // control's room is `end`'s start margin (it paints there:
        // `$spacing.xs` here, the restyle adds
        // [`crate::measure::COMPOSER_ATTACH_W`]); `leading` and send never
        // shrink.
        if str_prop(&node.props, "layout") == Some("flat") {
            let bar = self.part(&owner, "bar", "Box", NodeKind::Container, json!({"display": "flex", "flexDirection": "row", "flexWrap": "wrap", "justifyContent": "flex-end", "alignItems": "center", "gap": "$spacing.xs", "minHeight": "$control.buttonIcon", "flexShrink": 0, "alignSelf": "stretch"}), json!({}));
            if let Some(slot) = slots.get("leading") {
                let wrap = self.part_in(bar, &owner, "leading", "Box", NodeKind::Container, json!({"display": "flex", "flexDirection": "row", "alignItems": "center", "flexShrink": 0}), json!({}), "");
                self.add(slot, Some(wrap), layer, scope, false);
            }
            self.part_in(bar, &owner, "spacer", "Box", NodeKind::Container, json!({"flexGrow": 1, "flexShrink": 1, "minWidth": crate::measure::COMPOSER_FLAT_FIELD_MIN}), json!({}), "");
            let mut end = json!({"display": "flex", "flexDirection": "row", "alignItems": "center", "gap": "$spacing.xs", "flexShrink": 1, "minWidth": 0});
            if bool_prop(&node.props, "attachments") {
                end["marginInlineStart"] = json!("$spacing.xs");
            }
            let end = self.part_in(bar, &owner, "end", "Box", NodeKind::Container, end, json!({}), "");
            if let Some(slot) = slots.get("trailing") {
                let wrap = self.part_in(end, &owner, "trailing", "Box", NodeKind::Container, json!({"display": "flex", "flexDirection": "row", "alignItems": "center", "flexShrink": 1, "minWidth": 0, "overflow": "hidden"}), json!({}), "");
                self.add(slot, Some(wrap), layer, scope, false);
            }
            self.part_in(end, &owner, "sendSpace", "Box", NodeKind::Container, json!({"width": "$control.buttonIcon", "height": "$control.buttonIcon", "flexShrink": 0}), json!({}), "");
            return;
        }
        let bar = self.part(&owner, "bar", "Box", NodeKind::Container, json!({"display": "flex", "flexDirection": "row", "alignItems": "center", "gap": "$spacing.xs", "height": "$control.buttonIcon", "flexShrink": 0, "alignSelf": "stretch"}), json!({}));
        for (name, grow) in [("leading", false), ("trailing", true)] {
            if grow {
                self.part_in(bar, &owner, "spacer", "Box", NodeKind::Container, json!({"flexGrow": 1, "flexShrink": 1, "minWidth": 0}), json!({}), "");
            }
            let Some(slot) = slots.get(name) else { continue };
            let wrap = self.part_in(bar, &owner, name, "Box", NodeKind::Container, json!({"display": "flex", "flexDirection": "row", "alignItems": "center", "flexShrink": 0}), json!({}), "");
            self.add(slot, Some(wrap), layer, scope, false);
        }
        self.part_in(bar, &owner, "sendSpace", "Box", NodeKind::Container, json!({"width": "$control.buttonIcon", "height": "$control.buttonIcon", "flexShrink": 0}), json!({}), "");
    }

    /// The ids of the named fields a Form collects (not inside a nested Form).
    pub(crate) fn form_fields_of(&self, node: &UiNode) -> Vec<String> {
        fn walk(n: &UiNode, out: &mut Vec<String>, top: bool) {
            if !top && n.component == "Form" {
                return;
            }
            if super::FORM_FIELDS.contains(&n.component.as_str()) && n.props.contains_key("name") {
                out.push(n.id.clone());
            }
            for s in n.slots.iter().flat_map(|s| s.values()) {
                walk(s, out, false);
            }
            for c in &n.children {
                walk(c, out, false);
            }
        }
        let mut out = Vec::new();
        walk(node, &mut out, true);
        out
    }
}

/// A ChoiceTiles picture's width / height (`plan-card.json` `tiles.pictureAspect`).
pub const CHOICE_PICTURE_ASPECT: f64 = 1.6;

/// The values a ChoiceTiles `value` picks: one for `single`, the comma-joined
/// list for `multiple` (empty entries dropped).
pub fn choice_values(props: &serde_json::Map<String, Value>) -> Vec<String> {
    let raw = props.get("value").filter(|v| !v.is_null()).map(js).unwrap_or_default();
    if props.get("type").and_then(Value::as_str) == Some("multiple") {
        raw.split(',').map(str::trim).filter(|s| !s.is_empty()).map(str::to_string).collect()
    } else if raw.is_empty() {
        Vec::new()
    } else {
        vec![raw]
    }
}

/// A press on option `value`: `single` picks it; `multiple` toggles it in
/// the list, kept in OPTION order. The new comma-joined value.
pub fn choice_toggle(props: &serde_json::Map<String, Value>, value: &str) -> String {
    if props.get("type").and_then(Value::as_str) != Some("multiple") {
        return value.to_string();
    }
    let mut picked = choice_values(props);
    if let Some(i) = picked.iter().position(|v| v == value) {
        picked.remove(i);
    } else {
        picked.push(value.to_string());
    }
    let order: Vec<String> = props.get("options").and_then(Value::as_array).map(|a| a.iter().filter_map(|o| o.get("value")).map(js).collect()).unwrap_or_default();
    picked.sort_by_key(|v| order.iter().position(|o| o == v).unwrap_or(usize::MAX));
    picked.join(",")
}

#[cfg(test)]
mod tests {
    use super::dates::*;
    use super::*;

    #[test]
    fn numbers_round_like_to_fixed_and_intl() {
        // toFixed: the exact binary value, ties away from zero.
        assert_eq!(to_fixed(2.5, 0), "3");
        assert_eq!(to_fixed(-2.5, 0), "-3");
        assert_eq!(to_fixed(0.125, 2), "0.13");
        assert_eq!(to_fixed(1.005, 2), "1.00", "1.005 is 1.00499999…");
        assert_eq!(to_fixed(0.1 + 0.2, 1), "0.3");
        assert_eq!(to_fixed(9.95, 1), "9.9", "9.95 is 9.9499999…");
        assert_eq!(to_fixed(99.5, 0), "100");
        assert_eq!(to_fixed(-0.04, 1), "-0.0");
        assert_eq!(to_fixed(1234.5678, 3), "1234.568");
        // Intl: the shortest decimal, ties away from zero, grouped.
        assert_eq!(format_number_value(1.005, 2), "1.01");
        assert_eq!(format_number_value(2.5, 0), "3");
        assert_eq!(format_number_value(1234.55, 1), "1,234.6");
        assert_eq!(format_number_value(0.30000000000000004, 1), "0.3");
        assert_eq!(format_number_value(999_999.5, 0), "1,000,000");
        assert_eq!(format_number_value(-1234.5, 0), "-1,235");
        // decimalsOf(String(step)).
        assert_eq!(decimals_of(0.1), 1);
        assert_eq!(decimals_of(0.25), 2);
        assert_eq!(decimals_of(1.0), 0);
        assert_eq!(decimals_of(1e-7), 0, "String(1e-7) = \"1e-7\"");
        assert_eq!(decimals_of(1.5e-7), 4, "String(1.5e-7) = \"1.5e-7\"");
        assert_eq!(clamp_number_value(0.30000000000000004, None, None, 1), 0.3);
        assert_eq!(clamp_number_value(2.5, Some(0.0), Some(10.0), 0), 3.0);
        assert_eq!(clamp_number_value(42.0, Some(0.0), Some(10.0), 0), 10.0);
        let props = |v: serde_json::Value| v.as_object().cloned().unwrap();
        assert_eq!(number_step_precision(&props(json!({"step": 0.1}))), (0.1, 1));
        assert_eq!(number_step_precision(&props(json!({"step": 0}))), (1.0, 0), "step || 1");
        assert_eq!(number_step_precision(&props(json!({"step": 0.5, "precision": 3}))), (0.5, 3));
    }

    #[test]
    fn calendar_arithmetic() {
        assert_eq!(weekday(2026, 10, 7), 3, "a Wednesday");
        assert_eq!(weekday(2000, 1, 1), 6);
        assert_eq!(days_in_month(2024, 2), 29);
        assert_eq!(days_in_month(2100, 2), 28);
        assert_eq!(add_days(2026, 1, 1, -1), (2025, 12, 31));
        assert_eq!(add_days(2026, 2, 27, 3), (2026, 3, 2));
        assert_eq!(shift_month(2026, 12, 1), (2027, 1));
        assert_eq!(parse("2026-02-30"), None);
        assert_eq!(label("2026-10-07"), "Oct 7, 2026");
        assert_eq!(parse_time("09:30"), Some(570));
        assert_eq!(format_time(570), "09:30");
        assert_eq!(format_number_value(2.5, 2), "2.50");
        assert_eq!(format_bytes(48213.0), "47.1 kB");
        assert_eq!(format_bytes(2048.0), "2 kB");
        assert_eq!(format_bytes(500.0), "500 byte");
    }
}

/// #EXP-2161: an option's `section` ("" = none).
fn option_section(option: &Value) -> String {
    option.get("section").filter(|s| !s.is_null()).map(js).unwrap_or_default()
}

/// #EXP-2161 (web's Picker sections): the options without a `section`
/// first, unheaded, then one run per distinct section in first-seen order,
/// each keeping its options' order; with the option's index.
fn section_order(options: &[Value]) -> Vec<(usize, &Value)> {
    let mut plain = Vec::new();
    let mut runs: Vec<(String, Vec<(usize, &Value)>)> = Vec::new();
    for (i, option) in options.iter().enumerate() {
        let section = option_section(option);
        if section.is_empty() {
            plain.push((i, option));
        } else if let Some(run) = runs.iter_mut().find(|(s, _)| *s == section) {
            run.1.push((i, option));
        } else {
            runs.push((section, vec![(i, option)]));
        }
    }
    plain.extend(runs.into_iter().flat_map(|(_, run)| run));
    plain
}

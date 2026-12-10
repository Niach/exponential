//! #EXP-2625 (`fixtures/select-picker.json`, read its `$comment`): the Select
//! as THE shared picker: presets (radio rows over a multiple pick), the
//! search field past [`SELECT_SEARCH_AFTER`] options, the avatar column and
//! the phone sheet. The TS twin is `src/select-picker.ts`.

use std::collections::HashSet;

/// A Select's search field shows past this many options (or `searchable`).
pub const SELECT_SEARCH_AFTER: usize = 8;

/// The option fields the picker rules read.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PickerOption {
    pub value: String,
    pub label: Option<String>,
    /// The trigger's text once chosen (`selectedLabel`).
    pub selected_label: Option<String>,
    pub disabled: bool,
    /// `Some("")` = the key is there, empty (initials).
    pub image: Option<String>,
}

/// A preset row: `values` None = every enabled option.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SelectPreset {
    pub label: String,
    pub values: Option<Vec<String>>,
    pub disabled: bool,
}

/// A preset's set: its `values` that name an option, in option order.
pub fn preset_set(preset: &SelectPreset, options: &[PickerOption]) -> Vec<String> {
    match &preset.values {
        None => options.iter().filter(|o| !o.disabled).map(|o| o.value.clone()).collect(),
        Some(values) => {
            let wanted: HashSet<&str> = values.iter().map(String::as_str).collect();
            options.iter().filter(|o| wanted.contains(o.value.as_str())).map(|o| o.value.clone()).collect()
        }
    }
}

/// Each preset's (checked, disabled): checked = the chosen values (unknown
/// ones ignored) equal its non-empty set; only the first match reads checked.
pub fn preset_states(presets: &[SelectPreset], options: &[PickerOption], value: &[String]) -> Vec<(bool, bool)> {
    let known: HashSet<&str> = options.iter().map(|o| o.value.as_str()).collect();
    let chosen: HashSet<&str> = value.iter().map(String::as_str).filter(|v| known.contains(v)).collect();
    let mut taken = false;
    presets
        .iter()
        .map(|preset| {
            let set = preset_set(preset, options);
            let hit = !taken && !set.is_empty() && set.len() == chosen.len() && set.iter().all(|v| chosen.contains(v.as_str()));
            taken |= hit;
            (hit, preset.disabled)
        })
        .collect()
}

/// The value a press on `preset` sets; None = refused (disabled).
pub fn preset_press(preset: &SelectPreset, options: &[PickerOption]) -> Option<Vec<String>> {
    (!preset.disabled).then(|| preset_set(preset, options))
}

/// Whether the popup shows its search field.
pub fn shows_search(searchable: bool, count: usize) -> bool {
    searchable || count > SELECT_SEARCH_AFTER
}

/// One row's avatar: None = no avatar column; Some((src, initials)).
pub fn avatars(options: &[PickerOption]) -> Vec<Option<(Option<String>, String)>> {
    let column = options.iter().any(|o| o.image.is_some());
    options
        .iter()
        .map(|o| column.then(|| (o.image.clone().filter(|s| !s.is_empty()), crate::avatar::avatar_initials(o.label.as_deref().unwrap_or(&o.value)))))
        .collect()
}

/// The trigger's text when a preset reads checked: that preset's label.
pub fn checked_preset_label(props: &crate::types::Props, options: &[serde_json::Value], chosen: &[String]) -> Option<String> {
    let raw = props.get("presets").and_then(serde_json::Value::as_array)?;
    let presets: Vec<SelectPreset> = raw
        .iter()
        .filter(|p| p.is_object())
        .map(|p| SelectPreset {
            label: p.get("label").and_then(serde_json::Value::as_str).unwrap_or_default().to_string(),
            values: p.get("values").and_then(serde_json::Value::as_array).map(|v| v.iter().filter_map(serde_json::Value::as_str).map(str::to_string).collect()),
            disabled: p.get("disabled").and_then(serde_json::Value::as_bool).unwrap_or(false),
        })
        .collect();
    let options: Vec<PickerOption> = options
        .iter()
        .map(|o| PickerOption {
            value: o.get("value").and_then(serde_json::Value::as_str).unwrap_or_default().to_string(),
            label: None,
            selected_label: None,
            disabled: o.get("disabled").and_then(serde_json::Value::as_bool).unwrap_or(false),
            image: None,
        })
        .collect();
    preset_states(&presets, &options, chosen).into_iter().zip(presets).find(|((checked, _), _)| *checked).map(|(_, p)| p.label)
}

/// #EXP-2625 a multiple Select's trigger text: a checked preset's label,
/// else past one pick the `countLabel` template, else the one pick's label
/// (the joined labels without a `countLabel`); None = the placeholder.
pub fn trigger_text(presets: &[SelectPreset], options: &[PickerOption], value: &[String], count_label: Option<&str>) -> Option<String> {
    if let Some(i) = preset_states(presets, options, value).iter().position(|(checked, _)| *checked) {
        return Some(presets[i].label.clone());
    }
    let chosen: Vec<&PickerOption> = options.iter().filter(|o| value.contains(&o.value)).collect();
    match (chosen.len(), count_label) {
        (0, _) => None,
        (n, Some(template)) if n > 1 && !template.is_empty() => Some(template.replace("{count}", &n.to_string())),
        _ => Some(chosen.iter().map(|o| o.selected_label.clone().or_else(|| o.label.clone()).unwrap_or_else(|| o.value.clone())).collect::<Vec<_>>().join(", ")),
    }
}

/// #EXP-2628: does an option show for `query`? The trimmed query empty, or
/// its label, identifier or hint holding it (case-insensitive substring).
/// Every renderer's LOCAL filter.
pub fn option_matches(label: &str, identifier: &str, hint: &str, query: &str) -> bool {
    let needle = query.trim().to_lowercase();
    needle.is_empty() || [label, identifier, hint].iter().any(|field| field.to_lowercase().contains(&needle))
}

/// #EXP-2628: the create row's text: `createLabel` with every `{query}` =
/// the trimmed query, while that is not empty and no ENABLED option's
/// label equals it case-insensitively; None = no row.
pub fn create_row(create_label: Option<&str>, query: &str, options: &[PickerOption]) -> Option<String> {
    let q = query.trim();
    let template = create_label.filter(|t| !t.is_empty())?;
    if q.is_empty() {
        return None;
    }
    let lower = q.to_lowercase();
    if options.iter().any(|o| !o.disabled && o.label.as_deref().unwrap_or(&o.value).to_lowercase() == lower) {
        return None;
    }
    Some(template.replace("{query}", q))
}

/// #EXP-2668 (`readOnlyCases`): a `readOnly` Select's text (what its
/// trigger would read; nothing chosen = the placeholder) and its accessible
/// name (`<label>: <text>`, the text alone without a label).
pub fn read_only(multiple: bool, options: &[PickerOption], value: &[String], presets: &[SelectPreset], count_label: Option<&str>, placeholder: Option<&str>, label: Option<&str>) -> (String, String) {
    let shown = if multiple {
        trigger_text(presets, options, value, count_label)
    } else {
        value.first().and_then(|v| options.iter().find(|o| &o.value == v)).map(|o| o.selected_label.clone().or_else(|| o.label.clone()).unwrap_or_else(|| o.value.clone()))
    };
    let text = shown.unwrap_or_else(|| placeholder.unwrap_or_default().to_string());
    let name = match label.filter(|l| !l.is_empty()) {
        Some(l) => format!("{l}: {text}"),
        None => text.clone(),
    };
    (text, name)
}

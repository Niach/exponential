//! #EXP-2329 (phase 2 of #EXP-2323): THE DESIGN SYSTEM SCREENS ×4, the
//! desktop mirror of `packages/domain-contract/src/design-system-pages.ts`.
//! The spec is `packages/domain-contract/fixtures/design-system-pages.json`
//! (its `$comment`); the model (built-in themes, densities, icon styles,
//! the catalogue major, the platforms) is phase 1's
//! `fixtures/design-systems.json`. The tests below replay EVERY case of the
//! screens fixture (`listCases`, `versionCases`, `menuCases`, `tabCases`,
//! `stampCases`, `fieldCases`, `warningCountCases`, `extensionCases`).
//!
//! Pure: the copy, the list rows, the version Select, the `…` menu, the
//! editor's tab, the stamped eUI theme the THEMED RENDER paints with, and
//! the token editor's read/write of a document (`field_value`,
//! `set_field`: creates the objects on the way, a null deletes and prunes,
//! numbers clamp to the field).

use std::sync::LazyLock;

use serde::Deserialize;
use serde_json::{Map, Value};

const PAGES_JSON: &str = include_str!("../../../../../packages/domain-contract/fixtures/design-system-pages.json");
const MODEL_JSON: &str = include_str!("../../../../../packages/domain-contract/fixtures/design-systems.json");

/// The screens fixture, parsed once.
pub static PAGES: LazyLock<Value> = LazyLock::new(|| serde_json::from_str(PAGES_JSON).expect("design-system-pages.json parses"));
/// The model fixture (phase 1), parsed once.
pub static MODEL: LazyLock<Value> = LazyLock::new(|| serde_json::from_str(MODEL_JSON).expect("design-systems.json parses"));

/// The fixture string at `pointer` under `copy` (`/menu/publish`, …).
/// A missing key reads empty (the tests lock every pointer the UI uses).
pub fn copy(pointer: &str) -> &'static str {
    PAGES.pointer(&format!("/copy{pointer}")).and_then(Value::as_str).unwrap_or_default()
}

/// A screens fixture value at `pointer` (`/specimen`, `/panes/chat`, …).
pub fn pages(pointer: &str) -> &'static Value {
    static NULL: Value = Value::Null;
    PAGES.pointer(pointer).unwrap_or(&NULL)
}

/// The fixture's `testIds.<key>`.
pub fn test_id(key: &str) -> &'static str {
    PAGES.pointer(&format!("/testIds/{key}")).and_then(Value::as_str).unwrap_or_default()
}

fn str_list(value: &Value) -> Vec<String> {
    value.as_array().map(|items| items.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default()
}

/// `{key}` → `values[key]`; an unknown key stays as written (TS `fill`).
pub fn fill(template: &str, values: &[(&str, String)]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        match after.find('}') {
            Some(close) if after[..close].chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && !after[..close].is_empty() => {
                let key = &after[..close];
                match values.iter().find(|(name, _)| *name == key) {
                    Some((_, value)) => out.push_str(value),
                    None => {
                        out.push('{');
                        out.push_str(key);
                        out.push('}');
                    }
                }
                rest = &after[close + 1..];
            }
            _ => {
                out.push('{');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// A JS-style number as text (`3`, `1.25`).
fn num(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e15 {
        format!("{}", n as i64)
    } else {
        format!("{n}")
    }
}

// ── The model's lists ────────────────────────────────────────────────────

/// design-systems.json `builtinThemes`.
pub fn builtin_themes() -> Vec<String> {
    str_list(&MODEL["builtinThemes"])
}
/// design-systems.json `densities`.
pub fn densities() -> Vec<String> {
    str_list(&MODEL["densities"])
}
/// design-systems.json `iconStyles`.
pub fn icon_styles() -> Vec<String> {
    str_list(&MODEL["iconStyles"])
}
/// design-systems.json `catalogMajor`.
pub fn catalog_major() -> i64 {
    MODEL["catalogMajor"].as_i64().unwrap_or(1)
}
/// design-systems.json `platforms`.
pub fn platforms() -> Vec<String> {
    str_list(&MODEL["platforms"])
}
/// design-systems.json `errors.<key>`.
pub fn model_error(key: &str) -> &'static str {
    MODEL.pointer(&format!("/errors/{key}")).and_then(Value::as_str).unwrap_or_default()
}
/// design-systems.json `emptyDocument`.
pub fn empty_document() -> Value {
    MODEL["emptyDocument"].clone()
}

// ── Modes ────────────────────────────────────────────────────────────────

/// A colour mode (`modes`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mode {
    Light,
    Dark,
}

impl Mode {
    pub fn id(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    pub fn parse(id: &str) -> Option<Self> {
        match id {
            "light" => Some(Self::Light),
            "dark" => Some(Self::Dark),
            _ => None,
        }
    }

    /// `copy.modes.<id>`.
    pub fn label(self) -> &'static str {
        copy(&format!("/modes/{}", self.id()))
    }
}

/// The fixture's `modes`, in order.
pub fn modes() -> Vec<Mode> {
    str_list(&PAGES["modes"]).iter().filter_map(|id| Mode::parse(id)).collect()
}

/// `defaultMode`.
pub fn default_mode() -> Mode {
    PAGES["defaultMode"].as_str().and_then(Mode::parse).unwrap_or(Mode::Dark)
}

// ── The list ─────────────────────────────────────────────────────────────

/// One system as THE LIST reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListInput {
    pub id: String,
    pub name: String,
    pub description: String,
    pub published_version: i64,
    pub has_draft: bool,
}

/// One row of THE LIST.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListRow {
    pub id: String,
    pub title: String,
    pub caption: Option<String>,
    pub pill: Option<String>,
    pub meta: String,
}

/// The meta label: `Draft` (never published), `v{n}`, `v{n} · Draft`.
pub fn version_label(published_version: i64, has_draft: bool) -> String {
    if published_version <= 0 {
        return copy("/draft").to_string();
    }
    let template = if has_draft { copy("/versionWithDraft") } else { copy("/version") };
    fill(template, &[("n", published_version.to_string())])
}

/// THE LIST's rows (`listCases`): by name (case-insensitive, then id).
pub fn list_rows(systems: &[ListInput], team_default_id: Option<&str>) -> Vec<ListRow> {
    let mut sorted: Vec<&ListInput> = systems.iter().collect();
    sorted.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then_with(|| a.id.cmp(&b.id)));
    sorted
        .into_iter()
        .map(|system| ListRow {
            id: system.id.clone(),
            title: system.name.clone(),
            caption: (!system.description.trim().is_empty()).then(|| system.description.clone()),
            pill: (Some(system.id.as_str()) == team_default_id).then(|| copy("/defaultPill").to_string()),
            meta: version_label(system.published_version, system.has_draft),
        })
        .collect()
}

// ── The specimen page ────────────────────────────────────────────────────

/// A version pick: the draft or a published number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum VersionPick {
    Draft,
    Number(i64),
}

impl VersionPick {
    /// The Select's value (`draft`, `3`).
    pub fn value(self) -> String {
        match self {
            Self::Draft => "draft".to_string(),
            Self::Number(n) => n.to_string(),
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "draft" => Some(Self::Draft),
            other => other.parse::<i64>().ok().filter(|n| *n >= 1).map(Self::Number),
        }
    }

    /// The wire value of `designSystems.get {version}`.
    pub fn wire(self) -> Value {
        match self {
            Self::Draft => Value::String("draft".to_string()),
            Self::Number(n) => Value::from(n),
        }
    }
}

/// One option of the version Select.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VersionOption {
    pub value: VersionPick,
    pub label: String,
}

/// The version Select (`versionCases`): Draft first, then newest first.
pub fn version_options(published_version: i64, has_draft: bool) -> Vec<VersionOption> {
    let mut out = Vec::new();
    if has_draft {
        out.push(VersionOption { value: VersionPick::Draft, label: copy("/draft").to_string() });
    }
    let mut n = published_version;
    while n >= 1 {
        out.push(VersionOption { value: VersionPick::Number(n), label: fill(copy("/version"), &[("n", n.to_string())]) });
        n -= 1;
    }
    out
}

/// One entry of the `…` menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuItem {
    Publish,
    SetDefault,
    ClearDefault,
    Separator,
    Delete,
}

impl MenuItem {
    pub fn id(self) -> &'static str {
        match self {
            Self::Publish => "publish",
            Self::SetDefault => "setDefault",
            Self::ClearDefault => "clearDefault",
            Self::Separator => "separator",
            Self::Delete => "delete",
        }
    }

    pub fn parse(id: &str) -> Option<Self> {
        match id {
            "publish" => Some(Self::Publish),
            "setDefault" => Some(Self::SetDefault),
            "clearDefault" => Some(Self::ClearDefault),
            "separator" => Some(Self::Separator),
            "delete" => Some(Self::Delete),
            _ => None,
        }
    }

    /// `copy.menu.<id>` (none for the separator).
    pub fn label(self) -> &'static str {
        copy(&format!("/menu/{}", self.id()))
    }

    /// `menuIcons.<id>`.
    pub fn icon(self) -> &'static str {
        PAGES.pointer(&format!("/menuIcons/{}", self.id())).and_then(Value::as_str).unwrap_or_default()
    }
}

/// The `…` menu (`menuCases`); the editor's has no publish (its header has).
pub fn detail_menu(has_draft: bool, is_default: bool, editor: bool) -> Vec<MenuItem> {
    let mut out = Vec::new();
    if has_draft && !editor {
        out.push(MenuItem::Publish);
    }
    out.push(if is_default { MenuItem::ClearDefault } else { MenuItem::SetDefault });
    out.push(MenuItem::Separator);
    out.push(MenuItem::Delete);
    out
}

/// A source's warning count (`warningCountCases`); none at 0.
pub fn warning_count(n: i64) -> Option<String> {
    if n <= 0 {
        return None;
    }
    Some(if n == 1 { copy("/warnings/one").to_string() } else { fill(copy("/warnings/other"), &[("n", n.to_string())]) })
}

/// An extension's one warning line (`extensionCases`), or none.
pub fn extension_warning(requires: &str, platforms_listed: Option<&[String]>) -> Option<String> {
    let major = requires
        .strip_prefix('^')
        .map(|rest| rest.chars().take_while(char::is_ascii_digit).collect::<String>())
        .filter(|digits| !digits.is_empty())
        .and_then(|digits| digits.parse::<i64>().ok());
    if major != Some(catalog_major()) {
        return Some(fill(copy("/extensionIncompatible"), &[("requires", requires.to_string()), ("major", catalog_major().to_string())]));
    }
    if let Some(listed) = platforms_listed {
        let missing: Vec<String> = platforms().into_iter().filter(|platform| !listed.contains(platform)).collect();
        if !missing.is_empty() {
            return Some(fill(copy("/extensionPlatforms"), &[("platforms", missing.join(", "))]));
        }
    }
    None
}

/// `copy.sourceKinds[kind]` (the kind itself when unknown).
pub fn source_kind_label(kind: &str) -> String {
    PAGES.pointer(&format!("/copy/sourceKinds/{kind}")).and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| kind.to_string())
}

// ── The editor ───────────────────────────────────────────────────────────

/// An editor tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EditorTab {
    Chat,
    Preview,
    Tokens,
    Details,
}

impl EditorTab {
    pub fn id(self) -> &'static str {
        match self {
            Self::Chat => "chat",
            Self::Preview => "preview",
            Self::Tokens => "tokens",
            Self::Details => "details",
        }
    }

    pub fn parse(id: &str) -> Option<Self> {
        match id {
            "chat" => Some(Self::Chat),
            "preview" => Some(Self::Preview),
            "tokens" => Some(Self::Tokens),
            "details" => Some(Self::Details),
            _ => None,
        }
    }

    /// `copy.tabs.<id>`.
    pub fn label(self) -> &'static str {
        copy(&format!("/tabs/{}", self.id()))
    }
}

/// The tabs of an editor of this width (`tabs.wide` / `tabs.phone`).
pub fn editor_tabs(phone: bool) -> Vec<EditorTab> {
    str_list(&PAGES["tabs"][if phone { "phone" } else { "wide" }]).iter().filter_map(|id| EditorTab::parse(id)).collect()
}

/// The tab an editor opens (`tabCases`): a requested tab of this width,
/// else the default.
pub fn editor_tab(phone: bool, requested: Option<&str>) -> EditorTab {
    let tabs = editor_tabs(phone);
    if let Some(tab) = requested.and_then(EditorTab::parse).filter(|tab| tabs.contains(tab)) {
        return tab;
    }
    let default = PAGES["tabs"][if phone { "phoneDefault" } else { "default" }].as_str().and_then(EditorTab::parse);
    default.unwrap_or(if phone { EditorTab::Chat } else { EditorTab::Preview })
}

/// The editor chat's title (`editorTitle`, `{name}`; blank = untitled).
pub fn editor_title(name: &str) -> String {
    let name = if name.is_empty() { copy("/untitled") } else { name };
    fill(PAGES["editorTitle"].as_str().unwrap_or_default(), &[("name", name.to_string())])
}

/// The editor chat's brief section (`brief`, `{name}`, `{id}`).
pub fn editor_brief(id: &str, name: &str) -> String {
    let name = if name.is_empty() { copy("/untitled") } else { name };
    fill(PAGES["brief"].as_str().unwrap_or_default(), &[("id", id.to_string()), ("name", name.to_string())])
}

// ── The themed render ────────────────────────────────────────────────────

/// The eUI theme file a renderer paints a version with (`stampCases`):
/// `$schema` = `themeSchema`, id `ds-<first 8 of the id, lowercase>-draft|v<n>`,
/// name (`copy.untitled` when blank), then every key of `document.theme`.
pub fn stamp_theme(document: &Value, system_id: &str, name: &str, version: VersionPick) -> Value {
    let short: String = system_id.chars().take(8).collect::<String>().to_lowercase();
    let suffix = match version {
        VersionPick::Draft => "draft".to_string(),
        VersionPick::Number(n) => format!("v{n}"),
    };
    let mut out = Map::new();
    out.insert("$schema".into(), PAGES["themeSchema"].clone());
    out.insert("id".into(), Value::String(format!("ds-{short}-{suffix}")));
    out.insert("name".into(), Value::String(if name.is_empty() { copy("/untitled").to_string() } else { name.to_string() }));
    if let Some(theme) = document.get("theme").and_then(Value::as_object) {
        for (key, value) in theme {
            out.insert(key.clone(), value.clone());
        }
    }
    // FONTS: every named family gets an entry (eUI refuses one without).
    let mut fonts = document.pointer("/theme/fonts").and_then(Value::as_object).cloned().unwrap_or_default();
    if let Some(families) = document.pointer("/theme/tokens/type/family").and_then(Value::as_object) {
        for (slot, family) in families {
            let Some(family) = family.as_str() else { continue };
            if fonts.contains_key(family) {
                continue;
            }
            let spec = PAGES["fontSpecs"].get(family).cloned().unwrap_or_else(|| {
                let fallback = PAGES["fontFallbacks"][if slot == "mono" { "mono" } else { "sans" }].clone();
                serde_json::json!({"fallback": fallback, "source": "system"})
            });
            fonts.insert(family.to_string(), spec);
        }
    }
    if !fonts.is_empty() {
        out.insert("fonts".into(), Value::Object(fonts));
    }
    Value::Object(out)
}

/// A typed colour (`hexCases`): `#rgb` / `#rrggbb`, any case, trimmed →
/// lowercase `#rrggbb`; anything else → `None` (not applied).
pub fn normalize_hex(input: &str) -> Option<String> {
    let hex = input.trim().strip_prefix('#')?.to_ascii_lowercase();
    if !(hex.len() == 3 || hex.len() == 6) || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    Some(if hex.len() == 3 { format!("#{}", hex.chars().flat_map(|c| [c, c]).collect::<String>()) } else { format!("#{hex}") })
}

/// The document's surface density (`density`, default `default`).
pub fn document_density(document: &Value) -> String {
    document.get("density").and_then(Value::as_str).filter(|density| !density.is_empty()).unwrap_or("default").to_string()
}

// ── The token editor ─────────────────────────────────────────────────────

/// A token field's control.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FieldKind {
    Select,
    Color,
    Number,
}

/// One field of the token editor (`tokenGroups[].fields[]`).
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct TokenField {
    pub path: String,
    pub label: String,
    pub kind: FieldKind,
    #[serde(default)]
    pub options: Option<String>,
    #[serde(default)]
    pub min: Option<f64>,
    #[serde(default)]
    pub max: Option<f64>,
    #[serde(default)]
    pub step: Option<f64>,
    #[serde(default)]
    pub unit: Option<String>,
    #[serde(default)]
    pub resettable: Option<bool>,
}

impl TokenField {
    /// A row's Reset shows only while resettable (default yes).
    pub fn resettable(&self) -> bool {
        self.resettable.unwrap_or(true)
    }
}

/// One group of the token editor.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TokenGroup {
    pub id: String,
    #[serde(default)]
    pub mode_switch: bool,
    pub fields: Vec<TokenField>,
}

impl TokenGroup {
    /// `copy.tokenGroups.<id>`.
    pub fn title(&self) -> &'static str {
        copy(&format!("/tokenGroups/{}", self.id))
    }
}

/// The fixture's `tokenGroups`, in order.
pub static TOKEN_GROUPS: LazyLock<Vec<TokenGroup>> =
    LazyLock::new(|| serde_json::from_value(PAGES["tokenGroups"].clone()).expect("tokenGroups parse"));

/// A field's options (`$builtinThemes`, … → the fixture list).
pub fn field_options(field: &TokenField) -> Vec<String> {
    match field.options.as_deref() {
        Some("$builtinThemes") => builtin_themes(),
        Some("$densities") => densities(),
        Some("$iconStyles") => icon_styles(),
        Some("$fontFamilies") => str_list(&PAGES["fontFamilies"]),
        Some("$monoFamilies") => str_list(&PAGES["monoFamilies"]),
        _ => Vec::new(),
    }
}

fn segments(path: &str, mode: Mode) -> Vec<String> {
    path.replace("{mode}", mode.id()).split('.').map(str::to_string).collect()
}

/// The document's value at a field path (`{mode}` substituted), or none.
pub fn field_value(document: &Value, path: &str, mode: Mode) -> Option<Value> {
    let mut at = document;
    for key in segments(path, mode) {
        at = at.as_object()?.get(&key)?;
    }
    (!at.is_null()).then(|| at.clone())
}

/// The token field of a path (for its clamp), if any.
pub fn token_field(path: &str) -> Option<&'static TokenField> {
    TOKEN_GROUPS.iter().flat_map(|group| group.fields.iter()).find(|field| field.path == path)
}

/// A JSON number, an integral one as an integer (JS has one number type).
fn json_number(n: f64) -> Value {
    if n.fract() == 0.0 && n.abs() < 9.0e15 {
        Value::from(n as i64)
    } else {
        serde_json::Number::from_f64(n).map(Value::Number).unwrap_or(Value::Null)
    }
}

/// An edit (`fieldCases`): a copy with the value set (numbers clamped to
/// the field), or deleted when none/null, pruning the objects left empty.
pub fn set_field(document: &Value, path: &str, mode: Mode, value: Option<Value>) -> Value {
    let mut next = value.filter(|value| !value.is_null());
    if let (Some(Value::Number(number)), Some(field)) = (&next, token_field(path)) {
        if let Some(mut n) = number.as_f64() {
            if let Some(min) = field.min {
                n = n.max(min);
            }
            if let Some(max) = field.max {
                n = n.min(max);
            }
            next = Some(json_number(n));
        }
    }
    let mut copy = document.clone();
    let keys = segments(path, mode);
    fn walk(obj: &mut Map<String, Value>, keys: &[String], next: &Option<Value>) {
        let key = &keys[0];
        if keys.len() == 1 {
            match next {
                Some(value) => {
                    obj.insert(key.clone(), value.clone());
                }
                None => {
                    obj.remove(key);
                }
            }
            return;
        }
        if !obj.get(key).is_some_and(Value::is_object) {
            if next.is_none() {
                return;
            }
            obj.insert(key.clone(), Value::Object(Map::new()));
        }
        let child = obj.get_mut(key).and_then(Value::as_object_mut).expect("an object");
        walk(child, &keys[1..], next);
        if child.is_empty() {
            obj.remove(key);
        }
    }
    if let Some(obj) = copy.as_object_mut() {
        walk(obj, &keys, &next);
    }
    copy
}

/// A number field's display (`num`), for the value labels.
pub fn number_text(n: f64) -> String {
    num(n)
}

// ── Imports ──────────────────────────────────────────────────────────────

/// An import kind (`imports.kinds`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ImportKind {
    Css,
    Tailwind,
    App,
    Package,
    Screenshot,
}

impl ImportKind {
    pub fn id(self) -> &'static str {
        match self {
            Self::Css => "css",
            Self::Tailwind => "tailwind",
            Self::App => "app",
            Self::Package => "package",
            Self::Screenshot => "screenshot",
        }
    }

    pub fn parse(id: &str) -> Option<Self> {
        match id {
            "css" => Some(Self::Css),
            "tailwind" => Some(Self::Tailwind),
            "app" => Some(Self::App),
            "package" => Some(Self::Package),
            "screenshot" => Some(Self::Screenshot),
            _ => None,
        }
    }

    /// `copy.importTitles.<id>`.
    pub fn title(self) -> &'static str {
        copy(&format!("/importTitles/{}", self.id()))
    }

    /// Whether the sheet asks for pasted text (css, tailwind, package).
    pub fn pastes(self) -> bool {
        matches!(self, Self::Css | Self::Tailwind | Self::Package)
    }

    /// Whether the sheet asks for a name (css, tailwind).
    pub fn named(self) -> bool {
        matches!(self, Self::Css | Self::Tailwind)
    }
}

/// THE New menu's ids in order (`newMenu`).
pub fn new_menu() -> Vec<String> {
    str_list(&PAGES["newMenu"])
}

/// `copy.newMenu.<id>` and `newMenuIcons.<id>`.
pub fn new_menu_entry(id: &str) -> (&'static str, &'static str) {
    (copy(&format!("/newMenu/{id}")), PAGES.pointer(&format!("/newMenuIcons/{id}")).and_then(Value::as_str).unwrap_or_default())
}

/// The import toast (`{n}` warnings, `importedToastClean` at 0).
pub fn imported_toast(warnings: i64) -> String {
    if warnings <= 0 {
        copy("/importedToastClean").to_string()
    } else {
        fill(copy("/importedToast"), &[("n", warnings.to_string())])
    }
}

/// `copy.publishedToast` with the new number.
pub fn published_toast(number: i64) -> String {
    fill(copy("/publishedToast"), &[("n", number.to_string())])
}

/// `copy.deleteTitle` with the name.
pub fn delete_title(name: &str) -> String {
    let name = if name.is_empty() { copy("/untitled") } else { name };
    fill(copy("/deleteTitle"), &[("name", name.to_string())])
}

/// The Delete confirm as THE Prompt: Cancel + a destructive Delete.
pub fn delete_confirm(name: &str) -> crate::prompts::Prompt {
    use crate::prompts::{Action, Role};
    static ACTIONS: LazyLock<[Action; 2]> = LazyLock::new(|| {
        [
            Action { id: "cancel", label: "Cancel", role: Role::Cancel },
            Action { id: "delete", label: copy("/deleteConfirm"), role: Role::Destructive },
        ]
    });
    crate::prompts::Prompt {
        id: "delete-design-system",
        title: delete_title(name),
        body: Some(copy("/deleteBody").to_string()),
        actions: &ACTIONS[..],
        focus: "cancel",
    }
}

/// `imports.screenshotPrompt`.
pub fn screenshot_prompt() -> &'static str {
    PAGES.pointer("/imports/screenshotPrompt").and_then(Value::as_str).unwrap_or_default()
}

/// The specimen's component surface (`specimen.components`).
pub fn specimen_components() -> &'static Value {
    pages("/specimen/components")
}

/// One specimen screen: id, title, surface.
pub struct SpecimenScreen {
    pub id: &'static str,
    pub title: &'static str,
    pub surface: &'static Value,
}

/// `specimen.screens`, in order.
pub fn specimen_screens() -> Vec<SpecimenScreen> {
    pages("/specimen/screens")
        .as_array()
        .map(|screens| {
            screens
                .iter()
                .map(|screen| SpecimenScreen {
                    id: screen["id"].as_str().unwrap_or_default(),
                    title: screen["title"].as_str().unwrap_or_default(),
                    surface: &screen["surface"],
                })
                .collect()
        })
        .unwrap_or_default()
}

/// `specimen.screenHeight`.
pub fn specimen_screen_height() -> f32 {
    pages("/specimen/screenHeight").as_f64().unwrap_or(420.) as f32
}

/// The document's sources (`sources[]`): kind, ref, linked, warnings.
#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    pub kind: String,
    pub reference: String,
    pub linked: bool,
    /// `(path, message)`.
    pub warnings: Vec<(String, String)>,
}

/// The document's sources (a non-array reads as none).
pub fn sources(document: &Value) -> Vec<Source> {
    document
        .get("sources")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .map(|source| Source {
                    kind: source["kind"].as_str().unwrap_or_default().to_string(),
                    reference: source["ref"].as_str().unwrap_or_default().to_string(),
                    linked: source["linked"].as_bool().unwrap_or(false),
                    warnings: source["warnings"]
                        .as_array()
                        .map(|warnings| {
                            warnings
                                .iter()
                                .map(|w| (w["path"].as_str().unwrap_or_default().to_string(), w["message"].as_str().unwrap_or_default().to_string()))
                                .collect()
                        })
                        .unwrap_or_default(),
                })
                .collect()
        })
        .unwrap_or_default()
}

/// One extension row: title `name@version`, subtitle its components,
/// meta `requires`, its warning line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtensionRow {
    pub title: String,
    pub subtitle: String,
    pub meta: String,
    pub warning: Option<String>,
}

/// The document's extensions as rows.
pub fn extension_rows(document: &Value) -> Vec<ExtensionRow> {
    document
        .get("extensions")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .map(|extension| {
                    let requires = extension["requires"].as_str().unwrap_or_default();
                    let listed = extension.get("platforms").and_then(Value::as_array).map(|p| str_list(&Value::Array(p.clone())));
                    ExtensionRow {
                        title: format!("{}@{}", extension["name"].as_str().unwrap_or_default(), extension["version"].as_str().unwrap_or_default()),
                        subtitle: str_list(&extension["components"]).join(", "),
                        meta: requires.to_string(),
                        warning: extension_warning(requires, listed.as_deref()),
                    }
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Unlink a LINKED source: the document without it (by `ref`).
pub fn without_source(document: &Value, reference: &str) -> Value {
    let mut copy = document.clone();
    if let Some(items) = copy.get_mut("sources").and_then(Value::as_array_mut) {
        items.retain(|source| source["ref"].as_str() != Some(reference));
    }
    copy
}

// ---------------------------------------------------------------------------
// #EXP-2772: the composer's Design pick of a new session (`composerPick`)
// ---------------------------------------------------------------------------

/// A repository's design system override (design-systems.json defaults).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RepositoryOverride {
    Inherit,
    None,
    Pinned { design_system_id: String, version: i64 },
}

/// One team system as the pick reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PickSystem {
    pub id: String,
    pub name: String,
    pub published_version: i64,
}

/// One Design row option (`value` = a system id or [`pick_none_value`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PickOption {
    pub value: String,
    pub label: String,
}

/// The + menu's Design row (`composerPick`): visible, its options, the
/// default, the shown value and what a start sends (`None` = left out).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComposerPick {
    pub visible: bool,
    pub options: Vec<PickOption>,
    pub default: String,
    pub value: String,
    pub label: String,
    pub send: Option<String>,
}

/// `composerPick.noneValue` (`none`).
pub fn pick_none_value() -> &'static str {
    MODEL.pointer("/composerPick/noneValue").and_then(Value::as_str).unwrap_or("none")
}

/// `composerPick.copy.<key>` (`title`, `none`).
pub fn pick_copy(key: &str) -> &'static str {
    MODEL.pointer(&format!("/composerPick/copy/{key}")).and_then(Value::as_str).unwrap_or_default()
}

/// The resolved default (TS `resolveDesignSystem`): the repository's
/// override, else the team default while published; `None` = none.
fn resolved_default(systems: &[PickSystem], team_default: Option<&str>, repository: Option<&RepositoryOverride>) -> Option<String> {
    let published = |id: &str| systems.iter().find(|system| system.id == id).map(|system| system.published_version);
    match repository {
        Some(RepositoryOverride::None) => return None,
        Some(RepositoryOverride::Pinned { design_system_id, version }) => {
            let latest = published(design_system_id)?;
            return (*version >= 1 && *version <= latest).then(|| design_system_id.clone());
        }
        _ => {}
    }
    let team_default = team_default.filter(|id| !id.is_empty())?;
    (published(team_default)? >= 1).then(|| team_default.to_string())
}

/// `pickCases` (TS `composerPick`): the team's PUBLISHED systems by name
/// then `None`; the default per the `pickup` precedence; a pick no longer
/// offered falls back to it; only a pick off the default is sent.
pub fn composer_pick(
    systems: &[PickSystem],
    team_default: Option<&str>,
    repository: Option<&RepositoryOverride>,
    picked: Option<&str>,
) -> ComposerPick {
    let none = pick_none_value();
    let mut published: Vec<&PickSystem> = systems.iter().filter(|system| system.published_version >= 1).collect();
    published.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then_with(|| a.id.cmp(&b.id)));
    let mut options: Vec<PickOption> =
        published.iter().map(|system| PickOption { value: system.id.clone(), label: system.name.clone() }).collect();
    options.push(PickOption { value: none.to_string(), label: pick_copy("none").to_string() });
    let offered = |value: &str| options.iter().any(|option| option.value == value);
    let fallback = resolved_default(systems, team_default, repository).unwrap_or_else(|| none.to_string());
    let default = if offered(&fallback) { fallback } else { none.to_string() };
    let value = picked.filter(|picked| offered(picked)).map(str::to_string).unwrap_or_else(|| default.clone());
    let label = options.iter().find(|option| option.value == value).map(|option| option.label.clone()).unwrap_or_default();
    let send = (value != default).then(|| value.clone());
    ComposerPick { visible: !published.is_empty(), options, default, value, label, send }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn cases(key: &str) -> &'static Vec<Value> {
        PAGES[key].as_array().unwrap_or_else(|| panic!("{key} cases"))
    }

    #[test]
    fn list_cases() {
        for case in cases("listCases") {
            let systems: Vec<ListInput> = case["systems"]
                .as_array()
                .unwrap()
                .iter()
                .map(|s| ListInput {
                    id: s["id"].as_str().unwrap().into(),
                    name: s["name"].as_str().unwrap().into(),
                    description: s["description"].as_str().unwrap().into(),
                    published_version: s["publishedVersion"].as_i64().unwrap(),
                    has_draft: s["hasDraft"].as_bool().unwrap(),
                })
                .collect();
            let rows = list_rows(&systems, case["teamDefaultId"].as_str());
            let got: Vec<Value> = rows
                .iter()
                .map(|r| json!({"id": r.id, "title": r.title, "caption": r.caption, "pill": r.pill, "meta": r.meta}))
                .collect();
            assert_eq!(Value::Array(got), case["expected"], "{}", case["name"]);
        }
    }

    #[test]
    fn version_cases() {
        for case in cases("versionCases") {
            let got: Vec<Value> = version_options(case["publishedVersion"].as_i64().unwrap(), case["hasDraft"].as_bool().unwrap())
                .iter()
                .map(|o| {
                    let value = match o.value {
                        VersionPick::Draft => json!("draft"),
                        VersionPick::Number(n) => json!(n),
                    };
                    json!({"value": value, "label": o.label})
                })
                .collect();
            assert_eq!(Value::Array(got), case["expected"], "{}", case["name"]);
        }
    }

    #[test]
    fn menu_cases() {
        for case in cases("menuCases") {
            let got: Vec<&str> = detail_menu(case["hasDraft"].as_bool().unwrap(), case["isDefault"].as_bool().unwrap(), case["editor"].as_bool().unwrap())
                .into_iter()
                .map(MenuItem::id)
                .collect();
            assert_eq!(json!(got), case["expected"], "{}", case["name"]);
        }
    }

    #[test]
    fn tab_cases() {
        for case in cases("tabCases") {
            let got = editor_tab(case["phone"].as_bool().unwrap(), case["requested"].as_str());
            assert_eq!(got.id(), case["expected"].as_str().unwrap(), "{}", case["name"]);
        }
    }

    #[test]
    fn stamp_cases() {
        for case in cases("stampCases") {
            let version = match &case["version"] {
                Value::String(s) if s == "draft" => VersionPick::Draft,
                other => VersionPick::Number(other.as_i64().unwrap()),
            };
            let got = stamp_theme(&case["document"], case["systemId"].as_str().unwrap(), case["systemName"].as_str().unwrap(), version);
            assert_eq!(got, case["expected"], "{}", case["name"]);
            // The key order is the reference's: $schema, id, name, then the theme's.
            let keys: Vec<&String> = got.as_object().unwrap().keys().collect();
            let want: Vec<&String> = case["expected"].as_object().unwrap().keys().collect();
            assert_eq!(keys, want, "{}", case["name"]);
        }
    }

    #[test]
    fn hex_cases() {
        for case in cases("hexCases") {
            let got = normalize_hex(case["input"].as_str().unwrap());
            assert_eq!(got.map(Value::String).unwrap_or(Value::Null), case["expected"], "{}", case["input"]);
        }
    }

    #[test]
    fn field_cases() {
        for case in cases("fieldCases") {
            let mode = Mode::parse(case["mode"].as_str().unwrap()).unwrap();
            let path = case["path"].as_str().unwrap();
            let value = Some(case["value"].clone()).filter(|v| !v.is_null());
            let got = set_field(&case["document"], path, mode, value);
            assert_eq!(got, case["expected"], "{}", case["name"]);
            assert_eq!(field_value(&got, path, mode).unwrap_or(Value::Null), case["expectedValue"], "{}", case["name"]);
        }
    }

    #[test]
    fn warning_count_cases() {
        for case in cases("warningCountCases") {
            assert_eq!(json!(warning_count(case["n"].as_i64().unwrap())), case["expected"]);
        }
    }

    #[test]
    fn extension_cases() {
        for case in cases("extensionCases") {
            let extension = &case["extension"];
            let listed = extension.get("platforms").map(str_list);
            let got = extension_warning(extension["requires"].as_str().unwrap(), listed.as_deref());
            assert_eq!(json!(got), case["expected"], "{}", case["name"]);
        }
    }

    #[test]
    fn the_copy_the_screens_read_is_there() {
        for pointer in [
            "/title", "/new", "/untitled", "/empty", "/defaultPill", "/draft", "/edit", "/save", "/savedToast", "/publish",
            "/publishedToast", "/deleteBody", "/deleteConfirm", "/sections/components", "/sections/screens", "/sections/sources",
            "/sections/extensions", "/details/name", "/details/description", "/details/guidance", "/reset", "/unlink", "/linked",
            "/chatEmpty", "/noDevice", "/importPaste", "/importName", "/importApp", "/importSubmit",
        ] {
            assert!(!copy(pointer).is_empty(), "copy{pointer}");
        }
        for item in [MenuItem::Publish, MenuItem::SetDefault, MenuItem::ClearDefault, MenuItem::Delete] {
            assert!(!item.label().is_empty() && !item.icon().is_empty(), "{item:?}");
        }
        for tab in [EditorTab::Chat, EditorTab::Preview, EditorTab::Tokens, EditorTab::Details] {
            assert!(!tab.label().is_empty());
        }
        assert_eq!(new_menu()[..2], ["new", "separator"]);
        for id in new_menu().into_iter().filter(|id| id != "separator") {
            let (label, icon) = new_menu_entry(&id);
            assert!(!label.is_empty() && !icon.is_empty(), "{id}");
            if id != "new" {
                let kind = ImportKind::parse(&id).expect("an import kind");
                assert!(!kind.title().is_empty());
            }
        }
        for group in TOKEN_GROUPS.iter() {
            assert!(!group.title().is_empty(), "{}", group.id);
            for field in &group.fields {
                if field.kind == FieldKind::Select {
                    assert!(!field_options(field).is_empty(), "{}", field.path);
                }
            }
        }
        assert_eq!(modes(), vec![Mode::Light, Mode::Dark]);
        assert_eq!(default_mode(), Mode::Dark);
        assert_eq!(editor_tabs(false), vec![EditorTab::Preview, EditorTab::Tokens, EditorTab::Details]);
        assert_eq!(specimen_screens().len(), 2);
        assert_eq!(editor_title("Brand"), "Brand design system");
        assert_eq!(editor_title(""), "Untitled design system design system");
        assert!(editor_brief("x-1", "Brand").contains("id x-1"));
        assert_eq!(published_toast(3), "Published v3");
        assert_eq!(imported_toast(0), "Imported");
        assert_eq!(imported_toast(2), "Imported with 2 warnings to review");
        assert_eq!(delete_title("Brand"), "Delete Brand?");
        assert_eq!(source_kind_label("app-express-package"), "App Express package");
    }

    #[test]
    fn sources_extensions_and_unlink() {
        let document = json!({
            "format": 1,
            "theme": {"extends": "exponential"},
            "sources": [{"kind": "css", "ref": "a.css", "linked": true, "warnings": [{"path": "--x", "message": "m"}]}, {"kind": "manual", "ref": "manual", "linked": false, "warnings": []}],
            "extensions": [{"name": "paper", "version": "1.2.0", "requires": "^1.2", "platforms": ["web", "desktop"], "components": ["A", "B"]}],
        });
        let got = sources(&document);
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].warnings, vec![("--x".to_string(), "m".to_string())]);
        let rows = extension_rows(&document);
        assert_eq!(rows[0].title, "paper@1.2.0");
        assert_eq!(rows[0].subtitle, "A, B");
        assert_eq!(rows[0].warning.as_deref(), Some("Not on ios, android"));
        assert_eq!(sources(&without_source(&document, "a.css")).len(), 1);
        assert_eq!(document_density(&document), "default");
        assert_eq!(VersionPick::parse("3"), Some(VersionPick::Number(3)));
        assert_eq!(VersionPick::parse("draft"), Some(VersionPick::Draft));
        assert_eq!(VersionPick::parse("0"), None);
    }

    #[test]
    fn fill_keeps_unknown_keys() {
        assert_eq!(fill("a {n} {x} {", &[("n", "1".into())]), "a 1 {x} {");
    }

    /// #EXP-2772: design-systems.json `composerPick.pickCases`.
    #[test]
    fn composer_pick_cases() {
        assert_eq!(pick_copy("title"), "Design system");
        let cases = MODEL.pointer("/composerPick/pickCases").and_then(Value::as_array).expect("pickCases");
        assert!(!cases.is_empty());
        for case in cases {
            let systems: Vec<PickSystem> = case["systems"]
                .as_array()
                .unwrap()
                .iter()
                .map(|s| PickSystem {
                    id: s["id"].as_str().unwrap().into(),
                    name: s["name"].as_str().unwrap().into(),
                    published_version: s["publishedVersion"].as_i64().unwrap(),
                })
                .collect();
            let repository = match case["repository"]["state"].as_str() {
                None => None,
                Some("none") => Some(RepositoryOverride::None),
                Some("pinned") => Some(RepositoryOverride::Pinned {
                    design_system_id: case["repository"]["designSystemId"].as_str().unwrap().into(),
                    version: case["repository"]["version"].as_i64().unwrap(),
                }),
                Some(_) => Some(RepositoryOverride::Inherit),
            };
            let pick = composer_pick(&systems, case["teamDefault"].as_str(), repository.as_ref(), case["picked"].as_str());
            let got = json!({
                "visible": pick.visible,
                "options": pick.options.iter().map(|o| json!({"value": o.value, "label": o.label})).collect::<Vec<_>>(),
                "default": pick.default,
                "value": pick.value,
                "label": pick.label,
                "send": pick.send,
            });
            assert_eq!(got, case["expected"], "{}", case["name"]);
        }
    }
}

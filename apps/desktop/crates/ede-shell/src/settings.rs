//! The settings pages' data (#EDE-14): the compositor's outputs with the
//! options a page picks from, `compositor.toml` read and written for the
//! Input and Theme pages and the `[[outputs]]` entries, the person, and
//! the derived texts the pages show. Writes keep the file's other keys:
//! the TOML is edited as a table, never regenerated from a struct.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

/// `$XDG_CONFIG_HOME/arcos/shell.json`: what the shell keeps
/// for itself (#EDE-50): the taskbar's pins, the rail.
pub fn shell_path() -> PathBuf {
    config_path().with_file_name("shell.json")
}

/// The shell's own file as JSON (an object; `{}` when there is none).
pub fn shell_json() -> Value {
    std::fs::read_to_string(shell_path()).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()).filter(Value::is_object).unwrap_or_else(|| json!({}))
}

/// [`try_persist_shell`], a failure logged alone.
pub fn persist_shell(changes: Value) {
    if let Err(e) = try_persist_shell(changes) {
        tracing::warn!(path = %shell_path().display(), "shell.json: {e}");
    }
}

/// Merges `changes` (an object) into the shell's own file.
pub fn try_persist_shell(changes: Value) -> Result<(), String> {
    let mut current = shell_json();
    if let (Some(cur), Some(ch)) = (current.as_object_mut(), changes.as_object()) {
        for (k, v) in ch {
            cur.insert(k.clone(), v.clone());
        }
    }
    let path = shell_path();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    std::fs::write(&path, serde_json::to_string_pretty(&current).unwrap_or_default()).map_err(|e| e.to_string())
}

/// `$XDG_CONFIG_HOME/arcos/compositor.toml`.
pub fn config_path() -> PathBuf {
    let base = std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()).map(PathBuf::from).unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config"));
    base.join("arcos").join("compositor.toml")
}

pub(crate) fn read_table() -> toml::Table {
    std::fs::read_to_string(config_path()).ok().and_then(|t| t.parse::<toml::Table>().ok()).unwrap_or_default()
}

/// `[effects] animations` (#AOS-32): on unless the person turned it off.
pub fn animations() -> bool {
    !matches!(read_table().get("effects").and_then(|e| e.get("animations")), Some(toml::Value::Boolean(false)))
}

/// `[accessibility]` (#AOS-15): what of it is the shell's own look. Large
/// text is a quarter larger, as Cinnamon's.
pub fn look() -> crate::look::Look {
    let on = |key: &str| matches!(read_table().get("accessibility").and_then(|a| a.get(key)), Some(toml::Value::Boolean(true)));
    crate::look::Look { high_contrast: on("high_contrast"), font_scale: if on("large_text") { 1.25 } else { 1.0 }, still: !animations() }
}

/// `[input_method] use` (#AOS-15); `None` = none.
pub fn input_method() -> Option<ede_protocol::input_method::InputMethod> {
    read_table().get("input_method").and_then(|i| i.get("use")).and_then(|u| u.as_str()).and_then(ede_protocol::input_method::InputMethod::from_id)
}

/// The table a write starts from (#EDE-69): a file that does not read or
/// parse is the person's to mend, so the write is refused and it stays as
/// it is; no file = an empty table.
fn table_to_edit() -> Result<toml::Table, String> {
    table_at(&config_path())
}

fn table_at(path: &Path) -> Result<toml::Table, String> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    match std::fs::read_to_string(path) {
        Ok(text) => text.parse::<toml::Table>().map_err(|e| format!("{name} has a mistake, so nothing was saved: {}", e.message())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(toml::Table::new()),
        Err(e) => Err(format!("{name} cannot be read: {e}")),
    }
}

fn write_table(table: &toml::Table) -> Result<(), String> {
    write_text(&config_path(), &toml::to_string(table).map_err(|e| e.to_string())?)
}

/// Whole or not at all: a temporary file renamed over the old one (the one
/// a link points at).
fn write_text(path: &Path, text: &str) -> Result<(), String> {
    let path = std::fs::canonicalize(path).unwrap_or(path.to_path_buf());
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let temp = path.with_extension("toml.new");
    std::fs::write(&temp, text).map_err(|e| e.to_string())?;
    std::fs::rename(&temp, &path).map_err(|e| e.to_string())
}

/// #AOS-15: `compositor.toml` as it is, for a change the compositor may
/// refuse; `None` = there is no file.
pub fn config_text() -> Option<String> {
    std::fs::read_to_string(config_path()).ok()
}

/// #AOS-15: `compositor.toml` as [`config_text`] read it.
pub fn config_restore(before: Option<&str>) -> Result<(), String> {
    match before {
        Some(text) => write_text(&config_path(), text),
        None => std::fs::remove_file(config_path()).map_err(|e| e.to_string()),
    }
}

/// #AOS-15: a change of the whole table (the shortcuts); `edit` is given
/// the file as it is now.
pub fn persist_edit<R>(edit: impl FnOnce(&toml::Table) -> Result<(Option<toml::Table>, R), String>) -> Result<R, String> {
    let (changed, out) = edit(&table_to_edit()?)?;
    if let Some(table) = changed {
        write_table(&table)?;
    }
    Ok(out)
}

/// #AOS-15: what the portal tells the apps about the desktop's look
/// (`portal.toml` `[appearance]`: `accent`, `high_contrast`); `None` = the
/// desktop has none of its own.
pub fn persist_portal_appearance(key: &str, value: Option<toml::Value>) -> Result<(), String> {
    let path = config_path().with_file_name("portal.toml");
    let mut t = table_at(&path)?;
    match value {
        Some(value) => {
            let entry = t.entry("appearance").or_insert(toml::Value::Table(toml::Table::new()));
            entry.as_table_mut().ok_or("[appearance] is not a table")?.insert(key.into(), value);
        }
        None => {
            let Some(appearance) = t.get_mut("appearance").and_then(|a| a.as_table_mut()) else { return Ok(()) };
            if appearance.remove(key).is_none() {
                return Ok(());
            }
        }
    }
    write_text(&path, &toml::to_string(&t).map_err(|e| e.to_string())?)
}

/// The layout the compositor takes while `compositor.toml` names none: the
/// system's (its `config::SYSTEM_KEYBOARD`). Not in the goldens.
fn system_layout() -> Option<String> {
    if crate::clipboard::demo() {
        return None;
    }
    xkb_layout(&std::fs::read_to_string("/etc/default/keyboard").ok()?)
}

fn xkb_layout(text: &str) -> Option<String> {
    let value = text.lines().find_map(|l| l.trim().strip_prefix("XKBLAYOUT="))?;
    Some(value.trim().trim_matches(|c| c == '"' || c == '\'').to_string()).filter(|l| !l.is_empty())
}

/// What the Input and Theme pages bind, with the compositor's defaults.
pub fn config_json() -> Value {
    let t = read_table();
    let kb = t.get("keyboard").and_then(|v| v.as_table()).cloned().unwrap_or_default();
    let theme = t.get("theme").and_then(|v| v.as_table()).cloned().unwrap_or_default();
    let diagnostics = t.get("diagnostics").and_then(|v| v.as_table()).cloned().unwrap_or_default();
    let display = display_flags(&t);
    json!({
        "keyboard": {
            "layout": kb.get("layout").and_then(|v| v.as_str()).filter(|l| !l.is_empty()).map(String::from).or_else(system_layout).unwrap_or_else(|| "us".into()),
            "repeat_rate": kb.get("repeat_rate").and_then(|v| v.as_integer()).unwrap_or(30),
            "repeat_delay": kb.get("repeat_delay").and_then(|v| v.as_integer()).unwrap_or(400),
        },
        "theme": theme_json(&theme),
        // #LOGS-2: Settings › About's "Send diagnostics" (ede-observability reads it).
        "diagnostics": {
            "send": diagnostics.get("send").and_then(|v| v.as_bool()).unwrap_or(true),
        },
        // #EDE-250: the Display page's switches (the compositor's `[display]`).
        "display": {
            "fractional_scaling": display.fractional_scaling,
            "xwayland_native_scaling": display.xwayland_native_scaling,
        },
    })
}

/// `[display]` as the compositor reads it (#EDE-250), defaults on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DisplayFlags {
    pub fractional_scaling: bool,
    pub xwayland_native_scaling: bool,
}

fn display_flags(t: &toml::Table) -> DisplayFlags {
    let display = t.get("display").and_then(|v| v.as_table());
    let flag = |k: &str| display.and_then(|d| d.get(k)).and_then(|v| v.as_bool()).unwrap_or(true);
    DisplayFlags { fractional_scaling: flag("fractional_scaling"), xwayland_native_scaling: flag("xwayland_native_scaling") }
}

/// The scales the Display page offers (#EDE-250), Cinnamon's steps: every
/// quarter from 100 % to 300 % with fractional scaling, else 100 %, 200 %,
/// 300 %. The output's own scale is always among them (one set by hand or
/// before fractional scaling went off).
pub fn scale_options(fractional: bool, current: f64) -> Vec<Value> {
    let mut steps: Vec<f64> = if fractional { (4..=12).map(|q| q as f64 / 4.0).collect() } else { vec![1.0, 2.0, 3.0] };
    if !steps.iter().any(|s| (s - current).abs() < 0.001) && current > 0.0 {
        steps.push(current);
        steps.sort_by(|a, b| a.partial_cmp(b).unwrap());
    }
    steps.into_iter().map(|s| json!({"label": format!("{}%", (s * 100.0).round() as i64), "value": scale_text(s)})).collect()
}

/// `1`, `1.25`, `2`: a scale as the page's values spell it.
pub fn scale_text(scale: f64) -> String {
    if (scale - scale.round()).abs() < 0.001 {
        format!("{}", scale.round() as i64)
    } else {
        format!("{}", (scale * 1000.0).round() / 1000.0)
    }
}

/// `/config/theme` (#EDE-19, #EDE-274 Themes and Font Selection): the
/// bridge's switch, what it resolved, and what it offers: the installed
/// GTK, icon and cursor themes and font families (a `[theme]` key the
/// person set wins; `arcos-theme sync` applies a change).
fn theme_json(theme: &toml::Table) -> Value {
    let bridge = theme.get("bridge").and_then(|v| v.as_bool()).unwrap_or(true);
    let (choice, installed) = if std::env::var_os("EDE_SHELL_DEMO").is_some() {
        (
            ede_theme::Choice { gtk: "Adwaita-dark".into(), icons: "Papirus-Dark".into(), cursor: "Adwaita".into(), cursor_size: 24, font: "Inter".into(), monospace: "JetBrains Mono".into(), font_size: 10, qt_platform_theme: "qt6ct".into(), high_contrast: false, large_text: false },
            ede_theme::Installed {
                gtk_themes: vec!["Adwaita".into(), "Adwaita-dark".into(), "Mint-Y-Dark-Orange".into()],
                icon_themes: vec!["Adwaita".into(), "Mint-Y".into(), "Papirus-Dark".into()],
                cursor_themes: vec!["Adwaita".into(), "Bibata-Modern-Classic".into(), "DMZ-White".into()],
                fonts: vec!["DejaVu Sans".into(), "Inter".into(), "JetBrains Mono".into(), "Noto Sans".into(), "Ubuntu Sans".into()],
                ..Default::default()
            },
        )
    } else {
        let paths = ede_theme::Paths::from_env();
        let installed = ede_theme::Installed::scan(&paths);
        (ede_theme::Choice::resolve(&ede_theme::Overrides::read(&paths), &installed), installed)
    };
    let options = |list: &[String], current: &str| -> Vec<Value> {
        let mut names: Vec<String> = list.to_vec();
        if !current.is_empty() && !names.iter().any(|n| n == current) {
            names.push(current.to_string());
        }
        names.sort_by_key(|n| n.to_lowercase());
        names.dedup();
        names.into_iter().map(|n| json!({"label": n, "value": n})).collect()
    };
    json!({
        "bridge": bridge,
        // What the bridge resolved (#EDE-19): the installed themes and fonts it picked.
        "summary": theme_summary(),
        "gtk": choice.gtk, "icons": choice.icons, "cursor": choice.cursor,
        "font": choice.font, "monospace": choice.monospace, "font_size": choice.font_size,
        "fontSizeText": choice.font_size.to_string(),
        "options": {
            "gtk": options(&installed.gtk_themes, &choice.gtk),
            "icons": options(&installed.icon_themes, &choice.icons),
            "cursor": options(&installed.cursor_themes, &choice.cursor),
            "font": options(&installed.fonts, &choice.font),
            "monospace": options(&installed.fonts, &choice.monospace),
            "fontSize": (8..=16).map(|n| json!({"label": n.to_string(), "value": n.to_string()})).collect::<Vec<_>>(),
        },
    })
}

/// The bridge's choice as one line; the demo never reads the machine.
fn theme_summary() -> String {
    if std::env::var_os("EDE_SHELL_DEMO").is_some() {
        return "GTK Adwaita-dark · icons Papirus-Dark · cursor Adwaita 24 px · Inter 10 · Qt via qt6ct".into();
    }
    let paths = ede_theme::Paths::from_env();
    ede_theme::Choice::resolve(&ede_theme::Overrides::read(&paths), &ede_theme::Installed::scan(&paths)).summary()
}

/// `ede_config {keyboard: {layout?, repeat_rate?, repeat_delay?}, theme: {bridge?}, diagnostics: {send?}}`;
/// `ede_settings` (settings_pages) adds `windows`.
pub fn persist_config(args: &Value) -> Result<(), String> {
    let mut t = table_to_edit()?;
    for section in ["keyboard", "theme", "windows", "effects", "accessibility", "zoom", "diagnostics", "display"] {
        let Some(changes) = args.get(section).and_then(Value::as_object) else { continue };
        let entry = t.entry(section).or_insert(toml::Value::Table(toml::Table::new()));
        let Some(table) = entry.as_table_mut() else { return Err(format!("[{section}] is not a table")) };
        for (k, v) in changes {
            // #EDE-274: Font Selection's size comes as the Select's text.
            let v = &match (section, k.as_str(), v) {
                ("theme", "font_size" | "cursor_size", Value::String(n)) => n.parse::<i64>().map(Value::from).map_err(|_| format!("{k} is a number"))?,
                _ => v.clone(),
            };
            let value = match v {
                Value::String(s) => toml::Value::String(s.clone()),
                Value::Bool(b) => toml::Value::Boolean(*b),
                Value::Number(n) if n.is_i64() => toml::Value::Integer(n.as_i64().unwrap()),
                Value::Number(n) => toml::Value::Float(n.as_f64().unwrap_or(0.0)),
                _ => continue,
            };
            table.insert(k.clone(), value);
        }
    }
    write_table(&t)
}

/// #EDE-274: one key of a compositor.toml section, written as given
/// (`[hot_corners] layout`, `[idle] lock_after`, `[lock] on_suspend`).
pub fn persist_key(section: &str, key: &str, value: toml::Value) -> Result<(), String> {
    let mut t = table_to_edit()?;
    let entry = t.entry(section).or_insert(toml::Value::Table(toml::Table::new()));
    let table = entry.as_table_mut().ok_or_else(|| format!("[{section}] is not a table"))?;
    table.insert(key.into(), value);
    write_table(&t)
}

/// #AOS-15: [`persist_key`], or the key taken out: its default again.
pub fn persist_or_drop(section: &str, key: &str, value: Option<toml::Value>) -> Result<(), String> {
    if let Some(value) = value {
        return persist_key(section, key, value);
    }
    let mut t = table_to_edit()?;
    if let Some(table) = t.get_mut(section).and_then(|s| s.as_table_mut()) {
        table.remove(key);
        if table.is_empty() {
            t.remove(section);
        }
    }
    write_table(&t)
}

/// The `[[outputs]]` list and `name`'s entry in it (made when missing).
fn output_entry<'a>(list: &'a mut Vec<toml::Value>, name: &str) -> Result<&'a mut toml::Table, String> {
    let at = match list.iter().position(|o| o.get("name").and_then(|n| n.as_str()) == Some(name)) {
        Some(i) => i,
        None => {
            let mut table = toml::Table::new();
            table.insert("name".into(), toml::Value::String(name.into()));
            list.push(toml::Value::Table(table));
            list.len() - 1
        }
    };
    list[at].as_table_mut().ok_or_else(|| "an output entry is not a table".into())
}

/// `[[outputs]]` for `name`: the mode, scale, position and/or rotation
/// (#EDE-317; `"normal"` drops the key), the rest kept.
pub fn persist_output(name: &str, mode: Option<&str>, scale: Option<f64>, position: Option<(i32, i32)>, transform: Option<&str>, enabled: Option<bool>) -> Result<(), String> {
    let mut t = table_to_edit()?;
    let outputs = t.entry("outputs").or_insert(toml::Value::Array(Vec::new()));
    let Some(list) = outputs.as_array_mut() else { return Err("outputs is not a list".into()) };
    let table = output_entry(list, name)?;
    // #AOS-22: on is what a screen is without the key.
    match enabled {
        Some(true) => {
            table.remove("enabled");
        }
        Some(false) => {
            table.insert("enabled".into(), toml::Value::Boolean(false));
        }
        None => {}
    }
    match transform {
        Some("normal") => {
            table.remove("transform");
        }
        Some(r) => {
            table.insert("transform".into(), toml::Value::String(r.into()));
        }
        None => {}
    }
    if let Some(m) = mode {
        table.insert("mode".into(), toml::Value::String(m.into()));
    }
    if let Some(s) = scale {
        table.insert("scale".into(), toml::Value::Float(s));
    }
    if let Some((x, y)) = position {
        table.insert("position".into(), toml::Value::Array(vec![toml::Value::Integer(x.into()), toml::Value::Integer(y.into())]));
    }
    write_table(&t)
}

/// #AOS-15: `color_profile` of `name`'s `[[outputs]]` entry, `None` drops it.
pub fn persist_color_profile(name: &str, profile: Option<&str>) -> Result<(), String> {
    let mut t = table_to_edit()?;
    let outputs = t.entry("outputs").or_insert(toml::Value::Array(Vec::new()));
    let Some(list) = outputs.as_array_mut() else { return Err("outputs is not a list".into()) };
    let table = output_entry(list, name)?;
    match profile {
        Some(path) => table.insert("color_profile".into(), toml::Value::String(path.into())),
        None => table.remove("color_profile"),
    };
    write_table(&t)
}

/// #EDE-318: `name` is the primary output: `primary = true` on its
/// `[[outputs]]` entry, off every other one (the compositor takes one).
pub fn persist_primary(name: &str) -> Result<(), String> {
    let mut t = table_to_edit()?;
    let outputs = t.entry("outputs").or_insert(toml::Value::Array(Vec::new()));
    let Some(list) = outputs.as_array_mut() else { return Err("outputs is not a list".into()) };
    for o in list.iter_mut().filter_map(toml::Value::as_table_mut) {
        o.remove("primary");
    }
    output_entry(list, name)?.insert("primary".into(), toml::Value::Boolean(true));
    write_table(&t)
}

/// #EDE-317: the Rotation select's choices (the flipped ones are the
/// config's and `arcos-ctl`'s only).
pub fn rotation_options() -> Vec<Value> {
    [("normal", "Normal"), ("90", "90°"), ("180", "180°"), ("270", "270°")].iter().map(|(v, l)| json!({"label": l, "value": v})).collect()
}

fn mode_label(m: &ede_protocol::ModeInfo) -> String {
    format!("{}x{}@{}", m.width, m.height, (m.refresh as f64 / 1000.0).round() as i64)
}

/// The Displays page's outputs: the person's (#EDE-91).
pub fn outputs_json(outputs: &[ede_protocol::OutputInfo]) -> Vec<Value> {
    let fractional = display_flags(&read_table()).fractional_scaling;
    // By connector: a screen keeps its number when another goes off and on.
    let mut persons: Vec<_> = outputs.iter().filter(|o| o.is_persons()).collect();
    persons.sort_by(|a, b| a.name.cmp(&b.name));
    persons.into_iter().enumerate().map(|(i, o)| output_json(o, fractional, i + 1)).collect()
}

/// The screens that are switched off (#AOS-22), as the page binds them.
pub fn off_outputs_json(outputs: &[ede_protocol::OutputInfo]) -> Vec<Value> {
    outputs.iter().map(|o| json!({"name": o.name, "label": output_label(o), "enabled": false, "x": o.x, "y": o.y})).collect()
}

/// An output as the Displays page binds it.
pub fn output_json(o: &ede_protocol::OutputInfo, fractional: bool, number: usize) -> Value {
    let current = o.modes.iter().find(|m| m.current).map(mode_label).unwrap_or_default();
    let options: Vec<Value> = o.modes.iter().map(|m| json!({"label": format!("{}{}", mode_label(m), if m.preferred { " (preferred)" } else { "" }), "value": mode_label(m)})).collect();
    let scale_text = scale_text(o.scale);
    json!({
        "name": o.name,
        "summary": format!("{} · {}×{} at {}× ({}, {})", output_label(o), o.width, o.height, o.scale, o.x, o.y),
        "current": current,
        "modeOptions": options,
        "scale": o.scale,
        "scaleText": scale_text,
        "scaleOptions": scale_options(fractional, o.scale),
        "width": o.width,
        "height": o.height,
        "x": o.x,
        "y": o.y,
        // #EDE-313: the canvas's number and name, the inspector's title.
        "label": output_label(o),
        "title": format!("{number}  {}", output_label(o)),
        // #EDE-317/318: its rotation and whether it is the primary one.
        "transform": o.transform.as_deref().unwrap_or("normal"),
        "rotationOptions": rotation_options(),
        "primary": o.primary,
        "enabled": true,
    })
}

/// "LG HDR 4K" from make and model, the connector when both are empty.
pub fn output_label(o: &ede_protocol::OutputInfo) -> String {
    // The compositor's word for a maker it can't read.
    let make = Some(o.make.as_str()).filter(|m| *m != "Unknown").unwrap_or_default();
    let label = format!("{make} {}", o.model).trim().to_string();
    if label.is_empty() { o.name.clone() } else { label }
}

/// The person: login and full name from the password database; the demo
/// (the goldens) never reads the machine's login or host.
pub fn user_json() -> Value {
    if std::env::var_os("EDE_SHELL_DEMO").is_some_and(|v| !v.is_empty() && v != "0") {
        return json!({"login": "alex", "name": "Alex Rivera", "host": "workstation"});
    }
    let login = std::env::var("USER").unwrap_or_default();
    // SAFETY: getpwuid returns a static buffer or null; the strings are copied out.
    let name = unsafe {
        let pw = libc::getpwuid(libc::getuid());
        if pw.is_null() { String::new() } else { std::ffi::CStr::from_ptr((*pw).pw_gecos).to_string_lossy().split(',').next().unwrap_or("").to_string() }
    };
    let host = std::fs::read_to_string("/etc/hostname").map(|h| h.trim().to_string()).unwrap_or_default();
    json!({"login": login, "name": if name.is_empty() { login.clone() } else { name }, "host": host})
}

/// Texts the pages show, derived from a snapshot.
pub fn decorate(domain: &str, mut snapshot: Value) -> Value {
    match domain {
        // The sound applet's output picker (#EDE-43): the sinks as Select
        // options, the default one as the value (a Select holds strings).
        "sound" => {
            let sinks = snapshot["sinks"].as_array().cloned().unwrap_or_default();
            snapshot["sinkOptions"] = Value::Array(sinks.iter().map(|s| json!({"label": s["name"], "value": s["id"].as_u64().map(|id| id.to_string()).unwrap_or_default()})).collect());
            snapshot["defaultSink"] = json!(sinks.iter().find(|s| s["default"] == true).and_then(|s| s["id"].as_u64()).map(|id| id.to_string()).unwrap_or_default());
        }
        // The seek slider's end label: `1:23 / 8:05`.
        "media" => {
            if let Some(players) = snapshot["players"].as_array_mut() {
                for p in players.iter_mut() {
                    let text = format!("{} / {}", minutes_seconds(p["position"].as_i64().unwrap_or(0)), minutes_seconds(p["length"].as_i64().unwrap_or(0)));
                    p["positionText"] = json!(text);
                }
            }
        }
        // `power` carries its own `batteryText` since #EDE-43; an older
        // daemon's snapshot gets it here.
        "power" => {
            if snapshot.get("batteryText").is_none() {
                let b = &snapshot["battery"];
                let text = match (b["present"].as_bool() == Some(true), b["timeText"].as_str().unwrap_or("")) {
                    (false, _) => "No battery".to_string(),
                    (true, "") => format!("{}%", b["percent"].as_u64().unwrap_or(0)),
                    (true, time) => format!("{}% · {time}", b["percent"].as_u64().unwrap_or(0)),
                };
                snapshot["batteryText"] = json!(text);
            }
        }
        "updates" => {
            let n = snapshot["count"].as_u64().unwrap_or(0);
            snapshot["countText"] = json!(if n == 0 { "Up to date".to_string() } else { n.to_string() });
        }
        "about" => {
            let mb = snapshot["memoryMb"].as_u64().unwrap_or(0);
            snapshot["memoryText"] = json!(format!("{:.1} GB", mb as f64 / 1024.0));
        }
        _ => {}
    }
    snapshot
}

/// `m:ss` of a length in seconds (the media card).
fn minutes_seconds(seconds: i64) -> String {
    let s = seconds.max(0);
    format!("{}:{:02}", s / 60, s % 60)
}

pub fn demo_services() -> Value {
    let mut v = json!({
        "network": {"available": true, "state": "global", "connected": true, "primary": "802-11-wireless", "wifiEnabled": true, "wiredConnected": false,
            "devices": [{"path": "/dev/1", "interface": "wlp3s0", "type": "wifi", "state": "connected", "connection": "Home", "addresses": ["192.168.1.23"]}, {"path": "/dev/2", "interface": "enp0s31f6", "type": "ethernet", "state": "disconnected", "connection": "", "addresses": []}],
            "wired": [{"path": "/dev/2", "interface": "enp0s31f6", "state": "disconnected", "connection": ""}],
            "accessPoints": [{"ssid": "Home", "strength": 82, "secured": true, "active": true, "device": "/dev/1"}, {"ssid": "Cafe Nero", "strength": 47, "secured": false, "active": false, "device": "/dev/1"}, {"ssid": "FRITZ!Box 7590", "strength": 31, "secured": true, "active": false, "device": "/dev/1"}],
            "vpn": [{"id": "6f2b1c0e-office", "name": "Office", "type": "vpn", "active": false}, {"id": "9a4d7e21-home", "name": "Home WG", "type": "wireguard", "active": true}]},
        "sound": {"available": true, "volume": 40, "muted": false, "micVolume": 100, "micMuted": false,
            "sinks": [{"id": 55, "name": "Built-in Audio Analog Stereo", "volume": 40, "muted": false, "default": true}, {"id": 57, "name": "HDMI Out", "volume": 100, "muted": false, "default": false}], "sources": [{"id": 56, "name": "Built-in Microphone", "volume": 100, "muted": false, "default": true}],
            "streams": [{"id": 71, "app": "Firefox", "name": "Kurzgesagt – In a Nutshell", "volume": 80, "muted": false}, {"id": 74, "app": "Spotify", "name": "Spotify", "volume": 65, "muted": false}]},
        "media": {"available": true,
            "players": [{"name": "org.mpris.MediaPlayer2.spotify", "identity": "Spotify", "status": "playing", "title": "Weightless", "artist": "Marconi Union", "album": "Weightless (Ambient Transmissions Vol. 2)", "artUrl": "", "position": 83, "length": 485, "canGoNext": true, "canGoPrevious": true, "canSeek": true}],
            "active": {"name": "org.mpris.MediaPlayer2.spotify", "identity": "Spotify", "status": "playing", "title": "Weightless", "artist": "Marconi Union", "album": "Weightless (Ambient Transmissions Vol. 2)", "artUrl": "", "position": 83, "length": 485, "canGoNext": true, "canGoPrevious": true, "canSeek": true}},
        "bluetooth": {"available": true, "powered": true, "discovering": false, "adapters": [{"path": "/org/bluez/hci0", "name": "hci0", "powered": true, "discovering": false}], "devices": [{"path": "/bt/1", "name": "Keyboard K380", "address": "F4:73:35:12:AB:01", "paired": true, "connected": true, "trusted": true, "icon": "input-keyboard"}, {"path": "/bt/2", "name": "WH-1000XM4", "address": "38:18:4C:00:11:22", "paired": true, "connected": false, "trusted": true, "icon": "audio-headset"}]},
        "power": {"available": true, "battery": {"present": true, "percent": 73, "state": "discharging", "timeText": "2:10 left", "secondsToEmpty": 7800, "secondsToFull": 0}, "batteryText": "73% · 2:10 left", "onBattery": true, "profile": "balanced", "profiles": ["power-saver", "balanced", "performance"], "canSuspend": true, "canHibernate": false, "canReboot": true, "canPowerOff": true},
        "updates": {"available": true, "count": 2, "security": 1, "packages": [{"name": "firefox", "suite": "noble-security", "version": "130.0", "from": "129.0"}, {"name": "vim", "suite": "noble", "version": "2:9.1", "from": "2:9.0"}]},
        "printers": {"available": true, "printers": [{"name": "HP_LaserJet", "state": "idle", "default": true}], "jobs": [{"id": "HP_LaserJet-42", "printer": "HP_LaserJet", "owner": "ada"}]},
        "disks": {"available": true, "drives": [], "volumes": [], "removable": [{"volume": "/org/freedesktop/UDisks2/block_devices/sda1", "name": "STICK", "mountPoint": "/media/ada/STICK", "uri": "file:///media/ada/STICK"}]},
        "about": {"available": true, "hostname": "ubuntu-wayland", "os": "Ubuntu 26.04 LTS", "kernel": "7.0.0-38-generic", "cpu": "13th Gen Intel Core i9-13900K", "cpus": 6, "memoryMb": 7423, "ede": ede_ui::VERSION, "checking": false, "checks": [{"name": "render", "level": "ok", "status": "OK", "detail": "renderD128 (virtio_gpu)"}, {"name": "seat", "level": "ok", "status": "OK", "detail": "logind session 2 on seat0"}, {"name": "Xwayland", "level": "ok", "status": "OK", "detail": "/usr/bin/Xwayland 24.1.10, explicit sync"}]},
    });
    for d in ["sound", "media", "power", "updates", "about"] {
        let s = v[d].clone();
        v[d] = decorate(d, s);
    }
    // #EDE-305: the goldens of a machine without a sound server (the sound
    // applet's disabled state).
    if std::env::var("EDE_SHELL_DEMO_NO_SOUND").is_ok_and(|v| v == "1") {
        v["sound"] = json!({"available": false, "reason": "no sound server"});
        v["media"] = json!({"available": false, "reason": "no sound server"});
    }
    v
}

/// The demo's display (the goldens): the sample output at the compositor's
/// first output's size, 1280×720 without one. #EDE-256: the shell sizes its
/// layers from `/outputs`, so a fixed 1280×720 left a larger headless output
/// (`shots.sh --size 1600x900`) with a black band right and below.
pub fn demo_outputs(size: Option<(i32, i32)>) -> Vec<Value> {
    let (w, h) = size.filter(|(w, h)| *w > 0 && *h > 0).unwrap_or((1280, 720));
    // #EDE-313: a second screen right of it (a 4K at 150 %, as on mint), so
    // the Display page shows its arrangement. It is the page's data only: the
    // layers stand on the first.
    vec![
        json!({"name": "HEADLESS-1", "summary": format!("arcOS (headless) · {w}×{h} at 1× (0, 0)"), "current": format!("{w}x{h}@60"), "modeOptions": [{"label": format!("{w}x{h}@60 (preferred)"), "value": format!("{w}x{h}@60")}], "scale": 1.0, "scaleText": "1", "scaleOptions": scale_options(true, 1.0), "width": w, "height": h, "x": 0, "y": 0, "label": "arcOS (headless)", "title": "1  arcOS (headless)", "transform": "normal", "rotationOptions": rotation_options(), "primary": true, "enabled": true}),
        json!({"name": "DP-1", "summary": format!("LG HDR 4K · 2560×1440 at 1.5× ({w}, 0)"), "current": "3840x2160@60", "modeOptions": [{"label": "3840x2160@60 (preferred)", "value": "3840x2160@60"}, {"label": "2560x1440@60", "value": "2560x1440@60"}], "scale": 1.5, "scaleText": "1.5", "scaleOptions": scale_options(true, 1.5), "width": 2560, "height": 1440, "x": w, "y": 0, "label": "LG HDR 4K", "title": "2  LG HDR 4K", "transform": "normal", "rotationOptions": rotation_options(), "primary": false, "enabled": true}),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #EDE-256: the demo's display follows the headless output's size
    /// (the shell's layers are as wide and high as `/outputs` says).
    #[test]
    fn the_systems_keyboard_layout() {
        assert_eq!(xkb_layout("# KEYBOARD\nXKBMODEL=\"pc105\"\nXKBLAYOUT=\"de\"\nXKBVARIANT=\"\"\n"), Some("de".into()));
        assert_eq!(xkb_layout("XKBLAYOUT=\"\"\n"), None);
    }

    #[test]
    fn the_demo_display_is_the_outputs_size() {
        let at = |size| demo_outputs(size)[0].clone();
        let big = at(Some((1600, 900)));
        assert_eq!((big["width"].clone(), big["height"].clone(), big["current"].clone()), (json!(1600), json!(900), json!("1600x900@60")));
        assert_eq!(big["summary"], "arcOS (headless) · 1600×900 at 1× (0, 0)");
        let none = at(None);
        assert_eq!((none["width"].clone(), none["height"].clone()), (json!(1280), json!(720)), "no compositor: the goldens' 1280×720");
        assert_eq!(at(Some((1280, 720))), none, "the default size draws what the goldens always drew");
    }

    #[test]
    fn scale_steps_follow_the_fractional_switch() {
        let values = |v: Vec<Value>| v.iter().map(|o| o["value"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        assert_eq!(values(scale_options(true, 1.0)), ["1", "1.25", "1.5", "1.75", "2", "2.25", "2.5", "2.75", "3"]);
        assert_eq!(values(scale_options(false, 2.0)), ["1", "2", "3"]);
        // A fractional scale stays pickable after the switch went off.
        assert_eq!(values(scale_options(false, 1.25)), ["1", "1.25", "2", "3"]);
        assert_eq!(scale_options(true, 1.75)[3]["label"], "175%");
        assert_eq!(scale_text(1.5), "1.5");
        assert_eq!(scale_text(2.0000001), "2");
    }

    #[test]
    fn display_flags_default_on() {
        assert_eq!(display_flags(&toml::Table::new()), DisplayFlags { fractional_scaling: true, xwayland_native_scaling: true });
        let t: toml::Table = toml::from_str("[display]\nfractional_scaling = false\n").unwrap();
        assert!(!display_flags(&t).fractional_scaling);
    }

    /// #EDE-91: the Displays page lists the person's outputs, never an agent space's.
    #[test]
    fn the_displays_page_leaves_a_space_out() {
        let output = |name: &str, space: Option<&str>| ede_protocol::OutputInfo { name: name.into(), x: 0, y: 0, width: 800, height: 600, scale: 1.0, modes: vec![], make: String::new(), model: String::new(), physical_mm: [0, 0], space: space.map(|s| ede_protocol::SpaceId::new(s).unwrap()), transform: None, primary: false, calibrates: false };
        let page = outputs_json(&[output("DP-1", None), output("SPACE-1", Some("sp1"))]);
        assert_eq!(page.iter().map(|o| o["name"].clone()).collect::<Vec<_>>(), [json!("DP-1")]);
        // #EDE-317/318: the inspector's rotation and primary.
        let turned = ede_protocol::OutputInfo { transform: Some("90".into()), primary: true, ..output("DP-1", None) };
        let v = output_json(&turned, true, 1);
        assert_eq!((v["transform"].clone(), v["primary"].clone()), (json!("90"), json!(true)));
        assert_eq!(output_json(&output("DP-1", None), true, 1)["transform"], "normal");
        assert_eq!(v["rotationOptions"].as_array().unwrap().len(), 4);
    }

    /// `XDG_CONFIG_HOME` is the process's.
    static CONFIG_HOME: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn config_edits_keep_other_keys() {
        let _env = CONFIG_HOME.lock().unwrap_or_else(|p| p.into_inner());
        let dir = tempfile::tempdir().unwrap();
        std::env::set_var("XDG_CONFIG_HOME", dir.path());
        std::fs::create_dir_all(dir.path().join("arcos")).unwrap();
        std::fs::write(config_path(), "background = \"#102030\"\n[windows]\nsnap_threshold = 4\n").unwrap();
        persist_config(&json!({"keyboard": {"layout": "de", "repeat_rate": 40}})).unwrap();
        persist_output("DP-1", Some("2560x1440@60"), Some(1.5), None, None, None).unwrap();
        persist_output("DP-1", None, Some(2.0), Some((2560, 0)), Some("90"), None).unwrap();
        let text = std::fs::read_to_string(config_path()).unwrap();
        assert!(text.contains("background = \"#102030\""), "{text}");
        assert!(text.contains("snap_threshold = 4"));
        assert!(text.contains("layout = \"de\"") && text.contains("repeat_rate = 40"));
        assert!(text.contains("mode = \"2560x1440@60\"") && text.contains("scale = 2.0"), "{text}");
        assert_eq!(text.matches("name = \"DP-1\"").count(), 1);
        // #EDE-317/318: a rotation, and one primary output.
        assert!(text.contains("transform = \"90\""), "{text}");
        persist_primary("HDMI-A-1").unwrap();
        persist_primary("DP-1").unwrap();
        persist_output("DP-1", None, None, None, Some("normal"), None).unwrap();
        // #AOS-22: switched off and on again.
        persist_output("DP-1", None, None, None, None, Some(false)).unwrap();
        assert!(std::fs::read_to_string(config_path()).unwrap().contains("enabled = false"));
        persist_output("DP-1", None, None, None, None, Some(true)).unwrap();
        assert!(!std::fs::read_to_string(config_path()).unwrap().contains("enabled"));
        // #AOS-15: a colour profile and none again.
        persist_color_profile("DP-1", Some("/a b.icc")).unwrap();
        assert!(std::fs::read_to_string(config_path()).unwrap().contains("color_profile = \"/a b.icc\""));
        persist_color_profile("DP-1", None).unwrap();
        assert!(!std::fs::read_to_string(config_path()).unwrap().contains("color_profile"));
        let text = std::fs::read_to_string(config_path()).unwrap();
        assert_eq!(text.matches("primary = true").count(), 1, "{text}");
        assert!(!text.contains("transform"), "normal drops the key: {text}");
        let t: toml::Table = toml::from_str(&text).unwrap();
        let primary: Vec<_> = t["outputs"].as_array().unwrap().iter().filter(|o| o.get("primary").is_some()).map(|o| o["name"].as_str().unwrap()).collect();
        assert_eq!(primary, ["DP-1"]);
        assert_eq!(config_json()["keyboard"]["layout"], "de");
        assert_eq!(config_json()["keyboard"]["repeat_delay"], 400, "the default when unset");
        // #LOGS-2: Send diagnostics, on until switched off.
        assert_eq!(config_json()["diagnostics"]["send"], true);
        persist_config(&json!({"diagnostics": {"send": false}})).unwrap();
        assert!(std::fs::read_to_string(config_path()).unwrap().contains("[diagnostics]\nsend = false"));
        assert_eq!(config_json()["diagnostics"]["send"], false);
    }

    /// #EDE-69: a hand edit with a mistake in it is never overwritten.
    #[test]
    fn a_broken_config_stays_as_it_is() {
        let _env = CONFIG_HOME.lock().unwrap_or_else(|p| p.into_inner());
        let dir = tempfile::tempdir().unwrap();
        std::env::set_var("XDG_CONFIG_HOME", dir.path());
        std::fs::create_dir_all(dir.path().join("arcos")).unwrap();
        let broken = "[lock]\ncommand = \"swaylock\n[protected]\napp_ids = [\"org.example.Bank\"]\n";
        std::fs::write(config_path(), broken).unwrap();
        for refused in [
            persist_config(&json!({"keyboard": {"repeat_rate": 40}})),
            persist_key("lock", "on_suspend", toml::Value::Boolean(false)),
            persist_output("DP-1", None, Some(2.0), None, None, None),
        ] {
            assert!(refused.unwrap_err().contains("compositor.toml"));
        }
        assert_eq!(std::fs::read_to_string(config_path()).unwrap(), broken);
    }

    #[test]
    fn pages_get_their_texts() {
        // `power` carries its own `batteryText` since #EDE-43: passed through.
        assert_eq!(decorate("power", json!({"batteryText": "No battery"}))["batteryText"], "No battery");
        assert_eq!(decorate("updates", json!({"count": 0}))["countText"], "Up to date");
        assert_eq!(decorate("about", json!({"memoryMb": 7423}))["memoryText"], "7.2 GB");
        assert_eq!(decorate("power", json!({"battery": {"present": true, "percent": 73, "timeText": "2:10 left"}, "batteryText": "daemon's"}))["batteryText"], "daemon's");
        let sound = decorate("sound", json!({"sinks": [{"id": 55, "name": "Built-in", "default": true}, {"id": 57, "name": "HDMI", "default": false}]}));
        assert_eq!(sound["sinkOptions"], json!([{"label": "Built-in", "value": "55"}, {"label": "HDMI", "value": "57"}]));
        assert_eq!(sound["defaultSink"], "55");
        assert_eq!(decorate("media", json!({"players": [{"position": 83, "length": 485}]}))["players"][0]["positionText"], "1:23 / 8:05");
    }

    /// #EDE-43: the applets' goldens show every section.
    #[test]
    fn the_demo_feeds_every_applet() {
        let s = demo_services();
        assert!(!s["sound"]["streams"].as_array().unwrap().is_empty() && !s["sound"]["sinkOptions"].as_array().unwrap().is_empty());
        assert_eq!(s["media"]["players"][0]["positionText"], "1:23 / 8:05");
        assert!(!s["network"]["vpn"].as_array().unwrap().is_empty() && !s["network"]["wired"].as_array().unwrap().is_empty());
        assert_eq!(s["bluetooth"]["discovering"], false);
        assert_eq!(s["power"]["batteryText"], "73% · 2:10 left");
        // #EDE-305: System Info names the eDE release that runs, never a made-up one.
        assert_eq!(s["about"]["ede"], ede_ui::VERSION);
    }
}

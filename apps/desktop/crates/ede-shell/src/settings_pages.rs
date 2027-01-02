//! The settings pages the shell feeds itself (#EDE-47): what no daemon
//! carries yet, as `/pages` (Keyboard's layouts to pick from, Date & Time,
//! Startup apps, Default apps, Workspaces, Windows, Mouse & Touchpad), and
//! ONE host function `ede_settings {page, key, value}` writing them:
//! `compositor.toml` keys the compositor already reads (`[keyboard]`,
//! `[windows]`; main reloads it), the XDG autostart overrides, `xdg-mime
//! default`, timedated over the system bus (#EDE-182: off the UI thread, so
//! polkit's prompt can ask), the accent ([`crate::accent`]). A setting the
//! machine cannot apply yet is fed as a value the page shows read-only (the
//! workspace count and wrap-around: the compositor has no key for them,
//! `handle` refuses them). `EDE_SHELL_DEMO` feeds fixed sample data; every reader's pure part
//! works on text or a directory and is tested.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

use serde_json::{json, Value};

use ede_protocol::{color, input_method::InputMethod};

use crate::settings;

fn demo() -> bool {
    std::env::var_os("EDE_SHELL_DEMO").is_some_and(|v| !v.is_empty() && v != "0")
}

fn env_path(var: &str) -> Option<PathBuf> {
    std::env::var_os(var).filter(|v| !v.is_empty()).map(PathBuf::from)
}

pub(crate) fn home() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
}

pub(crate) fn config_home() -> PathBuf {
    env_path("XDG_CONFIG_HOME").unwrap_or_else(|| home().join(".config"))
}

fn config_dirs() -> Vec<PathBuf> {
    std::env::var_os("XDG_CONFIG_DIRS").filter(|v| !v.is_empty()).map(|v| std::env::split_paths(&v).collect()).unwrap_or_else(|| vec![PathBuf::from("/etc/xdg")])
}

pub(crate) fn data_home() -> PathBuf {
    env_path("XDG_DATA_HOME").unwrap_or_else(|| home().join(".local/share"))
}

pub(crate) fn data_dirs() -> Vec<PathBuf> {
    let mut dirs = vec![data_home()];
    dirs.extend(std::env::var_os("XDG_DATA_DIRS").filter(|v| !v.is_empty()).map(|v| std::env::split_paths(&v).collect::<Vec<_>>()).unwrap_or_else(|| vec![PathBuf::from("/usr/local/share"), PathBuf::from("/usr/share")]));
    dirs
}

/// `/pages`: every page's data, the demo's sample under `EDE_SHELL_DEMO`.
pub fn pages_json() -> Value {
    if demo() {
        return demo_pages();
    }
    let entries = desktop_entries(&data_dirs());
    json!({
        "keyboard": {"layouts": std::fs::read_to_string(XKB_LAYOUTS).map(|t| parse_layouts(&t)).unwrap_or_default()},
        "datetime": datetime_json(),
        "startup": {"entries": autostart_entries(&config_dirs().iter().map(|d| d.join("autostart")).collect::<Vec<_>>(), &config_home().join("autostart"))},
        "defaults": {"roles": default_apps(&entries, &mimeapps_defaults())},
        "workspaces": workspaces_json(),
        "windows": windows_json(&settings::read_table()),
        "pointer": pointer_json(&settings::read_table(), &POINTERS.lock().unwrap_or_else(|p| p.into_inner())),
        "themes": {"accent": crate::accent::chosen(), "accents": crate::accent::options()},
        "hotcorners": hot_corners_json(&settings::read_table()),
        "screensaver": screensaver_json(&settings::read_table()),
        "effects": effects_json(&settings::read_table()),
        "accessibility": accessibility_json(&settings::read_table()),
        "zoom": zoom_json(&settings::read_table()),
        "inputMethod": input_method_json(settings::input_method(), |m| Path::new(m.program()).exists(), |m| settings_tool(m)),
        "color": color_now(),
        "applets": crate::applets::now().page_json(&crate::applets::missing()),
        "privacy": privacy_json(ede_protocol::ScreenPermission::path().map(|p| ede_protocol::ScreenPermission::read(&p)).unwrap_or_default()),
        "users": {"list": std::fs::read_to_string("/etc/passwd").map(|t| parse_users(&t)).unwrap_or_default()},
    })
}

/// `EDE_SHELL_SETTINGS_PAGE=<module>,<page>` (#EDE-359, the goldens): a
/// holder module's inner page (`agent:a1`), opened past its first.
pub fn demo_doc_page() -> Option<String> {
    let value = std::env::var("EDE_SHELL_SETTINGS_PAGE").ok().filter(|_| demo())?;
    value.split(',').nth(1).filter(|v| !v.is_empty()).map(|v| format!("settings:{v}"))
}

/// `EDE_SHELL_SETTINGS_PAGE=<module>` (the goldens, `EDE_SHELL_DEMO` only):
/// System Settings opens on that module (#EDE-273; an old page id too).
pub fn demo_module() -> Option<String> {
    std::env::var("EDE_SHELL_SETTINGS_PAGE").ok().filter(|v| !v.is_empty() && demo()).map(|v| v.split(',').next().unwrap_or_default().to_string())
}

/// `EDE_SHELL_SHARE=picking|running|done|failed` (the goldens): `/sharing`.
pub fn demo_sharing() -> Option<Value> {
    let state = std::env::var("EDE_SHELL_SHARE").ok().filter(|v| !v.is_empty() && demo())?;
    let accounts = json!([{"label": "danny@example.com", "value": "demo"}, {"label": "danny@yourev.at", "value": "demo-2"}]);
    Some(match state.as_str() {
        "running" => json!({"state": "running", "accounts": accounts, "summary": "", "progress": 62, "label": "Uploading 3 of 5 files", "teamName": "", "error": ""}),
        "done" => json!({"state": "done", "accounts": accounts, "summary": "", "progress": 100, "label": "", "teamName": "Local", "error": ""}),
        "failed" => json!({"state": "failed", "accounts": accounts, "summary": "", "progress": 0, "label": "", "teamName": "", "error": "Your plan allows up to 500 MB of storage. An owner deletes files in Settings → Storage."}),
        _ => json!({"state": "picking", "accounts": accounts, "summary": "12 issues, 31 comments, 4 sessions and 5 files (2.1 MB)", "progress": 0, "label": "", "teamName": "", "error": ""}),
    })
}

/// What `ede_settings` did with a change.
#[derive(Debug, Clone, PartialEq)]
pub enum Handled {
    /// Written; `reload` = the compositor must reload its configuration.
    Applied { reload: bool },
    /// Nothing to change: the time zone picker's open and close fire its
    /// `change` with the zone it shows (#FEED-247).
    Unchanged,
    /// A Date & Time change for timedated: [`apply_time`] off the UI thread,
    /// polkit may ask the person for as long as its prompt is open.
    Asks(TimeChange),
}

/// `ede_settings {page, key, value}`; `Err` when the page refuses the key.
/// Never waits for a daemon: what may ask comes back as [`Handled::Asks`].
pub fn handle(args: &Value) -> Result<Handled, String> {
    let page = args.get("page").and_then(Value::as_str).ok_or("page is a string")?;
    let key = args.get("key").and_then(Value::as_str).ok_or("key is a string")?;
    let value = args.get("value").cloned().unwrap_or(Value::Null);
    match page {
        // #AOS-15: what the apps are told goes first: a refusal there keeps both.
        "accessibility" if key == "high_contrast" => {
            let change = config_change(page, key, &value)?;
            let before = accessibility_json(&settings::read_table())[key].as_bool().unwrap_or(false);
            let tell = |on: bool| settings::persist_portal_appearance(key, on.then_some(toml::Value::Boolean(true)));
            tell(value.as_bool().unwrap_or(false))?;
            settings::persist_config(&change).inspect_err(|_| {
                let _ = tell(before);
            })?;
            Ok(Handled::Applied { reload: true })
        }
        "input-method" if key == "use" => {
            let id = value.as_str().ok_or("use is an input method")?;
            let method = InputMethod::from_id(id);
            if method.is_none() && id != NO_INPUT_METHOD {
                return Err(format!("{id}: no such input method"));
            }
            settings::persist_or_drop("input_method", key, method.map(|m| toml::Value::String(m.id().into())))?;
            Ok(Handled::Applied { reload: true })
        }
        "color" => {
            let path = value.as_str().ok_or("value is a profile")?;
            settings::persist_color_profile(key, Some(path).filter(|p| *p != NO_PROFILE))?;
            Ok(Handled::Applied { reload: true })
        }
        "keyboard" | "windows" | "effects" | "accessibility" | "zoom" => {
            settings::persist_config(&config_change(page, key, &value)?)?;
            Ok(Handled::Applied { reload: true })
        }
        // #AOS-15: `[mouse]` and `[touchpad]`, which the compositor sets on the devices.
        "mouse" | "touchpad" => {
            settings::persist_or_drop(page, key, pointer_value(page, key, &value)?)?;
            Ok(Handled::Applied { reload: true })
        }
        // #AOS-15: `[clock] hours`: the panel's, the shell's and the lock's.
        "datetime" if key == "clock" => {
            let hours = value.as_str().and_then(|v| v.parse::<i64>().ok()).filter(|h| [12, 24].contains(h)).ok_or("clock is 12 or 24")?;
            settings::persist_or_drop("clock", "hours", (hours == 12).then_some(toml::Value::Integer(hours)))?;
            Ok(Handled::Applied { reload: true })
        }
        // #AOS-15: the reload tells the portal to read its file again.
        "themes" if key == "accent" => {
            crate::accent::keep(value.as_str().ok_or("accent is a name")?)?;
            Ok(Handled::Applied { reload: true })
        }
        "datetime" => Ok(time_change(key, &value, &current_zone())?.map_or(Handled::Unchanged, Handled::Asks)),
        "startup" => {
            let on = value.as_bool().ok_or("value is a boolean")?;
            autostart_toggle(&config_dirs().iter().map(|d| d.join("autostart")).collect::<Vec<_>>(), &config_home().join("autostart"), key, on)?;
            Ok(Handled::Applied { reload: false })
        }
        "defaults" => {
            let app = value.as_str().filter(|a| !a.is_empty()).ok_or("value is a desktop entry id")?;
            let mimes = role_mimes(key).ok_or_else(|| format!("{key}: no such role"))?;
            let mut args: Vec<&str> = vec!["default", app];
            args.extend(mimes.iter().copied());
            run("xdg-mime", &args)?;
            Ok(Handled::Applied { reload: false })
        }
        // #EDE-274: Hot Corners (`[hot_corners]`, Cinnamon's hotcorner-layout).
        "hotcorners" => {
            let t = settings::read_table();
            if key == "fullscreen" {
                settings::persist_key("hot_corners", "fullscreen", toml::Value::Boolean(value.as_bool().ok_or("value is a boolean")?))?;
            } else {
                let i = CORNERS.iter().position(|(k, _)| *k == key).ok_or_else(|| format!("{key}: no such corner"))?;
                let mut layout = corner_layout(&t);
                layout[i] = corner_set(&layout[i], value.as_str().ok_or("value is an action")?);
                settings::persist_key("hot_corners", "layout", toml::Value::Array(layout.into_iter().map(toml::Value::String).collect()))?;
            }
            Ok(Handled::Applied { reload: true })
        }
        // #EDE-274: Screensaver = the lock (`[idle] lock_after`, `[lock] on_suspend`).
        "screensaver" => {
            match key {
                "lock_after" => {
                    let secs = value.as_str().and_then(|v| v.parse::<i64>().ok()).or_else(|| value.as_i64()).filter(|s| *s >= 0).ok_or("value is seconds")?;
                    settings::persist_key("idle", "lock_after", toml::Value::Integer(secs))?;
                }
                "on_suspend" => settings::persist_key("lock", "on_suspend", toml::Value::Boolean(value.as_bool().ok_or("value is a boolean")?))?,
                other => return Err(format!("{other}: no such screensaver key")),
            }
            Ok(Handled::Applied { reload: true })
        }
        other => Err(format!("{other}: the compositor applies no such setting yet")),
    }
}

/// #EDE-303: `gsettings get <schema> <key>` (reads dconf, never a write;
/// the first-run wizard's Import).
pub(crate) fn gsettings_get(schema: &str, key: &str) -> Option<String> {
    let out = Command::new("gsettings").args(["get", schema, key]).stdin(std::process::Stdio::null()).stderr(std::process::Stdio::null()).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn run(program: &str, args: &[&str]) -> Result<(), String> {
    let out = Command::new(program).args(args).output().map_err(|e| format!("{program}: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(format!("{program} {}: {}", args.join(" "), String::from_utf8_lossy(&out.stderr).trim()))
    }
}

// ---- compositor.toml: [keyboard] and [windows] ----------------------------

/// The keys a page may write, with their TOML type (`s` string, `i`
/// integer, `b` boolean): `[keyboard]`, `[windows]`, `[effects]`,
/// `[accessibility]` and `[zoom]` as the compositor reads them (`deny_unknown_fields`: nothing else goes in).
const CONFIG_KEYS: &[(&str, &str, char)] = &[
    ("keyboard", "layout", 's'),
    ("keyboard", "variant", 's'),
    ("keyboard", "repeat_rate", 'i'),
    ("keyboard", "repeat_delay", 'i'),
    ("windows", "edge_tiling", 'b'),
    ("windows", "snap_threshold", 'i'),
    ("windows", "edge_tiling_px", 'i'),
    ("windows", "corner_px", 'i'),
    ("windows", "panel_margin", 'i'),
    ("effects", "animations", 'b'),
    ("effects", "window_shadows", 'b'),
    ("accessibility", "high_contrast", 'b'),
    ("accessibility", "large_text", 'b'),
    ("accessibility", "sticky_keys", 'b'),
    ("accessibility", "slow_keys", 'b'),
    ("accessibility", "slow_delay", 'i'),
    ("accessibility", "bounce_keys", 'b'),
    ("accessibility", "bounce_delay", 'i'),
    ("accessibility", "mouse_keys", 'b'),
    ("zoom", "enabled", 'b'),
    ("zoom", "percent", 'i'),
];

/// `{section: {key: value}}` for `settings::persist_config`, the value
/// coerced to the key's type (a Slider reports `12.0`; the compositor's
/// field is an integer).
pub fn config_change(section: &str, key: &str, value: &Value) -> Result<Value, String> {
    let (_, _, ty) = CONFIG_KEYS.iter().find(|(s, k, _)| *s == section && *k == key).ok_or_else(|| format!("[{section}] {key}: not a key the compositor reads"))?;
    let coerced = match ty {
        's' => Value::String(value.as_str().ok_or_else(|| format!("{key} is a string"))?.to_string()),
        'i' => json!(value.as_f64().ok_or_else(|| format!("{key} is a number"))?.round() as i64),
        _ => Value::Bool(value.as_bool().ok_or_else(|| format!("{key} is a boolean"))?),
    };
    Ok(json!({section: {key: coerced}}))
}

/// The Windows page: `[windows]` with the compositor's defaults, plus what
/// the compositor does without a key (read-only rows).
pub fn windows_json(table: &toml::Table) -> Value {
    let w = table.get("windows").and_then(|v| v.as_table()).cloned().unwrap_or_default();
    let int = |k: &str, d: i64| w.get(k).and_then(|v| v.as_integer()).unwrap_or(d);
    json!({
        "edge_tiling": w.get("edge_tiling").and_then(|v| v.as_bool()).unwrap_or(true),
        "snap_threshold": int("snap_threshold", 12),
        "edge_tiling_px": int("edge_tiling_px", 4),
        "corner_px": int("corner_px", 120),
        "panel_margin": int("panel_margin", 10),
        "titleBar": "Maximize",
        "altTab": "Most recent first",
    })
}

/// The Effects page: `[effects]` (#AOS-32), both on by default.
fn effects_json(t: &toml::Table) -> Value {
    let on = |key: &str| t.get("effects").and_then(|e| e.get(key)).and_then(|v| v.as_bool()).unwrap_or(true);
    json!({"animations": on("animations"), "window_shadows": on("window_shadows")})
}

/// The Accessibility page's magnifier: `[zoom]` (#AOS-28).
fn zoom_json(t: &toml::Table) -> Value {
    let get = |key: &str| t.get("zoom").and_then(|z| z.get(key));
    json!({
        "enabled": get("enabled").and_then(|v| v.as_bool()).unwrap_or(false),
        "percent": get("percent").and_then(|v| v.as_integer()).unwrap_or(200),
    })
}

/// The Accessibility page: `[accessibility]` (#AOS-15), all off by default.
fn accessibility_json(t: &toml::Table) -> Value {
    let get = |key: &str| t.get("accessibility").and_then(|a| a.get(key));
    let mut out = json!({});
    for key in ["high_contrast", "large_text", "sticky_keys", "slow_keys", "bounce_keys", "mouse_keys"] {
        out[key] = json!(get(key).and_then(|v| v.as_bool()).unwrap_or(false));
    }
    for key in ["slow_delay", "bounce_delay"] {
        out[key] = json!(get(key).and_then(|v| v.as_integer()).unwrap_or(300));
    }
    out
}

/// What the Color page knows of a screen.
#[derive(Clone)]
pub struct ColorScreen {
    name: String,
    label: String,
    /// Its graphics card takes a calibration.
    takes: bool,
}

/// The person's screens while the Color page is open.
static COLOR_SCREENS: Mutex<Vec<ColorScreen>> = Mutex::new(Vec::new());

pub fn set_color_screens(outputs: &[ede_protocol::OutputInfo]) {
    let screens = color_screens(outputs.iter().filter(|o| o.is_persons()).map(|o| screen(&o.name, &settings::output_label(o), o.calibrates)).collect());
    *COLOR_SCREENS.lock().unwrap_or_else(|p| p.into_inner()) = screens;
}

/// In order, two of one make told apart by where they are plugged in.
fn color_screens(mut screens: Vec<ColorScreen>) -> Vec<ColorScreen> {
    screens.sort_by(|a, b| a.name.cmp(&b.name));
    let labels: Vec<String> = screens.iter().map(|s| s.label.clone()).collect();
    for s in &mut screens {
        if s.label != s.name && labels.iter().filter(|l| **l == s.label).count() > 1 {
            s.label = format!("{} ({})", s.label, s.name);
        }
    }
    screens
}

fn screen(name: &str, label: &str, takes: bool) -> ColorScreen {
    ColorScreen { name: name.into(), label: label.into(), takes }
}

const NO_PROFILE: &str = "none";

fn color_now() -> Value {
    let screens = COLOR_SCREENS.lock().unwrap_or_else(|p| p.into_inner()).clone();
    if screens.is_empty() {
        return json!({"screens": [], "any": false});
    }
    let table = settings::read_table();
    color_json(&screens, &table, &color_profiles(color::installed(&color::folders()), &table))
}

/// The profiles (path, name) to choose from: the `installed` ones and those
/// the file names from elsewhere. One without a calibration changes nothing,
/// so it is no choice.
fn color_profiles(installed: Vec<(PathBuf, color::Profile)>, t: &toml::Table) -> Vec<(String, String)> {
    let named = t.get("outputs").and_then(|o| o.as_array()).into_iter().flatten().filter_map(|o| o.get("color_profile")?.as_str());
    let mut profiles = installed;
    for path in named.map(PathBuf::from) {
        if !profiles.iter().any(|(p, _)| *p == path) {
            profiles.extend(color::read(&path).map(|profile| (path, profile)));
        }
    }
    profiles.into_iter().filter(|(_, p)| p.calibration.is_some()).map(|(path, p)| (path.to_string_lossy().into_owned(), p.name)).collect()
}

/// The Color page: each screen with the profiles (path, name) it can show.
fn color_json(screens: &[ColorScreen], t: &toml::Table, profiles: &[(String, String)]) -> Value {
    let options: Vec<Value> = std::iter::once(json!({"label": "None", "value": NO_PROFILE})).chain(profiles.iter().map(|(path, name)| json!({"label": name, "value": path}))).collect();
    let chosen = |name: &str| {
        let outputs = t.get("outputs")?.as_array()?;
        let path = outputs.iter().find(|o| o.get("name").and_then(|n| n.as_str()) == Some(name))?.get("color_profile")?.as_str()?;
        // One that was deleted since is none.
        profiles.iter().any(|(p, _)| p == path).then_some(path)
    };
    let rows: Vec<Value> = screens.iter().map(|s| json!({"name": s.name, "label": s.label, "takes": s.takes, "use": chosen(&s.name).unwrap_or(NO_PROFILE), "options": options})).collect();
    json!({"screens": rows, "any": screens.iter().any(|s| s.takes)})
}

/// Copies the profile `from` into the person's folder, where the page lists
/// it; refuses one that would change nothing.
pub fn add_color_profile(from: &Path, folder: &Path) -> Result<(), String> {
    let profile = color::read(from).ok_or("This file is not a screen's color profile.")?;
    if profile.calibration.is_none() {
        return Err(format!("{} has no calibration, so it would change nothing.", profile.name));
    }
    let failed = |e: std::io::Error| e.to_string();
    let bytes = std::fs::read(from).map_err(failed)?;
    std::fs::create_dir_all(folder).map_err(failed)?;
    let stem = from.file_stem().unwrap_or_default().to_string_lossy();
    for n in 1.. {
        let to = folder.join(if n == 1 { format!("{stem}.icc") } else { format!("{stem}-{n}.icc") });
        match std::fs::read(&to) {
            Ok(there) if there == bytes => return Ok(()),
            Ok(_) => continue,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return std::fs::write(&to, &bytes).map_err(failed),
            Err(e) => return Err(failed(e)),
        }
    }
    Ok(())
}

/// The Select's value without one.
const NO_INPUT_METHOD: &str = "none";

fn settings_tool(method: InputMethod) -> bool {
    std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(method.settings()).is_file()))
}

/// The Input Method page: none and the installed ones; `settings` = the
/// chosen one's own settings, where they are installed.
fn input_method_json(now: Option<InputMethod>, installed: impl Fn(InputMethod) -> bool, has_settings: impl Fn(InputMethod) -> bool) -> Value {
    let found: Vec<InputMethod> = InputMethod::ALL.into_iter().filter(|m| installed(*m)).collect();
    // One that was uninstalled since is none.
    let now = now.filter(|m| found.contains(m));
    let options: Vec<Value> = std::iter::once(json!({"label": "None", "value": NO_INPUT_METHOD})).chain(found.iter().map(|m| json!({"label": m.name(), "value": m.id()}))).collect();
    json!({
        "use": now.map_or(NO_INPUT_METHOD, InputMethod::id),
        "options": options,
        "any": !found.is_empty(),
        "settings": now.filter(|m| has_settings(*m)).map(InputMethod::settings).unwrap_or_default(),
    })
}

// ---- hot corners, the screensaver, users (#EDE-274) ---------------------------

/// The four corners in `hotcorner-layout`'s order, with Cinnamon's names.
const CORNERS: [(&str, &str); 4] = [("top-left", "Top left"), ("top-right", "Top right"), ("bottom-left", "Bottom left"), ("bottom-right", "Bottom right")];

/// The compositor's default layout (all off), as `[hot_corners]` reads it.
const DEFAULT_LAYOUT: [&str; 4] = ["expo:false:0", "scale:false:0", "scale:false:0", "desktop:false:0"];

fn corner_layout(t: &toml::Table) -> Vec<String> {
    let layout: Vec<String> = t.get("hot_corners").and_then(|h| h.get("layout")).and_then(|l| l.as_array()).map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect()).unwrap_or_default();
    if layout.len() == 4 { layout } else { DEFAULT_LAYOUT.iter().map(|s| s.to_string()).collect() }
}

/// `action:enabled:delay` split as the compositor does (a command keeps its colons).
fn corner_parts(entry: &str) -> (String, bool, String) {
    let mut parts: Vec<&str> = entry.split(':').collect();
    if parts.len() < 2 {
        return (entry.to_string(), false, "0".into());
    }
    let (delay, enabled) = if parts.len() >= 3 { (parts.pop().unwrap(), parts.pop().unwrap()) } else { ("0", parts.pop().unwrap()) };
    (parts.join(":"), enabled == "true", delay.to_string())
}

/// A corner set to `value` (`off`, or an action): off keeps the action, as Cinnamon's toggle does.
pub fn corner_set(entry: &str, value: &str) -> String {
    let (action, _, delay) = corner_parts(entry);
    match value {
        "off" => format!("{action}:false:{delay}"),
        other => format!("{other}:true:{delay}"),
    }
}

/// The Hot Corners page: each corner's action (`off` when disabled) and
/// what it may do; a command the person wrote by hand is offered as itself.
pub fn hot_corners_json(t: &toml::Table) -> Value {
    let layout = corner_layout(t);
    let corners: Vec<Value> = CORNERS
        .iter()
        .zip(layout.iter())
        .map(|((id, label), entry)| {
            let (action, enabled, _) = corner_parts(entry);
            let mut options = vec![json!({"label": "Off", "value": "off"}), json!({"label": "Show all workspaces", "value": "expo"}), json!({"label": "Show all windows", "value": "scale"}), json!({"label": "Show the desktop", "value": "desktop"})];
            if !["expo", "scale", "desktop"].contains(&action.as_str()) {
                options.push(json!({"label": format!("Run {action}"), "value": action}));
            }
            json!({"id": id, "label": label, "value": if enabled { action } else { "off".to_string() }, "options": options})
        })
        .collect();
    let fullscreen = t.get("hot_corners").and_then(|h| h.get("fullscreen")).and_then(|v| v.as_bool()).unwrap_or(false);
    json!({"corners": corners, "fullscreen": fullscreen})
}

/// The Screensaver page: the lock after idle (`[idle] lock_after`,
/// seconds as the Select's value), before suspend, and the locker.
pub fn screensaver_json(t: &toml::Table) -> Value {
    let lock_after = t.get("idle").and_then(|i| i.get("lock_after")).and_then(|v| v.as_integer()).unwrap_or(600);
    let on_suspend = t.get("lock").and_then(|l| l.get("on_suspend")).and_then(|v| v.as_bool()).unwrap_or(true);
    let command: Vec<String> = t.get("lock").and_then(|l| l.get("command")).and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect()).unwrap_or_default();
    let mut steps: Vec<i64> = vec![0, 60, 120, 300, 600, 900, 1800, 3600];
    if !steps.contains(&lock_after) {
        steps.push(lock_after);
        steps.sort();
    }
    let label = |s: i64| match s {
        0 => "Never".to_string(),
        s if s % 60 == 0 && s / 60 == 1 => "1 minute".to_string(),
        s if s % 60 == 0 => format!("{} minutes", s / 60),
        s => format!("{s} seconds"),
    };
    json!({
        "lockAfter": lock_after.to_string(),
        "options": steps.into_iter().map(|s| json!({"label": label(s), "value": s.to_string()})).collect::<Vec<_>>(),
        "onSuspend": on_suspend,
        "locker": if command.is_empty() { "arcOS's lock screen".to_string() } else { command.join(" ") },
    })
}

/// Privacy › Computer Use (#EXP-2898): Exponential's one screen
/// permission, as the compositor keeps it; the switch writes it through
/// the compositor (`Request::ScreenPermission`), which takes the screen back.
pub fn privacy_json(permission: ede_protocol::ScreenPermission) -> Value {
    json!({"screen": permission.allowed == Some(true)})
}

/// The people who log in here (`/etc/passwd`: uid 1000 to 59999 with a login shell), by name.
pub fn parse_users(text: &str) -> Vec<Value> {
    let mut out: Vec<(String, String)> = text
        .lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split(':').collect();
            let uid: u32 = f.get(2)?.parse().ok()?;
            let shell = f.get(6).copied().unwrap_or_default();
            ((1000..60000).contains(&uid) && !shell.ends_with("nologin") && !shell.ends_with("false")).then(|| {
                let name = f.get(4).and_then(|g| g.split(',').next()).filter(|n| !n.is_empty()).unwrap_or(f[0]);
                (name.to_string(), f[0].to_string())
            })
        })
        .collect();
    out.sort();
    out.into_iter().map(|(name, login)| json!({"name": name, "login": login})).collect()
}

// ---- keyboard layouts: xkb's evdev.lst ----------------------------------------

const XKB_LAYOUTS: &str = "/usr/share/X11/xkb/rules/evdev.lst";

/// The xkb layouts' names (`{label, value}`), as the Keyboard page lists them.
pub(crate) fn xkb_layouts() -> Vec<Value> {
    std::fs::read_to_string(XKB_LAYOUTS).map(|t| parse_layouts(&t)).unwrap_or_default()
}

/// The `! layout` block of `evdev.lst` (`  us              English (US)`)
/// as Select options sorted by name.
pub fn parse_layouts(text: &str) -> Vec<Value> {
    let mut out: Vec<(String, String)> = Vec::new();
    let mut inside = false;
    for line in text.lines() {
        if line.starts_with('!') {
            inside = line.trim() == "! layout";
            continue;
        }
        if !inside {
            continue;
        }
        let line = line.trim();
        if line.is_empty() {
            inside = false;
            continue;
        }
        let Some((code, name)) = line.split_once(char::is_whitespace) else { continue };
        out.push((name.trim().to_string(), code.to_string()));
    }
    out.sort();
    out.into_iter().map(|(label, value)| json!({"label": label, "value": value})).collect()
}

// ---- date & time -------------------------------------------------------------

const ZONE_TAB: &str = "/usr/share/zoneinfo/zone1970.tab";

/// `zone1970.tab` (`codes<TAB>coordinates<TAB>TZ<TAB>comments`) as Select
/// options sorted by zone, `Europe/Vienna` shown as `Europe/Vienna`.
pub fn parse_zones(text: &str) -> Vec<Value> {
    let mut zones: Vec<String> = text.lines().filter(|l| !l.starts_with('#')).filter_map(|l| l.split('\t').nth(2)).map(str::to_string).collect();
    zones.sort();
    zones.dedup();
    zones.into_iter().map(|z| json!({"label": z.replace('_', " "), "value": z})).collect()
}

/// The zone from `/etc/localtime`'s target (`…/zoneinfo/Europe/Vienna`).
pub fn zone_from_link(target: &Path) -> Option<String> {
    let text = target.to_string_lossy();
    text.split_once("zoneinfo/").map(|(_, z)| z.trim_start_matches("posix/").to_string()).filter(|z| !z.is_empty())
}

/// `timedatectl show -p NTP --value` → whether the clock syncs.
pub fn parse_ntp(text: &str) -> bool {
    matches!(text.trim(), "yes" | "true" | "1")
}

/// A Date & Time change, applied by timedated.
#[derive(Debug, Clone, PartialEq)]
pub enum TimeChange {
    /// "Set the time automatically" (`SetNTP`).
    Ntp(bool),
    /// The time zone (`SetTimezone`).
    TimeZone(String),
}

impl TimeChange {
    /// The failed action's `Couldn't <verb> <thing>` (feedback-states.json `errors`).
    pub fn failed(&self) -> (&'static str, &'static str) {
        match self {
            TimeChange::Ntp(true) => ("turn on", "automatic time"),
            TimeChange::Ntp(false) => ("turn off", "automatic time"),
            TimeChange::TimeZone(_) => ("change", "the time zone"),
        }
    }

    /// What the page shows once timedated took it. `NTP` reads the time
    /// service's unit, which is still starting or stopping when `SetNTP`
    /// answers, so the switch keeps the value timedated accepted.
    pub fn applied(&self, mut datetime: Value) -> Value {
        match self {
            TimeChange::Ntp(on) => datetime["ntp"] = json!(on),
            TimeChange::TimeZone(zone) => datetime["timeZone"] = json!(zone),
        }
        datetime
    }
}

/// `ede_settings {page: datetime}`: the change, `None` for the zone the
/// machine already has (the picker's open and close).
pub fn time_change(key: &str, value: &Value, current_zone: &str) -> Result<Option<TimeChange>, String> {
    match key {
        "timeZone" => {
            let zone = value.as_str().filter(|z| !z.is_empty() && !z.contains("..") && !z.starts_with('/')).ok_or("timeZone is a zone name")?;
            Ok((zone != current_zone).then(|| TimeChange::TimeZone(zone.to_string())))
        }
        "ntp" => Ok(Some(TimeChange::Ntp(value.as_bool().ok_or("ntp is a boolean")?))),
        other => Err(format!("datetime: {other} is not a setting")),
    }
}

const TIMEDATE: &str = "org.freedesktop.timedate1";
const TIMEDATE_PATH: &str = "/org/freedesktop/timedate1";

/// #EDE-182: the change through `org.freedesktop.timedate1` on `conn` (the
/// system bus), `interactive` true on a call that allows interactive
/// authorization, so the person's polkit agent asks where polkit wants a
/// password. `timedatectl` with no terminal allowed neither, and timedated
/// refused without a prompt. Blocks while the prompt is open: never on the
/// UI thread. `Err` = timedated's refusal (a cancelled prompt, the wrong
/// password, no NTP service), for the failed action's toast.
pub fn apply_time(conn: &zbus::blocking::Connection, change: &TimeChange) -> Result<(), String> {
    use ede_services::domains::call_asking;
    match change {
        TimeChange::Ntp(on) => call_asking::<_, ()>(conn, TIMEDATE, TIMEDATE_PATH, TIMEDATE, "SetNTP", &(*on, true)),
        TimeChange::TimeZone(zone) => call_asking::<_, ()>(conn, TIMEDATE, TIMEDATE_PATH, TIMEDATE, "SetTimezone", &(zone.as_str(), true)),
    }
}

/// [`apply_time`] on the system bus, then `/pages` as the machine has it
/// now: what was applied, or, on a refusal, what stayed (the switch the
/// person flipped goes back).
pub fn apply_time_on_system_bus(change: &TimeChange) -> (Result<(), String>, Value) {
    let applied = zbus::blocking::Connection::system().map_err(|e| format!("no system bus: {e}")).and_then(|conn| apply_time(&conn, change));
    let mut pages = pages_json();
    if applied.is_ok() {
        pages["datetime"] = change.applied(pages["datetime"].take());
    }
    (applied, pages)
}

fn current_zone() -> String {
    std::fs::read_link("/etc/localtime").ok().and_then(|t| zone_from_link(&t)).or_else(|| std::fs::read_to_string("/etc/timezone").ok().map(|t| t.trim().to_string())).unwrap_or_else(|| "UTC".into())
}

/// `[clock] hours`: `12`, else `24`.
pub fn clock_hours() -> u8 {
    let hours = settings::read_table().get("clock").and_then(|c| c.get("hours")).and_then(|h| h.as_integer());
    if hours == Some(12) { 12 } else { 24 }
}

fn datetime_json() -> Value {
    let zone = current_zone();
    let ntp = Command::new("timedatectl").args(["show", "-p", "NTP", "--value"]).output().ok().map(|o| parse_ntp(&String::from_utf8_lossy(&o.stdout))).unwrap_or(false);
    json!({
        "timeZone": zone,
        "zones": std::fs::read_to_string(ZONE_TAB).map(|t| parse_zones(&t)).unwrap_or_default(),
        "ntp": ntp,
        "clock": clock_hours().to_string(),
    })
}

// ---- the services' actions (#EDE-13) -------------------------------------------

/// A page's `ede_service {domain, action, args}` (or the start menu's power
/// rows) that failed, as `Couldn't <verb> <thing>` (feedback-states.json
/// `errors`): a refused polkit prompt included (#EDE-182).
pub fn service_failed(domain: &str, action: &str, args: &Value) -> (String, String) {
    let on = args.get("on").and_then(Value::as_bool).unwrap_or(true);
    let switch = if on { "turn on" } else { "turn off" };
    let (verb, thing): (&str, String) = match (domain, action) {
        ("power", "suspend") => ("suspend", "the computer".into()),
        ("power", "hibernate") => ("hibernate", "the computer".into()),
        ("power", "reboot") => ("restart", "the computer".into()),
        ("power", "poweroff") => ("shut down", "the computer".into()),
        ("power", "set_profile") => ("change", "the power mode".into()),
        ("network", "wifi_enable") => (switch, "Wi-Fi".into()),
        ("network", "wired_enable") => (switch, "wired networking".into()),
        ("network", "connect") => ("connect to", args.get("ssid").and_then(Value::as_str).filter(|s| !s.is_empty()).unwrap_or("the network").to_string()),
        ("network", "disconnect") => ("disconnect", "the network".into()),
        ("network", "vpn_connect") => ("connect", "the VPN".into()),
        ("network", "vpn_disconnect") => ("disconnect", "the VPN".into()),
        ("bluetooth", "power") => (switch, "Bluetooth".into()),
        ("bluetooth", "connect") => ("connect", "the device".into()),
        ("bluetooth", "disconnect") => ("disconnect", "the device".into()),
        ("bluetooth", "discover") => ("search for", "devices".into()),
        ("sound", "set_volume") => ("change", "the volume".into()),
        ("sound", "mute") => (if on { "mute" } else { "unmute" }, "the sound".into()),
        ("sound", "set_mic_volume") => ("change", "the microphone volume".into()),
        ("sound", "mute_mic") => (if on { "mute" } else { "unmute" }, "the microphone".into()),
        ("sound", "set_default") => ("switch", "the output".into()),
        ("sound", "set_default_source") => ("switch", "the microphone".into()),
        ("disks", "mount") => ("mount", "the drive".into()),
        ("disks", "unmount") => ("unmount", "the drive".into()),
        ("updates", "refresh") => ("check for", "updates".into()),
        ("updates", "upgrade") => ("install", "the updates".into()),
        ("about", "check") => ("run", "the system check".into()),
        _ => ("change", "the setting".into()),
    };
    (verb.to_string(), thing)
}

// ---- desktop entries (autostart, default apps) --------------------------------

/// What a page needs from a `.desktop` file.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DesktopFile {
    pub name: String,
    pub mime: Vec<String>,
    pub hidden: bool,
    pub no_display: bool,
    /// `X-GNOME-Autostart-enabled`, when the file says.
    pub autostart_enabled: Option<bool>,
}

/// The `[Desktop Entry]` group's keys a page reads.
pub fn parse_desktop(text: &str) -> DesktopFile {
    let mut out = DesktopFile::default();
    let mut inside = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            inside = line == "[Desktop Entry]";
            continue;
        }
        if !inside || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else { continue };
        let (key, value) = (key.trim(), value.trim());
        match key {
            "Name" => out.name = value.to_string(),
            "MimeType" => out.mime = value.split(';').filter(|m| !m.is_empty()).map(str::to_string).collect(),
            "Hidden" => out.hidden = value.eq_ignore_ascii_case("true"),
            "NoDisplay" => out.no_display = value.eq_ignore_ascii_case("true"),
            "X-GNOME-Autostart-enabled" => out.autostart_enabled = Some(value.eq_ignore_ascii_case("true")),
            _ => {}
        }
    }
    out
}

fn desktop_files(dir: &Path) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "desktop"))
        .filter_map(|p| Some((p.file_name()?.to_string_lossy().into_owned(), std::fs::read_to_string(&p).ok()?)))
        .collect();
    out.sort();
    out
}

/// The installed applications: `<dir>/applications/*.desktop` of the data
/// directories in order, the first file of a name wins, hidden ones out.
pub fn desktop_entries(data_dirs: &[PathBuf]) -> Vec<(String, DesktopFile)> {
    let mut seen = BTreeMap::new();
    for dir in data_dirs {
        for (id, text) in desktop_files(&dir.join("applications")) {
            seen.entry(id).or_insert_with(|| parse_desktop(&text));
        }
    }
    seen.into_iter().filter(|(_, d)| !d.hidden && !d.no_display && !d.name.is_empty()).collect()
}

/// The autostart entries: the system directories' files, each overridden
/// by the user's file of the same name; `enabled` = not hidden and not
/// switched off; sorted by name.
pub fn autostart_entries(system_dirs: &[PathBuf], user_dir: &Path) -> Vec<Value> {
    let mut files: BTreeMap<String, (DesktopFile, bool)> = BTreeMap::new();
    for dir in system_dirs {
        for (id, text) in desktop_files(dir) {
            files.entry(id).or_insert_with(|| (parse_desktop(&text), false));
        }
    }
    for (id, text) in desktop_files(user_dir) {
        files.insert(id, (parse_desktop(&text), true));
    }
    let mut out: Vec<(String, String, bool, bool)> = files
        .into_iter()
        .filter(|(_, (d, _))| !d.name.is_empty())
        .map(|(id, (d, user))| (d.name.clone(), id, !d.hidden && d.autostart_enabled != Some(false), user))
        .collect();
    out.sort();
    out.into_iter().map(|(name, id, enabled, user)| json!({"id": id, "name": name, "enabled": enabled, "user": user})).collect()
}

/// The file with `Hidden` and `X-GNOME-Autostart-enabled` set for `on`, the
/// other lines kept (added to `[Desktop Entry]` when missing).
pub fn set_enabled(text: &str, on: bool) -> String {
    let (hidden, enabled) = (format!("Hidden={}", !on), format!("X-GNOME-Autostart-enabled={on}"));
    let mut out: Vec<String> = Vec::new();
    let (mut saw_hidden, mut saw_enabled, mut in_entry, mut inserted) = (false, false, false, false);
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            if in_entry && !inserted {
                // Before the blank lines that end the group.
                let mut blanks = Vec::new();
                while out.last().is_some_and(|l| l.trim().is_empty()) {
                    blanks.push(out.pop().unwrap());
                }
                if !saw_hidden {
                    out.push(hidden.clone());
                }
                if !saw_enabled {
                    out.push(enabled.clone());
                }
                out.extend(blanks);
                inserted = true;
            }
            in_entry = trimmed == "[Desktop Entry]";
            out.push(line.to_string());
            continue;
        }
        if in_entry {
            if trimmed.starts_with("Hidden=") {
                saw_hidden = true;
                out.push(hidden.clone());
                continue;
            }
            if trimmed.starts_with("X-GNOME-Autostart-enabled=") {
                saw_enabled = true;
                out.push(enabled.clone());
                continue;
            }
        }
        out.push(line.to_string());
    }
    if !inserted {
        if !in_entry {
            out.push("[Desktop Entry]".into());
        }
        if !saw_hidden {
            out.push(hidden);
        }
        if !saw_enabled {
            out.push(enabled);
        }
    }
    out.join("\n") + "\n"
}

/// Switches an autostart entry: the user's copy (the system file copied
/// into `user_dir` when there is none) gets `Hidden` and
/// `X-GNOME-Autostart-enabled` set.
pub fn autostart_toggle(system_dirs: &[PathBuf], user_dir: &Path, id: &str, on: bool) -> Result<(), String> {
    if id.is_empty() || id.contains('/') || !id.ends_with(".desktop") {
        return Err(format!("{id}: not an autostart entry"));
    }
    let user_file = user_dir.join(id);
    let source = std::fs::read_to_string(&user_file).ok().or_else(|| system_dirs.iter().find_map(|d| std::fs::read_to_string(d.join(id)).ok())).ok_or_else(|| format!("{id}: no such autostart entry"))?;
    std::fs::create_dir_all(user_dir).map_err(|e| e.to_string())?;
    std::fs::write(&user_file, set_enabled(&source, on)).map_err(|e| e.to_string())
}

// ---- default apps: xdg-mime ----------------------------------------------------

/// The roles the Default apps page shows: id, label, the MIME types the
/// role stands for (the first one names the current app).
const ROLES: &[(&str, &str, &[&str])] = &[
    ("browser", "Web browser", &["x-scheme-handler/http", "x-scheme-handler/https", "text/html"]),
    ("mail", "Mail", &["x-scheme-handler/mailto"]),
    ("files", "Files", &["inode/directory"]),
    ("editor", "Text editor", &["text/plain"]),
    ("images", "Images", &["image/png", "image/jpeg"]),
    ("music", "Music", &["audio/mpeg", "audio/flac"]),
    ("video", "Video", &["video/mp4", "video/x-matroska"]),
    ("documents", "Documents", &["application/pdf"]),
];

fn role_mimes(role: &str) -> Option<&'static [&'static str]> {
    ROLES.iter().find(|(id, _, _)| *id == role).map(|(_, _, m)| *m)
}

/// `[Default Applications]` of a `mimeapps.list`: MIME type → the first
/// desktop entry id.
pub fn parse_mimeapps(text: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let mut inside = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            inside = line == "[Default Applications]";
            continue;
        }
        if !inside || line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((mime, apps)) = line.split_once('=') {
            if let Some(first) = apps.split(';').find(|a| !a.is_empty()) {
                out.entry(mime.trim().to_string()).or_insert_with(|| first.trim().to_string());
            }
        }
    }
    out
}

pub fn mimeapps_defaults() -> BTreeMap<String, String> {
    let mut files = vec![config_home().join("mimeapps.list")];
    files.extend(config_dirs().into_iter().map(|d| d.join("mimeapps.list")));
    files.extend(data_dirs().into_iter().map(|d| d.join("applications/mimeapps.list")));
    let mut out = BTreeMap::new();
    for file in files {
        if let Ok(text) = std::fs::read_to_string(&file) {
            for (k, v) in parse_mimeapps(&text) {
                out.entry(k).or_insert(v);
            }
        }
    }
    out
}

/// The Default apps page's roles: each with the apps that handle its MIME
/// types as options (by name) and the current pick when it is one of them.
pub fn default_apps(entries: &[(String, DesktopFile)], defaults: &BTreeMap<String, String>) -> Vec<Value> {
    ROLES
        .iter()
        .map(|(id, label, mimes)| {
            let mut options: Vec<(String, String)> = entries.iter().filter(|(_, d)| d.mime.iter().any(|m| mimes.contains(&m.as_str()))).map(|(id, d)| (d.name.clone(), id.clone())).collect();
            options.sort();
            let current = defaults.get(mimes[0]).filter(|app| options.iter().any(|(_, id)| id == *app)).cloned().unwrap_or_default();
            json!({
                "id": id,
                "label": label,
                "value": current,
                "options": options.into_iter().map(|(label, value)| json!({"label": label, "value": value})).collect::<Vec<_>>(),
            })
        })
        .collect()
}

// ---- read-only pages -----------------------------------------------------------

/// The compositor lists at least four workspaces and at most nine, growing
/// as windows are parked, and Super+Ctrl+Left/Right wrap around
/// (`input.rs` `rem_euclid`); no key changes either, so the page reads.
fn workspaces_json() -> Value {
    json!({"listedText": "4", "maxText": "9", "wrapText": "On"})
}

// ---- mouse and touchpad (#AOS-15) -------------------------------------------

/// What is plugged in, as the compositor last said ([`set_pointers`]).
static POINTERS: Mutex<ede_protocol::PointerDevices> = Mutex::new(ede_protocol::PointerDevices { mouse: None, touchpad: None });

/// The compositor's answer, asked whenever Settings shows.
pub fn set_pointers(devices: ede_protocol::PointerDevices) {
    *POINTERS.lock().unwrap_or_else(|p| p.into_inner()) = devices;
}

/// The page's Slider (0 to 100, 50 the device's own speed) as libinput's -1 to 1.
fn speed_of(slider: f64) -> f64 {
    ((slider.clamp(0.0, 100.0) - 50.0) * 2.0).round() / 100.0
}

fn slider_of(speed: f64) -> i64 {
    (speed.clamp(-1.0, 1.0) * 50.0 + 50.0).round() as i64
}

/// `ede_settings {page: mouse|touchpad}` as the file's value; `None` = the
/// key goes, the device's own again.
fn pointer_value(page: &str, key: &str, value: &Value) -> Result<Option<toml::Value>, String> {
    match key {
        "speed" => {
            let speed = speed_of(value.as_f64().ok_or("speed is a number")?);
            Ok((speed != 0.0).then_some(toml::Value::Float(speed)))
        }
        "natural_scroll" => Ok(Some(toml::Value::Boolean(value.as_bool().ok_or("natural_scroll is a boolean")?))),
        "tap" if page == "touchpad" => Ok(Some(toml::Value::Boolean(value.as_bool().ok_or("tap is a boolean")?))),
        "scroll" if page == "touchpad" => {
            let method = value.as_str().filter(|m| ede_protocol::SCROLL_METHODS.contains(m)).ok_or("scroll is a way to scroll")?;
            Ok(Some(toml::Value::String(method.into())))
        }
        other => Err(format!("{other}: no such {page} key")),
    }
}

/// Mouse and Touchpad: the mouse's settings always (one plugged in later
/// takes them), a touchpad's where there is one, and of those what it can do.
pub fn pointer_json(table: &toml::Table, devices: &ede_protocol::PointerDevices) -> Value {
    let none = ede_protocol::PointerDevice::default();
    let one = |section: &str, device: &ede_protocol::PointerDevice| {
        let kept = |key: &str| table.get(section).and_then(|t| t.get(key));
        let speed = kept("speed").and_then(|v| v.as_float().or_else(|| v.as_integer().map(|i| i as f64))).unwrap_or(0.0);
        let slider = slider_of(speed);
        json!({
            "speed": slider,
            "speedText": if slider == 50 { "Default".to_string() } else { slider.to_string() },
            "natural_scroll": kept("natural_scroll").and_then(|v| v.as_bool()).or(device.natural_scroll).unwrap_or(false),
            "tap": kept("tap").and_then(|v| v.as_bool()).or(device.tap).unwrap_or(false),
            "canTap": device.tap.is_some(),
            "scroll": kept("scroll").and_then(|v| v.as_str()).filter(|m| device.scroll.iter().any(|d| d == m)).or(device.scroll.first().map(String::as_str)).unwrap_or(""),
            "canChooseScroll": device.scroll.len() > 1,
        })
    };
    json!({
        "mouse": one("mouse", devices.mouse.as_ref().unwrap_or(&none)),
        "touchpad": one("touchpad", devices.touchpad.as_ref().unwrap_or(&none)),
        "hasTouchpad": devices.touchpad.is_some(),
    })
}

// ---- the demo -----------------------------------------------------------------------

fn demo_pages() -> Value {
    let layouts = parse_layouts("! layout\n  us              English (US)\n  gb              English (UK)\n  de              German\n  ch              German (Switzerland)\n  fr              French\n  es              Spanish\n  it              Italian\n  nl              Dutch\n  se              Swedish\n  pl              Polish\n  jp              Japanese\n\n! variant\n");
    let zones = parse_zones("#codes\tcoords\tTZ\tcomments\nAT\t+4813+01620\tEurope/Vienna\nDE\t+5230+01322\tEurope/Berlin\nGB\t+513030-0000731\tEurope/London\nUS\t+404251-0740023\tAmerica/New_York\nUS\t+340308-1181434\tAmerica/Los_Angeles\nJP\t+353916+1394441\tAsia/Tokyo\nAU\t-3352+15113\tAustralia/Sydney\n");
    json!({
        "keyboard": {"layouts": layouts},
        "datetime": {"timeZone": "Europe/Vienna", "zones": zones, "ntp": true, "clock": "24"},
        "startup": {"entries": [
            {"id": "at-spi-dbus-bus.desktop", "name": "AT-SPI D-Bus Bus", "enabled": true, "user": false},
            {"id": "nm-applet.desktop", "name": "Network", "enabled": true, "user": false},
            {"id": "xdg-user-dirs.desktop", "name": "User folders update", "enabled": false, "user": true}
        ]},
        "defaults": {"roles": [
            {"id": "browser", "label": "Web browser", "value": "firefox.desktop", "options": [{"label": "Chromium", "value": "chromium.desktop"}, {"label": "Firefox", "value": "firefox.desktop"}]},
            {"id": "mail", "label": "Mail", "value": "thunderbird.desktop", "options": [{"label": "Thunderbird", "value": "thunderbird.desktop"}]},
            {"id": "files", "label": "Files", "value": "nemo.desktop", "options": [{"label": "Files", "value": "nemo.desktop"}]},
            {"id": "editor", "label": "Text editor", "value": "org.gnome.TextEditor.desktop", "options": [{"label": "Text Editor", "value": "org.gnome.TextEditor.desktop"}, {"label": "Vim", "value": "vim.desktop"}]},
            {"id": "images", "label": "Images", "value": "", "options": [{"label": "Image Viewer", "value": "org.gnome.Loupe.desktop"}]},
            {"id": "music", "label": "Music", "value": "", "options": []},
            {"id": "video", "label": "Video", "value": "", "options": [{"label": "Celluloid", "value": "io.github.celluloid_player.Celluloid.desktop"}]},
            {"id": "documents", "label": "Documents", "value": "org.gnome.Evince.desktop", "options": [{"label": "Document Viewer", "value": "org.gnome.Evince.desktop"}]}
        ]},
        "workspaces": workspaces_json(),
        "windows": windows_json(&toml::Table::new()),
        "pointer": pointer_json(&toml::Table::new(), &ede_protocol::PointerDevices {
            mouse: Some(ede_protocol::PointerDevice { natural_scroll: Some(false), ..Default::default() }),
            touchpad: Some(ede_protocol::PointerDevice { natural_scroll: Some(true), tap: Some(true), scroll: vec!["two-finger".into(), "edge".into()] }),
        }),
        "themes": {"accent": "default", "accents": crate::accent::options()},
        "hotcorners": hot_corners_json(&toml::Table::new()),
        "screensaver": screensaver_json(&toml::Table::new()),
        "effects": effects_json(&toml::Table::new()),
        "accessibility": accessibility_json(&toml::Table::new()),
        "zoom": zoom_json(&toml::Table::new()),
        "inputMethod": input_method_json(Some(InputMethod::Fcitx5), |_| true, |_| true),
        "color": color_json(&[screen("HEADLESS-1", "arcOS (headless)", true), screen("DP-1", "LG HDR 4K", true)], &toml::from_str("[[outputs]]\nname = \"DP-1\"\ncolor_profile = \"/D65\"").unwrap_or_default(), &[("/D65".into(), "D65".into())]),
        "applets": crate::applets::Applets::default().page_json(&[]),
        "privacy": privacy_json(ede_protocol::ScreenPermission { allowed: Some(true) }),
        "users": {"list": parse_users("root:x:0:0:root:/root:/bin/bash\ndanny:x:1000:1000:Danny,,,:/home/danny:/bin/bash\nguest:x:1001:1001:Guest:/home/guest:/bin/bash\nnobody:x:65534:65534:nobody:/nonexistent:/usr/sbin/nologin\n")},
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_screen_offers_the_profiles_and_a_deleted_one_is_none() {
        let t: toml::Table = toml::from_str("[[outputs]]\nname = \"DP-1\"\ncolor_profile = \"/a.icc\"\n[[outputs]]\nname = \"DP-2\"\ncolor_profile = \"/gone.icc\"").unwrap();
        let page = color_json(&[screen("DP-1", "One", true), screen("DP-2", "Two", false)], &t, &[("/a.icc".into(), "A".into())]);
        assert_eq!(page["screens"][0], json!({"name": "DP-1", "label": "One", "takes": true, "use": "/a.icc", "options": [{"label": "None", "value": "none"}, {"label": "A", "value": "/a.icc"}]}));
        assert_eq!((&page["screens"][1]["use"], &page["screens"][1]["takes"], &page["any"]), (&json!("none"), &json!(false), &json!(true)));
        assert_eq!(color_json(&[screen("DP-2", "Two", false)], &t, &[])["any"], false);
    }

    #[test]
    fn two_screens_of_one_make_are_told_apart() {
        let labels = |screens| color_screens(screens).into_iter().map(|s| s.label).collect::<Vec<_>>();
        assert_eq!(labels(vec![screen("DP-2", "LG HDR 4K", true), screen("DP-1", "LG HDR 4K", true), screen("eDP-1", "AUO", true)]), ["LG HDR 4K (DP-1)", "LG HDR 4K (DP-2)", "AUO"]);
    }

    #[test]
    fn a_profile_named_by_hand_is_listed_while_it_can_be_used() {
        let dir = tempfile::tempdir().unwrap();
        let at = |name: &str| dir.path().join(name);
        std::fs::write(at("hand.icc"), icc(true)).unwrap();
        std::fs::write(at("plain.icc"), icc(false)).unwrap();
        let listed = (PathBuf::from("/a.icc"), color::Profile { name: "A".into(), ..color::read(&at("hand.icc")).unwrap() });
        let t = |name: &str| toml::from_str::<toml::Table>(&format!("[[outputs]]\nname = \"DP-1\"\ncolor_profile = {:?}", at(name))).unwrap();
        let used = |name: &str| {
            let profiles = color_profiles(vec![listed.clone()], &t(name));
            (profiles.len(), color_json(&[screen("DP-1", "One", true)], &t(name), &profiles)["screens"][0]["use"].clone())
        };
        assert_eq!(used("hand.icc"), (2, json!(at("hand.icc"))));
        assert_eq!(used("plain.icc"), (1, json!("none")));
        assert_eq!(used("gone.icc"), (1, json!("none")));
    }

    /// A screen profile with these tags' bytes: one straight `vcgt`, or none.
    fn icc(calibrated: bool) -> Vec<u8> {
        let mut b = vec![0; 128];
        b[12..20].copy_from_slice(b"mntrRGB ");
        b[36..40].copy_from_slice(b"acsp");
        b.extend([&1u32.to_be_bytes()[..], if calibrated { b"vcgt" } else { b"none" }, &144u32.to_be_bytes(), &22u32.to_be_bytes(), b"vcgt\0\0\0\0\0\0\0\0"].concat());
        b.extend([1u16, 2, 2, 0, 65535].into_iter().flat_map(u16::to_be_bytes));
        b
    }

    #[test]
    fn an_added_profile_is_copied_once_and_a_useless_one_refused() {
        let dir = tempfile::tempdir().unwrap();
        let (from, folder) = (dir.path().join("my.icm"), dir.path().join("icc"));
        std::fs::write(&from, icc(false)).unwrap();
        assert!(add_color_profile(&from, &folder).unwrap_err().contains("no calibration"));
        std::fs::write(&from, "text").unwrap();
        assert!(add_color_profile(&from, &folder).is_err());
        assert!(!folder.exists(), "nothing was written");
        std::fs::write(&from, icc(true)).unwrap();
        add_color_profile(&from, &folder).unwrap();
        add_color_profile(&from, &folder).unwrap();
        // Another one of the same name goes beside it.
        std::fs::write(&from, [icc(true), vec![0]].concat()).unwrap();
        add_color_profile(&from, &folder).unwrap();
        let mut names: Vec<_> = std::fs::read_dir(&folder).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        assert_eq!(names, ["my-2.icc", "my.icc"]);
        assert_eq!(color::installed(&[folder]).len(), 2);
    }

    #[test]
    fn effects_are_on_until_switched_off() {
        assert_eq!(effects_json(&toml::Table::new()), json!({"animations": true, "window_shadows": true}));
        assert_eq!(effects_json(&"[effects]\nanimations = false".parse().unwrap()), json!({"animations": false, "window_shadows": true}));
        assert_eq!(config_change("effects", "window_shadows", &json!(false)).unwrap(), json!({"effects": {"window_shadows": false}}));
        assert!(config_change("effects", "other", &json!(false)).is_err());
    }

    #[test]
    fn accessibility_is_off_until_switched_on() {
        let all = accessibility_json(&toml::Table::new());
        assert!(all.as_object().unwrap().iter().all(|(k, v)| if k.ends_with("_delay") { *v == 300 } else { *v == false }));
        assert_eq!(accessibility_json(&"[accessibility]\nsticky_keys = true\nslow_delay = 500".parse().unwrap())["slow_delay"], 500);
        for key in all.as_object().unwrap().keys() {
            let value = if key.ends_with("_delay") { json!(200.0) } else { json!(true) };
            assert!(config_change("accessibility", key, &value).is_ok(), "{key}");
        }
    }

    #[test]
    fn the_magnifier_is_off_at_200_percent() {
        assert_eq!(zoom_json(&toml::Table::new()), json!({"enabled": false, "percent": 200}));
        assert_eq!(zoom_json(&"[zoom]\nenabled = true\npercent = 350".parse().unwrap()), json!({"enabled": true, "percent": 350}));
        assert_eq!(config_change("zoom", "percent", &json!(300.0)).unwrap(), json!({"zoom": {"percent": 300}}));
        assert!(config_change("zoom", "enabled", &json!(true)).is_ok());
    }

    #[test]
    fn the_installed_input_methods_are_offered() {
        let page = input_method_json(Some(InputMethod::Ibus), |m| m == InputMethod::Ibus, |_| true);
        assert_eq!((page["use"].as_str(), page["settings"].as_str()), (Some("ibus"), Some("ibus-setup")));
        assert_eq!(page["options"].as_array().unwrap().len(), 2);
        let gone = input_method_json(Some(InputMethod::Fcitx5), |_| false, |_| true);
        assert_eq!((gone["use"].as_str(), gone["any"].as_bool(), gone["settings"].as_str()), (Some("none"), Some(false), Some("")));
    }

    /// #AOS-15: 50 is the device's own speed, and is no key in the file.
    #[test]
    fn a_pointers_speed_is_a_slider_and_what_a_touchpad_cannot_do_is_not_there() {
        assert_eq!([speed_of(0.0), speed_of(50.0), speed_of(63.0), speed_of(100.0)], [-1.0, 0.0, 0.26, 1.0]);
        for slider in 0..=100 {
            assert_eq!(slider_of(speed_of(slider as f64)), slider);
        }
        assert_eq!(pointer_value("mouse", "speed", &json!(50.0)), Ok(None));
        assert_eq!(pointer_value("touchpad", "speed", &json!(75)), Ok(Some(toml::Value::Float(0.5))));
        assert_eq!(pointer_value("touchpad", "scroll", &json!("edge")), Ok(Some(toml::Value::String("edge".into()))));
        assert!(pointer_value("touchpad", "scroll", &json!("three")).is_err());

        let table: toml::Table = "[mouse]\nspeed = -0.27\n[touchpad]\nscroll = \"edge\"\n".parse().unwrap();
        let none = pointer_json(&table, &Default::default());
        assert_eq!((none["hasTouchpad"].clone(), none["mouse"]["speed"].clone(), none["mouse"]["natural_scroll"].clone()), (json!(false), json!(37), json!(false)));
        let pad = ede_protocol::PointerDevice { natural_scroll: Some(false), tap: Some(true), scroll: vec!["two-finger".into()] };
        let one = pointer_json(&table, &ede_protocol::PointerDevices { mouse: None, touchpad: Some(pad) });
        assert_eq!(one["touchpad"], json!({"speed": 50, "speedText": "Default", "natural_scroll": false, "tap": true, "canTap": true, "scroll": "two-finger", "canChooseScroll": false}));
    }

    #[test]
    fn layouts_come_from_the_lst_block_sorted_by_name() {
        let layouts = parse_layouts("! model\n  pc105           Generic 105-key PC\n\n! layout\n  us              English (US)\n  de              German\n  al              Albanian\n\n! variant\n  nodeadkeys      de: German (no dead keys)\n");
        assert_eq!(layouts, vec![json!({"label": "Albanian", "value": "al"}), json!({"label": "English (US)", "value": "us"}), json!({"label": "German", "value": "de"})]);
    }

    #[test]
    fn zones_and_the_link_target() {
        let zones = parse_zones("# comment\nAT\t+4813+01620\tEurope/Vienna\nUS\t+404251-0740023\tAmerica/New_York\tEastern (most areas)\nAT\t+4813+01620\tEurope/Vienna\n");
        assert_eq!(zones, vec![json!({"label": "America/New York", "value": "America/New_York"}), json!({"label": "Europe/Vienna", "value": "Europe/Vienna"})]);
        assert_eq!(zone_from_link(Path::new("/usr/share/zoneinfo/Europe/Berlin")).as_deref(), Some("Europe/Berlin"));
        assert_eq!(zone_from_link(Path::new("../usr/share/zoneinfo/posix/UTC")).as_deref(), Some("UTC"));
        assert_eq!(zone_from_link(Path::new("/etc/localtime")), None);
        assert!(parse_ntp("yes\n") && !parse_ntp("no"));
        assert_eq!(time_change("timeZone", &json!("Europe/Vienna"), "UTC").unwrap(), Some(TimeChange::TimeZone("Europe/Vienna".into())));
        assert_eq!(time_change("timeZone", &json!("Europe/Vienna"), "Europe/Vienna").unwrap(), None, "the picker's open and close");
        assert_eq!(time_change("ntp", &json!(false), "UTC").unwrap(), Some(TimeChange::Ntp(false)));
        assert!(time_change("timeZone", &json!("../etc"), "UTC").is_err());
        assert!(time_change("ntp", &json!("yes"), "UTC").is_err());
        assert!(time_change("clock", &json!("12-hour"), "UTC").is_err());
        assert_eq!(TimeChange::Ntp(true).applied(json!({"ntp": false, "timeZone": "UTC"})), json!({"ntp": true, "timeZone": "UTC"}));
        assert_eq!(TimeChange::TimeZone("Asia/Tokyo".into()).applied(json!({"ntp": true, "timeZone": "UTC"})), json!({"ntp": true, "timeZone": "Asia/Tokyo"}));
    }

    /// #EDE-182: the UI thread never waits for timedated: `handle` names
    /// the change and the shell applies it off the main loop.
    #[test]
    fn a_date_and_time_change_is_handed_back_never_run_on_the_ui_thread() {
        assert_eq!(handle(&json!({"page": "datetime", "key": "ntp", "value": true})), Ok(Handled::Asks(TimeChange::Ntp(true))));
        assert!(handle(&json!({"page": "datetime", "key": "ntp", "value": "on"})).is_err());
    }

    /// The failed action's words per service action (#EDE-182: a refused
    /// prompt on the Power page toasts too).
    #[test]
    fn a_failed_service_action_names_what_it_tried() {
        let words = |service: &str, action: &str, args: Value| {
            let (verb, thing) = service_failed(service, action, &args);
            domain::action_error::title(&verb, &thing)
        };
        assert_eq!(words("power", "reboot", json!({})), "Couldn't restart the computer");
        assert_eq!(words("power", "poweroff", json!({})), "Couldn't shut down the computer");
        assert_eq!(words("network", "wifi_enable", json!({"on": false})), "Couldn't turn off Wi-Fi");
        assert_eq!(words("network", "connect", json!({"ssid": "Home"})), "Couldn't connect to Home");
        assert_eq!(words("bluetooth", "power", json!({"on": true})), "Couldn't turn on Bluetooth");
        assert_eq!(words("updates", "upgrade", json!({})), "Couldn't install the updates");
        assert_eq!(words("printers", "anything", json!({})), "Couldn't change the setting");
        assert_eq!(TimeChange::Ntp(true).failed(), ("turn on", "automatic time"));
        assert_eq!(TimeChange::TimeZone("UTC".into()).failed(), ("change", "the time zone"));
    }

    #[test]
    fn config_changes_are_typed_and_coerced() {
        assert_eq!(config_change("windows", "snap_threshold", &json!(12.0)).unwrap(), json!({"windows": {"snap_threshold": 12}}));
        assert_eq!(config_change("windows", "edge_tiling", &json!(false)).unwrap(), json!({"windows": {"edge_tiling": false}}));
        assert_eq!(config_change("keyboard", "layout", &json!("de")).unwrap(), json!({"keyboard": {"layout": "de"}}));
        assert!(config_change("windows", "tap_to_click", &json!(true)).is_err(), "not a compositor key");
        assert!(config_change("keyboard", "repeat_rate", &json!("fast")).is_err());
        let mut t = toml::Table::new();
        t.insert("windows".into(), toml::Value::Table([("snap_threshold".to_string(), toml::Value::Integer(4)), ("edge_tiling".to_string(), toml::Value::Boolean(false))].into_iter().collect()));
        let w = windows_json(&t);
        assert_eq!((w["snap_threshold"].as_i64(), w["edge_tiling"].as_bool(), w["panel_margin"].as_i64()), (Some(4), Some(false), Some(10)));
    }

    #[test]
    fn desktop_files_parse_and_autostart_toggles() {
        let dir = tempfile::tempdir().unwrap();
        let (system, user) = (dir.path().join("etc/xdg/autostart"), dir.path().join("home/autostart"));
        std::fs::create_dir_all(&system).unwrap();
        std::fs::write(system.join("nm-applet.desktop"), "[Desktop Entry]\nName=Network\nExec=nm-applet\n").unwrap();
        std::fs::write(system.join("hidden.desktop"), "[Desktop Entry]\nName=Hidden\nHidden=true\n").unwrap();
        std::fs::write(system.join("nameless.desktop"), "[Desktop Entry]\nExec=x\n").unwrap();
        let entries = autostart_entries(&[system.clone()], &user);
        assert_eq!(entries, vec![json!({"id": "hidden.desktop", "name": "Hidden", "enabled": false, "user": false}), json!({"id": "nm-applet.desktop", "name": "Network", "enabled": true, "user": false})]);
        autostart_toggle(&[system.clone()], &user, "nm-applet.desktop", false).unwrap();
        let text = std::fs::read_to_string(user.join("nm-applet.desktop")).unwrap();
        assert_eq!(text, "[Desktop Entry]\nName=Network\nExec=nm-applet\nHidden=true\nX-GNOME-Autostart-enabled=false\n");
        assert_eq!(autostart_entries(&[system.clone()], &user)[1], json!({"id": "nm-applet.desktop", "name": "Network", "enabled": false, "user": true}));
        autostart_toggle(&[system.clone()], &user, "nm-applet.desktop", true).unwrap();
        let text = std::fs::read_to_string(user.join("nm-applet.desktop")).unwrap();
        assert_eq!(text, "[Desktop Entry]\nName=Network\nExec=nm-applet\nHidden=false\nX-GNOME-Autostart-enabled=true\n");
        assert!(autostart_toggle(&[system.clone()], &user, "missing.desktop", true).is_err());
        assert!(autostart_toggle(&[system], &user, "../x.desktop", true).is_err());
        assert_eq!(set_enabled("[Desktop Entry]\nName=A\nHidden=true\n\n[Desktop Action x]\nName=B\n", true), "[Desktop Entry]\nName=A\nHidden=false\nX-GNOME-Autostart-enabled=true\n\n[Desktop Action x]\nName=B\n");
        let d = parse_desktop("[Desktop Entry]\nName=Firefox\nMimeType=text/html;x-scheme-handler/http;\nNoDisplay=false\n[Desktop Action new]\nName=New window\n");
        assert_eq!(d, DesktopFile { name: "Firefox".into(), mime: vec!["text/html".into(), "x-scheme-handler/http".into()], ..Default::default() });
    }

    #[test]
    fn default_apps_match_roles_by_mime() {
        let dir = tempfile::tempdir().unwrap();
        let apps = dir.path().join("share/applications");
        std::fs::create_dir_all(&apps).unwrap();
        std::fs::write(apps.join("firefox.desktop"), "[Desktop Entry]\nName=Firefox\nMimeType=text/html;x-scheme-handler/http;x-scheme-handler/https;\n").unwrap();
        std::fs::write(apps.join("chromium.desktop"), "[Desktop Entry]\nName=Chromium\nMimeType=x-scheme-handler/http;\n").unwrap();
        std::fs::write(apps.join("nemo.desktop"), "[Desktop Entry]\nName=Files\nMimeType=inode/directory;\n").unwrap();
        std::fs::write(apps.join("ghost.desktop"), "[Desktop Entry]\nName=Ghost\nNoDisplay=true\nMimeType=inode/directory;\n").unwrap();
        let entries = desktop_entries(&[dir.path().join("share")]);
        assert_eq!(entries.iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>(), ["chromium.desktop", "firefox.desktop", "nemo.desktop"]);
        let defaults = parse_mimeapps("[Added Associations]\ntext/html=x.desktop;\n[Default Applications]\nx-scheme-handler/http=chromium.desktop;firefox.desktop\ninode/directory=gone.desktop\n");
        let roles = default_apps(&entries, &defaults);
        assert_eq!(roles[0]["id"], "browser");
        assert_eq!(roles[0]["value"], "chromium.desktop");
        assert_eq!(roles[0]["options"], json!([{"label": "Chromium", "value": "chromium.desktop"}, {"label": "Firefox", "value": "firefox.desktop"}]));
        assert_eq!(roles[2]["value"], "", "a default that is not installed shows no pick");
        assert_eq!(roles[2]["options"], json!([{"label": "Files", "value": "nemo.desktop"}]));
        assert_eq!(role_mimes("mail"), Some(&["x-scheme-handler/mailto"][..]));
    }

    #[test]
    fn hot_corners_screensaver_and_users_read_as_cinnamon_shows_them() {
        let t: toml::Table = "[hot_corners]\nlayout = [\"expo:true:0\", \"scale:false:0\", \"xdg-open http://x:8080:true:0\", \"desktop:false:250\"]\n".parse().unwrap();
        let h = hot_corners_json(&t);
        assert_eq!(h["corners"][0]["value"], "expo");
        assert_eq!(h["corners"][1]["value"], "off");
        assert_eq!(h["corners"][2]["value"], "xdg-open http://x:8080", "a hand-written command is offered as itself");
        assert_eq!(h["corners"][2]["options"].as_array().unwrap().len(), 5);
        assert_eq!(corner_set("desktop:false:250", "scale"), "scale:true:250", "the delay stays");
        assert_eq!(corner_set("expo:true:0", "off"), "expo:false:0", "off keeps the action");
        assert_eq!(hot_corners_json(&toml::Table::new())["corners"][3]["value"], "off", "all off by default");
        let s = screensaver_json(&"[idle]\nlock_after = 420\n".parse().unwrap());
        assert_eq!((s["lockAfter"].as_str(), s["onSuspend"].as_bool()), (Some("420"), Some(true)));
        assert!(s["options"].as_array().unwrap().iter().any(|o| o["label"] == "7 minutes"));
        assert_eq!(screensaver_json(&toml::Table::new())["options"][0]["label"], "Never");
        let users = parse_users("root:x:0:0:root:/root:/bin/bash\nana:x:1001:1001:Ana Lu,,,:/home/ana:/bin/bash\nbob:x:1000:1000::/home/bob:/bin/zsh\nsvc:x:1002:1002::/:/usr/sbin/nologin\n");
        assert_eq!(users, vec![json!({"name": "Ana Lu", "login": "ana"}), json!({"name": "bob", "login": "bob"})]);
    }

    #[test]
    fn the_demo_carries_every_page_and_the_read_only_ones_refuse_writes() {
        let pages = demo_pages();
        for page in ["keyboard", "datetime", "startup", "defaults", "workspaces", "windows", "pointer", "themes"] {
            assert!(pages[page].is_object(), "{page}");
        }
        assert_eq!(pages["keyboard"]["layouts"][0]["label"], "Dutch");
        assert!(handle(&json!({"page": "mouse", "key": "tap", "value": true})).is_err(), "a mouse has nothing to tap");
        assert!(handle(&json!({"page": "workspaces", "key": "count", "value": 6})).is_err());
        assert!(handle(&json!({"page": "windows"})).is_err(), "a key is required");
    }
}

/// timedated's stand-in on a dbus-daemon of the test's own (never the
/// machine's system bus): each call as `(method, argument, whether the
/// message allowed interactive authorization, its `interactive`
/// argument)`, answered as the test says (#EDE-182).
#[cfg(test)]
pub(crate) mod fake_timedated {
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use crate::dbus::private_bus::PrivateBus;

    /// How timedated answers.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub enum Answer {
        /// Applied.
        Takes,
        /// Applied after the person took `Duration` at the prompt.
        TakesAfter(Duration),
        /// The person cancelled the prompt (or gave up on the password):
        /// polkit says no, systemd answers `AccessDenied`.
        Cancelled,
        /// Refused for another reason (no NTP service on the machine).
        Fails,
    }

    pub type Heard = Arc<Mutex<Vec<(String, String, bool, bool)>>>;

    struct Timedated {
        answer: Answer,
        heard: Heard,
    }

    impl Timedated {
        async fn answer(&self, method: &str, arg: String, header: &zbus::message::Header<'_>, interactive: bool) -> zbus::fdo::Result<()> {
            let asked = header.primary().flags().contains(zbus::message::Flags::AllowInteractiveAuth);
            self.heard.lock().unwrap().push((method.to_string(), arg.clone(), asked, interactive));
            match self.answer {
                Answer::Takes => Ok(()),
                Answer::TakesAfter(wait) => {
                    blocking::unblock(move || std::thread::sleep(wait)).await;
                    Ok(())
                }
                Answer::Cancelled => Err(zbus::fdo::Error::AccessDenied("Permission denied".into())),
                Answer::Fails if method == "SetNTP" => Err(zbus::fdo::Error::Failed("NTP not supported".into())),
                Answer::Fails => Err(zbus::fdo::Error::InvalidArgs(format!("Invalid or not installed time zone '{arg}'"))),
            }
        }
    }

    #[zbus::interface(name = "org.freedesktop.timedate1")]
    impl Timedated {
        #[zbus(name = "SetNTP")]
        async fn set_ntp(&self, #[zbus(header)] header: zbus::message::Header<'_>, use_ntp: bool, interactive: bool) -> zbus::fdo::Result<()> {
            self.answer("SetNTP", use_ntp.to_string(), &header, interactive).await
        }

        async fn set_timezone(&self, #[zbus(header)] header: zbus::message::Header<'_>, timezone: String, interactive: bool) -> zbus::fdo::Result<()> {
            self.answer("SetTimezone", timezone, &header, interactive).await
        }
    }

    /// The bus, the daemon's connection (keep it) and the client's.
    pub fn serve(answer: Answer) -> (PrivateBus, zbus::blocking::Connection, zbus::blocking::Connection, Heard) {
        let bus = PrivateBus::start();
        let heard = Heard::default();
        let daemon = bus.builder().unwrap().name("org.freedesktop.timedate1").unwrap().serve_at("/org/freedesktop/timedate1", Timedated { answer, heard: heard.clone() }).unwrap().build().unwrap();
        let client = bus.builder().unwrap().build().unwrap();
        (bus, daemon, client, heard)
    }
}

#[cfg(test)]
mod timedated_calls {
    use std::time::{Duration, Instant};

    use super::fake_timedated::{serve, Answer};
    use super::*;

    fn heard(method: &str, arg: &str) -> (String, String, bool, bool) {
        (method.to_string(), arg.to_string(), true, true)
    }

    /// Every call lets polkit ask: the flag on the message and timedated's
    /// own `interactive` argument (`timedatectl` without a terminal sent
    /// neither, so timedated refused without a prompt).
    #[test]
    fn each_call_allows_interactive_authorization() {
        let (_bus, _daemon, client, calls) = serve(Answer::Takes);
        assert_eq!(apply_time(&client, &TimeChange::Ntp(true)), Ok(()));
        assert_eq!(apply_time(&client, &TimeChange::Ntp(false)), Ok(()));
        assert_eq!(apply_time(&client, &TimeChange::TimeZone("Europe/Vienna".into())), Ok(()));
        assert_eq!(*calls.lock().unwrap(), vec![heard("SetNTP", "true"), heard("SetNTP", "false"), heard("SetTimezone", "Europe/Vienna")]);
    }

    /// The call waits for as long as the prompt is open (no timeout cuts
    /// the person short).
    #[test]
    fn a_call_waits_while_the_prompt_is_open() {
        let (_bus, _daemon, client, calls) = serve(Answer::TakesAfter(Duration::from_millis(1500)));
        let started = Instant::now();
        assert_eq!(apply_time(&client, &TimeChange::Ntp(true)), Ok(()));
        assert!(started.elapsed() >= Duration::from_millis(1500), "{:?}", started.elapsed());
        assert_eq!(calls.lock().unwrap().len(), 1);
    }

    /// A cancelled prompt and any other refusal come back as timedated's
    /// sentence, for the failed action's toast.
    #[test]
    fn a_cancelled_prompt_and_a_failure_come_back_as_the_daemons_sentence() {
        let (_bus, _daemon, client, calls) = serve(Answer::Cancelled);
        assert_eq!(apply_time(&client, &TimeChange::Ntp(true)), Err("Permission denied".into()));
        assert_eq!(*calls.lock().unwrap(), vec![heard("SetNTP", "true")]);
        let (_bus, _daemon, client, _) = serve(Answer::Fails);
        assert_eq!(apply_time(&client, &TimeChange::TimeZone("Asia/Tokyo".into())), Err("Invalid or not installed time zone 'Asia/Tokyo'".into()));
        assert_eq!(apply_time(&client, &TimeChange::Ntp(true)), Err("NTP not supported".into()));
    }
}

//! #EDE-327: System Settings → Privacy's switch for the Exponential CLI's
//! screen permission, and the processes that hold the screen now
//! (`/privacy/screen`, ede-protocol's `screen_permission`). The shell holds
//! the root grant, so whatever a shell document does with
//! `ede_screen_permission` counts as the person. Shell documents are
//! editable, by the person and by the desktop's own agent (`shell_edit`): a
//! document written that way could carry a switch trusting the CLI again.
//! Root keeps the switch (`ede_protocol::screen`: Off is free, On asks the
//! person's password through pkexec every time), and on top the function is
//! honoured ([`may_set`]) only from the `settings`
//! document whose compiled form is exactly the factory one compiled into
//! this binary ([`uicore_docs`]); an edited copy, another document (even one
//! listing the function) or an unloaded one is refused. The binary is the
//! reference, never a file or a flag the person's directory could carry
//! (#EDE-316's `person_only`).

use ede_protocol::{GrantsRead, Permission, ScreenGrant, ScreenHolder, ScreenHow, ScreenPermission, ScreenRefused};
use serde_json::{json, Value};

/// #EDE-359: the copy Settings › Computer Use renders, and nothing else
/// (`packages/ede/fixtures/screen-permissions.json`).
fn copy() -> &'static Value {
    static COPY: std::sync::OnceLock<Value> = std::sync::OnceLock::new();
    COPY.get_or_init(|| serde_json::from_str(include_str!("../../../../../packages/ede/fixtures/screen-permissions.json")).expect("screen-permissions.json"))
}

/// #EDE-359: `copy.stopScope` of `packages/uicore/fixtures/spaces.json`
/// (#EDE-340): the line at the head of the permissions group; none while
/// the fixture does not carry it.
pub fn stop_scope() -> Option<String> {
    static SPACES: std::sync::OnceLock<Value> = std::sync::OnceLock::new();
    let spaces = SPACES.get_or_init(|| serde_json::from_str(include_str!("../../../../../packages/uicore/fixtures/spaces.json")).unwrap_or(Value::Null));
    spaces["copy"]["stopScope"].as_str().map(String::from)
}

/// The server whose CLI is named "Exponential" alone (M5).
const DEFAULT_HOST: &str = "app.exponential.at";

/// The app's name as the prompt named it: "Exponential" on the default
/// server, else `prompt.appWithHost` with its host.
pub fn app_name(host: Option<&str>) -> String {
    match host {
        Some(host) if host != DEFAULT_HOST => copy()["prompt"]["appWithHost"].as_str().unwrap_or_default().replace("{host}", host),
        _ => "Exponential".to_string(),
    }
}

/// The line under the app's name: `prompt.account` with its address, else
/// `prompt.accountUnknown` while another CLI identity holds a grant, else
/// none.
pub fn account_line(email: Option<&str>, others_granted: bool) -> Option<String> {
    match email {
        Some(email) => Some(copy()["prompt"]["account"].as_str().unwrap_or_default().replace("{email}", email)),
        None if others_granted => copy()["prompt"]["accountUnknown"].as_str().map(String::from),
        None => None,
    }
}

/// A permission's wire name (`computerUse`, …).
pub fn wire(permission: Permission) -> String {
    serde_json::to_value(permission).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default()
}

/// `{app, permission, on}` of `ede_screen_permission_switch`.
pub fn switch_args(args: &Value) -> Option<(String, Permission, bool)> {
    let app = args.get("app").and_then(Value::as_str).filter(|a| !a.is_empty())?.to_string();
    let permission = serde_json::from_value(args.get("permission")?.clone()).ok()?;
    Some((app, permission, args.get("on").and_then(Value::as_bool)?))
}

/// A refusal's sentence (`refusals[reason]`, its placeholders filled).
pub fn refusal_sentence(refused: &ScreenRefused) -> String {
    let refusals = copy()["refusals"].as_array().cloned().unwrap_or_default();
    let Some(entry) = refusals.iter().find(|r| r["code"] == refused.reason.as_str()) else {
        return String::new();
    };
    let value = |key: &str| refused.values.get(key).cloned().unwrap_or_default();
    // `injected`: the sentence by `values.cause` (`traced` =
    // `sentenceTraced`, `written`, `preload`, `foreign`, …); no cause, or
    // one the fixture has no sentence for, = `sentence`. `{source}` is the
    // `sources` entry of the variable `values.source`; every other `{key}`
    // is that value.
    let cause = value("cause");
    let keyed = cause.chars().next().map(|c| format!("sentence{}{}", c.to_uppercase(), &cause[c.len_utf8()..]));
    let sentence = keyed.as_deref().and_then(|k| entry[k].as_str()).or_else(|| entry["sentence"].as_str()).unwrap_or_default().to_string();
    fill(&sentence, |key| match key {
        "source" => entry["sources"][value("source")].as_str().map(String::from),
        _ => refused.values.get(key).cloned(),
    })
}

/// The fixture's `template` with every `{key}` filled from `value` in one
/// pass: a value goes in verbatim (a `{…}` inside one stays as it is); a
/// key without a value stays as written.
pub fn fill(template: &str, value: impl Fn(&str) -> Option<String>) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        match after.find('}').map(|close| (&after[..close], close)) {
            Some((key, close)) if !key.is_empty() && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') => {
                match value(key) {
                    Some(v) => out.push_str(&v),
                    None => out.push_str(&rest[open..open + close + 2]),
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

/// The compositor's `screen_refused`: the notification's title and body.
pub fn refusal_notification(refused: &ScreenRefused) -> (String, String) {
    let notification = &copy()["notification"];
    let name = if refused.name.is_empty() { refused.path.clone() } else { refused.name.clone() };
    let body = notification["body"].as_str().unwrap_or_default().replace("{name}", &name).replace("{reason}", &refusal_sentence(refused));
    (notification["title"].as_str().unwrap_or_default().to_string(), body)
}

/// `screen_permission_not_kept`'s notification: the fixture's `notKept`
/// (`{permission}` = the permission's title); `None` until the fixture
/// words it (the shell adds no copy of its own).
pub fn not_kept_notification(wire: &str) -> Option<(String, String)> {
    let words = copy().get("notKept")?;
    let title = copy()["permissions"].as_array()?.iter().find(|p| p["wire"] == wire).and_then(|p| p["title"].as_str()).unwrap_or(wire).to_string();
    Some((words["title"].as_str()?.replace("{permission}", &title), words["body"].as_str()?.replace("{permission}", &title)))
}

/// Settings › Computer Use's groups: one per app, its rows in the
/// fixture's permission order (`{id, name, account, rows: [{id, app,
/// permission, title, line, on}]}`), the apps as the reply lists them.
fn apps(grants: &[ScreenGrant]) -> Vec<Value> {
    let permissions = copy()["permissions"].as_array().cloned().unwrap_or_default();
    let states = copy()["states"].as_array().cloned().unwrap_or_default();
    let mut order: Vec<&str> = Vec::new();
    for grant in grants {
        if !order.contains(&grant.app.as_str()) {
            order.push(&grant.app);
        }
    }
    order
        .iter()
        .map(|app| {
            let mine: Vec<&ScreenGrant> = grants.iter().filter(|g| g.app == *app).collect();
            let label = |f: fn(&ScreenGrant) -> Option<&String>| mine.iter().find_map(|g| f(g).cloned());
            let others = grants.iter().any(|g| g.app != *app && g.state == "granted");
            let account = account_line(label(|g| g.email.as_ref()).as_deref(), others);
            let rows: Vec<Value> = permissions
                .iter()
                .filter_map(|p| {
                    let grant = mine.iter().find(|g| p["wire"] == wire(g.permission).as_str())?;
                    let line = states.iter().find(|s| s["code"] == grant.state.as_str()).and_then(|s| s["line"].as_str()).unwrap_or_default();
                    Some(json!({"id": format!("{app}:{}", wire(grant.permission)), "app": app, "permission": wire(grant.permission), "title": p["title"], "line": line, "on": grant.state == "granted"}))
                })
                .collect();
            json!({"id": app, "name": app_name(label(|g| g.host.as_ref()).as_deref()), "account": account.clone().unwrap_or_default(), "hasAccount": account.is_some(), "rows": rows})
        })
        .collect()
}

/// The refused programs: `{id, name, path, value}`, no button.
fn refused(refused: &[ScreenRefused]) -> Vec<Value> {
    refused.iter().map(|r| json!({"id": r.path, "name": if r.name.is_empty() { &r.path } else { &r.name }, "path": r.path, "value": refusal_sentence(r)})).collect()
}

/// The feed root the Privacy page binds (`/privacy/screen`); its own root,
/// so a wholesale `/pages` write never drops it.
pub const ROOT: &str = "/privacy";

/// The only document that may set the permission, as its factory copy.
pub const DOCUMENT: &str = "settings";

/// Whether the document `document` (loaded as `source`, `None` = not
/// loaded) may set the permission, judged against `factory` (name -> the
/// factory's compiled form); a refusal is logged.
pub fn may_set(document: &str, source: Option<&Value>, factory: impl Fn(&str) -> Option<Value>) -> bool {
    let ok = document == DOCUMENT && source.is_some_and(|s| factory(document).is_some_and(|f| &f == s));
    if !ok {
        tracing::warn!(document, "refused: ede_screen_permission is called only from the factory System Settings");
    }
    ok
}

/// [`may_set`] against the documents compiled into this binary.
pub fn may_set_factory(document: &str, source: Option<&Value>) -> bool {
    may_set(document, source, |n| uicore_docs::doc(n).map(|d| d.json()))
}

/// `trusted` of `ede_screen_permission {trusted}`: a boolean, else nothing.
pub fn trusted_arg(args: &Value) -> Option<bool> {
    args.get("trusted").and_then(Value::as_bool)
}

/// What a holder's row says of it.
fn how(holder: &ScreenHolder) -> String {
    match holder.how {
        ScreenHow::SignedDaemon => holder.version.as_deref().map_or_else(|| "Signed release".to_string(), |v| format!("Signed release {v}")),
        ScreenHow::SignedApp => "Exponential app".into(),
        ScreenHow::Allowed => "Allowed until you log out".into(),
    }
}

/// `/privacy`: `{screen: {trusted, holders: [{id, path, value}], apps,
/// refused, any, stopScope, hasStopScope, heading, empty, state, loading, line, showLine}}` (#EDE-359:
/// `apps` and `refused` are Settings › Computer Use's rows, `any` = either
/// has one; `heading` and `empty` = the fixture's `settings`).
pub fn feed(permission: &ScreenPermission) -> Value {
    feed_as(permission, true)
}

/// [`feed`]; `read` = the compositor answered. Three states, by the
/// compositor's `grants_read` (#EDE-327): `loading` (also before the
/// compositor answered) = a skeleton row where the apps' rows go, never
/// `settings.empty`; `unavailable` = `line` is the fixture's
/// `settings.unavailable`; `read` = the apps' rows, else `line` is
/// `settings.empty`. The daemon's, the holders' and the refused rows show
/// in every state.
fn feed_as(permission: &ScreenPermission, read: bool) -> Value {
    let state = if read { permission.grants_read } else { GrantsRead::Loading };
    let holders: Vec<Value> = permission.holders.iter().map(|h| json!({"id": h.pid.to_string(), "path": h.path, "value": how(h)})).collect();
    let apps = if state == GrantsRead::Read { apps(&permission.grants) } else { Vec::new() };
    let refused = refused(&permission.refused);
    let any = !apps.is_empty() || !refused.is_empty();
    let stop = stop_scope();
    let (line, show_line) = match state {
        GrantsRead::Loading => ("", false),
        GrantsRead::Unavailable => (words("unavailable"), true),
        GrantsRead::Read => (words("empty"), !any),
    };
    let state_name = match state {
        GrantsRead::Loading => "loading",
        GrantsRead::Unavailable => "unavailable",
        GrantsRead::Read => "read",
    };
    json!({"screen": {"trusted": permission.trusted, "holders": holders, "apps": apps, "refused": refused, "any": any, "stopScope": stop.clone().unwrap_or_default(), "hasStopScope": any && stop.is_some(), "heading": words("heading"), "empty": words("empty"), "state": state_name, "loading": state == GrantsRead::Loading, "line": line, "showLine": show_line}})
}

fn words(key: &str) -> &'static str {
    copy()["settings"][key].as_str().unwrap_or_default()
}

/// The switch as the person just set it (`/privacy/screen/apps[].rows[].on`),
/// so the feed matches what the document shows; the read after the
/// compositor's answer then moves it back when the answer was no (Esc,
/// Don't allow): a value equal to the last one fed would never reach it.
pub fn switched(mut privacy: Value, app: &str, wire: &str, on: bool) -> Value {
    let id = format!("{app}:{wire}");
    for group in privacy["screen"]["apps"].as_array_mut().into_iter().flatten() {
        for row in group["rows"].as_array_mut().into_iter().flatten() {
            if row["id"] == id.as_str() {
                row["on"] = json!(on);
            }
        }
    }
    privacy
}

/// After a switch whose re-read failed: the rows as read before the click
/// (never the clicked value), else none read yet. With another switch in
/// flight, `before` may hold that one's clicked value: none read yet.
pub fn unswitched(before: Option<Value>, overlapped: bool) -> Value {
    before.filter(|_| !overlapped).unwrap_or_else(unread)
}

/// Before the first read: off, nothing listed.
pub fn unread() -> Value {
    feed_as(&ScreenPermission::default(), false)
}

/// The goldens' (`EDE_SHELL_DEMO`): trusted, the signed CLI daemon holding it.
pub fn demo() -> Value {
    let grant = |permission, state: &str| ScreenGrant { app: "cli:demo".into(), permission, state: state.into(), host: Some(DEFAULT_HOST.into()), email: Some("demo@exponential.at".into()) };
    feed(&ScreenPermission {
        trusted: true,
        holders: vec![ScreenHolder { path: "/usr/bin/exponential".into(), pid: 2417, how: ScreenHow::SignedDaemon, version: Some("0.14.210".into()) }],
        grants: vec![grant(Permission::ComputerUse, "granted"), grant(Permission::ScreenMemoryRead, "withdrawn"), grant(Permission::VoiceScreenRead, "denied")],
        refused: vec![ScreenRefused { name: "exponential".into(), path: "/home/demo/.local/bin/exponential".into(), reason: "not_signed".into(), values: Default::default() }],
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn factory(name: &str) -> Option<Value> {
        uicore_docs::doc(name).map(|d| d.json())
    }

    /// A failed re-read restores the rows read before the click.
    #[test]
    fn a_failed_re_read_restores_the_stored_rows() {
        let row = |v: &Value| v["screen"]["apps"][0]["rows"][1]["on"].clone();
        let before = demo();
        let _shown = switched(before.clone(), "cli:demo", "screenMemoryRead", true);
        assert_eq!(row(&unswitched(Some(before.clone()), false)), json!(false), "the stored withdrawn row, not the click");
        assert_eq!(unswitched(None, false), unread());
        assert_eq!(unswitched(Some(before), true), unread(), "another switch in flight: its click may be in `before`");
    }

    /// A first prompt closed this login reads as the fixture's `dismissed`
    /// line, its switch off (on asks the one prompt again).
    #[test]
    fn a_dismissed_prompt_reads_as_the_fixture_words_it() {
        let grant = ScreenGrant { app: "cli:x".into(), permission: Permission::ComputerUse, state: "dismissed".into(), host: Some(DEFAULT_HOST.into()), email: None };
        let row = apps(&[grant])[0]["rows"][0].clone();
        assert_eq!(row["line"], json!("Not answered"));
        assert_eq!(row["on"], json!(false));
    }

    /// The switch is fed as set, so a refused ask's re-read moves it back.
    #[test]
    fn a_switch_is_fed_as_set_then_as_stored() {
        let shown = switched(demo(), "cli:demo", "screenMemoryRead", true);
        let row = |v: &Value| v["screen"]["apps"][0]["rows"][1].clone();
        assert_eq!(row(&shown)["on"], json!(true));
        assert_eq!(row(&demo())["on"], json!(false), "the stored state (withdrawn) differs, so the re-read reaches the document");
        assert_eq!(row(&switched(demo(), "cli:other", "screenMemoryRead", true))["on"], json!(false));
    }

    /// The factory System Settings sets the permission.
    #[test]
    fn the_factory_settings_document_passes() {
        let source = factory(DOCUMENT).unwrap();
        assert!(source["surface"]["functions"].as_array().unwrap().iter().any(|f| f == "ede_screen_permission"));
        assert!(may_set(DOCUMENT, Some(&source), factory));
        assert!(may_set_factory(DOCUMENT, Some(&source)));
    }

    /// An edited copy, another document (even one listing the function)
    /// and an unloaded one: refused.
    #[test]
    fn edited_other_and_unloaded_documents_are_refused() {
        let mut edited = factory(DOCUMENT).unwrap();
        edited["root"]["children"] = json!([{"id": "b", "component": "Switch", "props": {"label": "Trust"}}]);
        assert!(!may_set(DOCUMENT, Some(&edited), factory), "an edited copy");
        let mut other = factory("taskbar").unwrap();
        other["surface"]["functions"].as_array_mut().unwrap().push(json!("ede_screen_permission"));
        assert!(!may_set("taskbar", Some(&other), factory), "another document listing it");
        let settings = factory(DOCUMENT).unwrap();
        assert!(!may_set("taskbar", Some(&settings), factory), "the settings source under another name");
        assert!(!may_set(DOCUMENT, None, factory), "not loaded");
        assert!(!may_set(DOCUMENT, Some(&settings), |_| None), "no factory copy");
    }

    /// The rows say how each holder holds the screen.
    #[test]
    fn the_holders_read_as_the_page_shows_them() {
        let holder = |how, version: Option<&str>| ScreenHolder { path: "/usr/bin/x".into(), pid: 7, how, version: version.map(String::from) };
        let p = ScreenPermission { trusted: false, holders: vec![holder(ScreenHow::SignedDaemon, Some("0.14.210")), holder(ScreenHow::SignedApp, None), holder(ScreenHow::Allowed, None), holder(ScreenHow::SignedDaemon, None)], ..Default::default() };
        let f = feed(&p);
        let values: Vec<&str> = f["screen"]["holders"].as_array().unwrap().iter().map(|h| h["value"].as_str().unwrap()).collect();
        assert_eq!(values, ["Signed release 0.14.210", "Exponential app", "Allowed until you log out", "Signed release"]);
        assert_eq!(f["screen"]["holders"][0]["id"], "7");
        assert_eq!(f["screen"]["trusted"], false);
        assert_eq!(unread()["screen"]["holders"], json!([]));
        assert_eq!((unread()["screen"]["any"].as_bool(), unread()["screen"]["hasStopScope"].as_bool()), (Some(false), Some(false)), "nothing to list: no group, no line");
        assert_eq!((unread()["screen"]["heading"].as_str(), unread()["screen"]["empty"].as_str()), (Some("Screen permissions on this desktop"), Some("No app has asked to use your screen yet.")), "the section's words, also with nothing to list");
        assert_eq!(unread()["screen"]["showLine"], json!(false), "before the compositor answers, no \"no app has asked\"");
        let empty = feed(&ScreenPermission::default());
        assert_eq!((empty["screen"]["showLine"].as_bool(), empty["screen"]["line"].as_str()), (Some(true), Some("No app has asked to use your screen yet.")), "read and empty: the empty line");
        let refused_one = ScreenRefused { path: "/tmp/x".into(), name: "x".into(), reason: Default::default(), values: Default::default() };
        let unavailable = feed(&ScreenPermission { grants_read: GrantsRead::Unavailable, refused: vec![refused_one.clone()], ..Default::default() });
        assert_eq!(
            (unavailable["screen"]["showLine"].as_bool(), unavailable["screen"]["line"].as_str()),
            (Some(true), Some("Screen permissions can't be read right now. Exponential keeps trying.")),
            "the grants service did not answer: said so, never \"no app has asked\", even with a refused row"
        );
        assert_eq!(unavailable["screen"]["refused"].as_array().map(Vec::len), Some(1), "the refused rows still show");
        assert_eq!((unavailable["screen"]["state"].as_str(), unavailable["screen"]["loading"].as_bool()), (Some("unavailable"), Some(false)));

        // loading: the skeleton, no line, no app rows; the refused and holder rows still show.
        let grant = ScreenGrant { app: "cli:a".into(), permission: Permission::ComputerUse, state: "granted".into(), host: Some(DEFAULT_HOST.into()), email: None };
        let holder = ScreenHolder { path: "/usr/bin/exponential".into(), pid: 7, how: ScreenHow::SignedDaemon, version: None };
        let loading = feed(&ScreenPermission { grants_read: GrantsRead::Loading, grants: vec![grant.clone()], refused: vec![refused_one.clone()], holders: vec![holder.clone()], ..Default::default() });
        assert_eq!((loading["screen"]["state"].as_str(), loading["screen"]["loading"].as_bool(), loading["screen"]["showLine"].as_bool()), (Some("loading"), Some(true), Some(false)), "loading: the skeleton, never settings.empty");
        assert_eq!(loading["screen"]["apps"], json!([]), "no app rows before the answers are read");
        assert_eq!((loading["screen"]["refused"].as_array().map(Vec::len), loading["screen"]["holders"].as_array().map(Vec::len)), (Some(1), Some(1)));
        assert_eq!(unread()["screen"]["loading"], json!(true), "before the compositor answers: loading too");

        // read: the rows, else the empty line.
        let read = feed(&ScreenPermission { grants_read: GrantsRead::Read, grants: vec![grant], ..Default::default() });
        assert_eq!((read["screen"]["state"].as_str(), read["screen"]["loading"].as_bool(), read["screen"]["showLine"].as_bool()), (Some("read"), Some(false), Some(false)));
        assert_eq!(read["screen"]["apps"].as_array().map(Vec::len), Some(1));
        let read_empty = feed(&ScreenPermission { grants_read: GrantsRead::Read, holders: vec![holder], ..Default::default() });
        assert_eq!((read_empty["screen"]["showLine"].as_bool(), read_empty["screen"]["line"].as_str()), (Some(true), Some("No app has asked to use your screen yet.")));
        assert_eq!(demo()["screen"]["trusted"], true);
        assert_eq!(trusted_arg(&json!({"trusted": true})), Some(true));
        assert_eq!(trusted_arg(&json!({"trusted": "yes"})), None);
    }

    /// #EDE-359: Settings › Computer Use's rows say what the fixture says:
    /// the app by its server, the account line, each permission's title and
    /// state line, in the fixture's order; the switch is on while granted.
    #[test]
    fn the_grants_read_as_the_fixture_words_them() {
        let grant = |app: &str, permission, state: &str, host: Option<&str>, email: Option<&str>| ScreenGrant { app: app.into(), permission, state: state.into(), host: host.map(String::from), email: email.map(String::from) };
        let p = ScreenPermission {
            grants: vec![
                grant("cli:a", Permission::VoiceScreenRead, "denied", Some("app.exponential.at"), Some("a@x.at")),
                grant("cli:a", Permission::ComputerUse, "granted", Some("app.exponential.at"), Some("a@x.at")),
                grant("cli:b", Permission::ComputerUse, "withdrawn", Some("http://exp.lan:3000"), None),
            ],
            ..Default::default()
        };
        let f = feed(&p);
        let apps = f["screen"]["apps"].as_array().unwrap();
        assert_eq!((apps[0]["name"].as_str(), apps[0]["account"].as_str()), (Some("Exponential"), Some("Signed in as a@x.at")));
        let rows: Vec<(&str, &str, bool)> = apps[0]["rows"].as_array().unwrap().iter().map(|r| (r["title"].as_str().unwrap(), r["line"].as_str().unwrap(), r["on"].as_bool().unwrap())).collect();
        assert_eq!(rows, [("Use your computer", "Allowed", true), ("See your screen in voice", "Not allowed", false)]);
        assert_eq!(apps[0]["rows"][0]["permission"], "computerUse");
        assert_eq!(apps[1]["name"], "Exponential, connected to http://exp.lan:3000");
        assert_eq!((apps[1]["account"].as_str(), apps[1]["hasAccount"].as_bool()), (Some("Signed in to a different account than the one you allowed"), Some(true)), "no address while another identity is allowed");
        assert_eq!(account_line(None, false), None);
        assert_eq!(f["screen"]["any"], true);
        assert_eq!(switch_args(&json!({"app": "cli:a", "permission": "screenMemoryRead", "on": true})), Some(("cli:a".into(), Permission::ScreenMemoryRead, true)));
        assert_eq!(switch_args(&json!({"app": "cli:a", "permission": "nope", "on": true})), None);
        assert_eq!(switch_args(&json!({"app": "", "permission": "computerUse", "on": true})), None);
    }

    /// A refused program: its row (no button) and its one notification,
    /// every class's sentence from the fixture.
    #[test]
    fn a_refused_program_reads_as_the_fixture_words_it() {
        let r = |reason: &str, values: &[(&str, &str)]| ScreenRefused { name: "exponential".into(), path: "/opt/x/exponential".into(), reason: reason.into(), values: values.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect() };
        assert_eq!(refusal_sentence(&r("not_signed", &[])), "Refused: not signed by Exponential");
        assert_eq!(refusal_sentence(&r("injected", &[("cause", "preload"), ("preload", "/lib/libx.so"), ("source", "LD_PRELOAD")])), "Refused: /lib/libx.so is loaded into it by the LD_PRELOAD variable it was started with");
        assert_eq!(refusal_sentence(&r("injected", &[("cause", "preload"), ("preload", "/lib/a.so"), ("source", "LD_AUDIT")])), "Refused: /lib/a.so is loaded into it by the LD_AUDIT variable it was started with");
        assert_eq!(refusal_sentence(&r("injected", &[("cause", "traced")])), "Refused: another program is attached to it and can control it");
        assert_eq!(refusal_sentence(&r("injected", &[("cause", "written")])), "Refused: it was changed after it started");
        assert_eq!(refusal_sentence(&r("injected", &[("preload", "/lib/x.so")])), "Refused: another program's code is running inside it", "the cause picks, not the preload");
        assert_eq!(refusal_sentence(&r("injected", &[("cause", "foreign"), ("library", "/home/x/lib.so")])), "Refused: it loads /home/x/lib.so, which is neither the system's nor Exponential's");
        assert_eq!(
            refusal_sentence(&r("injected", &[("cause", "preload"), ("preload", "/tmp/{source}.so"), ("source", "LD_PRELOAD")])),
            "Refused: /tmp/{source}.so is loaded into it by the LD_PRELOAD variable it was started with",
            "a value goes in verbatim: a placeholder inside it is not filled"
        );
        assert_eq!(refusal_sentence(&r("not_defaults", &[("cause", "directory")])), "Refused: it was started with another data directory. Remove that setting to let Exponential use your screen.");
        assert_eq!(refusal_sentence(&r("not_defaults", &[("cause", "unnamed")])), "Refused: started with a setting Exponential does not use. Remove it to let Exponential use your screen.");
        assert_eq!(fill("a {x} {y} {} {not a key} }{", |k| (k == "x").then(|| "{y}".to_string())), "a {y} {y} {} {not a key} }{");
        assert_eq!(refusal_sentence(&r("injected", &[])), "Refused: another program's code is running inside it");
        assert_eq!(refusal_sentence(&r("not_defaults", &[("variable", "EXP_SERVER")])), "Refused: started with EXP_SERVER set. Remove it to let Exponential use your screen.");
        for class in ["not_signed", "not_daemon_service", "release_list_missing", "needs_update", "ptrace_open", "injected", "not_defaults"] {
            assert!(!refusal_sentence(&r(class, &[])).is_empty(), "{class}");
        }
        let (title, body) = refusal_notification(&r("needs_update", &[]));
        assert_eq!((title.as_str(), body.as_str()), ("Screen access refused", "exponential \u{2014} Refused: Exponential needs an update"));
        let mut nameless = r("not_signed", &[]);
        nameless.name.clear();
        assert!(refusal_notification(&nameless).1.starts_with("/opt/x/exponential"));
        let f = feed(&ScreenPermission { refused: vec![r("not_signed", &[])], ..Default::default() });
        assert_eq!(f["screen"]["refused"][0], json!({"id": "/opt/x/exponential", "name": "exponential", "path": "/opt/x/exponential", "value": "Refused: not signed by Exponential"}));
    }
}

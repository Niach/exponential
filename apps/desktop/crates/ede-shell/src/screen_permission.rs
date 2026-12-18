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

use ede_protocol::{ScreenHolder, ScreenHow, ScreenPermission};
use serde_json::{json, Value};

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

/// `/privacy`: `{screen: {trusted, holders: [{id, path, value}]}}`.
pub fn feed(permission: &ScreenPermission) -> Value {
    let holders: Vec<Value> = permission.holders.iter().map(|h| json!({"id": h.pid.to_string(), "path": h.path, "value": how(h)})).collect();
    json!({"screen": {"trusted": permission.trusted, "holders": holders}})
}

/// Before the first read: off, nothing listed.
pub fn unread() -> Value {
    feed(&ScreenPermission::default())
}

/// The goldens' (`EDE_SHELL_DEMO`): trusted, the signed CLI daemon holding it.
pub fn demo() -> Value {
    feed(&ScreenPermission { trusted: true, holders: vec![ScreenHolder { path: "/usr/bin/exponential".into(), pid: 2417, how: ScreenHow::SignedDaemon, version: Some("0.14.210".into()) }], ..Default::default() })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn factory(name: &str) -> Option<Value> {
        uicore_docs::doc(name).map(|d| d.json())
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
        assert_eq!(unread(), json!({"screen": {"trusted": false, "holders": []}}));
        assert_eq!(demo()["screen"]["trusted"], true);
        assert_eq!(trusted_arg(&json!({"trusted": true})), Some(true));
        assert_eq!(trusted_arg(&json!({"trusted": "yes"})), None);
    }
}

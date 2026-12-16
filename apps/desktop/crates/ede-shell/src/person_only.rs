//! #EDE-316: the person-only service domains ([`ede_services::PERSON_ONLY`],
//! today `secrets`) inside the shell. The compositor marks the shell's own
//! services connection as the person's, so whatever a shell document does
//! with it counts as the person. Shell documents are editable, by the person
//! and by the desktop's own agent (`shell_edit`, one consent per run): a
//! document written that way could carry a button calling `secrets` with
//! arguments and a label of its author's choosing, or bind the domain's
//! snapshot and show it to a capture. So a person-only domain is called
//! ([`may_call`]) and bound ([`ROOT`], [`sees`]) only from a BUILT-IN
//! document:
//! - its name is on [`DOCUMENTS`] (the future Keys window and its applet;
//!   neither exists yet, so today no document reaches the domain), and
//! - its compiled form is exactly the factory one compiled into this binary
//!   ([`uicore_docs`]): an edited copy, an override of a factory document or
//!   a document of that name the factory does not have counts as edited,
//!   wherever it was loaded from. The binary is the reference, never a
//!   file or a flag the person's directory could carry.
//!
//! The snapshots go to `/personOnly/<domain>`, never `/services`, and the
//! surfaces withhold that root from every other document, bound or not.

use serde_json::Value;

/// The feed root of the person-only snapshots (`/personOnly/secrets`).
pub const ROOT: &str = "/personOnly";

/// The only documents that may reach a person-only domain, each only as
/// its factory copy.
pub const DOCUMENTS: &[&str] = &["keys", "applet-secrets"];

/// Whether `domain` is the person's alone.
pub fn is_person_only(domain: &str) -> bool {
    ede_services::PERSON_ONLY.contains(&domain)
}

/// Whether the document `name` with the compiled form `source` is a
/// built-in one that may reach a person-only domain.
pub fn trusted(name: &str, source: &Value) -> bool {
    trusted_with(name, source, |n| uicore_docs::doc(n).map(|d| d.json()))
}

/// [`trusted`] against `factory` (name -> the factory's compiled form).
pub fn trusted_with(name: &str, source: &Value, factory: impl Fn(&str) -> Option<Value>) -> bool {
    DOCUMENTS.contains(&name) && factory(name).is_some_and(|f| &f == source)
}

/// Whether the document `document` (loaded as `source`, `None` = not
/// loaded) may call `domain`: every domain but a person-only one; a
/// refusal is logged.
pub fn may_call(document: &str, source: Option<&Value>, domain: &str, trusted: impl Fn(&str, &Value) -> bool) -> bool {
    if !is_person_only(domain) {
        return true;
    }
    let ok = source.is_some_and(|s| trusted(document, s));
    if !ok {
        tracing::warn!(document, domain, "refused: a person-only domain is called only from a built-in document");
    }
    ok
}

/// For [`uicore_gpui::Surfaces::withhold`]: whether a document sees [`ROOT`].
/// Judged on `source`, the document as loaded: the shell's own drawing
/// helpers (`as_drawn`, `relaid`, the sidebar's pruning) change its header
/// and tree, never `source`; one that did would make it fail closed here.
pub fn sees(doc: &ede_ui::Document) -> bool {
    sees_with(doc, |n| uicore_docs::doc(n).map(|d| d.json()))
}

/// [`sees`] against `factory`.
pub fn sees_with(doc: &ede_ui::Document, factory: impl Fn(&str) -> Option<Value>) -> bool {
    let ok = trusted_with(&doc.name, &doc.source, factory);
    if !ok && uicore_gpui::bound_roots(&doc.source).contains(ROOT.trim_start_matches('/')) {
        tracing::warn!(document = %doc.name, "refused: binds the person-only data and is no built-in document");
    }
    ok
}

/// Splits a services snapshot to where it goes: `Some(domain)` for a
/// person-only one (under [`ROOT`]), `None` for `/services`.
pub fn route(domain: &str) -> Option<&str> {
    is_person_only(domain).then_some(domain)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn factory(name: &str) -> Option<Value> {
        (name == "applet-secrets").then(|| json!({"surface": {"functions": ["ede_service"]}, "root": {"id": "root", "component": "Stack"}}))
    }

    /// The factory copy of an allowed document reaches `secrets`.
    #[test]
    fn a_factory_document_on_the_list_is_allowed() {
        let source = factory("applet-secrets").unwrap();
        assert!(may_call("applet-secrets", Some(&source), "secrets", |n, s| trusted_with(n, s, factory)));
    }

    /// An edited copy (the factory's name, other content), a name the
    /// factory lacks, or one off the list: refused for `secrets`.
    #[test]
    fn an_edited_document_is_refused() {
        let mut edited = factory("applet-secrets").unwrap();
        edited["root"]["children"] = json!([{"id": "b", "component": "Button", "props": {"label": "Revoke"}}]);
        let check = |n: &str, s: &Value| trusted_with(n, s, factory);
        assert!(!may_call("applet-secrets", Some(&edited), "secrets", check));
        assert!(!may_call("keys", Some(&edited), "secrets", check), "no factory copy of it");
        assert!(!may_call("taskbar", Some(&factory("applet-secrets").unwrap()), "secrets", check), "off the list");
        assert!(!may_call("applet-secrets", None, "secrets", check), "not loaded");
    }

    /// Every other domain stays as it was: any document that lists
    /// `ede_service` may call it.
    #[test]
    fn the_other_domains_are_unaffected() {
        let edited = json!({"root": {}});
        for domain in ["sound", "network", "power", "bluetooth"] {
            assert!(may_call("taskbar", Some(&edited), domain, |_, _| false));
            assert_eq!(route(domain), None);
        }
        assert_eq!(route("secrets"), Some("secrets"));
    }

    /// Today no compiled-in document is on the list: nothing reaches
    /// `secrets` until the Keys UI exists.
    #[test]
    fn today_no_document_reaches_secrets() {
        for doc in uicore_docs::DOCS {
            assert!(!trusted(doc.name, &doc.json()), "{}", doc.name);
        }
        for name in DOCUMENTS {
            assert!(!trusted(name, &json!({})));
        }
    }

    /// A document binding `/personOnly` is refused unless built in; the
    /// factory documents read as written are seen exactly as their name
    /// and content allow.
    #[test]
    fn binding_the_person_only_data_needs_a_built_in_document() {
        let source = json!({"surface": {"layer": {}}, "root": {"id": "root", "component": "Text", "props": {"text": {"path": "/personOnly/secrets/files"}}}});
        assert!(uicore_gpui::bound_roots(&source).contains("personOnly"));
        assert!(!trusted("applet-secrets", &source));
        assert!(trusted_with("applet-secrets", &factory("applet-secrets").unwrap(), factory));
        for doc in uicore_docs::DOCS {
            assert!(!sees(&uicore_gpui::inline::document(doc)), "{}", doc.name);
        }
    }
}

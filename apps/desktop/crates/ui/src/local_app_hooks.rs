//! #VAPP-325: the WEBHOOKS SHEET of a local app (Danny's call: on the app's
//! own screen, this device only). When the installed package has granted
//! `webhook` ports, the host adds a trigger Button to the app's Page
//! (`trailing` slot) opening a Drawer: per port, the public URL (the
//! server's route to this device, when signed in) and the loopback URL, each
//! with Copy URL, and, for a signed port, its secret Input with Save. Only
//! genUI catalogue components; the events are the host's (`host.hooks.*`),
//! never the package's actions.

use domain::apps::APPS;
use serde_json::{json, Value};

use crate::local_apps::HookView;

/// The data path the sheet binds (`open`, the secret inputs).
pub(crate) const DATA_KEY: &str = "_hooks";
pub(crate) const COPY: &str = "host.hooks.copy";
pub(crate) const SAVE: &str = "host.hooks.secret";

const LOCAL_TITLE: &str = "This computer";
const SECRET_LABEL: &str = "Signing secret";
const SAVE_LABEL: &str = "Save secret";

fn copy_button(id: &str, text: &str) -> Value {
    json!({"id": id, "component": "Button", "label": APPS.copy.webhooks.copy_url.to_string(), "variant": "outline", "size": "sm",
        "on": {"press": {"event": {"name": COPY, "context": {"text": text}}}}})
}

/// The public route's base: (the active account's instance URL, this
/// device's synced `devices.id`); `None` signed out or before its row synced.
pub(crate) fn public_base(cx: &mut gpui::App) -> Option<(String, String)> {
    if !cx.has_global::<crate::session::AuthContext>() {
        return None;
    }
    let account = crate::queries::active_account(cx)?;
    let steer_id = crate::queries::own_device_id(cx);
    let store = sync::Store::global(cx);
    let devices = store.collections().devices.read(cx);
    let row = devices.iter().find(|r| r.user_id.as_deref() == Some(account.user_id.as_str()) && r.device_id.as_deref() == Some(steer_id.as_str()))?;
    Some((account.instance_url.clone(), row.id.clone()))
}

/// Add the sheet to the app's components and its state to `data` (`open`
/// = whether it shows). No granted webhook port = nothing changes.
pub(crate) fn augment(components: &mut Vec<Value>, data: &mut Value, hooks: &[HookView], open: bool) {
    if hooks.is_empty() {
        return;
    }
    let mut children = Vec::new();
    let mut added = Vec::new();
    for (i, h) in hooks.iter().enumerate() {
        let status = match (&h.secret, h.stored) {
            (Some(_), true) => APPS.copy.webhooks.ready.to_string(),
            (Some(_), false) => APPS.copy.webhooks.unsigned.to_string(),
            (None, _) => String::new(),
        };
        if let Some(url) = &h.public {
            let id = format!("_hook_{i}_public");
            added.push(copy_button(&format!("{id}_copy"), url));
            added.push(json!({"id": id, "component": "Row", "icon": "globe", "title": format!("/{}", h.path), "subtitle": url, "slots": {"trailing": format!("{id}_copy")}}));
            children.push(id);
        }
        if let Some(url) = &h.local {
            let id = format!("_hook_{i}_local");
            added.push(copy_button(&format!("{id}_copy"), url));
            let title = if h.public.is_some() { LOCAL_TITLE.to_string() } else { format!("/{}", h.path) };
            added.push(json!({"id": id, "component": "Row", "icon": "monitor", "title": title, "subtitle": url, "slots": {"trailing": format!("{id}_copy")}}));
            children.push(id);
        }
        if let Some(name) = &h.secret {
            let (input, save) = (format!("_hook_{i}_secret"), format!("_hook_{i}_save"));
            added.push(json!({"id": input, "component": "Input", "label": format!("{SECRET_LABEL} · {status}"), "name": format!("{}_{}", h.binding, name), "type": "password",
                "value": {"@path": format!("/{DATA_KEY}/secrets/{}", h.binding)}}));
            added.push(json!({"id": save, "component": "Button", "label": SAVE_LABEL, "variant": "secondary", "size": "sm",
                "on": {"press": {"event": {"name": SAVE, "context": {"binding": h.binding, "name": name, "secret": {"@path": format!("/{DATA_KEY}/secrets/{}", h.binding)}}}}}}));
            children.push(input);
            children.push(save);
        }
    }
    added.push(json!({"id": "_hooks_open", "component": "Button", "icon": "link", "label": APPS.copy.webhooks.title.to_string(), "variant": "ghost", "size": "sm"}));
    added.push(json!({"id": "_hooks_sheet", "component": "Drawer", "title": APPS.copy.webhooks.title.to_string(), "side": "right",
        "open": {"@path": format!("/{DATA_KEY}/open")}, "slots": {"trigger": "_hooks_open"}, "children": children}));
    match components.iter_mut().find(|c| c["id"] == "root") {
        Some(root) if root["component"] == "Page" && root.pointer("/slots/trailing").is_none() => {
            root["slots"].as_object_mut().map(|_| ()).unwrap_or_else(|| root["slots"] = json!({}));
            root["slots"]["trailing"] = json!("_hooks_sheet");
        }
        Some(root) => match root["children"].as_array_mut() {
            Some(list) => list.insert(0, json!("_hooks_sheet")),
            None => return,
        },
        None => return,
    }
    components.extend(added);
    let secrets: serde_json::Map<String, Value> = hooks.iter().filter(|h| h.secret.is_some()).map(|h| (h.binding.clone(), json!(""))).collect();
    if !data.is_object() {
        *data = json!({});
    }
    data[DATA_KEY] = json!({"open": open, "secrets": secrets});
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hook(public: bool, stored: bool) -> HookView {
        HookView {
            binding: "hook".into(),
            path: "shopify/orders-paid".into(),
            local: Some("http://127.0.0.1:4100/hooks/tok/shopify/orders-paid".into()),
            public: public.then(|| "https://app.example.test/api/apps/hooks/device/d1.tok/shopify/orders-paid".into()),
            secret: Some("shopify".into()),
            stored,
        }
    }

    fn page() -> Vec<Value> {
        vec![json!({"id": "root", "component": "Page", "title": "Shopify", "children": ["a"]}), json!({"id": "a", "component": "Text", "text": "x"})]
    }

    fn by_id<'a>(c: &'a [Value], id: &str) -> &'a Value {
        c.iter().find(|v| v["id"] == id).unwrap_or_else(|| panic!("{id}"))
    }

    #[test]
    fn no_webhook_port_changes_nothing() {
        let (mut c, mut d) = (page(), json!({}));
        augment(&mut c, &mut d, &[], false);
        assert_eq!((c, d), (page(), json!({})));
    }

    #[test]
    fn the_sheet_hangs_off_the_page_with_both_urls_and_the_secret() {
        let (mut c, mut d) = (page(), json!({"orders": []}));
        augment(&mut c, &mut d, &[hook(true, false)], false);
        assert_eq!(by_id(&c, "root")["slots"]["trailing"], "_hooks_sheet");
        let sheet = by_id(&c, "_hooks_sheet");
        assert_eq!((sheet["component"].as_str(), sheet["slots"]["trigger"].as_str()), (Some("Drawer"), Some("_hooks_open")));
        assert_eq!(sheet["children"], json!(["_hook_0_public", "_hook_0_local", "_hook_0_secret", "_hook_0_save"]));
        let public = by_id(&c, "_hook_0_public");
        assert_eq!(public["title"], "/shopify/orders-paid");
        assert_eq!(by_id(&c, "_hook_0_secret")["label"], "Signing secret · No secret");
        assert_eq!(by_id(&c, "_hook_0_public_copy")["on"]["press"]["event"]["context"]["text"], public["subtitle"]);
        assert_eq!(by_id(&c, "_hook_0_local")["title"], LOCAL_TITLE);
        assert_eq!(by_id(&c, "_hook_0_secret")["type"], "password");
        assert_eq!(by_id(&c, "_hook_0_save")["on"]["press"]["event"]["context"]["name"], "shopify");
        assert_eq!(d, json!({"orders": [], "_hooks": {"open": false, "secrets": {"hook": ""}}}));
    }

    #[test]
    fn signed_out_shows_the_loopback_url_with_the_status() {
        let (mut c, mut d) = (page(), json!({}));
        augment(&mut c, &mut d, &[hook(false, true)], true);
        assert_eq!(by_id(&c, "_hooks_sheet")["children"], json!(["_hook_0_local", "_hook_0_secret", "_hook_0_save"]));
        assert_eq!(by_id(&c, "_hook_0_local")["title"], "/shopify/orders-paid");
        assert_eq!(by_id(&c, "_hook_0_secret")["label"], "Signing secret · Ready");
        assert_eq!(d["_hooks"]["open"], true);
    }
}

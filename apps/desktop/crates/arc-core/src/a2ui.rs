//! A2UI 1.0 messages → the ARC's [`Surface`] (#ARC-66).
//!
//! Agents (and Exponential apps, #ARC-67) draw with the A2UI standard:
//! `createSurface`, `updateComponents` with a flat component list whose
//! props sit beside `id` and `component` and whose `children` are ids, and
//! `updateDataModel`. The ARC's wire keeps genUI's nested form, so this turns
//! the messages into it: one tree from the component with id `root`, every
//! key that isn't a node key moved into `props`, the data model applied.

use serde_json::{Map, Value};

use crate::bridge::{Surface, CORE_MICRO_CATALOG, SURFACE_VERSION};

/// The keys of a flat component that stay on the node; all others are props.
const NODE_KEYS: &[&str] = &[
    "id",
    "component",
    "children",
    "slots",
    "style",
    "visible",
    "on",
    "@accessibility",
    "@checks",
    "@catalogId",
    "@metadata",
];

/// The A2UI message kinds this takes.
const KINDS: &[&str] = &["createSurface", "updateComponents", "updateDataModel", "deleteSurface"];

/// The surface `messages` build, in order; `None` when the last thing they
/// do is `deleteSurface` (the screen is cleared). The result still goes
/// through [`Surface::check`] and the drawing check like any surface.
pub fn surface_from_messages(messages: &[Value]) -> Result<Option<Surface>, String> {
    if messages.is_empty() {
        return Err("no A2UI messages".into());
    }
    let mut components: Vec<Map<String, Value>> = Vec::new();
    let mut data: Option<Value> = None;
    let mut deleted = false;
    for (i, message) in messages.iter().enumerate() {
        let at = format!("messages[{i}]");
        let obj = message.as_object().ok_or_else(|| format!("{at} must be an object"))?;
        if obj.get("version").and_then(Value::as_str) != Some(SURFACE_VERSION) {
            return Err(format!("{at}.version must be \"{SURFACE_VERSION}\""));
        }
        let kinds: Vec<&str> = KINDS.iter().copied().filter(|k| obj.contains_key(*k)).collect();
        let [kind] = kinds[..] else {
            return Err(format!("{at} must hold exactly one of {}", KINDS.join(", ")));
        };
        let body = obj[kind]
            .as_object()
            .ok_or_else(|| format!("{at}.{kind} must be an object"))?;
        match kind {
            "createSurface" => {
                if let Some(id) = body.get("catalogId") {
                    if id.as_str() != Some(CORE_MICRO_CATALOG) {
                        return Err(format!(
                            "{at}.createSurface.catalogId must be \"{CORE_MICRO_CATALOG}\" (the ARC's catalog)"
                        ));
                    }
                }
                components.clear();
                data = body.get("dataModel").cloned();
                deleted = false;
                if let Some(list) = body.get("components") {
                    put(&mut components, list, &format!("{at}.createSurface.components"))?;
                }
            }
            "updateComponents" => {
                let list = body
                    .get("components")
                    .ok_or_else(|| format!("{at}.updateComponents.components is missing"))?;
                put(&mut components, list, &format!("{at}.updateComponents.components"))?;
                deleted = false;
            }
            "updateDataModel" => {
                let path = body.get("path").and_then(Value::as_str).unwrap_or("/");
                let value = body.get("value").cloned().unwrap_or(Value::Null);
                set(data.get_or_insert_with(|| Value::Object(Map::new())), path, value)
                    .map_err(|e| format!("{at}.updateDataModel: {e}"))?;
            }
            _ => {
                components.clear();
                data = None;
                deleted = true;
            }
        }
    }
    if deleted {
        return Ok(None);
    }
    let by_id: std::collections::HashMap<&str, &Map<String, Value>> = components
        .iter()
        .map(|c| (c["id"].as_str().unwrap_or_default(), c))
        .collect();
    if !by_id.contains_key("root") {
        return Err("one component must have the id \"root\": the ARC draws the tree below it".into());
    }
    let mut used = std::collections::HashSet::new();
    let root = nest("root", &by_id, &mut used, 0)?;
    let data = match data {
        None | Some(Value::Null) => None,
        Some(Value::Object(m)) => Some(m),
        Some(_) => return Err("the data model must be an object".into()),
    };
    Ok(Some(Surface {
        version: SURFACE_VERSION.into(),
        root,
        data,
    }))
}

/// A tool's `surface` argument: A2UI messages (a list, or one message), or
/// genUI's nested `{version, root, data?}`, still taken; `null` clears.
pub fn surface_arg(value: &Value) -> Result<Option<Surface>, String> {
    match value {
        Value::Null => Ok(None),
        Value::Array(messages) => surface_from_messages(messages),
        Value::Object(o) if KINDS.iter().any(|k| o.contains_key(*k)) => surface_from_messages(std::slice::from_ref(value)),
        _ => serde_json::from_value::<Surface>(value.clone())
            .map(Some)
            .map_err(|e| format!("surface: {e} (send A2UI messages: [{{\"version\": \"1.0\", \"updateComponents\": {{\"surfaceId\": \"arc\", \"components\": [...]}}}}])")),
    }
}

/// Adds or replaces components by id.
fn put(components: &mut Vec<Map<String, Value>>, list: &Value, at: &str) -> Result<(), String> {
    let list = list.as_array().ok_or_else(|| format!("{at} must be a list"))?;
    for (i, c) in list.iter().enumerate() {
        let c = c
            .as_object()
            .ok_or_else(|| format!("{at}[{i}] must be a component object"))?;
        let id = c
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| format!("{at}[{i}].id is missing"))?;
        if c.get("component").and_then(Value::as_str).is_none() {
            return Err(format!("{at}[{i}] ({id}): component is missing"));
        }
        match components.iter_mut().find(|o| o["id"].as_str() == Some(id)) {
            Some(old) => *old = c.clone(),
            None => components.push(c.clone()),
        }
    }
    Ok(())
}

/// The nested node for `id`, its children and slots resolved.
fn nest(
    id: &str,
    by_id: &std::collections::HashMap<&str, &Map<String, Value>>,
    used: &mut std::collections::HashSet<String>,
    depth: usize,
) -> Result<Value, String> {
    if depth > 32 || !used.insert(id.to_string()) {
        return Err(format!("component {id} is used twice or inside itself"));
    }
    let flat = by_id
        .get(id)
        .ok_or_else(|| format!("no component with the id {id:?}"))?;
    let mut node = Map::new();
    let mut props = Map::new();
    for (k, v) in flat.iter() {
        match k.as_str() {
            "children" => {
                // `{componentId, path, key?}`: the child is drawn once per item.
                if let Some(c) = v["componentId"].as_str() {
                    let mut template = v.clone();
                    template["component"] = c.into();
                    node.insert("template".into(), template);
                    node.insert(k.clone(), Value::Array(vec![nest(c, by_id, used, depth + 1)?]));
                    continue;
                }
                let ids = v
                    .as_array()
                    .ok_or_else(|| format!("{id}: children must be a list of component ids, or {{componentId, path}}"))?;
                let kids = ids
                    .iter()
                    .map(|c| {
                        let c = c
                            .as_str()
                            .ok_or_else(|| format!("{id}: children must be component ids"))?;
                        nest(c, by_id, used, depth + 1)
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                node.insert(k.clone(), Value::Array(kids));
            }
            "slots" => {
                let slots = v
                    .as_object()
                    .ok_or_else(|| format!("{id}: slots must map names to component ids"))?;
                let mut out = Map::new();
                for (name, c) in slots {
                    let c = c
                        .as_str()
                        .ok_or_else(|| format!("{id}: slot {name} must be a component id"))?;
                    out.insert(name.clone(), nest(c, by_id, used, depth + 1)?);
                }
                node.insert(k.clone(), Value::Object(out));
            }
            k if NODE_KEYS.contains(&k) => {
                node.insert(k.to_string(), v.clone());
            }
            _ => {
                props.insert(k.clone(), v.clone());
            }
        }
    }
    if !props.is_empty() {
        node.insert("props".into(), Value::Object(props));
    }
    Ok(Value::Object(node))
}

/// Writes `value` at the JSON pointer `path` ("/" = the whole model).
fn set(model: &mut Value, path: &str, value: Value) -> Result<(), String> {
    let tokens: Vec<String> = path
        .split('/')
        .skip(1)
        .filter(|t| !t.is_empty())
        .map(|t| t.replace("~1", "/").replace("~0", "~"))
        .collect();
    if !path.starts_with('/') && !path.is_empty() {
        return Err(format!("path {path:?} must start with /"));
    }
    let Some((last, parents)) = tokens.split_last() else {
        *model = value;
        return Ok(());
    };
    let mut at = model;
    for t in parents {
        let obj = at
            .as_object_mut()
            .ok_or_else(|| format!("{path}: {t} is inside a value that isn't an object"))?;
        at = obj.entry(t.clone()).or_insert_with(|| Value::Object(Map::new()));
    }
    at.as_object_mut()
        .ok_or_else(|| format!("{path}: the parent isn't an object"))?
        .insert(last.clone(), value);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn weather() -> Vec<Value> {
        vec![
            json!({ "version": "1.0", "createSurface": { "surfaceId": "w", "catalogId": CORE_MICRO_CATALOG } }),
            json!({ "version": "1.0", "updateComponents": { "surfaceId": "w", "components": [
                { "id": "root", "component": "Stack", "align": "center", "gap": "sm", "children": ["icon", "temp", "rain"] },
                { "id": "icon", "component": "Icon", "name": "droplet", "color": "$color.accent" },
                { "id": "temp", "component": "Heading", "text": { "@path": "/temp" } },
                { "id": "rain", "component": "Text", "text": "Rain from 3 pm", "style": { "opacity": 0.7 } }
            ] } }),
            json!({ "version": "1.0", "updateDataModel": { "surfaceId": "w", "path": "/temp", "value": "12°" } }),
        ]
    }

    #[test]
    fn a2ui_messages_become_the_nested_surface() {
        let s = surface_from_messages(&weather()).unwrap().unwrap();
        assert_eq!(
            s.root,
            json!({ "id": "root", "component": "Stack", "props": { "align": "center", "gap": "sm" }, "children": [
                { "id": "icon", "component": "Icon", "props": { "name": "droplet", "color": "$color.accent" } },
                { "id": "temp", "component": "Heading", "props": { "text": { "@path": "/temp" } } },
                { "id": "rain", "component": "Text", "style": { "opacity": 0.7 }, "props": { "text": "Rain from 3 pm" } }
            ] })
        );
        assert_eq!(s.data, Some(json!({ "temp": "12°" }).as_object().unwrap().clone()));
        s.check().unwrap();
    }

    #[test]
    fn a_surface_argument_may_be_either_form() {
        let a2ui = surface_arg(&Value::Array(weather())).unwrap().unwrap();
        let nested = surface_arg(&serde_json::to_value(&a2ui).unwrap()).unwrap().unwrap();
        assert_eq!(a2ui, nested);
        assert_eq!(surface_arg(&Value::Null).unwrap(), None);
        assert!(surface_arg(&json!({ "version": "1.0" }))
            .unwrap_err()
            .contains("updateComponents"));
    }

    #[test]
    fn later_messages_replace_and_delete() {
        let mut m = weather();
        m.push(
            json!({ "version": "1.0", "updateComponents": { "surfaceId": "w", "components": [
            { "id": "rain", "component": "Text", "text": "Dry all day" }] } }),
        );
        let s = surface_from_messages(&m).unwrap().unwrap();
        assert_eq!(s.root["children"][2]["props"]["text"], "Dry all day");
        m.push(json!({ "version": "1.0", "deleteSurface": { "surfaceId": "w" } }));
        assert_eq!(surface_from_messages(&m).unwrap(), None);
    }

    #[test]
    fn what_the_arc_cannot_take_is_named() {
        let bad = |c: Value| {
            surface_from_messages(&[
                json!({ "version": "1.0", "updateComponents": { "surfaceId": "w", "components": c } }),
            ])
            .unwrap_err()
        };
        assert!(bad(json!([{ "id": "x", "component": "Text" }])).contains("\"root\""));
        assert!(bad(json!([{ "id": "root", "component": "List", "children": { "path": "/rows" } }])).contains("componentId"));
        assert!(bad(json!([{ "id": "root", "component": "Stack", "children": ["root"] }])).contains("inside itself"));
        assert!(bad(json!([{ "id": "root", "component": "Stack", "children": ["nope"] }])).contains("nope"));
        let other = surface_from_messages(&[
            json!({ "version": "1.0", "createSurface": { "surfaceId": "w", "catalogId": "https://ui.exponential.at/catalogs/core/v1" } }),
        ]);
        assert!(other.unwrap_err().contains("catalogId"));
        assert!(surface_from_messages(&[json!({ "version": "0.9", "deleteSurface": {} })]).is_err());
    }
}

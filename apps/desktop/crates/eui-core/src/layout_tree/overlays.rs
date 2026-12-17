//! Overlay natives (Dialog, Drawer, Popover, Tooltip, Menu), menus with
//! checkbox / label / separator entries and TWO levels of submenus
//! (#EXP-2696), and the
//! Toast band. The trigger stays inline; the content is a LAYER with its own
//! root (`<owner>.content`), placed by the surface against the viewport, an
//! anchor or a point. Round 3: `Menu` replaces DropdownMenu + ContextMenu
//! (`openOn: press` = its ONE child is the trigger, `contextmenu` = its ONE
//! child is the target region, opened at the pointer).

use serde_json::{json, Value};

use super::{bool_prop, js, str_prop, Builder, LNode, LayerPlacement, NodeKind, ToastSpec};
use crate::overlay::{OverlayAlign, OverlaySide};
use crate::theme::RecipeQuery;
use crate::types::UiNode;

/// True for a `Menu` opened by a right click / long press (`openOn:
/// contextmenu`): its ONE child is the target region.
pub fn is_context_menu(component: &str, props: &crate::types::Props) -> bool {
    component == "Menu" && str_prop(props, "openOn") == Some("contextmenu")
}

/// #EXP-2696: how deep submenus nest (a submenu's entry may itself be a
/// submenu, once).
pub const MENU_SUBMENU_DEPTH: usize = 2;

/// Toasts visible at once (the newest three).
pub const MAX_TOASTS: usize = 3;

impl Builder<'_, '_> {
    /// A layer root with an id suffix (`<owner>.<part><suffix>`).
    fn layer_root_suffixed(&mut self, owner: &LNode, part: &str, suffix: &str, style: Value) -> (u32, u32) {
        let (layer, root) = self.layer_root(owner, part, style);
        if !suffix.is_empty() {
            let id = format!("{}.{part}{suffix}", owner.id);
            self.nodes[root as usize].id = id;
        }
        (layer, root)
    }

    pub(crate) fn overlay(&mut self, index: u32, node: &UiNode, scope: &str) {
        let owner = self.nodes[index as usize].clone();
        let layer_parent = owner.layer;
        let kind = owner.component.clone();
        let context_menu = is_context_menu(&owner.component, &owner.props);
        let press_menu = kind == "Menu" && !context_menu;
        // #EXP-2460 (overlay-geometry.json `sheet`): on a touch phone a press
        // Menu opens as a bottom action sheet (the Drawer bottom-sheet path).
        let sheet = press_menu && self.ctx.menu_sheet;
        // Round 2 §7: the overlay is LAYOUT-TRANSPARENT: the wrapper is the
        // flex item and takes the parent's alignment. A control trigger
        // (Button, Toggle) keeps its own size at the wrapper's start (VAPP-128:
        // the wrapper is no longer pinned to flex-start, so a Menu button in
        // a centred or end-aligned row lines up with its siblings); any other
        // trigger (a Link, a Box) fills the wrapper. A press Menu's trigger
        // is its ONE child (no `trigger` slot).
        let slot_trigger = if press_menu { node.children.first() } else { node.slots.as_ref().and_then(|s| s.get("trigger")) };
        let fills = slot_trigger.is_some_and(|t| !matches!(t.component.as_str(), "Button" | "Toggle"));
        // VAPP-276: `anchor` names a node elsewhere in the surface: the
        // overlay opens against THAT node, which becomes its trigger
        // (`link_anchors` after the build). A press Menu with an anchor and
        // no child draws no default trigger.
        let anchor_id = if matches!(kind.as_str(), "Popover" | "Menu") && !context_menu { str_prop(&owner.props, "anchor").filter(|s| !s.is_empty()).map(str::to_string) } else { None };
        let default_trigger = press_menu && anchor_id.is_none();
        if context_menu {
            self.style_default(index, &[("display", json!("flex")), ("flexDirection", json!("column"))]);
        } else if fills {
            self.style_default(index, &[("display", json!("flex")), ("flexDirection", json!("row")), ("alignItems", json!("stretch"))]);
        } else if slot_trigger.is_none() && !default_trigger && kind != "Tooltip" {
            // No trigger at all (a DockCard's sheet, a controlled Dialog): the
            // wrapper lays out nothing, pinned to the start at zero size.
            self.style_default(index, &[("display", json!("flex")), ("flexDirection", json!("row")), ("alignSelf", json!("flex-start"))]);
        } else {
            self.style_default(index, &[("display", json!("flex")), ("flexDirection", json!("row")), ("alignItems", json!("flex-start"))]);
        }
        let mut anchor: Option<u32> = None;
        if let Some(trigger) = slot_trigger {
            anchor = self.add(trigger, Some(index), layer_parent, scope, false);
            if let Some(a) = anchor.filter(|_| fills) {
                self.style_default(a, &[("flexGrow", json!(1)), ("minWidth", json!(0))]);
            }
        } else if default_trigger {
            // No child: the default outline Button from label / icon.
            let label = owner.props.get("label").cloned().unwrap_or_else(|| Value::String(self.string("menu")));
            let mut props = json!({"label": label, "variant": "outline"});
            if let Some(icon) = owner.props.get("icon") {
                props["icon"] = icon.clone();
                if owner.props.get("label").is_none() {
                    props["size"] = json!("icon");
                }
            }
            let t = self.part(&owner, "trigger", "Button", NodeKind::Leaf, json!({}), props);
            anchor = Some(t);
        } else if kind == "Tooltip" {
            // A tooltip wraps its children as the anchor.
            let wrap = self.part(&owner, "anchor", "Box", NodeKind::Container, json!({"display": "flex", "flexDirection": "row"}), json!({}));
            self.nodes[wrap as usize].part_query = None;
            self.children_of(wrap, node, scope, false);
            anchor = Some(wrap);
        } else if context_menu {
            // The target region: the child, inline.
            self.children_of(index, node, scope, false);
        }
        let open_on_hover = kind == "Tooltip" || str_prop(&owner.props, "openOn") == Some("hover");
        if let Some(a) = anchor {
            self.nodes[a as usize].pressable |= !open_on_hover;
            self.nodes[a as usize].trigger_for = Some(owner.id.clone());
        }
        // #EDE-297: a Tooltip with nothing to say stays closed (eDE's taskbar:
        // a running app's hover previews name its windows instead).
        let silent = kind == "Tooltip" && owner.props.get("content").is_none_or(|c| c.as_str().is_some_and(|t| t.trim().is_empty()) || c.is_null());
        let open = self.is_open(&owner.id, &owner.props, false) && !silent;
        if let Some(a) = anchor.filter(|_| open) {
            self.add_state(a, "open");
        }
        if !open {
            if let Some(target) = anchor_id {
                self.anchor_links.push(super::AnchorLink { target, owner: owner.id.clone(), root: None, open: false, hover: open_on_hover });
            }
            return;
        }
        let raw_side = self.responsive_prop(&owner.props, "side");
        // #VAPP-277: `start` / `end` = a LOGICAL side (inline start / end:
        // left / right in LTR, mirrored in RTL); the Sidebar rail's tooltips
        // point into the content this way (never authored: not in the enum).
        let logical = matches!(raw_side.as_ref().and_then(Value::as_str), Some("start" | "end"));
        let side = match raw_side.as_ref().and_then(Value::as_str) {
            Some("end") => Some(OverlaySide::Right),
            Some("start") => Some(OverlaySide::Left),
            other => other.and_then(OverlaySide::parse),
        };
        // VAPP-276: `align` along the side (Popover centre, Menu start).
        let align = self.responsive_prop(&owner.props, "align").and_then(|v| v.as_str().and_then(OverlayAlign::parse));
        let point = self.ctx.local.context_point.get(&owner.id).copied();
        let placement = match kind.as_str() {
            "Dialog" => LayerPlacement::Centered,
            "Drawer" => LayerPlacement::Edge(side.unwrap_or(OverlaySide::Bottom)),
            "Tooltip" => LayerPlacement::Anchored { anchor: anchor.unwrap_or(index), side: side.unwrap_or(OverlaySide::Top), align: OverlayAlign::Center },
            "Menu" if context_menu => match point {
                Some((x, y)) => LayerPlacement::AtPoint { x, y },
                None => LayerPlacement::Anchored { anchor: index, side: OverlaySide::Bottom, align: OverlayAlign::Start },
            },
            "Menu" if sheet => LayerPlacement::Edge(OverlaySide::Bottom),
            "Menu" => LayerPlacement::Anchored { anchor: anchor.unwrap_or(index), side: side.unwrap_or(OverlaySide::Bottom), align: align.unwrap_or(OverlayAlign::Start) },
            _ => LayerPlacement::Anchored { anchor: anchor.unwrap_or(index), side: side.unwrap_or(OverlaySide::Bottom), align: align.unwrap_or(OverlayAlign::Center) },
        };
        // #EXP-2549: a `panel` Dialog = the settings frame its children fill
        // (no padding, gap or head: the theme's `size: panel` recipe and the
        // pass's PANEL_* size); below `sm` a full-screen sheet.
        let panel = kind == "Dialog" && str_prop(&owner.props, "size") == Some("panel");
        let panel_sheet = panel && {
            self.responsive = true;
            self.ctx.breakpoint.is_none()
        };
        let content_style = match kind.as_str() {
            "Dialog" if panel => json!({"display": "flex", "flexDirection": "column", "width": "100%", "height": "100%", "overflow": "hidden"}),
            "Dialog" => json!({"display": "flex", "flexDirection": "column", "gap": "$spacing.md", "padding": "$spacing.lg", "borderRadius": "$radius.xl", "width": "100%"}),
            "Drawer" => match placement {
                LayerPlacement::Edge(OverlaySide::Top | OverlaySide::Bottom) => json!({"display": "flex", "flexDirection": "column", "gap": "$spacing.md", "padding": "$spacing.lg", "width": "100%"}),
                _ => json!({"display": "flex", "flexDirection": "column", "gap": "$spacing.md", "padding": "$spacing.lg", "height": "100%", "width": "100%"}),
            },
            "Tooltip" => json!({"display": "flex", "flexDirection": "row", "paddingHorizontal": "$spacing.sm", "paddingVertical": "$spacing.xs", "borderRadius": "$radius.md"}),
            "Menu" if sheet => json!({"display": "flex", "flexDirection": "column", "gap": "$spacing.md", "padding": "$spacing.lg", "width": "100%"}),
            "Menu" => json!({"display": "flex", "flexDirection": "column", "padding": "$spacing.xs", "borderRadius": "$radius.md", "minWidth": 160}),
            _ => json!({"display": "flex", "flexDirection": "column", "gap": "$spacing.md", "padding": "$spacing.md", "borderRadius": "$radius.md"}),
        };
        let (layer, root) = self.layer_root(&owner, "content", content_style);
        if panel_sheet {
            // Full screen: square and borderless whatever the theme's
            // content recipe (the author-key path wins over the recipe).
            let n = &mut self.nodes[root as usize];
            n.base_style.insert("borderRadius".into(), json!(0));
            n.base_style.insert("borderWidth".into(), json!(0));
            n.authored_keys.extend(["borderRadius".to_string(), "borderWidth".to_string()]);
        }
        if sheet {
            // The sheet's chrome is the Drawer's (its content recipe at the
            // bottom edge); the rows stay the Menu's.
            let props = self.ctx.recipes.native_recipe_props("Drawer", &super::obj(json!({"side": "bottom", "dismissible": true})));
            self.nodes[root as usize].part_query = Some(RecipeQuery::new("Drawer", "content", props, vec!["open".into()]));
            self.nodes[root as usize].macro_query = None;
        }
        if matches!(kind.as_str(), "Dialog" | "Drawer") {
            // Round 2: the dialog's name — its title, else `$string.dialog`.
            let label = str_prop(&owner.props, "title").map(str::to_string).unwrap_or_else(|| self.string("dialog"));
            self.default_a11y(root, "label", json!(label));
        }
        let owner_now = self.nodes[index as usize].clone();
        let mut scroll_body = None;
        let dismissible = owner.props.get("dismissible").and_then(Value::as_bool).unwrap_or(true);
        match kind.as_str() {
            "Dialog" | "Drawer" => {
                if kind == "Drawer" && matches!(placement, LayerPlacement::Edge(OverlaySide::Bottom)) && owner.props.get("dragToDismiss").and_then(Value::as_bool).unwrap_or(true) {
                    self.part_in(root, &owner_now, "handle", "Box", NodeKind::Container, json!({"width": 40, "height": 4, "borderRadius": "$radius.full", "alignSelf": "center", "flexShrink": 0}), json!({}), "");
                }
                if let Some(t) = str_prop(&owner.props, "title").filter(|_| !panel) {
                    let t = t.to_string();
                    let n = self.text_part(root, &owner_now, "title", &t, "title", "");
                    self.nodes[n as usize].base_style.insert("flexShrink".into(), json!(0));
                }
                if let Some(d) = str_prop(&owner.props, "description").filter(|_| !panel) {
                    let d = d.to_string();
                    let n = self.text_part(root, &owner_now, "description", &d, "muted", "");
                    self.nodes[n as usize].base_style.insert("flexShrink".into(), json!(0));
                }
                // The body scrolls when the content is taller than the viewport.
                let body_style = if panel {
                    json!({"display": "flex", "flexDirection": "column", "flexGrow": 1, "flexShrink": 1, "flexBasis": 0, "minHeight": 0})
                } else {
                    json!({"display": "flex", "flexDirection": "column", "gap": "$spacing.md", "flexShrink": 1, "minHeight": 0, "overflowY": "auto"})
                };
                let body = self.part_in(root, &owner_now, "body", "Box", NodeKind::Container, body_style, json!({}), "");
                self.nodes[body as usize].part_query = None;
                scroll_body = (!panel).then_some(body);
                self.children_of(body, node, scope, false);
                if panel {
                    // The children share the panel's height, each full width.
                    for c in self.nodes[body as usize].children.clone() {
                        self.style_default(c, &[("flexGrow", json!(1)), ("flexShrink", json!(1)), ("flexBasis", json!(0)), ("minHeight", json!(0))]);
                    }
                }
                if let Some(footer) = node.slots.as_ref().and_then(|s| s.get("footer")) {
                    let f = self.part_in(root, &owner_now, "footer", "Box", NodeKind::Container, json!({"display": "flex", "flexDirection": "row", "justifyContent": "flex-end", "gap": "$spacing.sm", "flexShrink": 0}), json!({}), "");
                    self.add(footer, Some(f), layer, scope, false);
                }
                if kind == "Dialog" && dismissible {
                    let label = self.string("close");
                    let close = self.part_in(root, &owner_now, "close", "Button", NodeKind::Leaf, json!({"position": "absolute", "top": "$spacing.sm", "insetInlineEnd": "$spacing.sm"}), json!({"icon": super::builtin_icon("Dialog.close"), "variant": "ghost", "size": "icon", "label": label}), "");
                    self.nodes[close as usize].pressable = true;
                }
            }
            "Tooltip" => {
                let text = owner.props.get("content").map(js).unwrap_or_default();
                self.text_part(root, &owner_now, "label", &text, "caption", "");
            }
            "Menu" if sheet => {
                // #EXP-2460: the Drawer's handle, then the rows in a body
                // that scrolls when they are taller than the sheet's cap.
                let h = self.part_in(root, &owner_now, "handle", "Box", NodeKind::Container, json!({"width": 40, "height": 4, "borderRadius": "$radius.full", "alignSelf": "center", "flexShrink": 0}), json!({}), "");
                self.nodes[h as usize].part_query = Some(RecipeQuery::new("Drawer", "handle", crate::types::Props::new(), Vec::new()));
                self.nodes[h as usize].macro_query = None;
                let body = self.part_in(root, &owner_now, "body", "Box", NodeKind::Container, json!({"display": "flex", "flexDirection": "column", "flexShrink": 1, "minHeight": 0, "overflowY": "auto"}), json!({}), "");
                self.nodes[body as usize].part_query = None;
                self.nodes[body as usize].macro_query = None;
                let items = owner.props.get("items").and_then(Value::as_array).cloned().unwrap_or_default();
                scroll_body = Some(self.menu_sheet_rows(body, &owner_now, &items));
            }
            "Menu" => {
                let items = owner.props.get("items").and_then(Value::as_array).cloned().unwrap_or_default();
                self.menu_items(root, &owner_now, &items, "", false);
                scroll_body = Some(root);
            }
            _ => {
                self.children_of(root, node, scope, false);
            }
        }
        let modal = kind == "Dialog" || kind == "Drawer" || sheet;
        self.push_layer(layer, root, &owner_now, placement, modal, dismissible, false, scroll_body);
        if panel {
            if let Some(spec) = self.layers.last_mut() {
                spec.panel = Some(panel_sheet);
            }
        }
        if sheet {
            // Every painter presents it through its Drawer sheet (scrim,
            // slide, drag down, back), the layer's owner still the Menu.
            if let Some(spec) = self.layers.last_mut() {
                spec.kind = "Drawer".into();
            }
        }
        // `matchAnchorWidth`: a Popover's panel is exactly its anchor's width
        // (the `anchor` node, else its trigger).
        let exact = kind == "Popover" && owner.props.get("matchAnchorWidth").and_then(Value::as_bool) == Some(true);
        if let Some(spec) = self.layers.last_mut() {
            spec.mirror |= logical;
            spec.exact_anchor_width = exact;
        }
        if let Some(target) = anchor_id {
            self.anchor_links.push(super::AnchorLink { target, owner: owner.id.clone(), root: Some(root), open: true, hover: open_on_hover });
        }
    }

    /// #EXP-2696: a phone sheet's rows: the open submenu (`local.submenu`,
    /// a path) REPLACES the menu's rows with its own, headed by the `back`
    /// row (the `Menu.back` glyph + `$string.back` on the `item` look) that
    /// goes up one level; a searchable one keeps its head on top. Returns
    /// the node that scrolls.
    fn menu_sheet_rows(&mut self, body: u32, owner: &LNode, items: &[Value]) -> u32 {
        let path = self.ctx.local.submenu.get(&owner.id).cloned().unwrap_or_default();
        let mut level: Vec<Value> = items.to_vec();
        let mut entry: Option<Value> = None;
        let mut walked: Vec<usize> = Vec::new();
        for &i in path.iter().take(MENU_SUBMENU_DEPTH) {
            let Some(item) = level.get(i).filter(|it| it.get("kind").and_then(Value::as_str) == Some("submenu")).cloned() else { break };
            walked.push(i);
            level = item.get("items").and_then(Value::as_array).cloned().unwrap_or_default();
            entry = Some(item);
        }
        let Some(entry) = entry else {
            self.menu_items(body, owner, items, "", true);
            return body;
        };
        let suffix: String = walked.iter().map(|i| format!(".{i}")).collect();
        let back = self.part_in(body, owner, "back", "Box", NodeKind::Container, json!({"display": "flex", "flexDirection": "row", "alignItems": "center", "gap": "$spacing.sm", "flexShrink": 0}), json!({"kind": "back"}), "");
        if let Some(q) = &mut self.nodes[back as usize].part_query {
            q.part = "item".to_string();
        }
        self.query_prop(back, "destructive", Value::Bool(false));
        self.nodes[back as usize].pressable = true;
        let text = self.string("back");
        let icon = super::builtin_icon("Menu.back").unwrap_or("ui-chevron-left");
        let l = self.part_in(back, owner, "itemLabel", "Text", NodeKind::Leaf, json!({"flexGrow": 1, "flexShrink": 1, "minWidth": 0}), json!({"text": text, "lines": 1, "icon": icon}), ".back");
        self.nodes[l as usize].part_query = None;
        if entry.get("searchable").and_then(Value::as_bool) == Some(true) {
            self.menu_search(body, owner, &entry, &suffix);
            return self.slot_of_id(&format!("{}.list{suffix}", owner.id)).unwrap_or(body);
        }
        self.menu_items(body, owner, &level, &suffix, true);
        body
    }

    ///
    /// #EXP-2696: submenus nest TWO levels; the open ones are a path
    /// (`local.submenu`: the row index at each depth, `prefix` = this
    /// level's). `sheet` = a phone sheet's rows: a submenu row opens no
    /// layer (the sheet replaces its rows, `menu_sheet_rows`).
    pub(crate) fn menu_items(&mut self, parent: u32, owner: &LNode, items: &[Value], prefix: &str, sheet: bool) {
        let here: Vec<usize> = prefix.split('.').filter_map(|p| p.parse().ok()).collect();
        let open_sub = if sheet || here.len() >= MENU_SUBMENU_DEPTH {
            None
        } else {
            self.ctx.local.submenu.get(&owner.id).filter(|p| p.len() > here.len() && p.starts_with(&here)).map(|p| p[here.len()])
        };
        // #EXP-1629: the row whose `preview` shows (`crate::menu_preview`).
        let shown_preview = self.ctx.local.menu_preview.get(&owner.id).and_then(|m| m.shown.clone());
        for (i, item) in items.iter().enumerate() {
            let suffix = format!("{prefix}.{i}");
            let kind = item.get("kind").and_then(Value::as_str).unwrap_or(if item.get("separator").and_then(Value::as_bool) == Some(true) { "separator" } else { "item" });
            match kind {
                "separator" => {
                    self.part_in(parent, owner, "separator", "Box", NodeKind::Container, json!({"height": 1, "marginVertical": "$spacing.xs", "flexShrink": 0}), json!({}), &suffix);
                }
                "label" => {
                    let text = item.get("label").map(js).unwrap_or_default();
                    self.text_part(parent, owner, "label", &text, "caption", &suffix);
                }
                _ => {
                    let disabled = item.get("disabled").and_then(Value::as_bool).unwrap_or(false);
                    let checked = item.get("checked").and_then(Value::as_bool).unwrap_or(false);
                    let label = item.get("label").map(js).unwrap_or_default();
                    let mut props = json!({"text": label, "value": item.get("value").cloned().unwrap_or(Value::Null), "kind": kind, "disabled": disabled, "lines": 1});
                    if kind == "checkbox" || kind == "switch" {
                        props["checked"] = json!(checked);
                    }
                    let destructive = item.get("destructive").and_then(Value::as_bool) == Some(true);
                    if destructive {
                        props["destructive"] = json!(true);
                    }
                    // #EXP-2696: a `keepOpen` action fires `select` and the
                    // menu stays open (multi-pick).
                    if item.get("keepOpen").and_then(Value::as_bool) == Some(true) {
                        props["keepOpen"] = json!(true);
                    }
                    // #EXP-1629: an action or checkbox row with a `preview`
                    // (a submenu parent's own is ignored).
                    let preview = item.get("preview").filter(|p| !p.is_null() && kind != "submenu").cloned();
                    if preview.is_some() {
                        props["hasPreview"] = json!(true);
                    }
                    let row = self.part_in(parent, owner, "item", "Box", NodeKind::Container, json!({"display": "flex", "flexDirection": "row", "alignItems": "center", "gap": "$spacing.sm"}), props, &suffix);
                    // #EXP-1629 (catalog/recipes.json Menu `destructive`): the
                    // row's recipe discriminator, always concrete.
                    self.query_prop(row, "destructive", Value::Bool(destructive));
                    self.nodes[row as usize].pressable = !disabled;
                    if disabled {
                        self.add_state(row, "disabled");
                    }
                    if kind == "checkbox" {
                        if checked {
                            self.add_state(row, "checked");
                        }
                        let glyph = format!("{}.check", owner.component);
                        let c = self.icon_part(row, owner, "check", &glyph, &suffix);
                        if !checked {
                            self.nodes[c as usize].base_style.insert("visibility".into(), json!("hidden"));
                        }
                    }
                    let mut label_props = json!({"text": label, "lines": 1});
                    self.menu_row_lead(row, owner, item, &suffix, &mut label_props);
                    let l = self.part_in(row, owner, "itemLabel", "Text", NodeKind::Leaf, json!({"flexGrow": 1, "flexShrink": 1, "minWidth": 0}), label_props, &suffix);
                    self.nodes[l as usize].part_query = None;
                    self.menu_row_detail(row, owner, item, &suffix);
                    if let Some(shortcut) = item.get("shortcut").map(js) {
                        self.text_part(row, owner, "shortcut", &shortcut, "muted", &suffix);
                    }
                    if kind == "switch" {
                        if checked {
                            self.add_state(row, "checked");
                        }
                        self.menu_switch(row, owner, checked, disabled, &suffix);
                    }
                    if let Some(surface) = preview.filter(|_| shown_preview.as_deref() == suffix.strip_prefix('.')) {
                        self.menu_preview_layer(row, owner, surface, &suffix);
                    }
                    if kind == "submenu" {
                        let glyph = format!("{}.submenuIndicator", owner.component);
                        self.icon_part(row, owner, "submenuIndicator", &glyph, &suffix);
                        if open_sub == Some(i) {
                            self.add_state(row, "open");
                            let sub_items = item.get("items").and_then(Value::as_array).cloned().unwrap_or_default();
                            // EXP-1259: a searchable submenu = the search list
                            // (head, filtered rows, fade), its list scrolls.
                            let searchable = item.get("searchable").and_then(Value::as_bool) == Some(true);
                            let style = if searchable {
                                json!({"display": "flex", "flexDirection": "column", "padding": "$spacing.xs", "borderRadius": "$radius.md", "minWidth": 240})
                            } else {
                                json!({"display": "flex", "flexDirection": "column", "padding": "$spacing.xs", "borderRadius": "$radius.md", "minWidth": 160})
                            };
                            let (layer, root) = self.layer_root_suffixed(owner, "content", &suffix, style);
                            let scroll = if searchable {
                                self.menu_search(root, owner, item, &suffix);
                                self.slot_of_id(&format!("{}.list{suffix}", owner.id))
                            } else {
                                self.menu_items(root, owner, &sub_items, &suffix, false);
                                Some(root)
                            };
                            self.push_layer(layer, root, owner, LayerPlacement::Anchored { anchor: row, side: OverlaySide::Right, align: OverlayAlign::Start }, false, true, false, scroll);
                            if let Some(spec) = self.layers.last_mut() {
                                spec.mirror = true;
                            }
                        }
                    }
                }
            }
        }
    }

    /// FEED-316: a `switch` entry's control at the row's trailing end: THE
    /// compact Switch track (its thumb painted inside, as the Switch
    /// component's `track`), styled by the `Switch/track` recipe under
    /// `size: compact`; the row takes the press, so the track is inert.
    pub(crate) fn menu_switch(&mut self, row: u32, owner: &LNode, checked: bool, disabled: bool, suffix: &str) -> u32 {
        let props = json!({"checked": checked, "disabled": disabled, "size": "compact"});
        let t = self.part_in(row, owner, "track", "Switch", NodeKind::Leaf, json!({"flexShrink": 0}), props.clone(), suffix);
        let query_props = self.ctx.recipes.native_recipe_props("Switch", props.as_object().unwrap_or(&serde_json::Map::new()));
        self.nodes[t as usize].part_query = Some(RecipeQuery::new("Switch", "track", query_props, Vec::new()));
        self.nodes[t as usize].macro_query = None;
        if checked {
            self.add_state(t, "checked");
        }
        t
    }

    /// #EXP-1629: a menu row's icon and mono `identifier` (a normal row and a
    /// searchable submenu's): before an identifier the icon leads as its own
    /// `itemIcon` glyph, otherwise it rides the label (`label_props`), tinted
    /// by `iconColor` either way (`$color.<name>`, or the host's resolved
    /// colour in bound data).
    pub(crate) fn menu_row_lead(&mut self, row: u32, owner: &LNode, item: &Value, suffix: &str, label_props: &mut Value) {
        let identifier = item.get("identifier").and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_string);
        if let Some(icon) = item.get("icon") {
            let tint = item.get("iconColor").filter(|c| c.is_string()).cloned();
            if identifier.is_some() {
                let g = self.part_in(row, owner, "itemIcon", "Icon", NodeKind::Leaf, json!({"flexShrink": 0}), json!({"name": icon.clone(), "size": "sm"}), suffix);
                self.nodes[g as usize].part_query = None;
                if let Some(color) = tint {
                    self.nodes[g as usize].base_style.insert("color".into(), color);
                }
            } else {
                label_props["icon"] = icon.clone();
                if let Some(color) = tint {
                    label_props["iconColor"] = color;
                }
            }
        }
        if let Some(identifier) = &identifier {
            let n = self.text_part(row, owner, "identifier", identifier, "muted", suffix);
            self.nodes[n as usize].base_style.insert("flexShrink".into(), json!(0));
            self.nodes[n as usize].props.insert("lines".into(), json!(1));
            self.nodes[n as usize].lines = Some(1);
        }
    }

    /// #EXP-1629: a menu row's muted `detail` after its label (a submenu
    /// parent's current value too).
    pub(crate) fn menu_row_detail(&mut self, row: u32, owner: &LNode, item: &Value, suffix: &str) {
        if let Some(detail) = item.get("detail").and_then(Value::as_str).filter(|s| !s.is_empty()) {
            let detail = detail.to_string();
            let n = self.text_part(row, owner, "detail", &detail, "muted", suffix);
            self.nodes[n as usize].base_style.insert("flexShrink".into(), json!(0));
            self.nodes[n as usize].props.insert("lines".into(), json!(1));
            self.nodes[n as usize].lines = Some(1);
        }
    }

    /// #EXP-1629: the shown `preview` of row `row`: its own layer (the
    /// `preview` part, `<menu>.preview<suffix>`) beside the row, the inline
    /// end first, `MENU_PREVIEW_OFFSET` off it, centred on it, holding the
    /// nested surface as an `Embed` leaf (`<menu>.preview<suffix>.surface`,
    /// no part: every painter mounts it as an Embed, and its `action` fires
    /// the Menu's own).
    fn menu_preview_layer(&mut self, row: u32, owner: &LNode, surface: Value, suffix: &str) {
        let (layer, root) = self.layer_root_suffixed(owner, "preview", suffix, json!({"display": "flex", "flexDirection": "column"}));
        let id = format!("{}.preview{suffix}.surface", owner.id);
        let mut leaf = self.blank(&id, "Embed", Some(root), layer, NodeKind::Leaf, &owner.scope);
        leaf.owner = Some(owner.id.clone());
        leaf.owner_component = Some(owner.component.clone());
        leaf.base_style = super::obj(json!({"alignSelf": "stretch"}));
        leaf.props = super::obj(json!({"surface": surface}));
        self.push(leaf);
        self.push_layer(layer, root, owner, LayerPlacement::Anchored { anchor: row, side: OverlaySide::Right, align: OverlayAlign::Center }, false, true, false, None);
        if let Some(spec) = self.layers.last_mut() {
            spec.mirror = true;
            spec.offset = Some(crate::layout::MENU_PREVIEW_OFFSET);
        }
    }

    /// A Toast: hidden in the main tree; open ones go to the toast band.
    pub(crate) fn toast(&mut self, index: u32, node: &UiNode) {
        self.nodes[index as usize].hidden = true;
        self.nodes[index as usize].kind = NodeKind::Leaf;
        let open = self.is_open(&node.id, &self.nodes[index as usize].props.clone(), true);
        if open {
            self.pending_toasts.push((index, node.clone()));
        }
    }

    /// The toast band: the newest three open toasts, newest nearest the edge.
    pub(crate) fn flush_toasts(&mut self) {
        let pending = std::mem::take(&mut self.pending_toasts);
        let skip = pending.len().saturating_sub(MAX_TOASTS);
        for (order, (index, _node)) in pending.into_iter().skip(skip).rev().enumerate() {
            let owner = self.nodes[index as usize].clone();
            let kind = str_prop(&owner.props, "type").unwrap_or("info").to_string();
            let (layer, root) = self.layer_root(&owner, "root", json!({"display": "flex", "flexDirection": "row", "alignItems": "flex-start", "gap": "$spacing.sm", "padding": "$spacing.md", "borderRadius": "$radius.lg", "minWidth": 240, "maxWidth": 420}));
            self.nodes[root as usize].live = Some(if kind == "error" { "assertive" } else { "polite" }.into());
            self.query_prop(root, "type", Value::String(kind.clone()));
            let glyph = format!("Toast.icon.{kind}");
            self.icon_part(root, &owner, "icon", &glyph, "");
            let body = self.part_in(root, &owner, "body", "Box", NodeKind::Container, json!({"display": "flex", "flexDirection": "column", "gap": "$spacing.xxs", "flexGrow": 1, "flexShrink": 1, "minWidth": 0}), json!({}), "");
            self.nodes[body as usize].part_query = None;
            let title = owner.props.get("title").map(js).unwrap_or_default();
            self.text_part(body, &owner, "title", &title, "label", "");
            if let Some(d) = owner.props.get("description").map(js) {
                self.text_part(body, &owner, "description", &d, "muted", "");
            }
            if let Some(label) = owner.props.get("actionLabel").map(js) {
                let a = self.part_in(root, &owner, "action", "Button", NodeKind::Leaf, json!({"flexShrink": 0}), json!({"label": label, "variant": "outline", "size": "sm"}), "");
                self.nodes[a as usize].pressable = true;
                self.nodes[a as usize].own_query = Some(RecipeQuery::new("Button", "root", self.ctx.recipes.native_recipe_props("Button", &self.nodes[a as usize].props.clone()), Vec::new()));
            }
            let dismissible = owner.props.get("dismissible").and_then(Value::as_bool).unwrap_or(true);
            if dismissible {
                let label = self.string("dismiss");
                let c = self.part_in(root, &owner, "close", "Button", NodeKind::Leaf, json!({"flexShrink": 0}), json!({"icon": super::builtin_icon("Toast.close"), "label": label, "variant": "ghost", "size": "icon"}), "");
                self.nodes[c as usize].pressable = true;
            }
            self.push_layer(layer, root, &owner, LayerPlacement::Toast { order: order as u32 }, false, dismissible, false, None);
            let duration = owner.props.get("duration").and_then(Value::as_f64).unwrap_or(5000.0);
            self.toasts.push(ToastSpec { id: owner.id.clone(), duration_ms: duration, kind });
        }
        let _ = bool_prop;
    }
}

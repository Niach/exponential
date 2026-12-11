//! Tabs, Accordion, Carousel and the windowed List.

use serde_json::{json, Value};

use super::{bool_prop, js, str_prop, Builder, ListSpec, NodeKind};
use crate::list::{ListWindow, VisibleRange, WINDOW_THRESHOLD};
use crate::types::UiNode;

impl Builder<'_, '_> {
    pub(crate) fn tabs(&mut self, index: u32, node: &UiNode, scope: &str) {
        let owner = self.nodes[index as usize].clone();
        let tabs = owner.props.get("tabs").and_then(Value::as_array).cloned().unwrap_or_default();
        let values: Vec<String> = tabs.iter().map(|t| t.get("value").map(js).unwrap_or_default()).collect();
        let active = self
            .ctx
            .local
            .tabs
            .get(&owner.id)
            .cloned()
            .or_else(|| owner.props.get("value").map(js))
            .filter(|v| values.contains(v))
            .or_else(|| values.first().cloned())
            .unwrap_or_default();
        self.style_default(index, &[("display", json!("flex")), ("flexDirection", json!("column"))]);
        if str_prop(&owner.props, "variant") == Some("strip") {
            self.tab_strip(&owner, &tabs, &values, &active);
        } else {
            self.tab_pills(&owner, &tabs, &values, &active);
        }
        // #EXP-2696: header only: a Tabs with NO children draws no `content`
        // part at all (`value` + `change` are the whole API).
        let count = self.child_keys(node, scope).len();
        if count == 0 {
            return;
        }
        let content = self.part(&owner, "content", "Box", NodeKind::Container, json!({"display": "flex", "flexDirection": "column"}), json!({}));
        if bool_prop(&owner.props, "swipeable") {
            self.tab_pages(&owner, content, node, scope, count, values.iter().position(|v| *v == active).unwrap_or(0));
            return;
        }
        for i in 0..count {
            let hidden = values.get(i) != Some(&active);
            self.one_child(content, node, i, scope, hidden);
        }
    }

    /// FEED-200: a `swipeable` Tabs' panels: the active one in flow, its
    /// neighbours stacked over it (out of flow, inert, hidden from AT) one
    /// measured width to either side, the content clipping them. Only
    /// paint-time transforms move them: by the live swipe's drawn offset
    /// while a finger is down, else animated (`$motion.standard`, snapped
    /// under reduced motion by every painter) back to rest; the neighbours
    /// join once the pager is measured (`Surface::fit_tab_pagers`).
    fn tab_pages(&mut self, owner: &super::LNode, content: u32, node: &UiNode, scope: &str, count: usize, active: usize) {
        self.style_default(content, &[("position", json!("relative")), ("overflow", json!("hidden"))]);
        let pager = self.ctx.local.tab_pager.get(&owner.id).cloned().filter(|p| p.width > 0.0);
        let drag = self.ctx.local.tab_swipe.get(&owner.id).copied();
        for i in 0..count {
            let side = i as i64 - active as i64;
            let shown = side == 0 || (side.abs() == 1 && pager.is_some());
            let Some(child) = self.one_child(content, node, i, scope, !shown) else { continue };
            if !shown {
                continue;
            }
            let (width, rtl) = pager.as_ref().map(|p| (p.width, p.rtl)).unwrap_or((0.0, false));
            let x = if rtl { -side as f32 } else { side as f32 } * width + drag.unwrap_or(0.0);
            let mut style = vec![("transform", json!(format!("translate({x}px, 0px)")))];
            style.extend(pager_motion(drag.is_some()));
            if side != 0 {
                style.extend([("position", json!("absolute")), ("top", json!(0)), ("left", json!(0)), ("width", json!("100%")), ("pointerEvents", json!("none"))]);
                self.nodes[child as usize].accessibility = Some(json!({"hidden": true}));
            }
            self.style_default(child, &style);
        }
    }

    /// #EXP-2696 (round-10 §2, FEED-200's `thumb` renamed): the sliding
    /// `indicator` of EVERY Tabs: the selected header's chrome (the `tab`
    /// recipe, the `item` one on a strip, in the `selected` state) painted
    /// as its own box behind the headers, at the selected header's span as
    /// measured after a pass (`Surface::fit_tab_pagers`). Placed by
    /// `left`/`top`/`width`/`height` (list coordinates), so a painter tweens
    /// the whole frame over the node's `transition` (`$motion.standard` on
    /// `$ease.standard`). A swipeable Tabs' live drag moves it with the
    /// finger (interpolated towards the neighbour's span by the drawn offset,
    /// `swipe::swipe_indicator`), `transition: 0` while the finger is down.
    /// True = drawn (the selected header then drops its own fill, border
    /// colour and shadow).
    fn tab_indicator(&mut self, list: u32, owner: &super::LNode, values: &[String], active: &str, header: &str) -> bool {
        self.style_default(list, &[("position", json!("relative"))]);
        let at = values.iter().position(|v| v == active).unwrap_or(0);
        let span = self.ctx.local.tab_pager.get(&owner.id).cloned().and_then(|pager| pager.spans.get(at).copied().flatten().map(|s| (pager, s)));
        let Some((pager, (x0, y, w0, h))) = span else {
            // Before the headers are measured (the first pass): the node
            // already holds its place, not displayed, so its slot is in
            // pre-order with the headers' (painters walk slots in
            // pre-order) and it appears, without a slide, once measured.
            let indicator = self.part_in(list, owner, "indicator", "Box", NodeKind::Container, json!({"display": "none", "position": "absolute", "pointerEvents": "none"}), json!({}), "");
            self.nodes[indicator as usize].accessibility = Some(json!({"hidden": true}));
            return false;
        };
        let drag = self.ctx.local.tab_swipe.get(&owner.id).copied().filter(|_| bool_prop(&owner.props, "swipeable"));
        let (x, w) = match drag {
            Some(offset) => {
                let target = at as i64 + crate::swipe::swipe_step(f64::from(offset), pager.rtl);
                match usize::try_from(target).ok().and_then(|t| pager.spans.get(t).copied().flatten()) {
                    Some((tx, _, tw, _)) => {
                        let (x, w) = crate::swipe::swipe_indicator((x0.into(), w0.into()), (tx.into(), tw.into()), crate::swipe::swipe_progress(offset.into(), pager.width.into()));
                        (x as f32, w as f32)
                    }
                    None => (x0, w0),
                }
            }
            None => (x0, w0),
        };
        let mut style = vec![
            ("position", json!("absolute")),
            ("left", json!(x)),
            ("top", json!(y)),
            ("width", json!(w)),
            ("height", json!(h)),
            ("pointerEvents", json!("none")),
        ];
        style.extend(indicator_motion(drag.is_some()));
        let indicator = self.part_in(list, owner, "indicator", "Box", NodeKind::Container, json!({}), json!({}), "");
        let n = &mut self.nodes[indicator as usize];
        for (k, v) in style {
            n.base_style.insert(k.to_string(), v);
            n.authored_keys.push(k.to_string());
        }
        if let Some(q) = &mut n.part_query {
            q.part = header.to_string();
            q.states = vec!["selected".to_string()];
        }
        n.accessibility = Some(json!({"hidden": true}));
        self.query_prop(indicator, "selected", Value::Bool(true));
        true
    }

    /// #EXP-2696: a header the `indicator` paints for: none of its own
    /// selected chrome (fill, border colour, shadow); its text and icon
    /// colours stay.
    fn drop_selected_fill(&mut self, index: u32) {
        let n = &mut self.nodes[index as usize];
        for (k, v) in [("backgroundColor", json!("#00000000")), ("borderColor", json!("#00000000")), ("boxShadow", json!("$shadow.none"))] {
            n.base_style.insert(k.to_string(), v);
            n.authored_keys.push(k.to_string());
        }
    }

    /// #EXP-2696: the `separator` part before a tab with `separatorBefore`
    /// (any variant): a vertical hairline (its recipe: 1 × 16,
    /// `$color.border`), centred on the row, `$spacing.xs` either side; no
    /// tab (no focus stop, no press, hidden from AT).
    fn tab_separator(&mut self, list: u32, owner: &super::LNode, tab: &Value, i: usize) {
        if tab.get("separatorBefore").and_then(Value::as_bool) != Some(true) {
            return;
        }
        let s = self.part_in(list, owner, "separator", "Box", NodeKind::Container, json!({"alignSelf": "center", "flexShrink": 0, "marginHorizontal": "$spacing.xs"}), json!({}), &format!(".{i}"));
        self.nodes[s as usize].accessibility = Some(json!({"hidden": true}));
    }

    /// The tab leaf's props: title, one line, value, `icon` (+ #EXP-2696
    /// `iconColor`: tints the icon only), `count`.
    fn tab_props(tab: &Value, value: &str) -> Value {
        let mut props = json!({"text": tab.get("label").map(js).unwrap_or_default(), "lines": 1, "value": value});
        if let Some(icon) = tab.get("icon") {
            props["icon"] = icon.clone();
            if let Some(color) = tab.get("iconColor").filter(|c| c.is_string()) {
                props["iconColor"] = color.clone();
            }
        }
        if let Some(count) = tab.get("count") {
            props["count"] = count.clone();
        }
        if tab.get("disabled").and_then(Value::as_bool) == Some(true) {
            props["disabled"] = json!(true);
        }
        props
    }

    /// #EXP-2696: a `disabled` tab is muted (its recipe's `disabled` state)
    /// and takes no press, focus or key; else a pressable header.
    fn tab_pressable(&mut self, t: u32, tab: &Value) {
        if tab.get("disabled").and_then(Value::as_bool) == Some(true) {
            self.add_state(t, "disabled");
            self.nodes[t as usize].pressable = false;
        } else {
            self.nodes[t as usize].pressable = true;
        }
    }

    /// VAPP-279: the `strip` header row (the IDE's work tabs): per tab an
    /// `item` box (the chip: `selected` on the active one) holding the
    /// `tab` (icon + title, truncating) and its `close`; the tabs that do
    /// not fit (`local.tab_fit`, refitted after each pass by
    /// `Surface::fit_tab_strips`) stay laid out but out of flow and
    /// invisible (their widths keep feeding the fit), folded into the `+N`
    /// `more` button; then the `new` +. A live drag shows its preview
    /// order (`local.tab_order`).
    fn tab_strip(&mut self, owner: &super::LNode, tabs: &[Value], values: &[String], active: &str) {
        let n = tabs.len();
        let order: Vec<usize> = self.ctx.local.tab_order.get(&owner.id).filter(|o| o.len() == n && (0..n).all(|i| o.contains(&i))).cloned().unwrap_or_else(|| (0..n).collect());
        let fit = self.ctx.local.tab_fit.get(&owner.id).cloned();
        let shown = |i: usize| fit.as_ref().is_none_or(|f| f.contains(&i));
        let closable = matches!(str_prop(&owner.props, "closable"), Some("hover" | "always"));
        let folded = json!({"position": "absolute", "top": 0, "insetInlineStart": 0, "visibility": "hidden", "pointerEvents": "none"});
        let list = self.part(owner, "list", "Box", NodeKind::Container, json!({"display": "flex", "flexDirection": "row", "alignItems": "center", "alignSelf": "stretch", "position": "relative"}), json!({}));
        let thumbed = self.tab_indicator(list, owner, values, active, "item");
        for &i in &order {
            let tab = &tabs[i];
            if shown(i) {
                self.tab_separator(list, owner, tab, i);
            }
            let selected = values[i] == active;
            let mut style = json!({"display": "flex", "flexDirection": "row", "alignItems": "center", "flexShrink": 0, "minWidth": 0, "maxWidth": crate::layout::TAB_STRIP_MAX_WIDTH});
            // The IDE's chip: the × sits `$spacing.xs` from the end border
            // and from the title (round-7 contract, Tabs strip).
            if closable {
                style["paddingInlineEnd"] = json!("$spacing.xs");
            }
            if !shown(i) {
                for (k, v) in folded.as_object().into_iter().flatten() {
                    style[k] = v.clone();
                }
            }
            let item = self.part_in(list, owner, "item", "Box", NodeKind::Container, style, json!({"value": values[i]}), &format!(".{i}"));
            if thumbed && selected {
                self.drop_selected_fill(item);
            }
            self.query_prop(item, "selected", Value::Bool(selected));
            if selected {
                self.add_state(item, "selected");
            }
            let props = Self::tab_props(tab, &values[i]);
            let mut tab_style = json!({"display": "flex", "flexDirection": "row", "alignItems": "center", "flexShrink": 1, "minWidth": 0});
            if closable {
                tab_style["paddingInlineEnd"] = json!("$spacing.xs");
            }
            let t = self.part_in(item, owner, "tab", "Text", NodeKind::Leaf, tab_style, props, &format!(".{i}"));
            self.query_prop(t, "selected", Value::Bool(selected));
            if selected {
                self.add_state(t, "selected");
            }
            self.tab_pressable(t, tab);
            if closable {
                let name = tab.get("label").map(js).unwrap_or_default();
                let label = self.string_with("closeTab", &[("name", &name)]);
                let c = self.part_in(item, owner, "close", "Button", NodeKind::Leaf, json!({"flexShrink": 0, "alignSelf": "center"}), json!({"icon": super::builtin_icon("Tabs.close"), "label": label, "variant": "ghost", "size": "icon", "value": values[i]}), &format!(".{i}"));
                self.nodes[c as usize].pressable = true;
            }
        }
        // `+N`: always built (folded while nothing overflows) so the fit
        // knows its width before it shows.
        let hidden = fit.as_ref().map(|f| n.saturating_sub(f.len())).unwrap_or(0);
        let count = hidden.to_string();
        let text = self.string_with("morePictures", &[("count", &count)]);
        let label = self.string_with("moreTabs", &[("count", &count)]);
        let mut style = json!({"display": "flex", "flexDirection": "row", "alignItems": "center", "justifyContent": "center", "flexShrink": 0});
        if hidden == 0 {
            for (k, v) in folded.as_object().into_iter().flatten() {
                style[k] = v.clone();
            }
        }
        // A Button leaf (its label centred by every painter), named `moreTabs`.
        let more = self.part_in(list, owner, "more", "Button", NodeKind::Leaf, style, json!({"label": text, "variant": "ghost", "size": "sm", "count": hidden}), "");
        self.default_a11y(more, "label", json!(label));
        self.nodes[more as usize].pressable = hidden > 0;
        if bool_prop(&owner.props, "addable") {
            let label = self.string("newTab");
            let n = self.part_in(list, owner, "new", "Button", NodeKind::Leaf, json!({"flexShrink": 0, "alignSelf": "center"}), json!({"icon": super::builtin_icon("Tabs.new"), "label": label, "variant": "ghost", "size": "icon"}), "");
            self.nodes[n as usize].pressable = true;
        }
    }

    /// The default `pill` header row (a segmented pill per tab).
    fn tab_pills(&mut self, owner: &super::LNode, tabs: &[Value], values: &[String], active: &str) {
        let owner = owner.clone();
        let fill = bool_prop(&owner.props, "fill");
        let closable = matches!(str_prop(&owner.props, "closable"), Some("hover" | "always"));
        // #EXP-2696: `quiet` = a row that never wraps and scrolls sideways
        // when wider than its box (a horizontal scroller), the tabs at their
        // natural width.
        let quiet = str_prop(&owner.props, "variant") == Some("quiet");
        let mut list_style = json!({"display": "flex", "flexDirection": "row", "alignItems": "stretch", "alignSelf": if fill { "stretch" } else { "flex-start" }});
        if quiet {
            list_style["flexWrap"] = json!("nowrap");
            list_style["overflowX"] = json!("auto");
            list_style["maxWidth"] = json!("100%");
            list_style["minWidth"] = json!(0);
        }
        let list = self.part(&owner, "list", "Box", NodeKind::Container, list_style, json!({}));
        let thumbed = self.tab_indicator(list, &owner, values, active, "tab");
        for (i, tab) in tabs.iter().enumerate() {
            self.tab_separator(list, &owner, tab, i);
            let props = Self::tab_props(tab, &values[i]);
            let selected = values[i] == active;
            let mut style = json!({"display": "flex", "flexDirection": "row", "alignItems": "center", "justifyContent": "center"});
            if quiet {
                style["flexShrink"] = json!(0);
            }
            if fill {
                style["flexGrow"] = json!(1);
                style["flexBasis"] = json!(0);
            }
            let t = self.part_in(list, &owner, "tab", "Text", NodeKind::Leaf, style, props, &format!(".{i}"));
            self.query_prop(t, "selected", Value::Bool(selected));
            if selected {
                self.add_state(t, "selected");
            }
            if thumbed && selected {
                self.drop_selected_fill(t);
            }
            self.tab_pressable(t, tab);
            // EXP-1259: the close glyph after the title (`closable`); a
            // `hover` one shows while its tab (or itself) is hovered or
            // focused: the surface lends it the tab's states.
            if closable {
                let name = tab.get("label").map(js).unwrap_or_default();
                let label = self.string_with("closeTab", &[("name", &name)]);
                let c = self.part_in(list, &owner, "close", "Button", NodeKind::Leaf, json!({"flexShrink": 0, "alignSelf": "center"}), json!({"icon": super::builtin_icon("Tabs.close"), "label": label, "variant": "ghost", "size": "icon", "value": values[i]}), &format!(".{i}"));
                self.nodes[c as usize].pressable = true;
            }
        }
        // EXP-1259: the + after the last tab (`addable`, fires `new`).
        if bool_prop(&owner.props, "addable") {
            let label = self.string("newTab");
            let n = self.part_in(list, &owner, "new", "Button", NodeKind::Leaf, json!({"flexShrink": 0, "alignSelf": "center"}), json!({"icon": super::builtin_icon("Tabs.new"), "label": label, "variant": "ghost", "size": "icon"}), "");
            self.nodes[n as usize].pressable = true;
        }
    }

    pub(crate) fn accordion(&mut self, index: u32, node: &UiNode, scope: &str) {
        let owner = self.nodes[index as usize].clone();
        let items = owner.props.get("items").and_then(Value::as_array).cloned().unwrap_or_default();
        let multiple = str_prop(&owner.props, "type") == Some("multiple");
        let open: Vec<String> = match self.ctx.local.accordion.get(&owner.id) {
            Some(v) => v.clone(),
            None => owner.props.get("value").map(js).map(|v| v.split(',').filter(|s| !s.is_empty()).map(str::to_string).collect()).unwrap_or_default(),
        };
        let open: Vec<String> = if multiple { open } else { open.into_iter().take(1).collect() };
        self.style_default(index, &[("display", json!("flex")), ("flexDirection", json!("column"))]);
        for (i, item) in items.iter().enumerate() {
            let value = item.get("value").map(js).unwrap_or_default();
            let is_open = open.contains(&value);
            let suffix = format!(".{i}");
            let wrapper = self.part_in(index, &owner, "item", "Box", NodeKind::Container, json!({"display": "flex", "flexDirection": "column"}), json!({}), &suffix);
            let title = item.get("title").map(js).unwrap_or_default();
            let mut props = json!({"text": title, "lines": 1, "value": value});
            if let Some(count) = item.get("count") {
                props["count"] = count.clone();
            }
            let trigger = self.part_in(wrapper, &owner, "trigger", "Text", NodeKind::Leaf, json!({"display": "flex", "flexDirection": "row", "alignItems": "center"}), props, &suffix);
            self.nodes[trigger as usize].pressable = true;
            self.query_prop(trigger, "open", Value::Bool(is_open));
            if is_open {
                self.add_state(trigger, "open");
            }
            let content = self.part_in(wrapper, &owner, "content", "Box", NodeKind::Container, json!({"display": "flex", "flexDirection": "column"}), json!({}), &suffix);
            self.nodes[content as usize].hidden |= !is_open;
            self.one_child(content, node, i, scope, !is_open);
        }
    }

    pub(crate) fn carousel(&mut self, index: u32, node: &UiNode, scope: &str) {
        let owner = self.nodes[index as usize].clone();
        let count = self.child_keys(node, scope).len();
        let page = self.ctx.local.carousel.get(&owner.id).copied().or_else(|| owner.props.get("page").and_then(Value::as_i64)).unwrap_or(0);
        let page = if count == 0 { 0 } else { page.rem_euclid(count as i64) as usize };
        self.style_default(index, &[("display", json!("flex")), ("flexDirection", json!("column"))]);
        // Round 2: role descriptions `$string.carousel` / `$string.slide`.
        let (carousel, slide) = (self.string("carousel"), self.string("slide"));
        self.default_a11y(index, "roleDescription", json!(carousel));
        let pages = self.part(&owner, "page", "Box", NodeKind::Container, json!({"display": "flex", "flexDirection": "column", "overflow": "hidden"}), json!({}));
        self.default_a11y(pages, "roleDescription", json!(slide));
        for i in 0..count {
            self.one_child(pages, node, i, scope, i != page);
        }
        if count < 2 {
            return;
        }
        // EXP-1495: the `i / n` pill over the track's top-end corner (out
        // of flow, mirrored under RTL, hidden from AT: each page already
        // says `page i of n`).
        if bool_prop(&owner.props, "counter") {
            self.style_default(pages, &[("position", json!("relative"))]);
            let text = self.string_with("pageCounter", &[("page", &(page + 1).to_string()), ("total", &count.to_string())]);
            let inset = json!("$spacing.sm");
            let c = self.part_in(pages, &owner, "counter", "Text", NodeKind::Leaf, json!({"position": "absolute", "top": inset, "insetInlineEnd": inset, "pointerEvents": "none"}), json!({"text": text, "lines": 1}), "");
            self.nodes[c as usize].accessibility = Some(json!({"hidden": true}));
        }
        // EXP-1495: the thumbnail strip under the track, before the controls:
        // one 52 x 52 button per PAGE (URLs past the page count ignored, a
        // missing one = the empty muted square); a press goes to its page.
        if let Some(urls) = owner.props.get("thumbnails").and_then(Value::as_array).cloned() {
            let strip = self.part(&owner, "thumbnails", "Box", NodeKind::Container, json!({"display": "flex", "flexDirection": "row", "justifyContent": "flex-start", "overflowX": "auto"}), json!({"page": page}));
            for i in 0..count {
                let suffix = format!(".{i}");
                let label = self.string_with("pageOf", &[("page", &(i + 1).to_string()), ("total", &count.to_string())]);
                let selected = i == page;
                let t = self.part_in(strip, &owner, "thumbnail", "Box", NodeKind::Container, json!({"position": "relative", "flexShrink": 0, "overflow": "hidden"}), json!({"target": i, "selected": selected}), &suffix);
                self.nodes[t as usize].pressable = true;
                self.nodes[t as usize].accessibility = Some(json!({"role": "button", "label": label, "current": selected}));
                if selected {
                    self.add_state(t, "selected");
                }
                if let Some(src) = urls.get(i).and_then(Value::as_str).filter(|u| !u.is_empty()) {
                    let img = self.part_in(t, &owner, "thumbnailImage", "Image", NodeKind::Leaf, json!({"position": "absolute", "inset": 0, "width": "100%", "height": "100%"}), json!({"src": src, "alt": "", "fit": "cover"}), &suffix);
                    self.nodes[img as usize].part_query = None;
                    self.nodes[img as usize].accessibility = Some(json!({"hidden": true}));
                }
            }
        }
        // The controls row under the pages: previous, the dots, next. Each
        // button carries the page it goes to (`target`).
        let controls = self.part(&owner, "controls", "Box", NodeKind::Container, json!({"display": "flex", "flexDirection": "row", "alignItems": "center", "justifyContent": "center"}), json!({}));
        let wraps = bool_prop(&owner.props, "loop");
        let last = count - 1;
        let nav = |b: &mut Self, part: &str, target: usize, disabled: bool| {
            let props = json!({"icon": super::builtin_icon(&format!("Carousel.{part}")), "label": b.string(part), "variant": "ghost", "size": "icon", "target": target, "disabled": disabled});
            let i = b.part_in(controls, &owner, part, "Button", NodeKind::Leaf, json!({"flexShrink": 0}), props, "");
            b.nodes[i as usize].pressable = true;
        };
        // #EXP-2293: `arrows: false` = the host pages itself (its own Back /
        // Next): no previous / next buttons, the dots stay.
        let arrows = owner.props.get("arrows").and_then(Value::as_bool).unwrap_or(true);
        if arrows {
            nav(self, "previous", if page == 0 { if wraps { last } else { 0 } } else { page - 1 }, !wraps && page == 0);
        }
        if owner.props.get("indicators").and_then(Value::as_bool).unwrap_or(true) {
            let row = self.part_in(controls, &owner, "indicator", "Box", NodeKind::Leaf, json!({"alignSelf": "center"}), json!({"count": count, "page": page}), "");
            // The `Carousel/indicator` recipe styles each DOT (the painter
            // applies it per dot); the part is the row of them.
            self.nodes[row as usize].part_query = None;
        }
        if arrows {
            nav(self, "next", if page == last { if wraps { 0 } else { last } } else { page + 1 }, !wraps && page == last);
        }
    }

    /// A List (round 2 §5): one axis (`direction: horizontal` windows on
    /// x), windowed past [`WINDOW_THRESHOLD`] items against its own, its
    /// nearest scrolling ancestor's or the host's viewport; `divided` puts a
    /// hairline centred in the gap; `sectionBy` groups consecutive template
    /// items under a `section` header (slot bound per section with the
    /// literal scope `{value, count, index}`), `stickyHeaders` pins the
    /// current one (rendered even outside the window).
    pub(crate) fn list(&mut self, index: u32, node: &UiNode, scope: &str) {
        let owner = self.nodes[index as usize].clone();
        let horizontal = str_prop(&owner.props, "direction") == Some("horizontal");
        let divided = bool_prop(&owner.props, "divided");
        let gap_name = str_prop(&owner.props, "gap").unwrap_or("none");
        let gap = (self.ctx.gap_px)(gap_name);
        let hairline = self.ctx.hairline;
        // The divider sits in the middle of the gap: item spacing = gap + hairline.
        let flex_gap = if divided { gap / 2.0 } else { gap };
        let gap_eff = if divided { gap + hairline } else { gap };
        self.style_default(index, &[("display", json!("flex")), ("flexDirection", json!(if horizontal { "row" } else { "column" })), ("gap", json!(flex_gap))]);
        let section_by = str_prop(&owner.props, "sectionBy").map(str::to_string);
        let rows = match (&section_by, &node.template) {
            (Some(by), Some(t)) => {
                let base = crate::data::absolute_path(&t.path, scope);
                self.note_shape(&base, &[t.key.as_deref(), Some(by.as_str())]);
                let items = crate::data::get_pointer(self.ctx.data, &base).and_then(Value::as_array).cloned().unwrap_or_default();
                let sections = crate::list::list_sections(&items, by);
                let mut rows: Vec<Row> = (0..node.children.len()).map(Row::Static).collect();
                rows.extend(crate::list::section_rows(&sections).into_iter().map(|r| match r {
                    crate::list::SectionRow::Header(h) => Row::Header(h),
                    crate::list::SectionRow::Item(i) => Row::Item(i),
                }));
                Some((rows, sections))
            }
            _ => None,
        };
        let Some((rows, sections)) = rows else {
            let keys = self.child_keys(node, scope);
            let windowed = keys.len() > WINDOW_THRESHOLD;
            let statics = node.children.len();
            let range = self.window(&owner.id, &keys, WindowAxis { gap: gap_eff, flex_gap, horizontal }, windowed, index);
            if let Some(spec) = self.lists.iter_mut().rev().find(|l| l.node == index) {
                // scrollToIndex: a template list's data index follows its
                // static children; a static list's index is the child's.
                spec.static_count = if node.template.is_some() { statics } else { 0 };
            }
            for i in range.start..range.end {
                if divided && i > range.start {
                    self.divider(index, &owner, horizontal, i);
                }
                let child = match self.kept_row(index, node, i, keys.len(), scope) {
                    Some(c) => Some(c),
                    None => self.one_child(index, node, i, scope, false),
                };
                // Every item, windowed or not, carries its place in the
                // WHOLE list for assistive tech (round 2 §5; children
                // first, then the template's items, like the reference).
                if let Some(c) = child {
                    self.default_a11y(c, "posInSet", json!(i + 1));
                    self.default_a11y(c, "setSize", json!(keys.len()));
                }
            }
            self.window_end(index);
            return;
        };
        // Sectioned: the flat row list (static children, then a header before
        // each section's items).
        let enclosing = self.enclosing_suffix(node);
        let item_keys = self.child_keys(node, scope);
        let statics = node.children.len();
        let keys: Vec<String> = rows
            .iter()
            .map(|r| match r {
                Row::Static(i) => item_keys[*i].clone(),
                Row::Header(h) => format!("{}.section.{h}", owner.id),
                Row::Item(i) => item_keys[statics + i].clone(),
            })
            .collect();
        let keys = std::sync::Arc::new(keys);
        let windowed = keys.len() > WINDOW_THRESHOLD;
        let sticky = bool_prop(&owner.props, "stickyHeaders");
        let headers: Vec<usize> = rows.iter().enumerate().filter(|(_, r)| matches!(r, Row::Header(_))).map(|(p, _)| p).collect();
        let range = self.window(&owner.id, &keys, WindowAxis { gap: gap_eff, flex_gap, horizontal }, windowed, index);
        let data_index: Vec<Option<usize>> = rows
            .iter()
            .map(|r| match r {
                Row::Item(i) => Some(*i),
                _ => None,
            })
            .collect();
        let pinned = if sticky { self.pinned_header(&owner.id, &keys, &headers, gap_eff, horizontal) } else { None };
        if let Some(spec) = self.lists.iter_mut().rev().find(|l| l.node == index) {
            spec.data_index = Some(std::sync::Arc::new(data_index));
            spec.headers = std::sync::Arc::new(headers.clone());
            spec.sticky = sticky;
            spec.static_count = statics;
        }
        // The pinned header above the window is rendered too (absolute, at
        // its own offset; the pass pins it).
        if let Some(p) = pinned.filter(|p| *p < range.start) {
            if let Row::Header(h) = rows[p] {
                let at = self.ctx.local.lists.get_mut(&owner.id).map(|w| w.offsets_cached(&keys)[p]).unwrap_or(0.0);
                self.section_header(index, &owner, node, h, &sections[h], &enclosing, Some((at, horizontal)));
            }
        }
        for pos in range.start..range.end {
            // Divided: every boundary spans gap + hairline (the offsets'
            // model, = the reference's window). Between two items the
            // hairline is the divider (suffixed with the item's index, like
            // the reference's `divider.<item>`); next to a header it is a
            // blank spacer.
            if divided && pos > range.start {
                match (&rows[pos - 1], &rows[pos]) {
                    (Row::Static(_) | Row::Item(_), Row::Static(i)) => self.divider(index, &owner, horizontal, *i),
                    (Row::Static(_) | Row::Item(_), Row::Item(i)) => self.divider(index, &owner, horizontal, statics + i),
                    _ => self.spacer(index, &format!("gap.{pos}"), hairline, horizontal),
                }
            }
            // Headers are not items: an item's place counts the static
            // children, then the template's items (like the reference).
            let item = match rows[pos] {
                Row::Header(h) => {
                    self.section_header(index, &owner, node, h, &sections[h], &enclosing, None);
                    continue;
                }
                Row::Static(i) => i,
                Row::Item(i) => statics + i,
            };
            let child = match self.kept_row(index, node, item, item_keys.len(), scope) {
                Some(c) => Some(c),
                None => self.one_child(index, node, item, scope, false),
            };
            if let Some(c) = child {
                self.default_a11y(c, "posInSet", json!(item + 1));
                self.default_a11y(c, "setSize", json!(item_keys.len()));
            }
        }
        self.window_end(index);
    }

    fn divider(&mut self, index: u32, owner: &super::LNode, horizontal: bool, i: usize) {
        let h = self.ctx.hairline;
        let style = if horizontal { json!({"width": h, "height": "auto", "alignSelf": "stretch", "flexShrink": 0}) } else { json!({"height": h, "alignSelf": "stretch", "flexShrink": 0}) };
        let d = self.part_in(index, owner, "divider", "Box", NodeKind::Container, style, json!({}), &format!(".{i}"));
        // A horizontal list's divider is a VERTICAL hairline: its own axis
        // wins over the recipe's `height: $control.hairline` (the
        // reference's `.xui-list-gap[data-axis="horizontal"]>.xui-List-divider`).
        if horizontal {
            self.nodes[d as usize].authored_keys = vec!["width".into(), "height".into()];
        }
    }

    /// The row position of the header pinned at the list's scroll offset.
    fn pinned_header(&mut self, id: &str, keys: &std::sync::Arc<Vec<String>>, headers: &[usize], gap: f32, horizontal: bool) -> Option<usize> {
        let (scroll, _) = self.list_scroll(id, horizontal);
        let window = self.ctx.local.lists.get_mut(id)?;
        window.gap = gap;
        window.sticky_header_cached(keys, headers, scroll as f64).map(|(s, _)| s.row)
    }

    /// A section header: part `section` (`<list>.section.<i>`, a level-3
    /// heading) holding the `section` slot bound with `{value, count,
    /// index}`. `absolute` = a pinned header outside the window, placed at
    /// its own offset.
    #[allow(clippy::too_many_arguments)]
    fn section_header(&mut self, index: u32, owner: &super::LNode, node: &UiNode, h: usize, section: &crate::list::ListSection, enclosing: &str, absolute: Option<(f32, bool)>) {
        let mut style = json!({"display": "flex", "flexDirection": "column", "flexShrink": 0});
        if let Some((at, horizontal)) = absolute {
            style["position"] = json!("absolute");
            if horizontal {
                style["left"] = json!(at);
                style["top"] = json!(0);
                style["bottom"] = json!(0);
            } else {
                style["top"] = json!(at);
                style["left"] = json!(0);
                style["right"] = json!(0);
            }
        }
        let wrapper = self.part_in(index, owner, "section", "Box", NodeKind::Container, style, json!({"section": h, "value": section.value, "count": section.count, "key": format!("{}.section.{h}", owner.id)}), &format!(".{h}"));
        self.nodes[wrapper as usize].accessibility = Some(json!({"role": "heading", "level": 3}));
        let scope = format!("/$row/{}.section/{h}", owner.id);
        self.row_scopes.insert(scope.clone(), json!({"value": section.value, "count": section.count, "index": h}));
        self.nodes[wrapper as usize].scope = scope.clone();
        if let Some(slot) = node.slots.as_ref().and_then(|s| s.get("section")).cloned() {
            let item = self.instance(&slot, &format!("{enclosing}.{h}"), None);
            let layer = self.nodes[wrapper as usize].layer;
            self.add(&item, Some(wrapper), layer, &scope, false);
        }
    }

    /// The scroll offset and viewport a list windows against (round 2: its
    /// own, its nearest scrolling ancestor's or the host's).
    pub(crate) fn list_scroll(&self, id: &str, horizontal: bool) -> (f32, f32) {
        let local = &self.ctx.local;
        let axis = |p: (f32, f32)| if horizontal { p.0 } else { p.1 };
        let own = local.scroll.get(id).copied().map(axis).unwrap_or(0.0);
        match local.list_views.get(id) {
            Some(v) => {
                let scroll = match &v.source {
                    super::ListViewSource::Own => own,
                    super::ListViewSource::Ancestor { id, rel } => local.scroll.get(id).copied().map(axis).unwrap_or(0.0) - rel,
                    super::ListViewSource::Host { rel } => local.surface_scroll.map(|p| axis(p) - rel).unwrap_or(own),
                };
                (scroll.max(0.0), v.viewport)
            }
            None => (own, if horizontal { self.ctx.viewport_width } else { self.ctx.viewport_height }),
        }
    }

    /// The visible range of a (possibly windowed) row container `index`
    /// keyed `id`. A windowed one scrolls; a leading SPACER (part `spacer`,
    /// before the rows) stands in for the rows before the window; the
    /// caller adds the trailing one after the rows ([`Self::window_end`]).
    pub(crate) fn window(&mut self, id: &str, keys: &std::sync::Arc<Vec<String>>, axis: WindowAxis, windowed: bool, index: u32) -> VisibleRange {
        let count = keys.len();
        let (scroll, viewport) = self.list_scroll(id, axis.horizontal);
        let estimate = self.ctx.row_extent;
        let window = self.ctx.local.lists.entry(id.to_string()).or_insert_with(|| ListWindow::new(estimate, crate::list::DEFAULT_OVERSCAN, axis.gap));
        window.gap = axis.gap;
        window.estimated_item_height = estimate;
        window.scroll_offset = scroll;
        let offsets = window.offsets_cached(keys);
        let content_height = offsets.last().copied().unwrap_or(0.0);
        let range = if windowed { window.visible_range(&offsets, viewport.max(1.0)) } else { VisibleRange { start: 0, end: count } };
        if windowed {
            // A BOUNDED list scrolls itself; an unbounded one grows to its
            // content and windows against its scrolling ancestor or the host
            // viewport (round 2 §5).
            let base = &self.nodes[index as usize].base_style;
            let bounded = if axis.horizontal { ["width", "maxWidth"] } else { ["height", "maxHeight"] }.iter().any(|k| base.contains_key(*k)) || base.contains_key("flexGrow");
            let key = if axis.horizontal { "overflowX" } else { "overflowY" };
            if bounded {
                self.nodes[index as usize].base_style.entry(key.to_string()).or_insert(json!("scroll"));
            }
            if range.start > 0 {
                self.spacer(index, "spacerStart", (offsets[range.start] - axis.flex_gap).max(0.0), axis.horizontal);
            }
        }
        self.lists.push(ListSpec {
            node: index,
            id: id.to_string(),
            keys: keys.clone(),
            range,
            offsets,
            content_height,
            windowed,
            horizontal: axis.horizontal,
            gap: axis.gap,
            data_index: None,
            headers: Default::default(),
            sticky: false,
            static_count: 0,
        });
        self.flex_gaps.insert(index, axis.flex_gap);
        range
    }

    /// The trailing spacer of a windowed row container (the rows after).
    pub(crate) fn window_end(&mut self, index: u32) {
        let Some(spec) = self.lists.iter().rev().find(|l| l.node == index).cloned() else { return };
        let count = spec.keys.len();
        if spec.windowed && spec.range.end < count && spec.range.end > 0 {
            let flex_gap = self.flex_gaps.get(&index).copied().unwrap_or(spec.gap);
            let end_of_last = spec.offsets[spec.range.end] - spec.gap;
            self.spacer(index, "spacerEnd", (spec.content_height - end_of_last - flex_gap).max(0.0), spec.horizontal);
        } else if spec.windowed && spec.range.end == 0 && count > 0 {
            self.spacer(index, "spacerEnd", spec.content_height, spec.horizontal);
        }
    }

    fn spacer(&mut self, parent: u32, part: &str, extent: f32, horizontal: bool) {
        let owner = self.nodes[parent as usize].clone();
        let id = format!("{}.{part}", owner.id);
        let mut n = self.blank(&id, "Box", Some(parent), owner.layer, NodeKind::Container, &owner.scope);
        n.part = Some("spacer".into());
        n.owner = owner.owner.clone().or(Some(owner.id.clone()));
        n.owner_component = owner.owner_component.clone().or(Some(owner.component.clone()));
        n.base_style = super::obj(if horizontal { json!({"width": extent, "flexShrink": 0}) } else { json!({"height": extent, "flexShrink": 0}) });
        self.push(n);
    }
}

impl Builder<'_, '_> {
    /// Round 2 (§1): a Resizable — a flex row (column) of `panel` parts and
    /// `handle` parts between them. Panels grow by their percent (basis 0),
    /// so they share the group's main axis minus the handles exactly like
    /// `panelExtents`; a handle is `$control.hairline` thick in layout (the
    /// painter adds the `resizeHandleHit` hit area centred on it) and holds
    /// a `grip` with `handle: true`. A collapsed panel (0) is hidden.
    pub(crate) fn resizable(&mut self, index: u32, node: &UiNode, scope: &str) {
        let props = self.nodes[index as usize].props.clone();
        let vertical = self.responsive_prop(&props, "direction").as_ref().and_then(Value::as_str) == Some("vertical");
        let direction = if vertical { "vertical" } else { "horizontal" };
        self.nodes[index as usize].props.insert("direction".into(), json!(direction));
        if let Some(q) = &mut self.nodes[index as usize].own_query {
            q.props.insert("direction".into(), json!(direction));
        }
        let owner = self.nodes[index as usize].clone();
        // A group is block-level: it fills its container's width.
        self.style_default(index, &[("display", json!("flex")), ("flexDirection", json!(if vertical { "column" } else { "row" })), ("alignItems", json!("stretch")), ("width", json!("100%")), ("minWidth", json!(0))]);
        let count = self.child_keys(node, scope).len();
        let limits = crate::resizable::PanelLimits::list(owner.props.get("panels"));
        let sizes = match self.ctx.local.sizes.get(&owner.id).filter(|s| s.len() == count) {
            Some(s) => s.clone(),
            None => crate::resizable::normalize_sizes(owner.props.get("sizes").and_then(Value::as_array).map(Vec::as_slice), count, &limits),
        };
        self.nodes[index as usize].props.insert("sizes".into(), json!(sizes));
        let grip = bool_prop(&owner.props, "handle");
        let hairline = self.ctx.hairline;
        let label = self.string("resize");
        for (i, size) in sizes.iter().enumerate() {
            if i > 0 {
                let h = i - 1;
                let mut style = json!({"flexShrink": 0, "alignSelf": "stretch", "display": "flex", "alignItems": "center", "justifyContent": "center"});
                style[if vertical { "height" } else { "width" }] = json!(hairline);
                let lim_min = limits.get(h).and_then(|l| l.min).unwrap_or(crate::resizable::PANEL_MIN);
                let lim_max = limits.get(h).and_then(|l| l.max).unwrap_or(100.0);
                // The handle's LINE runs across the axis.
                let orientation = if vertical { "horizontal" } else { "vertical" };
                let controls = format!("{}.panel.{h}", owner.id);
                let handle = self.part_in(index, &owner, "handle", "Box", NodeKind::Container, style, json!({"handle": h, "orientation": orientation, "valueNow": sizes[h], "valueMin": lim_min, "valueMax": lim_max, "controls": controls, "label": label, "hit": crate::resizable::RESIZE_HANDLE_HIT}), &format!(".{h}"));
                self.nodes[handle as usize].pressable = true;
                self.nodes[handle as usize].accessibility = Some(json!({"role": "separator", "label": label, "orientation": orientation, "valueNow": sizes[h], "valueMin": lim_min, "valueMax": lim_max, "controls": controls}));
                if grip {
                    self.part_in(handle, &owner, "grip", "Box", NodeKind::Container, json!({"flexShrink": 0}), json!({}), &format!(".{h}"));
                }
            }
            let style = json!({"display": "flex", "flexDirection": "column", "flexGrow": size, "flexShrink": 1, "flexBasis": 0, "minWidth": 0, "minHeight": 0, "overflow": "hidden"});
            let panel = self.part_in(index, &owner, "panel", "Box", NodeKind::Container, style, json!({"index": i, "size": size}), &format!(".{i}"));
            let collapsed = *size <= 0.0;
            self.nodes[panel as usize].hidden |= collapsed;
            self.one_child(panel, node, i, scope, collapsed);
        }
    }
}

/// One row of a sectioned List.
#[derive(Debug, Clone, Copy)]
enum Row {
    Static(usize),
    Header(usize),
    Item(usize),
}

/// The axis and gaps a window lays out on.
#[derive(Debug, Clone, Copy)]
pub(crate) struct WindowAxis {
    /// The spacing the offsets use (gap + hairline when divided).
    pub gap: f32,
    /// The flex `gap` between children.
    pub flex_gap: f32,
    pub horizontal: bool,
}

pub(crate) use WindowAxis as Axis;

/// FEED-200: the pager's motion: none under a finger, else the settle
/// (`$motion.standard`, `$ease.decelerate`).
/// #EXP-2696: the indicator slides on `$ease.standard`; never under a finger.
fn indicator_motion(dragging: bool) -> Vec<(&'static str, Value)> {
    if dragging {
        vec![("transition", json!(0))]
    } else {
        vec![("transition", json!("$motion.standard")), ("transitionEasing", json!("$ease.standard"))]
    }
}

fn pager_motion(dragging: bool) -> Vec<(&'static str, Value)> {
    if dragging {
        vec![("transition", json!(0))]
    } else {
        vec![("transition", json!("$motion.standard")), ("transitionEasing", json!("$ease.decelerate"))]
    }
}

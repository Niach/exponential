//! EXP-1029 contract — THE picker primitive on the IDE (EXP-1021 implements
//! it). One primitive per platform, typed pickers on top, the same names
//! everywhere: web `packages/ui/src/picker`, iOS `ExpUI/Sources/Picker`
//! (`GlassPicker`), Android `ui/components/picker`.
//!
//! Presentation belongs to the primitive, never to the caller: on the IDE
//! (a pointer device) every picker is a context menu / popover anchored at
//! the trigger — a `PopupMenu` for a short single pick, the searchable
//! popover (`pickers::PICKER_SEARCH_WIDTH`, filter input + rows) when
//! `search` is on or the mode is multi. Multi-select marks rows by the
//! highlight fill, never a circle. The trigger is whatever chip or button
//! the caller hands in (`pickers::chip_button` for the issue chip row); the
//! primitive owns the surface.
//!
//! This module is the CONTRACT *and* (EXP-1045) its implementation: the
//! types, the two surfaces, and the typed pickers beside it that every IDE
//! call site now goes through. The EXP-288 pickers in `pickers.rs` (assignee
//! / labels) moved onto it here (#EXP-2628: status and priority are THE
//! genUI Select now, `crate::property_select`); the due date is not one
//! of the ten and keeps its calendar popover. `pickers::searchable_picker`,
//! the HOST-state predecessor, is GONE with its last caller — what is left
//! in `pickers.rs` is the shared vocabulary the primitive itself rides
//! (`picker_row`, `selection_glyph`, the cursor arithmetic, the chip
//! trigger, `StatusPick`).
//! EXP-1030 finished the sweep: the composer's `#` and ▶ tools, the launch
//! pins, device settings and the trigger form's runner all mount their
//! surface here now.
#![allow(dead_code)]

use std::rc::Rc;

use gpui::{
    div, prelude::FluentBuilder as _, px, AnyElement, App, Div, ElementId, Entity, Focusable as _,
    Hsla, InteractiveElement, Interactivity, IntoElement, ParentElement as _, RenderOnce,
    SharedString, Stateful, StyleRefinement, Styled as _, Window,
};
use gpui_component::{
    h_flex,
    input::InputState,
    menu::PopupMenuItem,
    popover::Popover,
    v_flex, ActiveTheme as _, Icon, Selectable,
};
use theme::tokens as t;

use crate::pickers::{
    clamp_picker_selection, picker_row_filled, selection_glyph, step_picker_selection,
    SelectionState, PICKER_MENU_MIN_WIDTH, PICKER_SEARCH_WIDTH,
};

pub(crate) mod account_picker;
pub(crate) mod assignee_picker;
pub(crate) mod device_picker;
pub(crate) mod icon_picker;
pub(crate) mod issue_picker;
pub(crate) mod label_picker;
pub(crate) mod mcp_server_picker;
pub(crate) mod skill_picker;
pub(crate) mod search_list;

/// One row of a picker.
#[derive(Clone)]
pub(crate) struct PickerItem<T: Clone> {
    /// The stable identity of the row; also what search matches on.
    pub value: T,
    /// What the row reads as; also the default search keyword.
    pub label: SharedString,
    /// A leading glyph — always a registry icon, never a raw glyph name.
    pub icon: Option<Icon>,
    /// A colour for the glyph (a board's hex, a label's dot, a status tone).
    pub color: Option<Hsla>,
    /// A muted second line or trailing note (an email, a branch age).
    pub description: Option<SharedString>,
    /// Rendered, never pickable.
    pub disabled: bool,
    /// Extra search terms (an identifier, an email).
    pub keywords: Vec<SharedString>,
    /// Multi mode only: what THIS row reads as when membership in `value` is
    /// not the whole story — a bulk edit over rows that DISAGREE marks a
    /// label on all of them [`PickerChecked::All`], on some of them
    /// [`PickerChecked::Some`]. Set, it wins over membership; absent, the
    /// state is derived from membership. (web `checked?: boolean |
    /// "indeterminate"`, Android `PickerChecked`.)
    pub checked: Option<PickerChecked>,
    /// A trailing note on the label's line (web `hint`; #EXP-2231: THE
    /// sandbox badge of a shared device).
    pub hint: Option<Rc<dyn Fn(&App) -> AnyElement>>,
    /// The section the row stands in (search surface): a muted caption
    /// leads each run of rows that share one.
    pub section: Option<SharedString>,
}

/// A multi row's mark when membership alone cannot say it (see
/// [`PickerItem::checked`]). All three paint with the HIGHLIGHT alone —
/// wash + inset stroke = all, bare wash = some, nothing = none — never with
/// a trailing check/minus column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PickerChecked {
    None,
    Some,
    All,
}

impl<T: Clone> PickerItem<T> {
    pub(crate) fn new(value: T, label: impl Into<SharedString>) -> Self {
        Self {
            value,
            label: label.into(),
            icon: None,
            color: None,
            description: None,
            disabled: false,
            keywords: Vec::new(),
            checked: None,
            hint: None,
            section: None,
        }
    }

    /// A trailing note on the label's line (see [`Self::hint`]).
    pub(crate) fn hint(mut self, hint: impl Fn(&App) -> AnyElement + 'static) -> Self {
        self.hint = Some(Rc::new(hint));
        self
    }

    pub(crate) fn section(mut self, title: impl Into<SharedString>) -> Self {
        self.section = Some(title.into());
        self
    }

    pub(crate) fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub(crate) fn color(mut self, color: Hsla) -> Self {
        self.color = Some(color);
        self
    }

    pub(crate) fn description(mut self, description: impl Into<SharedString>) -> Self {
        self.description = Some(description.into());
        self
    }

    pub(crate) fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub(crate) fn keywords(mut self, keywords: Vec<SharedString>) -> Self {
        self.keywords = keywords;
        self
    }

    /// Say this row's mark outright (a bulk edit; see [`Self::checked`]).
    pub(crate) fn checked(mut self, checked: PickerChecked) -> Self {
        self.checked = Some(checked);
        self
    }

    /// The mark this row wears: its own when it has one, else membership.
    pub(crate) fn state<V: PartialEq>(&self, value: &[V]) -> PickerChecked
    where
        T: PartialEq<V>,
    {
        self.checked.unwrap_or_else(|| {
            if value.iter().any(|picked| self.value == *picked) {
                PickerChecked::All
            } else {
                PickerChecked::None
            }
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PickerMode {
    /// Closes on a pick; `on_change` gets the one value.
    Single,
    /// Toggles without closing; `on_change` gets the whole new set.
    Multi,
}

/// The change callback: the whole new selection (one value in single mode).
pub(crate) type OnPickerChange<T> = Rc<dyn Fn(Vec<T>, &mut Window, &mut App)>;

/// Replaces the row BODY (the web primitive's `renderItem`). The selection
/// language stays the PRIMITIVE's, so a custom row can never invent a second
/// "this is picked" idiom — the member rows' avatars are the one caller, an
/// avatar being a photo and a picker glyph always an icon.
pub(crate) type PickerRenderItem<T> = Rc<dyn Fn(&PickerItem<T>, &mut App) -> AnyElement>;

/// Close the surface from inside a [`PickerPanel`] — a grid picks without
/// a row, so it needs the dismiss the rows get for free. Call it from a
/// listener only; invoking it during the panel's own render leases
/// `PopoverState` twice.
pub(crate) type PickerDismiss = Rc<dyn Fn(&mut Window, &mut App)>;

/// REPLACES the filter field and the rows with an inline body (the icon
/// picker's swatch grid). The surface and the trigger stay the primitive's,
/// so a grid still dismisses, anchors and keys like every other picker.
pub(crate) type PickerPanel = Rc<dyn Fn(PickerDismiss, &mut Window, &mut App) -> AnyElement>;

/// REPLACES [`filter_items`] — the rows a query leaves, by index, in the
/// order they are to be drawn. The primitive's own filter is a substring
/// match; a caller with a real RANKING (the composer's issue picker runs
/// `domain::issue_search`, the ONE engine ×4) hands its order in here rather
/// than sorting a list the primitive would then re-filter. `&mut App`,
/// because a ranking that deep is memoised on the host (EXP-868).
pub(crate) type PickerRank<T> = Rc<dyn Fn(&[PickerItem<T>], &str, &mut App) -> Vec<usize>>;

/// Muted NOTE rows under the list, for what the rows themselves cannot say:
/// how many matches the cap hid, that a query matched nothing. Returning
/// `Some` for an EMPTY list also replaces [`Picker::empty_text`] — the caller
/// that has something more precise to say gets to say it.
pub(crate) type PickerFooter = Rc<dyn Fn(&str, &mut App) -> Option<AnyElement>>;

/// THE picker. Built with the trigger the caller owns; `render` mounts the
/// surface behind it.
pub(crate) struct Picker<T: Clone> {
    pub items: Vec<PickerItem<T>>,
    pub mode: PickerMode,
    /// The current selection (at most one value in single mode).
    pub value: Vec<T>,
    pub on_change: OnPickerChange<T>,
    /// A filter field at the top of the surface.
    pub search: bool,
    /// The chip or button that opens the picker.
    pub trigger: AnyElement,
    /// What an empty list (or an empty search) reads as.
    pub empty_text: Option<SharedString>,
    pub disabled: bool,
    /// The element identity the surface and its across-frame state hang off.
    /// `None` = the `render` call site's source location, which is one
    /// picker per line — a picker built in a LOOP has to name itself
    /// ([`Picker::id`]) or every row would share one query field.
    pub id: Option<ElementId>,
    /// A custom row body ([`PickerRenderItem`]).
    pub render_item: Option<PickerRenderItem<T>>,
    /// An inline body instead of the rows ([`PickerPanel`]).
    pub panel: Option<PickerPanel>,
    /// A wider (or narrower) searchable surface than the default. The
    /// composer's pickers are the callers: their rows carry a whole issue
    /// line, where a property chip's carry a word.
    pub width: Option<gpui::Pixels>,
    /// EXP-946 — the side this picker opens on and how tall it may be,
    /// measured by the caller from where its trigger actually painted
    /// ([`popover_fit`]). `None` = the surface's own placement, which only
    /// ever opens DOWN: a picker low in the window (the composer's) has to
    /// flip, everything anchored high never does.
    pub fit: Option<(gpui::Anchor, gpui::Pixels)>,
    /// A ranking that replaces the substring filter ([`PickerRank`]).
    pub rank: Option<PickerRank<T>>,
    /// Note rows under the list ([`PickerFooter`]).
    pub footer: Option<PickerFooter>,
    /// MULTI only: the most rows a set may hold (the web primitive's `max`).
    /// At the cap every UNPICKED row goes disabled; a picked one still
    /// toggles off.
    pub max: Option<usize>,
    /// EXP-1249: SEARCH surface only — opened by the caller rather than by
    /// a click on the trigger (the composer "+" menu's "Implement issue ›"
    /// opens the issue picker anchored to the +). The callback fires once
    /// the surface closes (a pick, Escape, a click outside), so the caller
    /// stops mounting it.
    pub opened: Option<PickerOnClose>,
    /// SLOP-28: the search field's placeholder (`None` = "Search…"); the
    /// issue pickers say the ×4 `ISSUE_SEARCH_PLACEHOLDER`.
    pub placeholder: Option<SharedString>,
    /// N-6: the rows open inline under the trigger ([`PickerSurface::Inline`]).
    pub inline: bool,
    /// ⌘1–9 picks the nth visible row (search surface).
    pub shortcuts: bool,
    /// #EXP-2321: a row of the caller's under the filter field, shown while
    /// searching too (the ScopePicker's All teams / Only this team chips).
    pub header: Option<PickerFooter>,
    /// #EXP-2321 (scope-picker.json `multiPick.keyCases`, MULTI only): Space
    /// on an empty search toggles the cursor row, Enter on a typed search
    /// toggles it and clears the search, Enter on an empty one closes.
    pub toggle_keys: bool,
}

/// EXP-1249: what a caller-opened picker runs when its surface closes.
pub(crate) type PickerOnClose = Rc<dyn Fn(&mut Window, &mut App)>;

/// Which surface a picker mounts — the IDE's answer to the web primitive's
/// `data-picker-*` markers, and what the contract test asserts on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PickerSurface {
    /// A short single pick: the `PopupMenu` every other IDE dropdown wears.
    Menu,
    /// A filter field over scroll-capped rows. `search` asks for it, and a
    /// MULTI pick always needs it: a menu dismisses on its first click, and
    /// a multi surface has to survive every toggle.
    Search,
    /// N-6: the search surface's rows IN THE HOST'S FLOW under the trigger
    /// — no popover. For a host that already is a surface and cannot afford
    /// a second one (a dialog window): the trigger discloses the rows, the
    /// host grows with them, a single pick folds them away. `inline()` asks
    /// for it; the web's `presentation="inline"`.
    Inline,
}

impl<T: Clone + PartialEq + 'static> Picker<T> {
    pub(crate) fn single(
        items: Vec<PickerItem<T>>,
        value: Option<T>,
        trigger: AnyElement,
        on_change: OnPickerChange<T>,
    ) -> Self {
        Self {
            items,
            mode: PickerMode::Single,
            value: value.into_iter().collect(),
            on_change,
            search: false,
            trigger,
            empty_text: None,
            disabled: false,
            id: None,
            render_item: None,
            panel: None,
            width: None,
            fit: None,
            rank: None,
            footer: None,
            max: None,
            opened: None,
            placeholder: None,
            inline: false,
            shortcuts: false,
            header: None,
            toggle_keys: false,
        }
    }

    pub(crate) fn multi(
        items: Vec<PickerItem<T>>,
        value: Vec<T>,
        trigger: AnyElement,
        on_change: OnPickerChange<T>,
    ) -> Self {
        Self {
            items,
            mode: PickerMode::Multi,
            value,
            on_change,
            // A MULTI surface always carries the filter field: its ↑/↓/Enter
            // handlers ride the field's own actions (`Input`'s key context),
            // so without it Enter is dead and the cursor cannot move.
            search: true,
            trigger,
            empty_text: None,
            disabled: false,
            id: None,
            render_item: None,
            panel: None,
            width: None,
            fit: None,
            rank: None,
            footer: None,
            max: None,
            opened: None,
            placeholder: None,
            inline: false,
            shortcuts: false,
            header: None,
            toggle_keys: false,
        }
    }

    /// Ask for the filter field. A MULTI picker keeps it whatever is asked:
    /// the field is what its keyboard model is bound to.
    pub(crate) fn search(mut self, search: bool) -> Self {
        self.search = search || self.mode == PickerMode::Multi;
        self
    }

    /// EXP-1249: mount the search surface OPEN, as the caller's doing
    /// rather than the trigger's (see [`Picker::opened`]); the field takes
    /// focus on the first frame. `on_close` runs when it closes.
    pub(crate) fn open(mut self, on_close: PickerOnClose) -> Self {
        self.opened = Some(on_close);
        self
    }

    /// SLOP-28: the search field's placeholder.
    pub(crate) fn placeholder(mut self, placeholder: impl Into<SharedString>) -> Self {
        self.placeholder = Some(placeholder.into());
        self
    }

    /// MULTI only: cap the set at `max` rows. At the cap the unpicked rows
    /// go disabled and the picked ones still toggle off.
    pub(crate) fn max(mut self, max: usize) -> Self {
        self.max = Some(max);
        self
    }

    pub(crate) fn empty_text(mut self, text: impl Into<SharedString>) -> Self {
        self.empty_text = Some(text.into());
        self
    }

    pub(crate) fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Draw the row bodies yourself ([`PickerRenderItem`]).
    pub(crate) fn render_item(
        mut self,
        render_item: impl Fn(&PickerItem<T>, &mut App) -> AnyElement + 'static,
    ) -> Self {
        self.render_item = Some(Rc::new(render_item));
        self
    }

    /// Put an inline body in the surface instead of the rows
    /// ([`PickerPanel`]). A panel always takes the popover: a grid cannot
    /// live inside a `PopupMenu`.
    pub(crate) fn panel(
        mut self,
        panel: impl Fn(PickerDismiss, &mut Window, &mut App) -> AnyElement + 'static,
    ) -> Self {
        self.panel = Some(Rc::new(panel));
        self
    }

    /// Widen (or narrow) the searchable surface. A caller only reaches for
    /// this when its ROWS are a different shape from a property pick's — the
    /// composer's issue rows are a whole issue line.
    /// N-6: open the rows INLINE under the trigger instead of in a popover
    /// ([`PickerSurface::Inline`]) — for a host that already is a surface
    /// (a dialog window). Both modes, with or without `search`.
    pub(crate) fn inline(mut self) -> Self {
        self.inline = true;
        self
    }

    /// ⌘1–9 (Ctrl on Linux) picks the nth visible row.
    pub(crate) fn shortcuts(mut self) -> Self {
        self.shortcuts = true;
        self
    }

    /// #EXP-2321: a row under the filter field ([`Picker::header`]).
    pub(crate) fn header(
        mut self,
        header: impl Fn(&str, &mut App) -> Option<AnyElement> + 'static,
    ) -> Self {
        self.header = Some(Rc::new(header));
        self
    }

    /// #EXP-2321: the multiPick keys ([`Picker::toggle_keys`]).
    pub(crate) fn toggle_keys(mut self) -> Self {
        self.toggle_keys = self.mode == PickerMode::Multi;
        self
    }

    /// [`Self::inline`] when `inline` (a host that knows its own flow).
    pub(crate) fn inline_if(self, inline: bool) -> Self {
        if inline { self.inline() } else { self }
    }

    pub(crate) fn width(mut self, width: gpui::Pixels) -> Self {
        self.width = Some(width);
        self
    }

    /// EXP-946 — open on the side [`popover_fit`] measured, capped to the
    /// room that side has. The composer sits at the BOTTOM of the window, so
    /// its pickers open upward; nothing else has to care.
    pub(crate) fn fit(mut self, fit: (gpui::Anchor, gpui::Pixels)) -> Self {
        self.fit = Some(fit);
        self
    }

    /// Rank the rows yourself ([`PickerRank`]) instead of taking the
    /// primitive's substring filter.
    pub(crate) fn rank(
        mut self,
        rank: impl Fn(&[PickerItem<T>], &str, &mut App) -> Vec<usize> + 'static,
    ) -> Self {
        self.rank = Some(Rc::new(rank));
        self
    }

    /// Say what the rows cannot ([`PickerFooter`]).
    pub(crate) fn footer(
        mut self,
        footer: impl Fn(&str, &mut App) -> Option<AnyElement> + 'static,
    ) -> Self {
        self.footer = Some(Rc::new(footer));
        self
    }

    /// Name this picker. Only needed when one source line builds SEVERAL
    /// pickers (a picker per list row) — the default identity is the
    /// `render` call site, and two pickers sharing one identity would share
    /// one query field and one keyboard cursor.
    pub(crate) fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = Some(id.into());
        self
    }

    /// Which surface this picker mounts. Presentation belongs to the
    /// primitive: a caller asks for `search` or for `multi`, never for a
    /// popover.
    pub(crate) fn surface(&self) -> PickerSurface {
        if self.inline {
            return PickerSurface::Inline;
        }
        if self.search
            || self.mode == PickerMode::Multi
            || self.panel.is_some()
            || self.opened.is_some()
        {
            PickerSurface::Search
        } else {
            PickerSurface::Menu
        }
    }

    /// Mount the trigger and the surface behind it.
    ///
    /// `#[track_caller]`, because the default element identity is this call
    /// site — the same trick `Window::use_state` plays, and for the same
    /// reason: a picker needs state that outlives the frame (its query, its
    /// keyboard cursor) and nothing else about a `Picker` is stable enough
    /// to key it on.
    #[track_caller]
    pub(crate) fn render(self, window: &mut Window, cx: &mut App) -> AnyElement {
        // A disabled picker is its trigger, inert: no surface is mounted at
        // all, so no stray popover can outlive the reason it was disabled.
        // Dimmed and under a plain cursor, so the trigger's own pointer
        // cursor and hover fill do not promise a surface that never opens.
        if self.disabled {
            return div()
                .opacity(0.5)
                .cursor_default()
                .child(self.trigger)
                .into_any_element();
        }
        let id = self
            .id
            .clone()
            .unwrap_or_else(|| ElementId::CodeLocation(*std::panic::Location::caller()));
        // A dialog window or THE Dock sheet (a sheet host): the host decides.
        let in_dialog = crate::native_dialog::is_dialog_window(window, cx) || crate::dock::in_sheet_host();
        match self.surface_in(in_dialog) {
            PickerSurface::Menu => self.render_menu(id),
            PickerSurface::Search => self.render_search(id, window, cx),
            PickerSurface::Inline => self.render_inline(id, window, cx),
        }
    }

    /// N-6 — THE HOST DECIDES: inside a dialog window (a small window that
    /// already is a surface) every picker opens inline, the web's
    /// `DialogContent` rule and the phones' sheet rule. A caller-opened
    /// picker (`opened`, the composer's MCP servers list hung off its "+")
    /// keeps the surface its caller placed, and asks for `inline()` itself
    /// where it mounts in the flow.
    pub(crate) fn surface_in(&self, in_dialog: bool) -> PickerSurface {
        if in_dialog && self.opened.is_none() {
            return PickerSurface::Inline;
        }
        self.surface()
    }

    /// The short single pick: upstream's `PopupMenu`, so a picker keyboard-
    /// and dismiss-behaves like every other IDE dropdown. The rows are
    /// `element` items, not plain ones — a picker row is the SAME body on
    /// both surfaces (glyph/dot, label, muted description), and a plain
    /// menu item can only carry a glyph and a string.
    fn render_menu(self, id: ElementId) -> AnyElement {
        // The menu has no room for the search surface's extras: a caller
        // that set one of these wanted `search(true)`.
        debug_assert!(self.width.is_none(), "picker: `width` is a search-surface option");
        debug_assert!(self.fit.is_none(), "picker: `fit` is a search-surface option");
        debug_assert!(self.rank.is_none(), "picker: `rank` is a search-surface option");
        debug_assert!(self.footer.is_none(), "picker: `footer` is a search-surface option");
        debug_assert!(self.max.is_none(), "picker: `max` is a multi option");
        let Picker {
            items,
            value,
            on_change,
            trigger,
            empty_text,
            render_item,
            ..
        } = self;
        let current = value.into_iter().next();
        let empty_text = empty_text.unwrap_or_else(|| SharedString::from("No options"));
        crate::controls::PointerMenu::new(
            id.clone(),
            PickerTrigger::new(id, trigger),
            move |menu, _window, _cx| {
                let mut menu = crate::pickers::single_select_menu(
                    menu.min_w(px(PICKER_MENU_MIN_WIDTH))
                        .max_h(px(PICKER_MENU_MAX_HEIGHT))
                        .scrollable(true),
                );
                if items.is_empty() {
                    return menu.item(PopupMenuItem::label(empty_text.clone()));
                }
                for item in &items {
                    // A menu row is a single pick, so its mark is
                    // membership — unless the row said otherwise.
                    let checked = match item.checked {
                        Some(checked) => checked != PickerChecked::None,
                        None => current.as_ref() == Some(&item.value),
                    };
                    let value = item.value.clone();
                    let on_change = on_change.clone();
                    let body = item.clone();
                    let render_item = render_item.clone();
                    let disabled = item.disabled;
                    menu = menu.item(
                        // EXP-1249: the whole row points (the crate sets no
                        // cursor on any `PopupMenu` row).
                        PopupMenuItem::element(move |_, cx| {
                            crate::controls::pointer_row_fill(
                                draw_item(&render_item, &body, cx),
                                disabled,
                            )
                        })
                            .checked(checked)
                            .disabled(item.disabled)
                            .on_click(move |_, window, cx| {
                                on_change(vec![value.clone()], window, cx);
                            }),
                    );
                }
                menu
            },
        )
        .into_any_element()
    }

    /// The searchable popover: the filter field, a hairline, the rows. The
    /// query and the keyboard cursor are the PRIMITIVE's, kept across frames
    /// by `Window::use_keyed_state` — where `pickers::searchable_picker`
    /// (EXP-963) made every host hold two entities of its own, a picker here
    /// owns them, which is what lets ten typed pickers share one surface.
    fn render_search(self, id: ElementId, window: &mut Window, cx: &mut App) -> AnyElement {
        let _span = tracing::trace_span!("picker.search").entered();
        let Picker {
            items,
            mode,
            value,
            on_change,
            search,
            trigger,
            empty_text,
            render_item,
            panel,
            width,
            fit,
            rank,
            footer,
            max,
            opened,
            placeholder,
            shortcuts,
            header,
            toggle_keys,
            ..
        } = self;
        let multi = mode == PickerMode::Multi;
        let empty_text = empty_text.unwrap_or_else(|| SharedString::from("No matches"));
        let key = |suffix: &str| -> ElementId {
            ElementId::Name(SharedString::from(format!("{id:?}-picker-{suffix}")))
        };

        let query = window.use_keyed_state(key("query"), cx, |window, cx| {
            InputState::new(window, cx)
                .placeholder(placeholder.unwrap_or_else(|| SharedString::from("Search…")))
        });
        let state = window.use_keyed_state(key("state"), cx, |_, _| PickerSurfaceState::default());
        // SLOP-28: the rows viewport's scroll — ↑/↓ keep the cursor in view,
        // and the bottom fade reads where it stands.
        let scroll = window
            .use_keyed_state(key("scroll"), cx, |_, _| gpui::ScrollHandle::new())
            .read(cx)
            .clone();

        let rows_id = key("rows");
        let query_for_open = query.clone();
        let state_for_open = state.clone();
        let mut popover = Popover::new(key("surface")).p_1();
        popover = match width {
            Some(width) => popover.w(width),
            None if search => popover.w(px(PICKER_SEARCH_WIDTH)),
            None => popover.min_w(px(PICKER_MENU_MIN_WIDTH)),
        };
        // EXP-946: the side the caller measured (the composer's pickers flip
        // above their trigger); everything else keeps the surface's default.
        if let Some((anchor, _)) = fit {
            popover = popover.anchor(anchor);
        }
        // EXP-1249: a caller-opened surface is CONTROLLED open until it
        // closes itself; its close tells the caller to stop mounting it.
        if opened.is_some() {
            popover = popover.open(true);
        }
        let caller_open = opened.is_some();
        let parts = Rc::new(SurfaceParts {
            items,
            value,
            on_change,
            search,
            empty_text,
            render_item,
            panel,
            fit,
            rank,
            footer,
            max,
            multi,
            query: query.clone(),
            state: state.clone(),
            scroll,
            rows_id,
            caller_open,
            shortcuts,
            header,
            toggle_keys,
        });
        popover
            .trigger(PickerTrigger::new(key("trigger"), trigger))
            .on_open_change(move |open, window, cx| {
                // Every open is a fresh pick: an empty filter, the top row
                // under the cursor, the field focused (the web
                // `CommandInput` recipe).
                query_for_open.update(cx, |input, cx| input.set_value("", window, cx));
                state_for_open.update(cx, |state, _| state.reset());
                if *open && search {
                    query_for_open.read(cx).focus_handle(cx).focus(window, cx);
                }
                if !*open {
                    if let Some(on_close) = &opened {
                        on_close(window, cx);
                    }
                }
            })
            .content(move |_, window, cx| {
                let popover_state = cx.entity();
                let dismiss: PickerDismiss = Rc::new(move |window, cx: &mut App| {
                    popover_state.update(cx, |state, cx| state.dismiss(window, cx));
                });
                surface_body(&parts, &dismiss, window, cx)
            })
            .into_any_element()
    }

    /// N-6: the INLINE presentation — the trigger, and under it (while
    /// disclosed) the SAME rows the search surface draws, in the host's
    /// flow. No popover: the host (a dialog window) is already a surface and
    /// grows with the rows. A press on the trigger discloses or folds; a
    /// single pick, Enter and Escape fold; a multi pick stays. A caller-
    /// opened picker (`opened`) is disclosed until its body dismisses, which
    /// tells the caller as the popover would.
    fn render_inline(self, id: ElementId, window: &mut Window, cx: &mut App) -> AnyElement {
        let Picker {
            items,
            mode,
            value,
            on_change,
            search,
            trigger,
            empty_text,
            render_item,
            panel,
            rank,
            footer,
            max,
            opened,
            placeholder,
            shortcuts,
            header,
            toggle_keys,
            ..
        } = self;
        let multi = mode == PickerMode::Multi;
        let empty_text = empty_text.unwrap_or_else(|| SharedString::from("No matches"));
        let key = |suffix: &str| -> ElementId {
            ElementId::Name(SharedString::from(format!("{id:?}-picker-{suffix}")))
        };
        let query = window.use_keyed_state(key("query"), cx, |window, cx| {
            InputState::new(window, cx)
                .placeholder(placeholder.unwrap_or_else(|| SharedString::from("Search…")))
        });
        let state = window.use_keyed_state(key("state"), cx, |_, _| PickerSurfaceState::default());
        let scroll = window
            .use_keyed_state(key("scroll"), cx, |_, _| gpui::ScrollHandle::new())
            .read(cx)
            .clone();
        // N-14 (DEV-ONLY, `EXP_DEV_INLINE_PICKER=<picker id>`): the named
        // inline picker starts disclosed, for a capture.
        let dev_open = std::env::var("EXP_DEV_INLINE_PICKER")
            .ok()
            .is_some_and(|wanted| !wanted.is_empty() && format!("{id:?}").contains(&wanted));
        let disclosed = window.use_keyed_state(key("inline-open"), cx, move |_, _| InlineDisclosure {
            open: dev_open,
        });
        let caller_open = opened.is_some();
        let open = caller_open || disclosed.read(cx).open;
        let parent_view_id = window.current_view();
        let parts = Rc::new(SurfaceParts {
            items,
            value,
            on_change,
            search,
            empty_text,
            render_item,
            panel,
            fit: None,
            rank,
            footer,
            max,
            multi,
            query: query.clone(),
            state: state.clone(),
            scroll,
            rows_id: key("rows"),
            caller_open,
            shortcuts,
            header,
            toggle_keys,
        });
        let dismiss: PickerDismiss = {
            let disclosed = disclosed.clone();
            let opened = opened.clone();
            Rc::new(move |window, cx: &mut App| {
                disclosed.update(cx, |disclosure, _| disclosure.open = false);
                if let Some(on_close) = &opened {
                    on_close(window, cx);
                }
                cx.notify(parent_view_id);
            })
        };
        // N-14: inside a row host the rows go to the row's slot, under the
        // whole row (`picker_placement`).
        let row_slot = current_row_slot();
        let toggle = {
            let disclosed = disclosed.clone();
            let query = query.clone();
            let state = state.clone();
            let dismiss = dismiss.clone();
            let row_slot = row_slot.clone();
            move |_: &gpui::MouseDownEvent, window: &mut Window, cx: &mut App| {
                cx.stop_propagation();
                if open {
                    dismiss(window, cx);
                    return;
                }
                // One slot, one picker: the row's open picker folds.
                if let Some(slot) = &row_slot {
                    let previous = slot.update(cx, |slot, _| slot.owner.replace(disclosed.clone()));
                    if let Some(previous) = previous.filter(|previous| *previous != disclosed) {
                        previous.update(cx, |disclosure, _| disclosure.open = false);
                    }
                }
                // Every disclosure is a fresh pick: an empty filter, the top
                // row under the cursor, the field focused (the popover's
                // open handler).
                query.update(cx, |input, cx| input.set_value("", window, cx));
                state.update(cx, |state, _| state.reset());
                disclosed.update(cx, |disclosure, _| disclosure.open = true);
                if search {
                    query.read(cx).focus_handle(cx).focus(window, cx);
                }
                cx.notify(parent_view_id);
            }
        };
        // N-14: THE COLLAPSED TRIGGER NEVER CHANGES — the caller's trigger
        // at its own size, exactly as the popover presentation draws it;
        // nothing wraps it in a stretching column.
        let trigger = div()
            .id(key("inline-trigger"))
            .flex_none()
            .on_mouse_down(gpui::MouseButton::Left, toggle)
            .child(PickerTrigger::new(key("trigger"), trigger).selected(open))
            .into_any_element();
        if !open {
            return trigger;
        }
        match row_slot {
            // In a row host: publish the rows into the slot under the row.
            Some(slot) => {
                let body: SlotBody = {
                    let parts = parts.clone();
                    let dismiss = dismiss.clone();
                    Rc::new(move |window: &mut Window, cx: &mut App| {
                        surface_body(&parts, &dismiss, window, cx).into_any_element()
                    })
                };
                slot.update(cx, |slot, _| {
                    slot.body = Some(body);
                    slot.owner = Some(disclosed.clone());
                });
                trigger
            }
            // Elsewhere: the rows directly under the trigger, as wide as the
            // host column; the trigger keeps its own width.
            None => v_flex()
                .w_full()
                .min_w_0()
                .items_start()
                .child(trigger)
                .child(
                    v_flex()
                        .w_full()
                        .min_w_0()
                        .child(search_list::hairline(cx).mt_1())
                        .child(surface_body(&parts, &dismiss, window, cx)),
                )
                .into_any_element(),
        }
    }
}

/// N-6: the open state of an inline picker ([`Picker::render_inline`]).
#[derive(Default)]
struct InlineDisclosure {
    open: bool,
}

/// N-14 (`picker-presentation.json`): the two presentations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PickerPresentation {
    /// The platform's own surface: the popover, or the short menu.
    Popover,
    /// The same rows in the host's flow.
    Inline,
}

/// N-14: where an open picker's rows go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PickerBody {
    /// The popover / menu surface.
    Surface,
    /// Inline, in the slot UNDER THE WHOLE ROW of a row host
    /// ([`InlinePickerRow`]): the trigger and its siblings never move.
    RowSlot,
    /// Inline, directly under the trigger, as wide as the host column.
    UnderTrigger,
}

/// N-14 — THE placement rule ×4 (`picker-presentation.json`
/// `placementCases`): the host decides (a dialog is inline), a caller's
/// explicit request wins, and an inline picker in a row host opens into
/// the row's slot.
pub(crate) fn picker_placement(
    in_dialog: bool,
    in_row: bool,
    requested: Option<PickerPresentation>,
) -> (PickerPresentation, PickerBody) {
    let presentation = requested.unwrap_or(if in_dialog {
        PickerPresentation::Inline
    } else {
        PickerPresentation::Popover
    });
    let body = match (presentation, in_row) {
        (PickerPresentation::Popover, _) => PickerBody::Surface,
        (PickerPresentation::Inline, true) => PickerBody::RowSlot,
        (PickerPresentation::Inline, false) => PickerBody::UnderTrigger,
    };
    (presentation, body)
}

/// What an open inline picker publishes into its row's slot: its rows.
type SlotBody = Rc<dyn Fn(&mut Window, &mut App) -> AnyElement>;

/// N-14: a row host's slot — the ONE open picker's rows, drawn under the
/// row. Cleared at the start of every layout of the row and refilled by
/// the picker that is open, so a picker that went away takes its rows
/// with it.
#[derive(Default)]
pub(crate) struct RowSlot {
    body: Option<SlotBody>,
    /// The open picker's disclosure: opening another picker in the row
    /// folds it (one slot, one picker).
    owner: Option<Entity<InlineDisclosure>>,
}

thread_local! {
    /// The row hosts currently laying out their rows, innermost last: an
    /// inline picker rendered inside one publishes into it.
    static ROW_SLOTS: std::cell::RefCell<Vec<Entity<RowSlot>>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

fn current_row_slot() -> Option<Entity<RowSlot>> {
    ROW_SLOTS.with(|slots| slots.borrow().last().cloned())
}

/// N-14 — a ROW HOST for inline pickers (THE composer options row):
/// `row` lays out as given, and while one of the inline pickers in it is
/// open, that picker's rows are drawn UNDER THE WHOLE ROW, as wide as the
/// row. The pins never move and never grow; closing folds the rows away.
/// The web's `ComposerOptionsRow` slot, iOS's and Android's
/// `InlinePickerRow`.
pub(crate) struct InlinePickerRow {
    id: ElementId,
    row: Option<AnyElement>,
}

impl InlinePickerRow {
    pub(crate) fn new(id: impl Into<ElementId>, row: impl IntoElement) -> Self {
        Self {
            id: id.into(),
            row: Some(row.into_any_element()),
        }
    }
}

impl IntoElement for InlinePickerRow {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

pub(crate) struct InlinePickerRowLayout {
    row: AnyElement,
    body: Option<AnyElement>,
}

impl gpui::Element for InlinePickerRow {
    type RequestLayoutState = InlinePickerRowLayout;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (gpui::LayoutId, Self::RequestLayoutState) {
        let slot_id = ElementId::Name(SharedString::from(format!("{:?}-row-slot", self.id)));
        let slot = window.use_keyed_state(slot_id, cx, |_, _| RowSlot::default());
        // Every layout starts empty: the open picker refills it below.
        slot.update(cx, |slot, _| slot.body = None);
        let mut row = self.row.take().expect("the row is laid out once");
        ROW_SLOTS.with(|slots| slots.borrow_mut().push(slot.clone()));
        let row_id = row.request_layout(window, cx);
        ROW_SLOTS.with(|slots| {
            slots.borrow_mut().pop();
        });
        let mut body = slot.read(cx).body.clone().map(|build| {
            v_flex()
                .w_full()
                .min_w_0()
                .child(search_list::hairline(cx).mt_1())
                .child(build(window, cx))
                .into_any_element()
        });
        let mut children = vec![row_id];
        if let Some(body) = body.as_mut() {
            children.push(body.request_layout(window, cx));
        }
        let mut style = gpui::Style::default();
        style.display = gpui::Display::Flex;
        style.flex_direction = gpui::FlexDirection::Column;
        style.size.width = gpui::relative(1.).into();
        style.min_size.width = px(0.).into();
        let layout_id = window.request_layout(style, children, cx);
        (layout_id, InlinePickerRowLayout { row, body })
    }

    fn prepaint(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        _: gpui::Bounds<gpui::Pixels>,
        layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) {
        layout.row.prepaint(window, cx);
        if let Some(body) = layout.body.as_mut() {
            body.prepaint(window, cx);
        }
    }

    fn paint(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        _: gpui::Bounds<gpui::Pixels>,
        layout: &mut Self::RequestLayoutState,
        _: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        layout.row.paint(window, cx);
        if let Some(body) = layout.body.as_mut() {
            body.paint(window, cx);
        }
    }
}

/// What the search surface's body is drawn from — the popover and the
/// inline presentation share it ([`surface_body`]).
struct SurfaceParts<T: Clone> {
    items: Vec<PickerItem<T>>,
    value: Vec<T>,
    on_change: OnPickerChange<T>,
    search: bool,
    empty_text: SharedString,
    render_item: Option<PickerRenderItem<T>>,
    panel: Option<PickerPanel>,
    fit: Option<(gpui::Anchor, gpui::Pixels)>,
    rank: Option<PickerRank<T>>,
    footer: Option<PickerFooter>,
    max: Option<usize>,
    multi: bool,
    query: Entity<InputState>,
    state: Entity<PickerSurfaceState>,
    scroll: gpui::ScrollHandle,
    rows_id: ElementId,
    caller_open: bool,
    shortcuts: bool,
    header: Option<PickerFooter>,
    toggle_keys: bool,
}

/// The search surface's body: the filter field (when `search`), the
/// scroll-capped rows with the cursor and the selection marks, the footer,
/// the fade. `dismiss` is what a single pick, Enter and Escape call — the
/// popover's close, or the inline disclosure's fold.
fn surface_body<T: Clone + PartialEq + 'static>(
    parts: &SurfaceParts<T>,
    dismiss: &PickerDismiss,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let items = parts.items.clone();
    let value = parts.value.clone();
    let on_change = parts.on_change.clone();
    let search = parts.search;
    let empty_text = parts.empty_text.clone();
    let render_item = parts.render_item.clone();
    let panel = parts.panel.clone();
    let fit = parts.fit;
    let rank = parts.rank.clone();
    let footer = parts.footer.clone();
    let max = parts.max;
    let multi = parts.multi;
    let query = parts.query.clone();
    let state = parts.state.clone();
    let scroll = parts.scroll.clone();
    let rows_id = parts.rows_id.clone();
    let caller_open = parts.caller_open;
    let state_for_focus = state.clone();
    let query_for_focus = query.clone();
                // A caller-opened surface never ran the open handler above,
                // so its field takes focus on the first frame here.
                if caller_open && search && state_for_focus.update(cx, |state, _| state.claim_focus()) {
                    query_for_focus.read(cx).focus_handle(cx).focus(window, cx);
                }
                use gpui::{InteractiveElement as _, StatefulInteractiveElement as _};
                // The view this popover paints inside: a keyboard or hover
                // move repaints it, as the base popover repaints itself.
                let parent_view_id = window.current_view();
                let filter = query.read(cx).value().trim().to_lowercase();
                if state.read(cx).query != filter {
                    // A new query starts the rows at the top again.
                    scroll.set_offset(gpui::point(px(0.), px(0.)));
                }
                state.update(cx, |state, _| state.sync_query(&filter));

                let mut column = v_flex().w_full();
                // EXP-946: the whole surface shrinks with the room its side
                // has, so a picker can never run off the window.
                if let Some((_, max_height)) = fit {
                    column = column.max_h(max_height);
                }
                // A panel REPLACES the field and the rows: the icon grid is
                // its own body, the surface around it still the primitive's.
                if let Some(panel) = &panel {
                    return column.child(panel(dismiss.clone(), window, cx));
                }
                let mut visible = match &rank {
                    Some(rank) => rank(&items, &filter, cx),
                    None => filter_items(&items, &filter),
                };
                // A caller's ranking indexes ITS view of the rows; a stale
                // answer (a memo keyed on a pool that has since been
                // rebuilt) must never reach `items[ix]`.
                visible.retain(|ix| *ix < items.len());
                // SLOP-28: THE search list's input row (the glyph, the
                // field, the result count once a query is typed) over the
                // hairline. The surface's own 4px inset already pads it.
                if search {
                    column = column
                        .child(search_list::input_row(&query, Some(visible.len()), cx).px_2())
                        .child(search_list::hairline(cx).mb_1());
                }
                if let Some(header) = parts.header.as_ref().and_then(|header| header(&filter, cx)) {
                    column = column.child(header);
                }
                if visible.is_empty() {
                    // ONE copy for "nothing here" and "nothing matched" —
                    // the web primitive's `emptyText` is the same string on
                    // both, so the IDE never invents a second one. A caller
                    // whose footer has something MORE precise to say about
                    // an empty list says it instead.
                    let note = footer.as_ref().and_then(|footer| footer(&filter, cx));
                    return match note {
                        Some(note) => column.child(note),
                        None => column.child(picker_empty_row(empty_text.clone(), cx)),
                    };
                }

                // The keyboard model: which rows can be picked, where the
                // cursor sits (clamped to what is on screen), what Enter
                // picks.
                let picked_count = value.len();
                let row_enabled = |item: &PickerItem<T>| {
                    !row_disabled(
                        item.disabled,
                        multi,
                        max,
                        picked_count,
                        item.state(&value) != PickerChecked::None,
                    )
                };
                let enabled: Vec<bool> = visible.iter().map(|ix| row_enabled(&items[*ix])).collect();
                let cursor_at = clamp_picker_selection(state.read(cx).cursor(), &enabled);
                let target = cursor_at.map(|position| items[visible[position]].value.clone());
                // The cursor is the ENTER TARGET always; whether it PAINTS
                // before the user reaches for the list is a MULTI question
                // (EXP-1045 review rounds 2 + 3). On a multi surface the
                // cursor tint IS the selection wash, so a drawn cursor on
                // row 0 would read as a picked first row — and a
                // `search = false` multi picker has no way to move it off.
                // A single row is marked by its trailing check instead, so
                // its cursor is free to paint from the first frame — it has
                // to, or "open, press Enter" would commit a row that never
                // said it was the one.
                let cursor_shown = state.read(cx).cursor_visible(multi);
                let list_active = cx.theme().list_active;

                // ⌘1–9: the nth visible row, as a click on it.
                if parts.shortcuts {
                    let rows: Vec<Option<T>> =
                        visible.iter().zip(&enabled).map(|(ix, enabled)| enabled.then(|| items[*ix].value.clone())).collect();
                    let on_change = on_change.clone();
                    let dismiss = dismiss.clone();
                    let value = value.clone();
                    column = column.capture_key_down(move |event, window, cx: &mut App| {
                        let keys = &event.keystroke;
                        if !keys.modifiers.secondary(cx) || keys.modifiers.alt || keys.modifiers.shift {
                            return;
                        }
                        let nth = keys.key.parse::<usize>().ok().filter(|nth| (1..=9).contains(nth));
                        let Some(target) = nth.and_then(|nth| rows.get(nth - 1).cloned().flatten()) else {
                            return;
                        };
                        cx.stop_propagation();
                        pick(&on_change, multi, &value, target, window, cx);
                        if !multi {
                            dismiss(window, cx);
                        }
                        cx.notify(parent_view_id);
                    });
                }

                // #EXP-2321: Space on an empty search toggles the cursor row
                // (a typed search takes the space as text).
                let toggle_keys = multi && parts.toggle_keys;
                if toggle_keys {
                    let on_change = on_change.clone();
                    let value = value.clone();
                    let target = target.clone();
                    let query = query.clone();
                    column = column.capture_key_down(move |event, window, cx: &mut App| {
                        let keys = &event.keystroke;
                        if keys.key != "space" || keys.modifiers.modified() {
                            return;
                        }
                        let typed = query.read(cx).value().to_string();
                        if domain::scope_picker::scope_multi_key(" ", &typed) != Some(domain::scope_picker::ScopeMultiKeyAction::Toggle) {
                            return;
                        }
                        cx.stop_propagation();
                        if let Some(target) = target.clone() {
                            pick(&on_change, multi, &value, target, window, cx);
                        }
                        cx.notify(parent_view_id);
                    });
                }

                let visible_count = visible.len();
                column = column
                    .capture_action(cursor_move_listener::<gpui_component::input::MoveUp>(
                        &state,
                        -1,
                        multi,
                        enabled.clone(),
                        parent_view_id,
                        scroll.clone(),
                    ))
                    .capture_action(cursor_move_listener::<gpui_component::input::MoveDown>(
                        &state,
                        1,
                        multi,
                        enabled,
                        parent_view_id,
                        scroll.clone(),
                    ))
                    .capture_action({
                        let on_change = on_change.clone();
                        let dismiss = dismiss.clone();
                        let value = value.clone();
                        let query = query.clone();
                        move |action: &gpui_component::input::Enter, window, cx: &mut App| {
                            // Plain Enter picks; shift/cmd+Enter belong to
                            // whoever is underneath (a composer's send).
                            if action.shift || action.secondary {
                                return;
                            }
                            // #EXP-2321: Enter on an empty search closes, on
                            // a typed one toggles and clears it.
                            if toggle_keys {
                                use domain::scope_picker::{scope_multi_key, ScopeMultiKeyAction};
                                let typed = query.read(cx).value().to_string();
                                if scope_multi_key("Enter", &typed) == Some(ScopeMultiKeyAction::Close) {
                                    dismiss(window, cx);
                                    cx.notify(parent_view_id);
                                    cx.stop_propagation();
                                    return;
                                }
                                if let Some(target) = target.clone() {
                                    pick(&on_change, multi, &value, target, window, cx);
                                }
                                query.update(cx, |input, cx| input.set_value("", window, cx));
                                cx.notify(parent_view_id);
                                cx.stop_propagation();
                                return;
                            }
                            let Some(target) = target.clone() else {
                                return;
                            };
                            pick(&on_change, multi, &value, target, window, cx);
                            if !multi {
                                dismiss(window, cx);
                            }
                            cx.notify(parent_view_id);
                            cx.stop_propagation();
                        }
                    })
                    .capture_action({
                        let dismiss = dismiss.clone();
                        move |_: &gpui_component::input::Escape, window, cx: &mut App| {
                            dismiss(window, cx);
                            cx.notify(parent_view_id);
                            cx.stop_propagation();
                        }
                    });

                // SLOP-28: at most `MAX_VISIBLE_ROWS` rows, then it scrolls.
                let mut rows = v_flex()
                    .id(rows_id.clone())
                    .w_full()
                    // A measured fit caps the whole COLUMN, so the rows take
                    // whatever is left of it as well.
                    .when(fit.is_some(), |rows| rows.flex_1().min_h_0())
                    .max_h(px(search_list::ROWS_MAX_HEIGHT))
                    .overflow_y_scroll()
                    .track_scroll(&scroll);
                // EXP-792 (web `Picker` highlight rows): a picked row's
                // neighbours in the RENDERED list decide which of its edges
                // keep the stroke and the radius, so a run of picked rows
                // reads as ONE bordered block, not stacked pills.
                let picked_here: Vec<bool> =
                    visible.iter().map(|ix| items[*ix].state(&value) == PickerChecked::All).collect();
                let mut section: Option<SharedString> = None;
                for (position, ix) in visible.into_iter().enumerate() {
                    let item = &items[ix];
                    let caption = item.section.clone().filter(|title| section.as_ref() != Some(title));
                    section = item.section.clone();
                    let mark = item.state(&value);
                    let selected = mark != PickerChecked::None;
                    let (top_edge, bottom_edge) = multi_row_edges(
                        multi && mark == PickerChecked::All,
                        position > 0 && picked_here[position - 1],
                        picked_here.get(position + 1).copied().unwrap_or(false),
                    );
                    let disabled = !row_enabled(item);
                    let item_value = item.value.clone();
                    let on_change = on_change.clone();
                    let dismiss = dismiss.clone();
                    let state = state.clone();
                    let value = value.clone();
                    // THE selection language (EXP-1021): a multi pick reads
                    // as the row's own highlight — fill plus the active
                    // stroke, never a circle. The stroke is also the third
                    // state: on ALL of a bulk edit's rows it is there, on
                    // only SOME the wash stands alone. The cursor rides the
                    // SAME fill, so both live in `row_fill` — one `bg` for
                    // the two of them, never one overpainting the other, and
                    // the HOVERED fill is composed the same way (gpui's hover
                    // refinement replaces `background` outright, so a picked
                    // row handed only the plain row fill would shed its mark
                    // under the pointer). Hovering MOVES the cursor here, so
                    // the pointer fill is the cursor's — except on a disabled
                    // row, which never takes it.
                    let (at_rest, under_pointer) = row_fills(
                        multi,
                        mark,
                        cursor_shown && cursor_at == Some(position),
                        disabled,
                        list_active,
                    );
                    let mut row = picker_row_filled(
                        ElementId::Name(SharedString::from(format!("{rows_id:?}-{position}"))),
                        at_rest,
                        under_pointer,
                        cx,
                    )
                    .role(gpui::Role::ListItem)
                    .aria_label(item.label.clone())
                    .aria_selected(selected)
                    // A border on EVERY row, transparent unless the row is
                    // picked: the mark must not move the rows it marks. An
                    // edge shared with another picked row loses its stroke
                    // AND its corners; gpui has one border colour per
                    // element, so the shared edge's 1px goes to padding
                    // instead — same height, no seam, no shift.
                    // SLOP-28: the search list's row height.
                    .min_h(px(search_list::ROW_HEIGHT))
                    .flex_shrink_0()
                    .border_1()
                    .border_color(gpui::transparent_black())
                    .when(multi && mark == PickerChecked::All, |row| {
                        row.border_color(t::glass::STROKE_ACTIVE.to_hsla())
                    })
                    .when(!top_edge, |row| {
                        row.border_t_0()
                            .pt(px(PICKER_ROW_PY + 1.))
                            .rounded_tl(px(0.))
                            .rounded_tr(px(0.))
                    })
                    .when(!bottom_edge, |row| {
                        row.border_b_0()
                            .pb(px(PICKER_ROW_PY + 1.))
                            .rounded_bl(px(0.))
                            .rounded_br(px(0.))
                    })
                    .when(disabled, |row| row.text_color(cx.theme().muted_foreground))
                    .on_hover(move |hovered, _window, cx| {
                        // ONE highlight: hovering MOVES the cursor onto the
                        // row under the pointer rather than painting a
                        // second tint (EXP-892).
                        if !*hovered || disabled {
                            return;
                        }
                        let moved = state.update(cx, |state, _| state.move_to(position));
                        if moved {
                            cx.notify(parent_view_id);
                        }
                    })
                    .child(draw_item(&render_item, item, cx))
                    // The trailing mark, single only ([`row_glyph`]).
                    .children(row_glyph(multi, selected, cx));
                    row = if disabled {
                        row.cursor_default()
                    } else {
                        row.on_click(move |_, window, cx| {
                            pick(&on_change, multi, &value, item_value.clone(), window, cx);
                            // Single closes on the pick; multi stays open,
                            // because a set is several picks.
                            if !multi {
                                dismiss(window, cx);
                            }
                        })
                    };
                    // The caption shares its first row's child: a child index
                    // stays a row position (`scroll_to_item`).
                    rows = match caption {
                        Some(title) => rows.child(
                            v_flex()
                                .w_full()
                                .flex_shrink_0()
                                .child(section_caption(title, cx))
                                .child(row),
                        ),
                        None => rows.child(row),
                    };
                }
                if let Some(note) = footer.as_ref().and_then(|footer| footer(&filter, cx)) {
                    rows = rows.child(note);
                }
                // The bottom fade while more rows sit below.
                let (offset, max_offset) = (f32::from(scroll.offset().y), f32::from(scroll.max_offset().y));
                // Captions fill the viewport with fewer rows than its cap.
                let more = match section {
                    Some(_) => max_offset > 0. && -offset < max_offset - 1.,
                    None => search_list::has_more_below(visible_count, offset, max_offset),
                };
                column.child(
                    v_flex()
                        .relative()
                        .w_full()
                        .when(fit.is_some(), |viewport| viewport.flex_1().min_h_0())
                        .child(rows)
                        .when(more, |viewport| {
                            viewport.child(
                                div()
                                    .absolute()
                                    .bottom_0()
                                    .left_0()
                                    .right_0()
                                    .h(px(search_list::FADE_HEIGHT))
                                    .bg(gpui::linear_gradient(
                                        180.,
                                        gpui::linear_color_stop(cx.theme().popover.opacity(0.), 0.),
                                        gpui::linear_color_stop(cx.theme().popover, 1.),
                                    )),
                            )
                        }),
                )
}

/// The muted caption over a section's rows.
fn section_caption(title: SharedString, cx: &App) -> Div {
    div()
        .w_full()
        .px_2()
        .pt_2()
        .pb_1()
        .text_xs()
        .font_weight(gpui::FontWeight::MEDIUM)
        .text_color(cx.theme().muted_foreground)
        .child(title)
}

/// A row's body: the caller's override ([`PickerRenderItem`]) when it has
/// one, else the primitive's own.
fn draw_item<T: Clone>(
    render_item: &Option<PickerRenderItem<T>>,
    item: &PickerItem<T>,
    cx: &mut App,
) -> AnyElement {
    match render_item {
        Some(render) => render(item, cx),
        None => picker_item_body(item, cx),
    }
}

/// The TWO backgrounds a search-surface row hands
/// [`crate::pickers::picker_row_filled`]: the one it paints at rest, and the
/// one it paints under the pointer.
///
/// EXP-1045 review round 2: gpui's hover refinement REPLACES `background`, so
/// a row given only the plain row fill on hover sheds its selection wash the
/// moment the pointer touches it — a `Some` row lost its whole mark, an `All`
/// row kept nothing but its stroke. The hovered fill is therefore composed by
/// the same rule, with the cursor ON: hovering MOVES the cursor onto the row
/// under the pointer (one highlight, EXP-892), so the two states are the same
/// paint. A disabled row never takes the cursor, so it hovers as it rests.
pub(crate) fn row_fills(
    multi: bool,
    mark: PickerChecked,
    at_cursor: bool,
    disabled: bool,
    cursor: Hsla,
) -> (Option<Hsla>, Option<Hsla>) {
    (
        row_fill(multi, mark, at_cursor, cursor),
        row_fill(multi, mark, !disabled, cursor),
    )
}

/// `pickers::picker_row_filled`'s vertical padding (`py_1`), which a joined
/// edge grows by the 1px border it gives up.
const PICKER_ROW_PY: f32 = 4.;

/// Which of a search-surface row's edges keep their stroke and corners:
/// `(top, bottom)`. EXP-792, the web primitive's highlight rows: a picked
/// MULTI row drops its top edge when the row ABOVE is picked and its bottom
/// edge when the row BELOW is, so adjacent picks fuse into ONE bordered
/// block. An unpicked row (and every single-pick row) keeps both edges: its
/// border is transparent anyway, and its corners are the plain row's.
pub(crate) fn multi_row_edges(picked: bool, prev_picked: bool, next_picked: bool) -> (bool, bool) {
    if !picked {
        return (true, true);
    }
    (!prev_picked, !next_picked)
}

/// [`row_fills`] for a SINGLE-pick row, where the mark is the trailing check
/// and the fill is the cursor's alone.
///
/// Exported because one surface draws the picker's rows OUTSIDE the
/// primitive: the relations linker is a native dialog, which has no trigger
/// to hang a popover off, so it builds its own list (`issue_detail`). It must
/// not invent a second answer — `pickers::picker_row` hard-codes the plain
/// row fill on hover, and hovering MOVES the selection onto the row under the
/// pointer, so the selected row is ALWAYS the hovered one and gpui's hover
/// refinement would replace its `list_active` with that weaker fill (EXP-1045
/// review round 3: the same class the primitive itself was fixed for).
pub(crate) fn single_row_fills(selected: bool, cursor: Hsla) -> (Option<Hsla>, Option<Hsla>) {
    row_fills(false, PickerChecked::None, selected, false, cursor)
}

/// The TRAILING mark a search-surface row wears — EXP-957's rule, re-pinned
/// by the EXP-1045 review and the same on all four clients: a SINGLE pick is
/// marked by a trailing check (and an unpicked row by nothing at all), a
/// MULTI pick by the row's own highlight wash and NEVER by a glyph. The menu
/// surface says the same thing with `PopupMenuItem::checked` inside
/// `crate::pickers::single_select_menu`.
fn row_glyph(multi: bool, selected: bool, cx: &App) -> Option<Icon> {
    if multi {
        return None;
    }
    selection_glyph(
        if selected {
            SelectionState::Selected
        } else {
            SelectionState::Unselected
        },
        cx,
    )
}

/// The one background a search-surface row paints: the keyboard cursor, the
/// multi SELECTION wash, or BOTH stacked.
///
/// EXP-1045 review: the two used to be two `bg` calls, the cursor's last. It
/// won — and `list_active` IS `glass::FILL_ACTIVE`, the very token the wash
/// paints, so a [`PickerChecked::Some`] row (whose whole mark is that bare
/// wash) read exactly like any hovered row under the pointer, i.e. unpicked.
/// `All` rows only survived because of their stroke. Stacking the two says
/// both at once: a picked row under the cursor sits visibly deeper than a
/// merely hovered one, and it can never lose its mark.
fn row_fill(multi: bool, mark: PickerChecked, at_cursor: bool, cursor: Hsla) -> Option<Hsla> {
    let wash = (multi && mark != PickerChecked::None).then(|| t::glass::FILL_ACTIVE.to_hsla());
    match (at_cursor.then_some(cursor), wash) {
        (Some(cursor), Some(wash)) => Some(over(cursor, wash)),
        (Some(fill), None) | (None, Some(fill)) => Some(fill),
        (None, None) => None,
    }
}

/// `top` composited over `bottom`, source-over, ALPHAS included — gpui's own
/// `Hsla::blend` keeps the base alpha, which is exactly what two translucent
/// glass washes must not do (they would stay one wash deep).
pub(crate) fn over(bottom: Hsla, top: Hsla) -> Hsla {
    let alpha = top.a + bottom.a * (1. - top.a);
    if alpha <= 0. {
        return top;
    }
    let (bottom_rgb, top_rgb) = (gpui::Rgba::from(bottom), gpui::Rgba::from(top));
    let mix = |below: f32, above: f32| (above * top.a + below * bottom.a * (1. - top.a)) / alpha;
    Hsla::from(gpui::Rgba {
        r: mix(bottom_rgb.r, top_rgb.r),
        g: mix(bottom_rgb.g, top_rgb.g),
        b: mix(bottom_rgb.b, top_rgb.b),
        a: alpha,
    })
}

/// How tall a picker menu / row list grows before it scrolls.
const PICKER_MENU_MAX_HEIGHT: f32 = 320.;

/// Report a pick: single hands over the one value, multi the WHOLE new set.
fn pick<T: Clone + PartialEq + 'static>(
    on_change: &OnPickerChange<T>,
    multi: bool,
    current: &[T],
    value: T,
    window: &mut Window,
    cx: &mut App,
) {
    let next = if multi {
        toggled_selection(current, &value)
    } else {
        vec![value]
    };
    on_change(next, window, cx);
}

/// The whole new set a multi toggle reports — the web primitive's `onChange`
/// gets the set, never the delta, so every consumer writes the same way.
/// Whether a search-surface row takes no pick: its own `disabled`, or a
/// MULTI set at its `max` (contract ×4, the web primitive's `max`): there
/// every UNPICKED row goes disabled while a picked one still toggles off.
pub(crate) fn row_disabled(
    item_disabled: bool,
    multi: bool,
    max: Option<usize>,
    picked_count: usize,
    picked: bool,
) -> bool {
    let at_cap = multi && max.is_some_and(|max| picked_count >= max);
    item_disabled || (at_cap && !picked)
}

pub(crate) fn toggled_selection<T: Clone + PartialEq>(current: &[T], value: &T) -> Vec<T> {
    if current.iter().any(|picked| picked == value) {
        current.iter().filter(|picked| *picked != value).cloned().collect()
    } else {
        let mut next = current.to_vec();
        next.push(value.clone());
        next
    }
}

/// The rows a query leaves, by index and in the caller's order — the pure
/// half of the searchable surface.
pub(crate) fn filter_items<T: Clone>(items: &[PickerItem<T>], query: &str) -> Vec<usize> {
    let needle = query.trim().to_lowercase();
    items
        .iter()
        .enumerate()
        .filter(|(_, item)| {
            needle.is_empty()
                || item_keywords(item)
                    .iter()
                    .any(|keyword| keyword.to_lowercase().contains(&needle))
        })
        .map(|(ix, _)| ix)
        .collect()
}

/// THE row body, shared by both surfaces (the web primitive's
/// `PickerItemBody`): the registry glyph in its colour — or, with a colour
/// and NO glyph, the row's coloured dot, which is what makes a label row a
/// dot and a board row a tinted glyph without either caller choosing a
/// shape — then the label, then the muted second line. A picker row is never
/// a card, on any surface.
pub(crate) fn picker_item_body<T: Clone>(item: &PickerItem<T>, cx: &App) -> AnyElement {
    let mut row = h_flex().flex_1().min_w_0().items_center().gap_2();
    if let Some(icon) = item.icon.clone() {
        let mut icon = icon.size(px(14.)).flex_shrink_0();
        if let Some(color) = item.color {
            icon = icon.text_color(color);
        }
        row = row.child(icon);
    } else if let Some(color) = item.color {
        row = row.child(div().size_2p5().rounded_full().flex_shrink_0().bg(color));
    }
    let mut text = v_flex().flex_1().min_w_0();
    let label = div()
        .w_full()
        .whitespace_nowrap()
        .overflow_hidden()
        .text_ellipsis()
        .child(item.label.clone());
    text = match &item.hint {
        Some(hint) => text.child(h_flex().w_full().min_w_0().items_center().gap_2().child(label.w_auto().min_w_0()).child(hint(cx))),
        None => text.child(label),
    };
    if let Some(description) = &item.description {
        text = text.child(
            div()
                .w_full()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .whitespace_nowrap()
                .overflow_hidden()
                .text_ellipsis()
                .child(description.clone()),
        );
    }
    row.child(text).into_any_element()
}

/// The `CommandEmpty` fallback: `pickers::empty_picker_row` with an OWNED
/// string (a picker's `empty_text` is data, not a literal).
fn picker_empty_row(message: SharedString, cx: &App) -> impl IntoElement {
    div()
        .py_4()
        .w_full()
        .text_sm()
        .text_color(cx.theme().muted_foreground)
        .text_center()
        .child(message)
}

/// The searchable surface's across-frame state: the keyboard cursor and the
/// query it belongs to. A POSITION in the filtered list — the top row on
/// every open and every query change, ↑/↓ move it, hovering moves it too.
#[derive(Default)]
struct PickerSurfaceState {
    cursor: usize,
    /// Has the user reached for the list yet — a ↑/↓, a hover, a typed query?
    /// On a MULTI surface the cursor is only the ENTER TARGET until then and
    /// paints nothing ([`Self::cursor_visible`]).
    reached: bool,
    query: String,
    /// EXP-1249: the caller-opened surface already took focus this open.
    focused: bool,
}

impl PickerSurfaceState {
    fn cursor(&self) -> usize {
        self.cursor
    }

    /// Whether the cursor paints — a MULTI-only question (EXP-1045 review
    /// round 3). There the cursor tint IS the selection wash, so a fresh
    /// surface says nothing about row 0: a resting cursor would claim the
    /// first row is picked, and a `search = false` multi picker (the status /
    /// priority filters) has no key that could move it off again. Enter still
    /// targets the row underneath.
    ///
    /// A SINGLE row wears its pick as the trailing check, so the wash is the
    /// cursor's alone and paints from the first frame: the Enter target has
    /// to be visible, or opening a searchable single picker and pressing
    /// Enter commits a row nothing ever highlighted.
    fn cursor_visible(&self, multi: bool) -> bool {
        !multi || self.reached
    }

    /// `true` when the painted cursor actually changed (only then is a
    /// repaint owed) — including the first reach, which makes it appear.
    fn move_to(&mut self, position: usize) -> bool {
        let changed = self.cursor != position || !self.reached;
        self.cursor = position;
        self.reached = true;
        changed
    }

    /// EXP-1249: `true` exactly once per open — the caller-opened surface's
    /// first frame, when its field takes focus.
    fn claim_focus(&mut self) -> bool {
        !std::mem::replace(&mut self.focused, true)
    }

    fn reset(&mut self) {
        self.focused = false;
        self.cursor = 0;
        self.reached = false;
        self.query.clear();
    }

    /// A changed query puts the top row back under the cursor — and a
    /// NON-empty one is itself a reach for the list, so the top match paints
    /// as what Enter will pick; clearing the field takes that back.
    fn sync_query(&mut self, query: &str) {
        if self.query != query {
            self.query = query.to_string();
            self.cursor = 0;
            self.reached = !query.is_empty();
        }
    }
}

/// One ↑/↓ handler on the query field's own action: move the cursor and
/// repaint the view the popover paints inside.
fn cursor_move_listener<A: gpui::Action>(
    state: &Entity<PickerSurfaceState>,
    delta: isize,
    multi: bool,
    enabled: Vec<bool>,
    parent_view_id: gpui::EntityId,
    scroll: gpui::ScrollHandle,
) -> impl Fn(&A, &mut Window, &mut App) + 'static {
    let state = state.clone();
    move |_, _window, cx| {
        let current = state.read(cx).cursor();
        // While the cursor is only the Enter target and paints nothing, the
        // first ↑/↓ REVEALS it where it already sits rather than stepping
        // past the row Enter would have picked.
        let next = if state.read(cx).cursor_visible(multi) {
            step_picker_selection(current, delta, &enabled)
        } else {
            clamp_picker_selection(current, &enabled)
        };
        if let Some(next) = next {
            if state.update(cx, |state, _| state.move_to(next)) {
                scroll.scroll_to_item(next);
                cx.notify(parent_view_id);
            }
        }
        // The cursor is the picker's while it is open: the field underneath
        // has no caret line to move.
        cx.stop_propagation();
    }
}

/// A picker mounted from a helper that has no `&mut Window` — most of the
/// IDE's property controls are `fn(&self, &Issue, &mut Context<Self>)`, and
/// growing a `window` parameter on each of them (and on every caller above
/// them) buys nothing: a `RenderOnce` element is handed one at paint time,
/// so the picker still goes through [`Picker::render`] and every signature
/// stays. The closure runs ONCE, on the frame this element paints.
#[derive(IntoElement)]
pub(crate) struct DeferredPicker {
    build: Option<Box<dyn FnOnce(&mut Window, &mut App) -> AnyElement>>,
}

impl RenderOnce for DeferredPicker {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        match self.build.take() {
            Some(build) => build(window, cx),
            None => gpui::Empty.into_any_element(),
        }
    }
}

/// Mount a picker from a window-less helper (see [`DeferredPicker`]).
pub(crate) fn deferred(
    build: impl FnOnce(&mut Window, &mut App) -> AnyElement + 'static,
) -> DeferredPicker {
    DeferredPicker {
        build: Some(Box::new(build)),
    }
}

/// #EXP-2555: a picker that mounts on press. Until a press lands on it, it
/// is the caller's trigger alone (the pixels are the same: a closed picker
/// draws nothing but its trigger) — a board's rows each built a whole
/// search picker under the assignee chip (its items, filter field and
/// popover) on every frame. A press (or Enter / Space on the focused
/// trigger) mounts it open, as the popover's own press opened it: `build`
/// gets the close callback for [`Picker::open`], and the picker drops back
/// to its trigger once it closes.
pub(crate) fn on_press(
    key: SharedString,
    trigger: AnyElement,
    build: impl FnOnce(AnyElement, PickerOnClose, &mut Window, &mut App) -> AnyElement + 'static,
) -> DeferredPicker {
    deferred(move |window, cx| {
        let entry = (window.window_handle().window_id(), key.clone());
        let host = window.current_view();
        if cx.try_global::<PressedPickers>().is_some_and(|pressed| pressed.0.contains(&entry)) {
            let on_close: PickerOnClose = Rc::new(move |_, cx: &mut App| {
                cx.default_global::<PressedPickers>().0.remove(&entry);
                cx.notify(host);
            });
            return build(trigger, on_close, window, cx);
        }
        let (pressed, keyed) = (entry.clone(), entry);
        // The trigger inside is the control (its own role + name).
        // a11y: a click guard, not a control
        div()
            .id(ElementId::Name(key))
            .on_mouse_down(gpui::MouseButton::Left, move |_, _, cx| {
                cx.stop_propagation();
                cx.default_global::<PressedPickers>().0.insert(pressed.clone());
                cx.notify(host);
            })
            .on_key_down(move |event, _, cx| {
                if crate::select_host::activates(event) {
                    cx.default_global::<PressedPickers>().0.insert(keyed.clone());
                    cx.notify(host);
                    cx.stop_propagation();
                }
            })
            .child(trigger)
            .into_any_element()
    })
}

/// #EXP-2555: the [`on_press`] pickers a press mounted open, per window and
/// key, until they close.
#[derive(Default)]
struct PressedPickers(std::collections::HashSet<(gpui::WindowId, SharedString)>);

impl gpui::Global for PressedPickers {}

/// The caller's trigger, wrapped so the surfaces can take it: upstream's
/// `DropdownMenu` wants a `Styled + Selectable + InteractiveElement +
/// IntoElement` and `Popover::trigger` a `Selectable + IntoElement`, and a
/// bare `AnyElement` is none of those. The wrapper adds NO paint of its own
/// — the caller owns how its chip looks, open or shut.
#[derive(IntoElement)]
pub(crate) struct PickerTrigger {
    base: Stateful<Div>,
    element: Option<AnyElement>,
    selected: bool,
}

impl PickerTrigger {
    pub(crate) fn new(id: ElementId, element: AnyElement) -> Self {
        Self {
            base: div().id(id),
            element: Some(element),
            selected: false,
        }
    }
}

impl Selectable for PickerTrigger {
    fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    fn is_selected(&self) -> bool {
        self.selected
    }
}

impl gpui::Styled for PickerTrigger {
    fn style(&mut self) -> &mut StyleRefinement {
        self.base.style()
    }
}

impl InteractiveElement for PickerTrigger {
    fn interactivity(&mut self) -> &mut Interactivity {
        self.base.interactivity()
    }
}

impl gpui_component::menu::DropdownMenu for PickerTrigger {}

impl RenderOnce for PickerTrigger {
    fn render(mut self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let element = self.element.take();
        self.base.children(element)
    }
}

/// The keywords a row matches on: the explicit ones, else its label.
pub(crate) fn item_keywords<T: Clone>(item: &PickerItem<T>) -> Vec<SharedString> {
    if item.keywords.is_empty() {
        vec![item.label.clone()]
    } else {
        item.keywords.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_caller_opened_surface_claims_focus_once_per_open() {
        let mut state = PickerSurfaceState::default();
        assert!(state.claim_focus(), "the first frame takes focus");
        assert!(!state.claim_focus(), "later frames leave it alone");
        state.reset();
        assert!(state.claim_focus(), "a new open takes it again");
    }

    #[test]
    fn a_row_matches_on_its_keywords_else_on_its_label() {
        let plain = PickerItem::new("a", "Alpha");
        assert_eq!(item_keywords(&plain), vec![SharedString::from("Alpha")]);
        let keyed = PickerItem::new("a", "Alpha").keywords(vec!["APP-1".into()]);
        assert_eq!(item_keywords(&keyed), vec![SharedString::from("APP-1")]);
    }

    /// The web presentation table's `search filters rows by label and
    /// keywords`: case-insensitive, on the explicit keywords when there are
    /// any, and an empty query keeps every row in the caller's order.
    #[test]
    fn search_filters_rows_by_label_and_keywords() {
        let items = vec![
            PickerItem::new("a", "Alpha").keywords(vec!["APP-1".into(), "Alpha".into()]),
            PickerItem::new("b", "Beta").keywords(vec!["APP-2".into(), "Beta".into()]),
            PickerItem::new("c", "Gamma"),
        ];
        assert_eq!(filter_items(&items, ""), vec![0, 1, 2]);
        assert_eq!(filter_items(&items, "Bet"), vec![1]);
        assert_eq!(filter_items(&items, "app-1"), vec![0]);
        assert_eq!(filter_items(&items, "gam"), vec![2], "falls back to the label");
        assert!(filter_items(&items, "zzz").is_empty());
    }

    /// The web presentation table's `multi mode … reports the whole set`:
    /// a toggle hands over the NEW set, never the delta, and a picked row
    /// toggles back off.
    #[test]
    fn a_multi_toggle_reports_the_whole_new_set() {
        let picked = vec!["a".to_string()];
        assert_eq!(
            toggled_selection(&picked, &"b".to_string()),
            vec!["a".to_string(), "b".to_string()]
        );
        assert!(toggled_selection(&picked, &"a".to_string()).is_empty());
        assert_eq!(
            toggled_selection::<String>(&[], &"a".to_string()),
            vec!["a".to_string()]
        );
    }

    /// The third state (EXP-1021 review round): an explicit `checked` WINS
    /// over membership in `value`; absent, the mark is derived from it.
    /// A bulk edit over rows that disagree is what `Some` is for.
    #[test]
    fn an_explicit_mark_wins_over_membership() {
        let picked = vec!["a".to_string()];
        let derived = PickerItem::new("a".to_string(), "Alpha");
        assert_eq!(derived.state(&picked), PickerChecked::All);
        let absent = PickerItem::new("b".to_string(), "Beta");
        assert_eq!(absent.state(&picked), PickerChecked::None);

        // A label on SOME of a bulk edit's issues: not in `value`, and still
        // marked — the bare wash, where `All` adds the inset stroke.
        let partial = PickerItem::new("b".to_string(), "Beta").checked(PickerChecked::Some);
        assert_eq!(partial.state(&picked), PickerChecked::Some);
        // …and the other way: in `value`, said to be off.
        let cleared = PickerItem::new("a".to_string(), "Alpha").checked(PickerChecked::None);
        assert_eq!(cleared.state(&picked), PickerChecked::None);
    }

    /// EXP-1045 review: a partly-picked row must keep its mark under the
    /// pointer. The cursor tint and the selection wash are the SAME token,
    /// so "cursor last" erased the only thing a `Some` row wears.
    #[test]
    fn a_partly_picked_row_keeps_its_mark_under_the_cursor() {
        // What the theme hands the surface (`list_active`), by construction.
        let cursor = t::glass::FILL_ACTIVE.to_hsla();
        let at_rest = row_fill(true, PickerChecked::Some, false, cursor);
        let hovered_unpicked = row_fill(true, PickerChecked::None, true, cursor);
        let hovered_picked = row_fill(true, PickerChecked::Some, true, cursor);
        assert_eq!(at_rest, Some(cursor), "a picked row at rest is the wash");
        assert_eq!(hovered_unpicked, Some(cursor), "the cursor alone is the wash");
        assert_ne!(
            hovered_picked, hovered_unpicked,
            "a partly-picked row under the cursor still says it is picked"
        );
        assert!(
            hovered_picked.expect("a fill").a > hovered_unpicked.expect("a fill").a,
            "the two stack, so the picked row reads deeper"
        );
        // A single pick marks by the trailing glyph, never by the wash —
        // there the fill is the cursor's alone.
        assert_eq!(row_fill(false, PickerChecked::All, true, cursor), Some(cursor));
        assert_eq!(row_fill(false, PickerChecked::All, false, cursor), None);
        assert_eq!(row_fill(true, PickerChecked::None, false, cursor), None);
    }

    /// EXP-792: adjacent picked rows fuse — the shared edge loses its stroke
    /// and its corners on BOTH sides, the outer edges keep theirs, and an
    /// unpicked row between two picks breaks the run.
    #[test]
    fn adjacent_picked_rows_share_one_border() {
        // Three picked rows in a row: a top cap, a middle, a bottom cap.
        assert_eq!(multi_row_edges(true, false, true), (true, false));
        assert_eq!(multi_row_edges(true, true, true), (false, false));
        assert_eq!(multi_row_edges(true, true, false), (false, true));
        // A lone pick is a full pill.
        assert_eq!(multi_row_edges(true, false, false), (true, true));
        // An unpicked row never joins, whatever its neighbours do.
        assert_eq!(multi_row_edges(false, true, true), (true, true));
        assert_eq!(multi_row_edges(false, false, false), (true, true));
    }

    /// EXP-1045 review round 2: the HOVERED fill is the one the pointer
    /// actually paints (gpui's hover refinement replaces `background`), so a
    /// picked row has to carry its mark there too — asserting only the cursor
    /// fill let the round-1 stacking fix be defeated by `picker_row`'s own
    /// hover style.
    #[test]
    fn a_picked_row_keeps_its_mark_under_the_pointer_too() {
        let cursor = t::glass::FILL_ACTIVE.to_hsla();
        let hovered = |mark| row_fills(true, mark, false, false, cursor).1;

        // Every multi state hovers as something, and a picked one hovers
        // DEEPER than an unpicked one — the wash is still in the paint.
        let plain = hovered(PickerChecked::None).expect("a hovered row is filled");
        let partly = hovered(PickerChecked::Some).expect("a hovered row is filled");
        let fully = hovered(PickerChecked::All).expect("a hovered row is filled");
        assert_eq!(plain, cursor, "an unpicked row hovers as the bare cursor");
        assert_ne!(partly, plain, "a partly-picked row hovers as picked");
        assert_eq!(partly, fully, "the third state is the stroke's, not the fill's");
        assert!(partly.a > plain.a, "the wash and the cursor stack");

        // A row at rest under the cursor and the same row hovered are ONE
        // paint: hovering moves the cursor onto the row it points at.
        let (at_cursor, hovered_same) = row_fills(true, PickerChecked::Some, true, false, cursor);
        assert_eq!(at_cursor, hovered_same);

        // A disabled row cannot take the cursor, so it hovers as it rests —
        // an unpicked one paints nothing at all.
        assert_eq!(
            row_fills(true, PickerChecked::None, false, true, cursor),
            (None, None)
        );
        assert_eq!(
            row_fills(true, PickerChecked::Some, false, true, cursor),
            (Some(cursor), Some(cursor)),
            "a disabled picked row keeps its wash and gains no hover tint"
        );
    }

    /// The ×4 selection-mark rule (EXP-957, re-pinned by the EXP-1021 review):
    /// **single = the trailing check, multi = the row wash**, on web, iOS,
    /// Android and here. EXP-1021 only ever changed MULTI (circles → the
    /// highlight); a single pick keeps the mark it always had. The web twin
    /// is `picker.test.tsx`'s `single mode marks the picked row with a
    /// trailing check, never a wash` / `multi mode marks picked rows by the
    /// highlight colour, never a circle`.
    #[gpui::test]
    async fn single_marks_with_a_trailing_check_and_multi_with_the_highlight(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.update(|cx| {
            gpui_component::init(cx);
            theme::init(cx);
            let fill = t::glass::FILL_ACTIVE.to_hsla();

            // Single: the check on the picked row, nothing on the others —
            // and the wash is never the mark (at rest an unhovered picked row
            // paints no fill at all, so the glyph is all there is to see).
            assert!(row_glyph(false, true, cx).is_some(), "the picked row checks");
            assert!(row_glyph(false, false, cx).is_none(), "an unpicked one does not");
            assert_eq!(
                row_fill(false, PickerChecked::All, false, fill),
                None,
                "a single pick is never marked by the wash"
            );

            // Multi: the wash on every marked row and NEVER a glyph — no
            // circle pair, no check, in any of the three states.
            for selected in [true, false] {
                assert!(
                    row_glyph(true, selected, cx).is_none(),
                    "a multi row carries no trailing glyph"
                );
            }
            assert_eq!(row_fill(true, PickerChecked::All, false, fill), Some(fill));
            assert_eq!(row_fill(true, PickerChecked::Some, false, fill), Some(fill));
            assert_eq!(row_fill(true, PickerChecked::None, false, fill), None);
        });
    }

    /// EXP-1045 review round 3: the relations linker (`issue_detail`) draws
    /// the picker's rows from its own dialog shell, so it takes its fills
    /// from the primitive too ([`single_row_fills`]). `pickers::picker_row`
    /// hard-codes the plain row fill on hover, and hovering MOVES the
    /// selection onto the row under the pointer — so the selected row is
    /// always the hovered one, and the hovered fill has to be the selection's.
    #[test]
    fn the_linker_rows_keep_their_highlight_under_the_pointer() {
        let active = t::glass::FILL_ACTIVE.to_hsla();
        assert_eq!(
            single_row_fills(true, active),
            (Some(active), Some(active)),
            "the selected row paints the same fill at rest and under the pointer"
        );
        assert_eq!(
            single_row_fills(false, active),
            (None, Some(active)),
            "an unselected row is bare until the pointer moves the selection onto it"
        );
    }

    /// EXP-1045 review round 2: the across-frame state of the searchable
    /// surface — the STALE-SEARCH rule (a query change puts the top row back
    /// under the cursor), the fresh-open reset `on_open_change` calls, and
    /// the resting cursor that paints nothing until the user reaches for the
    /// list (else an unpicked first row wears the selection wash).
    #[test]
    fn the_cursor_resets_on_a_query_change_and_on_open() {
        let mut state = PickerSurfaceState::default();
        assert_eq!(state.cursor(), 0);
        assert!(
            !state.cursor_visible(true),
            "a fresh multi surface marks no row at all"
        );

        // A reach (↑/↓ or a hover) moves the cursor AND reveals it; moving it
        // nowhere is not a repaint.
        assert!(state.move_to(2));
        assert_eq!(state.cursor(), 2);
        assert!(state.cursor_visible(true));
        assert!(!state.move_to(2), "no move, no repaint");

        // A narrowed query re-targets the top row — and paints there, because
        // typing is itself a reach: the highlight says what Enter picks.
        state.sync_query("al");
        assert_eq!(state.cursor(), 0);
        assert!(state.cursor_visible(true));
        state.move_to(1);
        state.sync_query("al");
        assert_eq!(state.cursor(), 1, "the same query leaves the cursor alone");

        // Clearing the field takes the paint back with it.
        state.sync_query("");
        assert_eq!(state.cursor(), 0);
        assert!(!state.cursor_visible(true));

        // Every open starts over (`on_open_change`).
        state.sync_query("beta");
        state.move_to(3);
        state.reset();
        assert_eq!(state.cursor(), 0);
        assert!(!state.cursor_visible(true));
        state.sync_query("beta");
        assert_eq!(state.cursor(), 0, "the reset forgot the query too");
        assert!(state.cursor_visible(true));
    }

    /// EXP-1045 review round 3: the resting cursor is withheld from a MULTI
    /// surface only. A single searchable picker with an empty query paints
    /// its cursor from the first frame — Enter commits the row under it, and
    /// a picker that opens, targets row 0 and highlights nothing commits a
    /// row the user was never shown.
    #[test]
    fn a_single_surface_paints_its_enter_target_from_the_first_frame() {
        let mut state = PickerSurfaceState::default();
        assert!(!state.cursor_visible(true), "multi waits for a reach");
        assert!(state.cursor_visible(false), "single paints row 0 at once");

        // …and it never un-paints: a cleared query drops `reached` (the multi
        // rule) without taking the single surface's highlight with it.
        state.sync_query("al");
        state.sync_query("");
        assert!(!state.cursor_visible(true));
        assert!(state.cursor_visible(false));
        state.reset();
        assert!(state.cursor_visible(false));
    }

    /// Presentation belongs to the primitive: a caller asks for `search`,
    /// for `multi` or for a `panel` — never for a popover.
    /// Contract ×4 (web `picker.tsx` `max`): at the cap the unpicked rows go
    /// disabled, the picked ones still toggle off; below it, and on a
    /// single pick, only a row's own `disabled` counts.
    #[test]
    fn a_multi_set_at_its_max_disables_only_the_unpicked_rows() {
        // Two picked of a cap of two: unpicked off, picked still live.
        assert!(row_disabled(false, true, Some(2), 2, false));
        assert!(!row_disabled(false, true, Some(2), 2, true));
        // Below the cap nothing changes.
        assert!(!row_disabled(false, true, Some(2), 1, false));
        // No cap: never.
        assert!(!row_disabled(false, true, None, 99, false));
        // A single pick ignores the cap outright.
        assert!(!row_disabled(false, false, Some(1), 1, false));
        // A row's own flag always wins.
        assert!(row_disabled(true, true, Some(2), 0, true));

        let items = vec![PickerItem::new("a".to_string(), "Alpha")];
        let noop: OnPickerChange<String> = Rc::new(|_, _, _| {});
        let picker = Picker::multi(items, vec![], gpui::Empty.into_any_element(), noop).max(3);
        assert_eq!(picker.max, Some(3));
    }

    /// A MULTI picker's ↑/↓/Enter ride the filter field's actions, so the
    /// field cannot be opted out of: `search(false)` is a no-op there and
    /// the surface stays the searchable one.
    #[test]
    fn a_multi_picker_keeps_its_filter_field() {
        let items = vec![PickerItem::new("a".to_string(), "Alpha")];
        let noop: OnPickerChange<String> = Rc::new(|_, _, _| {});
        let multi = Picker::multi(items.clone(), vec![], gpui::Empty.into_any_element(), noop.clone());
        assert!(multi.search, "multi carries the field by default");
        let multi = multi.search(false);
        assert!(multi.search, "and cannot drop it");
        assert_eq!(multi.surface(), PickerSurface::Search);
        let single = Picker::single(items, None, gpui::Empty.into_any_element(), noop);
        assert!(!single.search, "a single pick still chooses");
    }

    #[test]
    fn the_surface_follows_the_search_flag_the_mode_and_the_panel() {
        let items = vec![PickerItem::new("a".to_string(), "Alpha")];
        let noop: OnPickerChange<String> = Rc::new(|_, _, _| {});
        let picker = |search: bool, mode: PickerMode| {
            let trigger = gpui::Empty.into_any_element();
            match mode {
                PickerMode::Single => {
                    Picker::single(items.clone(), None, trigger, noop.clone()).search(search)
                }
                PickerMode::Multi => {
                    Picker::multi(items.clone(), vec![], trigger, noop.clone()).search(search)
                }
            }
        };
        assert_eq!(
            picker(false, PickerMode::Single).surface(),
            PickerSurface::Menu,
            "a short single pick is the menu"
        );
        assert_eq!(picker(true, PickerMode::Single).surface(), PickerSurface::Search);
        assert_eq!(
            picker(false, PickerMode::Multi).surface(),
            PickerSurface::Search,
            "a multi pick always needs a surface that survives a click"
        );
        assert_eq!(
            picker(false, PickerMode::Single)
                .panel(|_, _, _| gpui::Empty.into_any_element())
                .surface(),
            PickerSurface::Search,
            "a grid cannot live in a PopupMenu"
        );
        // N-6: `inline()` wins over everything — a short single pick, a
        // search, a multi pick all open in the host's flow.
        assert_eq!(picker(false, PickerMode::Single).inline().surface(), PickerSurface::Inline);
        assert_eq!(picker(true, PickerMode::Single).inline().surface(), PickerSurface::Inline);
        assert_eq!(picker(false, PickerMode::Multi).inline().surface(), PickerSurface::Inline);
    }

    #[test]
    fn the_placement_rule_replays_the_picker_presentation_fixture() {
        let fixture: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../../packages/domain-contract/fixtures/picker-presentation.json"
        ))
        .expect("picker-presentation.json parses");
        assert_eq!(fixture["inlineMaxHeight"].as_f64(), Some(288.));
        let cases = fixture["placementCases"].as_array().expect("placementCases");
        assert!(!cases.is_empty());
        for case in cases {
            let input = &case["input"];
            let requested = match input["requested"].as_str() {
                Some("inline") => Some(PickerPresentation::Inline),
                Some("popover") => Some(PickerPresentation::Popover),
                None => None,
                Some(other) => panic!("unknown requested {other}"),
            };
            let (presentation, body) = picker_placement(
                input["inDialog"].as_bool().unwrap(),
                input["inRow"].as_bool().unwrap(),
                requested,
            );
            let presentation = match presentation {
                PickerPresentation::Inline => "inline",
                PickerPresentation::Popover => "popover",
            };
            let body = match body {
                PickerBody::Surface => "surface",
                PickerBody::RowSlot => "rowSlot",
                PickerBody::UnderTrigger => "underTrigger",
            };
            assert_eq!(presentation, case["expect"]["presentation"].as_str().unwrap(), "{}", case["name"]);
            assert_eq!(body, case["expect"]["body"].as_str().unwrap(), "{}", case["name"]);
        }
    }

    #[test]
    fn inside_a_dialog_window_the_host_decides_and_a_picker_opens_inline() {
        let items = vec![PickerItem::new("a".to_string(), "Alpha")];
        let noop: OnPickerChange<String> = Rc::new(|_, _, _| {});
        let picker = || {
            Picker::single(items.clone(), None, gpui::Empty.into_any_element(), noop.clone())
        };
        assert_eq!(picker().surface_in(false), PickerSurface::Menu, "a page keeps its menu");
        assert_eq!(picker().surface_in(true), PickerSurface::Inline, "a dialog goes inline");
        assert_eq!(picker().search(true).surface_in(true), PickerSurface::Inline);
        // A caller-opened surface keeps the placement its caller chose.
        assert_eq!(
            picker().open(Rc::new(|_, _| {})).surface_in(true),
            PickerSurface::Search,
            "a caller-opened picker is placed by its caller"
        );
    }

    /// EXP-1029's acceptance case, EXP-1021's implementation: each of the
    /// ten typed constructors returns a `Picker<_>` (asserted by type) and
    /// its element carries the PRIMITIVE's surface — checked by drawing all
    /// ten in one themed window and proving every trigger reached the tree
    /// through `Picker::render`, plus the surface each one mounts.
    #[gpui::test]
    async fn every_typed_picker_renders_through_the_primitive(cx: &mut gpui::TestAppContext) {
        use std::cell::Cell;

        use domain::rows::{Issue, Label, User};
        use gpui::{IntoElement as _, ParentElement as _, Styled as _};

        /// One picker's trigger: a fixed box that reports, as it paints,
        /// that the primitive mounted it.
        fn probe(seen: &Rc<Cell<u32>>, slot: u32) -> AnyElement {
            let seen = seen.clone();
            div()
                .relative()
                .w(px(80.))
                .h(px(24.))
                .child(
                    gpui::canvas(
                        move |bounds, _, _| {
                            if bounds.size.width > px(0.) {
                                seen.set(seen.get() | (1 << slot));
                            }
                        },
                        |_, _: (), _, _| {},
                    )
                    .absolute()
                    .size_full(),
                )
                .into_any_element()
        }

        fn issue_row(id: &str, identifier: &str) -> Issue {
            serde_json::from_value(serde_json::json!({
                "id": id,
                "board_id": "board-1",
                "number": 1,
                "identifier": identifier,
                "title": "A title",
                "status": "backlog",
            }))
            .expect("issue row")
        }

        struct Pickers {
            seen: Rc<Cell<u32>>,
            surfaces: Rc<Cell<[Option<PickerSurface>; 6]>>,
        }

        impl gpui::Render for Pickers {
            fn render(
                &mut self,
                window: &mut Window,
                cx: &mut gpui::Context<Self>,
            ) -> impl IntoElement {
                let seen = self.seen.clone();
                let surfaces = self.surfaces.clone();
                let mut mounted: [Option<PickerSurface>; 6] = [None; 6];
                let noop: OnPickerChange<String> = Rc::new(|_, _, _| {});

                let issues = vec![issue_row("issue-1", "EXP-1")];
                let labels: Vec<Label> = vec![serde_json::from_value(serde_json::json!({
                    "id": "label-1",
                    "team_id": "team-1",
                    "name": "bug",
                    "color": "#EF4444",
                }))
                .expect("label row")];
                let members: Vec<User> = vec![serde_json::from_value(serde_json::json!({
                    "id": "user-1",
                    "name": "Ada Lovelace",
                    "email": "ada@example.com",
                }))
                .expect("user row")];
                let devices = vec![device_picker::DevicePickerDevice {
                    id: "device-1".to_string(),
                    name: "studio".to_string(),
                    icon: Some("laptop".to_string()),
                    server: false,
                    description: Some("Offline".to_string()),
                    disabled: true,
                    badge: None,
                }];
                let accounts = vec![coding::AccountOption {
                    id: "4e5f6a7b".to_string(),
                    agent: coding::CodingAgent::Claude,
                    email: "ada@example.com".to_string(),
                    is_last_used: true,
                    health: coding::Health::Ok,
                    limits: None,
                }];

                // Each constructor is bound to a `Picker<_>` FIRST — that
                // binding is the type assertion the contract asks for — and
                // only then rendered through the primitive.
                let issue: Picker<String> =
                    issue_picker::issue_multi_picker(&issues, vec![], probe(&seen, 0), noop.clone());
                mounted[0] = Some(issue.surface());
                let account: Picker<String> =
                    account_picker::account_picker(&accounts, None, probe(&seen, 1), noop.clone());
                mounted[1] = Some(account.surface());
                let device: Picker<String> =
                    device_picker::device_picker(&devices, None, probe(&seen, 2), noop.clone());
                mounted[2] = Some(device.surface());
                let assignee: Picker<String> = assignee_picker::assignee_picker(
                    &members,
                    &[],
                    PickerMode::Single,
                    vec![],
                    true,
                    probe(&seen, 3),
                    noop.clone(),
                );
                mounted[3] = Some(assignee.surface());
                let icon: Picker<String> = icon_picker::icon_picker(
                    icon_picker::IconSet::Device,
                    None,
                    probe(&seen, 4),
                    noop.clone(),
                );
                mounted[4] = Some(icon.surface());
                let label: Picker<String> =
                    label_picker::label_picker(&labels, vec![], probe(&seen, 5), noop.clone());
                mounted[5] = Some(label.surface());

                surfaces.set(mounted);
                v_flex()
                    .w(px(400.))
                    .child(issue.render(window, cx))
                    .child(account.render(window, cx))
                    .child(device.render(window, cx))
                    .child(assignee.render(window, cx))
                    .child(icon.render(window, cx))
                    .child(label.render(window, cx))
            }
        }

        let seen = Rc::new(Cell::new(0u32));
        let surfaces = Rc::new(Cell::new([None; 6]));
        let (seen_out, surfaces_out) = (seen.clone(), surfaces.clone());
        cx.update(|cx| {
            gpui_component::init(cx);
            theme::init(cx);
            // The typed constructors resolve their glyph tints WITHOUT a
            // theme handle (their signatures are the cross-platform
            // contract). That is only sound while the theme-free answer IS
            // the themed one.
            for token in [
                domain::options::ColorToken::MutedForeground,
                domain::options::ColorToken::Foreground,
                domain::options::ColorToken::Yellow,
                domain::options::ColorToken::Green,
                domain::options::ColorToken::Red,
                domain::options::ColorToken::Orange,
                domain::options::ColorToken::Blue,
            ] {
                assert_eq!(
                    crate::icons::static_token_color(token),
                    crate::icons::token_color(token, cx),
                    "{token:?}: the theme-free tint must be the themed one"
                );
            }
        });
        let (_view, cx) = cx.add_window_view(|_, _| Pickers { seen, surfaces });
        cx.update(|window, cx| window.draw(cx).clear(cx));

        assert_eq!(
            seen_out.get(),
            (1 << 6) - 1,
            "all six typed pickers mounted their trigger through Picker::render"
        );
        let mounted = surfaces_out.get();
        let expected = [
            PickerSurface::Search, // issue   — searchable, multi
            PickerSurface::Menu,   // account — a short single pick
            PickerSurface::Menu,   // device  — a short single pick
            PickerSurface::Search, // assignee— searchable
            PickerSurface::Search, // icon    — the swatch grid panel
            PickerSurface::Search, // label   — searchable, multi
        ];
        for (ix, want) in expected.into_iter().enumerate() {
            assert_eq!(mounted[ix], Some(want), "picker {ix} mounts the {want:?} surface");
        }
    }
}

//! #EXP-2331 GENUI STEP ×desktop (decision-card.json `$comment`, plan-card.json
//! GENUI PAGES; web `packages/ui genui-page.tsx`): a genui page's DRAFT in
//! the decision card and on THE plan page: the plan-card surface frame
//! (`card.surfaceRadius` / `surfacePadding`, the card stroke) under the
//! caption `genui_label(pin)` (`card.surfaceLabelGap` above it, the
//! `copy.surface` caption style), painting the page's surface READ-ONLY
//! through THE THEMED RENDER ([`crate::themed_surface`]) with the stamped
//! theme of the version the page was pinned to. The version's document is
//! fetched on demand (`designSystems.get {id, version}`) and cached per id +
//! version (a version is immutable); a skeleton block while it loads; a null
//! pin or a failed fetch paints the DEFAULT theme; a surface that is not
//! A2UI 1.0 = THE inline marker.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use domain::decision_card::DecisionPage;
use domain::plan_card::{genui_label, GenuiPage, GenuiPagePin};
use eui_core::theme::{Density, Mode};
use eui_gpui::view::SurfaceView;
use gpui::{div, px, AnyElement, App, Entity, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _, SharedString, Styled as _, Window};
use gpui_component::{v_flex, ActiveTheme as _};
use serde_json::{json, Value};

use crate::themed_surface::{themed_surface_view, ThemedLook};

/// The skeleton block's height while the pinned version loads.
const SKELETON_HEIGHT: f32 = 96.;

#[derive(Clone)]
enum Load {
    Loading,
    Ready(Arc<Value>),
    Failed,
}

/// One page's built view and the look it was built with.
struct Built {
    look_key: String,
    view: Option<Entity<SurfaceView>>,
}

/// The documents per (id, version), the stamped looks, the built views per
/// card step (host view state, never synced).
#[derive(Default)]
struct GenuiPages {
    documents: HashMap<(String, u32), Load>,
    looks: HashMap<String, ThemedLook>,
    views: HashMap<String, Built>,
    building: HashSet<String>,
}

impl gpui::Global for GenuiPages {}

/// The app's mode (the desktop paints dark unless the theme says light).
fn app_mode(cx: &App) -> Mode {
    if cx.theme().mode.is_dark() {
        Mode::Dark
    } else {
        Mode::Light
    }
}

fn mode_id(mode: Mode) -> &'static str {
    match mode {
        Mode::Light => "light",
        Mode::Dark => "dark",
    }
}

/// `designSystems.get {id, version}` once per version.
fn fetch(id: &str, version: u32, cx: &mut App) {
    let key = (id.to_string(), version);
    let Some(trpc) = crate::queries::trpc_client(cx) else {
        cx.default_global::<GenuiPages>().documents.insert(key, Load::Failed);
        return;
    };
    cx.default_global::<GenuiPages>().documents.insert(key.clone(), Load::Loading);
    let id = id.to_string();
    let task = cx.background_executor().spawn(async move { api::design_systems::get(&trpc, &id, Some(Value::from(version))) });
    cx.spawn(async move |cx| {
        let result = task.await;
        let _ = cx.update(|cx| {
            let load = match result {
                Ok(read) => Load::Ready(Arc::new(read.document)),
                Err(err) => {
                    // A failed fetch paints the default theme (decision-card.json).
                    log::warn!("[genui page] design system {} v{} did not load: {err}", key.0, key.1);
                    Load::Failed
                }
            };
            cx.default_global::<GenuiPages>().documents.insert(key, load);
            cx.refresh_windows();
        });
    })
    .detach();
}

/// The look a page paints with, keyed: `None` while its version loads.
fn look_for(pin: Option<&GenuiPagePin>, mode: Mode, cx: &mut App) -> Option<(String, ThemedLook)> {
    let default = |cx: &mut App| {
        let key = format!("default:{}", mode_id(mode));
        let look = cx
            .default_global::<GenuiPages>()
            .looks
            .entry(key.clone())
            .or_insert_with(|| ThemedLook { theme: eui_core::themes::default_theme(), mode, density: Density::Default, issues: Vec::new() })
            .clone();
        (key, look)
    };
    let Some(pin) = pin else { return Some(default(cx)) };
    let document_key = (pin.id.clone(), pin.version);
    let load = cx.try_global::<GenuiPages>().and_then(|pages| pages.documents.get(&document_key).cloned());
    let document = match load {
        None => {
            fetch(&pin.id, pin.version, cx);
            return None;
        }
        Some(Load::Loading) => return None,
        Some(Load::Failed) => return Some(default(cx)),
        Some(Load::Ready(document)) => document,
    };
    let key = format!("{}:{}:{}", pin.id, pin.version, mode_id(mode));
    let look = cx
        .default_global::<GenuiPages>()
        .looks
        .entry(key.clone())
        .or_insert_with(|| {
            let stamped = domain::design_systems::stamp_theme(&document, &pin.id, pin.name.as_deref().unwrap_or_default(), domain::design_systems::VersionPick::Number(i64::from(pin.version)));
            ThemedLook::stamped(&stamped, mode, &domain::design_systems::document_density(&document))
        })
        .clone();
    Some((key, look))
}

/// The page's surface in the show form `{version, root, data}`.
fn surface_value(genui: &GenuiPage) -> Value {
    json!({ "version": genui.surface.version, "root": genui.surface.root, "data": genui.surface.data })
}

/// The built view for `view_key` with `look`, built (deferred: a view needs
/// the window mutably) when missing or styled for another look.
fn view_for(view_key: &str, genui: &GenuiPage, look_key: &str, look: &ThemedLook, window: &Window, cx: &mut App) -> Option<Entity<SurfaceView>> {
    // A replaced card (same message id, another draft) rebuilds too.
    let surface = surface_value(genui);
    let look_key = format!("{look_key}#{:x}", {
        use std::hash::{Hash as _, Hasher as _};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        surface.to_string().hash(&mut hasher);
        hasher.finish()
    });
    let pages = cx.default_global::<GenuiPages>();
    if let Some(built) = pages.views.get(view_key).filter(|built| built.look_key == look_key) {
        return built.view.clone();
    }
    if !pages.building.insert(view_key.to_string()) {
        return None;
    }
    let (view_key, look) = (view_key.to_string(), look.clone());
    window.defer(cx, move |window, cx| {
        let view = themed_surface_view(&format!("genui-{view_key}"), &surface, &look, window, cx);
        let pages = cx.default_global::<GenuiPages>();
        pages.building.remove(&view_key);
        pages.views.insert(view_key, Built { look_key, view });
        cx.refresh_windows();
    });
    None
}

/// THE draft block of a genui page (`None` = a plain page): the caption,
/// then the frame (a skeleton while the pinned version loads), or the
/// inline marker for a surface that is not A2UI 1.0.
pub(crate) fn genui_block(message_id: &str, step: usize, page: &DecisionPage, window: &Window, cx: &mut App) -> Option<AnyElement> {
    let genui = page.genui.as_ref()?;
    let card = domain::plan_card::card();
    let label = genui_label(genui.design_system.as_ref());
    let test_id = SharedString::from(format!("{}-{message_id}-{step}", domain::plan_card::test_ids().genui));
    let readable = genui.surface.version.as_deref() == Some("1.0");
    let body = if !readable {
        crate::surface_card::unread_marker(&format!("{message_id}-{step}"), cx)
    } else {
        let mode = app_mode(cx);
        let content = match look_for(genui.design_system.as_ref(), mode, cx) {
            None => crate::feedback::skeleton_block(SharedString::from(format!("{test_id}-skeleton")), SKELETON_HEIGHT, cx),
            Some((look_key, look)) => match view_for(&format!("{message_id}-{step}"), genui, &look_key, &look, window, cx) {
                Some(view) => view.into_any_element(),
                None => div().min_h(px(48.)).into_any_element(),
            },
        };
        div()
            .relative()
            .w_full()
            .min_w_0()
            .p(px(card.surface_padding))
            .rounded(px(card.surface_radius))
            .border_1()
            .border_color(theme::tokens::glass::STROKE_CARD.to_hsla())
            .bg(theme::tokens::glass::FILL_ROW.to_hsla())
            .overflow_hidden()
            .child(content)
            // READ-ONLY: presses, inputs and links do nothing.
            .child(div().absolute().inset_0().occlude())
            .into_any_element()
    };
    Some(
        v_flex()
            .id(test_id)
            .mt(px(card.block_gap))
            .w_full()
            .min_w_0()
            .gap(px(card.surface_label_gap))
            .child(crate::plan_card::caption(&label, cx).font_weight(FontWeight::MEDIUM))
            .child(body)
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(pin: Option<GenuiPagePin>, version: Option<&str>) -> DecisionPage {
        DecisionPage {
            genui: Some(GenuiPage {
                kind: domain::plan_card::GenuiPageType::Genui,
                surface: domain::plan_card::GenuiPageSurface {
                    version: version.map(str::to_string),
                    root: json!({"id": "s", "component": "Stack", "children": [{"id": "b", "component": "Button", "props": {"label": "Ship"}}]}),
                    data: None,
                },
                design_system: pin,
            }),
            ..DecisionPage::default()
        }
    }

    /// A null pin paints at once with the default theme; a plain page draws
    /// nothing; the view is built once per look.
    #[gpui::test]
    fn a_null_pin_paints_the_default_theme(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            gpui_component::init(cx);
            theme::init(cx);
        });
        let cx = cx.add_empty_window();
        cx.update(|window, cx| {
            assert!(genui_block("m", 0, &DecisionPage::default(), window, cx).is_none());
            let (key, look) = look_for(None, Mode::Dark, cx).expect("no load for a null pin");
            assert!(key.starts_with("default"));
            assert_eq!(look.theme.id, eui_core::themes::DEFAULT_THEME_ID);
            assert!(genui_block("m", 0, &page(None, Some("1.0")), window, cx).is_some());
            assert!(genui_block("m", 1, &page(None, None), window, cx).is_some(), "the unreadable marker");
        });
        cx.run_until_parked();
        cx.update(|_, cx| {
            let pages = cx.global::<GenuiPages>();
            assert!(pages.views.get("m-0").is_some_and(|built| built.view.is_some()), "built with the default look");
            assert!(!pages.views.contains_key("m-1"), "an unreadable surface builds no view");
        });
    }

    /// A failed fetch paints the default theme; a loaded version its
    /// stamped theme at the document's density, cached per version.
    #[gpui::test]
    fn a_failed_fetch_paints_the_default_and_a_loaded_one_its_theme(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            let failed = GenuiPagePin { id: "ds-1".into(), name: Some("Acme".into()), version: 3 };
            cx.default_global::<GenuiPages>().documents.insert(("ds-1".into(), 3), Load::Failed);
            assert!(look_for(Some(&failed), Mode::Dark, cx).is_some_and(|(key, _)| key.starts_with("default")));
            assert_eq!(genui_label(Some(&failed)), "Draft · Acme v3");

            let pinned = GenuiPagePin { id: "ABCDEF12-3456-4789-8abc-def012345678".into(), name: Some("Brand".into()), version: 2 };
            let document = json!({"format": 1, "density": "compact", "theme": {"extends": "neutral", "modes": {"dark": {"color": {"primary": "#ea580c"}}}}});
            cx.default_global::<GenuiPages>().documents.insert((pinned.id.clone(), 2), Load::Ready(Arc::new(document)));
            let (key, look) = look_for(Some(&pinned), Mode::Dark, cx).expect("loaded");
            assert_eq!(key, format!("{}:2:dark", pinned.id));
            assert_eq!(look.theme.id, "ds-abcdef12-v2");
            assert_eq!(look.density, Density::Compact);
            cx.default_global::<GenuiPages>().documents.insert((pinned.id.clone(), 7), Load::Loading);
            assert!(look_for(Some(&GenuiPagePin { version: 7, ..pinned }), Mode::Dark, cx).is_none(), "a skeleton while it loads");
        });
    }
}

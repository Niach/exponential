//! #EXP-1493 THE Mosaic (eUI `Mosaic`; web `packages/ui/src/picture-group.tsx`
//! `Mosaic`): THE wide picture group, `domain::plan_page::mosaic_tiles`
//! geometry (`plan-page.json` `mosaicCases` + `mosaic`): one = one large
//! tile, two = two halves side by side, three or more = the first large on
//! the left (both rows, `largeFraction` of the width), the next two small
//! stacked on the right, the last carrying "+N" over a black 0.55 scrim;
//! `gap` between tiles, the whole group `aspect` w/h, each tile `radius` +
//! the glass-stroke hairline over the muted fill, pictures CONTAINED and
//! the group at most `wide.pictureMaxHeight` tall (#EXP-2771). A press
//! on a tile = `on_open(index)`.

use std::rc::Rc;

use gpui::{
    div, img, prelude::FluentBuilder as _, px, relative, AnyElement, App, Div, Entity, InteractiveElement as _,
    IntoElement as _, ObjectFit, ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, Window,
};
use gpui_component::{h_flex, v_flex, ActiveTheme as _, Icon};

use crate::icons::registry;

use domain::plan_page::{mosaic_tiles, MosaicTile, MosaicTileSize, PlanPicture, PLAN_PAGE};

use crate::markdown::{ImageCache, ImageSlot};

/// A tile press: the picture's index in the group.
pub(crate) type OnMosaicOpen = Rc<dyn Fn(usize, &mut Window, &mut App)>;

/// THE Mosaic over `pictures` (`src` = canonical `/api/attachments/<id>`
/// keys; `alt` names the tile, web's `aria-label={picture.alt}`).
/// `images` = `None` paints every tile as the muted placeholder (the
/// styleguide specimen).
pub(crate) fn mosaic(
    id: &str,
    pictures: &[PlanPicture],
    images: Option<&Entity<ImageCache>>,
    on_open: Option<OnMosaicOpen>,
    cx: &mut App,
) -> AnyElement {
    let spec = &PLAN_PAGE.mosaic;
    let tiles = mosaic_tiles(pictures.len());
    let tile = |at: usize, cx: &mut App| -> AnyElement {
        match tiles.get(at) {
            Some(entry) => mosaic_tile(id, entry, pictures.get(entry.index), images, on_open.clone(), cx),
            None => div().into_any_element(),
        }
    };
    let group = h_flex()
        .id(SharedString::from(format!("{}-{id}", PLAN_PAGE.test_ids.mosaic)))
        .w_full()
        .max_w(px(PLAN_PAGE.wide.picture_max_height * spec.aspect))
        .aspect_ratio(spec.aspect)
        .gap(px(spec.gap));
    match tiles.len() {
        0 => div().into_any_element(),
        1 => group.child(tile(0, cx)).into_any_element(),
        2 => group.child(tile(0, cx)).child(tile(1, cx)).into_any_element(),
        _ => {
            let large = tile(0, cx);
            let (top, bottom) = (tile(1, cx), tile(2, cx));
            group
                .child(grow(spec.large_fraction).h_full().flex().child(large))
                .child(grow(1. - spec.large_fraction).h_full().child(v_flex().size_full().gap(px(spec.gap)).child(top).child(bottom)))
                .into_any_element()
        }
    }
}

/// THE pending tile's face (plan-page.json): the `editor-image` glyph,
/// muted, over `words`, filling its tile.
pub(crate) fn placeholder(words: &str, cx: &App) -> Div {
    div()
        .absolute()
        .inset_0()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_2()
        .px_3()
        .bg(cx.theme().muted)
        .text_xs()
        .text_center()
        .text_color(cx.theme().muted_foreground)
        .child(
            Icon::new(registry::EDITOR_IMAGE)
                .size(px(domain::plan_card::PLAN_CARD.tiles.placeholder_glyph))
                .text_color(cx.theme().muted_foreground.opacity(0.6)),
        )
        .child(SharedString::from(words.to_string()))
}

/// #EXP-2374: a picture whose load failed (`copy.pictureFailed: <alt>`).
pub(crate) fn failed_words(alt: &str) -> String {
    let alt = alt.trim();
    format!("{}: {}", PLAN_PAGE.copy.picture_failed, if alt.is_empty() { "unnamed" } else { alt })
}

/// A flex child taking `fraction` of what the gaps leave.
fn grow(fraction: f32) -> Div {
    let mut column = div().min_w_0().flex_basis(relative(0.));
    column.style().flex_grow = Some(fraction);
    column.style().flex_shrink = Some(1.);
    column
}

fn mosaic_tile(
    group: &str,
    entry: &MosaicTile,
    picture: Option<&PlanPicture>,
    images: Option<&Entity<ImageCache>>,
    on_open: Option<OnMosaicOpen>,
    cx: &mut App,
) -> AnyElement {
    let spec = &PLAN_PAGE.mosaic;
    let label = picture.map(|picture| picture.alt.clone()).unwrap_or_default();
    let src = picture.map(|picture| picture.src.clone()).unwrap_or_default();
    // #EXP-1947: a picture the source rule refuses is never fetched.
    let mut failed = false;
    let picture = match (picture, images) {
        (Some(picture), Some(images)) if crate::image_actions::source_allowed(&picture.src, cx) => match images.update(cx, |cache, cx| cache.slot(&picture.src, cx)) {
            // Absolute over the tile: the tile's flex height is no definite
            // percent base, so the img's own aspect would overflow it (a crop).
            ImageSlot::Ready(image) => Some(img(image).absolute().inset_0().size_full().object_fit(ObjectFit::Contain).into_any_element()),
            // #EXP-2374: a load that failed = THE pending tile, failed words.
            ImageSlot::Failed(_) | ImageSlot::Unrenderable => {
                failed = true;
                None
            }
            _ => None,
        },
        _ => None,
    };
    let ready = picture.is_some();
    let index = entry.index;
    let size = match entry.size {
        MosaicTileSize::Large => "large",
        MosaicTileSize::Half => "half",
        MosaicTileSize::Small => "small",
    };
    let tile = div()
        .id(SharedString::from(format!("mosaic-tile-{group}-{index}-{size}")))
        .relative()
        .flex_1()
        .min_w_0()
        .min_h_0()
        .size_full()
        .overflow_hidden()
        .rounded(px(spec.radius))
        .border_1()
        .border_color(theme::tokens::glass::STROKE_ROW.to_hsla())
        .bg(cx.theme().muted)
        .cursor_pointer()
        .children(picture)
        .when(src.starts_with("upload:"), |tile| {
            tile.child(placeholder(&format!("{}: {}", PLAN_PAGE.copy.picture_pending, src.trim_start_matches("upload:")), cx))
        })
        .when(failed, |tile| tile.child(placeholder(&failed_words(&label), cx)))
        .when(entry.more > 0, |tile| {
            tile.child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(gpui::black().opacity(0.55))
                    .text_lg()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(gpui::white())
                    .child(SharedString::from(format!("+{}", entry.more))),
            )
        })
        .when_some(on_open, move |tile, on_open| {
            tile.role(gpui::Role::Button).aria_label(label).on_click(move |_, window, cx| {
                cx.stop_propagation();
                on_open(index, window, cx);
            })
        });
    // #EXP-1947: a rendered tile answers THE image menu.
    crate::image_actions::attachment_menu_when(tile, ready, &src, images)
}

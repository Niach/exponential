//! `annotate` (coding): #EXP-2740 THE viewer in annotate mode
//! (`fixtures/annotation.json` `specimen` ×4; web `AnnotateSpecimen`): the
//! REAL [`crate::annotator::Annotator`] over the committed sample picture
//! (`specimen.attachment`, seeded into the entry's cache, never fetched),
//! the specimen's marks drawn, its tool and colour picked and note
//! `editing` in its field, wide at 1280 × 720 (the notes list beside).
//! `EXP_DEV_SCREEN=specimen:annotate` draws it full-window.

use std::rc::Rc;

use domain::annotation::ANNOTATION;
use gpui::{div, px, App, Div, ParentElement as _, Styled as _, Window};

use crate::annotator::{AnnotateTarget, Annotator, AnnotatorStart};
use crate::markdown::ImageCache;

pub(crate) const ID: &str = "annotate";
pub(crate) const OWNER: &str = "EXP-2740";

/// The specimen's size (`specimen.$comment`: wide = 1280 × 720).
const WIDE: (f32, f32) = (1280., 720.);

pub(crate) fn render(window: &mut Window, cx: &mut App) -> Div {
    let spec = &ANNOTATION.specimen;
    let images = window
        .use_keyed_state("sg-annotate-images", cx, |_, _| {
            let mut cache = ImageCache::new(None);
            crate::specimen_pictures::seed_attachments(&mut cache);
            cache
        })
        .clone();
    let view = window
        .use_keyed_state("sg-annotate-view", cx, move |window, cx| {
            let target = AnnotateTarget {
                url: format!("/api/attachments/{}", spec.attachment),
                label: Some(spec.label.clone()),
                marks: spec.marks.clone(),
                on_done: Rc::new(|_: crate::annotator::AnnotateResult, _: &mut Window, _: &mut App| {}),
            };
            let start = AnnotatorStart { tool: Some(spec.tool.clone()), color: Some(spec.color.clone()), editing: Some(spec.editing) };
            Annotator::new(target, images, start, window, cx)
        })
        .clone();
    div()
        .w_full()
        .max_w(px(WIDE.0))
        .h(px(WIDE.1))
        .overflow_hidden()
        .rounded(px(24.))
        .border_1()
        .border_color(theme::tokens::glass::STROKE_CARD.to_hsla())
        .child(view)
}

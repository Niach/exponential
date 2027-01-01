//! #ARC-134: what `picture::memory` says an SVG takes is never less than what
//! gpui takes to paint it. Alone in its process: it counts every allocation.

#[path = "../src/picture/memory.rs"]
mod memory;

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::Arc;

use gpui::{Image, ImageFormat, SvgRenderer};

struct Counting;

static NOW: AtomicUsize = AtomicUsize::new(0);
static MOST: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        MOST.fetch_max(NOW.fetch_add(layout.size(), SeqCst) + layout.size(), SeqCst);
        System.alloc(layout)
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        MOST.fetch_max(NOW.fetch_add(layout.size(), SeqCst) + layout.size(), SeqCst);
        System.alloc_zeroed(layout)
    }

    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        NOW.fetch_sub(layout.size(), SeqCst);
        System.dealloc(at, layout)
    }
}

#[global_allocator]
static COUNTING: Counting = Counting;

/// The tree, its paths and the like, which the estimate leaves out.
const REST: f64 = 3e6;

#[test]
fn it_never_says_too_little() {
    let all = r#"<rect width="100%" height="100%"/>"#;
    let on = |defs: &str, with: &str| format!("<defs>{defs}</defs><g {with}>{all}</g>");
    let filter = |steps: &str| on(&format!(r#"<filter id="a" x="0" y="0" width="1" height="1">{steps}</filter>"#), r##"filter="url(#a)""##);
    let mut nested = all.to_string();
    for _ in 0..3 {
        nested = format!(r#"<image width="400" height="400" href="data:image/svg+xml,{}"/>"#, drawing(&nested).replace('%', "%25").replace('#', "%23").replace('"', "%22").replace('<', "%3C").replace('>', "%3E"));
    }
    let drawings = [
        ("plain", all.to_string()),
        ("groups", format!(r#"{}{all}{}"#, r#"<g opacity="0.5">"#.repeat(9), "</g>".repeat(9))),
        ("turned", format!(r#"<g transform="rotate(30) scale(9)" opacity="0.5">{all}<g opacity="0.5">{all}</g></g>"#)),
        ("mask", on(&format!(r##"<mask id="b">{all}</mask><mask id="a" mask="url(#b)"><g opacity="0.5">{all}</g></mask>"##), r##"mask="url(#a)""##)),
        ("clip", on(&format!(r##"<clipPath id="b">{all}</clipPath><clipPath id="a" clip-path="url(#b)"><rect width="100%" height="100%" clip-path="url(#b)"/></clipPath>"##), r##"clip-path="url(#a)""##)),
        ("pattern", format!(r##"<pattern id="a" patternUnits="userSpaceOnUse" width="900" height="900" patternTransform="scale(1.5)"><g opacity="0.5">{all}</g></pattern><rect width="9" height="9" fill="url(#a)"/>"##)),
        ("nested", nested),
        ("blur", filter(r#"<feGaussianBlur stdDeviation="1"/>"#)),
        ("large blur", filter(r#"<feGaussianBlur stdDeviation="20"/>"#)),
        ("shadow", filter(r#"<feDropShadow dx="3" dy="3" stdDeviation="3"/>"#)),
        ("blend", filter(r#"<feBlend in="SourceGraphic" in2="SourceAlpha"/>"#)),
        ("displacement", filter(r#"<feDisplacementMap in="SourceGraphic" in2="SourceAlpha" scale="9"/>"#)),
        ("arithmetic", filter(r#"<feComposite operator="arithmetic" k1="1" in="SourceGraphic" in2="SourceAlpha"/>"#)),
        ("morphology", filter(r#"<feMorphology radius="2"/>"#)),
        ("convolve", filter(r#"<feConvolveMatrix order="3" kernelMatrix="1 1 1 1 1 1 1 1 1"/>"#)),
        ("light", filter(r#"<feDiffuseLighting><feDistantLight azimuth="9"/></feDiffuseLighting>"#)),
        ("tile", filter(r#"<feFlood width="50%"/><feTile/>"#)),
        ("merge", filter(r#"<feOffset dx="3" result="o"/><feMerge><feMergeNode in="o"/><feMergeNode in="SourceGraphic"/></feMerge>"#)),
        ("image", filter(r##"<feImage href="#i"/>"##) + &format!(r#"<defs><g id="i"><g opacity="0.5">{all}</g></g></defs>"#)),
        ("large filter", format!(r##"<filter id="a" filterUnits="userSpaceOnUse" x="-2000" y="-2000" width="4500" height="4500"><feFlood/></filter><rect width="9" height="9" filter="url(#a)"/>"##)),
    ];
    for (name, inside) in drawings {
        let svg = drawing(&inside).into_bytes();
        let (held, canvas) = memory::held(&usvg::Tree::from_data(&svg, &usvg::Options::default()).unwrap(), 2.0).unwrap();
        assert!(name == "plain" || held > canvas, "{name}: nothing of it is in the drawing");
        let image = Image::from_bytes(ImageFormat::Svg, svg);
        let renderer = SvgRenderer::new(Arc::new(()));
        let before = NOW.load(SeqCst);
        MOST.store(before, SeqCst);
        let painted = image.to_image_data(renderer).unwrap();
        let took = (MOST.load(SeqCst) - before) as f64;
        drop(painted);
        println!("{name}: {:.1} MB, said {:.1} MB", took / 1e6, held * 4.0 / 1e6);
        assert!(took <= held * 4.0 + REST, "{name}: {took} bytes, said {}", held * 4.0);
    }
}

fn drawing(inside: &str) -> String {
    format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="400" height="400">{inside}</svg>"#)
}

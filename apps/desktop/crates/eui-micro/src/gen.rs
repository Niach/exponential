//! The generator (feature `gen`): bakes the asset pack, renders the
//! goldens and the wire vectors. `cargo run -p eui-micro --features gen --
//! all` from apps/desktop rewrites packages/exponential-ui/micro/ and
//! fixtures/micro-{display,keyframes}*.json; the tests fail when they drift.

use std::fs;
use std::path::{Path, PathBuf};

pub use crate::fixtures::repo_root;

use serde_json::{json, Map, Value};
use tiny_skia::{FillRule, Paint, PathBuilder, Pixmap, Transform};

use crate::assets::{charset, crc32, rle, Assets, FONTS, HEADER, ICON_SIZES, MAGIC, VERSION};
use crate::display::{ScreenSpec, SCALE, SCREEN};
use crate::fixtures::{picture_files, run_case, screen_at, screens, specimen_at, specimens};
use crate::wire;

pub fn micro_dir(root: &Path) -> PathBuf {
    root.join("packages/exponential-ui/micro")
}

fn font_file(weight: u16) -> &'static str {
    match weight {
        ..=449 => "Inter-Regular.ttf",
        450..=549 => "Inter-Medium.ttf",
        550..=649 => "Inter-SemiBold.ttf",
        _ => "Inter-Bold.ttf",
    }
}

struct Outline {
    pb: PathBuilder,
    scale: f32,
    dx: f32,
    top: f32,
}

impl ttf_parser::OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        self.pb.move_to(x * self.scale - self.dx, self.top - y * self.scale);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.pb.line_to(x * self.scale - self.dx, self.top - y * self.scale);
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.pb.quad_to(x1 * self.scale - self.dx, self.top - y1 * self.scale, x * self.scale - self.dx, self.top - y * self.scale);
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.pb.cubic_to(x1 * self.scale - self.dx, self.top - y1 * self.scale, x2 * self.scale - self.dx, self.top - y2 * self.scale, x * self.scale - self.dx, self.top - y * self.scale);
    }
    fn close(&mut self) {
        self.pb.close();
    }
}

fn alpha_of(p: &Pixmap) -> Vec<u8> {
    p.data().chunks(4).map(|px| px[3]).collect()
}

/// One baked glyph: metrics and its alpha8 mask.
struct Baked {
    codepoint: u32,
    advance: u8,
    left: i8,
    top: i8,
    w: u8,
    h: u8,
    alpha: Vec<u8>,
}

fn bake_font(face: &ttf_parser::Face, size_px: f32) -> (u8, u8, Vec<Baked>) {
    let scale = size_px / face.units_per_em() as f32;
    let ascent = (face.ascender() as f32 * scale).round() as u8;
    let descent = (-(face.descender() as f32) * scale).round() as u8;
    let mut out = Vec::new();
    for c in charset() {
        let Some(gid) = face.glyph_index(c) else { continue };
        let advance = (face.glyph_hor_advance(gid).unwrap_or(0) as f32 * scale).round() as u8;
        let Some(bb) = face.glyph_bounding_box(gid) else {
            out.push(Baked { codepoint: c as u32, advance, left: 0, top: 0, w: 0, h: 0, alpha: Vec::new() });
            continue;
        };
        let left = (bb.x_min as f32 * scale).floor();
        let right = (bb.x_max as f32 * scale).ceil();
        let top = (bb.y_max as f32 * scale).ceil();
        let bottom = (bb.y_min as f32 * scale).floor();
        let (w, h) = ((right - left) as u32, (top - bottom) as u32);
        let mut outline = Outline { pb: PathBuilder::new(), scale, dx: left, top };
        face.outline_glyph(gid, &mut outline);
        let mut alpha = vec![0u8; (w * h) as usize];
        if let (Some(path), Some(mut pm)) = (outline.pb.finish(), Pixmap::new(w.max(1), h.max(1))) {
            let mut paint = Paint::default();
            paint.set_color_rgba8(255, 255, 255, 255);
            paint.anti_alias = true;
            pm.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
            alpha = alpha_of(&pm);
        }
        out.push(Baked { codepoint: c as u32, advance, left: left as i8, top: top as i8, w: w as u8, h: h as u8, alpha });
    }
    (ascent, descent, out)
}

/// The icon registry: eUI icon name → lucide glyph name.
fn icon_names(root: &Path) -> Vec<(String, String)> {
    let registry: Value = serde_json::from_str(&fs::read_to_string(root.join("packages/icons/icons.json")).expect("icons.json")).expect("icons.json");
    let semantic = registry["semantic"].as_object().cloned().unwrap_or_default();
    eui_core::generated::catalog::ICON_NAMES
        .iter()
        .map(|name| (name.to_string(), semantic.get(*name).and_then(Value::as_str).unwrap_or(name).to_string()))
        .collect()
}

fn bake_icon(svg: &[u8], size: u8) -> Vec<u8> {
    let tree = resvg::usvg::Tree::from_data(svg, &resvg::usvg::Options::default()).expect("icon svg");
    let mut pm = Pixmap::new(size as u32, size as u32).expect("pixmap");
    let k = size as f32 / tree.size().width();
    resvg::render(&tree, Transform::from_scale(k, k), &mut pm.as_mut());
    alpha_of(&pm)
}

/// The theme palette: per mode, token → (RGB565, alpha).
fn palette() -> Value {
    let theme = eui_core::themes::builtin_theme("exponential").expect("theme");
    let mut out = Map::new();
    for (mode, m) in [("dark", eui_core::theme::Mode::Dark), ("light", eui_core::theme::Mode::Light)] {
        let mut colors = Map::new();
        for (name, hex) in &theme.modes.get(m).color {
            if let Some(c) = crate::display::parse_color(hex) {
                colors.insert(name.clone(), json!(c));
            }
        }
        out.insert(mode.into(), Value::Object(colors));
    }
    Value::Object(out)
}

pub struct Pack {
    pub bin: Vec<u8>,
    pub manifest: Value,
    pub header: String,
}

/// Bake the pack from the Inter TTFs and the lucide SVGs.
pub fn bake(root: &Path) -> Pack {
    let fonts_dir = root.join("apps/desktop/assets/fonts");
    let icons_dir = root.join("apps/desktop/assets/icons");
    let mut data: Vec<u8> = Vec::new(); // bitmaps, appended after the tables
    let mut fonts: Vec<(u8, u16, u8, u8, Vec<Baked>)> = Vec::new();
    for (size, weight) in FONTS {
        let bytes = fs::read(fonts_dir.join(font_file(*weight))).expect("font");
        let face = ttf_parser::Face::parse(&bytes, 0).expect("ttf");
        let px = (*size as f32 * SCALE) as u8;
        let (ascent, descent, glyphs) = bake_font(&face, px as f32);
        fonts.push((px, *weight, ascent, descent, glyphs));
    }
    let mut glyph_names: Vec<String> = fs::read_dir(&icons_dir)
        .expect("icons dir")
        .filter_map(|e| e.ok())
        .filter_map(|e| e.file_name().to_str().and_then(|n| n.strip_suffix(".svg")).map(str::to_string))
        .collect();
    // The ARC knows an icon by its number: the committed pack's icons keep
    // theirs, new ones follow (#ARC-3 amendments 22).
    let committed: Vec<String> = fs::read_to_string(micro_dir(root).join("assets.json"))
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| serde_json::from_value(v["icons"].clone()).ok())
        .expect("packages/exponential-ui/micro/assets.json: the icon order comes from the committed pack");
    if let Some(gone) = committed.iter().find(|n| !glyph_names.contains(n)) {
        panic!("icon {gone} is in the pack but has no svg: an ARC may still be sent its number, keep the file");
    }
    glyph_names.retain(|n| !committed.contains(n));
    glyph_names.sort();
    let glyph_names = [committed, glyph_names].concat();
    let icons: Vec<Vec<Vec<u8>>> = glyph_names
        .iter()
        .map(|n| {
            let svg = fs::read(icons_dir.join(format!("{n}.svg"))).expect("svg");
            ICON_SIZES.iter().map(|s| bake_icon(&svg, *s)).collect()
        })
        .collect();

    // Layout: header, sizes (padded to 4), font records, glyph records,
    // icon index, bitmaps.
    let sizes_len = ICON_SIZES.len().div_ceil(4) * 4;
    let fonts_off = HEADER + sizes_len;
    let glyphs_off = fonts_off + fonts.len() * 16;
    let glyph_total: usize = fonts.iter().map(|f| f.4.len()).sum();
    let icons_off = glyphs_off + glyph_total * 16;
    let bitmaps_off = icons_off + icons.len() * ICON_SIZES.len() * 4;

    let mut bin = vec![0u8; bitmaps_off];
    bin[..4].copy_from_slice(MAGIC);
    bin[4..6].copy_from_slice(&VERSION.to_le_bytes());
    bin[6..8].copy_from_slice(&(fonts.len() as u16).to_le_bytes());
    bin[8..10].copy_from_slice(&(icons.len() as u16).to_le_bytes());
    bin[10] = ICON_SIZES.len() as u8;
    bin[16..20].copy_from_slice(&(fonts_off as u32).to_le_bytes());
    bin[20..24].copy_from_slice(&(icons_off as u32).to_le_bytes());
    bin[HEADER..HEADER + ICON_SIZES.len()].copy_from_slice(ICON_SIZES);
    let put_bitmap = |alpha: &[u8], data: &mut Vec<u8>| -> u32 {
        let off = (bitmaps_off + data.len()) as u32;
        data.extend(rle(alpha));
        off
    };
    let mut g_at = glyphs_off;
    for (i, (px, weight, ascent, descent, glyphs)) in fonts.iter().enumerate() {
        let at = fonts_off + i * 16;
        bin[at] = *px;
        bin[at + 1] = *ascent;
        bin[at + 2] = *descent;
        bin[at + 4..at + 6].copy_from_slice(&weight.to_le_bytes());
        bin[at + 6..at + 8].copy_from_slice(&(glyphs.len() as u16).to_le_bytes());
        bin[at + 8..at + 12].copy_from_slice(&(g_at as u32).to_le_bytes());
        for g in glyphs {
            let off = if g.w > 0 && g.h > 0 { put_bitmap(&g.alpha, &mut data) } else { 0 };
            bin[g_at..g_at + 4].copy_from_slice(&g.codepoint.to_le_bytes());
            bin[g_at + 4] = g.advance;
            bin[g_at + 5] = g.left as u8;
            bin[g_at + 6] = g.top as u8;
            bin[g_at + 7] = g.w;
            bin[g_at + 8] = g.h;
            bin[g_at + 12..g_at + 16].copy_from_slice(&off.to_le_bytes());
            g_at += 16;
        }
    }
    for (i, sizes) in icons.iter().enumerate() {
        for (s, alpha) in sizes.iter().enumerate() {
            let off = put_bitmap(alpha, &mut data);
            let at = icons_off + (i * ICON_SIZES.len() + s) * 4;
            bin[at..at + 4].copy_from_slice(&off.to_le_bytes());
        }
    }
    bin.extend(data);
    let id = crc32(&bin[HEADER..]);
    bin[12..16].copy_from_slice(&id.to_le_bytes());

    let index: std::collections::HashMap<&str, usize> = glyph_names.iter().enumerate().map(|(i, n)| (n.as_str(), i)).collect();
    let mut names = Map::new();
    for (name, lucide) in icon_names(root) {
        if let Some(i) = index.get(lucide.as_str()) {
            names.insert(name, json!(i));
        }
    }
    let manifest = json!({
        "$comment": "AUTO-GENERATED by `eui-micro assets` (apps/desktop/crates/eui-micro, #CHRM-4) — do not edit. The asset pack's table of contents: assets.bin is what the firmware embeds (docs/micro-display.md § Asset pack). fonts = the baked faces by id (logical size, device px, weight, ascent/descent px; Inter, OFL); iconSizes = device px; icons = the glyph per icon id (lucide names, ISC; append-only); names = every eUI icon name → its icon id (the phone resolves names, the wire carries ids); palette = the exponential theme's colour tokens per mode as wire colours (RGB565, bits 16..24 = 255 − alpha).",
        "assetId": format!("0x{id:08x}"),
        "bytes": bin.len(),
        "fonts": fonts.iter().enumerate().map(|(i, f)| json!({"id": i, "size": f.0 as f32 / SCALE, "px": f.0, "weight": f.1, "ascent": f.2, "descent": f.3, "glyphs": f.4.len()})).collect::<Vec<_>>(),
        "charset": charset().into_iter().collect::<String>(),
        "iconSizes": ICON_SIZES,
        "icons": glyph_names,
        "names": names,
        "palette": palette(),
    });
    let header = c_header(id, &manifest);
    Pack { bin, manifest, header }
}

fn c_ident(name: &str) -> String {
    name.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_uppercase() } else { '_' }).collect()
}

fn c_header(id: u32, manifest: &Value) -> String {
    let mut s = String::new();
    s.push_str("/* AUTO-GENERATED by `eui-micro assets` (apps/desktop/crates/eui-micro, #CHRM-4) — do not edit.\n");
    s.push_str(" * The genUI micro display wire and asset pack: packages/exponential-ui/docs/micro-display.md. */\n");
    s.push_str("#pragma once\n#include <stdint.h>\n\n");
    s.push_str(&format!("#define EUI_MICRO_WIRE_VERSION {}\n", wire::VERSION));
    s.push_str(&format!("#define EUI_MICRO_MAX_MESSAGE {}\n", wire::MAX_MESSAGE));
    s.push_str(&format!("#define EUI_MICRO_SCREEN {SCREEN}\n"));
    s.push_str(&format!("#define EUI_MICRO_FLAG_KEY {}\n", wire::FLAG_KEY));
    s.push_str(&format!("#define EUI_MICRO_FLAG_INPUT {}\n", wire::FLAG_INPUT));
    s.push_str(&format!("#define EUI_MICRO_ELEMENT_PRIMARY {}\n", wire::ELEMENT_PRIMARY));
    s.push_str(&format!("#define EUI_MICRO_ELEMENT_REPEAT {}\n", wire::ELEMENT_REPEAT));
    s.push_str(&format!("#define EUI_MICRO_MAX_ELEMENTS {}\n", wire::MAX_ELEMENTS));
    s.push_str(&format!("#define EUI_MICRO_ASSET_ID 0x{id:08x}u\n"));
    s.push_str(&format!("/* What every frame names (#ARC-3 amendments 22): a newer pack paints it the same. */\n#define EUI_MICRO_WIRE_ASSET_ID 0x{:08x}u\n", crate::assets::WIRE_ID));
    s.push_str(&format!("#define EUI_MICRO_ICONS {}\n", manifest["icons"].as_array().map_or(0, Vec::len)));
    s.push_str(&format!("#define EUI_MICRO_ASSET_VERSION {VERSION}\n\n"));
    s.push_str("enum eui_micro_op {\n    EUI_OP_FILL = 1,   /* [1, x, y, w, h, r, color] */\n    EUI_OP_STROKE = 2, /* [2, x, y, w, h, r, width, color] */\n    EUI_OP_ARC = 3,    /* [3, cx, cy, r, width, start, sweep, color] (tenths of a degree, clockwise from 12) */\n    EUI_OP_TEXT = 4,   /* [4, x, baseline, font, color, text] */\n    EUI_OP_ICON = 5,   /* [5, x, y, icon, size, color] */\n    EUI_OP_CLIP = 6,   /* [6, x, y, w, h] | [6] */\n    EUI_OP_IMAGE = 7,  /* [7, x, y, w, h, r, pic] (pic = the first 4 bytes of the file's SHA-256, big endian) */\n};\n\n");
    s.push_str("/* A wire colour: RGB565 in bits 0-15, 255 - alpha in bits 16-23. */\n");
    s.push_str("#define EUI_COLOR_RGB565(c) ((uint16_t)((c) & 0xffffu))\n#define EUI_COLOR_ALPHA(c) ((uint8_t)(255u - (((c) >> 16) & 0xffu)))\n\n");
    s.push_str("/* Fonts by id: size px, weight. */\n");
    for f in manifest["fonts"].as_array().into_iter().flatten() {
        let size = f["size"].as_f64().unwrap_or(0.0);
        s.push_str(&format!("#define EUI_FONT_{}_{} {} /* {} px, ascent {}, descent {} */\n", size as u32, f["weight"], f["id"], f["px"], f["ascent"], f["descent"]));
    }
    s.push('\n');
    for (mode, colors) in manifest["palette"].as_object().into_iter().flatten() {
        s.push_str(&format!("/* The exponential theme, {mode} mode. */\n"));
        for (name, c) in colors.as_object().into_iter().flatten() {
            s.push_str(&format!("#define EUI_{}_{} 0x{:06x}u\n", c_ident(mode), c_ident(name), c.as_u64().unwrap_or(0)));
        }
        s.push('\n');
    }
    s
}

/// Write assets.bin, assets.json and eui_micro.h.
pub fn write_assets(root: &Path) -> Pack {
    let pack = bake(root);
    let dir = micro_dir(root);
    fs::create_dir_all(&dir).expect("micro dir");
    fs::write(dir.join("assets.bin"), &pack.bin).expect("assets.bin");
    fs::write(dir.join("assets.json"), serde_json::to_string_pretty(&pack.manifest).expect("json") + "\n").expect("assets.json");
    fs::write(dir.join("eui_micro.h"), &pack.header).expect("eui_micro.h");
    pack
}

/// The committed pack, leaked for a `MicroSurface`.
pub fn load(root: &Path) -> &'static Assets {
    let dir = micro_dir(root);
    let bin = fs::read(dir.join("assets.bin")).expect("assets.bin");
    let manifest = fs::read_to_string(dir.join("assets.json")).expect("assets.json");
    Box::leak(Box::new(Assets::parse(bin, &manifest).expect("asset pack")))
}

/// The golden of one keyframe: decode the messages, paint them.
pub fn golden(assets: &Assets, spec: ScreenSpec, messages: &[Vec<u8>], pictures: Vec<(u32, image::RgbImage)>) -> image::RgbaImage {
    let mut screen = crate::raster::Screen::new(spec);
    for (pic, picture) in pictures {
        screen.set_picture(pic, picture);
    }
    for m in messages {
        screen.apply(assets, &wire::decode(m).expect("decodes"));
    }
    screen.golden()
}

/// The goldens and fixtures/micro-keyframes.json (each specimen's keyframe
/// messages, what a firmware golden test vendors), per screen.
pub fn write_goldens(root: &Path, assets: &'static Assets) {
    for (spec, suffix) in screens() {
        write_screen_goldens(root, assets, spec, suffix);
    }
}

/// The specimens' picture, drawn at the size a surface wants: a sun over two
/// hills, in few strong colours.
fn draw_picture(w: u32, h: u32) -> image::RgbImage {
    let mut p = Pixmap::new(w, h).expect("pixmap");
    let (fw, fh) = (w as f32, h as f32);
    p.fill(tiny_skia::Color::from_rgba8(24, 32, 72, 255));
    let mut fill = |path: Option<tiny_skia::Path>, (r, g, b): (u8, u8, u8)| {
        let mut paint = Paint::default();
        paint.set_color_rgba8(r, g, b, 255);
        paint.anti_alias = true;
        p.fill_path(&path.expect("path"), &paint, FillRule::Winding, Transform::identity(), None);
    };
    let hill = |x: f32, top: f32, half: f32| {
        let mut pb = PathBuilder::new();
        pb.move_to((x - half) * fw, fh);
        pb.line_to(x * fw, top * fh);
        pb.line_to((x + half) * fw, fh);
        pb.close();
        pb.finish()
    };
    fill(PathBuilder::from_circle(0.62 * fw, 0.36 * fh, 0.16 * fw.min(fh)), (255, 190, 60));
    fill(hill(0.34, 0.38, 0.48), (70, 150, 130));
    fill(hill(0.72, 0.56, 0.44), (40, 96, 104));
    image::RgbImage::from_fn(w, h, |x, y| {
        let c = p.pixel(x, y).expect("pixel");
        image::Rgb([c.red(), c.green(), c.blue()])
    })
}

/// Draws and packs a specimen's pictures into micro/pictures/; what the
/// keyframes file says about them.
fn write_pictures(root: &Path, assets: &'static Assets, spec: ScreenSpec, specimen: &Value) -> Value {
    let mut s = screen_at(assets, spec, &specimen["node"]);
    s.set_pictures(true);
    s.frame(0.0);
    let dir = micro_dir(root).join("pictures");
    fs::create_dir_all(&dir).expect("pictures dir");
    s.wanted().iter().map(|w| {
        let mut jpeg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 85).encode_image(&draw_picture(w.w as u32, w.h as u32)).expect("jpeg");
        let pic = u32::from_be_bytes(<sha2::Sha256 as sha2::Digest>::digest(&jpeg)[..4].try_into().expect("4 bytes"));
        let file = format!("micro/pictures/{pic:08x}.jpg");
        fs::write(root.join("packages/exponential-ui").join(&file), &jpeg).expect("picture");
        json!({"src": w.src, "w": w.w, "h": w.h, "pic": pic, "file": file})
    }).collect()
}

fn write_screen_goldens(root: &Path, assets: &'static Assets, spec: ScreenSpec, suffix: &str) {
    let dir = micro_dir(root).join(format!("goldens{suffix}"));
    fs::create_dir_all(&dir).expect("goldens dir");
    let mut keyframes = Map::new();
    let mut pictures = json!({ "pictures": {} });
    for specimen in specimens(root) {
        let id = specimen["id"].as_str().expect("id");
        if specimen["pictures"] == true {
            pictures["pictures"][id] = write_pictures(root, assets, spec, &specimen);
        }
        let mut s = specimen_at(assets, spec, &specimen, &pictures);
        let messages = s.frame(0.0);
        golden(assets, spec, &messages, picture_files(root, &specimen, &pictures)).save(dir.join(format!("{id}.png"))).expect("png");
        keyframes.insert(id.to_string(), json!(messages.iter().map(|m| crate::fixtures::hex(m)).collect::<Vec<_>>()));
    }
    let compare = if spec.is_round() { "compare inside the circle" } else { "compare every pixel" };
    let doc = json!({
        "$comment": format!("AUTO-GENERATED by `eui-micro goldens` (apps/desktop/crates/eui-micro, #CHRM-4) — do not edit. Each micro specimen's keyframe at tMs 0: the DISPLAY messages (hex CBOR, docs/micro-display.md) that paint packages/exponential-ui/micro/goldens{suffix}/<id>.png. A firmware golden test vendors this file with the goldens and assets.bin (assetId): decode, paint, {compare} (±8 per channel). `pictures` = per specimen with pictures the file behind each IMAGE op's `pic`, under packages/exponential-ui."),
        "assetId": format!("0x{:08x}", crate::assets::WIRE_ID),
        "keyframes": keyframes,
        "pictures": pictures["pictures"],
    });
    fs::write(root.join(format!("packages/exponential-ui/fixtures/micro-keyframes{suffix}.json")), serde_json::to_string_pretty(&doc).expect("json") + "\n").expect("micro-keyframes.json");
}

/// Rewrite the outputs of fixtures/micro-display.json, and of its file per
/// other screen, from their cases.
pub fn write_vectors(root: &Path, assets: &'static Assets) {
    for (spec, suffix) in screens() {
        write_screen_vectors(root, assets, spec, suffix);
    }
}

fn write_screen_vectors(root: &Path, assets: &'static Assets, spec: ScreenSpec, suffix: &str) {
    let path = root.join(format!("packages/exponential-ui/fixtures/micro-display{suffix}.json"));
    let mut doc: Value = serde_json::from_str(&fs::read_to_string(&path).expect("micro-display.json")).expect("json");
    doc["assetId"] = json!(format!("0x{:08x}", crate::assets::WIRE_ID));
    let cases = doc["cases"].as_array().cloned().unwrap_or_default();
    let mut next = Vec::new();
    for mut case in cases {
        let steps = run_case(root, assets, spec, &case);
        case["steps"] = Value::Array(steps);
        next.push(case);
    }
    doc["cases"] = Value::Array(next);
    fs::write(&path, serde_json::to_string_pretty(&doc).expect("json") + "\n").expect("write");
}

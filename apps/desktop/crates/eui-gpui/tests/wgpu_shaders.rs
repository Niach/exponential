//! #EXP-2555: the vendored `gpui-pre-wgpu` renderer's WGSL, each variant as
//! the renderer concatenates it (`wgpu_renderer.rs`), parses and validates.
//! The crate's own unit tests check the same but read zed's assets and do
//! not build in this workspace; a shader error otherwise shows only as a
//! window that fails to draw.

#![cfg(any(target_os = "linux", target_os = "freebsd"))]

const SHADERS: &str = include_str!("../../../vendor/gpui-pre-wgpu/src/shaders.wgsl");
const STORAGE: &str = include_str!("../../../vendor/gpui-pre-wgpu/src/shaders_storage.wgsl");
const WEBGL: &str = include_str!("../../../vendor/gpui-pre-wgpu/src/shaders_webgl.wgsl");
const SUBPIXEL: &str = include_str!("../../../vendor/gpui-pre-wgpu/src/shaders_subpixel.wgsl");

fn validate(source: &str, capabilities: naga::valid::Capabilities) {
    let module = match naga::front::wgsl::parse_str(source) {
        Ok(module) => module,
        Err(error) => panic!("{}", error.emit_to_string(source)),
    };
    if let Err(error) = naga::valid::Validator::new(naga::valid::ValidationFlags::all(), capabilities).validate(&module) {
        panic!("{}", error.emit_to_string(source));
    }
}

#[test]
fn the_storage_buffer_variant_validates() {
    validate(&format!("{SHADERS}{STORAGE}"), naga::valid::Capabilities::empty());
}

#[test]
fn the_webgl_variant_validates_without_storage_buffers() {
    let source = format!("{SHADERS}{WEBGL}");
    assert!(!source.contains("var<storage"));
    validate(&source, naga::valid::Capabilities::empty());
}

#[test]
fn the_subpixel_variant_validates() {
    validate(
        &format!("enable dual_source_blending;\n{SHADERS}{STORAGE}{SUBPIXEL}"),
        naga::valid::Capabilities::DUAL_SOURCE_BLENDING,
    );
}

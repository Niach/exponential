//! #ERR-62: the texture the vendored `gpui-pre-wgpu` keeps a window's last
//! frame in. wgpu's `create_texture` never fails: when the driver has no
//! memory it returns an invalid texture, and every submit that uses it is an
//! error. The renderer kept that texture and the window never drew again.
//! Runs on wgpu's `noop` backend (no GPU).

#![cfg(any(target_os = "linux", target_os = "freebsd"))]

use gpui_wgpu::{KeptTexture, wgpu};
use std::sync::{Arc, Mutex};

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Bgra8Unorm;

fn size(width: u32, height: u32) -> wgpu::Extent3d {
    wgpu::Extent3d { width, height, depth_or_array_layers: 1 }
}

/// A device that makes no texture wider than `max`, and what reaches its
/// uncaptured-error handler (the renderer's "GPU error during frame").
fn device(max: u32) -> (wgpu::Device, wgpu::Queue, Arc<Mutex<Vec<String>>>) {
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
    desc.backends = wgpu::Backends::NOOP;
    desc.backend_options.noop.enable = true;
    let instance = wgpu::Instance::new(desc);
    let adapter = gpui::block_on(instance.enumerate_adapters(wgpu::Backends::NOOP)).remove(0);
    let (device, queue) = gpui::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_limits: wgpu::Limits { max_texture_dimension_2d: max, ..wgpu::Limits::downlevel_defaults() },
        ..Default::default()
    }))
    .expect("a noop device");
    let errors = Arc::new(Mutex::new(vec![]));
    device.on_uncaptured_error(Arc::new({
        let errors = errors.clone();
        move |error: wgpu::Error| errors.lock().unwrap().push(error.to_string())
    }));
    (device, queue, errors)
}

fn clear(device: &wgpu::Device, queue: &wgpu::Queue, texture: &wgpu::Texture) {
    let view = texture.create_view(&Default::default());
    let mut encoder = device.create_command_encoder(&Default::default());
    drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: &view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations::default(),
        })],
        ..Default::default()
    }));
    queue.submit([encoder.finish()]);
}

/// What the renderer did before: the failed texture looks like a good one
/// (its size and format match), and using it is an error every time.
#[test]
fn a_failed_texture_looks_usable_and_is_not() {
    let (device, queue, errors) = device(1024);
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("kept_frame"),
        size: size(2048, 64),
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    assert_eq!((texture.size(), texture.format()), (size(2048, 64), FORMAT));
    for _ in 0..3 {
        errors.lock().unwrap().clear();
        clear(&device, &queue, &texture);
        let errors = errors.lock().unwrap();
        assert!(errors.iter().any(|e| e.contains("'kept_frame' label is invalid")), "{errors:?}");
    }
}

#[test]
fn a_failed_texture_is_never_kept() {
    let (small, _, small_errors) = device(1024);
    let (large, queue, large_errors) = device(4096);
    let mut kept = KeptTexture::default();

    // No texture, and no error left for the frame to trip over.
    for _ in 0..3 {
        assert!(kept.ensure(&small, size(2048, 64), FORMAT).is_none());
    }
    assert_eq!(*small_errors.lock().unwrap(), Vec::<String>::new());

    // The driver can make it again: a new texture, then the same one.
    let (texture, previous) = kept.ensure(&large, size(2048, 64), FORMAT).expect("made");
    assert!(!previous);
    clear(&large, &queue, texture);
    assert!(kept.ensure(&large, size(2048, 64), FORMAT).expect("kept").1);
    assert_eq!(*large_errors.lock().unwrap(), Vec::<String>::new());

    // A resize that fails doesn't leave the old size's texture behind.
    assert!(kept.ensure(&small, size(2048, 128), FORMAT).is_none());
    assert!(!kept.ensure(&large, size(2048, 64), FORMAT).expect("made").1);
}

/// The renderer's recovery after repeated errors drops it.
#[test]
fn a_cleared_texture_is_made_anew() {
    let (device, _, _) = device(1024);
    let mut kept = KeptTexture::default();
    assert!(!kept.ensure(&device, size(64, 64), FORMAT).expect("made").1);
    kept.clear();
    assert!(!kept.ensure(&device, size(64, 64), FORMAT).expect("made").1);
}

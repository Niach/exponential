mod cosmic_text_system;
// Exponential patch (#EXP-2629): partial redraw.
mod damage;
mod wgpu_atlas;
mod wgpu_context;
mod wgpu_renderer;

pub use cosmic_text_system::*;
pub use wgpu;
pub use wgpu_atlas::*;
pub use wgpu_context::*;
#[cfg(all(
    not(target_family = "wasm"),
    any(test, feature = "bench-support", feature = "test-support")
))]
pub use wgpu_renderer::WgpuHeadlessRenderer;
// Exponential patch (#EXP-2629).
pub use damage::{KeptTexture, damage_rects_for_tests, last_path_canvas_fraction, path_canvas_for_tests, set_path_canvas_whole, last_redrawn_fraction, partial_redraw_enabled, set_partial_redraw};
pub use wgpu_renderer::{GpuContext, WgpuRenderer, WgpuSurfaceConfig};
#[cfg(not(target_family = "wasm"))]
pub use wgpu_renderer::set_surface_acquire_timeout; // Exponential patch (DESKTOP-2)

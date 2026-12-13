# Vendored wgpu-core (Exponential patch, DESKTOP-2 / #EXP-2731)

Source: the `wgpu-core` crate 30.0.1 as published on crates.io
(https://github.com/gfx-rs/wgpu, `wgpu-core/`), by the wgpu developers,
licensed MIT OR Apache-2.0 (`LICENSE.MIT`, `LICENSE.APACHE`).

Consumed through `[patch.crates-io]` in `apps/desktop/Cargo.toml`; `wgpu`,
`wgpu-hal` and `wgpu-types` stay crates.io dependencies at the same
version. On a wgpu bump, re-vendor the published crate at the new version
and re-apply the change below, or drop the patch once upstream lets a
caller choose the acquire timeout.

## Changes (Apache-2.0 section 4(b))

Marked `Exponential patch (DESKTOP-2)` in the source.

- **`src/present.rs`:** `set_frame_timeout` / `frame_timeout`: the
  timeout `Surface::get_current_texture` hands `acquire_texture`, a
  process-wide atomic (default `FRAME_TIMEOUT_MS`, 1 s, as upstream).
  Vulkan's acquire waits that long for the fence of the image's previous
  use and as long again in `vkAcquireNextImageKHR`, on the caller's
  thread. gpui draws on the main thread, and an X11 window on the X
  server's fake 1 Hz vblank (display asleep, a window on no CRTC) blocked
  it 2.0 s per frame: GlitchTip DESKTOP-2, Linux Mint (Xorg + Cinnamon,
  RTX 4090), every hang 2000-2018 ms in `hrtimer_nanosleep` under
  wgpu-hal's `acquire_texture`. gpui's X11 windows (vendor/gpui-pre-linux)
  set it short and skip the frame on `Timeout`; reachable as
  `wgpu::wgc::present::set_frame_timeout`.
- **Test:** `frame_timeout_tests` (`src/present.rs`).

## Packaging

`Cargo.toml` stays the crates.io-normalised manifest. Dropped from the
published crate: `Cargo.lock`, `Cargo.toml.orig`, `.cargo_vcs_info.json`,
`.cargo-ok`.

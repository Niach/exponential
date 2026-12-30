# Vendored gpui-pre-wgpu (Exponential patches, #EDE-65, #VAPP-166, #EDE-155, #EDE-237, #EXP-2211, #PERF-17, #EXP-2629, #EXP-2555, #ERR-62)

Source: the `gpui-pre-wgpu` crate 0.3.11 as published on crates.io, a
snapshot of the `gpui_wgpu` crate (`crates/gpui_wgpu`) of
https://github.com/zed-industries/zed at rev
`f816e1f9263e3a8ef63c4baaa02e1441ce1c6038`, by Zed Industries and the Zed
contributors, licensed Apache-2.0 (`LICENSE-APACHE`).

Consumed through `[patch.crates-io]` in `apps/desktop/Cargo.toml`; every
other `gpui-pre-*` crate stays a crates.io dependency at the same version.
On a gpui-pre bump, re-vendor the published crate at the new version and
re-apply the change below, or drop the patch once upstream carries it.

## Changes (Apache-2.0 section 4(b))

All in `src/cosmic_text_system.rs` (the Linux/FreeBSD text system), each
marked `Exponential patch (#EDE-65)`, `(#VAPP-166)` or `(#EDE-155)`:

- Shaping prefers the colour emoji face for a grapheme cluster with emoji
  presentation (an `Emoji_Presentation` base or U+FE0F, never U+FE0E):
  `compute_run_spans` takes the face (`CosmicTextSystemState::emoji_face`,
  the first known emoji face in the database, looked up once and refreshed
  when fonts are added) as an extra slot ahead of the primary face and the
  user fallback chain, and `layout_line_no_separators` builds its span even
  when the run has no fallback chain. Upstream, cosmic-text's per-character
  fallback took any monochrome face covering the codepoint first (Noto Sans
  Symbols2's 👍 🏳 👁, DejaVu Sans's ✔ ❤).

- #VAPP-166, marked `Exponential patch (#VAPP-166)`: a variable face lays
  out and paints at the weight asked for. `font_id` turns the best match
  into its instance at the CSS weight (clamped to the `wght` axis; the
  axis default stays the loaded face): `variable_instance` loads it through
  cosmic-text's `get_font(id, weight)` (the shaper at that location) under
  its own `FontId`, with the normalized `wght` coordinates the metrics,
  advances and the swash rasteriser use; `font_match_properties` and
  `font_weight_and_style` report the instance's weight, and a fallback face
  resolved during layout is taken at the weight the run shaped with.
  Upstream, every request got the face's default instance (Google Fonts'
  `Nunito[wght]` painted everything at wght 200).
  `apps/desktop/crates/eui-gpui/tests/variable_fonts.rs` covers it.

- #EDE-155, marked `Exponential patch (#EDE-155)`: `add_fonts` removes the
  system faces of every family the added fonts name, so an app's embedded
  faces are the only faces of their family. Upstream both stayed in the
  database and a system copy (Debian's `fonts-inter` beside the embedded
  Inter, another build of it) drew the text instead.
  `apps/desktop/crates/eui-gpui/tests/app_fonts.rs` covers it.

The earlier fix to `load_family` (it removed a known colour emoji face
lacking an `m` glyph from the font database) is upstream since zed #65269:
the loop now skips such a face without removing it, so it is not patched
here.

## Packaging

`Cargo.toml` stays the crates.io-normalised manifest, plus
`unicode-properties` (emoji tables, already in `apps/desktop/Cargo.lock`)
and minus the `[[bench]]` target. Dropped from the published crate:
`benches/`, `Cargo.lock`, `Cargo.toml.orig`. The
unit tests in `src/cosmic_text_system.rs` read zed's own assets and do not
build here; `apps/desktop/crates/eui-gpui/tests/text_clusters.rs` covers
the change against the system's fonts. No other source is modified.

## #EDE-237: one set of render pipelines per device

In `src/wgpu_renderer.rs` and `src/wgpu_context.rs`, marked `Exponential
patch (#EDE-237)`: every window's renderer used to compile its own render
pipelines and bind group layouts, and again once the window learned its
alpha mode (`update_transparency`). eDE's holder shows every page as a
window of its own, and on a software Vulkan driver (lavapipe, a VM's
llvmpipe) each set cost ~18 MB. `PipelineCache` (an `Arc` on the
`WgpuContext`, so it lives and dies with the device and a recovered device
starts afresh) hands out one `Arc` set per key, the key being everything
`create_pipelines` reads (surface format, alpha mode, path sample count,
dual-source blending, the WebGL instance path); the layouts are shared per
instance path, so every window's bind groups match the shared pipelines.
Measured in a private headless eDE: ten page windows of one holder.

## #EXP-2211: lavapipe before Mesa 24 yields to the other adapters

In `src/wgpu_context.rs`, marked `Exponential patch (#EXP-2211)`: lavapipe
(Mesa's software Vulkan, driver `llvmpipe`) from a Mesa before 24.0 presents
only black to an X11 window with a 32-bit ARGB visual, which gpui's X11
windows always take when the server offers one, and no Vulkan call reports an
error. Ubuntu 22.04's Mesa 23.2.1 under Xvfb (the AppImage catalog's test) hit
it; Mesa 24.0.5 does not, and neither does a 24-bit visual (Xvfb
`-extension Composite`). `select_adapter_and_device` moves such an adapter
behind the others (llvmpipe over GL paints the same windows) with a warning
naming it; it stays the last resort. `is_black_presenting_lavapipe` and
`mesa_version` are public for `apps/desktop/crates/eui-gpui/tests/software_adapters.rs`.

## #PERF-17: a faster cold start (no EGL, fonts in the background)

Marked `Exponential patch (#PERF-17)`. Measured on mint (X11, RTX 4090 +
Intel iGPU + lavapipe): exec → first render of a real window went from
~250-430 ms to ~190-330 ms, the window's threads from 113 to 48 and its
RSS by ~25 MB (Mesa's GL driver and its llvmpipe threads are never loaded).

- **`src/wgpu_renderer.rs`, `src/wgpu_context.rs`: Vulkan first.** The first
  window used to create its instance with Vulkan + GL; initialising EGL alone
  cost 100-150 ms. It now selects its adapter on a Vulkan-only instance
  (`WgpuContext::new_vulkan_first`, `instance_with_backends`), trying only the
  adapters that rank ahead of every adapter OpenGL can expose
  (`outranks_opengl`: a GL adapter reports device 0 and Integrated, Other or
  Cpu, so its best `sort_adapters` rank is `(1, 1, 1, 1)`), in the order the
  Vulkan + GL pass would try them. When none works (lavapipe, a VM's virtual
  GPU, no Vulkan driver) it falls back to upstream's Vulkan + GL pass, so the
  adapter picked never changes and #EXP-2211's lavapipe ordering stays as it
  was (that pass alone warns about it). `sort_adapters`' key is
  `adapter_rank`. Device-loss recovery is unchanged.
  `apps/desktop/crates/eui-gpui/tests/software_adapters.rs` covers the cut.
- **`src/cosmic_text_system.rs`: system fonts in the background.**
  `CosmicTextSystem::new` loads `FontSystem::new()` (fontdb parsing every
  system font, 20-120 ms) on a `system-fonts` thread; `state()`, the one way
  to the state, joins it on the first access that reads the database, so
  every caller sees the same complete database as before. `add_fonts`
  (always `Ok`) only queues while the load runs and the join adds the queued
  fonts in order, so #EDE-155's shadowing still sees the system faces;
  `set_missing_glyph_sink` never waits. `new_without_system_fonts` is
  unchanged.


## #EXP-2629: a frame redraws only what changed

Marked `Exponential patch (#EXP-2629)`. Upstream rendered the whole window
on every frame. On mint's iGPU, the IDE's 1600×1000 window cost ~8–12 ms
of GPU per frame, mostly the full-window fill of its quads at the GPU's low
idle clock, also for a frame that only turned a spinner. So a window that
animated anything kept the GPU and the Wayland frame loop busy, and every
input's frame waited behind it (#EXP-2619).

- **`src/damage.rs` (new):** `SceneSignature` hashes every primitive's bytes
  (all but its draw order; a path's vertices) with the device-pixel region
  it can paint (a shadow's blur tail, a transformed sprite's box, clipped to
  its content mask, plus 1 px of antialiasing). `damage` diffs two
  signatures into at most `Damage::MAX_RECTS` rectangles of the changed
  primitives, or the whole target past half of it. `KeptFrame` keeps a
  target's last signature. The whole target is redrawn on a new target, after
  `WgpuAtlas::epoch` moved (a removed tile id can come back holding other
  pixels), with a surface in the scene, or with `EXP_FULL_REDRAW=1` /
  `set_partial_redraw(false)`. `last_redrawn_fraction` reports the last frame's
  redrawn share for tests. The clear pipeline writes the blend constant over a
  scissor rectangle, which is `LoadOp::Clear` for that rectangle only.
- **`src/wgpu_renderer.rs`:** `WgpuRenderer::draw` renders into a kept
  texture of the surface's size and format (`kept_texture`), only inside the
  damage, then copies it to the acquired surface texture. The surface is
  configured with `COPY_DST` when it supports it; a surface that doesn't
  is drawn whole, as upstream. `render_frame_damaged` / `record_frame` load
  the target instead of clearing it, clear each rectangle, and run every
  batch's draw once per rectangle, scissored (`scissored`). The headless
  renderer keeps its render target the same way, so headless tests run the
  same path. Resize, transparency, recovery and the GPU-error reset forget
  the kept frame.
- **`src/wgpu_atlas.rs`:** `WgpuAtlas` counts removals and clears (`epoch`).

**Partial at every load (#EXP-2555, 2026-12-10).** #EXP-2629 once redrew
whole frames while the CPUs were busy (`LoadSwitch`, `/proc/stat`), so the
iGPU stayed clocked. On the GPU rig with a compositor built from the same
master (`apps/desktop/scripts/perf/lag-gpu.sh`), those whole frames cost
~13 ms of GPU each, and an input arriving during an animation waited for the
previous whole frame's fence before its own frame could start. Without them
(8 interleaved rounds against master 483a50fc run twice), stressed click p50
went 41-42 → 33 ms and the wheel 18 → 14 ms (p95 33-34 → 25), with hover, key
and every idle row level or better. The switch and the input-kind plumbing
(`FrameInput`, `note_input`) are gone.

The damage's rectangles never overlap: every batch draws once per rectangle,
so an overlap would blend translucent primitives twice
(`apps/desktop/crates/eui-gpui/tests/partial_redraw.rs`).
`EXP_REDRAW_CHECK=1` is a diagnostic for drivers the tests never saw. It also
draws every window frame whole, reads both back, logs any frame whose kept
pixels differ (stderr), and names the adapter and whether partial redraw runs.
It is slow and meant for a person checking a machine.

Draw orders are compared apart. They shift as a whole when something painted
earlier changes (one list row more), which moves nothing relative, so a
kept primitive counts as changed only when it now draws after one it
overlaps that it used to draw before. A pixel outside the damage is
therefore covered by the same primitives, drawn in the same relative order,
as in the previous frame, and it keeps its colour. Hashing the order itself
made a wheel tick over the sidebar a whole-window frame: every primitive
painted after the list moved up an order. The frame equals a
full redraw: `apps/desktop/crates/ui/src/lag_bench.rs`
`animation_frames_redraw_only_the_animation` compares the kept frame with a
full redraw pixel for pixel, and asserts that a hover's frames redraw ≤ 3 %
of the window.

## #EXP-2555: the GPU skips what nobody sees

Marked `Exponential patch (#EXP-2555)`. On mint's iGPU a board switch's
frame took ~7 ms of GPU (the iGPU wakes from RC6 for it and runs at
700 MHz at most), most of it on pixels that never show.

- **Path canvases (`src/wgpu_renderer.rs`, `src/damage.rs`,
  `src/shaders*.wgsl`):** upstream rasterized every path batch (eUI's
  icons are paths) into a frame-sized intermediate, through a frame-sized
  4x MSAA texture, cleared and resolved whole for every batch on every
  frame, a hover's included (two batches: ~1.4 ms). A batch now
  rasterizes into a canvas covering its paths' bounds inside the redrawn
  rectangles (`path_canvas_rect`; a batch outside them is skipped), from a
  pool of up to three canvases (`PathCanvas`, sizes in 256 px steps).
  `PathRasterizationVertex` and `PathSprite` carry the canvas's place
  (`canvas`); the composite returns nothing outside it.
- **Shadow clip (`src/shaders.wgsl` `vs_shadow`):** a drop shadow's quad
  is cut to its content mask (plus a pixel). Fragments outside it returned
  nothing after the gaussian's four samples. The IDE's window shadow
  (`crates/ui/src/window_frame.rs`) now paints in four rim strips, each
  clipped, instead of under the whole window (~0.9 ms per board switch).

Together a board switch's frame takes ~5.2 ms of GPU instead of ~7.2
(fence-timed on the rig). The pixels are the same on Intel; on
NVIDIA a smaller canvas shades a handful of antialiased edge pixels of
the Assistant's disc (12-16 per frame) one level of 255 apart:
`apps/desktop/crates/ui/src/lag_bench.rs`
`path_canvases_draw_what_a_frame_sized_canvas_drew` and
`window_frame.rs` `the_rim_draws_what_the_whole_shadow_drew` compare them
on the test machine's adapter; `crates/eui-gpui/tests/path_canvas.rs` and
`wgpu_shaders.rs` check the canvas rectangles and validate the WGSL
without a GPU.

## DESKTOP-2 (#EXP-2731): a frame without an image is skipped, not waited for

Marked `Exponential patch (DESKTOP-2)` in `src/wgpu_renderer.rs` and
`src/gpui_wgpu.rs`.

- **`set_surface_acquire_timeout`:** sets how long every surface's
  `get_current_texture` waits (process-wide, the vendored wgpu-core's
  `present::set_frame_timeout`; wgpu's own is 1 s for the image's previous
  fence plus 1 s for the image, on the drawing thread). gpui-pre-linux's
  X11 window sets it short.
- **`WgpuRenderer::take_acquire_timed_out`:** `draw` records a `Timeout`
  (no image in time; nothing drawn, the kept frame untouched) apart from
  `Occluded`, so the window can present the scene again later
  (vendor/gpui-pre-linux/PATCHES.md, "A draw never waits for a surface
  image").

## ERR-62: a texture the driver could not make is not kept

Marked `Exponential patch (#ERR-62)` in `src/damage.rs`,
`src/wgpu_renderer.rs` and `src/gpui_wgpu.rs`.

- wgpu's `create_texture` and `create_buffer` never fail: out of memory they
  return an invalid object, and every submit that uses it is an error. The
  kept frame's texture (#EXP-2629) was reused by size and format alone, so
  one failed allocation left the window erroring on every frame ("Texture
  with 'kept_frame' label is invalid") until it was resized.
- **`create_checked`:** a creation inside error scopes, returning the error.
- **`KeptTexture`:** holds only a texture the driver really made. Without
  one, `draw` draws the whole frame straight to the surface and the next
  frame tries again; the reason is logged once.
- The recovery after repeated errors also drops the kept texture and its
  clear pipeline, and the frame after any GPU error is a whole one.
- The instance buffer's growth keeps the old buffer when the new one can't
  be made.
- **Test:** `apps/desktop/crates/eui-gpui/tests/kept_texture.rs` (wgpu's
  `noop` backend, no GPU).

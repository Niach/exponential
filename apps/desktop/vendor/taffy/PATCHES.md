# Vendored taffy (Exponential patch, #EXP-2490)

Source: the `taffy` crate 0.12.2 as published on crates.io
(https://github.com/DioxusLabs/taffy, MIT), the exact version gpui pins.
Consumed through `[patch.crates-io]` in `apps/desktop/Cargo.toml`, so gpui
and the genUI core (`eui-core`: gpui, Compose and SwiftUI painters) lay out
with the same patched copy. Drop the patch once gpui moves to taffy ≥ 0.15.

## Changes

Marked `Exponential patch (#EXP-2490)` in `src/compute/flexbox.rs`.

- **A flex item's intrinsic main-size contribution is no longer floored by
  the CONTAINER's padding + border.** `determine_container_main_size`
  (max-/min-content sizing) ended the measured contribution with
  `.max(main_content_box_inset)`, the container's own inset: an item smaller
  than its container's padding counted as that padding. The kitchen-sink
  `responsive` Card body (padding 24 + 24) counted its 46 px `resp_states`
  box as 48 on a touch screen (where `@media (hover: none)` gives it a
  `minHeight` and so this path), 680 px against web's 678. taffy 0.15 drops
  the floor the same way.

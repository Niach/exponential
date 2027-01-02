# Vendored image-webp (Exponential patch, #ARC-134)

Source: the `image-webp` crate 0.2.5 as published on crates.io, commit
`a82237884975794e69cdeee16226ab0c7be20c6c` of
https://github.com/image-rs/image-webp, MIT OR Apache-2.0 (`LICENSE-MIT`,
`LICENSE-APACHE`). Consumed through `[patch.crates-io]` in
`apps/desktop/Cargo.toml`, so that `image`, gpui and resvg all use it.

## Changes

- Upstream's open pull request
  https://github.com/image-rs/image-webp/pull/213 (head `d5bcb8a25121`) as it is, without its
  tests: more of the decoder's memory counts against `set_memory_limit`.
- `src/decoder.rs`, marked `Exponential patch (#ARC-134)`: a decoder nobody
  gives a limit has one of 64 MB (upstream: none). Neither `image` nor gpui
  nor resvg sets one. Ordinary pictures need about 1 MB of it: measured with
  a 5K screenshot and photos of 50 megapixels, lossless, made by cwebp 1.6.0.

A picture over the limit is an error like any other unreadable file.

## Packaging

`Cargo.toml` stays the crates.io-normalised manifest. Dropped from the
published crate: `Cargo.lock`, `Cargo.toml.orig`, `.cargo-ok`,
`.cargo_vcs_info.json`.

Drop this copy once a release carries #213, or #211 which replaces it, and
`image` or every caller sets a limit.

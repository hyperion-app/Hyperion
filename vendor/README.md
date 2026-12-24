# Modified libraries

Cargo uses these copies instead of the crates.io versions, see `[patch.crates-io]` in the root `Cargo.toml`. The rest of each library is unchanged. All changes were made in December 2026.

## femtovg 0.28.0 (MIT or Apache-2.0)

* `src/text.rs`: glyph coverage goes through a contrast curve, `coverage^(1/1.8)`. Light text on a dark window no longer looks thin and grey.
* `src/gradient_store.rs`: textures of gradients that were not used in the last frame are kept and reused, up to 32 of them.

## i-slint-backend-winit 1.19.1 (same licenses as Slint, see `LICENSES`)

* `frame_throttle.rs`: the timer that paces frames reads the refresh rate of the monitor again twice a second instead of only when it starts.

## i-slint-renderer-femtovg 1.19.1 (same licenses as Slint, see `LICENSES`)

* `itemrenderer.rs`, `lib.rs`: the path of every `Path` item is kept between frames and rebuilt only when its properties change.

## i-slint-renderer-software 1.19.1 (same licenses as Slint, see `LICENSES`)

* `fonts/vectorfont.rs`: glyph outlines are hinted, and coverage goes through the same contrast curve.

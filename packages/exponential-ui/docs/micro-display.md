# genUI micro: the display wire (v1)

#CHRM-4. A microcontroller screen cannot run eui-core, so the phone does. It
reduces and lays out a `core-micro` surface at the screen's size, turns the
placed nodes into a flat display list and sends that list as CBOR messages:
a keyframe first, then dirty-rectangle diffs. The device paints the messages
with baked bitmap fonts and icons. It never sees the catalog, the theme or a
layout.

- Reference: `apps/desktop/crates/eui-micro` (Rust). `MicroSurface::frame(t_ms)`
  returns the messages for a frame.
- Fixtures:
  - `fixtures/micro-specimens.json`: one surface per micro component, plus a demo.
  - `fixtures/micro-display.json`: wire vectors.
  - `fixtures/micro-keyframes.json`: each specimen's keyframe messages, the input of a firmware golden test.
  - `fixtures/micro-display-368x448.json`, `fixtures/micro-keyframes-368x448.json`: the same two for a rectangular 368 × 448 screen.
- Goldens: `micro/goldens/<specimen>.png` (466 × 466 round) and
  `micro/goldens-368x448/<specimen>.png`, rendered by the tiny-skia
  reference painter.
- Pictures: `micro/pictures/<pic>.jpg`, the files behind the IMAGE ops of those
  goldens; the keyframes files say which specimen has which.
- Firmware data: `micro/assets.bin` (fonts and icons), `micro/assets.json`
  (its table of contents and the palette) and `micro/eui_micro.h`.

Everything here is product-neutral. The ARC is the first device to use it.

## Screen

A screen has a size in device px and a shape, round or rectangular, with
RGB565 colour. Each edge is **128 to 1024 px**, and a round screen is square.
The default, and the first target, is **466 × 466 round**. The host sets any
other with `MicroSurface::set_screen(ScreenSpec::new(w, h, round)?)` (#ARC-43).

eui-core lays out at scale 2 on every screen, with the phone's density:
466 × 466 is 233 × 233 logical px, 368 × 448 is 184 × 224. All wire
coordinates are integer device px, origin top-left, y down.

The micro target lays every surface out inside a **safe area**: a block-level
root gets at least this much padding on each side.

| shape | padding per side |
|---|---|
| round | what makes the content box the square inscribed in the circle, rounded inwards to a device pixel: `ceil(w × (1 − 1/√2) / 2)` device px, so 69 (**34.5 logical px**) at 466 (#EXP-2764) |
| rectangular | **8 logical px** (16 device px; `display::RECT_INSET`) |

On both shapes a Stack or Box root centres its children unless it sets `align`
itself, and a root smaller than the screen (content height, an inline Icon,
Ring or Spinner) sits in the centre of the screen. A surface sent bare (no
padding, no alignment) therefore lands fully visible, centred, and every op of
every specimen lies on the visible screen (eui-micro's tests).

### The sender's size

No message has a size field. **A keyframe's patches tile exactly `w` × `h`
from (0, 0)**: they cover every pixel of it once and nothing outside it. A
receiver therefore reads the size the sender laid out for from the extent of
the keyframe's patches (the largest `x + w` and the largest `y + h`), over
**all** parts of the frame: a split keyframe's first part alone can be smaller.
Nothing is painted outside that extent, no hit rectangle leaves it, and the
diffs after a keyframe keep to it.

`set_screen` with another size or shape keeps the surface's data and state and
the running frame counter. The next frame is a keyframe, and every tap on a
frame from before it is stale. The same screen again changes nothing.

## Colours

A colour is one unsigned integer: **RGB565 in bits 0–15** and
**255 − alpha in bits 16–23**. An opaque colour is therefore a plain RGB565
value. To expand a channel to 8 bits, replicate its top bits (r8 = r5 << 3 | r5 >> 2).
Blending is source-over in sRGB.

## Messages

Each DISPLAY message is **one CBOR array of at most 4096 bytes**. The CBOR
subset is unsigned and negative ints, text strings and definite-length
arrays, every head in its shortest form.

```text
[1, flags, frame, part, parts, assets, patch, patch, …]
[1, flags, frame, part, parts, assets, patch, …, table]      with flag INPUT
patch = [x, y, w, h, background, op, op, …]
```

| field | meaning |
|---|---|
| `1` | wire version |
| `flags` | bit 0 `KEY`: a keyframe, whose patches tile the whole screen from (0, 0) (see The sender's size); bit 1 `INPUT`: the last element is the input table, not a patch (see Input) |
| `frame` | u16 frame counter (wraps); every part of one frame shares it |
| `part`, `parts` | this message's index within the frame, and the frame's message count |
| `assets` | always `0x78fb9321`, the first pack (see Asset pack) |

A **patch** is a rectangle that the painter repaints from scratch:

1. Fill the rectangle with `background`.
2. Replay its ops in order, each clipped to the rectangle ∩ the current clip.

A patch carries every op that touches it, so each message can be painted on
its own, as soon as it arrives.

### Ops

Every op is an array whose first element is its code. Sizes are device px;
angles are **tenths of a degree, clockwise from 12 o'clock**.

| code | op | fields | paints |
|---|---|---|---|
| 1 | FILL | `x, y, w, h, r, color` | an antialiased rounded rectangle; `r` is clamped to half the shorter edge |
| 2 | STROKE | `x, y, w, h, r, width, color` | a border inside that rounded rectangle: the outer shape minus the shape inset by `width`, with radius `max(r − width, 0)` (even-odd) |
| 3 | ARC | `cx, cy, r, width, start, sweep, color` | a stroke `width` wide, centred on radius `r`, from `start` over `sweep` (negative = counter-clockwise), with round caps; abs(`sweep`) ≥ 3600 is a full circle without caps |
| 4 | TEXT | `x, baseline, font, color, text` | one line of text. The pen starts at (`x`, `baseline`). Each glyph's mask is drawn at (`pen + left`, `baseline − top`) and the pen advances by `advance`. No kerning; a glyph missing from the font draws as `?` |
| 5 | ICON | `x, y, icon, size, color` | the icon's baked `size` px mask, tinted with `color` |
| 6 | CLIP | `x, y, w, h` or nothing | sets the clip to that rectangle ∩ the patch; `[6]` resets the clip to the patch |
| 7 | IMAGE | `x, y, w, h, r, pic` | a picture of exactly `w` × `h` px (each 1 to 466), unscaled, clipped to that rectangle rounded by `r` (clamped as in FILL; a circle has `r = w / 2`). `pic` = the first 4 bytes of its file's SHA-256 as a big-endian u32. Only for a device that said it paints pictures (see Pictures) |

To blend a mask (glyph or icon): source alpha = mask alpha × colour alpha / 255.
Unknown op codes are an error; drop the message.

### Frames, diffs and recovery

- **First frame, reconnect, reset:** the first frame after a reset is a keyframe.
- **Later frames:** only the dirty rectangles are sent. These are the bounds
  of every op that appeared, disappeared or changed paint order since the
  previous frame. Nearby rectangles are merged, and a frame has at most 8.
  A frame with no change sends nothing. A frame whose only change is the
  input table sends one message with no patches.
- **Splitting:** packing is greedy. A patch too big for one message is split
  in halves across its longer edge until each half fits. A typical keyframe
  is 0.2–0.6 KB, so splitting is rare.
- **Presenting:** paint each message into the framebuffer as it arrives, then
  present (flush to the panel) after part `parts − 1`.
- **Lost or mismatched messages:** the ARC must ask the phone for a keyframe
  when any of these happens:
  - a part is missing (the frame or part sequence jumps),
  - `assets` is neither the first pack's id nor its own pack's,
  - a message doesn't decode.

  The request is a LOCAL message (proposed: `{"t": "display.refresh"}`). The
  phone calls `MicroSurface::reset()` and sends a keyframe.
- **Animation:** a Spinner turns and a VoiceWave moves. The phone keeps
  sending frames while `MicroSurface::animates()` holds, at about 15 fps.
  Each of those frames is a small diff (the spinner vector shows about
  130 B per frame).

### Transport (ARC)

- Link frame kind `0x06 DISPLAY` on GATT characteristic
  `8d3f0006-5b1e-4c6a-9b7e-2c0a6f3c1a00` (write without response; ARC wire v1, #ARC-3).
- One DISPLAY message is one reassembled link message (≤ 4096 B).
- It is plaintext: the phone renders the screen, so it reads it anyway.

## Input

A painted screen can also say what a tap on it hits. This is **off by
default**: a device from before it rejects a message with a table, so the
phone turns it on (`MicroSurface::set_input`) only for a device that said it
takes input tables. Without it the messages are the same bytes as before.

```text
table   = [surface, element, element, …]
element = [el, x, y, w, h, flags]
```

| field | meaning |
|---|---|
| `surface` | u32, not 0: the surface a tap names. The host picks a new one for every surface it shows; every frame of that surface keeps it |
| `el` | u16, the element's number in this table |
| `x, y, w, h` | the hit rectangle in device px, clipped to the screen and to every scroll or `overflow: hidden` container around it |
| `flags` | bit 0 `PRIMARY`: the device's action key taps this element; bit 1 `REPEAT`: every press counts by itself. The other bits are 0 |

- **Elements:** every visible, enabled node with an `on.press`, in paint
  order, so a child comes after its parent. **The last one under the finger
  wins.** Disabled and loading controls are not in it. A table has at most 32
  elements; a surface with more keeps the first 32.
- **`PRIMARY`** is on the surface's only Button of the `default` variant.
  With two or more there is none. A disabled one counts too, so the key never
  moves to another action when a Button is disabled.
- **`REPEAT`** is on elements whose action the host named with
  `MicroSurface::set_repeat`: one that stores an entry per press and takes
  nothing unsaved from the screen ("+1"). The device sends each press at once
  instead of waiting for the last one's answer. Never on what saves a form,
  approves or answers.
- **When:** every keyframe carries a table, also an empty one (`[surface]`). A
  diff carries one only when the table changed. A table always replaces the
  whole previous one, when the frame is presented.
- **Where:** only a frame's last part carries a table. When it doesn't fit
  behind that part's patches, it gets a last part of its own without any
  patch, so **a keyframe's last part can also be without patches**. No
  message is over the limit, and a table is never split (a full one is at
  most 0.6 KB).
- **An unseen change:** when an action or one of its resolved arguments
  changes, the frame carries a table even though no pixel and no rectangle
  changed. It can be byte for byte the previous one: it says that an
  element's number now stands for another action. The current time
  (`now()`, `today()`) as an argument is not a change.
- **Room to grow:** a reader ignores flag bits it doesn't know, extra fields at the
  end of an element, and items of the table that aren't arrays.

### Taps

The device answers with `(surface, frame, el)`; `frame` is the last frame it
presented. `MicroSurface::tap` either runs the node's `press` and returns what
the host has to do, or calls the tap **stale**. It is stale when

- `surface` is not the current one, or
- `frame` is older (u16, wrapping) than the last frame in which the table, or
  any element's painted content or action (with its resolved arguments),
  changed, or
- `frame` is from before the last `set_screen` to another screen, also when the
  element kept its number and rectangle, or
- such a change already happened but wasn't sent yet.

So a tap never acts on something the person didn't see. A frame that only
animates makes no tap stale, also when the Spinner or the moving VoiceWave is
inside an element. An element's content is what the node and everything in it
paints. `MicroSurface::reset()` keeps the frame counter running, and the
keyframe after it makes no tap stale when its content is the same.

How a tap travels from the device to the host is not part of this wire.

## Pictures

A picture (`Image`) is **off by default**: a device from before it rejects the
message. The host turns it on (`MicroSurface::set_pictures`) only for a device that
said it paints pictures. For every other one an `Image` is its description (`alt`) as
text, and the messages have no op 7.

The device never scales. Whoever lays the surface out also gets its pictures
ready, at exactly the size they are painted at:

1. After each frame `MicroSurface::wanted()` lists the pictures it has: the
   source, `w`, `h` in device px and the corner radius.
2. Until the host says otherwise a picture is **pending**: its place is a quiet FILL
   in the theme's `muted` colour. A screen never waits for a picture.
3. `MicroSurface::set_picture(src, w, h, Picture::Ready(pic))`: the next frame has
   the IMAGE op over that FILL. `Picture::Failed`: the next frame has the description.

- **The file** gets to the device another way (for the ARC: `pic.get`,
  `apps/desktop/arc/docs/proto.md`). An IMAGE op whose file isn't there yet paints
  nothing, so the quiet area stays. Once it is there, the device paints the op's
  rectangle again.
- **Limits:** a surface has at most 4 pictures, together at most 466 × 466 px. An
  `Image` past either, one larger than 466 px, and one without a `src` is its
  description.
- **The description** is centred in the picture's place (in a circle: in the square
  inscribed in it), in the 14 px face, or the 12 px one when that doesn't hold all of
  it, and ends with `…` when that doesn't either.
- **Taps:** a picture that becomes ready makes no tap stale; one that turns into its
  description does.

## Asset pack

`micro/assets.bin` is little-endian, with offsets from the start of the pack.
The firmware embeds it, and the phone embeds the same file (`Assets::embedded()`)
to measure text. Both sides therefore use the same advances, and a line never
wraps differently on the two.

```text
header (24 B)  "EUIM" | u16 version = 1 | u16 font_count | u16 icon_count |
               u8 icon_size_count | u8 0 | u32 asset_id | u32 fonts_off | u32 icons_off
icon sizes     icon_size_count × u8 (device px), at offset 24, padded to 4
font (16 B)    u8 size_px | u8 ascent | u8 descent | u8 0 | u16 weight |
               u16 glyph_count | u32 glyphs_off | u32 0
glyph (16 B)   u32 codepoint | u8 advance | i8 left | i8 top | u8 w | u8 h |
               u8 0 | u16 0 | u32 bitmap_off          (sorted by codepoint)
icon index     icon_count × icon_size_count × u32 bitmap_off
bitmaps        A4 RLE: each byte = (run − 1) << 4 | alpha4, run 1..16;
               alpha8 = alpha4 × 17; rows top to bottom, runs cross rows
```

- `asset_id` is the CRC-32 (IEEE) of every byte after the header.
- `left` is the bitmap's left edge relative to the pen. `top` is its top edge
  above the baseline (y up). A space has `w = h = 0`.
- **Fonts:** Inter (OFL), baked at 12 faces (logical size/weight):

  | size | weights |
  |---|---|
  | 12 | 400, 500 |
  | 14 | 400, 500, 600 |
  | 16 | 400, 500, 600 |
  | 18 | 600 |
  | 20 | 600 |
  | 24 | 600 |
  | 30 | 700 |

  Device px is twice the logical size. Each face has 210 glyphs: printable
  ASCII, Latin-1, and `–—‘’‚“”„•…‹›€™←↑→↓−`. The phone replaces any other
  character with `?` before it measures. It snaps a theme text style to the
  nearest size, then the nearest weight.
- **Icons:** every lucide glyph the apps ship (`apps/desktop/assets/icons`,
  ISC), baked at 32, 40, 48 and 56 px (Icon sm, default, lg, xl).
  `assets.json` `names` maps every eUI icon name to its icon id. The phone
  resolves names; the wire carries ids.
- **Newer packs** (#ARC-3 amendments 22): the fonts and every icon number stay
  as they shipped; new icons are only added at the end. Every frame names the
  first pack, `0x78fb9321`, and a device with a newer one accepts it. A device
  reports how many icons it has (329 if it says nothing). An icon past that is
  sent as its stand-in (`eui_micro::assets::STAND_INS`), or as a neutral dot.
- **Palette:** `assets.json` `palette` (and the `EUI_<MODE>_<TOKEN>` macros in
  `eui_micro.h`) holds the exponential theme's colour tokens as wire colours,
  for screens the firmware draws itself.

## Painting a frame, by component

The phone side does this work. It is listed so that a painter author knows
where each op comes from.

- **Every node:**
  - its resolved background becomes a FILL (a gradient uses its first stop);
  - its border becomes a STROKE (borders set per side become FILL strips);
  - `color` is inherited down the tree;
  - `opacity` multiplies the alpha of everything below it;
  - `overflow: hidden` and scroll containers clip their children.
- **Text:** broken into lines with the baked advances and truncated with `…`
  at `lines`, then aligned. Each line is one TEXT op; the baseline uses CSS
  half-leading in the line box.
- **Button and other label leaves:** one label line, centred. Button shows
  its label only.
- **Icon:** the nearest baked size not larger than the box, centred.
- **Ring:** for each ring, a track ARC and a value ARC
  (`eui_core::data_viz::ring_arcs`); the label is centred.
- **Spinner:** one ARC. The radius is 9/24 of the box and the stroke 2/24. It
  covers 288° starting at 3 o'clock and turns once every 800 ms.
- **VoiceWave:** always the bars meter (`eui_core::voice_wave::voice_wave_bars`):
  one FILL per bar.
- **Image:** a quiet FILL and, once the picture is ready, an IMAGE over it, both
  with the node's corner radius (one that covers a round screen is a circle). The
  picture is cropped to fill its box. Its size is that of `style` (`width`,
  `height`) or comes from `aspectRatio`.

## Conformance

- `micro/goldens/<id>.png` (and `micro/goldens-368x448/<id>.png`) is each micro specimen painted by
  `eui_micro::raster` from its keyframe messages. The image is quantised to
  RGB565. On the round screen everything outside the circle is transparent.
- A device painter matches when each visible pixel (on the round screen:
  inside the circle) is within **±8 per channel**. Its shape antialiasing may differ; text and icons are
  the same masks.
- `fixtures/micro-display.json` and `fixtures/micro-display-368x448.json` lock
  the exact bytes of keyframes, diffs,
  animation frames, resets, splitting, input tables (a case with `input`) and
  pictures (a case with `pictures`).
- `cargo test -p eui-micro --features raster` replays them all.
- To regenerate (from apps/desktop): `cargo run -p eui-micro --features gen --`
  `goldens`, then the same with `vectors`. `assets` (and `all`) also bakes the
  asset pack again: icons added since then follow at the end. Give each a
  stand-in in `STAND_INS` and add a line to the test
  `what_shipped_in_a_pack_never_changes`.

## The core-micro catalog

`https://ui.exponential.at/catalogs/core-micro/v1` (`catalog/core-micro.schema.json`):

Stack, Text, Heading, Icon, Badge, Progress, Ring, Row, List, Button (label only),
Spinner, VoiceWave (bars), Image. Each component offers only the props this painter
honours.

It is a third id over the core's definitions, like core-lite. The reducers
accept it, but it is not in `SUPPORTED_CATALOG_IDS`: only a micro host
offers it.

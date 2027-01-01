# Vendored gpui-pre-linux (Exponential patch, #ERR-4)

Source: the `gpui-pre-linux` crate 0.3.11 as published on crates.io, a
snapshot of the `gpui_linux` crate (`crates/gpui_linux`) of
https://github.com/zed-industries/zed at rev
`f816e1f9263e3a8ef63c4baaa02e1441ce1c6038`, by Zed Industries and the Zed
contributors, licensed Apache-2.0 (`LICENSE-APACHE`).

Consumed through `[patch.crates-io]` in `apps/desktop/Cargo.toml`; every
other `gpui-pre-*` crate stays a crates.io dependency at the same version.
On a gpui-pre bump, re-vendor the published crate at the new version and
re-apply the changes below, or drop the patch once upstream carries them.

## Changes (Apache-2.0 section 4(b))

Each is marked `Exponential patch (#ERR-4)` in the source.

- **`src/linux/uri_list.rs` (new):** `dropped_paths(data, is_uri_list)`
  turns dropped data into local file paths only for a `text/uri-list`,
  per RFC 2483: CRLF or LF lines, `#` comment lines and empty lines are
  skipped. A line that is not a URI, or a URI that is not a local file,
  logs a warning. Anything else (plain text) yields no paths and logs
  nothing. Before the patch, gpui ran `Url::parse(line).log_err()` on every
  line of any accepted drag, so dropping 34 lines of text logged 34
  "relative URL without a base" errors (GlitchTip DESKTOP-G). Its test
  logger counts records per thread (#EXP-1964): the logger is
  process-wide and the crate's tests run in parallel, so a global count
  saw a neighbour's records; a logging neighbour test guards it.
- **`src/linux/x11/client.rs`:** `SelectionNotify` calls `dropped_paths`
  with `drag_type == TextUriList`. The X11 client still accepts the
  TEXT/STRING/UTF8_STRING/text/plain drag types, but they yield no paths.
  `XdndEnter` picks the drag type with the new `xdnd_pick_type`: it takes
  `text/uri-list` when the source offers it, and otherwise the first
  supported type (as before). This applies to the three inline types and to
  `xdnd_get_supported_atom`'s `XdndTypeList`. Before, the first supported
  type in the source's list won, so a source offering text before
  `text/uri-list` dropped no files. The `Url` and `SmallVec` imports this
  code used are removed.
- **`src/linux/wayland/client.rs`:** the drop (always received as
  `text/uri-list`) goes through `dropped_paths(…, true)`, so RFC 2483
  comments and CRLF no longer log errors. `SmallVec` is imported for the
  tests only.
- **`src/linux.rs`:** declares `mod uri_list` (x11 or wayland builds).

## Input shape on X11 (#EXP-1912)

Each is marked `Exponential patch (#EXP-1912)` in the source.

- **`src/linux/x11/input_shape.rs` (new):** `rectangles` (a logical region
  as device-pixel rectangles) and `set` (the X Shape extension's Input shape
  of a window: `None` = the whole window, an empty list = no input).
- **`src/linux/x11/window.rs`:** `PlatformWindow::set_input_region` sets
  that shape. Upstream implements it on Wayland only, so on X11 a window
  could not be made click-through: the computer-use banner (override-redirect,
  above everything) took the clicks meant for the app under it.
- **`src/linux/x11.rs`:** declares `mod input_shape`.
- **`Cargo.toml`:** x11rb's `shape` feature.

Dropped plain text is NOT delivered to the app. gpui has no text-drop input
event (`FileDropEvent` carries paths only), and delivering dropped text would
need a new gpui API, which this patch does not add.

## Popup grab before any press (#EDE-86)

Marked `Exponential patch (#EDE-86)` in the source.

- **`src/linux/wayland/client.rs`:** an `AnchoredPopup` opened with
  `grab: true` sends `xdg_popup.grab` even when the client has seen no key
  or pointer press yet, with serial 0. Before, it sent no grab then. eDE's
  shell opens its start menu from a compositor hotkey (Super), and the
  grab is how the popup asks eDE's compositor for the keyboard. Nothing
  else opens a popup with `grab: true`.

## A pointer leave moves the pointer out (#EDE-89)

Marked `Exponential patch (#EDE-89)` in the source.

- **`src/linux/wayland/client.rs`:** on `wl_pointer.leave` the window gets a
  `MouseMove` to `POINTER_OUTSIDE` (far outside any window) before the
  `MouseExited` (`pointer_left`). gpui's window keeps the last position it
  saw and hit-tests every later frame there; `MouseExited` does not move it.
  So a hover listener whose element repainted after the leave turned
  hovered again: eDE's taskbar button kept its hover preview open after the
  pointer left, and a dismissed preview opened again at once.
- **`src/linux/wayland/window.rs`:** `PlatformWindow::mouse_position` is the
  pointer's location only for the window the pointer is over
  (`WaylandClientState::mouse_location_in`), `POINTER_OUTSIDE` for every
  other one. Upstream returned the client's one location, which is in the
  coordinates of whichever surface has the pointer (or (0, 0)). gpui reads it
  on a window's first bounds: the taskbar's hover preview, a popup mapping
  above the button, started with the pointer inside its card at the
  button's coordinates, so its hover was on and held the preview open.
- **Test:** `pointer_left_tests::a_leave_moves_the_pointer_out_of_the_window_first`
  (`client.rs`), in the gate's vendored patch test step (`test.yml`).

## Images on the clipboard (#EXP-1946)

Marked `Exponential patch (#EXP-1946)` in the source. Upstream wrote every
clipboard item as text: Wayland offered only the text MIME types, and X11's
`write_to_clipboard` went through `set_text` (its `set_image` was unused and
put any format under the PNG target). A copied image reached no other
program, so the IDE's "Copy image" shipped on macOS/Windows only.

- **`src/linux/clipboard_formats.rs` (new):** `image_offers` (an item's first
  image in its own format, then a PNG copy when that is not PNG; an SVG or an
  undecodable image offers its own format only) and `has_text`. An
  image-only item offers no text; an item with neither offers empty text, as
  before.
- **`src/linux/x11/clipboard.rs`:** `Clipboard::set_item` replaces the unused
  `set_image`: the image targets first, then the text as `UTF8_STRING`. A
  conversion larger than one request (`maximum_request_bytes`, a PNG copy of a
  photo) is sent in `INCR` chunks (ICCCM 2.7.2, at most 1 MiB each; a
  requestor silent for 5 s is dropped). The exit handover to the clipboard
  manager finishes only once those chunks are out, waiting up to 3 s while
  one runs (100 ms otherwise, as before; since #EXP-1973 see below). The reader waits 1 s (upstream:
  10 ms) for another owner's next `INCR` chunk.
- **`src/linux/x11/client.rs`:** `write_to_clipboard` and `write_to_primary`
  call `set_item`.
- **`src/linux/wayland/clipboard.rs` + `client.rs`:** the data source offers
  the item's MIME types (`mime_types`, `primary_mime_types`) and `send` writes
  the requested type's bytes (any other type, our `pid/` marker, gets the
  text when there is some).
- **`src/linux.rs`:** declares `mod clipboard_formats`. **`Cargo.toml`:** the
  `image` crate (already in the lock through gpui) for the PNG copy.
- **Tests:** the `clipboard` tests in the three files; the X11 round trip
  starts a private Xvfb (skipped without one) and reads from another client,
  including an image larger than a request.
- **Private Xvfb (#EXP-1970):** the input shape and clipboard round-trip
  tests start Xvfb with `-displayfd` and use the number it writes once it
  accepts connections, so the server they reach is always their own child
  (a guessed `base + pid % 500` could be another test's or another
  session's Xvfb, which failed them at random under load). The `Server`
  guard kills it when the test ends, failed or not.
- **Exit handover waits for the manager's answer (#EXP-1973):** the clipboard
  manager protocol (`SAVE_TARGETS`) promises a `SelectionNotify` once the
  manager has read what it wants; upstream gave it a fixed 100 ms, so a
  manager on a loaded machine that had not yet asked for the data got
  nothing and the clipboard was lost at exit. The handover now waits for
  that answer (and every `INCR` chunk), at most 3 s (`HANDOVER_MAX`), and
  returns at once when no program owns `CLIPBOARD_MANAGER`. Tests: a slow
  manager (500 ms) still saves the image; no manager means no wait.

## A popup's namespace on Exponential Desktop (#EXP-2041)

Marked `Exponential patch (#EXP-2041)` in the source. An `xdg_popup` has no
name, so eDE's compositor could not tell the shell's Agent spaces list (a
hosted Popover showing the agent spaces' pictures) from the taskbar's other
popups, and every capture of the person's output showed it.

- **`src/linux/wayland/popup_namespace.rs` (new):** the client code of
  `exponential_popup_namespace_v1`, generated from
  `apps/desktop/crates/ede-protocol/protocols/exponential-popup-namespace-v1.xml`
  (the compositor generates its server half from the same file).
- **`src/linux/wayland/client.rs`:** `Globals` binds the global when the
  compositor offers it (eDE only; `None` elsewhere, nothing is sent).
- **`src/linux/wayland/window.rs`:** an `AnchoredPopup` with an app id names
  its surface with it (`set_namespace`) right after `get_popup`, before the
  first commit. The app id is otherwise unused for popups on Wayland.
  `uicore-gpui` gives the shell's popups `exponential-shell:<document>` and
  `exponential-shell:<document>:<owner>` (a hosted layer).
- **`src/linux/wayland.rs`:** declares `mod popup_namespace`. **`Cargo.toml`:**
  `wayland-scanner` (already in the lock through wayland-client), enabled by
  the `wayland` feature.
- **Tests:** the compositor's headless `space_view` test names popups the
  same way; the built shell's list is black in a capture on eDE.

## An activation token handed in (#EDE-227)

Each is marked `Exponential patch (#EDE-227)` in the source.

- **`src/linux/handed_activation.rs` (new):** `hand_activation_token(token)`
  keeps one xdg-activation token (a newer one replaces it, one older than
  30 s is dropped); `take_handed_activation_token` takes it once.
- **`src/linux/wayland/window.rs`:** `PlatformWindow::activate` passes a
  handed token to `xdg_activation_v1.activate` for its surface instead of
  requesting a token of its own. Upstream can only ask for one, which a
  compositor honours only with a recent input serial of the same client:
  Exponential Desktop's shell mints a launch token for the person's press
  and sends it with the link over the app's session bus, so the window the
  link lands in comes to the front.
- **`src/linux.rs`, `src/gpui_linux.rs`:** declare the module and export
  `hand_activation_token` (`ui::session_bus` calls it).

## X11 refresh timer pauses while idle (#PERF-17)

Marked `Exponential patch (#PERF-17)` in the source. Upstream's X11 client
ran a calloop timer per visible window at the display's refresh rate and
asked gpui for a frame on every tick, idle or not: a still eUI surface used
1.0-1.3 % of a core (mint, X11). macOS already pauses its display link
(`MetalFrames`); X11 now does the same through gpui's `frame_waker` hook.

- **`src/linux/x11/window.rs`:** `FrameDemand` (on `X11WindowStatePtr`)
  records per tick whether gpui drew/presented (`draw`) or asked for another
  frame (`frame_waker`, `schedule_frame`). `PlatformWindow::frame_waker`
  and `schedule_frame` wake it; a wake while paused restarts the timer once.
- **`src/linux/x11/client.rs`:** `RefreshState::Paused`. A tick that left
  no demand stops its timer (`TimeoutAction::Drop`); the wake restarts it
  on the next loop turn (`insert_idle` → `resume_refresh_loop`, since gpui
  may wake inside a client borrow). Hiding a paused window turns it
  `Hidden`, so showing it again starts the timer as before. Expose events
  still present directly.
- **Test:** `frame_demand_tests` (`window.rs`), in the gate's vendored patch
  test step.

## X11 drag position in logical pixels (#EXP-2253)

Marked `Exponential patch (#EXP-2253)` in the source.

- **`src/linux/x11/client.rs`:** `XdndPosition` divides the pointer's window
  position (`query_pointer`, device pixels) by the client's `scale_factor`,
  as every pointer event in that file does. Upstream kept device pixels, so
  at a scale of 2 a file dragged over the window hovered and dropped on the
  element at HALF the pointer's position (the composer card under the
  cursor showed no drop state and got no drop).

## No panic when the X server is missing or goes away (#ERR-38)

Marked `Exponential patch (#ERR-38)` in the source. Upstream panicked at
startup with "failed to connect to X server" whenever the display server the
environment named was down (Xwayland restarting under eDE), and a server that
went away while the app ran turned into a stream of error reports
(DestroyWindow, the clipboard worker, XIM) on the way out.

- **`src/linux/display_connection.rs`, `src/linux/platform.rs`:**
  `select_backends` lists every display server the environment names
  (Wayland, then X11); starting up and switching modes try them in order
  (`connect_first`). None reachable at startup = exit status 1 with the
  reasons on stderr, no panic.
- **`src/linux/x11/client.rs`:** `dispatch_x11_events`: an I/O error on the X
  connection (the server closed it) logs one warning, removes the source and
  stops the event loop, so the app quits cleanly. Windows belong to the
  connection, so it does not reconnect. A XIM client error (handled by
  falling back to plain key events) is a warning.
- **`src/linux/x11/window.rs`:** no DestroyWindow on a broken connection.
- **`src/linux/x11/clipboard.rs`:** the worker ends quietly when the server
  closes its connection; the handover skips a server that is gone.
- **Test:** `x11_connection_tests` (`platform.rs`, child processes on a
  private Xvfb), in the gate's vendored patch test step.

## Background threads below the main thread (#EXP-2555)

Marked `Exponential patch (#EXP-2555)` in the source.

- **`src/linux/dispatcher.rs`:** the background executor's `Worker-N`
  threads call `background_priority()` first (not the `Timer` thread,
  whose wake-ups resume foreground tasks the UI waits on): nice
  10 (never raising a thread that already runs lower). Upstream ran them at
  the main thread's nice, so 32 workers busy with the app's own background
  work (sync, DB, indexing) took cores from the thread that paints. Inside
  one cgroup nice 10 weighs 110 against the main thread's 1024. Threads a
  worker spawns inherit it.
- **Test:** `background_priority_tests` (`dispatcher.rs`), in the gate's
  vendored patch test step.

## An input's frame draws at once on Wayland (#EXP-2619)

Marked `Exponential patch (#EXP-2619)` in `src/linux/wayland/window.rs`.
While an animation keeps the frame loop ticking (a working session's
spinner), the loop waits for the compositor's frame callback, and a frame
an input asked for (a hover, a click, a key) waited for it too: input to
the first draw took 30-34 ms on the GPU rig (`apps/desktop/scripts/perf/
lag-gpu.sh`), 3-10 ms with the loop parked. Now `handle_input` marks the
dispatch (`InputFrame`), and a `schedule_frame` during it, while the loop
awaits the callback, draws at once through the frame ping, at most once per
callback (`frame_callback_fired` opens the next one), so a burst of pointer
motion never draws faster than the compositor takes frames. Also under CPU
load since #EXP-2555 (2026-12-10): the old load gate was measured on an eDE
older than #4199; with a current one the early frame under load cut the
stressed click and kept the wheel faster than with the gate. Test:
`input_frame_tests`, in the gate's vendored patch test step.

## Windows present in Mailbox on X11 too (DESKTOP-2)

Marked `Exponential patch (DESKTOP-2)` in `src/linux/present_mode.rs`
(new), `src/linux/x11/window.rs` and `src/linux/wayland/window.rs`. The X11
window asked for no present mode, i.e. FIFO, and FIFO's
`get_current_texture` waits on the main thread for the display to take a
frame: up to wgpu's one-second frame timeout for the previous frame's fence
and again for the next image. A window on no CRTC (another workspace, a
minimized one a compositing window manager keeps mapped) gets the X
server's fake 1 Hz vblank, and the NVIDIA driver waits in a sleep loop:
GlitchTip DESKTOP-2, ~60 "Main thread hung for 2.0 s" from Linux Mint
(Xorg + Cinnamon, RTX 4090) in 0.14.203/0.14.204, every one in
`hrtimer_nanosleep`, outside every span, right after a frame's paint, and
capped at 2.0 s (2 x the timeout). Both windows now ask for
`SURFACE_PRESENT_MODE` (Mailbox: a present replaces the queued image, so an
acquire never waits for the display); the renderer falls back to FIFO where
a surface lacks it (`WgpuRenderer::new` checks the surface's modes).
Test: `present_mode::tests`.

## A draw never waits for a surface image (DESKTOP-2, #EXP-2731)

Marked `Exponential patch (DESKTOP-2)` in `src/linux/acquire_backoff.rs`
(new), `src/linux.rs` and `src/linux/x11/window.rs`. Mailbox was not enough:
0.14.206 (with it) still sent 26 "Main thread hung for 2.0 s" in two hours
from the same machine, all 2000-2018 ms in `hrtimer_nanosleep`, the stack
(symbolized by hand) gpui's X11 draw → wgpu → wgpu-hal's `acquire_texture`.
Every one fired while the window had focus, so a window on another
workspace or minimized (focus moves away) is ruled out; the screen asleep
or locked with the IDE focused fits (Cinnamon turns the display off after
30 min: no live CRTC, the fake 1 Hz vblank). An acquire waits for the
image's previous fence and then for the image, up to wgpu's 1 s timeout
each, on the main thread, whatever the present mode.

- **`src/linux/x11/window.rs`:** the X11 window sets the process's acquire
  timeout to `ACQUIRE_TIMEOUT` (16 ms per wait, vendor/wgpu-core
  `set_frame_timeout` through gpui-pre-wgpu's `set_surface_acquire_timeout`)
  before it creates its renderer. A `draw` whose acquire timed out
  (`WgpuRenderer::take_acquire_timed_out`) drew nothing: `refresh` asks gpui
  to present the last scene again (`require_presentation`, no re-render) on
  a later tick.
- **`src/linux/acquire_backoff.rs`:** `AcquireBackoff`: three timed-out
  frames in a row retry on the next tick (a GPU briefly behind); after that
  `refresh` lets a frame draw only after 100 ms, doubling up to 1 s, and
  keeps the timer ticking meanwhile (`FrameDemand::wake`). A frame that gets
  its image resets it. A window the display does not take blocks the main
  thread at most 32 ms about once a second instead of 2 s per frame.
- **Test:** `acquire_backoff::tests`, in the gate's vendored patch test
  step.

## An accessibility tree read, never acted on (#EDE-322)

Marked `Exponential patch (#EDE-322)` in the source.

- **`src/linux/read_only_a11y.rs` (new):** `refuse_accessibility_actions()`
  turns, for the rest of the process, every action request from the
  accessibility bus into nothing; `admits(request)` is the check. The tree
  is still exported, so a screen reader reads every window.
- **`src/linux/wayland/window.rs`, `src/linux/x11/window.rs`:** the
  AccessKit adapter's `ActionHandler` drops a request that `admits`
  refuses before it reaches gpui's window (where `Focus` moves the
  keyboard focus, `Click` dispatches a synthetic click).
- **`src/linux.rs`, `src/gpui_linux.rs`:** declare the module and export
  `refuse_accessibility_actions`.

Exponential Desktop's sealed prompts (`exponential-sealed lock`, `polkit`,
`consent`, `share`) call it before their first window: any process of the
person's user can be an AT-SPI client, and `Component.GrabFocus` moved a
prompt's focus onto Allow for the person's next Enter. gpui offers no way to
keep the tree and refuse its actions (`Application::new_inaccessible` drops
both). Test: `read_only_a11y::tests`, in the gate's vendored patch test step.

## Packaging

`Cargo.toml` stays the crates.io-normalised manifest. Dropped from the
published crate: `Cargo.lock`, `Cargo.toml.orig`, `.cargo_vcs_info.json`,
`.cargo-ok`. Tests: `cargo test -p gpui-pre-linux --lib -- uri_list input_shape pointer_left clipboard handed_activation frame_demand x11_connection background_priority input_frame present_mode acquire_backoff read_only_a11y`
from `apps/desktop` (the input shape and clipboard round-trip tests start a
private Xvfb and are skipped without one).

## A clipboard read's timeout (#EDE-316)

Marked `Exponential patch (#EDE-316)` in the source.

- **`src/linux/platform.rs`:** `set_clipboard_read_timeout(Duration)` sets
  how long a Wayland clipboard read (a paste) waits for the clipboard's
  owner; unset it stays `PIPE_READ_TIMEOUT` (4 s, upstream's). The read runs
  on the main thread, so an owner that never answers froze the app that
  long: eDE's sealed password prompt (`exponential-sealed secret`) sets
  300 ms.
- **`src/linux/wayland/clipboard.rs`:** `read_bytes` waits that long.
- **`src/linux.rs`, `src/gpui_linux.rs`:** re-export it.

## The place of a window nobody can move (#EXP-2939)

Marked `Exponential patch (#EXP-2939)` in the source.

- **`src/linux/x11/window.rs`:** a window with `is_movable: false` names its
  position in WM_NORMAL_HINTS as the user's, so the window manager keeps it.
  Upstream names none, and the popup at the tray icon opened in the middle or
  in a corner of the screen. Movable windows are placed as before. It also
  stays out of the taskbar (_NET_WM_STATE_SKIP_TASKBAR, _SKIP_PAGER).
- **`src/linux/x11/window.rs`, `request_decorations`:** such a window that asks
  for client decorations gets no title bar where the window manager lacks
  _GTK_FRAME_EXTENTS (openbox) either. Upstream asks for one there, which
  pushed the popup off its place. It is still drawn as without client
  decorations (opaque, no shadow).

## Files dropped as a move (#AOS-28)

Marked `Exponential patch (#AOS-28)` in the source.

- **`src/linux/wayland/client.rs`:** upstream takes every file drop as a copy
  and never hears what the compositor chose. `prefer_drop_move(bool)`, called
  by a window while files are over it, accepts copy and move and prefers one;
  `dropped_as_move()` says at the drop which it became. A window that never
  calls it takes copies alone, as before. `drag_files_as_icons()` lets files
  dragged out carry `x-special/gnome-icon-list` too: with `text/uri-list`
  alone Nemo copies within one disk.
- **`src/linux.rs`, `src/gpui_linux.rs`:** re-export them.

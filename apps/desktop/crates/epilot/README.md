# epilot

Computer use as a library: an agent drives this machine's **real** pointer and
keyboard through the OS input APIs (XTest on X11, eDE's `ede-protocol` on eDE,
CGEvent on macOS, SendInput on Windows) and sees the screen as screenshots fitted to the model's frame. While it
works the person's own input is locked; **Esc** aborts. On the person's
screen that is foreground only, with no second pointer; on arcOS a
run can work in an agent space of its own instead (`grant_space`), beside the
person. No accessibility tree, pixels only.

The host process serves ONE loopback MCP endpoint (streamable HTTP, plain JSON
answers, a per-run bearer token). Any MCP-speaking agent CLI reaches it with a
config entry; the crate is gpui-free, has no tokio in its API (the endpoint
is emcp's, on emcp's own runtime: two workers plus the blocking pool every
tool call runs on) and talks to no server.

Exponential links it from the IDE and the `exponential` daemon (through
`coding::computer`); other apps link it as a git dependency.

## Consuming

`publish = false`: consume it as a git dependency on a release tag. Tags are
`epilot-v<version>`, `<version>` being the crate's `version`. `epilot-screen`
ships under the same tag. The rules are the git-tag policy in
`docs/libraries.md` ("Consuming from another repo").

```toml
[dependencies]
epilot = { git = "https://github.com/Niach/exponential", tag = "epilot-v0.1.0" }
epilot-screen = { git = "https://github.com/Niach/exponential", tag = "epilot-v0.1.0" }
```

The rules are compiled in from `packages/domain-contract/fixtures/` with
`include_str!` (a git checkout carries them; a crates.io package would not):

| Fixture | What it decides |
| --- | --- |
| `work-screen.json` | which displays agents may drive (the picked one, or Auto = every display without a fullscreen app), the `wrong_display` refusals, where an overlay may open |

## Plan → act → observe

```rust
// Plan: read readiness without prompting, or ask for every OS permission now.
match epilot::prepare() {                      // blocks on a dialog; see prepare_in_background
    epilot::Readiness::Ready => {}
    other => return eprintln!("{other:?}"),
}
epilot::set_work_display(None);                // None = Auto; Some(id) = a Display::id

// Act: admit a run; the agent gets the URL + its token.
let grant = epilot::grant("run-1", "EXP-12")?; // label = what the banner names
epilot::on_abort("run-1", Arc::new(|| cancel_the_turn()));
// MCP config: { "computer": { "type": "http", "url": grant.url,
//               "headers": { "Authorization": "Bearer ${EXP_COMPUTER_TOKEN}" } } }

// Observe: the lock engages (Some(label)) and releases (None).
// Say when it really is on screen: until then every screen call is refused.
epilot::set_presence_observer(|banner| match banner {
    Some(banner) => { show_banner(&banner.label, banner.holds); banner.visible(is_on_screen()); }
    None => hide_banner(),
});

epilot::turn_started("run-1");                 // the person's next message: an abort is answered
epilot::revoke("run-1");                       // the run ended: token dead, lock released if last
epilot::shutdown();                            // the switch went off: every grant ends
```

`examples/host.rs` is this as a runnable host (`cargo run -p epilot --example host`);
`examples/serve.rs` calls every tool by hand (`--space`: as a space run), `examples/work_screen.rs` prints the
display picture.

### The public API

| Item | Role |
| --- | --- |
| `readiness()` / `permissions()` | the state now, never prompting (a doctor line) |
| `prepare()` / `prepare_in_background()` | ask for the permissions and prove the backend opens |
| `grant(session_id, label) -> Grant` | start the endpoint once, mint the run's token (an earlier one of the same run dies) |
| `space_offer() -> SpaceOffer`, `grant_space(session_id, label)` | arcOS's agent spaces: whether one is offered now (`Offered`, `No(SpaceBlock)`, `Unknown`; from a cache, never waiting), and a run admitted into one (its first call asks the desktop again and makes no space unless it says ready) |
| `set_switch(on)`, `state()` | the device's Computer use switch, set where the host sees it move; `Off`, `Idle` or `Acting` (#EXP-2898: every rule is in `core`) |
| `revoke`, `turn_started`, `stop`, `on_abort`, `shutdown` | the run's lifecycle |
| `set_presence_observer(Fn(Option<Banner>))` | the host's banner hook; called at once with the current state. `Some` from a run's first screen call, looking included, until 30 s after its last (`holds` = the person's input is held). Every call waits up to 5 s for `Banner::visible(true)`, else it answers `bannerNotShown` and does nothing. Without an observer (a headless daemon) a system notification says the same words; a notification the desktop took counts as visible. On Windows it is a small window of ePilot's own on the display the run works on, and `readiness()` answers `Unsupported` with Windows' error while that window cannot be shown |
| `SERVER_NAME` (`"computer"`), `TOKEN_ENV` (`"EXP_COMPUTER_TOKEN"`) | the MCP config key and the env var the config names; a host may use its own env var name, the crate never reads it |
| `displays()`, `pixel_size`, `screen_layout`, `screen_state`, `banner_display`, `set_work_display`, `picked_display_id` | the display picture (work screen) |
| `screen_view()`, `focused_window()`, `visible::*` | the window list (focused window, top window per display, a raw screenshot), shared with `epilot-screen` |
| `work_screen::*` | the pure work-screen rules (gate, overlay display) |

### The tools (`src/tools.rs`)

Every coordinate is in the last screenshot's pixels (fitted to at most 1280×800).

| Tool | Does |
| --- | --- |
| `screenshot {display?}` | the current display as a PNG; `display` switches the run to another work display |
| `list_windows` | top-level windows on the work screen, top first, plus the work displays |
| `activate_window {id}` | bring a window to the front with the keyboard |
| `cursor_position` | where the pointer is |
| `mouse_move`, `left_click`, `right_click`, `middle_click`, `double_click {x, y}` | pointer |
| `drag {from_x, from_y, to_x, to_y}`, `scroll {x, y, direction, amount?}` | pointer |
| `type {text}` (≤ 4000 chars, newline = Return), `key {combo}` (`"ctrl+s"`, `"cmd+space"`) | keyboard |
| `paste_text {text \| file, sensitive?, shortcut?}`, `copy_selection {shortcut?}`, `read_clipboard` | clipboard: save → set → paste once → restore; a sensitive paste never reaches clipboard managers or history; reads only the run's own copy |
| `wait {seconds ≤ 10}` | let the screen settle, then a screenshot |

A call on a display outside the work screen answers a refusal the agent reads
(`work_screen::{NO_WORK_SCREEN, WINDOW_ELSEWHERE, …}`), never a JSON-RPC error.

### The lock and Esc

The person's keyboard and pointer are taken on a run's first call (XInput2 grabs
of the person's own devices, a CGEventTap, low-level hooks) and stay taken while
runs keep calling, so a keystroke between the agent's screenshot and its click
cannot land. It releases when every run that used it ended, after 30 s without a
call, or on **Esc**: then every run that used it answers `aborted` until its next
`turn_started`, and each run's `on_abort` hook fires (cancel its turn). The
agent's own injected events are tagged and pass the lock.

## Permissions per OS

| OS | Needs | Without it |
| --- | --- | --- |
| macOS | **Accessibility** (input + the event tap lock) and **Screen Recording** (screenshots, window titles); `prepare()` triggers both prompts, `permissions()` reads them | `Readiness::MissingPermission("… is not granted.")` |
| Linux X11 | a `DISPLAY` (pure-Rust x11rb, nothing at load time: a headless daemon links it too) | `Unsupported("No display session (DISPLAY is not set).")` |
| Linux eDE | `XDG_CURRENT_DESKTOP` names `Exponential`, the compositor's socket `$XDG_RUNTIME_DIR/exponential-desktop/$WAYLAND_DISPLAY.sock` and its token file (or `EDE_TOKEN`); the desktop's one answer for Exponential, asked once and kept (`screen_gate`, #EXP-2898); a grant of its own (`capture`, `input:person`) minted on first use; input `input` (keysyms), screenshots `capture`, the lock `hold_input` with the person's Esc as `input.escape` (#EDE-23) | `Unsupported("eDE's control socket is missing …")` |
| Linux Wayland (other) | not supported yet (sign in to an X11 "on Xorg" session, or eDE) | `Unsupported(…)` |
| Windows | nothing up front (SendInput, GDI capture, per-monitor DPI awareness set on open) | — |

## A run's own shell (#EXP-2843)

The lock, the banner and Esc guard the screen tools above, not every program a
run starts. Exponential's launcher (`coding::run_env`) starts a session's
run without the person's screen addresses (`DISPLAY`, `WAYLAND_DISPLAY`,
`XAUTHORITY`, and a few compositor sockets), so its shell does not use the
person's screen by accident or by habit; a hidden display the run brings itself
(`xvfb-run`, a nested compositor) keeps working. It is not a barrier: a
program that wants to can still reach the person's screen. On Exponential
Desktop enforcing it is a later piece; on plain X11, Windows and macOS nothing
enforces it.

This covers a coding session's run. It does NOT cover an agent shell — the
interactive agent TUI in the person's own terminal tab: that agent's commands
still inherit the person's display, because the TUI reads the clipboard (a
pasted image). Including it would be a separate change.

**What a run loses, and what to do instead.** With no display, a command in a
run can no longer pop a helper window on the person's screen. In practice:

- A GPG pinentry for a signed commit with a passphrase-protected key, and
  `ssh-askpass` for a locked SSH key. If the agent/keyring is already unlocked
  (the passphrase cached), signing and SSH work with no display; cold, they
  fail with a clear message, not a hang. Do: unlock the key/agent beforehand.
- A git credential helper or `gh auth login --web` / an MCP OAuth flow that
  opens a browser. Do: sign in from your own terminal, or paste the URL.
- `xclip` / `wl-copy` to the person's clipboard, and a headed browser in a
  test. Do: headless, or an `xvfb-run` / nested display the run brings itself.

**A fence, not a barrier.** This stops a run from using your screen by
accident or habit; it is not a barrier. The sandbox for agent sessions is the
planned barrier and is not built yet.

## Exponential couplings

None at runtime: no server, no settings file, no env var read. What is
Exponential-named is a default a host can live with: the `computer` server name
and the `EXP_COMPUTER_TOKEN` constant (only the host writes it into an MCP
config), and the fixture path above.

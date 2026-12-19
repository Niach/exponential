# Exponential Desktop (eDE internally)

The Exponential Desktop Environment (#NEW-10): a Wayland compositor plus a
shell drawn in genUI. This is its own Cargo workspace; it depends on the shared
libraries, never the other way round.

**Rule for all eDE work (#EDE-298):** new features are integrated into the
shell and its Settings, never bolted on: no app windows, AppImage launches or
separate dialogs for something the shell can draw. A view is a shell document
(a popup, a panel or a shell window) over the holder's data, built from the
genUI catalogue with the app's look; a missing low-level component goes into
genUI first. A setting is a System Settings module, and a first-run question is
a page of the first-run wizard.

| Crate | Role |
|---|---|
| `exponential-session` | What the login screen starts: the session environment (`XDG_CURRENT_DESKTOP=Exponential`, Wayland hints for Firefox/Qt/Electron), `exponential-compositor` on the seat, then `exponential-session.target` (XDG autostart via systemd's generator, polkit agent, gnome-keyring, `exponential-device.service` = `exponential-session --device`: eDE's component `exponential-app` (#EDE-227) when the units start the helpers, else the Exponential app from its launcher entry, restarted when it crashes, so the machine stays an online device; nothing when the CLI daemon's own unit runs). Restarts a crashed compositor; three quick crashes in a row (also across logins) bring it back in safe mode. |
| `ede-protocol` | The control plane (#NEW-104): wire types, framing and a blocking `Client` for the compositor's socket, on Core's `Capability`/`Grant`/`Failure`/`Envelope`. Computer Use, eos-agent and the shell link it; it lives in `apps/desktop/crates/ede-protocol` (#EDE-51) and this workspace takes it by path. |
| `exponential-ui` | The shell's genUI on disk (#EDE-9): documents in `~/.config/exponential-desktop/ui` (factory copies in `/usr/share/exponential-desktop/ui`), validated before they apply, hot reloaded, the last good version kept, every edit a git commit, undo = revert. The shell and ede-tools link it; `exponential-ui` is its CLI. |
| `exponential-ctl` | The command line over `ede-protocol` (#EDE-7): `windows`, `outputs`, `capture --png` (the shots capture and the agent harness in the VM), `key`, `pointer`, `minimize`, `restore`; `session` runs those from stdin, one per line, on one connection (#EDE-327: in a real session it is refused, never asked; a VM or CI machine names `/usr/bin/exponential-ctl` in `/etc/exponential-desktop/control.toml`). |
| `exponential-compositor` | smithay compositor: floating windows with magnetic edges and edge tiling, fullscreen, xdg-shell, wlr-layer-shell, Xwayland (X11 apps and games), linux-dmabuf, drm-syncobj explicit sync (udev), ext-session-lock, idle notify/inhibit, input methods (input-method-v2, text-input-v3, virtual keyboard), protected surfaces, damage-tracked rendering, `~/.config/exponential-desktop/compositor.toml`. Backends: `winit` (nested, development), `udev` (the real session: DRM/KMS, libinput, hotplug; feature `udev`) and `headless` (CI). |
| `ede-secrets` | The secrets broker's foundation (#EDE-316, a library; nothing runs yet): the neutral adapter interface (capabilities, value channel, a registry that picks the safest adapter per operation) and the sync keeper for KeePass files shared through Syncthing (conflict copies recognised, backed up outside the synced folder, merged through a `MergeTool` on a working copy, rolled back on any failure). Off by default. `packages/ede/fixtures/secrets-sync.json` locks its names and transitions. |
| `exponential-secrets` | The secret manager as a process (#EDE-316, crate `ede-secrets-service`): ede-secrets' policy, log, stores and sync keeper behind one lock, a helper of the compositor linked to `exponential-services` by a socket pair the compositor makes, the person's alone. Off by default (see "Secrets" below). |

## The shell (`apps/desktop/crates/ede-shell`)

`ede-shell` is a member of the IDE's Cargo workspace (#EDE-10, moved there by
#EDE-51: one lock and one target directory with the IDE and the SDK crates it
links): `exponential-shell` draws the shell from the genUI documents
`exponential-ui` serves (below) with gpui + eui-gpui at the SDK's pins (the
painter README's "gpui revisions", gated by `check-gpui-revs.ts`), Wayland
backend only (`cargo build -p ede-shell` in `apps/desktop`). The compositor
workspace never links gpui, and the shell is a separate process under the
supervisor, so a shell crash never takes the session down.

Since #EDE-50 the shell is `compositor + uicore`, four crates next to it
that the IDE will host too (`ide = shell + uicore`): `uicore-model`, the
pure shell reducer (`reduce(state, event)` + selectors: the desktop/team
switcher, the windows and their MRU, the rail's chats (#EDE-65),
Mint's grouped taskbar with pins, the start menu's categories and search,
Alt-Tab), byte-locked by `packages/uicore/fixtures/shell.json`
and its TypeScript reference; `uicore-data`, what the documents bind (the
`Feed` of paths, the desktop entries, the clock, the compositor's window
list as reducer events, `/shell` from the model); `uicore-gpui`, the
`ShellHost` (`LayerShellHost`: one wlr-layer-shell surface per document,
popup documents and hosted Popover / Menu layers (VAPP-281) as
`xdg_popup`s of their parent; `WindowedHost`: normal windows for
`--windowed`) and the `Surfaces` that own the open windows; `uicore-docs`,
the factory documents compiled in. `exponential-shell` itself keeps what is
eDE's: ede-protocol, the notification server and tray host, the services
socket, the hotkeys, the `ede_*` host functions.

Every document with a layer
`surface` header is a layer-shell surface (`WindowKind::LayerShell`), opened
in the order the ground, the taskbar, the sidebar, then the rest (smithay
arranges layer surfaces in mapping order, so the taskbar takes the whole
bottom edge and the sidebar the left edge above it, #EDE-65); a popup document opens from its
anchor component in its parent as an `xdg_popup` of that surface, and so
does a Popover or Menu inside a document (hosted popups: the surface paints
none of it, the shell opens a popup window with the layer at (0, 0)). A
change on disk redraws the surface and the shell prints the document's
frame line, which the supervisor reads.
Data every document may bind: `/time` + `/date` + `/dateText` (local; the
calendar applet's weekday and date words), `/windows` (the
active workspace's windows over ede-protocol: id, title, app, focused,
minimized), `/shell` (the model: `taskbar.buttons` (Mint's groups:
app, pinned, windows, focused, minimized, running), `taskbar.previews`,
`workspaces.badges`, `startMenu` (open, query, category, categories, apps),
`altTab`), `/apps` + `/query` (the launcher: the desktop
entries of the XDG data directories, filtered as the person types),
`/switcher` (Alt-Tab's order with the selection and live thumbnails),
`/previews` (a taskbar group's windows with thumbnails while they show),
`/osd` (a level). Host functions, each only from a document whose
`surface.functions` lists it (#EDE-8's Tier C rule, checked by `exponential-ui` and
again by the shell): `ede_launch {command}`, `ede_focus {window}`,
`ede_close {window}`, `ede_minimize {window}`, `ede_lock`, `ede_logout`,
`ede_power {action: suspend|reboot|poweroff}`, `ede_select {window}` (the
switcher), `ede_alt_tab_select {window}` (a hovered Alt-Tab tile selects it), and the model's: `ede_pin {app}` / `ede_unpin {app}` (kept in
`~/.config/exponential-desktop/shell.json`), `ede_taskbar {app}` (Mint's
click: launch, focus, minimize, or the previews of a group),
`ede_taskbar_scroll {app, direction}`, `ede_previews {app|null}`,
`ede_start_menu {open?, query?, category?}`, `ede_chat` (#EDE-360: no action = the
Assistant's chat, the shell's own window drawing `chat.express` over the holder's page
`assistant` / `chat:<root>` (the bus's `doc`); `{action: send | draft | stop | new | open |
answer}` from that window, the presses going back as `doc-event`s), `ede_workspace {index}`,
`ede_history {action: undo|reset}` (the shell documents' history), `ede_settings_nav {action, module?, query?, target?}` (System Settings, #EDE-273),
`ede_account {action: sign-out}`, `ede_install {action: approve|remove, id, code}`
(#EDE-226), `ede_sessions {menu | open | stop | answer, decision?, text?}` (#EDE-239:
the session area's applet menu and panel, done by the holder over the session bus);
`/sessions` feeds the session area (uicore shell.json `sessionArea` over the holder's
`sessions`, the IDE sidebar's Active band);
`/expo`, `/scale` and `/history` feed the overlays and the history.
Icons resolve by concept from `packages/icons` (the IDE's Lucide files and
fonts are embedded); app icons come from the installed icon themes as
`file:` pictures. Factory documents live in `apps/ede/ui/*.express` (the IDE
look, #EDE-42): `ground.express` (the background layer: the rounded panel the
focused window sits on, inset by the sidebar, the taskbar and the panel
margin), `sidebar.express` (left, the IDE's 56 px icon rail for good, #EDE-65:
only the chats, each the agent's mark with its dot; the IDE mounts the same
document and eDE prunes the IDE's header and corners), `taskbar.express`
(bottom, 48 px exclusive zone along the whole edge: the Exponential start
button, the Assistant button and the new-issue button bottom-left under the rail,
then Mint's grouped window list with pins, hover previews
and a context menu, the session area (#EDE-239: the running and waiting sessions as
chips, `sessions-panel.express` on a click), the applets, the tray, the computer-use status icon
(#EDE-266: while an agent space exists; `cu-tray.express` on a click: the space's live tile, its
session's steps, Stop, Pause, Watch and Take over / Hand back, which drive the compositor's
`control_space`; #EDE-272: Stop also parks the session's computer use, `park_session`, so its
agent's next call is refused "stopped by user" until Allow computer use again; its applet menu on a right click; #EDE-310: a row's right click = Open, Take over, Close; the tile says Starting… before the first frame; #EDE-369: the footer's All spaces and Open = the Agent spaces window (agent-spaces.express, Super+G, the start menu's Agent spaces: every space a live tile, one full screen); a space with no window is captured as the person's ground, dimmed, with Idle, never black), the Voice status icon (#EDE-267: on the voice
device, fed by the holder's voice board; `voice-tray.express` on a click: Call the Assistant, the call's
wave, lines, Mute, Open chat, End; the tray's own rows on a right click), the bell and the clock),
`start-menu.express` (the start button's popup: Mint's three columns and the
search box; its own entries are Files (Nemo, else the default file manager),
Version history and the Exponential app when installed, #EDE-53), `history.express` (Version history: the
shell documents' commits with Undo and Reset to factory, on demand),
`switcher.express`, `expo.express` and `scale.express` (`onDemand` overlays the shell
opens on a hotkey and closes again: Alt+Tab, Ctrl+Alt+Up with one tile per
workspace, Ctrl+Alt+Down with the active workspace's windows, each with live
thumbnails, #EDE-49), `osd.express`, `notifications.express` (the toasts, top-right, on
demand) and `notification-center.express` (the bell's popup). The panel's menus
(an app's, Start's, the clock's, a tray item's dbusmenu) are genUI `Menu`s in
`taskbar.express`, opening above the panel (#EDE-252). A click outside an open
popup, or Escape in it, closes it. A layer document's root is opaque (`$color.background`
for the ground, the sidebar and the taskbar, `$color.popover` for Settings,
the OSD and the switcher): `$color.card` is a white
glaze at 6% in the dark theme, right inside a window, see-through for a
surface floating over other windows (#EDE-60; `crates/ede-ui/tests/factory.rs`
checks every layer document).

### Notifications and the tray (#EDE-12)

The shell is the session's `org.freedesktop.Notifications` server (toasts
with the app's icon and actions, the app's timeout or 6 s, critical ones
stay; the history behind the panel's bell with its count) and its
`org.kde.StatusNotifierWatcher` + host: items register, the panel shows
their icon (a theme name, the item's own theme path, or its pixmap), a
click activates the item or opens its `com.canonical.dbusmenu` as a popup
and a row press sends the item its `clicked` event. Nested under another
desktop the well-known names stay with that desktop and the objects answer
on the shell's unique bus name (`scripts/tray-demo.py --watcher :1.N`
registers a sample item; `gdbus call --dest :1.N …Notify` a sample toast).
A press follows the spec (#EDE-196): an action button sends the app
`ActionInvoked(id, key)`, a press on the toast or the bell's row its
`default` action (never drawn as a button) when it gave one; then the
notification closes (`NotificationClosed(id, 2)`) unless the app marked
it `resident`. Host functions: `ede_notify_open {id}`, `ede_notify_close
{id}`, `ede_notify_action {id, key}` (each action in `/notifications`
carries its row's `id`), `ede_notify_clear`, `ede_tray {service}`,
`ede_tray_menu {service, id}`.

### Hotkeys (#EDE-12)

The compositor keeps these keys and tells the shell over ede-protocol
(`hotkey` events; the shell's layer surfaces never hold the keyboard while
an app has it): **Alt+Tab** opens the switcher and cycles the current
workspace's windows (Shift or the arrow keys reverse; Mint's look and
100 ms delay, so a quick Alt+Tab flips windows with no popup), **Alt+`**
(the key above Tab) cycles the focused app's windows, releasing Alt
focuses the selected window (restoring a minimized one), Escape cancels, a
click on a tile picks it; **Super** alone toggles the menu (its search box
takes the keyboard); **Super+G** toggles the Agent spaces window
(`spaces.toggle`, #EDE-369: a shell window, no fallback without one);
**Ctrl+Alt+Up** toggles Expo and **Ctrl+Alt+Down**
Scale (`expo.toggle`, `scale.toggle`, #EDE-49: the shell's overlays, no
fallback without one); **Print** saves `~/Pictures/Screenshots/Screenshot
<date>.png`; **Ctrl+Alt+T** opens the terminal; the **volume, microphone
and brightness keys** change the level (WirePlumber's `wpctl`, sysfs or
`brightnessctl`) and show the OSD; play/next/previous go to `playerctl`.
With no shell listening (dead, not started) the compositor falls back:
Alt+Tab cycles focus itself, most recent first, and the media keys reach
the app. `exponential-ctl key <code> --bindings` sends a key as the person's (the
root grant only, on the person's desk alone), which is how the goldens and an agent in the VM drive
them.

```bash
apps/ede/scripts/ede-dev.sh                   # nested in the desktop around it: compositor + supervisor + shell
apps/ede/scripts/ede-dev.sh --headless 1280x720
S=<the socket ede-dev.sh printed>             # never the one you inherited
WAYLAND_DISPLAY=$S target/debug/exponential-ctl capture --png /tmp/panel.png --expect-drawn
WAYLAND_DISPLAY=$S target/debug/exponential-ctl pointer 40 20 --click   # the menu
```

**`exponential-ctl` is for your own nested or headless compositor, the VM
and CI, never a person's live desktop.** On a dev box the `$WAYLAND_DISPLAY`
you inherited is the person's compositor (often `wayland-1` as well), and
every ctl process puts "Allow?" on their screen. An agent drives a person's
desktop and its agent spaces through the daemon they already allowed
(Computer Use); a test or lane job runs without the inherited display
variables.

The M0 demo (#EDE-1), in the `ubuntu-wayland` VM: edit the scratch
directory's `taskbar.express` and the taskbar redraws within the watcher's
debounce; break it and `exponential-ui check` says why while the last good version
stays on screen; `git -C <dir> log` shows `Edit taskbar.express` commits after
the factory ones. `exponential-shell --windowed` opens normal windows instead
(macOS, any desktop); `--popup` opens every popup document right away and
`--exit-after <ms>` quits, for the headless check.

### The login's account (#EDE-226)

One Exponential account per eDE login. The shell signs in and out; the
HOLDER keeps the account's install, its keys, the device and the coding
sessions (its data directory, `~/.local/share/exponential`, unchanged).

### The app as a component (#EDE-227)

The holder is `exponential-app`, in the package: the desktop app's `ui`
crate behind a thin `main` (`apps/desktop/crates/app`, `Mode::Component`),
built from the desktop workspace as `exponential-shell` is. No AppImage is
needed any more.

- **Started by the compositor** as one of its helpers (`[session] helpers =
  "compositor"`), in a scope of its own, and again when it ends; it is the
  compositor's child, so the root token from it is root's with no consent
  prompt. With `helpers = "units"`, `exponential-device.service` runs it
  (`exponential-session --device`). It starts without a window.
- **eDE mode** (`ui::ede_component`): no login or onboarding (signed out, a
  window offers the shell's Connect), no title bar or frame of its own (its
  windows ask for server-side decorations: eDE's frame), no rail (the shell
  links into it), no updater (it updates with the package; it follows
  `CLIENT_MIN_VERSION_DESKTOP`, `.github/workflows/README.md`).
- **The session bus** (`api::bus`): `exp-desktop.bus` beside the link socket
  in the data directory, request and reply, JSON lines, both ends checked by
  peer credentials (same user). The shell's links come as `open` with a
  launch token it minted for the press, which the component hands to
  xdg-activation, so the window the link lands in comes to the front; Sign
  out, Approve and Remove come as `holder`. The link socket stays for
  releases that only know it, for links only: a holder command on it is
  refused (#EDE-375).
- **Who may ask (#EDE-375):** the shell's requests (pages, their events,
  `search`, `ask`, `stop`, `answer`, `voice-act`, the feeds, windows and
  voice tray, the holder's Sign out, Approve and Remove) go only over a
  socket pair the compositor brokers between the shell and the app
  (#EDE-375 (i)). Before it, any process of the person's uid outside a
  space could send them; now the shell is told only by the compositor's
  pair, and the bus serves none of them: on the socket file the component
  answers `hello`, `open` and `handover` and nothing else. The app the compositor started takes the channel it
  was started with first (close-on-exec), refuses ptrace after its first
  Wayland and control round trips, and only then sends `holder_register`
  on that channel (once per channel; refused while
  `kernel.yama.ptrace_scope` is 0, and the shell's holder pages then say
  why). The shell asks `holder_pair` on the channel its supervisor opened
  for this start, the only one the compositor marks: it gets its end in the
  reply, the app gets its own as `holder.peer`; each pair is a new
  generation, the app serves only the newest, and after a pair ends the
  shell pairs again on `holder.ready`. Over the pair each request is a
  connection of its own the app hands back (`SCM_RIGHTS`, close-on-exec);
  neither end asks the pair's credentials. Holder commands on the link
  socket are refused. **Units mode** (`[session] helpers = "units"`,
  `exponential-device.service`): no channel, no pair; the bus serves the
  shell by uid there and root's policy names eDE's binaries by file (the
  named residual).
  The installed supervisor starts the shell on exact names
  (`process::shell_env`: the session's, the compositor's hand-over, the
  locale), a fixed `PATH`, the default XDG search folders, an XDG base
  folder only at its default, `XDG_RUNTIME_DIR` the login's own
  `/run/user/<uid>` (its owner, 0700; without one, the given folder under
  the same rule; never a `/tmp` fallback) and the session bus only at
  `$XDG_RUNTIME_DIR/bus`; no `EDE_*`/`EXP_*` switch of the person's
  reaches it. The rest goes to the apps it launches (`EDE_PERSON_ENV`).
- **Migration:** nothing moves (same data directory: same install, same
  device row). A standalone app started while the component runs hands its
  link over the bus and exits; one that runs when the component starts is
  asked to hand the login over (`handover`) and quits, an older one is
  waited for.

- **Sign in:** `connect.express`, shown at the first login with no account
  (`connect-shown` beside `compositor.toml` says it was) and from Settings,
  the switcher and the app's login (`exponential-shell-connect.sock`). The
  app is the `exponential://` handler where it is installed (the only one: a
  second makes the portal ask a snap browser's person) and hands a sign-in's
  return on to the shell; without the app the shell is, on this desktop alone
  (`~/.config/exponential-mimeapps.list`).
- **Everyone follows** `accounts.json` and the token files: the shell, the app
  and the CLI daemon watch them (`api::AuthStore::watch`), no restart.
- **Sign out** (Settings, Account; the app's own is the same): the holder ends
  the runs, revokes its install (and the CLI daemon's), ends the session and
  removes the token, the keys and its stores; the shell removes its own sync
  store and moves to Local. No holder: the shell does it.
- **Install approval** (`install-trust.json`): the holder writes what its pin
  store yields to `accounts/<id>/install-state.json` (0600); the shell draws it
  in Needs you, Connect and Settings. Approve / Remove go to the holder's
  socket with the code the person compared; it acts only on a row of its own
  with that code. No `exponential://` link is such a command
  (`api::holder`).
- **Lock:** only the lock client's surfaces are drawn, so no notification
  shows; the account, the sessions and the spaces go on. No call rings on a
  desktop today (a ring is a phone's call to an agent this desktop speaks
  for), so there is none to answer on the lock.
- **Log out of eDE:** the device unit stops; the next login's holder claims
  its sessions again.

## Run it nested (Cinnamon/X11)

```bash
cd apps/ede
cargo run -- -- gnome-calculator     # anything after `--` starts inside eDE
cargo run -- -- xterm                # X11 apps run through Xwayland
WAYLAND_DISPLAY=wayland-1 xed        # or point a client at the socket it logs
```

Driving it with `xdotool` on the live desktop sends keys to whatever window
is focused there, not necessarily eDE: script input against a private
`Xvfb :77` (Mesa EGL: `__EGL_VENDOR_LIBRARY_FILENAMES=/usr/share/glvnd/egl_vendor.d/50_mesa.json`).
Photograph it only with `scripts/lanes/capture.sh :77 <out.png>` (#EXP-2022),
which refuses the live display.

## Tier A: frames, the recovery screen, the restore hotkey (#EDE-16)

What the compositor draws itself, without gpui, from colour tokens only,
never agent-editable (`crates/ede-compositor/src/{text,frames,recovery}.rs`):

- **Window frames**: a client that leaves decorations to the compositor
  (xdg-decoration, or an X11 window without its own per its Motif hints)
  gets a 36 px title bar: the title, maximize and close, a draggable bar
  (double-click maximizes), a 6 px resize band around the window (an X11
  window's too; one drawing its own chrome, Steam, resizes and moves through
  `_NET_WM_MOVERESIZE`, #EDE-222). The frame
  stays when maximized or tiled, goes when fullscreen. A client that
  insists on its own decorations (GTK 4, libadwaita) keeps them.
- **Recovery screen**: while the shell is not subscribed to ede-protocol
  (never within 20 s of start, or gone for 8 s) every output shows what to
  do: Super+Shift+R, Ctrl+Alt+T (the compositor opens the terminal itself
  then), Super+Shift+E. Not drawn while a sealed prompt is up (it would
  cover what the prompt asks about, #EDE-316).
- **Super+Shift+R**: `exponential-ui reset` (every factory document back, as
  commits; the person's edits stay in the history) and `systemctl --user
  restart exponential-shell.service`; `EDE_RESTORE_COMMAND` replaces the command.
  It needs nothing from the shell.
- Fallback focus cycling (Alt+Tab without a shell) is in [Hotkeys](#hotkeys-ede-12).
- The consent shield and the takeover banner wait for the agent spaces (M2).

## System Settings (#EDE-14, #EDE-47, #EDE-273)

`settings.express`, a shell document like the rest (editable, in the
history), is Mint's cinnamon-settings (#EDE-241): ONE normal window of the
shell, a `window` surface (`surface.json`: a toplevel with eDE's frame, the
app id `at.exponential.settings` the start menu's own System Settings entry
names, so the taskbar gives it its button), a single instance (asked again,
it comes to the front; closed from its frame, the next open starts on the
grid). The grid: Cinnamon's categories Appearance, Preferences, Hardware,
then Exponential and Administration, every module an icon tile; the search
in the header filters them live by name and keywords (Cinnamon's substring
rule), Enter opens the first. A module opens in the same window with the
back button (Alt+Left too), its name in the header and as the window's
title; its page is a centred column of framed groups. The catalogue (ids,
Cinnamon's names, icons, keywords, `module | later | launch`), the grid and
the navigation are uicore's `packages/uicore/fixtures/system-settings.json`
(`uicore_model::settings`, `settingsGrid` / `settingsNavigate`); the shell
(`crates/ede-shell/src/system_settings.rs`) keeps the window's place, feeds
`/settings` and takes `ede_settings_nav {action: open|back|query|submit|link}`.
`~/settings/<module>` (the start menu's search, an applet's link, the panel
menu; an old page id like `datetime` through the fixture's `aliases`) opens
a module directly. A later module is listed and its page says it is not on
this desktop yet; Administration's modules and Printers launch Mint's own
tools (`driver-manager`, `gufw`, `lightdm-settings`, `mintsources`,
`cinnamon-settings-users`, `system-config-printer`), a missing one says it
is not installed. Pages bind what the shell feeds: `/services/<domain>`
(#EDE-13), `/outputs`, `/config`, `/user`, `/shell`, `/date` and `/pages`
(the shell's own: `crates/ede-shell/src/settings_pages.rs` reads the
layouts, the time zone, the autostart entries, the mime defaults,
`[windows]`); a control is two-way bound and calls `ede_service {domain,
action, args}`, `ede_output`, `ede_config {theme}` or `ede_settings {page,
key, value}` (the one host function for the shell's pages: `[keyboard]` and
`[windows]` in `compositor.toml` + a reload, timedated's
`SetNTP`/`SetTimezone` over the system bus, the user's autostart override
with `Hidden`, `xdg-mime default`). What polkit guards (Date & Time, the
Power page's and the start menu's power, the other services' actions) runs
off the UI thread on calls that allow interactive authorization, so the
person's polkit agent asks instead of the daemon refusing; a refusal (a
cancelled prompt, the wrong password) is the failed action's toast
(#EDE-182). A setting the machine cannot apply yet (the pointer options,
the workspace count and wrap-around, the 24-hour clock) is a read-only
value row, never a dead control; #EDE-275: the Exponential category's Account, This Device, Agents,
Computer Use and Voice are the holder's own settings pages: a tile opens
the holder's window over the session bus (`open {link: ~/settings/…}` or
`page {key: device:}`, with the press's activation token), one
implementation of those pages, as Cinnamon's tiles that are tools of
their own; signed out, the module's page in the window asks to Connect
Exponential. The holder hands a settings link's section to the window
that shows Settings (the one holding it, or the one opened for it), and
the shell brings its own settings window forward through the compositor
(a single instance raised without a token would only ask for attention). Share Desktop (the Local desktop's Share as a team…) stays
the shell's own module. #EDE-274: a module with pages (Sound, Windows, Keyboard) has
cinnamon-settings' stack switcher in the header (`tab`); on the grid the
keyboard is in the search (the window opening, Back, Alt+Left). Themes
and Font Selection pick the bridge's GTK, icon and cursor themes and fonts
(`[theme]` + `exponential-theme sync`), Hot Corners writes `[hot_corners]`,
Screensaver `[idle] lock_after` and `[lock] on_suspend` (`ede_settings
{page: hotcorners|screensaver}`), General holds the scaling switches;
Backgrounds and Panel are read-only rows of what eDE does, Privacy too but
for the CLI's screen permission (#EDE-327, `ede_screen_permission`, below); Users
and Groups without Mint's tool is the Users list with Manage users. The
goldens never start a Mint tool (none counts as installed under the demo).
`EDE_SHELL_SETTINGS_PAGE=<module>` under `EDE_SHELL_DEMO` opens a
golden on that module (the goldens `ede-settings`, `ede-settings-module`,
`ede-settings-share`).

## The portal: `xdg-desktop-portal-exponential` (#EDE-15)

`crates/ede-portal`, the xdg-desktop-portal backend the frontend routes
ScreenCast, Screenshot, RemoteDesktop, GlobalShortcuts and Settings to
(`exponential-portals.conf`; the GTK backend keeps the file chooser and the rest),
D-Bus activated in the session (`xdg-desktop-portal-exponential.service`). Every
call is an ede-protocol call under a grant minted for the portal
(`capture`, `input:person`, `ui`), never the root token. A ScreenCast is
a PipeWire node fed by captures polled at the stream's rate with `since`:
when nothing was presented the compositor answers `unchanged` and draws
nothing; the GPU (dmabuf) path for udev is still to come. What to share
is the sealed chooser `exponential-sealed share` (`[screencast] chooser` in
`~/.config/exponential-desktop/portal.toml` replaces it): screens and windows to pick,
the remote-control switch, Share or Cancel; remote control is never
granted silently (the switch, or `[remote_desktop] allow`). A restored
share (an app's restore token) shows the chooser too, its last picks
selected: one click shares again, and restore data alone never shares
(#EDE-172). Global
shortcuts follow the XDG spec (`CTRL+SHIFT+a`), never take a plain key or
a compositor binding, never fire on the lock or a protected surface.
Settings serves `org.freedesktop.appearance` (dark, the accent). Tests
run a private dbus-daemon, a private PipeWire and a headless compositor.

## Services: `exponential-services` (#EDE-13)

One service per domain over the daemons the distribution runs, each with
two faces on one registry (`crates/ede-services`): `network`
(NetworkManager: state, devices, Wi-Fi access points, `wired` = the
ethernet devices `[{path, interface, state, connection}]`, `vpn` = the
saved VPN and WireGuard connections `[{id, name, type, active}]`,
`wifiEnabled`, `wiredConnected`; connect, disconnect, `wifi_enable {on}`,
`wired_enable {on}`, `vpn_connect {id}`, `vpn_disconnect {id}`), `sound`
(PipeWire through `wpctl`: default sink and source, volumes, mutes,
`sinks` and `sources` `[{id, name, volume, muted, default}]`, `streams` =
the playback streams of the mixer `[{id, app, name, volume, muted}]`
(#EDE-43); set, mute, `set_default {id}`, `set_default_source {id}`,
`set_stream_volume {id, percent}`, `mute_stream {id, on}`), `media`
(MPRIS players on the session bus: `players: [{name, identity, status
(playing|paused|stopped), title, artist, album, artUrl, position, length
(seconds), canGoNext, canGoPrevious, canSeek}]`, `active` = the first
playing one else the first, none = an empty list; `play_pause`, `next`,
`previous`, `stop` and `seek {position}` take an optional `name`, unset =
the active player), `bluetooth` (BlueZ: adapters, devices, `powered`,
`discovering`; power, connect, disconnect, discover), `power` (UPower
`battery: {present, percent, state (charging|discharging|full|empty|
unknown), timeText}` and `batteryText` (`85% · 2:10 left`),
power-profiles-daemon profile, logind: suspend, hibernate, reboot, power
off), `disks` (udisks2: drives, filesystems; mount, unmount), `updates`
(apt: upgradable packages; refresh, upgrade through `pkexec`), `firmware`
(fwupd), `about` (host, OS, kernel, CPU, memory). A missing daemon gives
`{available: false, reason}`, so a page can say so.

- **Data source**: ede-protocol framing, `list`, `get {domain}`, `call
  {domain, action, args}`, `subscribe` (`services.changed` per domain
  whose snapshot moved, polled every 2 s). The shell feeds every document
  `/services/<domain>`; the settings pages (#EDE-14) bind it.
  `exponential-services get sound` and `exponential-services call sound
  set_volume '{"percent": 40}'` run in the command's own process (the
  daemon would run them with the same power).
- **Its connections** (#EDE-172 P13): with `[session] helpers =
  "compositor"` the compositor runs `exponential-services serve` with its
  intake at fd 3 and no socket path: a connection is asked for on a
  channel (`open_services {capabilities}`, no more than the grant holds,
  never for computer use or a space), the compositor hands the daemon its
  end with those capabilities, and its `call` holds exactly them (the
  shell's root channel asks with all of them). With `helpers = "units"`
  (as before eDE's flip; in a real session only from root's `control.toml`), `exponential-services.service` serves
  `$XDG_RUNTIME_DIR/exponential-desktop/services.sock`: every capability
  to any process of the person.
- **MCP face**: eMCP's loopback server (`exponential-services tools` lists them:
  `<domain>_get` and `<domain>_<action>`), each action gated by the eCore
  capability its description names (`ui` for sound and media, `system`
  for the rest; `crates/ede-services/tests/tools.rs` pins the list), a
  refusal answered as `isError` content, and an `mcp_calls`-shaped row per
  call in `$XDG_STATE_HOME/exponential-desktop/mcp-audit.jsonl`
  (audit.json's columns, the canonical `args_hash`). #EDE-172: `grant`
  (a bearer over the socket) is gone and `serve` does not start it; it
  waits for a way agents reach it that is not a bearer.

## Secrets: `exponential-secrets` (#EDE-316)

The secret manager's process (crate `ede-secrets-service`) and the
`secrets` domain of `exponential-services`, the data source the Keys
window will bind. **Off by default, and no agent reaches it.**

- **Turning it on** (by hand, nothing turns it on for you):
  `[secrets] enabled = true` in `~/.config/exponential-desktop/compositor.toml`,
  then log out and in (the compositor reads it at its start). The sync
  keeper stays off and looks after no file until the person adds a KeePass
  file and turns the keeper on (the domain's `add_file`, `set_keeper`);
  backups go to `$XDG_STATE_HOME/exponential-desktop/secrets/backups/`
  unless `set_backup_dir` names another folder outside the synced ones.
  **Limit:** the switch lives in the person's own `compositor.toml`, which
  any of their processes can edit. That gains an agent nothing today (no
  agent surface exists); before agents can ask, switching the secret
  manager on is confirmed once on the sealed prompt or lives in root's
  policy file (next slice).
- **No unit; a helper of the compositor.** The process is not a systemd
  unit and binds no socket: with `[secrets] enabled = true` the compositor
  starts `exponential-secrets serve` as a helper of its own (before the
  services daemon; in a scope of its own, started again when it ends) with
  its control channel at fd 3 (a bound child grant named
  `exponential-secrets`, holding no capability, used for nothing but the
  sealed prompt: `open_secret_prompt` answers that channel only, #253) and
  a link intake at fd 5 (`EDE_SECRETS_LINK_FD`). The services daemon gets a
  link intake at fd 5 too; whenever either starts, the compositor makes a
  socket pair and hands one end to each: the `secrets` domain's only way
  in. Exactly what the process checks before it opens anything in its
  state folder: it holds its parent by a pidfd; both descriptors, and
  every link later, must have been made by that parent as the same user
  (`SO_PEERCRED`); `helper_hello` on the control channel, which a
  compositor answers only on the channel it started one of its helpers
  with, must name `exponential-secrets` and this process's pid; after that
  answer the parent must still be running and still its parent. What
  remains: this proves the parent is A compositor of eDE that started it
  as its helper, not THE session's. A process of the same user can start
  a genuine compositor of its own (nested or headless) with its own
  `compositor.toml` and state folder, and that one's helper passes every
  check (design section 9); so this is no proof against the person's own
  user, only against a process that merely hands over plausible
  descriptors. The parent's executable is not checked: the compositor
  refuses ptrace (`PR_SET_DUMPABLE 0`), so its `/proc/<pid>/exe` is closed
  to its own children too. Its environment is an
  allow list (`HOME`, `XDG_CONFIG_HOME`, `XDG_RUNTIME_DIR`, the session
  bus) plus the state folder and `compositor.toml` the compositor resolved
  (`EDE_SECRETS_STATE_DIR`, `EDE_SECRETS_CONFIG`); its log filter is fixed
  in code. It refuses ptrace
  (`PR_SET_DUMPABLE 0`), writes no core dump, ends with the compositor,
  clears the environment of what it starts (`keepassxc-cli`), and logs
  action names only, never a request body. Started by hand (or by a unit)
  it finds no channel and ends.
- **Who may call it:** only connections the compositor handed the services
  daemon marked as the person's (`Handed::person`): asked on the channel
  of the shell helper it started itself, or on a channel that helper
  opened on its own grant. Known by connection, never by session name: a
  consented `exponential-ctl` or a binary named in root's `control.toml`
  holds the root grant too and is refused. The daemon trusts every
  message its intakes deliver because only the compositor holds their
  other ends. The domain is
  person-only (`Service::person_only`): absent from `exponential-services
  list/get/call` (the command line), from `services.sock` (`helpers =
  "units"`), from the MCP face (`tests/tools.rs` fails if a secrets tool
  appears there); another session's `get`/`call` is refused and logged, and
  its subscribers never hear `secrets` events. The process builds no
  consumer but `person`. Inside the shell (whose connection carries the
  mark) only its built-in documents reach the domain: `ede_service` for
  `secrets` and the snapshot (fed at `/personOnly/secrets`, never under
  `/services`) are refused, logged, for every document but `keys` and
  `applet-secrets` (neither exists yet), and for those too unless the
  loaded document compiles to exactly the factory copy compiled into the
  shell: an edited or overridden copy (by the person, or by the desktop's
  agent through `shell_edit`) counts as edited.
- **State:** `$XDG_STATE_HOME/exponential-desktop/secrets/` (0700, files
  0600): the log (`log/secrets-audit-YYYY-MM.jsonl`; the process is its one
  writer and holds a lock on it, the Keys window reads it only through the
  process), the log's head in `head/` (outside `log/`, so a cut log shows
  at the next start), `grants.json`, `settings.json`, `keeper.json`. Any
  process of the person can still edit them; they move out of reach with
  the phase-4 sandbox.
  KeePassXC's associations live in the keyring (Secret Service), never in a
  file; the KeePassXC adapter is only built while the service is on and
  KeePassXC's browser socket exists.
- **Snapshot** (`/services/secrets`, metadata only): `enabled`, `backends`
  `[{id, kind, name, file, state (missing|notRunning|locked|open|needsAttention), reason (association|setting|version|other), error}]`,
  `files` `[{path, state, conflicts {count, copies [{name, stamp, device}]}, lastBackup {dir, created, keptUntil}, lastMerge {at, phase, error, backup, dryRun, merged [{source, report {added, changedBoth, returned, unparsed}}]}, merging}]`,
  `keeper {enabled, backupDir, backupDirChosen, retentionDays, tool}`,
  `grants` (each with `field` and `expires`), `settings [{scope, setting}]`,
  `pending` (open prompts), `lastAnswer`, `log` (the last 50 lines),
  `logState` (`ok`, or `needsAttention` once the log refused a line: no
  further line is written until the process starts again),
  `checks [{id, state (pass|fail|notChecked), detail, file?}]` (KeePassXC's
  own settings are `notChecked`: its config file is never read), `prompt {available}`.
- **Actions** (person-only, `system`): `add_file`, `remove_file`,
  `set_backup_dir`, `set_keeper`, `merge` (the password comes only from the
  sealed prompt: until it is wired every merge answers "prompt not
  available"), `screen_locked` (the shell reports the lock: `once` and
  `session` grants and open prompts end; the policy also sweeps every 30 s
  on the boot-time clock, and a jump of more than 10 minutes, a suspend
  included, ends them too), `revoke`, `set_never`, `request_change` (answers the ticket),
  `confirm_change` (the sealed prompt again).

### Provider actions in the policy (#EXP-2791, the secrets half)

`ede_secrets::policy` (`src/policy/act.rs`, fixture
`packages/ede/fixtures/secrets-act.json`) decides whether an agent (or the
person) may run one EFFECT op of a provider package: `decide_act`,
`approve_act` (the sealed prompt's proof), `confirm_act` (the second check,
right before the call). This is a library API only. Nothing calls it yet:
the mount that will call it is #EXP-2791's other half. No agent gets
anything from this change.

- **Scope.** A grant covers one provider (package id AND content hash),
  one op and one destination (kind + exact id). "Send, to anyone" cannot
  be one grant. An op with no destination is only ever allowed once.
- **Lifetimes.** Agents get `once` or `session`, held in the broker's
  memory only. A `session` grant is held by the session tree's root, so the
  sessions it starts use it too. It ends with the tree, at a screen lock,
  or after at most 8 hours (`SESSION_TTL`). No standing action grant exists, so none can be planted
  in a file an agent's shell can write (#EDE-145). Choosing standing for an
  agent is refused `standing_for_agent`. The person is always asked and
  only ever allowed once. Apps are refused (`not_for_apps`).
- **Per call.** Sending to other people, paying and deleting (the one list,
  `ActClass::CONFIRM_PER_CALL` = the fixture's `classes.confirmPerCall`),
  any call to a room or a person whatever its class
  (`TargetKind::CONFIRM_PER_CALL`, `classes.confirmPerCallDestinations`),
  and any op that declares no class, are confirmed per call when an agent
  calls them, also under a session grant. An allowance the mount will not
  use goes back through `release_act` (a `once` ends at once). The prompt shows the call's real
  content as the mount will send it, and `confirm_act` refuses other bytes
  (`arguments_changed`). Nothing is allowed unseen. A text that would be
  shortened, a list over 32 items, and a list or object shown only as its
  kind and size are refused (`arguments_too_large`). Lists are shown item
  by item, each marked "Item i of n" so a list never looks like lines of a
  text, and objects field by field (one level; one key twice is refused). **What is not shown:**
  attachments (bytes) appear only as their size, marked "An attachment
  you cannot see here". Outside these classes the prompt may shorten
  content, since a session grant covers later calls anyway. An `other` op
  shows the claim the person relies on: "The app says this neither sends
  to people, pays nor deletes". One setting, `CONFIRM_IRREVERSIBLE_PER_CALL`
  (default `true`, approved by the coordinator and provisionally by
  Danny's Assistant, confirmed by Danny at the UI review), is the one line
  to change for the other answer.
- **Labels are facts.** The `untrusted:<provider>` labels a tree holds go
  onto the prompt as one fixed fact line ("Messages it has read in these
  apps can steer it") and into every log line. They never change allow,
  ask or deny. A tree can never be shown clean: every agent has Bash and
  the web outside our choke points.
- **The prompt** (`sealed::act_view`) composes its sentences from fixed
  words (`sealed::act_words`). Every name a package or an agent gave (the
  app, the action, the destination's label, the session's title, the apps
  it has read) is on a labelled line of its own, escaped and marked when
  it fails the display rule. The digest covers all of it plus the
  arguments' SHA-256, so an answer cannot be replayed for another
  destination or other arguments. `exponential-sealed secret` draws it
  through the same card as a secret use.
- **What this protects:** it keeps a provider's own effect ops from being
  the easy path for text an agent has read. It also shows the person the
  consequential calls with their real content.
- **What it does not protect:** an agent that wants to send out what it
  read can still do so through Bash, the web or a commit (#EXP-2821,
  reader sessions). For GUI wrappers, an agent that goes for the wrapped
  app's profile files reaches the login around the mount (#EDE-145).
- **What the mount must guarantee** (the policy cannot check either):
  1. the rendering and `arguments.sha256` describe the very bytes the
     call sends, and the sha it passes to `confirm_act` is over the bytes
     it is about to send;
  2. the destination id is where the call really goes, and for a
     `sends_to_people` op it names everyone the call reaches (recipients
     in another parameter must be in the shown content, or the op has no
     single destination and is declared `none`).
- **Known limits:** look-alike letters in destination ids (another
  script's "a") are shown as they are, and only characters the display
  rule refuses are refused. Numbers and booleans are shown as their text
  (`true` and `"true"` look alike; the hash binds the real bytes). An
  `other` op may be shown shortened: that rests on the package's
  declaration, which the prompt states. A refusal's own audit line is best effort: the
  call is refused even when its line could not be written.
- **Secret uses ask again after outside text** (`packages/ede/fixtures/secrets-reask.json`):
  `decide` and `confirm_use` take the labels the agent's tree holds (from
  the channel). A session holding a label rides a grant only when every
  label it holds was held when the grant was made. Otherwise the person is
  asked again, for logins, one-time codes, fills, signatures and passkeys
  alike, and the prompt says which apps it has read. "Always allow" (made
  in Keys, under no label) covers only trees that hold no label. Labels only
  ever make the policy ask more; a read between the decision and the use
  refuses it (`read_since_granted`). **What a label is:** only the
  provider mount's record that the tree was handed a provider's result. Text
  read by Bash, curl, WebFetch, an MCP answer, any other tool result, a
  repository file or a subagent's web read records no label, and until
  #EDE-145 the label store is writable by the agent's own shell. No label
  never means a clean tree: the rule asks more when it knows, and today it
  knows little. **What this does not do:** it does not take back a value
  handed over before the read.

## Tier B: `exponential-sealed` (#EDE-17)

The surfaces a document on disk must never be: compiled into
`exponential-sealed` (`apps/ede/sealed/*.json`, a second binary of the shell
workspace, drawn with the same gpui + eui-gpui and tokens), each a
full-screen overlay with the keyboard to itself. A surface is protected
(black in captures, never driven, no input method) only when it comes from
a Wayland connection the compositor made for a process it started itself
(#EDE-322); which executable runs gives nothing, and a copy started by hand
(or under `LD_PRELOAD`) shows nothing and exits 3; the lock client and the
polkit agent ask the compositor first (`helper_hello`, answered only on
the channel the compositor started them with, or for the lock started with
its grant on stdin, on that grant from the lock client's own process) and
draw nothing and exit 3 when it does not name them (review K3: a forged
`WAYLAND_SOCKET`, `EDE_TOKEN_FD` or a self-minted grant's channel; the
session stays locked and the compositor starts its own). While any of them
is up the bindings path is refused, and the compositor's own key bindings
(workspaces, Super+L, Alt+Tab, global shortcuts, a space's keys) run for
no key of any keyboard: VT switching alone, as under the lock. A consent,
a share chooser or a secret prompt open when the lock begins is closed,
declined. A screen reader reads every one (AccessKit's
tree on the session's accessibility bus: roles, labels, the focused field,
never a password's text) but nothing on that bus acts on one: focus,
press and set-value requests are dropped (`gpui-pre-linux`'s
`refuse_accessibility_actions`). A prompt answered by typing a password
(the lock, polkit, the secret password prompt) works from the keyboard
alone: type, Enter. A prompt answered by a press alone (consent, the share
chooser, the secret approval) takes the person's click into the card, or
their own keyboard (review K2, one guard for the three, `keys.rs`):
nothing is focused when it appears; the keyboard counts only after it was
quiet for a second once the prompt showed (no press, release, repeat or
modifier change; any key restarts the second; a key held as it appeared
never counts, except one held unchanged for 5 s: a stuck key's repeats
are ignored, so the keyboard path never goes dead); then their Tab and
Shift+Tab move the focus without wrapping (the declining button first,
the widest choice last; Shift+Tab from nothing lands on the declining
button; the read-only tree says which is focused). Once armed, any key but
Tab, Shift+Tab and an answering Enter (a letter, a repeat, an Enter too
soon) clears the focus and disarms: a fresh quiet second is needed. A
fresh plain Enter (or the keypad's, no modifier, no repeat) presses an
allowing button only as the NEXT key after the release of the Tab that
reached it, at least half a second after that Tab; and every Tab since
arming comes at least half a second after the one before it (the focus
rests on each stop; a quicker Tab disarms, so a shell's quick Tab Tab never
reaches an Enter); Enter on the
declining button declines at once; Space never presses, Escape refuses.
After any press prompt ended without a yes (declined, timed out, closed)
EVERY asker's next press prompt on the seat is refused for 3 s (busy;
two askers alternating would dodge a per-asker wait), and after a yes the
same asker's next for 1 s. Each asker has at most four open; the
compositor's own consent always has its place. The share chooser is
raised by root, the portal the compositor started, or (helpers in units)
the portal its unit runs: the installed root-owned
`xdg-desktop-portal-exponential` by its process's file, in the cgroup of
`xdg-desktop-portal-exponential.service` under the person's user manager
(a copy started by hand runs in its starter's scope), not traced, not
started with `LD_PRELOAD`/`LD_AUDIT`, and mapping no code but root-owned
files; never by the name a grant bears. What this does not stop, as for
the genuine app: a process of the person's moving another into the unit's
cgroup (the user manager delegates its subtree to them) together with
starting the genuine, untampered binary there. The chooser's app name and
id are the caller's claim, in every mode: the portal backend's interfaces
are on the person's session bus, so any process of the person's can ask
for a share under any name. What protects the person is that the chooser
shows what would be shared, and only their own press shares it. Consent's and the chooser's texts pass the secret prompt's
display rule (`shown_text`: U+2028, the bidi overrides and the other unsafe
characters shown as codes; a title cut at 128 characters, a consent's body
at 600); their buttons' labels are fixed; the header and the actions stay
on screen while the rest scrolls. Only the
person's hardware reaches it (never the accessibility bus, the bindings
path or a virtual device, below): someone whose only keyboard is virtual
still needs the pointer there. Every one starts with an allow-listed
environment (`LANG`, `LC_ALL`, `LC_CTYPE`, `XDG_RUNTIME_DIR`, the Vulkan
pins, the display and the session bus for the read-only tree; the lock
its pinned clock, polkit its logind session): `RUST_LOG`, crash
reporting's DSN, `LD_*` and the person's configuration reach none, their
log filter is fixed in code, and the lock and polkit write no crash dumps:

- **Lock** (`exponential-sealed lock`): with no `[lock] command` the compositor
  starts it on Super+L, idle, suspend, `loginctl lock-session` and the
  `lock` op (Lock in the start menu); while locked only that process's
  surfaces show (black until one arrives), only they get input, bindings
  are off except VT switching. The password goes to PAM inside the binary
  (`libpam.so.0` opened at run time; service `ede` when `/etc/pam.d/exponential-desktop`
  exists, else `login`), and the session opens only through the `unlock`
  op with the grant the compositor minted for that process, handed over
  its stdin (`EDE_TOKEN_FD`), never its environment. A lock client that
  dies or shows nothing keeps the session locked and is started again;
  when its display goes away the prompt moves to the next one.
  `swaylock` still works through `[lock] command` (ext-session-lock).
- **polkit** (`exponential-sealed polkit`): the session's authentication
  agent, always a helper the compositor starts (#EDE-322): in
  `helpers = "compositor"` (the default) with the others, and in
  `helpers = "units"` (only where root's policy file selects it) as the one
  helper the compositor still starts; `exponential-polkit-agent.service`'s
  copy finds no channel, exits 3 and is not restarted; polkitd's request opens the prompt, the
  password goes to `polkit-agent-helper-1`. A request whose subject or
  caller belongs to an agent space is refused before anything maps (#EDE-127:
  no prompt, the person's keyboard stays where it is, the space's command
  fails; journal: `refused a polkit request from agent space N: <action>`).
  Whose a process is: its cgroup first (#EDE-138: a scope of a space's
  systemd slice, which a process keeps when it starts a session of its own
  with an empty environment and lets its parent die), then its environment
  or an ancestor's naming the space's directory, else the compositor's
  `space_of_process` (what it launched into the space, that launch's
  process group, the space's socket's clients).
  Everything else of the user is one of two kinds (#EDE-143). A process in
  the person's login session (the compositor's own cgroup, root's, which
  no space's process gets back into) gets the prompt as always: it takes
  the keyboard. A process anywhere else gets a prompt that shows WITHOUT
  taking the keyboard and names it ("Asked by <command line> (process
  N)"): the person's user services, snaps, Flatpaks, a coding session's
  shell, or any other process outside the login session. The
  person clicks into the prompt to type. While a space has launches
  outside systemd scopes (no user manager), they are in the session's
  cgroup too, so every request is of the second kind. The second kind
  exists only while an agent space does (one is open, a closed one's slice
  is still stopping, or a launch of one is alive): with no space, before
  the first and after the last one closed, every prompt takes the keyboard
  as before #EDE-143.
- **Consent** (`exponential-sealed consent`): a question to the person for
  an agent's privileged action, Allow or Don't allow. #EDE-322: on the
  secret prompts' mechanism; the compositor starts it for its own consent
  (the root token's gate) and on `open_sealed_prompt {"prompt": "consent"}`
  from a root principal holding the shell's grant (the shell's edits), and
  hands the asker its end of a socket pair: the request is a
  `ede_protocol::prompt::Consent` frame, the answer `allow` or `deny`.
  Allow counts only once armed, and only from the person's click into the
  card or their Enter on a focus their own Tab moved; Escape denies. The share chooser
  (`share`) is raised the same way by the portal (`"prompt": "share"`); a
  `[screencast] chooser` of the person's runs as their command, unsealed.
- **Secret prompts** (`exponential-sealed secret`, #EDE-316; `sealed/secret.json`,
  `sealed/secret-password.json`): the secret manager's approval and the sync
  keeper's password prompt. Nothing starts them yet.
  - **What it shows is the policy's prompt** (`ede_secrets::sealed`, one
    definition with the broker, and only one it makes: a request the policy
    never asks, digest or not, is refused, `ShownPrompt::well_formed`): who
    asks, always as its kind in our words (Agent session with its id, App,
    You, Keys for a change), never a name it chose (an app's own name and
    hash are labelled lines), what (a sentence the binary composes from the
    operation), the item with its folder and backend, a fill's field and
    the space and window it types into as the COMPOSITOR knows them
    (`secret_fill_target`, the open prompt's own call: the window's title
    labelled as set by the app, its app id on its own line, each cut at the
    cap and marked), the data a
    signature covers, where it goes, and "The agent / app will be able to
    read this value / one current code". Buttons = the policy's choices:
    Deny · Allow once · Allow for this session (agent sessions) · Allow
    always (apps); a change Refuse · Accept. Every name is the policy's own
    escaped text in a paragraph of its own, isolated left to right; a text
    that fails the display rule or its cap is refused (exit 4), never cut.
    The header and the footer (where it goes, what can be read, the
    actions) stay; the body scrolls inside a card no taller and no wider
    than the output. The password prompt says who asks and what for
    (Keys, the file, the conflict copies it merges).
  - **What the person allows, they have seen** (#EXP-2791): a provider
    action confirmed per call allows nothing until its whole body was
    shown: it fits the card, or the person scrolled it to its end. Until
    then Allow once is disabled and "Scroll to read all of it" stands
    beside it; Deny and Escape always work. The prompt follows its output's
    size, and one too small for the body holds Allow once again. A new
    size moves the buttons, so every approval prompt arms again after it:
    700 ms from the first frame drawn with the new layout, a fresh move of
    the person's hand inside the card, and a click after both.
    A secret use asked again after outside text waits the same way. A body
    with no room for one line holds every prompt, with the line "This
    screen is too small to show the whole request. You can only deny it
    here." While a prompt is held, every allowing button is disabled; Deny
    and Escape always answer. The card is 500 px wide (at most the
    output's width), so every set of buttons the policy offers fits in one
    row. Known limit: below about 325 px of height a secret prompt can only
    be denied (its buttons may be drawn below the card's edge there).
  - **Who makes one appear**: only the compositor, on `open_secret_prompt`
    from the channel it started the helper `exponential-secrets` with (by
    the connection, never a grant's name or an executable; a channel opened
    on that channel is refused), one at a time, never while locked. It
    starts `exponential-sealed secret` itself, from an absolute path only
    (next to the compositor or `/usr/bin`, never `PATH`), with an
    allow-listed environment (`LANG`, `LC_ALL`, `LC_CTYPE`,
    `XDG_RUNTIME_DIR`, the Vulkan pins, the display, the session bus for
    its read-only tree), a channel of its own
    (fd 3) and a Wayland connection it made (fd 4): its surfaces are sealed
    by construction.
  - **Who reads the answer**: the asker alone. The compositor makes a
    socket pair; the asker's end comes with the `open_secret_prompt` reply,
    the prompt's end only with `take_secret_request` on the prompt's own
    channel, once. The binary started by anything else (no channel, or a
    channel of its starter's) gets `forbidden` there, shows nothing and
    exits 3. Frames on that socket: `{prompt, position?}` (the policy's
    `Prompt` as it serialises it) answered `{ticket, digest, choice,
    window?}`, the digest the policy's function over what was shown (a
    prompt whose digest is not its content's is shown to nobody, exit 4);
    `window` (a fill's only, outside the digest) = the compositor's id of
    the window the prompt showed as holding the space's keyboard, from
    `secret_fill_target`, never from the asker. **The fill op's duty** (not
    built yet): it takes that id and types only while that window still
    holds the space's keyboard, refusing otherwise (a rename or a focus
    change after the prompt showed types nothing); `{ticket, file,
    copies}` answered by one frame of the password's bytes, or a close for
    Cancel. Never argv, the environment, stdout or a file.
  - **Not drivable, not capturable**: black in every capture, driven input
    refused, no input method or virtual keyboard (as every sealed surface);
    while one is up the bindings path of `input` is refused and a virtual
    (uinput) input device's events are filtered (below); the binary is
    installed 0711 and the prompt is `PR_SET_DUMPABLE 0` before it reads
    anything, reports nothing (no crash monitor, no Sentry), logs through a
    filter fixed in code (never `RUST_LOG`). A screen reader reads it
    (#EDE-322: who asks, the operation, the item's name, the destination;
    the password field as "password text" with no text), nothing on the
    accessibility bus acts on it. An allowing press counts only once the
    prompt is armed and as the person's: their click into the card after
    the pointer moved inside it once armed (700 ms after it showed), or
    (the approval) their Enter on a focus they moved with their own Tab,
    under the keyboard rules above (a quiet second, half a second from
    that Tab). A
    panic prints its place only, never its message; a paste waits 300 ms
    for the clipboard's owner.
- **Virtual input devices and sealed prompts** (#EDE-323, udev backend,
  `crate::virtual_input`): a device under `/sys/devices/virtual` (made
  through `/dev/uinput`) reaches a sealed prompt only as far as the prompt
  takes it. A prompt answered by typing a secret (the lock, polkit, the
  secret password prompt) takes its KEYS (a remapper such as keyd grabs the
  keyboard: its virtual keyboard is the person's only keys) and nothing
  else of it. A prompt answered by a press alone (consent, the share
  chooser, the secret approval) takes nothing of it. The release of a key
  or button that was down before the prompt opened always passes, so
  nothing stays stuck. Root's policy file may name devices that pass
  everything (`[input] virtual_devices = ["…"]` in
  `/etc/exponential-desktop/control.toml`, for a pointer remapper root
  runs), honoured only where the person cannot write `/dev/uinput` (else
  any process could take the name; logged once). On a machine where
  `/dev/uinput` is user-writable (e.g. Steam's udev rule), a person whose
  pointer is a virtual device approves with the hardware pointer; one whose
  only keyboard is virtual (a remapper, an on-screen keyboard) needs the
  pointer for consent, the chooser and approvals. Bluetooth (BLE)
  keyboards and mice arrive through `uhid` and are virtual too: they type
  into the lock and polkit but answer no press prompt (the person clicks or
  types with a wired or USB-receiver device, or uses the pointer).
- **A prompt that moves on the screen** takes no answer meant for where it
  was: when its output changes place, size, scale or rotation, stops being
  the primary one, starts to be overlapped by another, or goes away
  (`set_output`, a config reload, a monitor plugged, unplugged or resized),
  consent, the share chooser, the secret approval and the screen-use question
  end, unanswered, in the same turn as the change; the log and the asker read
  `ended: the display changed` (the screen-use reply says `display_changed`). It is nobody's no: the seat's 3 s follow, and an asker whose
  prompts the display ends twice or more in a row (each within 60 s of the
  last) waits 3 s, 10 s, 30 s, 2 min, then 10 min before its next (a change
  that ends several of its prompts, and changes within 2 s of each other,
  count once; the person's answer to one of its prompts ends the run, yes or
  no: a prompt that fails, refuses to start or dies does not; the portal is
  one asker for every app behind it, so one app's display-ended prompts back
  the others off too). polkit and
  the secret password prompt stay, on an output that is left (or, with none
  left, keeping the keyboard until the next one comes: no window takes it),
  and wait for the next Ctrl+Alt+Delete. Any other output change while a
  prompt is up ends nothing but disarms every prompt (the pointer may be
  somewhere else now). While a press prompt is open, `set_output` and
  `reload_config` over the socket answer `conflict`; a refused reload runs
  by itself once no press prompt is open, even under a typed prompt
  (polkit, the secret password), which it may move and disarm like any
  output change (the setting is the person's own), and a hotplug still
  changes the outputs. A typed prompt
  waiting for an output stays protected: no driven key, no input method's
  grab, no hold reaches it, and an unlock gives it the keyboard back. The secret approval also disarms itself when its own surface
  changes size: keep both, an output change ends it before that matters, and
  a size change that is no output change is caught only there.
- **Devices other programs can control** (review K4): a keyboard or mouse
  whose device file the person's user can open for writing (a udev rule's
  `uaccess` tag, e.g. OpenRGB's `60-openrgb.rules` for RGB keyboards and
  mice) can be driven by any of their programs. It is not blocked: the
  compositor logs it once per device, `exponential-compositor doctor` lists
  it and names the rule, and consent, the share chooser and the secret
  approval show one plain line in their pinned footer, in the warning
  style, apart from the scrolling body a requester's text sits in, while
  ANY such keyboard or mouse is present, used or not ("Other programs can
  control a keyboard on this computer", "… a mouse …", "… a keyboard and
  a mouse …"; a screen reader reads it; decided as the prompt
  starts; a virtual device never counts; one plugged in while a press
  prompt is up ends that prompt, declined). On a machine where such a
  rule makes a keyboard or mouse node user-writable (an RGB tool's udev
  rule, e.g. OpenRGB's), the line is on every press prompt until that rule
  is fixed. Root may make
  such devices answer no press prompt (`[input] writable_devices_as_virtual
  = true` in `/etc/exponential-desktop/control.toml`, off by default).
  Neither the line nor the setting ever applies to the lock or polkit.
- **Ctrl+Alt+Delete** (#EDE-322, PR C; `crate::arm`,
  `ede_protocol::prompt::arm_chord`): the compositor keeps the chord,
  always. Either Delete key (the keypad's too) with either Ctrl and either
  Alt, with or without Shift or Super: its press and its release reach no
  client on any path (the person's keyboard, the bindings path, an agent's
  driven keys, a space's desk), and it is taken before the seat's keyboard
  records it, so a keyboard bound while it is held is not told of Delete
  either. Ctrl and Alt themselves still reach the focused app.
  **The rule for the person: after Ctrl+Alt+Delete, read the line at the
  top of the screen.** On every chord from a device (never the bindings
  path or an agent: those do nothing else) the compositor draws one line
  itself, above everything at the top of the screen, for 4 s (another
  chord starts it again), and tells the shell (its own connection, nobody
  else's), which says it to a screen reader:
  - a sealed prompt holds the keyboard and the device may arm it:
    "Exponential Desktop prompt armed: " and what it armed, in fixed words
    (screen sharing request, agent request, use of a saved secret,
    password for a password file, administrator password). The prompt
    asks on its own channel (`sealed_armed`) and, until the compositor
    says yes, takes no answer of any kind: no click, no Tab or Enter, no
    typed password (Escape still declines or cancels);
  - which device arms what: a prompt answered by TYPING a secret the person
    knows (polkit's, a secret prompt's KeePass password) is armed by any
    keyboard that may type into it, a virtual one too (a remapper such as
    keyd grabs the real keyboard: its virtual one is the person's only
    keys). A prompt answered by a PRESS alone (consent, the share chooser,
    a secret approval) is armed only by a device on a bus or a virtual one
    root's policy names where the person cannot make devices; a writable
    device root's policy treats as virtual (`writable_devices_as_virtual`)
    counts as virtual. A virtual keyboard's chord there draws "Exponential
    Desktop prompt not armed: this Ctrl+Alt+Delete came from a virtual
    keyboard";
  - no sealed prompt holds the keyboard, or Shift or Super was held too:
    "This is not an Exponential Desktop prompt. Do not type a password
    here.";
  - over the session's lock: "Locked by Exponential Desktop", above the
    lock (the person's monitors only; a capture of a locked session stays
    black). A full-screen window that only looks like a lock gets the line
    above.

  The prompts' own pinned footer says "Press Ctrl+Alt+Delete to continue",
  then, once armed, "Ready: this is Exponential Desktop's own prompt" (a
  polite live region), and below it, always, that a virtual machine's or a
  remote desktop's window takes the chord itself and has its own "Send
  Ctrl+Alt+Delete" (VirtualBox: Input → Keyboard; VNC and RDP viewers:
  their menu). Honestly: Ctrl and Alt reach clients, so a look-alike can
  hide its own "Press Ctrl+Alt+Delete" and show "Ready" when the person
  presses it; only the compositor's line at the top is proof. The positive
  line lives only while the prompt it names is up and holds the keyboard:
  the moment it closes or another takes the keyboard, "The Exponential
  Desktop prompt closed. Do not type a password here." replaces it (4 s
  from then). A virtual keyboard's chord never draws the plain positive
  line ("Exponential Desktop prompt armed by a virtual keyboard: …", in
  red), and never replaces the negative line a real keyboard's chord put
  up. A real polkit prompt raised by an attacker's own `pkexec` is a real
  prompt, and the chord arms it correctly: what it authorises is on the
  prompt (the action, the command line), not in the line at the top.
  Limits: on a
  machine where a keyboard's device file is writable by the person's user
  (a udev `uaccess` rule, e.g. OpenRGB's), any program of theirs can inject
  a chord that arms like a real one (the press prompts' warning line says
  such a device is present). The arming rules above (the quiet second, the
  rested Tabs, the click after a move) still apply on top. The kernel's own
  Ctrl+Alt+Delete (`ctrl-alt-del.target`) is a text console's: on the
  graphical session the compositor reads the keyboard, so the chord never
  reaches it.
- **Exclusive keyboard** (#EDE-322, PR C): a top or overlay layer takes the
  keyboard Exclusive (at once, and holds it) only when the compositor made
  its client: the shell, a sealed prompt, a helper, or a root-owned system
  desktop entry the person starts from the shell's menu (`launch_entry`,
  the shell the compositor started alone, known by its connection: the
  compositor checks the file and every directory above it is root's and
  writable by nobody else, under `/usr/share/applications`,
  `/usr/local/share/applications` or the flatpak and snap exports; looks
  `Exec`'s program up in the system's directories alone, never the
  person's `PATH`, and checks it is root's the same way; honours
  `TryExec`; and starts it with the helpers' environment (no `LD_PRELOAD`
  or other loader and driver paths of the person's) on a Wayland
  connection it made, as `WAYLAND_SOCKET`. A terminal entry, a D-Bus
  activatable one, one whose `Exec` runs a shell or an interpreter with
  arguments (`sh -c`, `env`, `python3 app.py`), or one overridden in
  `~/.local/share/applications` starts the ordinary way). The interpreter
  rule is a deny list by program name: `flatpak run`, `java -jar`, `wine`,
  `gjs`, `electron` and programs that load the person's plugins or
  configuration are not on it, so "root-owned entry" means the program
  started is root's, not that it runs only root-owned code. Any other
  client's Exclusive layer is taken as OnDemand (a click gives it the
  keyboard; logged once per client, never an error). What that removes is
  only "holds every key while the person types elsewhere, without a click":
  a downgraded overlay still gets the keyboard on a click, and a
  full-screen window is not restricted at all, so a look-alike prompt can
  still be drawn and typed into; Ctrl+Alt+Delete and its line are the
  defence. What a launched app starts in turn connects the public socket
  like any program. Agent spaces have no layer shell. A launcher or
  screenshot tool the person starts from a key binding of theirs
  (Cinnamon's custom keybindings in dconf,
  `~/.config/exponential-desktop/compositor.toml`) or from autostart is
  started as the person's launch, never on a connection the compositor
  made (what the person can edit, any program of theirs can edit too): its
  Exclusive overlay is OnDemand: it gets the keyboard on a click, not as
  it maps (a window of it still takes the keyboard as it maps, with the
  launch's token); such a tool started from the shell's menu keeps
  Exclusive. Neither path
  reaches a sealed prompt, and only the compositor's own Ctrl+Alt+Delete
  arms one.
- **What a screen reader reads on a secret prompt**: an accessibility
  client of the person's user reads the kind of request, the agent
  session's id, the item's and the vault's names, the field, the space,
  the window's title and app id a fill types into, and a file's name; never
  a value, a password, or anything about what is typed (the field is
  "password text" with no text and no text events).
- Not done: a keyring prompt of our own (gnome-keyring unlocks at login
  through PAM and keeps its own prompter), the accent-only theming.

## Outputs: mode, scale, position (#EDE-18)

`~/.config/exponential-desktop/compositor.toml` names each output by connector:

```toml
[[outputs]]
name = "DP-1"
mode = "5120x2880@60"   # WxH or WxH@R; unset = the preferred mode
scale = 2.0             # 0.5…4, fractional too (1.25, 1.5): wp-fractional-scale + wp-viewporter
position = [0, 0]       # logical px; unset = next to the previous output
transform = "90"        # normal, 90, 180, 270, flipped, flipped-90/-180/-270 (counter-clockwise)
primary = true          # the taskbar's output; at most one entry; unset = the first output
[[outputs]]
name = "DP-2"
scale = 2.0
position = [2560, 0]
```

An output not listed takes its preferred mode, scale 1 and the next place
to the right. `ede-protocol`'s `list_outputs` lists every mode, the current
and preferred one, make, model and physical size; `set_output {name, mode?,
scale?, position?, transform?, primary?}` (`system`; `exponential-ctl output
NAME --transform 90 --primary`) applies a change live, the Displays page
(#EDE-14) persists it to the file and `reload_config` re-applies the file.
A modeset on udev goes through the DRM output (`use_mode`); nested and
headless outputs resize. A connector that changes while connected (udev's
hotplug: a VM window resized, a monitor re-reading its EDID) follows its
new preferred mode unless `[[outputs]]` pins a mode it still offers; the
scan runs 150 ms after the last change (VBoxDRMClient pushes a layout
every 250 ms while the window is dragged). After any change (`set_output`,
such a resize, an unplug) the outputs without a configured or
`set_output` position close ranks, layers re-arrange and every window
stays on its output (#EDE-139): it goes along as the output moves, tiled
and fullscreen windows fill it again, one it no longer holds comes back
inside it, and the windows of an output that went away reopen on the
primary one (a fullscreen one fullscreen there). Nothing is raised.

Rotation (#EDE-317): a turned output is laid out on its side (a 90°
1920×1080 monitor takes 1080×1920 logical px) and `list_outputs` says its
`transform` (left out when upright); udev's DRM compositor and the damage
trackers turn the frame, captures and screencopy come out upright at the
turned size. The winit nested window does not rotate (its own GL flip):
`set_output` refuses a transform there and `[[outputs]]` ignores it. The
primary output (#EDE-318, `primary` in `list_outputs`, exactly one of the
person's) holds the layer surfaces that name no output (the taskbar: they
move when it changes), the hot corners and the lock surfaces without an
output; windows of an output that went away reopen on it, absolute pointer
devices map onto it. In VirtualBox this is the guest additions' resize: `VBoxDRMClient`
(the `virtualbox-guest-utils` system service, no session service needed)
pushes the window size to `vmwgfx`, which lists it as the preferred mode. Every surface hears its output's preferred scale
(fractional through wp-fractional-scale-v1; integer clients keep
`wl_surface.set_buffer_scale`). Direct scanout: a fullscreen window alone
on an output is the frame's only element, and smithay's DRM compositor
puts it straight on the primary plane when its buffer fits (the default
frame flags allow it); the udev backend sends such windows a dmabuf
feedback with a scanout tranche of the plane's formats so games and video
allocate scanout-able buffers. Hybrid GPUs: one render GPU (the primary),
outputs on the other card render through it (smithay's multi-GPU
renderer); a per-output render device is not done.

## The parity gate (#EDE-45)

`bun apps/ede/scripts/parity.ts --out /tmp/ede-parity.png` draws the contact
sheet: every region of the IDE's shell (its committed desktop shots) next to
Exponential Desktop's (the `ede-*` goldens), one row per region with the
status `packages/uicore/parity.md` gives it, and prints the inventory's
share of `same` or `close` rows (the gate wants ≥ 90 %). Danny signs the
sheet off by eye; nothing in the IDE is replaced before that.

## Doctor

```bash
cargo run -- doctor
```

Checks what the real session needs, from inside any desktop (no seat is
taken; `--json` is what Settings shows, #EDE-35). The rows:

- **GPU**: the render nodes. **DRM**: the KMS driver of every
  `/dev/dri/card*` and its connected displays (the virtual ones say what to
  expect: `vmwgfx` is VMware's and VirtualBox's VMSVGA, software rendering
  unless the VM has 3D); with more than one card, which one is the boot GPU
  and which one the session renders on: the card with the displays
  (`doctor::primary_card`, the same rule the udev backend uses), so a
  desktop whose monitors hang off the discrete card while the firmware
  booted on the iGPU never renders on the iGPU and copies every frame.
- **KMS**: what the kernel offers on that card, read without DRM master so
  it works next to a running desktop: atomic modesetting (legacy = no
  cursor plane, no direct scanout; on NVIDIA it means `modeset` is off),
  the cursor planes and their size, the primary/overlay planes, framebuffer
  modifiers (tiled buffers straight on the plane), syncobj + timeline
  (explicit sync) and `IN_FENCE_FD` (the kernel waits for the renderer;
  without it the compositor waits itself, as on vmwgfx).
- **seat**: logind's `seat0` with a graphical device, or seatd.
- **render**: what EGL and GLES render with on the render node, the way
  the udev backend opens it. `llvmpipe` is fine in a VM; on a real GPU's
  driver it is a failure, and the session refuses to run that way (below).
  A udev build only; a winit-only build says so.
- **Vulkan**: the GPU the shell takes (`exponential-shell` is gpui on
  Vulkan, which takes the loader's first device): `vulkaninfo --summary`'s
  GPU0 against the compositor's card, lavapipe first = software (a failure
  on a real GPU; `MESA_VK_DEVICE_SELECT=<vendor:device>!` puts the right
  one first). Without vulkan-tools, the ICD manifests found.
- **keyboard**: the layout the session starts with (`/etc/default/keyboard`,
  else xkb's `us`).
- **Xwayland**: the binary the compositor will run and its version (24.1+
  has explicit sync; older versions flicker with X11 games on NVIDIA; the
  .deb bundles 24.1).
- **NVIDIA**, **NVIDIA GBM**, **NVIDIA sleep** when `nvidia_drm` is
  loaded (#EDE-59, below).

### NVIDIA (#EDE-59)

The proprietary driver (and its open kernel module) needs, in order:

1. **Driver 525 or newer** (GBM with modifiers, EGL render nodes), **555+
   for explicit sync** (`linux-drm-syncobj-v1`: no flicker in Vulkan apps
   and X11 games), 560+ turns the next two on by default. The row names
   the kernel module: `open kernel module` (`nvidia-open`, "Dual MIT/GPL",
   NVIDIA's recommendation for Turing and newer from 560) or `proprietary
   kernel module`; both work the same for eDE, read from
   `/proc/driver/nvidia/version`.
2. **`nvidia-drm.modeset=1`**: without it nvidia-drm has no atomic KMS
   and no display can be driven (the compositor refuses the card with that
   reason). The doctor reads the module parameter (root-only, 0400, on
   most distros), else the kernel command line, else `options nvidia_drm
   modeset=1` in `/etc/modprobe.d` and `/lib/modprobe.d` (where the
   driver's package and nvidia-prime write it), else the driver's default,
   and says which one it used. **`fbdev=1`** (recommended) gives a console
   framebuffer: a flicker-free VT switch and a readable console after a
   crash.
3. **The GBM backend**: Mesa's libgbm loads `nvidia-drm_gbm.so` for the
   `nvidia-drm` KMS driver, and libEGL_nvidia needs its GBM platform
   (`/usr/share/egl/egl_external_platform.d/15_nvidia_gbm.json`). Both
   ship with the driver's GL libraries (Ubuntu, Mint: `libnvidia-gl-NNN`;
   Fedora/RPM Fusion: `xorg-x11-drv-nvidia-libs`; Arch: `egl-gbm`).
   Without them `EGLDisplay::new(gbm)` fails and the render row fails.
4. **Video memory across suspend**: `NVreg_PreserveVideoMemoryAllocations=1`
   (`/proc/driver/nvidia/params`) plus `nvidia-suspend.service` and
   `nvidia-resume.service` enabled; otherwise the GPU forgets its memory
   while asleep and the desktop and every GL/Vulkan app come back garbled.
   The compositor drops its own caches on every resume anyway (fresh
   swapchain buffers, cursor images uploaded again).

What the udev backend does on NVIDIA: atomic KMS with the cursor planes
and no overlay planes (they break on the driver); GBM buffers with the
modifiers the primary plane lists, which is also the scanout tranche a
fullscreen window hears through dmabuf feedback (direct scanout); explicit
sync whenever the card has syncobj eventfds; one log line per card with
the KMS facts (`nvidia-drm: atomic, 4 cursor planes 256x256, … modifiers,
syncobj timeline, IN_FENCE_FD`) and one per output (format, plane formats,
planes in use) so the first run on real hardware tells what it got.
**Software rendering is never silent**: a real GPU's driver (nvidia,
amdgpu, i915, xe, nouveau, …) whose EGL device is Mesa's llvmpipe stops the
session with the reason on the recovery screen, where the safe-mode login
entry (stock settings) still runs it in software to fix the driver from.
Unproven on hardware as of eDE 0.2.5 (the VM has no GPU; the checks are
tested against `crates/ede-compositor/tests/fixtures/doctor/mint-rtx4090`,
the files a Mint 22.3 box with an RTX 4090 on driver 595 showed): the GLES
renderer on the NVIDIA EGL device, the cursor plane, direct scanout, the
shell's Vulkan swapchain on a layer-shell surface, suspend.

Checking a machine without touching its desktop, in this order:

```bash
sudo apt update && sudo apt install exponential-desktop
exponential-compositor doctor            # from the running desktop: read-only, no seat
exponential-compositor                   # nested in a window of the running desktop (winit)
apps/ede/scripts/ede-dev.sh              # nested with the supervisor and the shell
```

Then the real seat: log out, pick **Exponential** on the login screen
(**Exponential (safe mode)** is the fallback; a session that cannot drive
the display shows why and returns to the login screen), and read
`journalctl -b | grep -E 'ede_compositor|exponential'` for the KMS and
output lines above. Two monitors on the NVIDIA card take their native
modes; with the X11 setup's virtual 5K the equivalent is
`[[outputs]]` with `mode = "3840x2160@240"` / `"2560x1440@144"` and a
`scale` ([Outputs](#outputs-mode-scale-position-ede-18)).

The compositor opens one window on the running X11 (or Wayland) session and
serves `$XDG_RUNTIME_DIR/wayland-N`. Close the window to quit.
`--headless 1920x1080` runs without a window (pixman, no GPU).

Bindings (#EDE-243: Cinnamon's defaults): Alt+drag moves a window, Alt+right-drag
resizes it, dropping it on a side edge tiles it to a half (corners = quarter,
top = maximize), Super+arrows walk Muffin's tiles (halves, quarters by
combination, Up twice maximizes, the opposite way restores), Super+Shift+arrows
move it to the next output, Alt+F10 maximizes, Alt+F5 unmaximizes, Alt+F7 / F8
move / resize it with the pointer, Super+D shows the desktop, Super+Space
switches the keyboard layout, Alt+F4 closes, Super+L and Ctrl+Alt+L lock,
Super+Shift+E quits (logs out of the session), Ctrl+Alt+F1…F12 switch VTs
(udev). Workspaces (#EDE-18, shared by every output as on Cinnamon, four
listed, up to nine): Ctrl+Alt+Left/Right step (with Shift: the window too). A window on another
workspace is parked off screen; the taskbar still lists it and focusing it
switches back. A parked or minimized window comes back fitted to its output
as it is now (a tiled or fullscreen one fills it; one whose output went
away opens on the first, #EDE-139). Over ede-protocol: `list_workspaces`, `switch_workspace`,
`move_to_workspace`, the `workspace.switched` event.

## Run it as the session (a TTY)

```bash
cargo build --release --features udev
# switch to a free TTY (Ctrl+Alt+F3), log in, then:
target/release/exponential-compositor -- gnome-calculator
```

With neither `DISPLAY` nor `WAYLAND_DISPLAY` set it takes the seat through
libseat (logind or seatd): every connected monitor becomes an output, left
to right; plugging one in or out re-lays them and moves stranded windows to
the first. `EDE_DRM_DEVICE=/dev/dri/cardN` picks the GPU. Started inside a
running X11/Wayland session it nests instead; never pass `--udev` there,
the other display server owns the GPU. The login screen entry is
`exponential-session` (below).

## Install as a login session

From the package repositories (#EDE-34; Ubuntu 24.04 + 26.04, Mint 22,
Debian 13, Fedora, Arch; the docs' install page has the per-distro lines):

```bash
curl -fsSL https://exponential.at/desktop/setup.sh | sudo sh
```

The repositories are static and signed, built by `build-ede.yml` from an
`ede-v*` tag: `packaging/stage.sh` builds once on Ubuntu 24.04,
`pack-{deb,rpm,arch}.sh` pack that tree, `repo/publish.sh` writes the
apt/dnf/pacman metadata and signs it (key `repo/exponential.asc`, its secret
half the `PKG_SIGNING_KEY` secret), every distro of the matrix installs it in
its container (`smoke.sh`), then the tree is rsynced to the package host (a
Caddy container on the Hetzner host, Coolify service `exponential-pkg`,
serving `/srv/exponential-pkg/www`). The host name lives in
`packaging/repo.env` only; `exponential-repo` (installed alongside) owns
each machine's source entry and key, so a new host or key arrives as an
update. A local .deb:

```bash
apps/ede/packaging/build-deb.sh          # → apps/ede/target-deb/exponential-desktop_<version>-1~noble1_amd64.deb
sudo apt install ./apps/ede/target-deb/exponential-desktop_*_amd64.deb
```

The .deb bundles Xwayland 24.1 at `/usr/lib/exponential-desktop/bin/Xwayland`, because
Mint 22 / Ubuntu noble ships 23.2.6, which has no explicit sync.
`packaging/xwayland/build.sh` builds it: a pinned, sha256-checked tarball,
built with meson against noble's own libraries. It runs in an
`ubuntu:24.04` container when the host has no meson, and the result is
reused until the script changes. The compositor puts `/usr/lib/exponential-desktop/bin`
first on Xwayland's `PATH`. `--no-xwayland` skips the bundled build (quick
local builds) and depends on the distro's `xwayland`. CI: `build-ede.yml`
(`ede-v*` tags, by hand, PRs that touch `packaging/`).

Check on the real machine after installing: `exponential-compositor doctor` shows
`ok Xwayland /usr/lib/exponential-desktop/bin/Xwayland 24.1.x, explicit sync`. In the
session, an X11 game (Steam/Proton) on NVIDIA no longer flickers, and
`pgrep -a Xwayland` shows `/usr/lib/exponential-desktop/bin/Xwayland`.

The package carries the compositor, `exponential-session`, `exponential-ui` and `exponential-shell`
in `/usr/bin`, the factory documents in `/usr/share/exponential-desktop/ui`, and the
session's user units (#EDE-2): once the compositor is up, `exponential-session
--ready` hands `WAYLAND_DISPLAY` to systemd and starts `exponential-session.target`,
which wants `exponential-shell.service` = `exponential-ui supervise -- exponential-shell`, so a
login gets the panel under the supervisor (a crashed shell restarts, a bad
edit rolls back; `systemctl --user status exponential-shell` and `journalctl --user
-u exponential-shell` show it). `--dev` packages the dev profile's binaries for a
quick check in a VM.

Log out; the login screen's session menu (LightDM on Mint, GDM's gear icon
on Ubuntu, both read `/usr/share/wayland-sessions`) now has **Exponential**
and **Exponential (safe mode)** next to Cinnamon or Ubuntu. Safe mode
starts with the stock settings (`--safe-mode`: the config file is not read;
`EDE_SAFE_MODE=1` reaches the shell's unit, and `exponential-ui` then supervises a
scratch copy of the factory documents, leaving `~/.config/exponential-desktop/ui`
untouched). Super+Shift+E logs out; Ctrl+Alt+F1…F12 switch VTs. Logs:
`journalctl --user -b` (the units) and `journalctl -b _COMM=exponential-session
_COMM=exponential-compositor` (the session itself; LightDM also writes
`~/.xsession-errors`). The lock screen authenticates through
`/etc/pam.d/exponential-desktop` (a conffile). Remove with `sudo apt remove ede`; Cinnamon
and GNOME are untouched.

If eDE does not come up, the screen says so (#EDE-40): a compositor that
cannot drive the display stops itself (exit code 3, the reason in
`$XDG_RUNTIME_DIR/exponential-desktop/failure`, and one that never gets a frame out after
20 attempts counts), and `exponential-session` paints the reason and what happens
next onto every display with `exponential-compositor recovery` (a DRM dumb buffer
and the Tier A canvas, no GPU involved), then falls back: a crash restarts
the compositor, three quick crashes in a row (also across logins) land in
safe mode, a fatal start gets safe mode once and then the login screen,
where the previous session is still in the menu. Any key skips the wait.
A compositor started while its session is not the seat's active one waits
for its seat before it opens a GPU: an inactive session's DRM device has
no DRM master, and the start used to end as "no GPU could be driven"
(#EDE-218). Logind is asked who has the displays (root's `loginctl` by its absolute
path, for the login the compositor's cgroup names), not the seat library: libseat before 0.9 (Ubuntu 24.04, Mint 22) never hears that
its session became active while no DRM device is open, which was a black
screen at every login from lightdm, the one login manager that starts a
Wayland session before it switches to its VT (#EDE-219). While another
session shows (the login screen after logind restarted, another VT) the
wait has no end; while nobody has the displays (a text console in front)
logind is asked for them every second (`loginctl activate`), for as long as
the login lasts (#EDE-370). A start whose login is not the active one is no
fault: when the login is gone or closing for 10 s, or the displays failed
while logind did not call the login active (a text console switched in
front during the start), the compositor ends with exit code 4 and one line
in the journal, and `exponential-session` starts it again as it was (no
safe mode, no crash counted), then, after 5 such starts in one login, ends
the login with one line, never through safe mode. Safe mode is only for a
start that fails while its login is active
(`crates/ede-compositor/src/backend/activation.rs`). A failed close
or open in libinput's seat callbacks is a line in the journal, never a
panic (`crates/ede-compositor/src/backend/seat.rs`).
Ctrl+Alt+F3 gives a text login; `journalctl -b _COMM=exponential-compositor
_COMM=exponential-session` has the details, `exponential-compositor doctor` what EGL
renders with. Ending the session from the login manager (SIGTERM) stops
the compositor and both session targets, so no unit keeps restarting the
shell against a gone display. In a VirtualBox VM keep the VMSVGA graphics
controller (the `vmwgfx` driver, its "unsupported hypervisor" kernel line
is normal); 3D acceleration is not needed, eDE renders in software there
like GNOME does: Mesa's EGL device is then a software device that names
no render node, and the compositor renders through the card's own
(`renderD128`). Such a plane has no `IN_FENCE_FD`, so a frame waits for
llvmpipe before its flip (smithay's `needs_sync`); without the wait the
host showed half-drawn buffers as flicker. `exponential-compositor recovery --reason … --png out.png --size
1280x800` draws the message into a file for a look.

## ede-protocol

`$XDG_RUNTIME_DIR/exponential-desktop/<wayland-N>.sock` (directory 0700): frames of a
little-endian `u32` length plus JSON (`{"id": 1, "op": "list_windows"}`),
the pixels of a capture as the frame after its reply. `hello` with a token
first; each op needs the Core capability it names:

| Op | Capability |
|---|---|
| `list_windows`, `list_outputs`, `pointer_position`, `subscribe` (events: `window.opened/closed/focused/changed/minimized/restored`, `session.locked/unlocked`, `config.reloaded`; #EDE-91: a window, an output and their events may name a `space`, absent = the person's desk, which is all the shell, ePilot and screen memory read; nothing sets it yet) | any grant (#EXP-2804: a grant computer use minted, without its run's yes: no titles or app ids, no `pointer_position`, no events of the person's desk; the principal's own connection keeps titles and app ids and gets neither of the others) |
| `focus_window` (a minimized window comes back first, a parked one brings its workspace along), `close_window`, `move_window`, `minimize_window`, `restore_window` (#EDE-48: into the taskbar and back; a minimized window keeps its geometry and workspace, `WindowInfo.minimized`; `exponential-ctl minimize <id>` / `restore <id>`) | `ui` |
| `capture` (an output: protected windows black, locked = black; a window: protected ones refused) | `capture` |
| `pick_region {mode: "area" \| "point"}` (the person picks with a crosshair: a dragged band, a click = the window under it (frame included, `window` = its id) or on bare desktop the output; `point` = one pixel. The reply waits for them: `{x, y, width, height, window?}` in global logical coordinates, `null` = Escape or the right button. The person's desk only (never an agent's grant, computer use or a space), refused while locked, one pick at a time (`conflict`); the band is drawn on their monitors, never into a capture) | `capture` |
| `input` (key by evdev code, `keysym` = the key that types it on the active layout with its Shift/AltGr held around it, pointer motion, button, wheel; refused on protected surfaces and the lock) | `input:person` |
| `hold_input`, `release_input` (#EDE-23: the person's keys, pointer and wheel reach no window while the connection lives, the agent's `input` still does; their Esc ends every hold and reaches the holders as `input.escape`; the lock screen always takes their input) | `input:person` |
| `reload_config`, `lock`, `mint_grant`, `revoke_grant` | `system` |
| `space_of_process {pid}` (#EDE-127: the agent space a process belongs to, `{space: {space, by, pid} or null, session, unscoped_launches, no_space}` with `by` = `cgroup` (#EDE-138, looked at first), `launch`, `group`, `client` or `environment`; #EDE-143: `session` = it runs in the compositor's own cgroup, `unscoped_launches` = a space has launches outside systemd scopes, `no_space` = no agent space exists (none open, none stopping, no launch alive); the polkit agent asks it) | `system` |
| `space_busy` (#EXP-1514, D 10: the caller's space does not give way to a new one for 90 s; ePilot's keeper says it each round while the session's turn runs) | a space grant, its own space |
| `space_accessibility` (#EDE-27: the space's session bus address, whose `org.a11y.Bus` hands out its AT-SPI bus, accessibility switched on before any app starts; its windows with pid, place and surface origin; every process of the space, classified protected or not (the reader fails closed on any other). While a protected app is in the space it has no accessibility bus at all (the coarse rule, `spaces/a11y.rs`) | a space grant, its own space; `unavailable` until its first launch and while a protected app is there |
| `space_readiness` (#EXP-1514, #EXP-2011: `{ready, block?, max?, signals?}`, whether a person's runs get an agent space now (`signals: "open"`, #EDE-157: a space's programs can signal the person's here; never a block); every compositor that makes spaces says `space-readiness` and answers from what holds now: `no_user_manager` (its tools, its private socket, memory and pids delegated to it), `guard` (the space guard installed and answering, polkit refusing a space's process), `session` (a space's session failed to start, until one starts); see "Agent spaces: readiness"; never a space grant's) | any person-scope grant |
| `open_secret_prompt {kind: "approve" \| "password"}` (#EDE-316: the compositor starts the sealed secret prompt; the reply's descriptor is the asker's end of its socket, the frames `ede_secrets::sealed`), `take_secret_request` (the prompt's end, once), `secret_fill_target {space}` (what a fill types into, as the compositor knows it: the window holding its keyboard by id, title and app id) | none: only the channel the compositor started `exponential-secrets` with, and only the prompt's own channel |
| `launch_token` (#EDE-76: a one-shot token, good for 120 s, for the `XDG_ACTIVATION_TOKEN` and `DESKTOP_STARTUP_ID` of a launch the person made; that app's window takes the keyboard, by its process or over xdg-activation; any other new window opens behind the focused one) | the shell's root grant only |

The compositor writes the root token (every capability) to
`$XDG_RUNTIME_DIR/exponential-desktop/<wayland-N>.token` (0600): the
released Exponential app and CLI read it. `mint_grant` hands narrower,
expiring grants to agents (never more than the minting grant holds, never
outliving it); a client connects with `Client::connect_as(session,
capabilities, expires)`, which mints its own grant and drops the root
connection (#EDE-22: grants by default), and a process handed a grant in
`EDE_TOKEN` keeps that one. Agent spaces and window lending come with their
own issues; a space's captures are drawn on its GPU when it has one (below),
the person's on the backend's renderer.

**Who may present the root token** (#EDE-172). Any process of the person
can read the file, so in a real session the token is honoured by who
presents it (the gate is always on there unless root's policy file below
says `[control] consent = false`; the person's own `compositor.toml` may
turn it on, never off; a test's or a nested compositor gates nothing unless
asked: `--consent-answer allow|deny`). The compositor reads the connection's peer when it comes in
(its pidfd, its executable's `(st_dev, st_ino)`, its user namespace) and,
at a `hello` with the root token:

| The peer is | It gets |
|---|---|
| The compositor's own: the helpers it started (`[session] helpers = "compositor"`, a real session's default since eDE's flip), the lock, the consent prompt. They hold a channel at fd 3 and present no token at all. With `helpers = "units"`, eDE's root-owned `exponential-shell`, `exponential-sealed` and portal by file too | Root, no prompt. A genuine `/usr/bin/exponential-shell` that anything else started is refused |
| A binary `/etc/exponential-desktop/control.toml` names (root-owned, writable by root only, or it is ignored) | Its principal, no prompt |
| The root-owned `exponential-ctl` | Refused, never asked (#EDE-327), unless root's policy file names it |
| The genuine Exponential app: `exp-desktop` whose AppImage carries `usr/share/exponential/binaries.sha256` signed with the updater's minisign key (the build pins it, `EXP_UPDATE_PUBKEY`), its executable and every file it maps executable either root's or in that list, not traced, not started with `LD_PRELOAD`/`LD_AUDIT` (`crate::signed`, checked once per process) | The `computer-use` principal, no prompt |
| #EDE-327: the CLI's genuine daemon: `exponential` started by the user manager as the main process of `exponential-daemon.service` (its answers, not the process's: below), not traced, running no code but its own and root's files as they are, whose content (read through the process) is this machine's asset line (`exponential-<arch>-unknown-linux-gnu`) of a CLI release's `SHA256SUMS.txt` kept under `<data dir>/cli-release/<version>/` with its minisign signature under the pinned key, trusted comment `repo:Niach/exponential ref:cli-v<version>`, the version at or above eDE's floor (`signed::CLI_FLOOR`, raised when a CLI release closes a hole) | Asked once per app for the app's lifetime (piece B, below): the CLI's server and account are its identity, and the grants service keeps the answer across restarts, logins and updates. A proven start of a granted identity gets the `computer-use` principal without a prompt; a signed start that is not proven is refused with its class, never asked |
| An executable named `exp-desktop` or `exponential` (the app inside its AppImage, the CLI) that is not that | The sealed consent, naming its path, pid and who started it (its service, else its parent). Allow = the `computer-use` principal until logout for that content run by that service of the user manager when the process is uninjected and maps no code but its own and root's (a dev daemon's restarts are not asked again); else for that process alone (started by hand, by another program, traced or preloaded: the prompt says so). Never by content alone (before #EDE-327 an Allow let any process of the same file in, preloaded or not) |
| Anything else | `unauthorized`, logged with its path, no prompt |

The `computer-use` principal reads as root (all six capabilities) and is
held to what the app does: input, capture, windows, grants no wider than
`{capture, input:person, ui}` or `[space]`, the spaces and grants of its own
lineage; never `lock`, `logout`, `unlock`, `set_output`, `reload_config`,
`launch_token`, bindings, `subscribe` or shortcuts. A "Don't allow" refuses
the asking process for good and the binary for 60 s; nothing of an Allow is
written to disk, so a new login asks again. The asking `hello` gets its reply when the
person answers, one prompt is open at a time, and a capture while it is open
shows it black. A `hello` with no token is anonymous: `list_outputs` and
`space_readiness` only.

**The CLI's daemon (#EDE-327).** Its binary is the person's own file in
`~/.local/bin`, which any of their programs can replace, so neither its path,
its name nor a stored list of allowed hashes can tell it apart: what does is
the release's own signature (the updater's key the build pins). The CLI keeps
the signed checksums of the version it runs (its self-update keeps them, the
daemon fetches its own version's at start); the compositor checks everything
itself, so where they lie does not matter. Each process is examined once at
its first `hello`; the result is that process's, never its file's.

System Settings → Privacy shows what holds the screen now and the switch
"Exponential CLI may use the screen" (`screen_permission` reads
it, from the shell's own connection only; the switch acts only from the
shell's unedited factory Settings document). Root keeps the withdraw: one
record per person, `/var/lib/exponential-desktop/screen/<uid>` (the
directory root's, 0755; no record = not withdrawn, so an upgrade asks
nothing). `/usr/libexec/exponential-screen-permission withdraw|restore`
writes or removes it, run only by pkexec
(`at.exponential.desktop.screen-permission.policy`, one action per argument)
for `PKEXEC_UID` alone: it takes no path, uid or environment, follows no
link and renames a temporary file into place. `withdraw` needs no password,
also from outside the active session (locked, switched to another seat
or user, logged out with the daemon lingering: an off sent from a phone
holds); `restore` ("Allow Exponential to use your screen again") asks an
administrator's password every time in the active session (`auth_admin`,
never `_keep`) and is refused outside it, and
`00-00-exponential-agent-spaces.rules` refuses both to an agent space. The
shell runs them off its UI loop (`ede_protocol::screen::{withdraw, restore,
withdrawn}`). The compositor reads the record at every examination and
watches its directory: a withdraw from anywhere ends at once what holds
`computer-use` (except the signed app) with the grants it made, forgets
every Allow given this login to the app or the CLI, and from then on the
signed daemon's `hello` is refused without a prompt (logged; Settings shows
Off). A dev or unsigned build of the CLI in the daemon's unit is refused
the same way. Said plainly: **a program running as the person can switch
it OFF at will** (a nuisance, never a way in; the person then needs their
password to switch it on again), and none can switch it on without that
password. A nested or headless compositor reads no record (never the
person's home instead); its tests bring their own store. Seen in the eDE
VM (systemd 259, eDE 0.2.48): `loginctl lock-session` does not lock eDE
0.2.48 (the session stays active, so a restore there asks as in an open
session), and a restore from a seat switched to another console waits on a
password question nobody sees until pkexec's own time runs out, rather than
being refused at once (#EDE-332).

**How it was started counts, not what the process says (review T1-T3).**
A process's environment is its own memory, its mappings show what it left
there, and a tracer can come after any check. So the facts about the start
come from the person's systemd user manager (`user_manager.rs`), found
through root's record: pid 1 on the system bus names the main process of
`user@<uid>.service`, and the other end of `/run/user/<uid>/systemd/private`
(`SO_PEERCRED`) must be that process. Its answers must say: the asking
process is the unit's main process (`NotifyAccess=none`, no `PIDFile`: it
stays so); `Type=simple`; one `ExecStart` running the file that was hashed,
with exactly `daemon --foreground` (and the installer's `--label <name>`); no
`ExecStartPre`/`ExecStartPost`/`ExecCondition`/`ExecReload`; nothing of the
family that changes what the process sees, read in one call and refused by
the shape of the name, so that a property a newer systemd adds is in too
(paths of every kind, `Protect*`, `Private*`, `Bind*`, `Root*`, `Mount*`,
images, namespaces, credentials, `OpenFile`, users and groups, its state
and runtime directories); its working directory the person's home (the
manager's default) or none; no `EnvironmentFile`;
and an environment (the manager's own, then the unit's) of allowed names
only: the login's basics (`HOME` and the XDG base directories at the
person's defaults; `PATH`, which only chooses which agent programs the daemon
starts as children: #EXP-2805's door, never code in it), locale names
(`LOCPATH` is not one), session addresses, whose values must be this
session's (runtime directory, Wayland and X displays, session bus, desktop),
and the toolkits' module variables, allowed only while the binary links the
C and C++ runtimes alone (its `DT_NEEDED`, checked at each examination).
Every `LD_*`, `GCONV_PATH`, `GLIBC_TUNABLES`, `NSS_*`, `MALLOC_*`, `OPENSSL_*`
and `EXP_*` (another server, data or config directory) is refused. The
process itself must run no code that is no file's (an anonymous executable
mapping; the vDSO and vsyscall pages aside) and none written over (an
`Anonymous` size in a file's code mapping: a copied-on-write page, as a
debugger's breakpoint or a uprobe leaves), and no object's
read-only-after-relocation data (`PT_GNU_RELRO`, its GOT) may be writable
again. The daemon's binary must be a PIE with full RELRO (`-z relro -z
now`, checked at each examination; Rust's release builds are, and the CLI's
release workflow asserts it), so its whole GOT is read-only once it runs.
What is IN those pages cannot be seen from outside (they are all the
process's own copies after relocation): a GOT entry rewritten and protected
again is not. The daemon also states in its `hello` the data directory it
uses and which `EXP_*` variables it started with, read first thing in
`main`; it is trusted without a question only on `~/.local/share/exponential`
and none. A preload's constructor runs before `main`, so configuration it
plants in the process (`setenv`, then gone) is reported by the genuine
program; to hide it, the program must lie, which needs code, which the
mapping checks look for. It does not close a preload that plants
configuration and patches the report too. With
`kernel.yama.ptrace_scope` 0 (or no Yama) any program of the person's may
attach after the check, so neither the signed app nor the daemon is trusted
then: each login asks once, and `exponential-compositor doctor` says why.
The cheap checks (untraced, the code mappings, still its unit's) run again
at every call a process trusted without a question makes, and at every use
of a grant it made (one `/proc/<pid>/smaps` read); what fails ends what it
holds and its next `hello` is asked. A manager that cannot be reached or
leaves an answer out trusts nothing: the per-login question, as before.

The same facts key a dev build's Allow (its service, this login): a
process its unit's manager did not start as above is asked about alone.

The desktop treats a program as the untampered Exponential daemon only if
systemd started it from the installed unit, nothing foreign is loaded into
it and it runs no code that was written after start. This is checked at the
moment it asks. It cannot see code that hides as data and is switched on
later, nor settings a tampered start planted in the program's memory. Both
need the attacker to control how the daemon was started. With Yama 0 or a
debugger allowed, any program of yours can become the daemon. A program
running as you that can change your user units or your service manager's
settings and restart the daemon can make a tampered daemon look genuine;
the per-run question at the machine is what then protects your screen.

**The unit it started from (N1).** The manager's answers describe the unit
as it holds it now, not necessarily as the daemon started: a drop-in, a
reload, a restart, the drop-in taken back and a reload again leave a clean
view behind a daemon started otherwise. So the unit must unset, after the
manager's environment, every name of `ede_protocol::runs_on::UNSET` (the
loader's `LD_*`, `GCONV_PATH`, `GETCONF_DIR`, `GLIBC_TUNABLES`,
`HOSTALIASES`, `LOCALDOMAIN`, `LOCPATH`, `MALLOC_TRACE`, `NIS_PATH`,
`NLSPATH`, `RESOLV_HOST_CONF`, `RES_OPTIONS`, `TMPDIR`, `TZDIR`,
`OPENSSL_CONF`, `OPENSSL_ENGINES`, `OPENSSL_MODULES`: one list, read by the
CLI's unit writer and by the judge), so that what `systemctl --user
set-environment` or `ManagerEnvironment=` puts in and takes out again never
reaches it. What the manager's environment can still steer: `PATH` (which
agent programs the daemon starts; the daemon runs `systemctl` by name, and
its session environment adopts only the display variables), proxy and CA
variables (where it connects and whom it believes, no code), locale names.
And the view is trusted only if the manager has not loaded its units since
the daemon started, or the compositor's watch (`unit_watch.rs`) has
followed, since the last load before that start, every name that changes
this service, in every folder of the manager's unit path (transient and
generator folders included), the person's and the system's generator and
environment generator folders, `environment.d`, `user.conf` and
`user.conf.d`, and every folder above them (one replaced, moved or mounted
over counts), and none changed. A watch that cannot follow (the queue
overflowed, a watched folder went, a FUSE mount on the paths, inotify's
limits, no manager to ask) asks; so does a daemon that ran before the
watch began while the manager loaded its units after it started (the login
gap). Folders only root can change are left out: root is past all of this.
systemd rebuilds `$XDG_RUNTIME_DIR/systemd/generator*` at every reload;
those are watched again when they reappear and what they hold for this
service counts (a clean regeneration holds none of its names: no system
generator writes them, and the person's generators are watched). The
manager loads nothing else while it reloads, so a folder watched again
before that reload's load leaves no moment in which a file put there could
be read unseen; one watched only after that load counts as a change. A file
put in a generator folder after the watch is armed is a change it sees; one
read when the unit is loaded afresh without a reload (an enabled unit never
is, a stopped and disabled one may be) is in the manager's view the judge
reads, and taking it out of that view needs a reload after a change seen.

Events alone are not enough (#EDE-327 B1): a file written through a shared
mapping raises none, and its times may not move (a page already dirty, or
tmpfs). So the watch also keeps a connection to the manager open and, at
each load, reads the unit as that load left it (everything the judge reads
of it but the process, its start and the manager's environment, read
between two reads of the load's time). The daemon is trusted only if the
view of the last load before its start was read and equals the view now:
what counts is what the manager loaded, on any file system. The manager
sends its signals and replies on that connection in the order it makes
them, so the count of its `Reloading` signals when a view's first answer
arrives says whether a load went by unread (two reloads in a row faster
than one view); a daemon started between the two loads read around it is
asked. A view read after the daemon started is still the view of the load
it started from, as long as both reads of the load's time agree: between two
loads the loaded unit cannot change, and the signal count catches every load
between. So a compositor stopped or starved across "hostile load, restart,
clean load" reads two reloads at once and asks. The examination itself may
run before the watch has read its queue (found in the eDE VM with 3,000
reloads queued on a stopped compositor), so the record counts only once it
holds the manager's load of now, as the judge has just read it: it waits up
to two seconds for the watch, asks the manager for its load again, and asks
the person if the two never meet. The files are never read for
this: the inotify events are only a cheap first test (a change after the
load asks), and the old check of file times at the watch's start is gone
(mapped writes move neither ctime nor mtime, on ext4 and on tmpfs). One view
costs about 20 calls on the private socket, once per load; the verdict
compares in memory. `unit_watch::LASTING` is the one switch for all of this:
off, every start of the daemon is asked once, with its own sentence.

**Until piece B the switch was off** (`LASTING = true` since; below). Then: the signed CLI daemon is told
from a copy, an injected or a hand-started one, each start is asked once and
says why, an Allow is that process's alone, and Settings shows who holds the
screen. Not in it: an answer that outlives the daemon's process, so the
question comes back at every login, update and restart. One gap is open (3 of 3 in the eDE
VM): a unit that systemd dropped from memory is read from disk again when it
is started, which moves no load time and sends no `Reloading`; a hostile text
written through a mapping for that moment raises no event either, so the
record above never sees it. #EDE-338 holds the two ways to close it. Turn the
switch on only with one of them in, and with that VM row asked.

Each such start was asked with one sentence from
`packages/ede/fixtures/screen-consent.json`; since piece B it is refused
instead, in its class (`needs_update` for an older CLI's unit,
`not_daemon_service` for the rest): the login gap, an older
CLI's unit (no `UnsetEnvironment=`), a watched name changed, the watch
lost. All but a hand-edited unit heal themselves: the daemon rewrites an
older CLI's unit that is byte for byte what that CLI wrote (one edited by
hand stays as it is, and asked about), reloads its manager, and restarts
through the manager once idle; and the compositor tells the daemon whenever
it would be asked for a reason a restart heals (the login gap, a watched
name changed, the watch lost, each once a load follows:
`$XDG_RUNTIME_DIR/exponential-desktop/screen-hint`, written only: the
compositor never reads it back, so it can make the daemon restart, never
spare a question). A hint restarts a daemon only after it has run ten
minutes (`unit_restart::MIN_RAN`): something that rewrites a watched file
again and again costs at most one restart every ten minutes, and the daemon
is asked in between. Exponential Desktop's own theme bridge, when on, writes
`~/.config/environment.d/90-ede-theme.conf` at each login (`exponential-theme
sync`, whether or not its content changed) and removes it at logout: a
watched change, so with the bridge on, every login costs one daemon restart
(when idle, after the next reload).

The manager is asked through a client of its own (`private_bus.rs`: zbus's
peer-to-peer client panics on systemd 259's replies). systemd's manager
drops a call that reaches it together with `BEGIN` or right after it,
unanswered; so `BEGIN` goes on its own and the first call is sent again
every 400 ms (a new serial, any answer taken) until one is answered, never
past the 10 s the manager gets. Every call it makes only reads. Measured in
the eDE VM (systemd 259), eight connections each:

| The first call | Answered |
| --- | --- |
| in the same write as `BEGIN` | 0 of 8 (each after the full 10 s) |
| in a write of its own right after `BEGIN` | 4 of 8 (run 10; 6 of 8 in run 9) |
| 200 ms after `BEGIN` | 8 of 8 |
| sent again until answered (shipped) | 8 of 8 (5 needed one resend, about 0.4 s) | The daemon decides itself: it restarts only when the
manager confirms it is the unit's main process and loaded its units after
it started, and only when idle (no live session, none starting, no sign-in,
agent update, CI job, update or member space in flight, no other process in
its unit), so a restart loses nothing of the person's.

What this does not stop, said plainly: the permission is the daemon's, and
anything running as the person can reach the screen through the daemon (its
agents' tokens in their environment, the account key it reads, its
`settings.json`, its data and config directories), as after any Allow, until
#EXP-2805 and the sandbox. The unit is the person's file
(`~/.config/systemd/user/exponential-daemon.service`): they may replace it
wholesale, and it is judged by the same properties, never by where it lies.
Anyone who can become root (a member of the `docker` group can, without a
password) is past all of it, the root-held withdraw included. An old signed release still counts down to the floor.

**Once per app (#EDE-327 piece B).** Computer use, Screen memory and Voice's
screen reads are asked once per app, for the app's lifetime; the grants
service keeps the answer (above), so restarts, logins and updates ask
nothing, and the person withdraws it in Settings.

- **The CLI's identity** is its server and account: `exponential-cli:` and the
  first 16 bytes of `sha256("exponential-cli\0" + server without a trailing
  slash + "\0" + account)` in hex. The daemon states both in its `hello`
  (`runs_on`, set once at `run_host`, with the address the server answered
  for its token at that start, `get-session`); a new `hello` after an
  account switch (`exec_self`: same pid, new examination) binds again. A
  CLI that names neither is refused `needs_update`; a `hello` that states
  nothing is refused silently.
- **The prompt** names the app "Exponential" only for exactly
  `https://app.exponential.at`, else "Exponential, connected to {host}"
  (`http://` shown when the server is not TLS). Its body starts "Signed in
  as {email}." with the server's answer, else "Signed in to a different
  account than the one you allowed." when another CLI identity is granted
  (`screen-permissions.json` `prompt`). A lifetime answer never becomes this
  unit's Allow or the backoff of a hash.
- **Proven start**: the unit as the manager loaded it, byte-checked, its
  main process started by the person's manager, uninjected, the release
  list verified, Yama above 0, and its start environment inside
  `signed::DAEMON_ENV` (systemd's own service names, the login's session
  values, the XDG base directories at their defaults, `EXP_ACCOUNT` and
  `EXP_INSTANCE`, `LC_*`), read from `/proc/<pid>/environ` at the
  examination and again at every `hello`. Anything else is refused, never
  asked, with its class (a Settings row and one shell notice per program per
  login): `injected` (a preload, code written over or anonymous code; dev
  builds too), `not_daemon_service` (moved main pid, a drop-in, a reload, a
  manager that is not root's record, a lost watch), `needs_update`,
  `ptrace_open` (Yama 0), `not_defaults` (another `EXP_*`, moved
  directories, any name outside the list: `SSL_CERT_*`, proxies). A lost
  watch writes `watch_lost`: one restart through the manager gives a proven
  start. At every `hello` and call, and right before any question is shown,
  a trusted process is checked again: no tracer, no code written over, no
  executable mapping its examination did not see (a file that is neither
  its executable, root's nor one it mapped then), no writable and
  executable mapping, Yama above 0.
- **Read before trusted**: on a real seat the compositor always talks to
  the grants service. Until both its `entries` and this login's `holds`
  were read, everything is refused (a socket that is missing, masked or
  failed refuses, never falls back to the examination alone; a failed read
  is asked again, sooner each time up to a minute). A change kept here and
  not yet by the service (a withdraw, a Stop) stays laid over every later
  read; a withdraw or Stop the service did not keep is sent again until it
  is, and Settings is told (`screen_permission_not_kept`). The helper marks
  every change it makes (`/var/lib/exponential-desktop/screen/<uid>.changed`)
  and the compositor reads the answers again then and at every
  examination.
- **Settings** (the shell's root connection only): `screen_permission`
  carries `grants` (app, permission, `granted|denied|withdrawn`, host,
  email); `screen_permission_switch {app, permission, on}` raises the
  sealed prompt for on ("Settings asks for it, for as long as this app is
  installed.") and answers `{allowed}` after the person; off withdraws at
  once, ends that app's computer use, sends `permissions_changed` to its
  connections and answers once the service kept it. Only for an app the
  person was asked about, named by the host it was asked under (else
  `invalid`); without a grants service (nested) it answers `unavailable`.
- **Stop** is a hold on that chat's root, every permission, for the login:
  "Stop takes the screen back from this chat. Another Exponential chat,
  including one this chat wrote to, can still use the screen until you stop
  it too." `screen_run_holds` answers per chat (a computer-use registration
  counts for its process on any connection); the capturer fails closed
  while any root holds that permission, and under Agent space only. The
  one way back is the tray's sealed "Allow again" element (#EDE-340, not
  built yet), which releases the root's holds; until it lands only a
  logout clears them.

Exposure, as the person reads it: "Until the system-owned daemon (C), a
program running as you can make the daemon work for an account or server it
chooses (you are asked once, the prompt naming it), can use your screen
through anything the signed-in account's server sends — including work it
queues itself with your saved sign-in — through the agent program your
settings name and programs it starts through your PATH and the environment
it passes on to them, and through a repository's agent hooks while a run
works in it."

Known limits: two or more backends run as separate processes that are not
the unit's main process and never state `runs_on`, so they are refused
`not_daemon_service`; a `hello` before `run_host` (the start's race) is
refused silently and the next one is bound; a unit loaded on demand
(#EDE-338) is still trusted on the manager's view, a same-user program's
way in that the exposure sentence covers until C.

```toml
# /etc/exponential-desktop/control.toml (sudo; a VM or CI machine, or a yes that outlasts the login)
[[allow]]
path = "/usr/bin/exponential-ctl"      # as /proc/<pid>/exe names it
principal = "root"                     # or "computer-use"
# sha256 = "…"                         # optional: only that content

# What weakens a real session comes from this file only, never from the
# person's compositor.toml (any process of theirs can write that one):
# [control]
# consent = false                      # the gate off: the token is a bearer again
# [session]
# helpers = "units"                    # the units start the helpers (services.sock comes back)
```

A person's `compositor.toml` that says `consent = false` or `helpers =
"units"` is not followed in a real session: the compositor logs it once at
the start and keeps the gate on and the helpers its own.

```rust
let mut ede = ede_protocol::Client::connect_env()?;   // $WAYLAND_DISPLAY + the token file (or $EDE_TOKEN), gated as above
for w in ede.windows()? { println!("{} {:?}", w.id, w.title); }
// Anyone else: a grant of its own, minted from the root token and no wider than it needs.
let mut agent = ede_protocol::Client::connect_as(SessionId::new("my-agent")?, vec![Capability::Capture], None)?;
```

### One run's use of the screen: `confirm_screen_run` (#EXP-2804, #EDE-327)

Computer use is asked once per app, for its lifetime (Danny: never once
per run, per login or per turn). Nothing here asks: before a run drives or
sees the person's own desk, the app registers it with `confirm_screen_run
{session, run, root}` on a root-grant connection (`run` = an opaque id the
app chooses per run or turn; `root` = the session's root session, pinned at
the session's first registration; an older app's `summary` and `continues`
are read and ignored; `permission`, absent = `computerUse`, is the run's,
fixed until its registration ends), and the compositor answers at once from what it knows
itself, never from the app's word (`screen_use_verdict`, one chain in
`crates/ede-compositor/src/screen_run.rs`, in this order):

| reason | when |
|---|---|
| `not_registrable` | `permission` is `screenMemoryRead`: Screen memory reads its store, never the live screen, and never registers a run |
| `other_permission` | the session's live registration is under the other permission: a run that only sees never becomes one that controls (nor back) without ending first (logged) |
| `not_allowed` | the registering connection has no process the compositor read, or that process does not hold the run's permission (`consent::Gate::holds`, by the app the compositor examined; until the grants store: the signed app, the signed CLI daemon, a developer build the person allowed, for computer use only; voice for nobody) |
| `withdrawn` | the person took the app's permission back in Settings (said once the permission's store exists; until then `not_allowed`) |
| `locked` | the session is locked |
| `bad_root` | no `root` named, or another than the one pinned at the session's first registration (logged); a check without a root is refused, never keyed by the session's own id |
| `unstated` | this connection has not said whether the Work screen is Agent space only (`set_space_only`): a restart never reads as "off" |
| `space_only` | the app said its Work screen is Agent space only (`set_space_only {on: true}`) |
| `not_listening` | a voice registration, or one made for a spoken or ARC turn (`spoken`), while a declared hearing app is not listening (Voice listening, below) |
| `taken_back` | the person took the screen back (Escape during a hold, the tray's Stop on any row) from the session's tree: its pinned root, every session pinned to it and the session itself. No timer undoes it; it is a hold on that root in the grants service for the login (every permission), so it outlives a compositor restart. The one way back is the tray's sealed "Allow again" element (#EDE-340, not built yet; its press calls the compositor's `screen_allow_again(root)`, no op reaches it); until it lands, only a logout clears the login's holds |

Else `{allowed: true}`. A run registered under `computerUse` sees and
controls the person's desk; one under `voiceScreenRead` (a spoken turn or a
call) only sees it: its grants hold `capture` alone and it may capture the
person's outputs and windows, and every other op answers it as it answers a
run that never registered (an allow list: an op added later is closed to it;
a new person-desk gate asks `allows`, only capture asks `sees`). What the
compositor guarantees is per permission, what the person allowed the APP:
"voice only sees" holds against the app only where the app lacks Computer
use, since a session may register under `computerUse` once its voice
registration ended if the app holds that permission.
Stop is per chat (Danny, option (b)): it takes the screen back from that
chat's tree (its lineage root, so also the chats it started), never app-wide.
What the person reads (tray, Settings, the exposure text): "Stop takes the
screen back from this chat. Another Exponential chat, including one this chat
wrote to, can still use the screen until you stop it too."
Voice listening (#459, `voice_listening {listening}`): the hearing app says
whether it listens. One state per declared hearing app, in the compositor's
memory for the login (the app says it again after every reconnect), and ONE
generation for the login, moved on at every closing event: `false` (Mute,
voice off or moved, sign-out, a call's end, a call taking the microphone),
a declaring app's disconnect (it stays not listening until it says so again)
and the lock. No hearing app declared = listening. While any declared app is
not listening, a `voiceScreenRead` hold check carries no generation
(`listening` absent) and a voice or spoken registration is refused
`not_listening`; a closing event ends every voice registration and every
spoken one at once, with held input let go in the same call. The host
records the generation at a spoken turn's first check and ends the turn on
any other: `true` never reopens a running turn. `true` only from the signed
app (examined, checked again; a process never examined is refused); `false`
from any process outside an agent space, so Mute never fails. Muting this
desktop's app also stops turns heard on a phone that would see or act on
THIS desktop; a call's end closes every running spoken turn here; a turn
hosted on another machine is not reached. Exposure: "A program running as
you outside an agent space can start the Exponential app under its control
and speak for it to the desktop."
Both are registrations alike: a tray row with Stop, and Stop, Escape, the
lock and Agent space only end them the same way. `set_space_only {on}` (root-grant holders; not
stored, the app says it on the registering connection first and at every
change of its pick) ends every registration at once when on. Agent space
only refuses both registrations (computer use and voice's seeing run); Screen
memory's reads go through the same `screen_use_verdict` in their own change. Every registration (allowed or
refused, and why), every end and every take-back is logged with the
session, the run and the registering process and executable, so which
session used the screen can be told afterwards.

What stays exposed: once Exponential is allowed Computer use, every session
of it, also one misled by something it read, can see and control the
screen without a further question. The person's signals and ways back are
the banner, the computer-use tray's row with Stop, Escape while a run holds
the keyboard and pointer, and the lock; Agent space only is their standing
no for computer use, refused by the compositor as well as by the app.

**Whoever holds the `computer-use` principal can always SEE the person's
screen**: its own root connection captures the person's outputs and windows,
and reads `list_windows` with titles and app ids (screen memory's
excluded-apps filter needs the app ids; blanking them would make it fail
open) and `list_workspaces`, without any registration (the app's screen memory; not per run). A run's
registration governs CONTROL and its own captures:

- A registration is for (session, run). Only grants computer use minted with
  `run_id = run` (`mint_grant`, `Client::mint_for_run`) for that session,
  and channels opened on them (a channel is of its grant's run), use it.
- On the person's desk, input, the hold and its release, the clipboard,
  focus, the window ops, the layout and the workspaces exist only through
  such a grant. The principal's own root connection does none of them,
  registered or not; any other computer-use grant does them only while its
  (session, run) is registered. Agent spaces are not affected.
- Unregistered, computer use mints and opens no `input:person` for the
  session, and its grants capture none of the person's outputs or windows.
- Gated behind a run's registration on the person's desk: `input`, `hold_input`,
  `release_input`, `pointer_position` (polled, a movement trace),
  `bind_shortcuts` and `unbind_shortcuts`, `subscribe`'s events of the
  person's desk (an unregistered grant hears only its own spaces'),
  `open_services` (media and sound act with `ui` alone), every clipboard op, `focus_window`, `close_window`,
  `move_window`, `minimize_window`, `restore_window`, `toggle_desktop`,
  `window_action`, `set_keyboard_layout`, `switch_workspace`,
  `move_to_workspace`, and capture of the person's outputs and windows.
  `pick_region` is never a computer-use grant's. Launching on the
  person's desk is no grant's at all (`launch` is a space
  grant's, `launch_entry` the shell's). Open unregistered, to every
  grant: `list_windows` (unregistered, a grant computer use
  minted gets every window with ids, geometry and state but no title or
  app id: a title is content; a space's own list keeps its titles; the
  principal's own connection keeps both), `list_outputs`, `list_workspaces`,
  `list_keyboard_layouts`, `space_readiness`,
  `space_of_process`. Computer use's banner is the app's own window and
  needs no op. ePilot's process grant (`epilot`, `{capture, ui}`) is an
  ordinary grant now: it reads the lists; screen memory captures on the
  app's root connection only.
- The lock, logout and Agent space only end every registration at once.
- A registration ends on `end_screen_run {session}` (`run` and `keep` are
  read and ignored: nothing is parked), the tray's Stop (`park_session`),
  the person's Escape during a hold (every session whose connection held
  it), the lock, logout, Agent space only, the registering connection's end
  (the app keeps it open for the run), another run's registration for the
  same session (a "run" is the app's to define: per turn, or across a
  chat's turns), and a restart (it is kept in memory only). The session's
  per-run grants (all but its space grant), with what was opened on them,
  end with it at once, not at their expiry.

**The registrations in force (#EDE-340).** The computer-use tray has a row
for every tree with a registration for the person's screen, also for a run
without an agent space: one per (pinned root, permission), in the order
they were made. `list_screen_runs` answers them: `[{session, permission,
spoken}]`, `session` = the tree's pinned root (never a run's own
session; the shell names the row by the root's title), `permission`
`computerUse` or `voiceScreenRead` (absent = `computerUse`), `spoken` = one
of them was made for a spoken turn; no row has an end time (a permission
lasts until it is withdrawn or stopped). `list_screen_rows` answers the
whole permissions group: `{runs, reads, stopped}`: `runs` as above;
`reads` = the chats that READ without a run (`screenMemoryRead`,
`voiceScreenRead`), recorded at each `allowed` answer of the per-read check
by the pinned root (never the app's own capturer) and forgotten 2 minutes
(`READ_SHOWN_SECS`) after the newest, at a withdrawal in Settings and at a
restart, `[{session, permission, at}]` (`at` = epoch ms cut to the minute,
first read first); `stopped` = the stopped chats' roots, the grants
service's holds of this login. `screen_runs.changed` (no data) tells the shell to read
again, at every change of the rows (a registration, its end, a take-back,
the lock, Agent space only, a closing event); it also reads with every list
of the spaces (2 s with a space, 10 s without), which heals a word lost
with a connection. `take_back_screen {session}` is the row's Stop:
`screen_run_taken_back` on the tree that root names, as the person's Escape
(every registration in it ends at once with its grants, and it is refused
`taken_back`), and holds `computerUse`, `screenMemoryRead` and
`voiceScreenRead` for that root through the grants service (so a restart
keeps the stop; a logout ends it); the tree's agent spaces go on, a space's
Stop (`park_session`) holds its chat the same way. A Stop on an id the
compositor never pinned, registered or saw read does nothing. **Allow
again** is no op: the compositor draws it itself (Tier A, black in every
capture) over each stopped row of the shell's tray popup, at the place the
shell names (`place_allow_again {places: [{session, x, y, width, height}]}`,
popup-local, at most 320 x 48, one per chat; a place outside the popup or
for a chat that is not stopped is dropped; none while locked or under a
fullscreen window), and only a press and release of the person's real seat
on it counts (never the `input` op, bindings, an agent's seat, a held seat,
the lock): it releases that chat's holds (`Ede::screen_allow_again`). As
the sealed prompts' arming, a button counts only once its place and chat
stood unchanged and visible for 500 ms AND the person's own device (the
backend's motion events, nothing else) then moved the pointer INTO it; any
other motion of the person's pointer (an agent driving the desk, the
`input` op's person path, a warp) disarms it, a driven motion between the
press and the release spoils the click, and a new place, a moved or resized
popup re-arms the wait. The shell sends a place only where it is drawn
whole inside its own row. What stays: the compositor knows only the chat's
root id, so a COMPROMISED shell could draw one chat's button beside another
chat's title; an agent merely driving the shell cannot move a button under
the person's pointer or click it for them. Only the person's own MOUSE (or touchpad) arms and presses it: touch and
tablet input do not reach it (the compositor's input handles neither yet),
so a person with only a touch screen clears a Stop by logging out (real
touch under the same rules is on #EDE-340's list). A VT switch away or
back makes every button stand anew; eDE does not blank outputs (no DPMS). The ops and the event are the shell's alone, by connection (the shell the compositor
started): the app, any other holder of the root grant, a run, a space grant
and an anonymous connection are refused. The rows need a new shell and a
new compositor, which ship in one package: an older shell never asks, an
older compositor does not know the op and the shell stops asking. Any other
failure of the read is an error in the shell's log, keeps the rows last
told and is tried again (0.5 s doubling to 10 s). With root's `[session]
helpers = "units"` the compositor does not start the shell, so it refuses
the read and the tray has no such rows.

### ePilot on eDE (#EDE-23)

ePilot (`apps/desktop/crates/epilot`) drives an eDE session through this
socket instead of XTest: `XDG_CURRENT_DESKTOP=Exponential` and the socket
present = the eDE backend (`epilot::backend_name()` says `eDE`). A run on
the person's desk works only through a grant minted for it
(`mint_for_run`) after that run's `confirm_screen_run` registration, never the
process's own (`capture`, `ui`) grant; screen memory and the doctor read
(capture, `list_windows`, `list_workspaces`) on the app's root connection
and control nothing. A tool call is `input` (keysyms, so the compositor's
layout decides the key) / `capture` / `list_windows`; its lock is
`hold_input` on a connection of its own, so the IDE's banner and Esc work
as on X11.

What this promises, and what not: once you allowed Exponential Computer
use (asked once, for the app's lifetime), its runs see and control your
screen through ePilot's tools without a question per run (a program a run
starts from its shell is not held to the registration yet: #EXP-2843);
every session of it can, also one misled by something it read. The
banner shows while a run drives; Esc while it types or clicks, Stop in the
computer-use tray and the lock take your screen back, from that run for
good; Agent space only keeps every run off your screen.
Screen memory is separate: while it is on, the
last ten minutes of your screen live only in the app's memory (#EXP-2818);
a crash dump can hold the newest frame. The Exponential app itself can see
your screen without a question (screen memory, the banner); it cannot
control it. Headless test: `EDE_COMPOSITOR=<target>/debug/exponential-compositor
cargo test -p epilot headless_ede` (in `apps/desktop`); the gate's `ede` job
runs it on every PR that touches eDE or ePilot (#EDE-140).

## Apps (#EDE-20, #VAPP-273)

`APPS.md`: Mint's default apps against what eDE keeps, replaces with the
shell and settings, or rewrites as Apps packages on the Engine; Calculator,
System Monitor and Software are listed there with what each needs first.

### Apps on the Engine (#VAPP-273)

The shell hosts `eengine` (docs/spec/apps.md §16): every
`/usr/share/exponential-desktop/apps/*.app.json` (the factory apps the
package installs from `apps/ede/apps`; `EDE_FACTORY_APPS_DIR` overrides)
and every `~/.config/exponential-desktop/apps/*.app.json` (next to the
`ui/` documents; `EDE_APPS_DIR` overrides; a file of the same name replaces
the factory one) is one app, validated by genUI's own
validator at boot (a refused one is logged and skipped) and run as an
exported app would run on the desktop runner: the same `app`, `consent`,
`permissions` and `toast` surfaces (`packages/eengine/fixtures/runner.json`),
the identity `local` (this device, no account), the host kind `ede`.
Records of every app live in one `SqliteRecordStore`
(`~/.local/share/exponential-desktop/apps/records.sqlite`; `EDE_APPS_DATA_DIR`
overrides), their files next to it, each app's grants in the keyring (or
its `vault.json` without one).

- **The login (#EXP-2782):** signed in, the apps are the published packages
  of EVERY team of the account at once (its `apps` shape); no team is ever
  current. One `SyncedRecordStore` serves the account (the synced
  `app_records` as the cache, the account's `app_record_outbox` as the one
  queue, tRPC `apps.records.*` out, the same providers the IDE uses,
  `sync::app_outbox`), each app under the server's app id and only its own
  team's rows. Files, grants and the viewer (the account's user with their
  role on that team, `team_members`) are each team's own. An app published
  or a team joined boots beside the running ones; an unpublished app or a
  left team closes only its own. A package two teams publish runs twice
  (its windows name the team). Opening a Local desktop closes the apps and
  runs the installed packages over the local records.
- **The window:** the start menu lists each app with the installed
  applications; on the login (#EXP-2782) one entry per running team app,
  named like its window ("<app> · <team>" when two teams publish the
  package; an installed package of that id is reached through them), whose
  `ede_launch {app: <server app id>}` opens that team's window. Leaving a
  Local desktop sends the Exponential app `exponential://login` (no team).
  `ede_launch {app: <package id>}` opens its window, a plain
  toplevel of the shell process whose app id is the package id (the
  taskbar groups it under the launcher's entry; `--open-app <id>` opens one
  at start, for the goldens). Closing it leaves the app in the background;
  a widget's press or a notification tap opens it again.
- **Widgets (C26):** a screen with `widget: {template, size: s | m | l}`
  paints that template on its own layer surface on the `bottom` layer
  (over the ground, under the windows), stacked down the top-right of the
  panel at `shell-layout.json` `widgets` (160 px cells, 16 px gap, 16 px
  margin inside the panel's 10): `s` = 160×160, `m` = 336×160, `l` =
  336×336. Its `records:` sources stay live while the window is closed; a
  press that navigates opens the window on that screen.
- **Capabilities:** the desktop's natives (`files`, `notifications`,
  `photos`, `print` over the portals, `eengine-desktop`) and eDE's own
  `windows` (`windows_list`), `focus` (`focus_window`) and `launch`
  (`launch_app`), each an `ask` scope the package's manifest must declare
  (the consent sheet asks once, in the window). They reach the compositor
  over ede-protocol with one `ui` grant minted for the apps, never the
  shell's root token; `launch` starts the launcher's desktop entries.
  `shell.edit` stays host-only: no app can declare it.
- **`shell_edit`, the desktop's own agent:** the chat's local runs (#EDE-58)
  get one more tool on their hub, next to the noun subset: `shell_edit
  {name, document}` writes a shell document after genUI's validation (a
  refused one answers its issues, nothing written), asks the person once
  per run in the sealed consent dialog, then runs `exponential-ui set`,
  so the edit is committed and Version history undoes it. That is the
  host-only `shell.edit` of the catalog: the shell's agent has it, no
  app ever does.
- **The apps' tools on that hub:** every running app's `exposes` list as
  `<app>__<tool>` (the app = its package id with dashes,
  `at-exponential-notes__list_notes`), run as the web's apps broker runs
  them: a `records` tool reads the app's rows through the same records
  query (`list` with a named query and the run's own keys, `get` by id) or
  writes through the instance (`upsert`); an `action` tool runs one of the
  exponential nouns of the Local desktop via the app. `upstream` and
  `agent` runs have no seam on a desktop and stay unlisted; `admin` tools
  never show.
- **The factory apps:** `apps/ede/apps/notes.app.json` (Notes: a records
  kind, an action, a screen with a widget) ships with the package;
  `exponential-shell`'s tests boot it on the Engine.

## The theme bridge: `exponential-theme` (#EDE-19)

Foreign apps look like the shell: `crates/ede-theme` generates, from the
same `packages/design-tokens/tokens.json` the web, the natives, the IDE and
the compositor's own text use, GTK 3 and 4 settings (`settings.ini` and a
`gtk.css` of `@define-color` over the Adwaita and libadwaita names, so
Adwaita-dark and every libadwaita app take the palette: backgrounds,
cards, the white selection, the destructive red), a Qt palette for
qt5ct/qt6ct (`colors/ede.conf`, Fusion; without them Qt's own `gtk3`
platform theme reads the GTK settings), `environment.d/90-ede-theme.conf`
(`XCURSOR_THEME`, `XCURSOR_SIZE`, `EDE_ICON_THEME` for the launcher,
`QT_QPA_PLATFORMTHEME`) and `~/.icons/default/index.theme` for X11
clients, and sets `org.gnome.desktop.interface` to match (libadwaita and
the GTK portal read it). The GTK theme, icon theme, cursor theme and
fonts are the first installed of a short preference list (Adwaita-dark;
Papirus-Dark, Yaru-dark, Yaru, Adwaita; Bibata, Adwaita; Inter, Ubuntu
Sans, Cantarell), each overridable in `[theme]` (below). With snapd
(#EDE-196) a theme the installed snaps carry too comes first
(`gtk-common-themes`: Yaru-dark, Adwaita, …, read from snapd's
`/v2/connections`): snap apps draw with the same names, and
snapd-desktop-integration no longer asks at every login to install a
Papirus theme snap.

Every file it writes starts with a marker line; `exponential-theme remove` deletes
only those, puts a person's own file back from `*.before-ede` (moved
aside once on the first apply) and restores the previous gsettings
(`$XDG_STATE_HOME/exponential-desktop/theme-before.json`). `exponential-theme sync` applies or
removes as `[theme] bridge` says: exponential-theme.service runs it at login
before the shell and `remove` at logout (the person's other desktops keep
their own look), the Theme page's switch runs it after `ede_config`
wrote the key, and exponential-session exports the environment file before the
compositor starts so its cursor matches. `exponential-theme print` shows the
choice and the files; `--files-only` skips the live environment and
gsettings (CI, tests). Nemo stays the file manager and file dialogs stay
GTK through the portal delegate (#EDE-15), both themed through this.

## Agent spaces: a systemd slice per space (#EDE-138)

What an agent launches into a space runs in a systemd scope of the space's
own slice, in the person's user manager:

```
app.slice/app-exponential_p<compositor pid>.slice    all spaces: CPU quota, memory, oomd
  └─ app-exponential_p<pid>-s<n>.slice               space n: memory, tasks
       └─ exponential-p<pid>-s<n>-<k>.scope          launch k
```

- **Out of the login session.** The person's apps stay in their login
  session scope; a space's processes are in none.
- **Limits, the person's to set** (`[spaces]` below, read at a space's
  first launch): all spaces together half of the cores and half of the
  memory by default, one space 30 % of the memory. `systemctl --user status
  'app-exponential_p*.slice'` shows them. The CPU limit is a quota: the
  person's apps are in a sibling of the whole user manager, so a weight
  inside it could not keep spaces below half of a busy machine.
- **How many, and the memory they share.** `[spaces] max` spaces at once
  (unset: one per GiB of what all spaces may use: 8 GB of RAM = 4, 16 GB =
  8, 64 GB = 31, at most 32), `[spaces] launches` programs each (32). The
  spaces SHARE their memory: one may take up to its 30 % while the others
  are still, so together they are promised more than the 50 % they have.
  The fence is room: a new space is made only while what the spaces hold
  (anonymous and shared memory of their slice) plus one still space (1 GiB:
  a browser page measured 0.5 to 0.9 GB) fits under 90 % of their
  `MemoryMax`.
- **Wrapper spaces** (`[spaces] wrappers`, 0 = off; docs/spec/app-wrappers.md
  17): a wrapper's app keeps its profile in
  `$XDG_DATA_HOME/exponential-desktop/wrapper-homes`. Limits: the data
  directory above it must be the person's and closed to others, but a
  group-writable one passes when its group is the person's own primary
  group; without a user manager the pid is the app (what it
  forked does not hold the key); a profile nested deeper than 128
  directories is not deleted; the profiles are out of agents' reach only
  once agent sessions are sandboxed (#EDE-145), so `wrappers` stays 0
  until then.
- **Over its limit, a space loses its biggest program** (#EDE-192). A
  space's `MemoryMax` is where the kernel ends a program, inside the
  space's own slice, at once, whether or not systemd-oomd runs. No slice
  has a `MemoryHigh`: under it the kernel throttled a space just short of
  its `MemoryMax` and ended nothing (only systemd-oomd did, 39 s later, by
  the pressure of the person's whole user manager). No space swaps: with
  swap a space at its limit first writes out what it may swap and stalls
  while the disk is busy (15 s measured), and its swap is the person's;
  an idle space stays in RAM, within its `MemoryMax`. The kernel ends one
  program per OOM, the biggest (by its `oom_score_adj` too):
  `memory.oom.group` stays 0, and from systemd 253 a launch's scope has
  `OOMPolicy=continue`, so the launch's other programs and the other
  spaces run on (systemd 252 ends the whole scope: the launch, or the
  space's own user manager with all it started). An app the space's
  own user manager starts in a scope of its own (a snap, a flatpak)
  keeps that manager's default (`OOMPolicy=stop`): when the kernel picks
  one of its programs, the whole app ends. What a space keeps in tmpfs
  (`/dev/shm`, a tmpfs `/tmp`) no kill frees. Together the spaces are
  held the same way at their `MemoryMax`, the biggest program of any
  space first. A space that thrashes on its programs' files short of a
  kill is systemd-oomd's, where it runs: it watches the slice of all
  spaces at 30 % memory pressure for its usual time
  (`ManagedOOMMemoryPressure=kill`), below the 50 % at which Ubuntu and
  Fedora watch the person's whole user manager, and ends the scope that
  reclaims most before it looks at the person's services.
- **A full desktop gives way** (#EXP-1514, D 10). A space lives as long
  as its session, so when a NEW one does not fit (the count or the room),
  the space unused longest closes for it: one neither driven nor captured
  by its own grant for 10 minutes (a space never used counts from its
  creation) and not busy (its keeper said `space_busy` in the last 90 s:
  its session's turn runs). For room as many give way as it takes, what
  each holds read from its own slice, planned before one closes. Only
  when none may does `create_space` answer `limit` (`N spaces at most`,
  `no memory for another space: …`), and then none closed. A session's own
  space is always found again first.
- **Grants and the clock.** An expired grant leaves the list in the 1 s
  tick. A space whose owner holds no live space grant closes after 30
  ticks; after the wall clock jumped ahead of the ticks (a suspend) no space
  closes for 5 minutes, one space grant's life, so its keeper can renew.
  The log and the doctor's line say the numbers. Without a user manager:
  4 spaces and 32 launches in all, as before.
- **Homes on disk.** A launch's `XDG_CONFIG_HOME`, `XDG_CACHE_HOME`,
  `XDG_DATA_HOME`, `XDG_STATE_HOME` and `GNUPGHOME` are in
  `$XDG_CACHE_HOME/exponential-desktop/spaces/p<compositor pid>/space-<n>/`
  (a cache: no backup wants an agent's browser profile), removed at the
  close; the next compositor's start removes what a gone one left. Only
  sockets and the bus are in the runtime directory, a tmpfs the person's
  session shares.
- **The environment is an allowlist**: of the compositor's, a launch gets
  who the person is, the language, `PATH`, the desktop's name and the
  toolkits' hints, nothing else (no `SSH_AUTH_SOCK`, `TMUX`, `STY`,
  `NOTIFY_SOCKET`, `DOCKER_HOST`, keyring or gpg-agent variables). It gets
  a tmux server (`TMUX_TMPDIR`) and screen sessions (`SCREENDIR`) of the
  space's own: an agent's `tmux` never opens in the person's server.
- **The close ends everything.** The space's slice is stopped (SIGTERM,
  SIGKILL two seconds later), then the kernel ends what is left in its
  cgroup (`cgroup.kill`): a process that started a session of its own, a
  scope that asked not to be killed, a launch that was still on its way in.
  The compositor never waits for the user manager in its event loop.
- **The compositor's end ends everything.** With lingering on (the
  Exponential daemon turns it on) the user manager outlives the person's
  logout, and nothing else would stop what a space left. A compositor that
  ends by itself kills what is in the slice of all its spaces and waits (3 s
  at most) until the user manager has taken the slice away. One that is
  ended from outside (the session's SIGTERM, a crash) stops nothing:
  `exponential-session` then runs `exponential-compositor space-end <pid>`,
  which does the same for it. What is still left (the session supervisor
  died too) is stopped at the next compositor's start.
- **How.** A launch is four programs in one process: `exponential-compositor
  space-run` makes the slices when the space has none (`busctl`), becomes
  `systemd-run --user --scope`; in the scope `space-enter` is the first
  program (the entry of every scope into a space: it asks the space guard
  below, then becomes the next), and `space-exec` takes the
  caller's environment from its standard input and becomes the program. No
  D-Bus library in the compositor; nothing the caller chose (a variable, an
  `LD_PRELOAD`) reaches a program outside the scope or an argument. A launch
  that gets no scope does not run, and a compositor that found its user
  manager never starts one outside a scope: when the user manager is gone
  later, `launch` answers `unavailable`.
- **Needs** a systemd user manager on the session bus, systemd **252** or
  newer (the first that hands the cpu controller to the user manager), a
  unified cgroup hierarchy (cgroup v2), and `systemd-run`, `busctl` and
  `systemctl`. Without one of them (Ubuntu 22.04 has systemd 249, a
  container has no user manager) spaces work as before for the whole run:
  launches run in the login session, without limits, and end by their
  process group. The log says so once at the session's start, and
  `exponential-compositor doctor` asks the same questions for its line
  `Agent spaces`.
- **The space's own user manager and bus.** At a space's first launch the
  compositor starts `systemd --user` for the space, in a `Delegate=yes`
  scope of its slice (`exponential-p<pid>-s<n>-session<k>.scope`): the
  space's directory is its runtime directory, and it can load only the
  units written into `<space dir>/units` (its bus, nothing of the
  distribution's or of `~/.config/systemd/user`). Its `dbus.service` is the
  space's ONE session bus (`<space dir>/bus` and an abstract
  `/tmp/dbus-ede-<random>`, which strict snaps can reach), with what it
  activates (dconf, gvfs, portals with the GTK backend; screen capture,
  remote control, shortcuts, notifications and inhibit are `none` in the
  space). Every launch of the space gets that bus and waits for it in its
  own process. So `snap run`, Ptyxis, `systemd-run --user` and anything
  that asks "the" user manager for a scope find the space's, and their
  scopes are in the space's slice. A manager that ends is started once
  more; when it ends again the space closes (its session's next call reads
  "new and empty"). Needs `dbus-daemon` (the packages depend on it).
  A Flatpak installed for the person alone (`flatpak install --user`) is
  not there in a space: its installation is under `XDG_DATA_HOME`, and a
  space has its own; system-wide ones are (#EDE-158). Such a launch is
  refused with why, and so is a caller's `FLATPAK_USER_DIR`: the person's
  installation is never shared, so a space's `flatpak install`, `update`,
  `uninstall` or `remote-add` never writes into it. `flatpak run` asks
  the person's user manager for its scope whatever the environment says,
  so the compositor finds such a scope of a space's (its first process is
  a launch of the space's, or a child of one) within a second and moves
  its processes into a scope of the space's own manager. They are then
  under the space's limits and end with it, and what is still outside at
  the close is ended by the kernel.
- **Drawing in a space: on the CPU, unless the space draws on the GPU**
  (#EDE-162, [below](#agent-spaces-on-the-gpu-ede-162)). A space in
  software takes shared-memory buffers only, so a frame drawn on the GPU
  cannot reach it. OpenGL and EGL apps get Mesa's software driver
  (llvmpipe) by themselves. Vulkan apps would pick the GPU and then fail,
  so while a space renders in software its programs see lavapipe, Mesa's
  software Vulkan, alone (`VK_ICD_FILENAMES`, which Chromium's SwiftShader
  may replace; a launch may set neither it nor `VK_DRIVER_FILES`). The
  packages recommend `mesa-vulkan-drivers` (Arch:
  `vulkan-swrast`); without it a Vulkan app does not start in a space, and
  the doctor says so. The cost: 3D apps and games are slow or do not run
  in a space, and every frame is drawn on the processor. A WebGL page or a
  spinning 3D view keeps one or more cores busy; the space's share of the
  processor (`[spaces] cpu_quota`) caps it.
- **An Xwayland of its own.** X11 apps launched into a space get
  `DISPLAY=:<10 or more>` (never `:0`): an Xwayland started at the space's
  first launch, whose Wayland client belongs to the space's desk (it binds
  the space's seat and output only) and whose window manager puts its
  windows on the space's desk; the person's X server and window manager
  are untouched. One that dies is started again at the space's next
  launch; it ends with the space (its socket and lock go). Its CLIPBOARD
  is the space's: an X11 copy there is the space's selection (the agent
  reads it, the space's Wayland apps paste it), and a copy by the space's
  Wayland apps or by the agent pastes in its X11 apps. Only the X11 app
  holding the space's keyboard reads it, and the person's clipboard and
  X11 CLIPBOARD are never involved. A drag the space's X11 app starts runs
  on the space's seat. A space that closes in the middle of a paste ends
  it there (an agent's read is answered `unavailable`). An X server you
  start yourself inside a space (Xvfb, Xephyr, a nested compositor) must
  take `:10` or higher: the guard refuses a space's connect to a one-digit
  display (#EDE-341), so a server on `:0`–`:9` is unreachable from the
  space's own clients.
- **A space's Xwayland costs the space (#EDE-149).** Right after its start
  it leaves the person's login session for a scope of its own in
  `app.slice` (`exponential-p<compositor>-s<space>-x11-<n>.scope`) whose
  one limit is one space's `MemoryMax` (no swap): what an X11 app makes
  it hold is counted there, and at the limit the kernel ends it (the next
  launch starts another). Never a CPU quota or a `MemoryHigh`: those
  would slow the server down, and its window manager asks it on the
  compositor's thread. Those questions may wait 200 ms a second all
  together: a server that keeps them waiting longer (stopped, short of
  memory, or flooded so that every answer comes late) is cut off and
  ended, so it costs the person's frames that once at most. Without the person's user manager it stays in the
  session's scope.
- **X authority, both sides.** Every Xwayland of the compositor admits
  only a client that shows its cookie (MIT-MAGIC-COOKIE-1). The person's
  file is `$XDG_RUNTIME_DIR/xauth_<wayland socket>`. Its path stays the
  same for the compositor's life, and it reaches every way the person's
  apps start: the compositor's children (the shell's launches among them)
  get `XAUTHORITY`, and `exponential-session --ready` hands it to the user
  manager and D-Bus activation with `DISPLAY` (terminals and services
  inherit it from there). A space's file is
  `$XDG_RUNTIME_DIR/xauth_<wayland socket>-space-<n>`, with a new cookie
  for each of its servers; only its launches get it, and it goes when the
  space closes. The `xauth_` names are the ones snaps can read: `snap run`
  copies only an `XAUTHORITY` under `/tmp`, and the x11 interface lets a
  snap read `/run/user/<uid>/xauth_*`. The cookie keeps other users (and
  unauthenticated clients) out and gives each desk its own credential. The
  cookie separates users; the space guard refuses a space's connect to a
  one-digit X display from inside the space, on both of its sockets
  (#EDE-341) — it separates well-behaved programs, not a barrier against one
  that works around it; the person's apps are not given a space's display or
  cookie. A snap app in a space that the
  space's Wayland socket refuses (its AppArmor admits only
  `/run/user/<uid>/wayland-N`) draws through the space's Xwayland.
- **Browsers get the space's profile.** Snaps and Flatpaks keep their data
  under the person's `HOME`, which a space's own directories do not
  change. Without a profile of the space, its Chromium would hand its
  window to the person's running one (a window on the person's desk), or
  browse in the person's signed-in profile, and Firefox would say "already
  running". So a known browser started in a space gets a profile of its
  own. The Chromium family (Chromium, Chrome, Brave, Edge, Vivaldi, and
  their binaries started by name: `chrome` of Chrome, Chrome for Testing
  and Playwright, `chrome-headless-shell`, `headless_shell`, `msedge`,
  `vivaldi-bin`, and Opera) gets `--user-data-dir=`; Firefox, LibreWolf,
  Zen, Floorp and Waterfox get `--profile <dir> --new-instance`; GNOME Web
  (Epiphany) gets `--profile=<dir>`, an instance of its own. A caller's
  `XRE_PROFILE_PATH` or `XRE_PROFILE_LOCAL_PATH` is refused: Firefox reads
  them ahead of `--profile` (#EDE-187). For a browser of the system the
  directory is in the space's home. For a snap or a Flatpak (its command,
  `snap run`, `flatpak run`, or Ubuntu's `/usr/bin/firefox` script that
  runs the snap) it is in the app's own data, the one place it may write:
  `~/snap/<name>/common/exponential-space/p<pid>-<space>` or
  `~/.var/app/<id>/exponential-space/p<pid>-<space>`. It is removed when
  the space closes, and what a crashed session left there goes at the next
  start. A launch that names its own profile (Playwright always does, in a
  temporary directory) keeps it, and the space makes none, unless that
  profile is, or is inside, one of the person's:
  `~/.config/{chromium,google-chrome*,BraveSoftware,microsoft-edge*,vivaldi*,opera*,mozilla,librewolf,zen}`
  (and the same under `$XDG_CONFIG_HOME`), `~/.local/share/epiphany` (and
  under `$XDG_DATA_HOME`), `~/.mozilla`, `~/.librewolf`, `~/.zen`,
  `~/.floorp`, `~/.waterfox`, or
  a known browser's `~/snap/<name>` or `~/.var/app/<id>` outside its
  `exponential-space`, each followed through links and `..` from the
  launch's directory. Such a launch is refused (#EDE-186), and so are
  Firefox's `-P`, `-ProfileManager` and `-CreateProfile` (they go to the
  person's `profiles.ini`), a profile flag that names no directory, and a
  Chromium `--profile-directory=` that is a path, not a name.
  Chromium and Electron apps (VS Code, VSCodium) also always get
  `--password-store=basic` (the space's bus would activate an empty
  keyring whose new-password prompt the browser waits on forever,
  #EDE-350) and `--enable-unsafe-swiftshader`, so their WebGL can fall back to software,
  and `--use-angle=swiftshader` while the space renders in software, with
  their own profile as with the space's. A snap
  of the Chromium family also gets `--ozone-platform=x11`: it exits where
  the space's Wayland socket is refused, rather than falling back. Firefox
  gets no switches (it switches to software WebRender by itself), and the
  space's own profile a `user.js`: no first-run or privacy-notice tab, no
  translation popup, no quit confirmation, no tabs restored (#EDE-350). A browser
  of the system that is not on the list runs like any other program and
  keeps its data in the space's own directories. A snap or Flatpak the list
  does not know is refused when its `.desktop` file says it is a browser
  (`Categories=WebBrowser`, or it opens `http`/`https` links): it would use
  the person's profile and may open on the person's desk (#EDE-166).
- **The person's Xwayland starts again** when it dies, on the same display
  if it is free (any free one-digit display otherwise) and with the same
  cookie file, so the `DISPLAY` and `XAUTHORITY` the session was given stay
  right. Its X11 windows are let go of, and its
  X11 copy goes too. It waits 1 s after the first death, and 2, 4, 8, 16,
  30, then 60 s after each further death of a server that ran less than
  a minute. After 8 such deaths in a row it is not started again, and X11
  apps return at the next login. Each death is logged as an error, which
  diagnostics report.
- **Not a security barrier.** The slice guards against the accidents of
  ordinary programs. A program that wants to can reach the person's apps
  and data; don't rely on a space for programs you don't trust. The
  sandbox for agent sessions is the planned barrier and is not built yet
  (#EDE-145).
- **The close also ends what got out** (#EDE-183). A close ends the slice
  and the launches' process groups. It also ends every process the
  compositor ties to the space some other way: it descends from one of the
  space's launches, or the space's directory is in its environment. That
  holds wherever the process's cgroup is now, and also for a process that
  left its launch's group. Each one is told to end, and killed after 2 s.
  Until then a space still counts as there for the polkit prompt's class
  (#EDE-143), so such a process never gets the person's keyboard prompt.

## The space guard: `exponential-space-guard` (#EDE-146, #EDE-147, #EDE-148, #EDE-157)

Without the guard, a space's programs could open the person's microphone
and camera, switch their radios off (`/dev/rfkill`) or type into their
session (`/dev/uinput`). The guard applies to the space's programs.
It is the one privileged part of eDE; with it the kernel refuses every
`open()` and `mknod()` by a program of the space of:

| devices | why |
|---|---|
| `/dev/snd/*` (116), OSS (14) | the microphone (and the speakers) |
| `/dev/video*`, `/dev/v4l-subdev*` (81), DVB (212) | cameras, libcamera, video capture |
| `/dev/input/*` (13), `/dev/uinput` (10:223) | input devices; `ydotool` |
| `/dev/hidraw*`, `/dev/usbmon*` (their majors read from `/proc/devices` when the guard starts) | HID reports (keyboards with a vendor's udev rule, security keys), USB traffic |
| `/dev/rfkill` (10:242) for writing | `rfkill block all` turns Wi-Fi and Bluetooth off |
| `/dev/i2c-*` (89) | `ddcutil` switches monitors off |
| `/dev/bus/usb/*` (189) for writing | PTP cameras, libusb capture |

whoever owns the node and whatever its ACL says, also for root in the
space, for a snap with its `camera` interface, a reopen through
`/proc/<pid>/fd`. Everything else (the GPU, ttys, fuse, `/dev/null`) is as
before; WebAuthn keys, game controllers, adb and WebUSB do not work in a
space. The person's own processes are not affected. The table is
`crates/ede-space-guard/src/devices.rs`; the program is generated from it
and tested in an eBPF interpreter on every device.

It also refuses a space's programs, for `connect()` and a datagram's
`sendto()`, the unix sockets of (`crates/ede-space-guard/src/connect.rs`):

| path | why |
|---|---|
| `/run/dbus/system_bus_socket` | no system bus in a space: no `loginctl lock-session` or `terminate-session`, no `systemctl suspend`/`reboot`, no `nmcli networking off`, no `udisksctl mount`, no `pkexec` |
| `/run/user/<uid>/bus`, `/run/user/<uid>/.dbus-proxy/…` | the person's session bus and their Flatpaks' proxies (their portals hand out camera streams) |
| `/run/user/<uid>/systemd/…` | the person's user manager: nothing leaves the slice through it (also not `flatpak run`'s hard-coded socket: the Flatpak stays in its launch's scope) |
| `/run/user/<uid>/exponential-desktop/…` (but the spaces' own directory) | eDE's control socket (lock, log out with the root token) and `services.sock` (power, network) |
| `/run/systemd/private`, `/run/systemd/io.systemd.*` | PID 1 for root (`sudo reboot`), logind's Varlink (`sudo -i` would get a new login session) |
| `/tmp/tmux-<uid>/…`, `/run/screen/…` | the person's tmux and screen servers run what they are sent outside the space |
| `/run/wpa_supplicant/…`, `/run/hostapd/…`, `/run/tailscale/…`, `/run/mullvad-vpn`, `/run/cloudflare-warp/…` | `wpa_cli disconnect` (a member of `netdev`), `tailscale down` and the like |
| `/run/docker.sock`, `/run/user/<uid>/docker.sock`, `/run/libvirt/…`, `/run/incus/…`, `/var/lib/incus/…`, `/var/lib/lxd/…`, `/var/snap/lxd/…` | daemons that act for their group as root, and a rootless docker of the person's |
| `/run/…/pulse/native`, `/run/…/pipewire-<n>[-manager]`, `/dev/shm/jack…` | the person's sound servers: the microphone (a space has no speakers either), also as a snap's launch helper spells them (`/run/user/<uid>/snap.<name>/../pulse/native`) |
| `/run/…/<wayland-N>` | the person's Wayland socket (#EDE-145): a program that names it (`WAYLAND_DISPLAY=/run/user/<uid>/wayland-1`) opens its windows on the person's desk. Its name is the one the directory of spaces carries (`<wayland-N>.spaces`, which `enter` hands the guard), and every path under `/run` ending in it is refused: also a snap's link to it (`/run/user/<uid>/snap.<name>/wayland-N`, which the snap's desktop launcher makes) and a Flatpak's bind of it (`/run/flatpak/wayland-N`). A space's own socket is in its directory, and eDE's socket is never `wayland-0`, the name a space's Flatpak gives the space's own |
| `/tmp/.X11-unix/X<0..9>` and its abstract socket | the person's and the machine's X servers (#EDE-341). A one-digit display is the person's or the machine's; a space's own Xwayland takes `:10` and up, so a space's programs are refused a one-digit display from inside the space, and given their own. Refused under `/tmp` by the socket's last component and by the exact abstract name |
| any path with `/../` | so no other rule is walked around by spelling |

It reads the address as the caller passed it, bounded by its length
(libdbus passes no NUL), before the kernel looks the path up; an address
whose family is not AF_UNIX is refused (a misread layout fails closed). It
guards against accidents: it does not stop a program that sets out to
reach the person's sockets. The person's X server's abstract socket is
refused too (#EDE-341): a space's X clients are not given the person's
display.

Third, a signal program (#EDE-157, `crates/ede-space-guard/src/signals.rs`):
without it, a program in a space could end the person's apps and their
session. Where the kernel runs
BPF LSM programs (`bpf` in `/sys/kernel/security/lsm`; Linux 6.5 or newer),
the guard refuses a space's programs every signal to a process outside the
space with `EPERM`, but signal 0 (`kill -0`, is it there?). Inside the space nothing changes (its user manager, bus and
launches signal each other as before); the person still signals a space's
processes. Where the BPF LSM is off (Ubuntu 24.04's default list), spaces are
still offered: the probe's `probe signals` answers why not, readiness
carries `signals: open`, and the doctor's line says that programs in a
space can end your apps (`exponential-space-guard probe` prints
`signals closed` or `signals open: <why>`).

The package also ships `/usr/share/polkit-1/rules.d/00-00-exponential-agent-spaces.rules`:
polkit answers NO for every action a space's program asks for (polkit
takes a space's programs for the person's active session, so suspend,
reboot, network and mounts would pass without a prompt). It costs about
4 ms per polkit check of a process of the person's user manager (measured
on Ubuntu 26.04), and polkitd checks one at a time, so a flood of such
checks slows every authorization on the machine. It never answers YES;
when it cannot decide, it asks for an administrator's password instead of
passing. An earlier rule that answers wins (polkit sorts all rule files
by name: hence `00-00-`). logind's `Lock`/`Terminate` for the session's
owner never ask polkit: the connect program closes those. The session
checks that the rule is read: a probe in a space asks for the
package's action `at.exponential.desktop.space-probe`, which the rule
answers with a challenge; readiness and the doctor's line need it.

- **What it is.** `/usr/libexec/exponential-space-guard`, a system service
  started by `exponential-space-guard.socket` (`/run/exponential-space-guard.sock`;
  the package links it into `sockets.target.wants`, so it is `static`:
  `systemctl mask exponential-space-guard.socket` turns it off). It ends
  after 10 minutes without a request.
- **Fail closed.** When the guard is installed, every launch into a space
  runs `exponential-compositor space-enter --guard` first, inside its scope:
  it asks the guard (`enter <spaces>`) and becomes the program only on `ok`.
  A guard that is busy, down or broken means the launch does not run;
  without a user manager or with the guard's socket gone, `launch` answers
  `unavailable`. Nothing of that depends on what the guard answered at the
  session's start: the session only asks it for readiness and the doctor,
  which reads what the running session decided (`<wayland-N>.guard` beside
  its socket). Uninstalled, launches run as before, and the doctor says so.
- **A guard from before** (#EDE-145). The session's probe asks
  `probe wayland`. A guard from before the person's Wayland socket was
  refused answers it `not a request`; the session then asks `probe`, and
  the doctor names the person's Wayland socket among what is open in a
  space (its state file says `wayland open`).
- **Its three capabilities, no root.** A user of its own (`DynamicUser`),
  `CAP_BPF` and `CAP_NET_ADMIN` (to load and attach cgroup programs),
  `CAP_PERFMON` (the connect program reads the address it is asked about,
  and the signal program is an LSM program),
  nothing else; no network, no home directories, the system read-only, a
  narrow syscall set. What a compromised guard could do with them: attach
  cgroup programs to any cgroup (also refusing devices or sockets to other
  users' processes) and, with `CAP_BPF` and `CAP_PERFMON`, load tracing
  programs that read kernel and process memory.
- **What a hostile caller can make it do.** Anyone on the machine can ask.
  It acts only for a caller in a space of the caller's own user, so the
  most a caller can do is restrict its own user's programs: take sound,
  cameras and input devices away from its own processes. It writes no
  file, never undoes anything and touches no other user. A space's
  programs cannot undo it. No user can starve another:
  each user has two requests in the guard's hands at most (users without a
  runtime directory, such as a user namespace's subordinate ids, share
  two), each request gets one second from connect to its line, and
  `space-enter` asks again after `busy` within its 5 s. At most 64 live
  spaces per user and at most 4 directories of spaces carry its rules; a
  closed space frees its place.
- **Not a security barrier** (#EDE-145). The guard closes what ordinary
  programs would reach by accident; a program that wants to can still
  reach the person's apps and data. The sandbox for agent sessions is the
  planned barrier and is not built yet.
- **Needs** cgroup v2, Linux 6.7 or newer (the unix connect hook) with BTF,
  lockdown below `confidentiality`, and a kernel that loads both programs
  (`exponential-space-guard probe` prints `ok` or why not); the signal
  program also `bpf` among the kernel's LSMs (`lsm=` on the kernel's
  command line where it is not).

## The grants service: `exponential-grants` (#EDE-327)

Computer use and the screen reads (Screen memory, Voice) are asked ONCE PER APP, for the app's lifetime. Root keeps the answer, so nothing the person's programs can write decides it:

- **Store:** `/var/lib/exponential-desktop/grants/<uid>`, one JSON document per person, root's alone: the file is 0600 and the directory 0755 (so the compositor can watch it for changes; a listing shows only uids). Per app (a CLI identity `exponential-cli:<32 hex>`, below; an unsigned program's `sha256:<64 hex>`; the signed app holds none, it is let in by its examination) and permission (`computerUse`, `screenMemoryRead`, `voiceScreenRead`) it holds a state (`granted`, `denied`, `withdrawn`). A signed app's grant also keeps the key id and release floor it was given under. No entry = never asked. The compositor reads the person's entries through the service (`entries`), never the file; a read that fails counts as no grant.
- **Holds:** a Stop on a reader or a run is kept per login and per root session (the whole tree; one chat, never the whole app: "Stop takes the screen back from this chat. Another Exponential chat, including one this chat wrote to, can still use the screen until you stop it too."; a hold names `{"root": …}`, an `{"app": …}` scope is refused) under `/run/exponential-grants/holds/<uid>/<login>` (directories 0700, files 0600, made and checked by the service, not left to a umask). It outlives the app's connection and a compositor restart, and it goes with the login. The compositor reads them through the service (`holds`).
- **The record of the checked compositor:** `/run/exponential-grants/trusted/<uid>/<login>` (root's: directories 0700, file 0600, written only after a full check, gone with the login). It names the process (pid, start time, boot id), its executable's and every code mapping's device and inode, its parent's the same, and the installed release. It is never a grant by itself: it only says "this process is the one we checked". The compositor is checked in full at its first request of a login: it asks `entries` once it holds DRM master and logind has marked its session active, and again each time the session becomes active (a VT switch back included) until a record exists, because the full check needs both and a login that only checked while inactive would later fall to "log out and in again"; later requests from that same process get the re-check: same pid, start time, uid and login (from its cgroup, every time); still non-dumpable, AT_SECURE, no `LD_*`; its executable the recorded inode; every code mapping a root file on disk or a deleted file it was checked with (an upgrade); its parent the recorded one, still without a preload. So an eDE upgrade on a running desktop takes nothing away, and a crash's restart after an upgrade is checked in full against the parent this login recorded. With no record and a deleted executable the answer is "log out and in again".
- **Tiers:** `grant`, `deny` and `release_hold` (the granting direction) also need the seat's DRM master and an active seat0 login, and a release at least `/usr/lib/exponential-desktop/min-version-for-grants` (a package raises it for a release that fixes the gate itself; until the next login nothing new is allowed). `withdraw`, `hold`, `entries` and `holds` need the re-check alone, so they work while locked, switched away or mid-upgrade. Independent of the service, the compositor applies a Stop and a withdraw at once in its own memory and only persists them here, retrying while the service is unreachable.
- **Verbs** (one JSON line on `/run/exponential-grants.sock`): `grant`, `deny`, `withdraw`, `hold`, `release_hold`, and the reads `holds` and `entries`. Nothing else is accepted, and no request carries a path or free text. There is no wire `restore`: allowing again is a `grant` after the person's sealed Allow.
- **Peer check:** every request is checked against the asking process, each time. It must be `/usr/bin/exponential-compositor` running with AT_SECURE and non-dumpable (its `/proc/<pid>/environ` and `mem` are root's; the `/proc/<pid>` directory itself always shows the person), with no `LD_*`, no tracer, no seccomp filter or `no_new_privs`, the service's own user and pid namespaces and the host's mount namespace, and no executable mapping that is not root's (anonymous code only where Mesa's JIT, a root `libLLVM`/`libgallium`/`*_dri.so`, is mapped, and at most one writable-and-executable region of at most 16 MiB with a root GL dispatch library mapped). Its parent must be `exponential-session`, which itself must carry no `LD_PRELOAD`/`LD_AUDIT` and map only root's code (a library path such as `LD_LIBRARY_PATH=/opt/x/lib` passes when what it loads is root's). A preload from the person's login files refuses every grant with a plain reason ("your session starts with LD_PRELOAD …: remove it and log in again"); the desktop itself still starts. `exponential-session` closes every descriptor it inherited and drops every channel variable (`WAYLAND_SOCKET`, `EDE_*` but the person's own settings) before it starts the compositor. Above `exponential-session` the chain must reach the logind session's leader within two hops (logged once per login at the full check): the leader runs as root from a root file (lightdm's session child, gdm's session worker), and anything between (gdm's `gdm-wayland-session`) runs as the person from a root file. Any other chain fails closed. The session must be an active local wayland session on seat0 of the asker's uid. Decisive: it holds the seat's DRM master. The service runs as root with `CAP_SYS_PTRACE` alone, to read the compositor's `/proc` files and take a copy of its DRM descriptor.
- **The compositor's own environment:** with AT_SECURE it sets no core size (`RLIMIT_CORE 0`), an empty signal mask, the default action for every signal its starter ignored (but `SIGPIPE`) and a 077 umask at its start (the programs it starts get the person's umask back). It keeps only its own allowlist of variables (the display, locale, `LC_*`, exactly `EXP_DIAGNOSTICS`, `EXP_FRAME_STATS` and `EXP_UI_PRIORITY`, its exact `EDE_*` settings, `LIBSEAT_BACKEND` only as `logind`, `seatd` or `builtin`); `XDG_RUNTIME_DIR` is `/run/user/<uid>` (the person's, 0700) and the session id comes from its cgroup, not from its starter; Mesa's shader cache is off; and its own `PATH` is `/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin`. The person's `PATH` and every other variable go aside and reach only the programs it starts (a panel terminal has the person's `PATH`). The tools it runs itself (`systemd-run`, `gdbus`, `systemd-inhibit`, ...) must be root's files in root's directories that nobody else may write.
- **Its crash reports:** it is never made dumpable, not even at a crash, so it gets no crash monitor and no minidump. Its own signal handler writes a thinner report from inside: the signal and its code; where the fault address lies (a system file under `/usr/` or `/lib` and its offset; any other file, a client's shared memory included, only as "client or shared file mapping", with no name and no offset; other mapped memory; unmapped; or the null page), never its value; the crashing thread; the program counter; and the return addresses a frame-pointer walk and a stack scan find (at most 64), each kept only when it lies in a file's code and written as module and offset; and the build id of its executable. No memory, registers or other threads. Its panics print and send only where they happened, the payload's type and a hash of the message, never its text, and the breadcrumbs of every report it sends keep only their category, level, time and a hash of their message, no values. A caught panic's text in a log line is that hash too. The environment cannot steer its reports: `EXP_SENTRY_DSN`, `SENTRY_ENVIRONMENT`, `SENTRY_TRACES_SAMPLE_RATE` and `EXP_FORCE_CRASH` are ignored; only the server's cached answer counts. A dev or nested compositor (no AT_SECURE) keeps the full minidump report.
- **Settings' helper:** `exponential-screen-permission withdraw|restore [<app> <permission>]` (pkexec; without the two, the CLI's computer use) also writes into the store: `withdraw` keeps the app's permission withdrawn, `restore` forgets a withdraw or a stored Don't allow, so the app is asked once again. It never grants.
- **Packaging (M1):** the package runs `setcap cap_sys_nice+ep /usr/bin/exponential-compositor` at every install and upgrade, and the install fails when `getcap` does not show it or `fs.suid_dumpable` is 1. The file capability is there only for AT_SECURE and for the first moments: an exec with file capabilities alone leaves the process dumpable (the kernel compares only the ids), but while it holds `cap_sys_nice` no process of the person's may attach or read it; its first system call is `PR_SET_DUMPABLE 0`, its next drops every capability. Between the exec and that first call, only the file capability keeps a tracer of the same uid out (it lacks the file's capabilities, so the kernel refuses it): the capability must never be removed, even though the compositor never uses it. Under AT_SECURE, glibc removes its unsafe variables (`TMPDIR`, `LD_LIBRARY_PATH`, `GCONV_PATH`, ...) from the compositor's environment: `exponential-session` hands the person's values over in `EDE_SESSION_STRIPPED_ENV`, which the compositor takes out of its own environment at its first instruction and gives back only to the programs it starts. Its helpers (the shell, the services daemon) still go without every `LD_*`, `MALLOC_*` and `GLIBC_TUNABLES`; the apps the panel starts get them back from the saved person environment.

## Agent spaces: readiness (#EXP-1514, #EXP-2011)

eDE 0.2.29 and before say `spaces` in their hello and nothing else: no
device offers a person's runs a space there. From the flip on every
compositor that makes spaces also says `space-readiness`, and
`space_readiness` is what offers a space to people (ePilot makes one only
after a `ready` answer, cached for 30 s). It answers from what holds NOW:

1. **`no_user_manager`**: the person's systemd user manager as the
   session's start found it, and as it is now: `systemd-run`, `busctl`,
   `systemctl`, `/usr/lib/systemd/systemd` and `dbus-daemon` there, its
   private socket (`$XDG_RUNTIME_DIR/systemd/private`) there, and the
   memory and pids controllers given to it (`user@<uid>.service`'s
   `cgroup.controllers`), or a space's limits would not hold.
2. **`guard`**: the space guard installed and its probe answered, and
   polkit refusing a space's process (the package's rule is read).
3. **`session`**, the latch: once a space's session failed to start (its
   user manager could not start, or ended), until a session start
   succeeds (a manager that runs and whose bus is there). What failed is
   refused: a compositor whose launches run in scopes never starts one in
   the person's login session, and one that lost its user manager answers
   `unavailable`.

There is no `driver` block: on every driver a space's apps start, on the
GPU where the driver is proven and in software elsewhere (below). Each
answer that differs from the one before is logged with its cause
(`agent spaces are not offered (guard): …`); the device's doctor shows
the row Agent space (Ready, or why not) and `exponential doctor` names
the cause.

## Agent spaces on the GPU (#EDE-162)

A space's apps draw on a GPU, as they would on the person's desk: Vulkan,
OpenGL/EGL and a browser's WebGL in hardware, instead of llvmpipe, lavapipe
and SwiftShader.

- **Which GPU** (`[space_gpu] device`, read at the compositor's start):
  `auto` takes, of the cards with a GPU driver and a render node:

  | The machine | Spaces render on |
  |---|---|
  | one GPU (a desktop with a dGPU and no iGPU, most laptops) | that GPU |
  | two GPUs, no battery, the displays on one (a desktop: monitors on the dGPU, an idle iGPU) | the one the displays are not on: the person's game keeps its GPU to itself |
  | two GPUs and a battery (a laptop: the iGPU drives the panel, the dGPU sleeps) | the one driving the displays: the dGPU stays asleep |

  `auto` takes only drivers proven for spaces (`nvidia`, `i915`, `xe`); on
  any other (AMD, nouveau, a VM's GPU) spaces render in software and the log
  says why. Naming a render node opts in on any driver
  (`device = "/dev/dri/renderD128"`); proving AMD and Mesa as the main GPU
  is #EDE-164. `software` keeps spaces in software; so do safe mode, no GPU,
  a renderer that turns out to be llvmpipe, and NVIDIA without explicit sync.
- **What it is.** One renderer for all spaces, opened at the start on a
  helper thread: its own EGL display on the render node
  (EGL_EXT_platform_device: no display, no DRM master), its own context at
  low priority where the driver has one; the person's renderer is not
  touched. A space's clients get the spaces' own linux-dmabuf (that GPU as
  the main device, explicit modifiers only) and drm-syncobj; the person's
  clients, a space in software and a space's Xwayland never see them (X11
  GL apps in a space draw in software; glamor per space is #EDE-163). Its
  programs see exactly that GPU's Vulkan driver and lavapipe
  (`VK_ICD_FILENAMES`, as in software; lavapipe alone where that driver is
  not installed): a Vulkan app takes the space's GPU, never the person's.
  A browser in it keeps hardware ANGLE: of F3's software switches it gets
  only `--enable-unsafe-swiftshader`, ANGLE's own fallback.
- **The person's frames come first.** A space's tick builds no renderer
  elements and imports nothing. A capture is drawn after the person's frames
  of that turn, read back asynchronously (a fence the loop waits on, never
  the thread), at most once per space per 50 ms and 100 ms of the thread per
  second for all spaces. A space's app presents at most once per tick of the
  space's clock (60 Hz in use, 10 Hz unwatched): an app that renders faster
  (vsync off) has its extra frames held and dropped. GPU work an app never
  presents (compute) is not bounded by that: the GPU choice above is what
  keeps it off the person's GPU. `EXP_FRAME_STATS=1` prints the spaces' cost
  on the person's thread every 5 s; `EDE_HEADLESS_GLES=/dev/dri/renderDN` (a
  measuring rig) draws a headless compositor's own output on a GPU, as udev
  draws a monitor, to measure the person's frame times beside spaces.
- **The safety net: an app whose GPU path fails falls back to software.** In
  a space on the GPU, any of these latches the space back to software:
  - a launch that ends non-zero or by a signal within 10 s without any
    client of it having drawn (vkcube's missing present queue, ANV's
    swapchain abort, a Wine or GLFW X11 Vulkan app: X11 apps draw through
    the space's Xwayland and always count as not having drawn), or that
    starts dumping a core within those 10 s without having drawn (counted
    at once: writing the core can keep a crashed app alive for half a
    minute);
  - a GPU buffer the space's GPU cannot import, or more than 32 a second
    from one client (refused; a window that cannot be drawn shows a grey
    placeholder);
  - a GPU buffer whose fence never fires within 2 s;
  - a lost GPU context (every GPU space).

  Its later clients and launches then draw in software, the running ones
  stay as they are. The agent reads "X ended at start on the GPU (...);
  this space now draws in software: start it again" with its next
  screenshot. After three such spaces in one run, new spaces start in
  software.
- **What the net does not catch:** an app that draws and then shows black or
  freezes, a blank canvas inside a window that draws. The hand proof per
  driver is the only check for those, which is why `auto` takes proven
  drivers only.

## Config

`$XDG_CONFIG_HOME/exponential-desktop/compositor.toml`, every key optional; a broken file is
logged and ignored.

```toml
background = "#0a0a0a"
xwayland = true       # or --no-xwayland

[keyboard]
layout = "de"         # unset = /etc/default/keyboard's XKBLAYOUT (and variant, options), else xkb's us
repeat_delay = 400
repeat_rate = 30

[windows]
snap_threshold = 12   # px; 0 = off
edge_tiling = true
panel_margin = 10     # the IDE look (#EDE-48): the work area (maximize, tiling, Super+Up/Left/Right, new windows) is the output minus the panel's zone, inset by this many px on every side; 0 = flush

[lock]
command = ["swaylock", "-f", "-c", "000000"]   # any ext-session-lock client; empty (the default) = the sealed lock, `exponential-sealed lock`
on_suspend = true     # lock before suspend and on `loginctl lock-session` (udev)

[idle]
lock_after = 600      # seconds without input; 0 = never

[protected]
app_ids = ["org.example.Bank"]   # on top of the built-in list

[spaces]              # what agent spaces may take of this machine (#EDE-138); the defaults:
# max = 8             # spaces at once; unset = one per GiB of memory_max (rounded), at most 32
launches = 32         # programs one space may have launched at once
cpu_quota = 50        # percent of all cores, for all spaces together
memory_max = 50       # percent of the memory, for all spaces together
space_memory_max = 30 # percent of the memory for one space (at least 2 GiB, never more than memory_max)
tasks_max = 4096      # processes and threads of one space
wrappers = 0          # service spaces at once (an app wrapper's app, docs/spec/app-wrappers.md 17), beside max; 0 = off

[space_gpu]           # the GPU agent spaces render on (#EDE-162)
device = "auto"       # or "software", or a render node: "/dev/dri/renderD128" (taken whatever its driver)

[theme]              # the bridge (#EDE-19), read by exponential-theme, not the compositor
bridge = true        # false: exponential-theme sync removes what it wrote
icons = "Papirus-Dark"   # gtk, cursor, cursor_size, font, monospace, font_size likewise; unset = the first installed preference

[diagnostics]        # Settings › About › Send diagnostics (#LOGS-2)
send = true          # false (or EXP_DIAGNOSTICS=0): no crash, performance or log reports

[session]            # read at the compositor's start (#EDE-172)
helpers = "compositor"   # a real session's own: the compositor starts the shell (under exponential-ui supervise), the polkit agent, the portal and the services daemon itself; "units" here is not followed (only root's control.toml, see ede-protocol)

[secrets]            # read at the compositor's start (#EDE-316)
enabled = false      # true: the compositor starts exponential-secrets for the Keys window (see "Secrets")

[control]            # read at the compositor's start (#EDE-172)
consent = true       # a real session's own: the root token's gate (see ede-protocol); false here is not followed (only root's control.toml)
```

`helpers = "compositor"` (#EDE-172 P4; a real session's default since eDE's flip, P14): each helper runs
in a scope of its own (`systemd-run --user --scope --slice=session.slice`,
`exponential-shell-p<compositor pid>-<n>.scope` and so on, logs under the
same names: `journalctl --user -t exponential-shell`), with its channel at
fd 3 (`EDE_CONTROL_FD`) and a Wayland connection the compositor made
(`WAYLAND_SOCKET`; the supervisor asks for one per shell it starts), in an
environment without `LD_PRELOAD`, `LD_AUDIT`, `LD_LIBRARY_PATH`,
`GCONV_PATH`, the GL/GBM driver paths, PipeWire's module paths or any
`VK_*` override (Vulkan's implicit layers are off but Mesa's
device_select), and is started again when it ends. Their units stay
installed and off (`ConditionEnvironment=!EDE_HELPERS_SPAWNED`, which every
process the compositor starts gets and `exponential-session --ready`
exports); a copy started by hand finds no channel and ends. The services
daemon's fd 3 is its intake (#EDE-172 P13, no `services.sock` then). The compositor,
the supervisor, the shell, the lock, the polkit agent and the portal refuse
ptrace (`PR_SET_DUMPABLE 0`) once their first roundtrips are done. The
portal (#EDE-172 P7) holds its grant (`capture`, `input:person`, `ui`) on
its channel; one that D-Bus activation starts in such a session finds no
channel and ends, the compositor's copy owns the bus name. The share
chooser takes the size it covers from the ask's `size` (else its first
output).

## Diagnostics (#LOGS-2)

`crates/ede-observability`: the Sentry SDK in every long-running binary (#ERR-29: the compositor, `exponential-session`, `exponential-services serve`, `exponential-shell`, `exponential-sealed`, the portal and `exponential-ui supervise`, each with its own `component` tag; panics, `error!` events, `warn!`/`info!` breadcrumbs and logs, transactions, native crashes; the shell and the sealed surfaces, where the person's content passes through, send only WHERE a line was logged, never its text: `Trail::Places`),
OFF unless the signed-in account's server turns it on. Nothing is baked in: the server of the first
account in the IDE's shared `accounts.json` answers `GET <server>/api/monitoring/config?platform=ede`
(`{"enabled", "dsn", "environment", "tracesSampleRate"}`), the answer is cached in
`$XDG_CACHE_HOME/exponential-desktop/monitoring.json` and applies from the NEXT launch (no network
before the desktop starts), and every envelope is POSTed to the server's tunnel
`<server>/api/monitoring`, never to the collector. No account, no cached answer, `{"enabled": false}`,
`[diagnostics] send = false` or `EXP_DIAGNOSTICS=0` = off.

- release `exponential-ede@<version>`; environment = `SENTRY_ENVIRONMENT`, else the server's, else
  `dev` (debug build) / `prod`; traces = `SENTRY_TRACES_SAMPLE_RATE`, else the server's, else 0.1;
  errors 1.0.
- Privacy: `send_default_pii` off, no hostname, the user is the account's pseudonymous id only;
  `Authorization`, cookies and every key matching token|secret|password|key|ticket|session|dsn are
  `[Filtered]` in events, breadcrumbs and logs (`scrub.rs`, unit-tested).
- `EXP_SENTRY_DSN`: a local development override naming the project (still through the tunnel).
- The compositor: every drawn frame is timed; one of 33 ms or more is a `ui.frame.long` transaction,
  a `ui.frames` transaction carries each minute's p50/p95/p99/max, and a heartbeat every 50 ms on the
  main loop turns a block of 100 ms or more into a `ui.hang` transaction (a loop stuck for 2 s is a
  warning event from the watchdog thread). At most one long-frame or hang span a second.
- Symbols: release builds carry line tables, which `packaging/split-debug.sh` moves into
  `<name>.debug` files before packing (the shipped binaries stay as small as before);
  `build-ede.yml` uploads them to GlitchTip on releases (`sentry-cli debug-files upload`).
- `EXP_FRAME_STATS=1`: the same frame times as a stderr summary every 5 s, Sentry or not:
  `frame stats 5.0s: 300 frames (60.0/s) avg 2.10 ms, p50 2.0, p95 4.5, p99 8.0, max 12.3 ms; 0 long (>= 33 ms); 0 hangs (max 0 ms)`.

## Lock, idle, input methods, protected surfaces

The lock screen is a client of `ext-session-lock` (the genUI shell's, later;
`swaylock` today), or with no `[lock] command` the sealed lock
(`exponential-sealed lock`, above). From the lock request on, every output draws only that
client's lock surface (black until it draws), only it gets keys and clicks,
and bindings are off except Ctrl+Alt+F1…F12. If the lock client crashes the
session stays locked (black) until a new lock client takes over; a second
client can neither lock over it nor unlock it. Super+L, `[idle] lock_after`
(held off by idle inhibitors such as a playing video), the `lock` op,
`loginctl lock-session` and suspend run `[lock] command`, or the sealed lock
when it is empty; before suspend a logind delay inhibitor waits up to 2 s for
the lock to show. `ext-idle-notify` is there for
the shell's screen blanking.

Protected surfaces are never captured, lent or driven: the lock screen,
polkit and keyring prompts, pinentry, ssh askpass and password managers
(`ede_compositor::protected::BUILTIN`, matched by app id, WM_CLASS or the
process's executable), plus `[protected] app_ids`. Captures draw them black
(`backend::capture_elements`; a locked session is black altogether), agent
input to them is refused, a virtual keyboard cannot type into them, and an
input method loses its keyboard grab and stays off while one has focus.

Only installed input methods get the virtual keyboard and the input-method
manager (`zwp_virtual_keyboard_manager_v1`, `zwp_input_method_manager_v2`;
#EDE-172): a client of the person's socket whose process runs one of the
root-owned files of `DEFAULTS` (`crates/ede-compositor/src/handlers/input_method.rs`:
`/usr/bin/fcitx5`; `/usr/bin/ibus`, `/usr/libexec/ibus-ui-gtk3` and
`/usr/libexec/ibus-wayland`, or `/usr/lib/ibus/…`; `/usr/bin/squeekboard`;
`/usr/bin/maliit-server`) or of `/etc/exponential-desktop/input-methods.toml`
(`paths = ["/usr/bin/wvkbd-mobintl"]`; it counts only as a file root owns and
only root may write, and so must each path it names), in the compositor's
user namespace. Every other client sees neither: `wtype`, a copy or a rename
of an input method elsewhere (the log names it), an input method in a
flatpak. text-input-v3 stays every app's, and an agent space's clients see
neither manager, as before. Start ibus with `ibus start --type wayland`, or
fcitx5 with `fcitx5 -d`.

Try it on real hardware (Danny; never from a session another display server
owns): `sudo apt install swaylock`, put the `[lock]` block above in the
config, log into **Exponential**, then check: Super+L locks and the password
unlocks; `loginctl lock-session` locks; `systemctl suspend` and wake shows
the lock screen, never the desktop; `pkill -9 swaylock` while locked leaves a
black screen, and `swaylock` from a VT (`WAYLAND_DISPLAY=wayland-1
XDG_RUNTIME_DIR=/run/user/$UID swaylock`) takes over; a video in Firefox
holds off the idle lock; fcitx5 or ibus types into a GTK app but not into a
polkit prompt (`pkexec true`).

## genUI on disk (exponential-ui)

`$XDG_CONFIG_HOME/exponential-desktop/ui/` (default `~/.config/exponential-desktop/ui/`; `$EDE_UI_DIR` wins)
holds the shell: one genUI surface per `<name>.express` (Express, the A2UI
inference format, #EDE-216; lowercase, digits, `-`, `_`) and the look in
`theme.json` (JSON: a theme, not a surface) (the theme format of the SDK; `extends` may
name a built-in theme; none = `exponential`). The factory copies live in
`/usr/share/exponential-desktop/ui` (`$EDE_FACTORY_DIR`; `apps/ede/ui` in this repo): a fresh
account gets them as the first commits, and a rollback always has somewhere
to go. The contract is `packages/ede` (#EDE-8): its fixtures are the spec and
`crates/ede-ui/tests/contract.rs` replays them (`express.json` is the
document format).

```
# The top panel: the clock.
surface("panel", extensions={ede: {layer: "top", anchor: ["top", "left", "right"], size: {height: 40}, exclusiveZone: 40}})
$/time = "12:00"
root = Box(style={display: "flex"}, children=[clock])
clock = Text(text=$/time)
```

The `ede` extension of the one `surface("<name>", …)` statement is the
surface header; `$/path = value` lines are the data model; `root = …` is the
top component (Express names it `root`); `#` lines are notes. It compiles to
the JSON form `{surface, root, data}` that is validated as below; every issue
names its Express line (`line 4 #clock: unknown component Clock`). The
compiler knows eDE's host functions beside the core catalog's
(`ede_lunch(…)` is a compile error). A `<name>.json` document from before
#EDE-216 is migrated once at start (one commit, `Migrate shell documents to
Express`; an unedited factory copy is replaced by the shipped `.express`)
and never read again.

`surface` says where the shell puts it: a layer surface (`layer`, `anchor`,
`size`, `exclusiveZone`, `margin`, `keyboard`) or `popup` (a popup of another
document under one of its components, drawn as an `xdg_popup` so it can leave
the parent's box); `functions` lists the host functions the document may
call. Tier C (a document grants no privileges): no password
inputs, no `functionCall` outside `surface.functions`, ids once; then
eui-core's reducer validates every component, prop, style and token. One
issue refuses the whole file and the last good version stays on screen
(after a restart, the last committed one). The directory is a git repository
(the git CLI; created on first open): every edit that applies is a commit, an
edit through the API with its own message, a hand edit as `Edit <files>` once
it validates; refused files are never committed. Undo reverts the newest
commit as a new commit, so an undo is undoable too.

```bash
cargo run -p ede-ui -- check                    # what applies, what is refused and why
cargo run -p ede-ui -- set panel panel.express  # validate, write, commit (a JSON document is written as Express)
cargo run -p ede-ui -- undo                     # revert the newest edit
cargo run -p ede-ui -- discard panel            # drop a broken hand edit
cargo run -p ede-ui -- log
cargo run -p ede-ui -- watch                    # hot reload, one JSON change per line
cargo run -p ede-ui -- supervise -- exponential-shell   # run the shell under the watchdog
```

**The supervisor** (`exponential-ui supervise -- <shell command>`) owns the history
and runs the apply machine of `packages/ede/fixtures/apply.json`: it starts
the shell with `EDE_UI_DIR`, commits hand edits, refuses broken ones, and
expects the shell to print `{"frame": {"name": "panel", "digest": "…"}}`
(`exponential-ui digest FILE`, the content digest) on stdout once it drew a document.
No frame within 2 s of an edit = the edit is reverted (`Undo: Edit
panel.express, rolled back`), unless another process undid or replaced it
meanwhile (`exponential-ui undo`, Version history): nothing is rolled back
and what replaced it is an edit of its own. A rollback puts back what the
shell last drew (after two quick edits, never the first one, which did not
draw either) and touches that document alone: another document's edit in
the same moment stays an edit of its own, and a broken text the file holds
meanwhile is kept beside it as `.panel.express.refused`. The shell dying counts as a crash, it restarts
after 500 ms, and three crashes after an edit revert it, three more put the
factory copy back (`Factory panel`). The shell itself opens the directory
read-only (`Runtime::open_readonly`): it validates and reloads but never
writes history.

```rust
let (ui, _) = ede_ui::Runtime::open_readonly(ede_ui::default_dir())?;
let ui = std::sync::Arc::new(std::sync::Mutex::new(ui));
let _w = ede_ui::watch(ui.clone(), |changes| for c in changes { println!("{}", c.kind()) })?;
// ui.lock().document("panel") → .surface (where it goes) and .surface(theme) → an eui-core Surface to lay out and paint
```

Changes: `ui.applied`, `ui.rejected` (issues, whether a last good version
stays), `ui.removed`, `theme.applied`, `theme.rejected`. Try it: `exponential-ui
--factory apps/ede/ui check` on a fresh directory creates it with the
factory commits; `exponential-ui watch` in one terminal, edit `panel.express` in an
editor (gedit, vim: both save through a rename) and see `ui.applied`, break
it and see `ui.rejected` with `"fallback": true`, then `exponential-ui undo` and
`git -C ~/.config/exponential-desktop/ui log`.

## Tests

```bash
cargo test --workspace   # headless: real clients, real input, the pixels pixman drew
                         # tests/lock.rs: a placeholder lock client, idle, protected windows
```

Build deps: `libxkbcommon-dev libpixman-1-dev libwayland-dev pkg-config`
(`xwayland` + `libegl1` at runtime and for the Xwayland test; Ubuntu's xwayland
package does not pull in libEGL, and Xwayland aborts without it);
the `udev` feature adds `libudev-dev libinput-dev libgbm-dev libseat-dev
libdrm-dev` (without them, on mint: `scripts/lanes/ede-udev.sh <cargo …>`,
`scripts/lanes/README.md`).

## Latency + frame pacing bench (#EXP-2560, epic #EXP-2555)

`crates/ede-bench` (`ede-latency-bench`) + `scripts/latency-bench.sh`: input → client → present latency and frame pacing on a PRIVATE headless compositor (its own runtime dir, `wayland-N` with N ≥ 1, never a person's session), idle vs CPU stress. Input goes through ede-protocol's person path (`Request::Input { bindings: true }`, what a keyboard or mouse reaches inside the compositor).

- `pace | motion | scroll | key`: the bench is a wl_shm client (800x600). Per sample: a random 0..1 refresh pause, one injected event, wait for it on wl_pointer / wl_keyboard (`to_client_ms`), a full redraw + commit, wait for the frame callback after the compositor's next frame (`to_present_ms`: the callback goes out right after the frame that showed the commit is rendered) and, since #EXP-2568, for that frame's wp_presentation timestamp (`to_presented_ms`: when it showed). `pace` redraws on every callback for `--seconds`: callback intervals, missed = over 1.5 refreshes.
- `probe-motion | probe-key | probe-scroll`: someone else draws (the shell, Chromium). Inject, then poll `Capture { since }` until a new frame was presented. `to_paint_ms` includes the detecting capture (a full output render + transfer), an upper bound. `net_paint_ms` subtracts a second capture timed right after it, a lower bound. Compare probe numbers only with probe numbers. `--region X,Y,W,H` counts only a frame whose pixels in that rectangle changed, so a spinner elsewhere never ends a sample. `probe-click` clicks `--at` points in turn, timed from the release; the press goes in `--hold` ms (default 80) before it, so an app's frame for the press alone never counts as the click's (#EDE-290). Both serve the IDE's GPU rig, `apps/desktop/scripts/perf/lag-gpu.sh`.
- `scripts/latency-xprobe.py`: the reference without eDE: Chromium on a private Xvfb, XTest input, a one-pixel XGetImage poll (`scripts/latency-page.html` flips the page's colour on every mousemove, keydown and wheel).

```bash
# build (heavy lane, own target)
CARGO_TARGET_DIR=~/.cache/exp-<session>/target scripts/lanes/lane.sh heavy <owner> -- sh -c 'cd apps/ede && cargo build --release -p ede-bench'
export EDE_BENCH_BIN=~/.cache/exp-<session>/target/release/ede-latency-bench   # compositor/shell: the installed ones unless EDE_BENCH_COMPOSITOR/_SHELL/_UI
S=apps/ede/scripts/latency-bench.sh
# compositor + own client; --backend gles = the iGPU (EDE_HEADLESS_GLES=/dev/dri/renderD128), pixman = software
$S --out runs/m --backend gles --stress none|nice19|same --samples 300 --seconds 10
# the shell: taskbar hover, launcher hover, launcher typing (one invocation each: EDE_BENCH_PRE toggles the launcher)
OPEN="pointer 900 900 --bindings;key 125 --pressed --bindings;key 125 --released --bindings"
EDE_BENCH_HOVER="218,1055 262,1055" $S --out runs/s --backend gles --shell --modes probe-motion
EDE_BENCH_PRE="$OPEN" EDE_BENCH_HOVER="146,560 146,632" $S --out runs/s --backend gles --shell --modes probe-motion
EDE_BENCH_PRE="$OPEN" EDE_BENCH_KEYS="30 14" $S --out runs/s --backend gles --shell --modes probe-key
# Chromium: native Wayland, Xwayland, and a plain Xvfb
CH='chromium --user-data-dir=$SCRATCH/chrome --no-first-run --password-store=basic --disable-gpu --window-size=800,600 --window-position=0,0 --app=file://'"$PWD"'/apps/ede/scripts/latency-page.html'
EDE_BENCH_HOVER=window $S --out runs/c --backend gles --modes "probe-motion probe-key probe-scroll" --app "$CH --ozone-platform=wayland"
EDE_BENCH_HOVER=window $S --out runs/c --backend gles --xwayland --modes "probe-motion probe-key probe-scroll" --app "$CH --ozone-platform=x11"
$S --out runs/c --xvfb --app "$CH --ozone-platform=x11"
```

Stress = `--hogs` (16) busy loops pinned with the rig to `--cpus` (8-15, four P-cores), so those cores are 2x oversubscribed and the rest of the machine stays free. `same` = the hogs at the rig's weight (a build in the person's own session), `nice19` = niced (an agent's build). The script refuses to start beside a game. It runs everything as plain processes, each group killed by its recorded id. The CPU weight it runs at is the caller's: on mint, one foreground capped scope per invocation (`systemd-run --user --scope --slice=app.slice --unit=<unique> -p MemoryMax=6G -p MemorySwapMax=0 -p CPUQuota=800% -- taskset -c 8-15 $S …`, then check the unit is gone). An agent's own run (`expbg.slice`, cpu.idle=1) measures eDE at idle priority: a separate arm, never mixed with weight-100 numbers. `--json` lines land in `<out>/results.jsonl`, the compositor's log (EXP_FRAME_STATS=1: render times, hangs) in `<out>/<tag>.log`. Chromium's GPU path fails on the headless GLES rig's dmabuf (`eglCreateImage` 0x300C, the GPU process restarts), hence `--disable-gpu` in every Chromium arm.

Baseline, 2026-12-07, mint (i9-13900K, iGPU for GLES), eDE 0.2.44 installed, 1920x1080 headless, weight 100 (app.slice), p50 / p95 / p99 / max in ms:

| arm | motion → present | scroll → present | key → present | pacing interval p50/p99/max, missed (10 s) |
|---|---|---|---|---|
| pixman idle | 8.9 / 16.0 / 16.5 / 16.7 | 9.2 / 15.9 / 17.0 / 20.4 | 9.9 / 16.1 / 16.8 / 24.5 | 16.1 / 16.4 / 20.0, 0 |
| pixman + stress nice19 | 9.6 / 14.8 / 15.8 / 16.4 | 8.0 / 15.3 / 16.0 / 16.9 | 8.0 / 15.2 / 15.9 / 16.1 | 16.4 / 17.2 / 17.8, 0 |
| pixman + stress same | 8.4 / 15.2 / 15.8 / 15.9 | 9.3 / 15.6 / 15.9 / 17.4 | 8.3 / 15.4 / 16.0 / 16.4 | 16.4 / 17.5 / 19.5, 0 |
| GLES idle | 9.7 / 17.1 / 17.8 / 18.5 | 10.0 / 17.3 / 17.8 / 18.1 | 10.9 / 17.6 / 18.3 / 20.8 | 17.4 / 18.9 / 22.2, 0 |
| GLES + stress nice19 | 9.6 / 16.3 / 17.2 / 17.5 | 10.2 / 16.9 / 17.5 / 18.5 | 9.7 / 16.8 / 17.4 / 18.5 | 17.6 / 21.3 / 25.1, 1 |
| GLES + stress same | 9.9 / 16.3 / 17.0 / 19.2 | 10.0 / 16.8 / 17.3 / 18.3 | 9.7 / 16.8 / 17.4 / 19.1 | 17.7 / 20.9 / 23.0, 0 |

Input → client delivery: 0.05-0.2 ms p50, max 2.6 ms, in every arm. GLES render: avg 1.3-1.4 ms, p99 ≤ 5.5, max 8.7 ms, no hangs. The headless clocks are a fixed 16 ms timer re-armed after their work (the GLES rig ticks at ~57 Hz), so `to_present` is mostly the clock's phase.

Probes (raw `to_paint_ms`, the detecting capture included: 13-18 ms idle, 25-80 ms stressed), GLES, p50 / p95 / p99:

| probe | idle | stress same |
|---|---|---|
| shell: launcher typing (a / Backspace) | 22.8 / 30.1 / 32.3 | 47.6 / 73.5 / 120.7 |
| shell: launcher row hover | 13.7 / 28.6 / 31.4 | 47.1 / 76.3 / 100.6 |
| shell: taskbar button hover | 20.9 / 321.3 / 327.8, 15/150 never repainted | 63.6 / 358.2 / 365.9, 27/150 never |
| Chromium, native Wayland (motion / key / scroll) | 14.8 / 14.6 / 14.7 p50 | 32.0 / 30.3 / 29.8 p50 |
| Chromium, Xwayland (motion / key / scroll) | 14.2 / 14.4 / 14.0 p50 | 30.1 / 32.6 / 30.1 p50 |
| Chromium, plain Xvfb, no eDE (pixel poll, no capture cost) | 9.4 / 10.0 / 11.0 p50 | 11.5 / 11.9 / 9.4 p50 |

Xwayland and native Wayland are the same within noise. With the capture probe and stress, the compositor logged main-loop hangs of 101-135 ms (EXP_FRAME_STATS); the own-client arms never did. In-run at idle CPU weight (separate arm): shell typing p50 79 / p99 383 / max 972 ms stressed, hangs up to 662 ms.

### Render scheduling (#EXP-2567)

An output with no frame on the way renders as soon as damage may have arrived (`Ede::render_hint`: a person commit carrying a buffer or damage, the person's input), instead of waiting up to a refresh for its idle timer; one frame per vblank stays (udev: never over a queued flip; headless: a virtual vblank on a fixed 60 Hz grid, was 16 ms re-armed after the work, ~57 Hz). Empty commits (a frame callback request alone) never render. Same rig, old (c3719cdc58) and new compositor back to back, 3 rounds, medians of the per-run p50 / p95 / p99, max over runs, ms, 2026-12-08, weight 100 (app.slice):

| arm | `--settle 20` (input on an idle output) old → new | back-to-back input (`--settle 0`) old → new |
|---|---|---|
| pixman idle, motion | 8.4 / 15.7 / 16.6 → 0.7 / 1.0 / 1.1 | 9.2 / 15.9 / 16.6 → 6.4 / 13.7 / 14.3 |
| pixman idle, key | 9.0 / 15.8 / 16.6 → 0.8 / 1.1 / 1.2 | 8.8 / 16.1 / 16.8 → 5.9 / 13.4 / 14.3 |
| pixman stress, key | 9.2 / 15.7 / 17.4 → 0.4 / 1.8 / 3.6 | 9.2 / 16.0 / 18.3 → 5.3 / 13.4 / 15.3 |
| GLES idle, motion | 10.7 / 17.4 / 18.1 → 2.0 / 2.4 / 2.6 | 10.2 / 17.5 / 18.2 → 5.0 / 13.4 / 14.4 |
| GLES idle, key | 10.5 / 16.8 / 17.9 → 2.1 / 2.5 / 2.9 | 10.2 / 17.3 / 18.1 → 5.2 / 12.8 / 14.0 |
| GLES stress, motion | 9.8 / 16.5 / 17.6 → 1.4 / 3.5 / 5.4 | 10.4 / 17.2 / 19.9 → 5.8 / 13.8 / 14.5 |
| GLES stress, key | 9.6 / 16.7 / 18.1 → 1.3 / 2.5 / 4.2 | 10.8 / 17.2 / 19.9 → 5.2 / 13.5 / 14.6 |

Back-to-back input (the random 2..19 ms pause) lands about half the time within the refresh of the last sample's frame, and that one waits for the vblank: the one-frame-per-refresh rule, not the clock's phase. Pacing: 16.7 ms intervals on both backends (old 16.1 pixman / 17.4 GLES). The headless `to_present` is the frame's render (udev: the flip queued); a real display adds the wait for its next vblank, and udev's page-flip path is not exercised here.

### Presentation time (#EXP-2568)

eDE offers `wp_presentation`. A frame's feedback is marked presented when it shows:
- udev: at its page flip's vblank, with the kernel's timestamp and sequence (`Vsync | HwClock | HwCompletion`);
- headless: at its virtual vblank;
- winit: at the swap.

Feedback for a frame that never shows is discarded. A space's clients get theirs at the space's tick. Clients pace on real timestamps, and so does the bench (`to_presented_ms`).

Pacing does not change: the compositor only collects each frame's feedback and marks it at the vblank. On the GPU rig (`lag-gpu.sh`, the IDE as the client, 2026-12-09) master and this build ran interleaved for 6-7 rounds. Medians of the per-round p50 / p95 in ms; every p95 was inside master's own spread across rounds:

| scenario | idle, master | idle, wp_presentation | stressed, master | stressed, wp_presentation |
|---|---|---|---|---|
| hover | 13.7 / 16.2 | 14.8 / 24.1 | 17.2 / 28.1 | 17.3 / 27.0 |
| wheel | 8.9 / 17.7 | 9.3 / 18.8 | 9.5 / 20.4 | 9.8 / 19.8 |
| key | 7.8 / 17.5 | 7.9 / 20.4 | 10.2 / 21.9 | 10.3 / 23.6 |
| click | 19.9 / 28.3 | 20.2 / 27.5 | 32.6 / 44.5 | 32.5 / 45.1 |

The idle hover p95 ranged from 14.9 to 28.8 ms across master's own rounds.

Late latching was measured and not shipped. The branch `exp/session-5f80718f-latch` has the code. A presenting output queued its frame at a deadline shortly before the vblank, rendering it again if the scene changed, so a reply landing just after a queued frame (the hover after the cursor's flip) made the same vblank. It was off under CPU load. On the rig, 8 rounds against master, the idle rows won a little: wheel p50 8.8 → 6.5, key p95 18.1 → 13.6, click p95 28.1 → 24.1. Idle hover p95 lost (16.3 → 28.1), and the stressed rows (latching off) stayed inside the noise. A client that redraws on every callback (`pace`) then drew about twice per refresh (interval p50 16.7 → 3-10 ms): its first callback came with the frame's first render, the second at the vblank after the re-render. That needs one callback round per refresh before latching can be retried.

Frame callbacks stay where they were: at the frame's render (udev: its queued flip), not at its vblank. Sending them at the vblank was measured and dropped. A client then starts its next frame only after the vblank, and on the GPU rig (`lag-gpu.sh`, the IDE as the client, compositor master vs callbacks-at-vblank, 3 rounds, median p50 ms) the stressed rows got slower:

| stressed | master | callbacks at vblank |
|---|---|---|
| hover | 17.9 | 20.6 |
| wheel | 10.2 | 16.0 |
| click | 36.0 | 47.7 |

Idle rows were the same or better (wheel 8.8 → 6.3).

## UI priority (#EDE-282, epic #EXP-2555)

- The compositor's main loop (it renders and presents) asks RealtimeKit for nice -10 (`ede-compositor/src/priority.rs`, `busctl` on a short-lived thread).
  - rtkit sets SCHED_RESET_ON_FORK, so helpers and apps the compositor starts later begin at nice 0.
  - It is not SCHED_RR: a spinning realtime compositor would take a core from everything.
  - No rtkit or a refusal = one log line. `EXP_UI_PRIORITY=0` turns it off.
- The shell's own UI thread does the same (`thread_priority::ui()`, #EXP-2609).
- The helper scopes of the panel and the polkit prompt run at `CPUWeight=1000` against their siblings in `session.slice`. So does `exponential-shell.service` (the `helpers = "units"` path).

Measured 2026-12-08 on mint with `latency-bench.sh` (#EXP-2560), GLES, 16 same-weight hogs pinned with the rig to CPUs 8-15. The bench ran as a foreground user service in app.slice at nice 0, like a session. Same binaries, with `EXP_UI_PRIORITY=0` (old) and unset (new) back to back, so the numbers are the compositor's and the shell's raise together. Medians of 3 rounds, p50 / p95 / p99 / max in ms. Probe numbers include the detecting capture.

| arm | old | new |
|---|---|---|
| own client: motion → present | 10.3 / 17.0 / 19.6 / 20.7 | 10.0 / 16.6 / 19.1 / 20.0 |
| own client: key → present | 9.7 / 16.9 / 19.2 / 25.1 | 9.7 / 16.7 / 17.9 / 19.8 |
| shell: launcher typing | 35.9 / 48.0 / 54.1 / 77.1 | **28.1 / 36.6 / 38.5 / 39.6** |
| shell: launcher row hover | 38.4 / 59.0 / 65.5 / 71.1 | **26.8 / 37.9 / 42.3 / 44.3** |
| shell: taskbar hover | 42.5 / 354.1 / 367.7 / 375.9, 29/150 never repainted | **29.4** / 334.6 / 346.2 / 350.8, 17/150 never |

The taskbar's ~330 ms tail and its unrepainted samples stay in both arms, and they show at idle too (#EXP-2560: 321 ms p95, 15/150 never). They are not a CPU problem.

### Hover triggers style at once (#EXP-2621)

The cause was eUI's gpui renderer. A hover-opened overlay's trigger (the taskbar's window buttons) got its whole `hover` state only after the tooltip delay (300 ms). One timer slot was shared by every trigger, so going straight from one button to the next could cancel the next one's hover. Now the hover style follows the pointer at once, and only the overlay waits (`hover-pending`, `hover-hold`, a timer per trigger).

Same rig (`latency-bench.sh --shell --modes probe-motion`), GLES, installed 0.2.44 compositor. The shell is built from master (old) and from the fix (new), run back to back for 3 rounds of 150 samples. Medians of the per-run p50 / p95 / p99, max over runs, ms, capture included. Samples are counted as never repainted within 1 s. Run on 2026-12-08 as plain processes of an agent session (expbg.slice, idle CPU weight), so the stressed rows read higher than the app.slice tables above.

| probe | idle old → new | stress same old → new |
|---|---|---|
| taskbar button hover | 24.2 / 325.9 / 332.2 / 335.3, 56/450 never → **22.3 / 33.9 / 41.4 / 62.0, 0 never** | 192.3 / 400.0 / 413.4 / 476.1, 60/450 never → **44.7 / 89.9 / 114.1 / 179.9, 0 never** |
| launcher row hover (no trigger: control) | 16.1 / 21.3 / 32.1 / 51.9 → 15.2 / 20.6 / 26.6 / 34.8 | 58.4 / 113.6 / 130.2 / 146.2 → 64.2 / 121.3 / 155.1 / 164.2 |

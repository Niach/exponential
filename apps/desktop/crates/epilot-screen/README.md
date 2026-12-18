# epilot-screen

Computer Use's screen memory: the last 10 minutes of the screen as deduplicated
frames in the host process's memory (never a file), and ONE MCP tool, `get_screenshots`, that hands an agent the frames of a
time range ("what was I looking at when I said that"). Read-only, local, on a
loopback MCP endpoint of its own with the [`epilot`](../epilot) topology (one
listener per process, a per-run bearer token, plain JSON).

Its only path dependency is `epilot` (the window list and display order, so
frame numbers match `epilot::displays()`). gpui-free, talks to no server; the
host hands it a data directory, which holds no frame: only the Linux portal's
restore token.

## Consuming

`publish = false`; a git dependency on the `epilot-v<version>` tag, as for
`epilot` (see its README). On Linux turn on the `portal` feature for the xdg
ScreenCast portal + PipeWire capturer (libpipewire is a LOAD-time dependency, so
a headless daemon leaves it off and reads the X root instead):

```toml
epilot-screen = { git = "https://github.com/Niach/exponential", tag = "epilot-v0.1.0", features = ["portal"] }
```

The spec is `packages/domain-contract/fixtures/screen-memory.json`, compiled in
with `include_str!` (`src/fixture.rs`): every number, the copy, the tool's
schema and description, the denylist, and the cases the tests replay.

## Plan → act → observe

```rust
// Plan: can this machine ever capture? (needs epilot's window list)
if !epilot_screen::available() { return; }
epilot_screen::set_status_observer(|status| tray.show(status)); // Off / Active / Paused

// Act: capture into this process's memory (the data dir: the portal's token).
let ticket = epilot_screen::ticket();          // take when the start is ASKED for
std::thread::spawn(move || epilot_screen::start_with(data_dir, ticket));
epilot_screen::set_hotkey_paused(true);        // a host pause key (also the denylist pauses)

// Observe: an agent run reads the buffer through its grant.
let grant = epilot_screen::grant("run-1")?;    // Err while off
// MCP config: { "screen": { "type": "http", "url": grant.url,
//               "headers": { "Authorization": "Bearer ${EXP_SCREEN_TOKEN}" } } }
epilot_screen::revoke("run-1");

epilot_screen::stop(/* forget */ true);        // off: every frame is forgotten
epilot_screen::forget(&data_dir);              // sign-out before any start
if epilot_screen::leftover(&data_dir) {        // an older build's plain files?
    epilot_screen::purge(&data_dir);           // at start-up, switch on or off
}
```

A stop cancels every start asked for before it (`CANCELLED`), also one waiting
on the Linux portal's dialog. `examples/live.rs` runs capture + store + endpoint
end to end; `examples/capture_mac.rs` benches the macOS capturer.

### `get_screenshots {from?, to?, filter?}`

RFC 3339 `from`/`to` (default: the last 60 s), `filter` = a case-insensitive
substring of the app or window title. Returns up to 4 frames of displays that
are work displays NOW (evenly picked across the range), each a `{at} · {app} —
{title}` line plus the stored WebP, size-capped per image and in total.

## What it stores

- **Capture**: every work display once a second plus the focused window's display
  at once on a focus or title change (macOS ScreenCaptureKit with the host app
  excluded, Linux the ScreenCast portal + PipeWire or the X11 root, Windows
  Graphics Capture).
- **Dedupe**: a 64-bit perceptual hash (64×64 luma, 8×8 blocks); a frame with the
  same app + title and a Hamming distance ≤ 5 to the display's last kept frame is
  dropped.
- **Store**: cropped to the focused window, long edge ≤ 1568, lossy WebP, kept
  with its app and window title in this process's memory and in no file;
  encoded on one low-priority worker held under 1 % of a core. At most
  `store.maxBytes` (128 MB): over it the oldest frames go first. Measured
  (M-series, `cpu_budget`): a dense page is 350 to 470 KB a frame, and at 1 % of
  a core two displays changing every second keep about 60 MB in ten minutes, so
  the cap is a safety net, not a limit met in use.
- **Retention**: frames older than 10 minutes go every second (paused or not).
  The tool never returns an older frame. A stop, a quit or a crash of the host
  forgets the whole buffer.
- **Denylist** (`denylist.apps`, `denylist.titles`: password managers, private
  browsing, banking): capture PAUSES while the focused window matches; any other
  matching window on a captured display is filled black before the hash and in
  the stored picture. No window list = no capture (fail closed).

## The permission to read (#EXP-2818)

Decided 2026-12-18: screen permission is asked once per app, for its
lifetime. Reading the stored ten minutes is a permission of the APP,
`screenMemoryRead`, asked once (the Exponential Desktop wizard), off by
default and withdrawn in Settings. Its words are the fixture's
`copy.readSwitch`: "Sessions may read what was on your screen in the last 10
minutes, without asking each time". No read ever asks the person.

Every `get_screenshots` call first passes `epilot::screen_memory_gate` for the
session that calls:

| Where | What opens the stored ten minutes |
| --- | --- |
| Any desktop | Only a session the tool was handed to (the member's private conversation with their Assistant, and its call while this desk's microphone holds it). |
| Work screen = Agent space only | Nothing. |
| Exponential Desktop | The desktop is asked at this very call, never cached, never with a prompt: `screen_run_holds {session, root, permission: screenMemoryRead}` on the app's root connection. Only `allowed` reads. `not_allowed`, `withdrawn`, `locked`, `space_only`, `taken_back`, an error and a desktop older than the check refuse. |
| X11, macOS, Windows | The Screen memory switch, as before: no such permission is kept there. |

`root` is the root session of the calling session's tree, from its launch row
(the row's `rootId`), never from anything the agent says. The desktop keeps a
take-back (the tray's Stop) per tree, so a stopped conversation stays stopped
for a session it starts afterwards. A reader without a root, or launched
again under another root, reads nothing and the desktop is not asked.

What the permission leaves open, stated plainly:

- **Every turn reads.** With it on, every turn of that conversation can read
  the last 10 minutes without a question: also a turn opened by a message
  sent with the member's key from another program, by an answered card or by
  a child's report.
- **A lock just before a read.** The desktop is asked, then the store is
  read: a lock that falls between the two lets that one answer through. Its
  frames are from before the lock.
- **Other desktops.** On X11, macOS and Windows nothing binds the permission
  to the app's identity; the switch is the only control.

### The switch and the permission together

The Screen memory switch says the person WANTS the last 10 minutes kept; the
permission says sessions may read them. Frames nobody may read are the worse
state, so the capture passes the same verdict as a read at every look
(`epilot::screen_capture`, asked as the reserved session and root `capturer`,
which the desktop answers `taken_back` while any tree of the app is stopped).
The tray item, Settings and the wizard show one state line, from the fixture's
`copy.captureState`:

| Switch | Verdict | Kept | State line |
| --- | --- | --- | --- |
| off | any | nothing | Off |
| on | allowed | the last 10 minutes | Keeping the last 10 minutes |
| on | never allowed, or withdrawn | nothing; what was kept is forgotten at once | Nothing is kept: reading isn't allowed |
| on | stopped in the tray | nothing new; what was kept stays, unreadable, and ages out | Nothing new is kept: stopped in the tray |
| on | Agent space only | nothing; what was kept is forgotten | Nothing is kept: Work screen is set to Agent space only |
| on | screen locked | nothing new; nothing is deleted | Nothing new is kept while the screen is locked |

A look that gets no answer (the desktop restarting, no connection, a desktop
older than the check) keeps nothing new and forgets nothing: only an answer
forgets the store, never a failed question. It shows the "reading isn't
allowed" line, and no session reads meanwhile.

A hold counts as a pause: after it, only frames delivered one interval later
are taken, so nothing the OS delivered under it is kept. A frame the encode
worker still held when the store was forgotten is dropped too.

## One yes for a voice conversation (#EXP-2818)

Superseded by the permission above: this form was the yes that included the
last 10 minutes. No question names them any more, so the desktop no longer
raises it; it goes when `voiceScreenRead` takes its place.

A next turn continues a turn's yes only if the keyboard or pointer was used in
the last 60 s, so someone who only speaks would be asked every turn. For that
case, and only for the conversation that holds screen memory, a spoken turn
asks ONE yes for the voice conversation. The prompt says so in the desktop's
words (30 minutes at most, the last 10 minutes included) and its button reads
"Allow for this conversation".

| Question | Answer |
| --- | --- |
| Which turns ask this way | A turn of the screen-memory reader opened by the very message this device's microphone sent (push to talk, the wake word): the app remembers the stored message of each utterance, and only that message's turn is a spoken one. A message typed, steered or sent with your key right after an utterance is another message and asks as one turn; an utterance nothing was sent for leaves no mark. The Assistant's conversation is an agent's, so its run is never "from your account": who queued the run does not count here, the reader and the person's own spoken message do. |
| How long it holds | Until 30 minutes after the yes, by the compositor's clock, not from its last use; then it ends, also in the middle of a turn, and the next turn is asked. |
| What ends it at once | Mute, the lock, Computer use off, Esc during a hold, the conversation's end, the run's end, the app quitting. (The tray's Stop would too, but the conversation has no row in the computer-use tray, so the prompt does not name it.) |
| What does NOT end it | The end of an utterance (the push-to-talk key let go, a wake turn heard) and a pause in speaking, however long: only the 30 minutes end it then. |
| When the conversation ends | Listening ends or changes on this device (voice switched off or moved to another device, another agent or language, sign-out, Mute, the speech worker gone), a call takes the microphone, or the session's run ends. The next utterance begins another conversation, with a new id, which is asked. |
| What is still asked every turn | A typed message, a turn a child, an event, a steer or an answered card opened, every coding run and every other session. |
| Who enforces it | The compositor: it binds the yes to the conversation id, the session and the asking connection and keeps the 30 minutes. The app only names the conversation (`epilot::voice_said`) and says when it ended (`epilot::voice_over`). |

Its limits:

- **No banner between turns.** Between two turns the yes is parked: nothing
  captures or drives, and no stored frame is read. The computer-use banner
  shows, as for every yes, while a turn holds the keyboard and pointer; no
  indicator says "a voice conversation's yes is parked".
- **The app says what a spoken turn is.** The compositor cannot hear the
  microphone. A program that holds the app's root grant on Exponential Desktop
  can name a conversation as the app does; it still needs the person's
  Ctrl+Alt+Delete yes on the sealed prompt, which says "voice conversation"
  and "30 minutes", and it gets nothing the app could not ask for itself.
- **If the app never says the conversation ended,** the desktop's 30
  minutes are the only bound. The app reports Mute, voice off, a call,
  sign-out and the run's end; a bug there leaves the yes until its time.
- **A typed message in between ends the conversation's yes.** It is asked
  as one turn, and the next spoken turn is asked again for the conversation.
- **Whoever can play sound can speak.** A program that plays audio near the
  microphone can say the wake word and a request. Inside a conversation you
  allowed, that counts as you speaking: no new prompt appears.
- **The first message of a run.** The message that starts the Assistant's
  run reaches it without its row, so that one turn asks as one turn.
- **Sleep.** Every time here is counted on the clock that goes on while the
  computer sleeps: closing the lid for longer than what is left ends the
  yes, locked or not.
- **A dialled wake turn** (the wake word heard here, the turn run by another
  desktop) is asked as one turn.
- **A call** runs in its own session. When that session belongs to the
  private voice conversation, it is handed the tool too and the call is its
  voice conversation: one yes for the call, 30 minutes at most. At the
  hang-up the stored frames close at once and the call's yes ends at the
  desktop; a new call (also one started again right away) is another
  conversation and is asked. One exception, #EXP-2804's rule: a turn of the
  call that holds a ONE-TURN yes for the live screen when the person hangs up
  (a turn that was not spoken) keeps the live screen until that turn ends. Only a call whose microphone is this device's own: a call streamed
  in from a phone, the web or another desktop, one dialled out, a wake turn's
  call and a call that is over are refused and nothing is asked, on every
  desktop (nobody sits at that screen). It needs a server that says
  `screenMemory` for a call's session (only while the call runs); an older
  one never does, and the tool stays away. The server only says "may": a
  call session a program starts with the member's key while no call is on
  this desk's microphone reads nothing, and nothing is asked.

## Who can read it (#EXP-2818)

Every agent run on the machine has a shell as the same user, so a file of the
screen is a file every run reads. The buffer therefore lives only in the host
process's memory and leaves it only through `get_screenshots`.

- **Old files.** A build before this kept the frames as files
  (`<data dir>/screen/`, `<data dir>/screen.sqlite` and its `-wal`, `-shm`,
  `-journal`). Old screen memory files are removed when the desktop app or the
  background service starts (`purge`, called first thing, switch on or off),
  and every `start` does so again first. Nothing is converted. Only the data
  directory that start uses is cleaned: one an older install used under
  another `EXP_DATA_DIR` keeps its files until something starts there. A file
  that cannot be deleted is logged by name, and `exponential doctor` says
  "Old screen memory files could not be removed" while any remains. Copies
  the OS already made of them (Time Machine, file system snapshots, backups)
  are out of reach.
- **Core dumps (Linux).** A same-user program can crash the host with a signal
  and read its core, so each frame with its app and title sits in a mapping
  marked `MADV_DONTDUMP`. That covers the stored buffer only. A crash dump can
  contain the newest frame and the window titles of that moment: the raw frame
  being captured, the newest frame's encoded picture (the encode worker's
  buffers, also just after they are freed), the last few seconds' window list,
  the last focused title and the reply being built for a tool call are ordinary
  memory. Measured on Linux: a core of the capturing process held the newest
  frame twice and no older frame or title.
- **The host's memory.** Linux with Yama `ptrace_scope` 1 (Ubuntu, Mint, eDE):
  a run is the host's child, never its ancestor, and cannot read it. Yama 0:
  it can. macOS: not for a release build (hardened runtime). Windows: it can.
- **The screen itself.** On X11, on Windows and on macOS with a Screen
  Recording grant, a program of the person's captures the screen without this
  crate; there the change only takes the ten minutes of history away. On
  Exponential Desktop capture needs the compositor's grant, so there it is the
  whole door.
- **A replaced binary.** A program that can replace the host or agent binary in
  a user-writable place is the host (#EDE-145).
- **Transcripts.** A frame the tool returned is part of that conversation's
  transcript, which the agent CLI keeps as a plain file. Window titles and app
  names of frames an assistant fetched are also in this computer's history
  index (#EXP-2819).

## Permissions per OS

| OS | Needs | Without it |
| --- | --- | --- |
| macOS | **Screen Recording** (ScreenCaptureKit) | `start` answers `Err` |
| Linux X11 | `portal` on: the ScreenCast portal asks once (restore token kept in the data dir); off: a `DISPLAY` | `start` answers `Err` |
| Linux on Exponential Desktop (Wayland) | its ScreenCast portal asks once; the window list comes from the control socket | `start` answers `Err` |
| Linux, other Wayland / no display | not available (no window list, so the denylist cannot hold) | `available()` is `false` |
| Windows | nothing up front | — |

## Exponential couplings

None at runtime. Exponential-named defaults: the `screen` server name, the
`EXP_SCREEN_TOKEN` constant (only the host writes it into an MCP config), the
macOS dispatch queue label `at.exponential.screen-memory` and the PipeWire node
names `exponential-screen-<n>` (diagnostic only), and the fixture path above.
In Exponential the switch, the private-conversation rule and who gets a grant
live in the host (`ui` tray, `coding` launcher), not here.

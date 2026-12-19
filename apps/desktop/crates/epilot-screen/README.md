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
| on | never allowed, or withdrawn | nothing; what was kept is forgotten at once, or within 10 minutes if Exponential Desktop can't be reached | Nothing is kept: reading isn't allowed |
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

## Voice may read the screen (#EXP-2818)

Decided 2026-12-18; this replaces the one yes for a voice conversation and
its 30 minutes. What a SPOKEN turn does on the person's live screen falls
under a permission of the app of its own, `voiceScreenRead` ("While you talk
to your Assistant it may read your screen; anything the microphone hears can
start that"), asked once and withdrawn in Settings. Nothing is asked in a
turn. It lets a spoken turn SEE the screen, never control it.

**The spoken mark (#EXP-2888).** The app that hears an utterance sends it
with `via: voice`, and the row carries that in its synced `via` (etalk
`voice.json` SPOKEN MARK; the server stores it only for a send on the member's
sign-in, never for a key). Whoever hands rows to runs tells the host each
row's mark (`epilot::prompt_row`), so every process that runs the turn knows
it was spoken: the app, the background service, another device, a wake turn
dialled to the agent's own desktop. With the switch off nothing said reaches
the screen, whatever Computer use says. What the hearing process knows besides
(the table's send-time mark, Mute) stays for a prompt that reaches its turn
without a row and for the time before a row is learned.

| Question | Answer |
| --- | --- |
| Which sessions | The member's private voice conversation with their Assistant and a call's own session of it, from the launch brief (`voice_policy` or `call`, the row not shared), for the tree the launch row names. Not tied to Screen memory: it holds with Screen memory off and in the background service. |
| Which turn is a spoken one | A turn of the screen-memory reader (or of its call's session) in which a prompt of the person's own is the very `messages` row an utterance of this device's microphone was stored as. |
| A prompt without a row | The message that starts the conversation's run and a steer reach the host without their `messages` row. Such a prompt is a spoken one if and only if this app's voice pipeline has an utterance waiting for a turn of that session: the pipeline says so when it SENDS (`epilot::voice_sending`, then `voice_said` or `voice_unsent`), and the utterance waits until a turn takes it, at most 120 s. With none waiting it was typed. While a send is in flight, a turn whose row is not known yet is spoken too. |
| A row that carries the mark | A turn with an own prompt whose row is `via: voice`, written by a person (`author_kind` user, no author session), is a spoken one in any process and for any session. The strictest mark among ALL the turn's own prompts, opener and steers, decides (`voice.json` `screenCases`, replayed by `the_turns_screen_follows_the_strictest_mark_of_its_own_prompts`). A call's session whose microphone is another desk's gets no screen. |
| Said on an ARC | A turn with an own prompt whose row is `via: arc` gets the person's screen only with BOTH `voiceScreenRead` and Computer use, and then acts as a typed turn does. It never gets the see-only registration: `arc` is set over MCP, so an agent can forge it, and under this rule a forged mark can only take the screen away. |
| Which is a typed one | Every turn with no spoken prompt in it: a typed message, an answered card, a message sent with the person's key, a typed first message, a typed steer, a turn only a wake opened. Typing never needs this permission: Computer use alone. |
| Once spoken, always spoken | What comes into a spoken turn afterwards (a teammate's message, a steer, a typed message) never makes it a typed turn. |
| Mute | A safeguard, never an upgrade, in whichever process on this machine the turn runs (Voice listening, below). When listening ends while a spoken turn runs (Mute, voice off or moved, sign-out, a call taking the microphone, the call's end, a call that is not on this desk) the turn gets the person's screen no more until it ends: every call is refused, the registration it held ends at the desktop, nothing is registered in its place, talking again does not open it. |
| What a typed turn needs | Computer use. `voiceScreenRead` alone never lets it in. |
| What a spoken turn needs | `voiceScreenRead` for everything it does on the person's screen, asked of the desktop at every call for the conversation's tree. Off, withdrawn, locked, Agent space only, stopped in the tray or no answer: nothing is done, also in the middle of a turn, whatever Computer use says. |
| What it may then do | Its run registers under `voiceScreenRead` and only sees: `screenshot` and `wait`, an allow list (`screen_run::VOICE_TOOLS`); the desktop grants such a run capture and nothing else. |
| When it has to act | A tool that is not on the list takes a registration under Computer use in its place (the seeing one ends first: the desktop fixes a registration's permission) and needs that permission as any turn does. |
| The stored ten minutes | `screenMemoryRead` in every turn, spoken or not (above). |

### Voice listening

Mute, voice off or moved, sign-out, a call's end and a call taking the
microphone are known to the process that hears the person. The desktop
carries them to every other process (`screen-memory.json` VOICE LISTENING,
`voiceListening.cases`):

| Question | Answer |
| --- | --- |
| What the desktop keeps | Per login, whether each app that hears the person still listens, and ONE generation for the machine. Every closing event moves it: the app's "not listening", the hearing app's connection closing, the lock. Nobody declared = listening. |
| The lock | The lock moves the generation and sets every declared app to not listening. The app's restate turns that back to listening within seconds, also while the screen is still locked. That is as meant: the lock's move already closed every running turn, and a new turn while locked is refused as locked. "Not listening" does not last through the lock; only Mute lasts. |
| A turn whose permission is off when it starts | Not closed for that: the permission may be given while it runs. The desktop names the generation with its refusal too, and that one is the turn's, so a Mute and unmute before the permission is given closes it. A refusal that names NO generation means nobody listens: muted and the permission off closes the turn for good, also when both are switched on while it runs. Only where the desktop could not be asked then does the first check that allows name the generation. |
| After Stop in the tray | Stop does not move the generation. Allowed again by the person with no closing event in between, the same spoken turn may go on: Stop holds until they allow again. |
| What the hearing app says | `voice_listening {listening}` on a connection it holds for its whole life (it needs no grant; the desktop takes the peer for the signed app by its own examination) and says again every 5 s, so a restarted desktop learns it again. Mute = "not listening" until unmute. Every other closing event = "not listening" and at once "listening" again, which only moves the generation. |
| What a host reads | The check it already makes at every call of a spoken or ARC turn (`screen_run_holds {permission: voiceScreenRead}`) names the generation, or says not listening. The host records the generation at the turn's FIRST check, made when the turn is classified spoken or ARC, and closes the turn for good on not listening, on any other generation, and on a desktop that names none. Listening again never reopens a running turn. |
| What the desktop ends itself | At a closing event, at once and with held input released: every see-only registration and every Computer use registration made FOR a spoken or ARC turn. The host marks those when it registers (`spoken`). |
| What the agent reads | The listening-ended text, never the permission's refusal: it must not tell the person to switch a permission on. |
| Mute that could not be told | The app shows it. Turns the app itself hosts are closed either way. |
| A build the desktop does not take for the app | The desktop recognises the signed app and the app it started itself. Any other build (a developer's, an unsigned one) is an undeclared sender: its "not listening" is a closing event every time it is said and does not last, and its "listening" is refused. Such a build says the person's Mute once each time and every other closing event once, says nothing again on the timer on the same connection (each repeat would be a new closing event; on a NEW connection, a desktop that restarted or another one, it says the standing state once, so a desktop that takes the app learns a Mute that stands) and shows nothing for the refusal, which is nothing the person did (`epilot::hearing`). So on such a build Mute closes what runs and the turns the app itself hosts, and does NOT keep later turns of another process closed. |

Consequences to know: muting this desktop's app also stops turns heard on a
phone that would see or act on THIS desktop; a call's end closes every
running spoken turn here.

Its limits:

- **Whoever can play sound can speak.** A program that plays audio near the
  microphone can say the wake word and a request; with the switch on that
  turn sees the screen. The switch's words say so.
- **The app says what a spoken turn is.** The desktop cannot hear the
  microphone. A program that holds the app's root grant can register a run
  under `voiceScreenRead` as the app does; it gets capture only, and only
  while the person's switch is on.
- **A program running as you.** A program running as you outside an agent
  space can mark a message as spoken with your sign-in; with Voice may read
  the screen on it can then see your screen; agent spaces cannot.
- **An older server.** A server from before the mark refuses `via: voice`;
  the app then sends the utterance without it, and only the process that
  heard it treats the turn as spoken.
- **A turn hosted on another machine.** Mute and every other end of
  listening reach a spoken or ARC turn through THIS machine's desktop (Voice
  listening, below). A turn that another machine hosts is not reached; there
  the permission withdrawn, the lock, Agent space only and Stop still close
  it.
- **A Mute said while the desktop refused the app.** A Mute said while the
  desktop refused the app (Yama 0, traced) does not stand once that changes,
  until it is said again or the desktop restarts.
- **A program running as you can speak for the app.** A program running as
  you outside an agent space can start the Exponential app under its control
  and speak for it to the desktop: it can say "listening" after the app said
  "not listening". Agent spaces cannot.
- **A first prompt carried by the server's brief.** A marked row counts when
  it is handed to a run as a message; the launch itself knows no row
  (`sessions.brief` carries neither the seed message's id nor its `via`).
  Covered: every conversation that awaits its first message as a row (the
  member's Assistant conversation and a team agent's, which is where the
  voice pipeline and the ARC bridge send), and every resume. Not covered: a
  plain chat or child whose FIRST message is marked and whose run is hosted
  by another process than the hearer; it is a typed turn there.
- **120 seconds.** A run that starts later than that after its spoken first
  message gets it as a typed one. A voice send hanging past 120 s: a turn
  that registers before the row arrives is typed until the row is recorded.
- **Typing while an utterance waits.** A typed first message or steer that
  arrives while a spoken utterance still waits for that session takes its
  place and counts as spoken (the closed side). An utterance whose
  conversation the server was still making waits for any voice session.
- **A call** runs in its own session. When that session belongs to the private
  voice conversation, it is handed the tool too, and its turns are spoken ones
  while this desk's microphone holds the call, checked for the conversation's
  tree: a Stop of the conversation stops its call. Only a call whose
  microphone is this device's own: a call streamed in from a phone, the web or
  another desktop, one dialled out, a wake turn's call and a call that is over
  are refused and nothing is asked, on every desktop (nobody sits at that
  screen). It needs a server that says `screenMemory` for a call's session
  (only while the call runs); an older one never does, and the tool stays
  away. The server only says "may": a call session a program starts with the
  member's key while no call is on this desk's microphone reads nothing, and
  nothing is asked.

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

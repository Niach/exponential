# arcd

`arcd` is another name of the `exponential` binary (#EXP-2807): the ARC side
of Exponential's one runner (#EXP-2748). The backend kind `arc`
(`crates/backend-arc`) runs beside the Exponential accounts under the one
daemon, each in its own process with its own eNet endpoint, so a machine
paired with your phone answers your ARC with your own claude or codex login.
It needs no Exponential account.

## Use

```sh
curl -fsSL https://exponential.at/install.sh | EXP_ARC=1 sh   # ARC only
arcd pair                 # shows a QR code; scan it in the ARC app
arcd install              # run at login (systemd user unit / launchd agent)
arcd doctor               # pairing, devices, agent login, speech
```

| Command (`arcd …` = `exponential arc …`) | What |
| --- | --- |
| `pair [--name] [--agent claude\|codex] [--cwd] [--language auto\|de\|en] [--no-speech]` | `backends add arc`: pairs with the phone and adds a backend |
| `agent [list]`, `agent use <claude\|codex> <account> <model>` | The logins the agent can run on, with health and usage; picks one for this ARC |
| `voice …`, `genui …` | The voices; the genUI model |
| `doctor`, `caps` | Checks; what this build can do |
| `install` | An older arcd's pairing first (`migrate`), then the daemon's service |
| `migrate [--dry-run] [--now]`, `migrate --rollback` | Below |
| `daemon`, `backends`, `update`, `uninstall` | The machine's runner: `exponential daemon`, `backends`, `update`, `daemon uninstall` |

Everything is in Exponential's data dir (`$EXP_DATA_DIR`, else
`~/.local/share/exponential`, or `~/Library/Application Support/at.exponential`
on macOS): the registry `backends.json`, each pairing in `arc/<device>/`
(`identity`, the seed, 0600; `scanned.json`, 0600, only between a scan and
the start of the service, see proto.md; `cert`, `registry`, `surface.json`,
`modules.json`, `agent-session`, `agent.json`, `voices/`), the speech models
in `talk/` and the logins, both shared with Exponential. One service runs it:
`exponential-daemon` (systemd) or `at.exponential.cli` (launchd).

## From the separate arcd

Before #EXP-2807 arcd was a binary of its own, with `~/.local/share/arcd` and
the service `arcd.service`. `arcd migrate` (`cli/src/commands/arc_migrate.rs`)
brings its pairing over, so the phone and the ARC keep working unpaired:

1. The old service stops, and its process is gone: the key of the pairing
   never runs twice.
2. The pairing is copied, the speech models are linked.
3. The old data dir, unit and binary are renamed to `*.migrated`; `arcd`
   becomes a link to this binary.
4. The pairing joins `backends.json`, beside the account the daemon serves
   already. The daemon restarts into one worker per backend.

The installed service does this by itself, soon after it starts and once no
session runs in it, when the older arcd's own service is installed; files
alone stay where they are. A move that fails is tried again with the next version;
one that was cut off is put back at the next start and then done again. By
hand, `arcd migrate` refuses while the daemon hosts sessions (`--now`
overrides: they continue after the restart). When a step fails it puts
everything back. A pairing with a person this runner is paired with already is
not copied: it goes away with the older arcd.
`--rollback` does that later, with the voices and device list of today, and
the service leaves the older arcd alone from then on. What
a drop-in of the old unit set no longer applies; the dry run lists them.

## Agent login

The agent runs on a login of Exponential's account store on this computer
(in the data dir). `arcd agent use`
picks CLI, login (profile id or email) and model, one pick per ARC backend
(`agent.json`); it is read before every turn, so no restart is needed.

Every fresh run picks as Exponential's own sessions do
(`eagent::accounts`): the chosen login, unless it is signed out or a claude
login out of quota, then the next healthy one. The ARC says so once with the
next answer, and the phone's feed gets a `note`; both name the agent, never
the login or its address. The conversation goes on when
the login the run starts on has it: claude logins share their conversations,
codex logins do not. With nothing picked it is the login last used on this
computer. Without Exponential's logins the agent uses the CLI's own login.
`generate_ui`'s hosted fallback spends the same claude login.

## Pairing

arcd is a `Runner` device of your device registry (`docs/registry.md`).
`arcd pair` starts an eNet node, opens it for the pairing window and prints a
QR code plus the ticket to paste. The phone (`ArcRelay::pair_runner_start` /
`pair_runner_finish`) dials the ticket, offers your user and gets arcd's
request. After a scan nothing is compared; after a paste both screens show a
code and both people confirm (`docs/registry.md`). Then its `Approver` mints a cert with
the `runner` cap. arcd then joins the registry (`RegistryNode::join`) and
follows its records: a revoked ARC or phone stops being trusted live.

## Wire

arcd is the Noise responder of ARC wire v1 (`docs/proto.md`) behind the
phone's relay: the phone forwards HANDSHAKE/SEALED on eNet `chat` and
SEALED_AUDIO on `call`, never decrypting. An ARC is trusted when the
registry has a live cert with the `remote` cap for its key
(`device_registry::noise::check`). Per sealed ARC arcd keeps one session; a
new msg1 restarts it.

When the phone's connection goes, arcd keeps the session (amendments 27, up to
24 hours, in memory only) and sends nothing until that phone relays the ARC's
next message; the phone's and the ARC's place in the registry is checked first,
as with every message. A removal ends the session at once. A running turn works
on. Its answer is kept as text for 10 minutes: at most 60 s old it is spoken
when the phone is back, otherwise only shown. An open question waits too; words
the person was still saying are dropped.

On a session arcd sends EVENT `state` (`idle`, `listening`, `thinking`,
`speaking`), `glance` (`tasks`, `ci`) and, unless the ARC is known to ask for it
(`display.refresh {input: 1}`), the display keyframe. It answers
`ping` with `pong`, and LOCAL `display.refresh` with a keyframe, or with
`display.clear` when nothing is shown. Each ARC keeps its own copy of the shown
surface until the next show, also across a reconnect, laid out for the screen
that ARC last reported (`w`, `h`, `round`; 466 × 466 round when it reports
none). A surface the person left
(`display.close`) stays away from that ARC until the next show.

### A voice turn

1. COMMAND `talk.start`: state `listening`; a running turn is cut off
   (barge-in).
2. AUDIO stream 0 (the #ARC-12 profile: Opus 16 kHz mono, 20 ms frames,
   seq from 0, a gap is loss and becomes silence) goes to etalk's speech
   worker (`arcd __speech-worker`); each heard phrase is a partial
   `transcript` EVENT.
3. `talk.end`: the final `transcript`, state `thinking`, and the text goes
   to claude/codex through eagent, resumed across turns
   (`agent-session`). `talk.cancel` drops the turn.
4. The reply comes back as a `reply` EVENT (always, also with speech) and as
   TTS: AUDIO streams `0x80`+ (Opus 16 kHz, ≤ 24 kbps, 20 ms, seq from 0)
   paced in real time 3 s ahead, then `AUDIO_END{stream, frames}`. State
   `speaking` goes with the first packet, `idle` after the last.

The agent's questions become `ask` EVENTs; the answer COMMAND picks an option.

## Tools

The agent gets an MCP server `arc` (emcp, local, a bearer token per run):

| Tool | What |
| --- | --- |
| `show` | `target: "arc"` (`"charm"` too): keeps the latest surface and lays it out through eui-micro into DISPLAY messages, sent inside the session (amendments 31); `surface: null` clears it (LOCAL `display.clear`). The ARC gets a keyframe on every new session and on LOCAL `display.refresh` |
| `tasks_list`, `tasks_add`, `tasks_update` | The ARC's task list (until #ARC-7); changes go out as a `tasks` glance |
| `ci_report` | A CI run's state, shown as the `ci` glance |
| `generate_ui` | #ARC-27: an `<a2ui>` Express block, checked by eui-core's compiler (genui-model.json `tool`). Off when `arcd genui use off` |

### generate_ui

`generate_ui` runs on this machine's genUI model, the chain of
Exponential's genUI model contract (genui-model.json):

1. **Local:** a private genUI model imported on this machine (`arcd genui
   import <file.gguf> --id r9-4b --name …`), run by genui-local's pinned
   `llama-server` on the GPU (Vulkan on Linux, Metal on macOS): a draft
   under the Express grammar, then one critique pass. The default pick
   `local` is the contract's `localDefault` (r9-4b; below 12 GB of RAM the
   smaller `localLowRam` model when it is imported).
2. **Hosted fallback:** this machine's claude CLI in print mode (`haiku` by
   default) when no local model or runtime is there or the local model fails.

The weights stay on the machine: arcd never downloads, uploads or offers a
genUI model; only the pinned llama.cpp runtime is downloaded. The setting
is `<data>/genui.json` (`arcd genui use <local[:id]|haiku|opus|off>
[--fallback …]`); `arcd genui` and `arcd doctor` show the chain;
`arcd genui generate <request>` is one call by hand.

A live feed of the same events (steer-style `AF1` frames: subscribe with a
`since`, catch up, then live) goes to the phone for its own screens.

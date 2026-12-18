# @exp/eagent

The Agents module's orchestration spec (#EXP-1508): the session tree, the bus, wake-ups,
end reports, caps and the watchdog, extracted from Exponential's server
(`apps/web/src/lib/sessions`, `lib/agents/triggers.ts`). Each
`fixtures/*.json` is the spec (its `$comment`) plus scenario cases; `src/`
holds the pure TypeScript reference, `reduce(state, event) → { state,
effects, result | failure }`, that replays them. `eagent-hub-core`
(#EXP-1509, `apps/desktop/crates/eagent-hub-core`, Rust + WASM) replays the same
fixtures (`src/suite.ts` is the shared replay; `bun run test:wasm` runs it
against the WASM build of `scripts/build-eagent-wasm.sh`); the server's pure parts
and copy are drift-gated by `apps/web/src/lib/sessions/eagent-spec.test.ts`.

Shared types come from Core: every event is an `Envelope` (unix ms `at`,
dotted `kind`), every id follows Core's id rule, every refusal is a
`Failure` (`invalid`, `limit`, `conflict`, `not_found`).

| fixture | covers |
|---|---|
| `rules.json` | thresholds (caps, reuse, watchdog, triggers), the hub's copy, fixture defaults |
| `tree.json` | roots and children, the depth and live caps, claims and the first brief, revive and continue, End |
| `bus.json` | who hears a transition, what wakes, privacy and sealed lines, reports |
| `wakeups.json` | watchers and event watches (#NEW-49), pending input, schedules (fold, re-arm, quiet ticks), event triggers |
| `watchdog.json` | unclaimed, nudges, stuck, offline, interruptions and their resume clock, usage walls, the heartbeat |
| `reuse.json` | when an agent's message reuses a thread or forks a fresh one |
| `start-replay.json` | a retried new-root start from a session returns the root it made (#FEED-386; server only) |
| `subagents.json` | CLI subagents as child rows the device writes (#EXP-1731): their edges, no slot, no wake-up of the parent, sends go to the parent, strays swept |
| `incidents.json` | the field failures of 2026-10-30/31 (#FEED-172, #EXP-1500, interrupted runs, #FEED-178) |

Events: `send.start`, `send.message`, `send.watch`, `send.unwatch`, `watch.fire`, `session.end`,
`session.pr_opened`, `device.claim`, `device.report`, `device.reply`,
`device.consume`, `device.subagent`, `device.heartbeat`, `watchdog.tick`, `trigger.schedule`,
`trigger.event`. Effects: `post`, `edit`, `brief`, `nudge`, `kill`.

Out of the core on purpose: cron matching (the host scheduler sends the due
minutes), I/O, the clock, sealing (the hub only sees the `sealed` flag and the
device's per-tree copies), access checks beyond visibility.

Licence: Apache-2.0

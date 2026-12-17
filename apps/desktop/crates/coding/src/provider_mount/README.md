# The provider mount (#EXP-2791)

The one path from an agent to the ops of a provider package (an App wrapper,
`docs/spec/app-wrappers.md`). One device MCP server, `providers`, with one tool
per op: `mcp__providers__<provider>__<op>`.

The rule and its cases are `packages/emcp/fixtures/provider-acts.json`
(TS `@exp/emcp/provider-acts`, Rust `emcp::contract::provider_acts`). What a
package declares about its ops is `packages/eengine/fixtures/express-provider.json`
(`actClass`, `destination`, `argumentsLeaveDevice`).

**No action can run for an agent on any device until the broker channel
exists (#EDE-343).** `NoBroker` is the only real implementation of the policy, and it
refuses every effect op. Reads work, behind the developer switch.

## The rule

A session tree can never be shown to be clean, so an agent is always treated
as holding untrusted text.

| Op | For an agent |
| --- | --- |
| `read` | Runs if the person granted reading the provider. The result is labelled data. |
| `effect` | Runs only with a grant from the person's policy for this provider (id and hash), this op and this exact destination, for one call or for the session. |
| `effect` of class `sends_to_people`, `pays`, `deletes`, or with no class | Asked on every call, with the real arguments. |
| `effect` to a `person` or a `room`, whatever its class | Asked on every call: other people see it. A package that declares `other` there does not load (`actClassDestination`). |
| `effect` with destination `none` | Only ever granted for one call. |
| any `effect` where nobody can be asked | Refused, `no_confirmation_possible`. Today that is every device. |
| any `effect` of a tree whose root does not run on this device | Refused, `root_not_here`. |

A person acting from a screen does not come through here; the rule has no
input by which a call could claim to be one.

A tree's grants live while its root's run is on this device. When that run
ends, for whatever reason (the session ended, stopped, or moved to another
device), the policy hears `tree_ended`: from another device, the end of the
tree might never arrive here. A child whose root runs elsewhere reads, and
acts on nothing. The gate checks this again right before the policy's last
check, so a root that leaves while a call waits for its turn spends nothing.

A root's run does NOT end at every turn: between turns it stays live. It ends
when the session ends or is killed, moves, is suspended (an account switch),
is lost, or after 30 minutes quiescent (`coding::pickup::release_idle`,
`IDLE_RELEASE` = `codingSession.idleReleaseMinutes`; quiescent = between
turns, no backgrounded subagent, no open card; children running in their own
sessions do not keep it live). **Known limit, to settle with #EDE-343:** a
root that idles 30 minutes while its children work is released, so from then
on those children act on nothing and the tree's session grants are gone; the
next message to the root starts a new run, and the person is asked again.
That is the safe side and stays so until the broker channel can tell this
device a remote root's end.

## A call of an effect op

1. The arguments are checked and completed (defaults filled in). A package
   that names one param twice does not load (`paramTwice`).
2. Their canonical JSON is hashed. For an op asked on every call they are shown
   whole, in the op's declaration order: texts line by line, lists of plain
   values item by item, records of plain values field by field. What does not
   fit (1000 characters, 32 items, anything nested deeper) is refused before
   anybody is asked (`arguments_too_large`); so is what the secrets prompt
   would refuse to draw, a list item or field value with a line break or an
   empty field key (`malformed`). Other ops may show a long text cut, and such
   a list or record as its size. These are the secrets policy's own limits.
   A key an agent names twice is one value (the last) from the parser on: what
   is shown, hashed and sent is that one.
3. The policy decides and, if needed, asks. The answer must come within the
   call's budget (120 s at most, less if the agent CLI waits less, minus the
   op's own 30 s). No answer = `not_confirmed`.
4. When the call's turn comes, the mount hashes the exact values the script is
   about to get and compares them (`arguments_changed`), has the policy
   confirm the call, and writes the `sending` row with the grant. If that row
   cannot be written, nothing is sent (`audit_failed`).
5. The op runs once. Nothing is retried. `unknown_outcome` means it may have
   happened.

If the run ends or is resumed in between, the question is withdrawn and the
call is refused (`cancelled`). Every allowance the policy hands out goes back
to it exactly once, in `confirm_act` or in `release` (a refusal, a call that
never reached its turn, a panic); every open question ends with an answer or
`cancel`, a panic in the wait included. `release` is `ede-secrets`'
`Policy::release_act`: a `once` ends at once, and releasing a SESSION
allowance must leave nothing extra broker-side (its grant stays exactly as it
was; nothing is spent, added or counted). A refusal of the release is logged.

## What is written down

- **Labels**: `<data dir>/provider-labels/<root session id>.jsonl` (a regular
  file: a FIFO, a symlink or anything else is not read or written, and counts
  as corrupt), one
  `{"kind":"untrusted","source":"<provider id>"}` per provider whose text the
  tree has read, named by the provider whatever its package's `source` says.
  Written before the agent gets the result, never removed, no content. Labels
  are facts for the prompt and the audit; they change no decision. Only the
  first 64 KiB are read and the file is not written past them; lines that are
  no label are counted and logged; the file is read again only when its length
  or time changed. A failed write is logged and the label is kept in memory.
- **Audit**: `<data dir>/provider-acts.jsonl`: one row per refusal; per effect
  a `sending` row before it starts and its outcome row after (a crash in
  between leaves the `sending` row); one `read` row before each read whose
  arguments leave the device. No arguments in any form. A refusal after the
  policy's last check names the grant it spent. The fixture says why the MCP
  audit row (`audit.json`) does not fit.

Both files are readable and writable by anything running as the same user, an
agent's shell included: a shell can forge labels or remove them, and append
or delete audit rows. That is why labels decide nothing. They are records, not
evidence against a hostile agent.

## Switching it on (developers only)

Off by default. `settings.json` in the data dir:

```json
{ "developerProviders": ["/abs/package", { "path": "/abs/other", "files": { "slot": "/abs/dir" } }] }
```

It is read at every launch and resume; a run keeps what it was launched with.
Listing a package grants its reads, unsigned packages included; the consent
screen is #VAPP-354. It grants nothing else: a `files` slot is bound only to
the directory listed for it (bound as the canonical path that was checked,
so a symlink swapped in later is not followed), never to `/`, the home directory, or a directory
that holds or lies inside the app's data dir, and never a slot the package
does not declare; `net`, `secret`, `open` and `ui` stay unbound. Sandboxed
(teammates') runs and asides never get the mount, and code mode's scripts
cannot call it.

**The switch is writable by any shell of the person's, an agent's too.** An
agent can list its own unsigned package for its next session. So, as a
condition and not a wish: before a broker, `net` or `secret` is wired,
packages must come through consent, not through this switch, and the switch
must not be lifted for reads with `argumentsLeaveDevice` without a gate (such a
read sends its arguments out; today it is only on record).

`eengine-provider-worker` must sit beside the executable
(`cargo build -p eengine-provider`); no release ships it yet. Without it
nothing is mounted.

## What is not here yet

- **The real policy.** `policy::ActPolicy` is shaped like `ede-secrets`'
  `decide_act` and `confirm_act`, plus `tree_ended` when a root session ends.
  Wiring it needs a channel through which a session host (the daemon, the app)
  reaches the broker and proves that it is the host: #EDE-343.
- **Other ports.** Only `files` slots are bound. `net`, `secret`, `open` and
  `ui` fail typed, so the Steam sample's web reads and its effects cannot run
  here even with a broker.
- **Labels across devices.** A tree that runs on several devices has each
  device's labels only on that device.

## Honest limits

- A grant does not stop an agent that is willing to misbehave. It has Bash and
  the web outside this path. The rule keeps a provider's own ops from being the
  easy path, and puts the consequential calls in front of the person with
  their real content.
- For a GUI wrapper, the app's profile directory (its login, its database) is
  readable by an agent's shell until #EDE-145.
- What an agent has read it can send out another way: #EXP-2821. A read with
  `argumentsLeaveDevice` is itself a way out, and only says so in its
  description.
- `actClass` and `destination` are the package's own words. A package that lies
  about them is stopped only by review and by what its ports allow.
- The destination of a `sends_to_people` op names everyone the call reaches.
  Recipients in another param (a cc) are in the content the person reads; an op
  with no single destination declares `none`. Nothing checks at load that a
  package did this.
- If the agent's CLI gives up on a call, the mount is not told. The question
  stays open until the budget ends, and a yes in that time still runs the op.
  A retry is a new call: it is asked again and gets its own grant; a `once`
  is never used twice.

## Switching "ask on every call" off

It takes two changes. The secrets policy has `CONFIRM_IRREVERSIBLE_PER_CALL`;
this side has one list, `provider_acts::CONFIRM_PER_CALL`, locked to
`confirmPerCall` in the fixture. With only the policy's switched off, the mount
refuses the session grants it then hands out (`lifetime_not_offered`). The
same holds for `perCallDestinations` (`person`, `room`): the secrets policy's
`per_call` must agree. Tests compare the classes, destination kinds and
limits, and the secrets policy's `confirmPerCallDestinations` with
`perCallDestinations`, with a pinned copy of its lists (`secretsAct`, naming
the commit it copies, 77f33d0c6d) always, and with
`packages/ede/fixtures/secrets-act.json` itself once that file is in the
checkout.

# emcp

MCP for Exponential's devices, on [rmcp](https://github.com/modelcontextprotocol/rust-sdk),
the official Rust MCP SDK: a loopback Streamable HTTP server behind a
tool-provider trait, a blocking client, an OAuth client whose credentials live
in a vault the host provides, the **local hub** that puts several MCP servers
behind one endpoint with a grant per run and an audit row per call, **code
mode** (feature `codemode`), and the MCP Proxy contract (`packages/emcp`) replayed
from its fixtures.

Everything is blocking from the host's side: the SDK runs on emcp's own
runtime threads, never under a host's executor. The crate talks to no server
of its own and reads no settings file or env var.

Exponential links it from the `codemode` crate (a re-export of
`emcp::codemode` plus the contract's tool rows), the `api`/`ui` crates (their
calls into the instance's `/api/mcp`), epilot and epilot-screen (their tools);
other apps link it as a git dependency.

## Core

The API speaks Core's types (`apps/desktop/crates/ecore`, #EXP-1517), re-exported
as `emcp::ecore` and `emcp::{SessionId, Token, Failure, ErrorCode, DeliveryVerdict}`:
a run's bearer is a `Token` (64 lowercase hex, checked with `parse_bearer`), the
run is a `SessionId`, a refusal is a `Failure`, and `ClientError::delivery()` says
whether a failed call never ran. Core is emcp's one path dependency: the git
checkout of an `emcp-v*` tag carries it at the same commit.

## Consuming

`publish = false`: consume it as a git dependency on a release tag. Tags are
`emcp-v<version>`, `<version>` being the crate's `version`. The rules are the
git-tag policy in `docs/libraries.md` ("Consuming from another repo").

```toml
[dependencies]
emcp = { git = "https://github.com/Niach/exponential", tag = "emcp-v0.2.0" }
# with code mode:
emcp = { git = "https://github.com/Niach/exponential", tag = "emcp-v0.2.0", features = ["codemode"] }
```

The contract is compiled in with `include_str!` (a git checkout carries the
fixtures; a crates.io package would not):

| Fixture | What it decides |
| --- | --- |
| `packages/emcp/fixtures/exposes.json` | an app's MCP tools as declarative bindings: validation, `${input.x}` resolution, `<app>__<tool>` naming and collisions, the upstream call-time check, the `_meta` provenance |
| `packages/emcp/fixtures/automations.json` | an app's automations (#VAPP-220): validation, the schedule spacing, trigger matching + the loop guard, the sponsor, the rate cap, `${record.x}` resolution, the audit names |
| `packages/emcp/fixtures/access.json` | who sees and calls which app tool: `mcp_grants`, the member × app policy (no row = `write`) |
| `packages/emcp/fixtures/audit.json` | the `mcp_calls` row: canonical JSON, the args hash, the status rule, 90-day retention |
| `packages/emcp/fixtures/vault.json` | `ev1.<kid>.<iv>.<ciphertext‖tag>`: AES-256-GCM, the AAD binding a value to its row and key |
| `packages/emcp/fixtures/upstream.json` | one member's connection to one upstream: states, transitions, what is callable |
| `packages/emcp/fixtures/hub.json` | the local hub: server names, a run's `<server>__<tool>` list under its grant, routing, the `mcp_calls` row of every call; `events`: list_changed forwarding, the `events/stream` reducer, reconnect delays (`contract::events`) |
| `packages/domain-contract/fixtures/app-actions.json` | which `exponential.<noun>.<op>` actions exist, which are destructive or owner-only |

## Serve, call, authorize

```rust
// Serve: a ToolProvider on 127.0.0.1:<port>/mcp, one bearer token per run.
let info = emcp::ServerInfo { name: "clock".into(), version: "0.1.0".into(), instructions: None };
let server = emcp::Server::serve(info, Arc::new(Clock))?;   // Clock: impl ToolProvider
let run = emcp::SessionId::new("run-1")?;                   // Core's id rule
let token = server.grant(&run, "EXP-12");                    // an ecore::Token; an earlier one of run-1 dies
// MCP config: { "clock": { "type": "http", "url": server.url(),
//               "headers": { "Authorization": token.header() } } }
server.revoke(&run);                                         // the provider hears ended(&run)

// Call: any Streamable HTTP server, headers resolved by the host.
let upstream = emcp::Upstream { name: "exponential".into(), url, headers };
let client = emcp::Client::connect(&upstream, "my-app", timeout)?;
let result = client.call("exponential_issues", json!({ "op": "get", "id": "EXP-12" }), timeout)?;

// Authorize: OAuth (discovery, DCR, PKCE, refresh), credentials in a Vault.
let authorization = emcp::oauth::begin(&config, vault.clone(), "linear")?;
open_browser(authorization.url());
authorization.finish(&code, &state)?;
let client = emcp::oauth::connect(&config.url, vault, "linear", "my-app", timeout)?;
```

## Local grants (#EXP-2805)

A loopback bearer is no gate on a desktop: a run's token rides its agent's
environment, and every program of the same user reads `/proc/<pid>/environ`.
A server whose tools no such program may reach (the screen, the clipboard,
input, the screenshots of screen memory, and code mode, whose scripts reach
them) grants LOCALLY instead: the run is admitted by WHICH PROCESS connects,
and nothing copyable is handed out.

On Linux and macOS a run's screen tools are reached by who holds the
connection, not by a token: nothing a program can copy from a run lets it
in. What still gets in is anything that runs or relays inside the run: code
the agent executes, a forwarding server or a browser the run starts (the
endpoint checks that requests come for its own address and not from a web
page), and text written into pipes between the run's own processes. A
forwarder the run starts (a dev-server proxy route, `socat`, an SSH
forward) makes the run's access reachable by whoever reaches the
forwarder. A debugger that may attach to your processes (Yama 0 on Linux,
developer mode on macOS) owns any run. On macOS the peer is pinned by its
start time, with a gap of an instant at connect. Windows keeps the token in
the environment.

```rust
let token = server.grant_local(&run, "EXP-12");  // the host's own; loopback refuses it
let url = server.local_url()?;                    // "unix:<socket>", the host's endpoint
emcp::local::set_resolver(|pid| who_is(pid));     // pid → SessionId (the run's tree)
emcp::local::set_socket_resolver(|inode| holder(inode)); // Linux: socket → (pid, SessionId)
match emcp::local::run_endpoint(&url) {          // what the run's MCP config names
    Some(RunEndpoint::Http(loopback)) => {}       // Linux: the loopback URL, NO header
    Some(RunEndpoint::Stdio { command, args }) => {} // macOS: `<exe> __mcp-bridge <socket>`
    None => {}
}
```

**Linux.** The run's config names the server's loopback URL plus the run's
own path segment (`local::run_path`, one-way from the host's token: not a
gate, a program of the person's can read the config, but a web page cannot
know it), and no header. A request to it is the session whose run HOLDS
the connection's client end: its row in `/proc/net/tcp` (this user's,
established) gives the socket's inode, the host's socket resolver finds
`socket:[inode]` among the fds of a registered run's process tree (each
process held by a pidfd while it is read) and the holder's ancestry names
the session. The holder is pinned per connection; every later request on
it re-checks that the same process still holds the socket and still
descends from the run. A socket cannot be taken from the process that
holds it: `/proc/<pid>/fd/N` of a socket does not open (ENXIO), and
`pidfd_getfd` needs ptrace. A browser the run starts holds its connections
too, so a request on that path must also be one no web page can make (W1):
`Host` exactly `127.0.0.1:<port>` or `localhost:<port>` (DNS rebinding names
another host), no `Origin`, `Sec-Fetch-Site` absent or `none`, a POST's
`Content-Type` exactly `application/json`, only POST, GET and DELETE (a CORS
preflight is a 403), and no `Access-Control-*` header in any answer. claude
(node) and codex (`codex-mcp-client`, rmcp over reqwest) send exactly that.
The bare `/mcp` still needs a loopback grant's bearer. For the same reason the engine gives the agent
CLI socketpairs, not pipes, as its stdin, stdout and stderr
(`eagent::engine::transport`): a pipe of the agent's is openable through
`/proc/<agent>/fd/0` by any program of the person's, and that stream is
the whole run's control channel (a socketpair reads and writes like a
pipe for the CLIs: EOF when the other end closes, EPIPE on a write after;
claude's stream-json and codex's app-server checked with 1-2 MB lines).
Only the host process itself speaks on the unix socket (code mode's
in-process `tools.computer.*`, by its bearer).

The lookup fails closed: no holder in any registered tree, holders in two
runs' trees, a row that is not this user's or not established, a holder
whose ancestry no longer reads, or a tree too big to scan is a 401 (a
holder not found yet is looked for again for 1.5 s, a run being
registered). A process exiting mid-scan can only hide a holder, never add
one. `/proc/net/tcp` is the host's network namespace: a process in another
namespace reaches its own loopback, never this listener, and a sandboxed
run (#EXP-2231, its own namespace) is never given a local grant anyway
(no computer use, no screen memory, code mode on a bearer). Claude's Bash
tool runs each command with stdin `/dev/null` and its output to files, so
a tool command reads no pipe of the run's; a pipe the run's processes make
among themselves stays theirs (the table below).

**macOS.** The agent CLIs speak stdio or HTTP to their
servers, not HTTP over a unix socket, so the run's config starts the host's
own executable as `__mcp-bridge <socket>` (`local::bridge`: call
`requested()` / `run_and_exit()` first thing in `main`), a relay that holds
no secret. On the socket the kernel names the peer (`LOCAL_PEERPID`; its
start time is read at accept and must still be its start before and after
the resolver maps it to its run by ancestry) and the connection serves ONE
request: a connection kept after its connector exited, by a process that
then waits for the pid to be reused, is never served again. There is no
procfs to reach into another process's pipes.

The unix socket serves one request per connection on Linux too, where
only the host process itself is served there (by its bearer). A peer is
pinned by its pidfd (`SO_PEERPIDFD`, Linux 6.5): on an older kernel no
other peer is known at all, never by its pid alone; the loopback lookup
needs `pidfd_open` (Linux 5.3), without which nobody is admitted.

The socket is `$XDG_RUNTIME_DIR/exponential-mcp/<name>-<pid>-<n>.sock` (else
`<temp>/exponential-mcp-<uid>/`): the directory is made 0700 and checked
(a real directory, this user's, 0700), the socket 0600 and checked; a path in
the way that is not this user's socket is refused, never reused.

The device's resolvers (`eagent::run_peers`) are ancestry: the process must
descend from the agent process the engine spawned for that session, each
hop held by a pidfd while it is read, a parent younger than its child (a
reused pid) refused, the root matched by pid and start time and forgotten
when it is reaped. What that does and does not stop:

| A same-user program that… | |
| --- | --- |
| reads the agent's environment, argv, MCP config or any file of the run | gets no credential: there is none |
| connects to the loopback port or the socket itself, with any header | 401: it holds its own connection, and it is no run's |
| copies the host's token from wherever it can read it | there is none to read; loopback refuses a local grant's token anyway |
| writes into the agent's stdin or the stdio of a relay through `/proc/<pid>/fd` | Linux: refused (ENXIO), they are sockets |
| belongs to another run's tree | acts as that run, never this one |
| keeps a connection the run opened after leaving the run (double fork), or lingers after its run's agent was reaped | 401: the holder is out of the tree, or the root is forgotten |
| moves itself into the run's cgroup | nothing: the check is ancestry, not the cgroup |
| ptraces a process of the run (Yama `ptrace_scope` 0; macOS developer mode or a debugger entitlement) | anything the run can do. Yama 1 (Ubuntu, Mint) forbids it |
| writes into a PIPE the run's own processes made among themselves (an interpreter fed by a pipe inside the tree), or is handed a socket by the run (`SCM_RIGHTS`) | anything that process can do: the run gave it the way in |
| reaches a forwarder the run started (a dev-server proxy route, `socat`, an SSH forward) | the run's access: the forwarder holds the connection inside the run |
| is a web page in a browser the run started (DNS rebinding, a cross-origin POST) | 403: another `Host`, an `Origin`, a simple content type or a preflight; and it cannot know the run's path |
| writes what the run executes: the worktree's scripts, a hook in `~/.claude`, an account profile under the data dir, the `exponential` or agent CLI binary in a user-writable place such as `~/.local/bin` | runs INSIDE the tree and is the run. Not this fix's door: that is the agent-session sandbox (#EDE-145) |

Windows has no local grants (`local::supported()` is false, as on the
BSDs, where nothing pins a peer beyond its pid) and keeps the loopback
bearer: any program of the person's there can already send input,
read the screen and open the agent's memory itself, so a peer check would
add nothing. The same holds on X11 (XTest, XGetImage), where local grants
still apply but buy little.

## The local hub

One loopback endpoint over several MCP servers (#EXP-1507). Mount upstreams
(Streamable HTTP, headers resolved) and in-process `ToolProvider`s under a
name; admit each agent run with a grant (`read` | `write` per server, a server
not named = none) and hand it one token. The run lists `<server>__<tool>` for
the tools its grant covers (a tool is `read` iff `readOnlyHint: true`); a call
to anything else is MCP's unknown-tool error. Every `tools/call`, refused ones
included, becomes one `mcp_calls` row (audit.json's columns) handed to your
`AuditSink` (`MemoryAudit`, `JsonlAudit`, or your own).

Upstream notifications (#EXP-2680, hub.json `events`): a mounted server's
`notifications/tools/list_changed` drops its cached tool list (one
`subscriptions/listen` per connection on 2026-07-28 when it advertises
`tools.listChanged`; an older server's own notification counts the same).
`Client::stream_events` holds one `events/stream` (SEP-3415) through the
fixture's reducer, and `device_events::spawn` is the device host's loop over
the servers routed to it: list the subscriptions every `resyncMs`, one stream
each, forward in batches of `batchMax` with the cursor, reopen after
`graceful`/`dead` with `reconnect_delay_ms` + jitter, never after `terminated`.

```rust
let hub = emcp::hub::Hub::serve(info, Arc::new(emcp::hub::JsonlAudit::new(path)))?;
hub.mount("linear", emcp::hub::Mount::Upstream(upstream))?;
hub.mount("computer", emcp::hub::Mount::Provider(Arc::new(Computer)))?;
let grant: emcp::hub::HubGrant = serde_json::from_value(json!({
    "servers": { "linear": "read", "computer": "write" }, "teamId": null, "userId": null,
}))?;
let run = emcp::SessionId::new("run-1")?;
let token = hub.grant(&run, "EXP-12", grant);      // MCP config: hub.url() + token.header()
hub.revoke(&run);
```

## Code mode (feature `codemode`)

`exec` + `describe` on one loopback endpoint: a script the agent writes calls
the run's OTHER MCP servers as `await tools.<server>.<tool>(args)`, in
parallel, and only its output reaches the model. Scripts run on boa in a
worker process (the host's own executable re-run as `__codemode-worker`:
call `emcp::codemode::worker::requested()` / `run_and_exit()` first thing in
`main`), killed at the deadline, a revoke or the memory ceiling. The MCP
gateway (`gateway_grant`) shares the listener: a transparent proxy with a
per-run `GatewayTransform`. A host with tools of its own installs a
`SubjectTable` (`set_subject_table`) so the call log names their subjects.

### The public API

| Item | Role |
| --- | --- |
| `server::ToolProvider` | `tools()`, `call(caller, name, arguments)`, `ended(session_id)`: what the server asks of its host |
| `Server::serve` / `serve_with` | bind `127.0.0.1:0`, serve a provider (plus `RawRoute`s that own their prefix and their auth) |
| `Server::{grant, revoke, revoke_all, admitted, url, base}` | the runs' tokens and the endpoint |
| `Server::{grant_local, local_url}`, `local::{set_resolver, set_socket_resolver, run_endpoint, RunEndpoint, bridge, socket_of, supported}` | local grants (#EXP-2805) |
| `Client::connect`, `list_tools`, `call`, `client::call_once` | the blocking client; `ClientError` = `Http(status)`, `Transport`, `Rpc`, `Timeout` |
| `oauth::{begin, Authorization::finish, connect, connected, disconnect}` | an OAuth connection, following `upstream.json` |
| `oauth::{Vault, SealedVault, MemoryVault}` | where credentials live; `SealedVault` seals every value with `contract::vault` |
| `server::ToolProvider::{tools_for, try_call}` | optional: a per-run list, and MCP's unknown-tool error instead of content (`Refusal`) |
| `hub::{Hub, Mount, HubGrant, AuditSink, MemoryAudit, JsonlAudit, AuditRow}` | the local hub |
| `codemode::{grant, grant_local, gateway_grant, revoke, worker, set_subject_table, …}` | code mode (feature `codemode`) |
| `Client::{events_advertised, listen_list_changed, stream_events}`, `device_events::{spawn, DeviceEventsHost}` | upstream notifications and event streams (#EXP-2680) |
| `contract::{exposes, automations, access, audit, vault, upstream, hub, events, actions}` | the pure contract, one module per fixture |

`tests/fixtures.rs` replays every fixture case; `tests/loopback.rs` serves and
calls over a real socket; `tests/local.rs` the gate of local grants; `tests/hub.rs` replays hub.json's list and call cases
through a real hub (`cargo test -p emcp --features codemode` runs code mode's
own tests too).

## The dependency rule

No Exponential app crate (`api`, `domain`, `coding`, `ui`, `app`, …) and no
other lib of this repo, gated by `tests/dependency_gate.rs`. The hosts
(codemode, epilot, epilot-screen, `api`, `ui`) depend on emcp, never the
reverse; what code mode needs from Exponential (the contract's tool rows)
comes in through `set_subject_table`. eui-core stays off it: it is published on crates.io, which cannot
carry a git dependency.

## Licence

Apache-2.0.

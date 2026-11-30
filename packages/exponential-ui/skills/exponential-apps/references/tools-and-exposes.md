# Tools, exposes and extensions

> Generated from packages/exponential-ui/docs/package-format.md (Tools, Exposes, Extensions) (genUI 0.22.0) by packages/exponential-ui/scripts/generate-skills.ts — do not edit.

## Tools

`tools: {<id>: Tool}` registers MCP servers or scripts a package's functions
call. A tool id follows `^[a-z][a-z0-9]*(_[a-z0-9]+)*$` (no `-`, no `__`, no
leading or trailing `_`).

| kind | keys | runs |
| --- | --- | --- |
| `mcp` (remote) | `title`, `description?`, `url` (absolute `https:`; `http:` only for a private host the host's URL policy opts in) | an MCP server over Streamable HTTP |
| `mcp` (local) | `title`, `description?`, `command`, `args?: [string]`, `env?: [NAME]` | an MCP server over stdio, a local process |
| `script` | `title`, `description?`, `command`, `args?: [string]`, `env?: [NAME]` | one process per call: the call's `args` as JSON on stdin, its stdout (JSON) is the result |

An `mcp` tool has exactly one of `url` / `command`. `env` lists variable
NAMES the host passes through from its own environment; a package never
carries values or secrets. Functions: an MCP tool's tool `<name>` is the host
function `tools_<id>__<name>` (args = its arguments, a character of `<name>`
that is no identifier character reads `_`); a script is `tools_<id>`. They are
listed in `functions` like any other (`tools_<id>__*`). Two tools of one server
whose names read alike are a call error (`ambiguous tool name`).

**Consent (the host MUST show it).** No tool runs before the person allowed
it. Before a tool's FIRST call the host shows a consent card with the tool's
row from `toolConsent(pkg)`: `{id, kind, transport: http|stdio|script,
title, description, target, env}`, `target` = the url, or the command line
exactly as it will run (`command` then every arg, an arg with a space, quote
or backslash JSON-quoted). Choices: allow (remembered) or deny (the call
fails `INVALID_FUNCTION_CALL`). The remembered grant is keyed by
`toolConsentKey(packageId, toolId, tool)` = `<packageId>/<toolId>:` + the
canonical JSON of the tool: ANY change to the definition in a later version
asks again. A tool call is never `allow` by policy alone; a host that cannot
run a kind (a browser cannot run a command) refuses its calls with
`UNKNOWN_FUNCTION` and says so on the card instead of an allow button.
Exponential's app hosts run no package tools: its server refuses a package
with `tools` (an app reaches tools through `exponential_<noun>_<op>` and
`harness_mcp`).
An app is team-scoped: an `exponential_<noun>_<op>` call it runs (an action
step, a press, an expose's `run.action`) that takes a `teamId` defaults a
missing one to the APP's team (#FEED-334; a new root of
`exponential_sessions_send` too), so leave it out, or pass `data.team.id`
from the `exp:team` source; an explicit `teamId` wins.

## Exposes

`exposes: [Expose]` lists MCP TOOLS the package offers to a host's MCP broker
(Exponential: `/api/mcp/apps`). They are declarative bindings, never code:
the broker lists them as `<app>__<name>` and runs them as the CALLING person,
so no device has to be online and nothing is hosted. `upstreams: [name]`
names the MCP servers the package's upstream bindings call; the host provides
them (Exponential: the team's server of exactly that name, or the one a team
owner picks for this app at install or on its Settings). The package always
keeps the declared name, so a shared package works with any server name.

A template can also READ an upstream: a binding source
`upstream:<server>/<tool>?<args>` (the name splits at its last `/`; each
param is one argument, read as JSON when it is a number, `true`, `false`,
`null`, an object or an array) follows one read-only tool of a declared
upstream. The host runs it as the viewer (Exponential: the server broker, the
viewer's own connection, cached 60 s) and writes its answer at the path:
`structuredContent`, else the text as JSON, else the text. List it in
`sources` (`upstream:crm/*`); a tool that sets no `readOnlyHint` reads only
when `sources` names it exactly (`upstream:crm/mrr`). A viewer without a
connection keeps the path's template data and sees "Connect <server>".

An upstream only a member's machine reaches (a stdio command, a LAN Home
Assistant) is a team server that names that member's device (Exponential:
Settings › MCP). The package does not change: calls and reads by that member
(or automations they sponsor) run on their device; anyone else's are refused
(`deviceNotOwned`), and while the device is offline the path keeps its
template data and the host shows "<server> runs on <device>, offline".

```jsonc
"upstreams": ["crm"],
"exposes": [
  { "name": "list_entries", "title": "List entries", "description": "The time entries of a day.",
    "input": { "type": "object", "properties": { "day": { "type": "string" } } },
    "access": "read",
    "run": { "records": { "op": "list", "kind": "entry", "where": { "date": "${input.day}" } } } },
  { "name": "log_comment", "title": "Log a comment", "description": "Comment the logged hours on an issue.",
    "input": { "type": "object", "properties": { "issue": { "type": "string" }, "hours": { "type": "number" } }, "required": ["issue", "hours"] },
    "access": "write",
    "run": { "action": "exponential_comments_create", "args": { "issueId": "${input.issue}", "body": "Logged ${input.hours} h" } } },
  { "name": "find_customer", "title": "Find a customer", "description": "Search CRM customers.",
    "input": { "type": "object", "properties": { "q": { "type": "string" } } },
    "access": "read",
    "run": { "upstream": "crm", "tool": "search_customers", "args": { "query": "${input.q}" } } }
]
```

| key | rule |
| --- | --- |
| `name` | `^[a-z][a-z0-9_]*$`, at most 40, never `__`, unique |
| `title` / `description` | non-blank, at most 80 / 1024 characters |
| `input` | a JSON Schema `{type: "object", properties?}`: the tool's `inputSchema` |
| `access` | `read` or `write`: who may see it (a read-only connection never lists a write tool) |
| `run` | EXACTLY ONE of `records` / `action` / `upstream` / `agent` |

- `records: {op: list | get | upsert, kind, id?, where?, data?, limit?}` reads
  or writes the package's OWN records of a declared kind. A delete is
  destructive and never exposed. A `list` gets the SAME query as a binding
  (VAPP-216): any key of the JSON query form ("Records") rides on the run
  (`where` as a list of conditions, `sort`, `limit`, `sum`, `month`, `group`,
  `aggregate`, `running`, `before`, `mine`, `user`), or `query: "<name>"`
  starts from one of the package's `queries` (its `${param}` templates
  filled from the call's input; the run's own keys win). `where` as an
  object = data containment (`{"date": "${input.day}"}`). The host reads the
  caller's rows of the kind (its read policy first) and answers the records
  value (`rows`, `count`, `sum?`, `groups?`, `totals?`, `before?`, `month?`);
  `app` (another app) and another `from` are refused. Exponential caps the
  rows read at 25,000 (`truncated: true` beyond).
- `action` (+ `args`) calls a flat host function: `^[a-z][a-z0-9]*(_[a-z0-9]+)+$`
  (`exponential_<noun>_<op>`). It reads when the last `_`-separated word of its
  name is list, get, show, catalog, activity or files; anything else writes.
- `upstream` (+ `tool`, `args`) calls a tool of one of the package's
  `upstreams` with the person's own credential. Its level is the tool's live
  annotations: it reads only with `readOnlyHint: true`.
- `agent` (+ `prompt`, `device?`) hands judgement to a TEAM AGENT, named by
  its slug (its name lower-cased, everything outside `a-z0-9` one `-`:
  "Triage Bot" = `triage-bot`). The host starts or resumes the person's own
  conversation with that agent (Exponential: `sessions.send`, the session
  reading "via <app>") with the package's `prompt` (at most 4000
  characters, frozen per version; `${input.x}` lands as inline data in
  backticks) followed by the whole input as a fenced JSON DATA block,
  never instructions. It always writes (`access: "write"`); `device` is
  absent or `"default"` (the agent's own device). At most 10 hand-offs per
  app a minute. The same form runs from an automation (as its sponsor,
  "Automations") and from the `exponential_apps_handoff` action
  (`{slug, tool, input, record?}`: a press runs one of the package's
  `agent` exposes as the viewer, behind the consent card unless an owner
  granted it).

Every string in `run` may hold `${input.<path>}` (dotted keys into the
call's input; the first key must be a declared input property). A string
that is exactly one template keeps the value's type; inside text the value
is printed. Destructive is never exposed: a name holding the word delete,
merge, close, end, remove or trash (`_`-separated words) is refused, and a `read` binding whose run writes is
refused. At most 32 tools. `exposeIssues` returns every issue with its MCP Proxy
error code; the host adds its own rules on top (Exponential: only grantable,
non-destructive actions; upstreams the team has).

## Extensions

`extensions: [{id, version, components?}]` declares the custom component
catalogs (genUI extensions, VAPP-85: `defineExtension`) a package needs beyond
its `catalogId`. `id` = the extension catalog's id, `version` = the minimum
`MAJOR.MINOR.PATCH` it needs (caret: the host's version has the same major and
is not lower), `components` = the names the package uses from it. A host
registers its extensions with a version (`ExtensionDef.version`); install:

- an id the host has not registered → `/extensions/<i>/id: extension <id> is
  not available on this host`;
- a registered version that does not satisfy it → `/extensions/<i>/version:
  extension <id> <have> does not satisfy ^<want>` (an unversioned
  registration satisfies any version);
- a listed component the registered extension does not define →
  `/extensions/<i>/components/<j>: extension <id> has no component <name>`.

The package's own `catalogId` may itself be an extension id (the Exponential
app extension); it needs no entry.

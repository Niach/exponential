# The .express language: grammar, types, lowering to the IR

> Generated from docs/spec/apps.md Part I (A4) and packages/eengine/fixtures/express-grammar.json (genUI 0.22.0) by packages/exponential-ui/scripts/generate-skills.ts — do not edit.

## A4. The IR of an app (`express-package.json` `schema`, `express-grammar.json`)

`body` of an `app`:

| key | shape |
|---|---|
| `records` | `{Kind: {fields: {name: Field}, sync?, labels?, singleton?}}`; `Field = {type, default?, unique?: "all"\|"nonNull", max?, computed?, labels?}` |
| `fns` | `{name: {params: [{name, type}], result: Type, expr: CEL}}`; the call graph is a DAG |
| `invariants` | `[{name: "Kind.rule", kind, expr: CEL}]` or `[{name, kind, transition: {field, edges: [[from, to]]}}]` |
| `ports` | `{name: {kind, ops: [op], scope: {}, optional?, why?, clearance?, target?, imports?}}` |
| `actions` | `{name: {params, requires?, uses: [port], on?: [Trigger], expose?, steps: [Step], ensures?}}` |
| `screens` | format 6 A2UI 1.0 screens, unchanged; `Event("name")` runs action `name` with origin `gesture` |
| `tests` | `[{name, given, run, expect}]`, the same shape as `express-actions.json` cases |
| `events` | `[{name, payloadSchema?}]`: what the app emits on the team event log (§7.0; hosts and the server read it, the engine never does) |
| `on` | `[{event, args?, run?}]`: what the app listens to on the team event log (§7.0) |
| `widgets` | `[{name, title, query, value, icon?, color?, unit?, label?, screen?, params?, actions?, done?}]`: the home-screen widgets the app offers (§7.6; the server reads it, the engine never does) |

**Types** are strings in one small grammar: `Int`, `Dec`, `Money`, `Text`, `Bool`, `Date`, `DateTime`, `File`, `enum(a, b, …)`, `Ref<Kind>`, `List<T>`, `T?`, a record kind name (an embedded value), and in port signatures a port-kind shape name. `Money` is `Dec` with a display hint (typing treats them as one type).

**Expressions** stay CEL source strings in the IR (format 6 expressions keep their meaning except numbers, A5.2); **steps** are JSON objects with an `op`:

| op | fields | meaning |
|---|---|---|
| `let` | `name` + exactly one of `expr` · `query {kind, where?, orderBy?, limit}` · `singleton: Kind` · `if {cond, then: {steps, value}, else: {steps, value}}` | bind an immutable name (block scope, no shadowing) |
| `require` | `expr`, `else?` (CEL Text) | false = roll back with that message |
| `set` | `target` (a `Ref` variable), `field`, `expr` | write one field |
| `insert` | `kind`, `fields: {name: CEL}`, `by?: [field]`, `let?` | new record (id from `rand`); `by` = upsert on `@unique` fields |
| `update` | `target`, `fields` | write several fields |
| `delete` | `target` | remove the record |
| `port` | `port`, `call`, `args: {name: CEL}`, `let?` | a port op (A6.2 decides when it runs) |
| `call` | `action`, `port?` (an `app` port), `args` | run another action inside this transaction |
| `for` | `var`, `in` (CEL list), `where?`, `steps` | bounded iteration |
| `if` | `cond`, `then`, `else?` | branch |
| `declassify` | `name`, `expr`, `drop: [label]` | bind a copy with labels removed (gesture only, logged) |

**Computed fields** (`Field.computed`, a CEL expression over the kind's fields, `self` and `id`) are never stored: a host sends none, and the engine evaluates one on every read against the record's current fields in the transaction, so a value written earlier in the same action counts (#VAPP-324). They are read off a stored record: through a `Ref`, or bare / `self.f` in the kind's own scope (a query `where` or `orderBy`, an invariant, another computed field); a failing one fails the reading expression with its code. Cases: `express-actions.json` (`computed-*`).

Names starting with `_` are the compiler's temporaries (`for m in inbox.fetch(…)` lowers to a `port` step binding `_0`, then `for`). The `.express` grammar (EBNF) and source → IR pairs are `express-grammar.json`; the decompiler (#VAPP-314) is their inverse.


## The grammar (EBNF)

```ebnf
file        = { decl | screen } ;
decl        = app | record | fn | invariant | port | usesApp | action | test ;
app         = 'app' STRING '{' props '}' ;                              (* name, version, requires, description, icon *)
record      = 'record' KIND [ '@' 'sync' '(' ('local'|'mergeable'|'coordinated') ')' ] [ '@singleton' ] [ labels ] '{' field { ',' field } '}' ;
field       = IDENT ':' TYPE [ '@unique' [ '?' ] ] [ '@max' '(' INT ')' ] [ labels ] [ '=' ( LITERAL | 'computed' CEL ) ] ;
labels      = '@labels' '(' STRING { ',' STRING } ')' ;
fn          = 'fn' IDENT '(' [ param { ',' param } ] ')' ':' TYPE '=' CEL ;
param       = IDENT ':' TYPE [ '@max' '(' INT ')' ] ;
invariant   = 'invariant' KIND '.' IDENT ':' ( CEL | 'transition' '(' edge { ',' edge } ')' ) ;
edge        = IDENT '->' IDENT ;
port        = 'port' IDENT [ '?' ] ':' PORTKIND '(' [ portItem { ',' portItem } ] ')' [ 'why' STRING ] ;
portItem    = OPNAME | IDENT ':' LITERAL ;                              (* ops, then scope keys *)
usesApp     = 'uses-app' STRING [ '@' INT ] '(' IDENT { ',' IDENT } ')' ; (* records (KIND) and actions (IDENT) of the pinned package *)
action      = 'action' IDENT '(' [ param { ',' param } ] ')' { clause } block [ 'ensures' CEL ] ;
clause      = 'requires' CEL | 'uses' '[' IDENT { ',' IDENT } ']' | 'on' trigger | 'expose' [ STRING ] ;
trigger     = 'schedule' '(' STRING ')' | 'event' '(' STRING [ ',' 'debounce' ':' STRING ] ')' | 'record' '(' KIND ',' ('insert'|'update'|'delete') ')' | IDENT ;  (* IDENT = a webhook port *)
block       = '{' { step } '}' ;
step        = 'let' IDENT [ ':' TYPE ] '=' rhs
            | 'require' CEL [ 'else' CEL ]
            | 'set' IDENT '.' IDENT '=' CEL
            | [ 'let' IDENT '=' ] ( 'insert' KIND | 'upsert' KIND 'by' IDENT { ',' IDENT } ) '{' [ IDENT ':' CEL { ',' IDENT ':' CEL } ] '}'
            | 'update' IDENT 'with' '{' IDENT ':' CEL { ',' IDENT ':' CEL } '}'
            | 'delete' IDENT
            | portCall
            | 'call' [ IDENT '.' ] IDENT '(' [ arg { ',' arg } ] ')'
            | 'for' IDENT 'in' ( CEL | portCall ) [ 'where' CEL ] block
            | 'if' CEL block [ 'else' ( block | step ) ]
            | 'declassify' IDENT '=' CEL 'drop' '(' STRING { ',' STRING } ')' ;
rhs         = CEL | portCall | 'query' '(' KIND ',' [ 'where' ':' CEL ',' ] [ 'orderBy' ':' IDENT [ 'desc' ] ',' ] 'limit' ':' INT ')' | 'singleton' '(' KIND ')' | 'if' CEL '{' { step } CEL '}' 'else' '{' { step } CEL '}' ;
portCall    = IDENT '.' OPNAME '(' [ arg { ',' arg } ] ')' ;
arg         = CEL | IDENT ':' CEL ;
test        = 'test' STRING '{' { 'given' KIND '{' ... '}' | 'run' IDENT '(' ... ')' | 'port' IDENT '.' OPNAME '->' JSON | 'expect' CEL | 'expect' 'rollback' STRING } '}' ;
KIND        = /[A-Z][A-Za-z0-9_]*/ ;  IDENT = /[a-z][A-Za-z0-9_]*/ ;  OPNAME = IDENT { '.' IDENT } ;  PORTKIND = /[a-z][a-z0-9_.]*/ ;
```

## Types

```ebnf
type   = base [ '?' ] ;
base   = 'Int' | 'Dec' | 'Money' | 'Text' | 'Bool' | 'Date' | 'DateTime' | 'File'
       | 'enum' '(' IDENT { ',' IDENT } ')'
       | 'Ref' '<' KIND '>' | 'List' '<' type '>' | KIND ;
(* no spaces are significant; the IR writes `enum(a,b)` without spaces, `List<T>`, `T?`. `T??` and `List<T>?` inside `Ref` are refused (`typeSyntax`). *)
```

## Lowering rules (source → IR)

- `app "x" { name, version, requires }` -> envelope `id` = x, `name`, `packageVersion` = version, `requires`; `format`, `version: 7`, `kind: app`, `engine: 1` are set by the compiler.
- `T?` keeps its spelling; `@unique` -> `unique: all`, `@unique?` -> `unique: nonNull`; `@max(n)` -> `max: n`; `= LITERAL` -> `default` in the JSON form (express-values.json `jsonForms`; an enum default is its name as a string); `= computed CEL` -> `computed`.
- `invariant K.n: CEL` -> `{name: "K.n", kind: K, expr}`; `transition(a -> b, ...)` -> `{name, kind, transition: {field, edges}}` where `field` is the kind's ONLY enum field containing every named state (none or several = compile error `transitionField`).
- `port p: kind(op1, op2, key: v)` -> `ports.p = {kind, ops: [op1, op2], scope: {key: v}}`; `port p?:` sets `optional: true`; `why "..."` -> `why`.
- `uses-app "a" @1 (K1, act1)` -> `ports.a = {kind: "app", ops: [], target: {id: "a", major: 1, hash}, imports: {records: [K1], actions: [act1]}}` + an envelope `uses` entry; the hash comes from the installed or resolved dependency at compile time. Its actions are called `call a.act1(...)` -> `{op: call, port: "a", action: "act1"}`.
- Positional args of a port call or an action call are named by the callee's param order; named args keep their name.
- A port call in an expression position that is not a whole `let` right-hand side (e.g. `for m in inbox.fetch(...)`) is hoisted to a `port` step with `let: "_<n>"` (n counts from 0 per action, in source order) right before the step.
- `let x = if c { steps; v } else { steps; w }` -> `{op: let, name: x, if: {cond: c, then: {steps, value: v}, else: {steps, value: w}}}`; a port call as a branch's value is hoisted inside that branch.
- `let x = port.op(...)` -> `{op: port, port, call, args, let: x}`; a bare `port.op(...)` -> the same without `let`.
- `upsert K by f { ... }` -> `{op: insert, kind: K, by: [f], fields}`; `let c = insert ...` sets `let`.
- `set r.f = e` -> `{op: set, target: r, field: f, expr: e}`; `update r with {f: e}` -> `{op: update, target: r, fields: {f: e}}`.
- `if c { ... } else if d { ... }` -> nested `if` in `else`.
- Every CEL expression is copied verbatim (whitespace trimmed); the compiler does not rewrite CEL.
- `record K @sync(c) @singleton @labels("l")` -> `sync: c`, `singleton: true`, `labels: [l]`; a field's `@labels(...)` -> its `labels`. `uses` absent -> `uses: []`.
- `on schedule("cron")` -> `{schedule}`; `on event("e", debounce: "5m")` -> `{event, debounce}`; `on record(K, insert)` -> `{record: {kind: K, change: insert}}`; `on hook` -> `{webhook: hook}`; every `on` clause appends one trigger. `expose "d"` -> `expose: {description: d}`, a bare `expose` -> `expose: {}`.
- `test "n" { ... }` -> `{name: n, given?, run, expect}`: `given K {f: v}` appends the JSON object to `given.state.K` (values are JSON literals; a bare name is a string; a row without `id` gets the next 32-hex-digit id of the test, counting from 1 across its given rows); `run act(args) [at "<DateTime>"] [as gesture|trigger|agent] [rand "<64 hex>"]` -> `run: {action, args, now?, origin?, rand?}` (JSON values, positional args named by the action's params); `port p.op -> JSON` appends `{port, op, result}` to `run.inputs` (call order); `expect rollback "code"` -> `expect: {outcome: rolledBack, code}`, `expect refused "code"` -> `{outcome: refused, code}`, else `outcome: committed`; `expect effect port.op {json}` appends `{port, op, args}` (partial args) to `expect.effects`; each `expect CEL` appends to `expect.checks`.
- Positional args whose callee's params are unknown (an undeclared port, a host profile without that kind) = compile error `portArgs`; an `uses-app` the compiler cannot resolve to a hash = `unresolvedApp`.

## Source → IR cases

### manifest

```
app "notes" { name: "Notes", version: "1.0.0", requires: [seq] }
```

### records-shared-data

```
record Contact { name: Text, vatId: Text?, email: Text?, leitwegId: Text?, isPublic: Bool = false, datevAccount: Int?, country: Text = "DE" }
record Line { text: Text, qty: Dec, unit: Text = "C62", price: Money, vat: Dec }
record Invoice {
  number: Text? @unique?, issued: Date?, due: Date, buyer: Ref<Contact>, lines: List<Line> @max(500),
  status: enum(draft, issued, sent, paid) = draft, currency: Text = "EUR"
}
```

### fns

```
fn lineNet(l: Line): Money = round(l.qty * l.price, 2)
fn net(i: Invoice): Money = sum(i.lines.map(l, lineNet(l)))
```

### invariants

```
record Invoice { number: Text?, status: enum(draft, issued, sent, paid) = draft }
invariant Invoice.flow: transition(draft -> issued, issued -> sent, sent -> paid, issued -> paid)
invariant Invoice.numbered: status == draft || number != null
```

### ports

```
port seq: seq(next)
port outbox?: test.mail(send, account: "Versand") why "Sends invoices"
```

### action-issue

```
port seq: seq(next)
action issue(inv: Ref<Invoice>, today: Date)
  requires inv.status == draft
  uses [seq]
{
  let no = seq.next("invoice", prefix: fill("RE-{y}-", {y: year(today)}))
  set inv.number = no
  set inv.issued = today
  set inv.status = issued
  require size(inv.lines) > 0 else "Keine Positionen"
}
ensures inv.number != null
```

### for-over-port-hoists

```
port inbox: test.mail(fetch, move, account: "Posteingang")
action poll() on schedule("*/10 * * * *") uses [inbox] {
  for m in inbox.fetch(folder: "INBOX", limit: 50) where m.unseen {
    inbox.move(m.id, to: "Done")
  }
}
```

### let-if-upsert-query-singleton

```
action sync(today: Date) uses [] {
  let c = upsert Contact by email { name: "Ada", email: "ada@example.org" }
  let open = query(Invoice, where: status != paid, orderBy: due desc, limit: 100)
  let st = singleton(BackupState)
  let label = if size(open) > 0 { text(size(open)) } else { "none" }
  update st with { lastLabel: label }
  delete c
}
```

### uses-app-and-call

```
uses-app "rechnungen" @1 (Invoice, issue)
action onPaid(i: Ref<Invoice>, today: Date) uses [rechnungen] {
  call rechnungen.issue(i, today)
}
```

### tests

```
record Counter { n: Int }
action add(n: Int) uses [] {
  require n > 0 else "positive"
  insert Counter { n: n }
}
test "adds one" {
  given Counter { n: 1 }
  run add(2)
  expect n == 2
}
test "refuses zero" {
  run add(n: 0)
  expect rollback "require"
}
```

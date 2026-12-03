// #VAPP-317: App Express's engine on the web. Actions, the checker, CEL and
// the log hashes run in eengine-core compiled to wasm (crate
// `eengine-express-wasm`, built by scripts/build-eengine-express-wasm.sh);
// there is no TypeScript twin of format 7 actions. The shapes are those of
// `fixtures/express-*.json`; `src/express-replay.ts` replays every case.

/** A port op's answer: its result or the host's error text. */
export type PortAnswer = { result: unknown } | { error: string }

/** The host's ports for one run (`read` and `reserve` ops of `pkg`: the invoked app or an import it calls into), synchronous. */
export type ExpressPorts = (port: string, op: string, args: unknown, pkg: string) => PortAnswer

export type Diag = { code: string; path: string }
export type CheckVerdict = { ok: true; warnings?: Diag[]; disabled?: string[] } | { errors: Diag[] } | { refused: Diag[] }
export type Invocation = { action: string; args: Record<string, unknown>; origin: `gesture` | `trigger` | `agent` | `call`; now: string; rand: string; device: string; fuel?: number }
/** One outbox entry; `screenArgs` (with `screenForms: true`) = the args in
 *  the screens' JSON forms (express-host.json `screenCases`). */
export type OutboxEntry = { port: string; op: string; args: unknown; key: string; screenArgs?: unknown }
export type InputRecord = { port: string; op: string; hash: string }
export type RunOutcome =
  | {
      outcome: `committed`
      state: Record<string, Record<string, unknown>[]>
      preRoot: string
      postRoot: string
      argsHash: string
      outbox: OutboxEntry[]
      inputs: InputRecord[]
      blobs: { hash: string; size: number; bytes: string }[]
      declassify: { field: string; labels: string[] }[]
      imported: Record<string, { package: string; state: Record<string, Record<string, unknown>[]>; preRoot: string; postRoot: string; outbox: OutboxEntry[]; inputs?: InputRecord[] }>
    }
  | { outcome: `refused` | `rolledBack`; code: string; message?: string; path?: string; invariant?: string; field?: string; prepared?: InputRecord[] }

/** The engine, typed. Every call throws on a malformed request. */
export type ExpressEngine = {
  engine: number
  load(pkg: unknown, hostPortKinds: string[]): { ok: true; kind: string; id: string } | { refused: string; detail?: string }
  parseIr(body: unknown): { ok: true } | { refused: `ir`; detail: string }
  check(request: { body: unknown; portKinds?: unknown; uses?: unknown; installed?: unknown; grants?: unknown }): CheckVerdict
  run(request: { package: string; body: unknown; portKinds?: unknown; state: unknown; imports?: Record<string, { package: string; body: unknown; state: unknown }>; invocation: Invocation; screenForms?: boolean }, ports: ExpressPorts): RunOutcome
  eval(request: { records?: unknown; expr: string; env?: Record<string, { type: string; value: unknown }> }): { value: unknown; type: string } | { error: string }
  decimal(a: string, op: `+` | `-` | `*` | `/` | `round`, b: string): { value: string } | { error: string }
  cveHex(tagged: unknown): string
  root(records: unknown): { leaves: string[]; root: string }
  emptyRoot(): string
  entryHash(entry: unknown): string
}

/** The wasm-bindgen module's exports (`eengine_express_wasm.js`). */
export type ExpressWasm = {
  engine(): number
  load(pkg: string, kinds: string): string
  parseIr(body: string): string
  check(request: string): string
  run(request: string, ports: { call(pkg: string, port: string, op: string, argsJson: string): string }): string
  evalExpr(request: string): string
  decimal(a: string, op: string, b: string): string
  cveHex(tagged: string): string
  root(records: string): string
  emptyRoot(): string
  entryHash(entry: string): string
}

// An Int is an i64, a JSON number past 2^53 included (`express-values.json`
// `jsonForms`, the `$seq` range end). The engine's JSON crosses as text, read
// and written here without a Double in between: an integer past the safe
// range parses to a BigInt (the reviver's source text) and a BigInt writes
// back as its digits (`JSON.rawJSON`).
const rawJSON = (JSON as unknown as { rawJSON?: (text: string) => unknown }).rawJSON

/** `JSON.parse`, integers past 2^53 kept exact as BigInt. */
export const parseExact = (text: string): any =>
  JSON.parse(text, function (this: unknown, _key: string, value: unknown, context?: { source?: string }) {
    if (typeof value === `number` && !Number.isSafeInteger(value) && context?.source && /^-?\d+$/.test(context.source)) return BigInt(context.source)
    return value
  } as never)

/** `JSON.stringify` writing a BigInt as its digits. */
export const stringifyExact = (value: unknown): string =>
  JSON.stringify(value, (_key, v) => {
    if (typeof v !== `bigint`) return v
    if (!rawJSON) throw new Error(`an Int past 2^53 needs JSON.rawJSON`)
    return rawJSON(v.toString())
  })

const s = stringifyExact

/** Wrap an initialised wasm module (`initSync`/`init` already called). */
export const expressEngine = (w: ExpressWasm): ExpressEngine => ({
  engine: w.engine(),
  load: (pkg, kinds) => parseExact(w.load(s(pkg), s(kinds))),
  parseIr: (body) => parseExact(w.parseIr(s(body))),
  check: (request) => parseExact(w.check(s(request))),
  run: (request, ports) =>
    parseExact(w.run(s(request), { call: (pkg, port, op, argsJson) => s(ports(port, op, parseExact(argsJson), pkg)) })),
  eval: (request) => parseExact(w.evalExpr(s(request))),
  decimal: (a, op, b) => parseExact(w.decimal(a, op, b)),
  cveHex: (tagged) => w.cveHex(s(tagged)),
  root: (records) => parseExact(w.root(s(records))),
  emptyRoot: () => w.emptyRoot(),
  entryHash: (entry) => w.entryHash(s(entry)),
})

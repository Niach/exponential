/* tslint:disable */
/* eslint-disable */

/**
 * Check a body: `{ok, warnings?, disabled?}`, `{errors}` or `{refused}`.
 */
export function check(request_json: string): string;

/**
 * The canonical value encoding of a tagged value `{t, v}`, as hex.
 */
export function cveHex(tagged_json: string): string;

/**
 * One Decimal operation (`+ - * / round`): `{value}` or `{error}`.
 */
export function decimal(a: string, op: string, b: string): string;

/**
 * The empty state's root, as hex.
 */
export function emptyRoot(): string;

/**
 * The engine version App Express packages declare (`engine`).
 */
export function engine(): number;

/**
 * A transition-log entry's hash, as hex.
 */
export function entryHash(entry_json: string): string;

/**
 * Type and evaluate one CEL expression: `{value, type}` or `{error}`
 * (`evalExpr`: `eval` is not a JavaScript export name).
 */
export function evalExpr(request_json: string): string;

/**
 * Load an envelope against the host's port kind names (JSON list).
 */
export function load(package_json: string, host_port_kinds_json: string): string;

/**
 * Read a body as IR: `{ok}` or `{refused: "ir", detail}`.
 */
export function parseIr(body_json: string): string;

/**
 * The state root over `[{package, kind, id, value}]`: `{leaves, root}`.
 */
export function root(records_json: string): string;

/**
 * Run one action as a transaction with the host's ports.
 */
export function run(request_json: string, ports: any): string;

export type InitInput = RequestInfo | URL | Response | BufferSource | WebAssembly.Module;

export interface InitOutput {
    readonly memory: WebAssembly.Memory;
    readonly check: (a: number, b: number) => [number, number, number, number];
    readonly cveHex: (a: number, b: number) => [number, number, number, number];
    readonly decimal: (a: number, b: number, c: number, d: number, e: number, f: number) => [number, number, number, number];
    readonly emptyRoot: () => [number, number];
    readonly engine: () => number;
    readonly entryHash: (a: number, b: number) => [number, number, number, number];
    readonly evalExpr: (a: number, b: number) => [number, number, number, number];
    readonly load: (a: number, b: number, c: number, d: number) => [number, number, number, number];
    readonly parseIr: (a: number, b: number) => [number, number, number, number];
    readonly root: (a: number, b: number) => [number, number, number, number];
    readonly run: (a: number, b: number, c: any) => [number, number, number, number];
    readonly __wbindgen_malloc: (a: number, b: number) => number;
    readonly __wbindgen_realloc: (a: number, b: number, c: number, d: number) => number;
    readonly __wbindgen_free: (a: number, b: number, c: number) => void;
    readonly __wbindgen_externrefs: WebAssembly.Table;
    readonly __externref_table_dealloc: (a: number) => void;
    readonly __wbindgen_start: () => void;
}

export type SyncInitInput = BufferSource | WebAssembly.Module;

/**
 * Instantiates the given `module`, which can either be bytes or
 * a precompiled `WebAssembly.Module`.
 *
 * @param {{ module: SyncInitInput }} module - Passing `SyncInitInput` directly is deprecated.
 *
 * @returns {InitOutput}
 */
export function initSync(module: { module: SyncInitInput } | SyncInitInput): InitOutput;

/**
 * If `module_or_path` is {RequestInfo} or {URL}, makes a request and
 * for everything else, calls `WebAssembly.instantiate` directly.
 *
 * @param {{ module_or_path: InitInput | Promise<InitInput> }} module_or_path - Passing `InitInput` directly is deprecated.
 *
 * @returns {Promise<InitOutput>}
 */
export default function __wbg_init (module_or_path?: { module_or_path: InitInput | Promise<InitInput> } | InitInput | Promise<InitInput>): Promise<InitOutput>;

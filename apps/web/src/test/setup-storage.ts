// EXP-2703: Node >= 25 ships its own global `localStorage`/`sessionStorage`,
// undefined without `--localstorage-file`, and it shadows jsdom's, so every
// storage test failed locally while CI (Node 24) stayed green. Install
// jsdom's Storage outright (reading Node's getter first only warns).
const dom = (globalThis as { jsdom?: { window: Window } }).jsdom

if (dom) {
  for (const key of [`localStorage`, `sessionStorage`] as const) {
    Object.defineProperty(globalThis, key, {
      configurable: true,
      enumerable: true,
      writable: true,
      value: dom.window[key],
    })
  }
}

// jsdom lacks the layout APIs Kobalte reads; stub them for the DOM suites.
class RO {
  observe() {}
  unobserve() {}
  disconnect() {}
}
if (typeof globalThis.ResizeObserver === `undefined`) (globalThis as unknown as { ResizeObserver: unknown }).ResizeObserver = RO
if (typeof Element !== `undefined`) {
  if (!Element.prototype.scrollTo) Element.prototype.scrollTo = () => {}
  if (!Element.prototype.scrollIntoView) Element.prototype.scrollIntoView = () => {}
  if (!Element.prototype.scrollBy) Element.prototype.scrollBy = () => {}
  if (!(Element.prototype as { hasPointerCapture?: unknown }).hasPointerCapture) (Element.prototype as unknown as { hasPointerCapture: () => boolean }).hasPointerCapture = () => false
  if (!(Element.prototype as { setPointerCapture?: unknown }).setPointerCapture) (Element.prototype as unknown as { setPointerCapture: () => void }).setPointerCapture = () => {}
  if (!(Element.prototype as { releasePointerCapture?: unknown }).releasePointerCapture) (Element.prototype as unknown as { releasePointerCapture: () => void }).releasePointerCapture = () => {}
}

// #EXP-2167: no test loads a module. Module loading is collection's work
// (static imports, top-level await): one evaluated inside a test spends that
// test's 5 s budget on a cold transform. The React renderer loaded lazily in
// each parity file's first test cost 3–4 s on an idle machine; under load
// the test timed out, its abandoned render overlapped the next tests'
// `act()` and every later React side of the file rendered nothing (68–819
// failures a loaded run). Vitest's own registry of evaluated modules says
// whether a test grew it.
type ModuleRegistry = { idToModuleMap: Map<string, unknown> }
const evaluatedModules = (): ModuleRegistry => {
  const registry = (globalThis as { __vitest_worker__?: { evaluatedModules?: ModuleRegistry } }).__vitest_worker__?.evaluatedModules
  if (!registry?.idToModuleMap) throw new Error(`#EXP-2167: vitest's evaluated-module registry moved (__vitest_worker__.evaluatedModules.idToModuleMap); update src/test-setup.ts`)
  return registry
}
let modulesBefore = new Set<string>()
beforeEach(() => {
  modulesBefore = new Set(evaluatedModules().idToModuleMap.keys())
})
afterEach(() => {
  const loaded = [...evaluatedModules().idToModuleMap.keys()].filter((id) => !modulesBefore.has(id))
  if (loaded.length) throw new Error(`#EXP-2167: this test loaded ${loaded.length} module(s) (${loaded.slice(0, 3).join(`, `)}${loaded.length > 3 ? `, …` : ``}); load them at collection: a static import or a top-level \`await import(…)\``)
})

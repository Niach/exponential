import { afterAll } from "vitest"

// EXP-3055: closing a dialog or menu leaves a `setTimeout(0)` behind
// (@radix-ui/react-focus-scope sends its unmount event from one). When the
// test file ends first, vitest takes jsdom down and the timer then throws
// "parameter 1 is not of type 'Event'", which fails a run whose tests all
// passed. So let the timers already due fire while the page is still there:
// Node runs timers of one duration in the order they were set, so ours comes
// after them (1 ms, not a guessed wait). `afterAll` hooks run in reverse, so
// this one, from the setup, runs after the file's own. The real `setTimeout`
// is kept from here, as a file may end with fake timers on.
if ((globalThis as { jsdom?: unknown }).jsdom) {
  const setTimeout = globalThis.setTimeout
  afterAll(() => new Promise<void>((resolve) => void setTimeout(resolve, 0)))
}

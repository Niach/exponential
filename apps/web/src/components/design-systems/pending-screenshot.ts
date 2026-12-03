// #EXP-2329 (design-system-pages.json IMPORTS `screenshot`): the picture a
// screenshot import hands to the new system's editor, which sends it to its
// chat with `imports.screenshotPrompt` once (in memory: a reload drops it).
const pending = new Map<string, File>()

export function setPendingScreenshot(designSystemId: string, file: File) {
  pending.set(designSystemId, file)
}

/** The picture waiting for this system's editor (taken once). */
export function takePendingScreenshot(designSystemId: string): File | null {
  const file = pending.get(designSystemId) ?? null
  pending.delete(designSystemId)
  return file
}

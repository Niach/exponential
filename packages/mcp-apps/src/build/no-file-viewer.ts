// The views show no files of encrypted chats (no attachment source is set), so
// the viewer `@exp/ui`'s attachment-thumb loads for them stays out. One inline
// script has no chunk to load it from (vite.config.ts `leanFileViewer`).
export function ImagePreviewDialog(): null {
  return null
}

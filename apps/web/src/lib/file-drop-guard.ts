// #EXP-2253: a file dropped OUTSIDE every drop target (a composer card, the
// description editor, a FileUpload) must not make the browser open the file
// in place of the app, losing the page and any draft. Window listeners run
// LAST in the bubble, so a target that took the drag has already cancelled
// it; whatever is left gets the "no drop" cursor and a drop that does nothing.
// Rich editors (contenteditable: ProseMirror) keep their own handling.

const carriesFiles = (event: DragEvent) =>
  Array.from(event.dataTransfer?.types ?? []).includes(`Files`)

const editable = (target: EventTarget | null) =>
  target instanceof HTMLElement && target.isContentEditable

/** Install the guard on `win`; returns the uninstaller. */
export function installFileDropGuard(win: Window = window): () => void {
  const onDragOver = (event: DragEvent) => {
    if (event.defaultPrevented || !carriesFiles(event) || editable(event.target)) return
    event.preventDefault()
    if (event.dataTransfer) event.dataTransfer.dropEffect = `none`
  }
  const onDrop = (event: DragEvent) => {
    if (event.defaultPrevented || !carriesFiles(event) || editable(event.target)) return
    event.preventDefault()
  }
  win.addEventListener(`dragover`, onDragOver)
  win.addEventListener(`drop`, onDrop)
  return () => {
    win.removeEventListener(`dragover`, onDragOver)
    win.removeEventListener(`drop`, onDrop)
  }
}

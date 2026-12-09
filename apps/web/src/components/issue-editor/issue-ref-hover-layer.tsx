import { useEffect, useRef, useState } from "react"
import type { Editor } from "@tiptap/react"
import { useIssueRefs } from "@/components/issue-ref-provider"
import {
  IssuePreviewAnchoredPopover,
  type PreviewAnchor,
} from "@/components/issue-preview-card"

// EXP-760 — the hover preview for `#IDENT` pills that are NOT React elements
// of ours, so there is nothing to wrap in a HoverCard:
//
//   * INSIDE a markdown editor they are ProseMirror inline DECORATIONS
//     (lib/issue-ref-extension.ts): the document text stays the plain token;
//   * in READ-ONLY Markdown (#VAPP-258: genUI's, read-markdown.tsx) they are
//     the renderer's own chip links (#EXP-2246).
//
// This layer does the wrapping at the DOM level instead — one delegated
// listener pair on the root, an anchor rect measured from whichever pill the
// pointer is over, and the shared preview card floating off it.
//
// Mounted ONCE per editor (markdown-editor.tsx) and once per read-only
// Markdown (read-markdown.tsx), desktop only, so it covers every surface at a
// stroke: descriptions, comment bodies, the plan card and the chat's bubbles.

/** Matches the HoverCard defaults so both hosts feel the same. */
const OPEN_DELAY_MS = 400
const CLOSE_DELAY_MS = 100

/** Which elements under a root are issue pills, and the identifier of one. */
interface PillSource {
  selector: string
  identifierOf: (pill: Element) => string | null
}

/** An editor's decoration spans. */
const EDITOR_PILLS: PillSource = {
  selector: `[data-issue-ref]`,
  identifierOf: (pill) => pill.getAttribute(`data-issue-ref`),
}

/** The identifier an issue chip link of read-only Markdown opens: the host
 *  writes `/t/<its team>/issues/<IDENT>` (read-markdown.tsx `proseSegments`;
 *  `~/issues/<IDENT>` when the team is unknown, against the link base). Exported for the test. */
export function identifierOfIssueHref(href: string | null): string | null {
  const match = href ? /\/issues\/([^/?#]+)/.exec(href) : null
  if (!match) return null
  try {
    return decodeURIComponent(match[1]!)
  } catch {
    return match[1]!
  }
}

/** Read-only Markdown's issue chips (genUI's `data-chip` = the chip kind). */
const READ_PILLS: PillSource = {
  selector: `a[data-chip="issue"]`,
  identifierOf: (pill) => identifierOfIssueHref(pill.getAttribute(`href`)),
}

/** The layer of one markdown EDITOR. */
export function IssueRefHoverLayer({ editor }: { editor: Editor | null }) {
  return <IssueRefHover editor={editor} root={null} pills={EDITOR_PILLS} />
}

/** #EXP-2246: the layer of one READ-ONLY Markdown, over its root element. */
export function ReadIssueRefHoverLayer({ root }: { root: HTMLElement | null }) {
  return <IssueRefHover editor={null} root={root} pills={READ_PILLS} />
}

function IssueRefHover({
  editor,
  root: givenRoot,
  pills,
}: {
  editor: Editor | null
  root: HTMLElement | null
  pills: PillSource
}) {
  const issueRefs = useIssueRefs()
  // Read through a ref: the resolver rotates with every synced issue, and
  // that must neither re-bind the listeners nor drop an open card.
  const resolveRef = useRef(issueRefs?.resolve)
  resolveRef.current = issueRefs?.resolve
  const resolves = Boolean(issueRefs?.resolve)
  const [issueId, setIssueId] = useState<string | null>(null)
  // The identifier the open card belongs to — a transaction re-creates the
  // decoration spans, so re-anchoring reads this rather than a stale node.
  const identifierRef = useRef<string | null>(null)
  const anchorRef = useRef<PreviewAnchor>({
    getBoundingClientRect: () => new DOMRect(),
  })
  const closeRef = useRef<() => void>(() => {})

  useEffect(() => {
    const root: HTMLElement | null = editor ? editor.view.dom : givenRoot
    if (!root || !resolves) return
    let openTimer: ReturnType<typeof setTimeout> | null = null
    let closeTimer: ReturnType<typeof setTimeout> | null = null

    const clearTimers = () => {
      if (openTimer) clearTimeout(openTimer)
      if (closeTimer) clearTimeout(closeTimer)
      openTimer = null
      closeTimer = null
    }

    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === `Escape`) close()
    }

    // The window listeners live only while a card is waiting or up: a chat
    // mounts one layer per message, and a scroll must not walk them all.
    let listening = false
    const listen = () => {
      if (listening) return
      listening = true
      window.addEventListener(`scroll`, close, true)
      window.addEventListener(`resize`, close)
      window.addEventListener(`keydown`, handleKeyDown)
    }
    const unlisten = () => {
      if (!listening) return
      listening = false
      window.removeEventListener(`scroll`, close, true)
      window.removeEventListener(`resize`, close)
      window.removeEventListener(`keydown`, handleKeyDown)
    }

    function close() {
      clearTimers()
      unlisten()
      identifierRef.current = null
      setIssueId(null)
    }
    closeRef.current = close

    const pillOf = (target: EventTarget | null): Element | null => {
      const pill = target instanceof Element ? target.closest(pills.selector) : null
      return pill && root.contains(pill) ? pill : null
    }

    /** Point the anchor at the pill that carries `identifier` (`preferred`
     *  while it is still in the document), or report there is none. */
    const anchorTo = (identifier: string, preferred?: Element | null): boolean => {
      const node =
        preferred && preferred.isConnected
          ? preferred
          : Array.from(root.querySelectorAll(pills.selector)).find(
              (pill) => pills.identifierOf(pill) === identifier
            )
      if (!node) return false
      let last = node.getBoundingClientRect()
      anchorRef.current = {
        // A re-render may swap the node out from under an open card: keep
        // its last rect rather than jumping to the page's corner.
        getBoundingClientRect: () => {
          if (node.isConnected) last = node.getBoundingClientRect()
          return last
        },
      }
      return true
    }

    const handleOver = (event: PointerEvent) => {
      // Mouse only: on a touch device the pill is a link, and a preview under
      // the finger would just eat the tap.
      if (event.pointerType !== `mouse`) return
      const pill = pillOf(event.target)
      const identifier = pill ? pills.identifierOf(pill) : null
      if (!pill || !identifier) return
      if (identifier === identifierRef.current) {
        // Back onto the pill the card already belongs to — cancel the pending
        // close instead of reopening.
        if (closeTimer) clearTimeout(closeTimer)
        closeTimer = null
        return
      }
      const resolved = resolveRef.current?.(identifier)
      if (!resolved) return
      clearTimers()
      listen()
      openTimer = setTimeout(() => {
        if (!anchorTo(identifier, pill)) return close()
        identifierRef.current = identifier
        setIssueId(resolved.id)
      }, OPEN_DELAY_MS)
    }

    const handleOut = (event: PointerEvent) => {
      if (event.pointerType !== `mouse`) return
      const from = pillOf(event.target)
      if (!from) return
      // Still inside the same pill (crossing a child node) — not a leave.
      const to = pillOf(event.relatedTarget)
      if (to === from) return
      if (openTimer) clearTimeout(openTimer)
      openTimer = null
      if (closeTimer) clearTimeout(closeTimer)
      closeTimer = setTimeout(close, CLOSE_DELAY_MS)
    }

    // The anchor is a live rect, but the DECORATION SPAN is not: a transaction
    // rebuilds it, and the old node then reports a stale (or zero) rect
    // forever. Re-resolve after every update, and close when the token the
    // card belongs to is gone from the document.
    const handleUpdate = () => {
      const identifier = identifierRef.current
      if (!identifier) return
      if (!anchorTo(identifier)) close()
    }

    root.addEventListener(`pointerover`, handleOver)
    root.addEventListener(`pointerout`, handleOut)
    editor?.on(`update`, handleUpdate)
    editor?.on(`destroy`, close)

    return () => {
      close()
      root.removeEventListener(`pointerover`, handleOver)
      root.removeEventListener(`pointerout`, handleOut)
      editor?.off(`update`, handleUpdate)
      editor?.off(`destroy`, close)
    }
  }, [editor, givenRoot, pills, resolves])

  if (!issueId) return null
  return (
    <IssuePreviewAnchoredPopover
      issueId={issueId}
      anchorRef={anchorRef}
      onClose={() => closeRef.current()}
    />
  )
}

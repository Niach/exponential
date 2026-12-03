import { createContext, useContext, useEffect, useMemo, useState, type ReactNode } from "react"
import { PLAN_CARD_GEOMETRY, PLAN_CARD_TEST_IDS, genuiLabel, surfaceReadable, type GenuiPagePin, type GenuiPageSurface } from "@exp/domain-contract/plan-card"
import { EXPRESS_COPY } from "@exp/domain-contract/chat-express"
import { stampTheme } from "@exp/domain-contract/design-system-pages"
import type { DesignSystemDocument } from "@exp/domain-contract/design-systems"
import { useColorMode } from "./color-mode"
import { DesignSystemSurface } from "./design-system-surface"
import { Skeleton } from "./skeleton"
import { TranscriptMarker } from "./surface-card"

// #EXP-2331 (decision-card.json GENUI STEP, plan-card.json GENUI PAGES): a
// genui page's DRAFT in the card: the plan-card surface frame under its
// `genuiLabel` caption, painting the page's surface read-only with the
// stamped theme of the version the page was pinned to (fetched on demand,
// cached per version: a version is immutable), a skeleton while it loads,
// the default theme on a null pin or a failed fetch.

/** The host's document read (web: tRPC `designSystems.get`). */
export interface DesignSystemDocumentHost {
  load: (id: string, version: number) => Promise<DesignSystemDocument>
}

const DocumentHostContext = createContext<DesignSystemDocumentHost | null>(null)

export function DesignSystemDocumentProvider({ value, children }: { value: DesignSystemDocumentHost; children: ReactNode }) {
  return <DocumentHostContext.Provider value={value}>{children}</DocumentHostContext.Provider>
}

const documents = new Map<string, Promise<DesignSystemDocument | null>>()

type PinnedTheme = { loading: true } | { loading: false; theme: Record<string, unknown> | null; density: string | null }

/** The pin's stamped theme (null = the default theme). */
export function usePinnedTheme(pin: GenuiPagePin | null): PinnedTheme {
  const host = useContext(DocumentHostContext)
  const key = pin && host ? `${pin.id}:${pin.version}` : null
  const [loaded, setLoaded] = useState<{ key: string; document: DesignSystemDocument | null } | null>(null)
  useEffect(() => {
    if (!key || !pin || !host) return
    let live = true
    let request = documents.get(key)
    if (!request) {
      request = host.load(pin.id, pin.version).catch(() => {
        documents.delete(key)
        return null
      })
      documents.set(key, request)
    }
    void request.then((document) => live && setLoaded({ key, document }))
    return () => {
      live = false
    }
  }, [key, pin, host])
  return useMemo((): PinnedTheme => {
    if (!key || !pin) return { loading: false, theme: null, density: null }
    if (!loaded || loaded.key !== key) return { loading: true }
    if (!loaded.document) return { loading: false, theme: null, density: null }
    return {
      loading: false,
      theme: stampTheme(loaded.document, pin.id, pin.name ?? ``, pin.version),
      density: loaded.document.density ?? null,
    }
  }, [key, pin, loaded])
}

export function GenuiPageDraft({ surface, pin, testKey }: { surface: GenuiPageSurface; pin: GenuiPagePin | null; testKey: string }) {
  const mode = useColorMode()
  const pinned = usePinnedTheme(pin)
  const readable = surfaceReadable({ version: surface.version ?? undefined, root: surface.root })
  return (
    <div data-testid={PLAN_CARD_TEST_IDS.genui} className="flex flex-col" style={{ gap: PLAN_CARD_GEOMETRY.surfaceLabelGap }}>
      <div className="text-[0.6875rem] font-medium text-muted-foreground">{genuiLabel(pin)}</div>
      {!readable ? (
        <TranscriptMarker label={EXPRESS_COPY.blockFailed} />
      ) : (
        <div
          className="overflow-hidden border border-glass-stroke-card bg-background/40"
          style={{ borderRadius: PLAN_CARD_GEOMETRY.surfaceRadius, padding: PLAN_CARD_GEOMETRY.surfacePadding }}
        >
          {pinned.loading ? (
            <Skeleton className="h-24 w-full" />
          ) : (
            <DesignSystemSurface
              surface={{ root: surface.root, data: surface.data }}
              theme={pinned.theme}
              mode={mode}
              density={pinned.density}
              surfaceKey={`genui-${testKey}`}
            />
          )}
        </div>
      )}
    </div>
  )
}

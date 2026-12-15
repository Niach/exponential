import { failedAction, SKIP_ERROR_TOAST } from "@/lib/action-error"
import { designSystemCollection } from "@/lib/collections"
import { trpc } from "@/lib/trpc-client"

// #EXP-2329 (fixtures/design-system-pages.json `newMenu` NEW): a new system
// with NO name (the server names it), once its row synced. #EXP-2773: THE
// list's New and the sidebar's New › Design system alike. Null = failed (the
// failed-action toast is shown).
export async function createDesignSystem(teamId: string): Promise<string | null> {
  try {
    const { designSystem, txId } = await trpc.designSystems.create.mutate({ teamId }, SKIP_ERROR_TOAST)
    await designSystemCollection.utils.awaitTxId(txId, 3000).catch(() => undefined)
    return designSystem.id
  } catch (error) {
    failedAction(`create`, `the design system`, error)
    return null
  }
}

/** THE EDITOR's path (`/t/$teamSlug/design-system-editor/$designSystemId`). */
export const designSystemEditorPath = (teamSlug: string, designSystemId: string) =>
  `/t/${encodeURIComponent(teamSlug)}/design-system-editor/${encodeURIComponent(designSystemId)}`

/** THE SPECIMEN PAGE's path. */
export const designSystemPagePath = (teamSlug: string, designSystemId: string) =>
  `/t/${encodeURIComponent(teamSlug)}/settings/design-systems/${encodeURIComponent(designSystemId)}`

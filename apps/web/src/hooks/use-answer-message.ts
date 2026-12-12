import { useCallback, useState } from "react"
import { answerSessionCard } from "@/lib/enet/send-sealed"
import { failedAction, SKIP_ERROR_TOAST } from "@/lib/action-error"
import { messageCollection, sessionCollection } from "@/lib/collections"
import { uploadTeamSessionImageFile } from "@/lib/storage/issue-image-upload"
import { trpc } from "@/lib/trpc-client"
import type { AnswerAnnotation } from "@exp/db-schema/domain"

/** #EXP-2740: an annotation's `attachmentId` before its PNG uploaded. */
export const ANNOTATION_FILE_PREFIX = `file:`

// The card answer paths every conversation shares (the chat screen, its
// Dock, an app editor's chat): `sessions.answer`, `sessions.unqueue`, and a
// conversation root's rows (`buildSessionChat`) for a host that draws
// them without the whole chat model.

/** A card's answer (`sessions.answer`): a question's text + its picked
 *  labels, or a plan's decision + note + EXP-1280 answers by question id;
 *  both carry the inline surface's data model. */
export type CardAnswer = {
  /** #EXP-1561 (waiting-cards.json): dismissed instead of answered (alone). */
  dismissed?: true
  answer?: string
  /** A plan: question id → labels; a question: its labels. */
  answers?: Record<string, string[]> | string[]
  decision?: `approved` | `rejected`
  /** A plan approval that starts in a fresh context. */
  fresh?: boolean
  feedback?: string
  surfaceData?: Record<string, unknown>
  /** #EXP-2324: the answer's uploaded pictures and files, strip order. */
  attachmentIds?: string[]
  /** #EXP-2324: the answer's strip, uploaded here (the composer's path)
   *  before the answer goes; its ids join `attachmentIds`. */
  files?: readonly File[]
  /** #EXP-2740 (annotation.json): the annotated pictures among `files`,
   *  each `attachmentId` = the index of its file (`file:<i>`) until the
   *  upload swaps in the id. */
  annotations?: AnswerAnnotation[]
}

/** #EXP-2324: uploads an answer's `files` into the card's team (the
 *  composer's upload) and swaps them for `attachmentIds`. */
async function withUploadedFiles(messageId: string, input: CardAnswer): Promise<CardAnswer> {
  const { files, ...rest } = input
  if (!files || files.length === 0) return rest
  const message = messageCollection.get(messageId) as { sessionId?: string } | undefined
  const teamId = message?.sessionId ? (sessionCollection.get(message.sessionId) as { teamId?: string } | undefined)?.teamId : undefined
  if (!teamId) throw new Error(`This card's chat is not synced yet`)
  const ids: string[] = [...(rest.attachmentIds ?? [])]
  const uploaded: string[] = []
  for (const file of files) {
    const id = (await uploadTeamSessionImageFile(teamId, file)).id
    ids.push(id)
    uploaded.push(id)
  }
  // #EXP-2740: an annotation names its PNG by strip index until uploaded.
  const annotations = rest.annotations?.map((annotation) => {
    const index = annotation.attachmentId.startsWith(ANNOTATION_FILE_PREFIX)
      ? Number(annotation.attachmentId.slice(ANNOTATION_FILE_PREFIX.length))
      : -1
    return index >= 0 && uploaded[index] ? { ...annotation, attachmentId: uploaded[index] } : annotation
  })
  return { ...rest, attachmentIds: ids, ...(annotations ? { annotations } : {}) }
}

/** Answer a question / decide a plan IN its card (`sessions.answer`); a
 *  failure toasts `Couldn't answer the question` (a plan: `the plan`).
 *  `pending` = the cards whose answer is in flight. */
export function useAnswerMessage(): {
  /** Resolves true once answered, false after a failure (toasted). */
  answer: (messageId: string, input: CardAnswer) => Promise<boolean>
  pending: ReadonlySet<string>
} {
  const [pending, setPending] = useState<ReadonlySet<string>>(() => new Set())
  const answer = useCallback(
    async (messageId: string, input: CardAnswer) => {
      setPending((current) => new Set([...current, messageId]))
      try {
        const result = await answerSessionCard(messageId, await withUploadedFiles(messageId, input), SKIP_ERROR_TOAST)
        await messageCollection.utils.awaitTxId(result.txid).catch(() => undefined)
        return true
      } catch (error) {
        failedAction(`answer`, input.decision ? `the plan` : `the question`, error)
        return false
      } finally {
        setPending((current) => {
          const next = new Set(current)
          next.delete(messageId)
          return next
        })
      }
    },
    []
  )
  return { answer, pending }
}

/** EXP-1317: revoke a person's own queued message (`sessions.unqueue`); a
 *  failure toasts `Couldn't remove the message`. */
export function useUnqueueMessage(): (messageId: string) => Promise<void> {
  return useCallback(async (messageId: string) => {
    await unqueueMessage(messageId)
  }, [])
}

/** `useUnqueueMessage` outside a component (#FEED-237: an outbox bubble's
 *  Cancel sending); true once removed. */
export async function unqueueMessage(messageId: string): Promise<boolean> {
  try {
    const result = await trpc.sessions.unqueue.mutate({ messageId }, SKIP_ERROR_TOAST)
    await messageCollection.utils.awaitTxId(result.txid).catch(() => undefined)
    return true
  } catch (error) {
    failedAction(`remove`, `the message`, error)
    return false
  }
}


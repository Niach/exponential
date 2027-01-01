// #EXP-2969: sealed-files.ts in the app: the source every attachment element
// asks (@exp/ui), and how a file known only by its id is found: the message
// that carries it names it once it opens. Imported by use-key-holder.ts.

import { setAttachmentSource } from "@exp/ui"
import { failedAction } from "@/lib/action-error"
import { trpc } from "@/lib/trpc-client"
import { currentKeySource, subscribeKeyChange } from "./current-key-holder"
import { retryLookups, sealedAttachmentSource, setSealedFileFinder } from "./sealed-files"
import { openMessageWith } from "./sealed-open"

setAttachmentSource(sealedAttachmentSource((error) => failedAction(`open`, `file`, error)))

subscribeKeyChange(retryLookups)

setSealedFileFinder(async (id) => {
  const message = await trpc.attachments.sealedMessage.query({ id }, { context: { skipErrorToast: true } })
  openMessageWith({ ...message, card: message.card as Record<string, unknown> | null }, message.rootId, currentKeySource())
})

export { nameSealedAccount } from "./sealed-files"

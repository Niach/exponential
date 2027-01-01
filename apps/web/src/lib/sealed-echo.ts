// #EXP-2969: a message with files and the live transcript's echo of it. The
// synced row holds the text alone, its files beside it; the echo names the
// files in its text. The rules that drop a row its echo draws compare texts,
// so a row with files is compared by the echo that names one of them.

import { FILES_REFUSED } from "@exp/domain-contract/sealed-file-lite"
import { messageRowBody, showsFiles, type TreeMessage } from "@exp/domain-contract/session-tree"
import { feedInput } from "@exp/domain-contract/transcript-grouping"

type FeedItem = { kind: string; text?: string }

/** The body those rules read for `message` (never empty when it shows files). */
export function echoBody(message: Pick<TreeMessage, `body` | `files` | `filesRefused`>, feed: readonly FeedItem[]): string {
  if (!showsFiles(message)) return message.body
  const ids = message.files?.map((file) => file.id) ?? []
  for (const item of feed) {
    if (item.kind !== `user_message` || !item.text || !ids.some((id) => item.text!.includes(`/api/attachments/${id}`))) continue
    const input = feedInput(item.text)
    return input?.kind === `member` ? input.body : item.text
  }
  return messageRowBody(message.body, ids) || FILES_REFUSED
}

/** `message` with that body. */
export function withEchoBody<M extends Pick<TreeMessage, `body` | `files` | `filesRefused`>>(message: M, feed: readonly FeedItem[]): M {
  return showsFiles(message) ? { ...message, body: echoBody(message, feed) } : message
}

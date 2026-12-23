// #EXP-1641: answering from the notification. Pure and locked by
// `fixtures/notification-actions.json`, replayed by iOS ExpPush
// `NotificationActions.swift` and Android `data/push/NotificationActions.kt`.
// The fixture's `$comment` holds the rules; this is the reference.

import fixture from "../fixtures-runtime/notification-actions.json" with { type: "json" }

export const NOTIFICATION_ACTIONS = fixture

export interface NotificationAction {
  /** `approve` | `request-changes` | `answer` | `reply` | `open` | `option:<i>` | `app:<i>` */
  id: string
  kind: `button` | `text`
  title: string
  /** #VAPP-357: an app action's own text-field hint. */
  placeholder?: string
}

const FLAGS = /\s\(((?:several allowed|free text allowed)(?:, (?:several allowed|free text allowed))*)\)$/
const OPTIONS_LEAD = `Options: `
const PLAN_QUESTIONS = `\n\nQuestions:\n- `

/** A question's options and free-text flag, read from its bus ask text
 *  (apps/web lib/sessions/bus.ts `askText`). */
export function askTextOptions(askText: string): { options: string[]; custom: boolean } {
  const line = askText
    .split(`\n`)
    .slice(1)
    .find((row) => row.startsWith(OPTIONS_LEAD))
  if (!line) return { options: [], custom: true }
  let rest = line.slice(OPTIONS_LEAD.length)
  const flags = FLAGS.exec(rest)
  if (flags) rest = rest.slice(0, flags.index)
  const options = rest.split(` | `).filter((option) => option.length > 0)
  return { options, custom: flags ? flags[1]!.includes(`free text allowed`) : false }
}

const button = (id: string, title: string): NotificationAction => ({ id, kind: `button`, title })
const text = (id: string, title: string): NotificationAction => ({ id, kind: `text`, title })

function parseOptions(raw: unknown): string[] {
  if (typeof raw !== `string`) return []
  try {
    const parsed: unknown = JSON.parse(raw)
    return Array.isArray(parsed) ? parsed.filter((option): option is string => typeof option === `string`) : []
  } catch {
    return []
  }
}

/** #VAPP-357: the push keys of an app's actions: what the phone draws, never
 *  what runs (the row holds the action and its args, server-side). */
export function appActionsPushData(
  actions: readonly { title: string; input?: { placeholder?: string } }[]
): Record<string, string> {
  if (!actions.length) return {}
  return {
    [fixture.dataKeys.appActions]: JSON.stringify(
      actions.map((a) => ({
        title: a.title,
        ...(a.input ? { text: true } : {}),
        ...(a.input?.placeholder ? { placeholder: a.input.placeholder } : {}),
      }))
    ),
  }
}

function parseAppActions(raw: unknown): NotificationAction[] {
  if (typeof raw !== `string`) return []
  try {
    const parsed: unknown = JSON.parse(raw)
    if (!Array.isArray(parsed)) return []
    return parsed.slice(0, fixture.maxAppActions).flatMap((entry, i): NotificationAction[] => {
      const row = (entry ?? {}) as { title?: unknown; text?: unknown; placeholder?: unknown }
      if (typeof row.title !== `string` || !row.title) return []
      const action = row.text === true ? text(`app:${i}`, row.title) : button(`app:${i}`, row.title)
      return [typeof row.placeholder === `string` && row.text === true ? { ...action, placeholder: row.placeholder } : action]
    })
  } catch {
    return []
  }
}

/** The actions a delivered push offers, in order (`[]` = none). */
export function notificationActions(input: {
  data: Record<string, string | undefined>
  /** The phone holds the session tree's key. */
  keyHeld: boolean
  /** A sealed card's ask text, opened on the phone (null = not opened). */
  openedAskText: string | null
}): NotificationAction[] {
  const { data } = input
  const keys = fixture.dataKeys
  const sealed = data[keys.sealed] === `1`
  const kind = data[keys.cardKind]
  const open = button(`open`, fixture.copy.open)
  if (kind === `plan` || kind === `question`) {
    if (!data[keys.messageId]) return [open]
    const opened = sealed ? (input.keyHeld ? input.openedAskText : null) : null
    if (sealed && opened === null) return [open]
    if (kind === `plan`) {
      const questions = opened !== null ? opened.includes(PLAN_QUESTIONS) : Number(data[keys.planQuestions] ?? `0`) > 0
      const changes = text(`request-changes`, fixture.copy.requestChanges)
      // #EXP-2292: one single-pick question: its options answer and approve.
      const options = opened === null && data[keys.questionId] ? parseOptions(data[keys.options]) : []
      if (options.length > 0 && options.length <= fixture.maxOptionButtons - 1) {
        return [...options.map((option, i) => button(`option:${i}`, option)), changes]
      }
      return questions ? [changes, open] : [button(`approve`, fixture.copy.approve), changes, open]
    }
    const { options, custom } =
      opened !== null
        ? askTextOptions(opened)
        : { options: parseOptions(data[keys.options]), custom: data[keys.custom] !== `0` }
    const room = custom ? fixture.maxOptionButtons - 1 : fixture.maxOptionButtons
    const buttons = options.length <= room ? options.map((option, i) => button(`option:${i}`, option)) : []
    const actions = custom ? [...buttons, text(`answer`, fixture.copy.answer)] : buttons
    return actions.length ? actions : [open]
  }
  // #EXP-2292: only needs-you pushes answer; a blocked session takes a reply.
  if (data.type === `session_blocked` && data.sessionId) {
    return sealed && !input.keyHeld ? [] : [text(`reply`, fixture.copy.reply)]
  }
  // #VAPP-357: an app's own notification runs the app's actions.
  if (data.appId && data[keys.notificationId]) return parseAppActions(data[keys.appActions])
  return []
}

/** #VAPP-357: what a desktop's OS notification offers from the synced
 *  row's `app_actions`: the button actions (nothing to type into there). */
export function rowActions(actions: readonly { title: string; input?: unknown }[] | null | undefined): NotificationAction[] {
  return (actions ?? []).slice(0, fixture.maxAppActions).flatMap((a, i) => (a.input ? [] : [button(`app:${i}`, a.title)]))
}

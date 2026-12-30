import { describe, expect, test } from "bun:test"
import fixture from "../fixtures/chats.json" with { type: "json" }
import titleFixture from "../fixtures/session-title.json" with { type: "json" }
import { sessionTitle } from "./session-title"
import { partitionChats, type TreeMessage } from "./session-tree"
import {
  agentChatRows,
  appChatRows,
  agentInstructionsChanged,
  agentMenuEntries,
  railAgents,
  sidebarAgents,
  chatDeleteTitle,
  chatSelectionFailedTitle,
  chatList,
  chatSelectionActions,
  chatsMarkAllRead,
  chatSelectionRange,
  chatsUnread,
  chatPreview,
  unreadCount,
  chatSections,
  chatTimeLabel,
  commandDivider,
  conversationDigest,
  digestMessages,
  DIGEST_AGENT_TAIL,
  plainLine,
  surfaceReply,
  chatMenuEntries,
  transcriptFollow,
  transcriptWindowStart,
  phonePage,
  chatMarks,
  boardMineIssues,
} from "./chats"

// Chat 58cb32df: the Chats reference replays every case group of
// fixtures/chats.json (the mirrors replay the same file).
describe(`chats.json`, () => {
  for (const c of fixture.previewCases) test(`preview: ${c.name}`, () => expect(chatPreview(c.input as never)).toEqual(c.expected as never))
  for (const c of fixture.timeCases) test(`time: ${c.name}`, () => expect(chatTimeLabel(c.at, c.now, c.utcOffsetMinutes)).toBe(c.expected))
  for (const c of fixture.listCases) test(`list: ${c.name}`, () => expect(chatList(c.input as never)).toEqual(c.expected as never))
  for (const c of fixture.agentRowCases) test(`agent rows: ${c.name}`, () => expect(agentChatRows(c.input as never)).toEqual(c.expected as never))
  for (const c of fixture.sidebarAgentCases) test(`sidebar agents: ${c.name}`, () => expect(sidebarAgents(c.input.agents, c.input.apps).map((agent) => agent.agentId)).toEqual(c.expected))
  for (const c of fixture.railAgentCases) test(`rail agents: ${c.name}`, () => expect(railAgents(c.input.agents, c.input.apps).map((agent) => agent.agentId)).toEqual(c.expected))
  for (const c of fixture.appRowCases) test(`app rows: ${c.name}`, () => expect(appChatRows(c.input as never)).toEqual(c.expected as never))
  for (const c of fixture.menuCases) test(`menu: ${c.name}`, () => expect(chatMenuEntries(c.input)).toEqual(c.expected as never))
  for (const c of fixture.agentMenuCases) test(`agent menu: ${c.name}`, () => expect(agentMenuEntries(c.input)).toEqual(c.expected as never))
  for (const c of fixture.replyCases) test(`reply: ${c.name}`, () => expect(surfaceReply(c.event)).toEqual(c.expected as never))
  for (const c of fixture.dividerCases) test(`divider: ${JSON.stringify(c.body)}`, () => expect(commandDivider(c.body)).toBe(c.expected as never))
  for (const c of fixture.agentHint.cases) test(`agent hint: ${c.name}`, () => expect(agentInstructionsChanged(c.input)).toBe(c.expected))
  for (const c of fixture.followCases) test(`follow: ${c.name}`, () => expect(transcriptFollow(c.input as never)).toEqual(c.expected))
  for (const c of fixture.windowCases) test(`window: ${c.name}`, () => expect(transcriptWindowStart(c)).toBe(c.start))
  for (const c of fixture.plainCases) test(`plain: ${JSON.stringify(c.text)}`, () => expect(plainLine(c.text)).toBe(c.expected))
  for (const c of fixture.digestCases)
    test(`digest: ${c.name}`, () => expect(digestMessages(c.sessionId, c.digest as never)).toEqual(c.messages as never))
  for (const c of fixture.selectionCases) test(`selection: ${c.name}`, () => expect(chatSelectionActions(c.input as never)).toEqual(c.expected as never))
  for (const c of fixture.markAllCases) test(`mark all read: ${c.name}`, () => expect(chatsMarkAllRead(c.input as never)).toEqual(c.expected))
  for (const c of fixture.rangeCases) test(`range: ${c.name}`, () => expect(chatSelectionRange(c.order, c.anchor, c.target)).toEqual(c.expected))
  for (const c of fixture.boardMineCases)
    test(`board mine: ${c.name}`, () => expect(boardMineIssues(c.issues, c.boardId, c.me).map((i) => i.id)).toEqual(c.expected))
  for (const c of fixture.marksCases) test(`marks: ${c.name}`, () => expect(chatMarks(c.input)).toEqual(c.expected))
  for (const c of fixture.dotCases) test(`dot: ${c.name}`, () => expect(chatsUnread(c.input.groups as never, c.input.reads as never)).toBe(c.expected))
  test(`delete titles`, () => {
    expect(chatDeleteTitle(1)).toBe(fixture.copy.confirmDelete.title)
    expect(chatDeleteTitle(3)).toBe(`Delete 3 chats?`)
  })
  test(`selection failure titles`, () => {
    expect(chatSelectionFailedTitle(2, 5)).toBe(`2 of 5 chats couldn't be updated`)
    expect(chatSelectionFailedTitle(5, 5)).toBe(fixture.copy.toasts.selectionFailed)
    expect(chatSelectionFailedTitle(1, 1)).toBe(fixture.copy.toasts.selectionFailed)
  })
  test(`every menu entry and tab has copy`, () => {
    for (const e of [`delete`, `compact`, `newConversation`, `settings`]) expect(fixture.copy.menu[e as keyof typeof fixture.copy.menu]).toBeTruthy()
    for (const i of fixture.shell.newMenu.items) expect(fixture.copy.newMenu[i as keyof typeof fixture.copy.newMenu]).toBeTruthy()
    for (const page of Object.values(fixture.shell.pages)) expect(fixture.shell.tabs).toContain(page.tab)
    expect(phonePage(`board`)).toEqual({ tab: `teams`, bar: true })
    expect(phonePage(`issue`)).toEqual({ tab: null, bar: false })
    for (const t of fixture.shell.tabs) expect(fixture.copy.tabs[t as keyof typeof fixture.copy.tabs]).toBeTruthy()
  })
})

// #EXP-1380: the list rules over each conversation's DIGEST answer exactly
// as over the whole conversation (the web list reads digests only).
const viaDigest = (messages: readonly TreeMessage[]): TreeMessage[] =>
  [...new Set(messages.map((m) => m.sessionId))].flatMap((id) => digestMessages(id, conversationDigest(id, messages)))

describe(`conversation digest`, () => {
  for (const c of fixture.previewCases)
    test(`preview: ${c.name}`, () => {
      const input = c.input as unknown as Parameters<typeof chatPreview>[0]
      expect(chatPreview({ ...input, messages: viaDigest(input.messages) })).toEqual(c.expected as never)
    })
  for (const c of fixture.listCases)
    test(`list: ${c.name}`, () => {
      const input = c.input as unknown as Parameters<typeof chatList>[0]
      expect(chatList({ ...input, messages: viaDigest(input.messages) })).toEqual(c.expected as never)
    })
  for (const c of fixture.agentRowCases)
    test(`agent rows: ${c.name}`, () => {
      const input = c.input as unknown as Parameters<typeof agentChatRows>[0]
      expect(agentChatRows({ ...input, messages: viaDigest(input.messages) })).toEqual(c.expected as never)
    })
  for (const c of titleFixture.cases)
    test(`title: ${c.name}`, () => {
      const input = c.input as unknown as { session: never; links: never; issues: never; messages: TreeMessage[] }
      const messages = input.messages.map((m) => ({ answeredAt: null, consumedAt: null, authorId: null, ...m }))
      expect(sessionTitle(input.session, input.links, input.issues, viaDigest(messages))).toBe(c.expected)
    })

  // A random conversation mix: every rule the list reads agrees.
  test(`random conversations agree`, () => {
    let seed = 7
    const rand = () => ((seed = (seed * 1103515245 + 12345) % 2 ** 31) / 2 ** 31)
    const pick = <T,>(xs: readonly T[]) => xs[Math.floor(rand() * xs.length)]!
    const sessions = [`s1`, `s2`, `s3`]
    const cards = [null, null, null, { kind: `question`, question: `Ship it?` }, { kind: `plan`, pages: [{ title: null, text: `# Plan\n- a`, pictures: [], question: null }] }, { kind: `ask`, question: `Pick` }, { kind: `picture` }, { kind: `surface`, title: `Board` }, { kind: `event` }, { kind: `replies`, items: [] }]
    const bodies = [``, `  `, `hello **world**`, `![shot](/a.png)`, `![x](/a.png)\nsecond line`, `/new`, `/compact now`, `a [link](https://x.y) here`]
    for (let round = 0; round < 200; round++) {
      const messages: TreeMessage[] = []
      const n = Math.floor(rand() * 40)
      for (let i = 0; i < n; i++) {
        const at = new Date(Date.UTC(2026, 9, 1) + Math.floor(rand() * 50) * 1000).toISOString()
        messages.push({
          id: `m${round}-${i}`,
          sessionId: pick(sessions),
          authorKind: pick([`user`, `agent`, `agent`, `system`]),
          authorId: null,
          authorSessionId: rand() < 0.2 ? pick([`s1`, `s2`, `s9`]) : null,
          body: pick(bodies),
          card: pick(cards),
          answeredAt: rand() < 0.5 ? null : at,
          consumedAt: null,
          createdAt: at,
        })
      }
      const digested = viaDigest(messages)
      const reads = [{ sessionId: `s1`, readAt: new Date(Date.UTC(2026, 9, 1) + 25_000).toISOString() }]
      for (const id of sessions) {
        for (const needsYou of [false, true])
          expect(chatPreview({ rootId: id, messages: digested, needsYou, busy: false })).toEqual(
            chatPreview({ rootId: id, messages, needsYou, busy: false })
          )
        const session = { id, rootId: id, title: null }
        expect(sessionTitle(session, [], [], digested)).toBe(sessionTitle(session, [], [], messages))
      }
      const tree = sessions.map((id) => ({ id, rootId: id, parentId: null, teamId: `t`, kind: `thread`, status: `idle`, busy: false, needsInput: false, title: null, userId: `u`, createdAt: `2026-10-01T00:00:00.000Z`, updatedAt: `2026-10-01T00:00:00.000Z` }))
      const groups = (ms: TreeMessage[]) => partitionChats({ sessions: tree as never, sessionIssues: [], issues: [], messages: ms, teamId: `t`, reads })
      expect(groups(digested)).toEqual(groups(messages))
      expect(chatList({ groups: groups(messages), messages: digested, reads, now: `2026-10-02T00:00:00.000Z`, utcOffsetMinutes: 0 })).toEqual(
        chatList({ groups: groups(messages), messages, reads, now: `2026-10-02T00:00:00.000Z`, utcOffsetMinutes: 0 })
      )
    }
  })

  // Review of #1218: the cut runs AFTER the leading blank / image lines are
  // dropped, so a long first prompt titles (and previews) the same.
  test(`long bodies keep the title and the preview's words`, () => {
    const images = Array.from({ length: 14 }, (_, i) => `![shot ${i}](/api/attachments/0000000${i}-aaaa-bbbb-cccc-dddddddddddd)`).join(`\n`)
    const long = `Fix the window so the waiting card is never cut off, `.repeat(14).trim()
    const bodies = [`\n \n${images}\n\u00a0\n${long}\nsecond`, `${images}\n![a](b) caption ${long}`, `${long} ${long}`, `😀`.repeat(520), images]
    for (const body of bodies) {
      const messages: TreeMessage[] = [
        { id: `u1`, sessionId: `s1`, authorKind: `user`, authorId: null, authorSessionId: null, body, card: null, answeredAt: null, consumedAt: null, createdAt: `2026-10-24T12:00:01.000Z` },
        { id: `a1`, sessionId: `s1`, authorKind: `agent`, authorId: null, authorSessionId: null, body, card: null, answeredAt: null, consumedAt: null, createdAt: `2026-10-24T12:00:02.000Z` },
        { id: `p1`, sessionId: `s1`, authorKind: `agent`, authorId: null, authorSessionId: null, body: ``, card: { kind: `plan`, pages: [{ title: null, text: body, pictures: [], question: null }] }, answeredAt: null, consumedAt: null, createdAt: `2026-10-24T12:00:03.000Z` },
      ]
      const session = { id: `s1`, rootId: `s1`, title: null }
      expect(sessionTitle(session, [], [], viaDigest(messages))).toBe(sessionTitle(session, [], [], messages))
      for (const needsYou of [false, true]) {
        const whole = chatPreview({ rootId: `s1`, messages, needsYou, busy: false }).text
        const digested = chatPreview({ rootId: `s1`, messages: viaDigest(messages), needsYou, busy: false }).text
        expect(whole.startsWith(digested)).toBe(true)
        expect(digested.length).toBeGreaterThanOrEqual(Math.min(whole.length, 60))
      }
    }
    // Cuts count code points (SQL `left()`), never splitting a pair.
    const digest = conversationDigest(`s1`, [
      { id: `a1`, sessionId: `s1`, authorKind: `agent`, authorId: null, authorSessionId: null, body: `😀`.repeat(520), card: null, answeredAt: null, consumedAt: null, createdAt: `2026-10-24T12:00:02.000Z` },
    ])
    expect(digest.preview!.body).toBe(`😀`.repeat(500))
  })

  test(`the unread tail is capped`, () => {
    const messages: TreeMessage[] = Array.from({ length: DIGEST_AGENT_TAIL + 20 }, (_, i) => ({
      id: `a${String(i).padStart(4, `0`)}`, sessionId: `s1`, authorKind: `agent`, authorId: null, authorSessionId: null,
      body: `reply ${i}`, card: null, answeredAt: null, consumedAt: null, createdAt: new Date(Date.UTC(2026, 9, 1) + i * 1000).toISOString(),
    }))
    expect(conversationDigest(`s1`, messages).agentTimes).toHaveLength(DIGEST_AGENT_TAIL)
    expect(viaDigest(messages).filter((m) => m.authorKind === `agent` && m.card === null)).toHaveLength(DIGEST_AGENT_TAIL)
  })
})

describe(`chatSections`, () => {
  for (const entry of fixture.sectionCases) {
    test(entry.name, () => {
      const out = chatSections(entry.rows as never).map((section) => ({
        key: section.key,
        ids: section.rows.map((row) => (row as unknown as { sessionId: string }).sessionId),
      }))
      expect(out).toEqual(entry.expected)
    })
  }
})

// #PERF-29 (iOS #PERF-25): `chatList` on a large account reads each root's
// own messages and read once, never every message per row.
describe(`chatList at scale (#PERF-29)`, () => {
  const account = (roots: number, perRoot: number) => {
    const rows = []
    const messages: TreeMessage[] = []
    const reads = []
    for (let r = 0; r < roots; r++) {
      const id = `root-${r}`
      rows.push({
        sessionId: id, teamId: `t1`, depth: 0, parentId: null, rootId: id, title: `Chat ${r}`, deviceId: null,
        busy: r % 7 === 0, needsYou: r % 5 === 0, unread: false, activityAt: `2026-12-0${1 + (r % 3)}T05:${10 + (r % 50)}:00.000Z`,
      })
      for (let m = 0; m < perRoot; m++) {
        messages.push({
          id: `m-${r}-${m}`, sessionId: id, authorKind: m % 2 === 0 ? `user` : `agent`, authorId: `u1`, body: `Message ${m} of chat ${r}`,
          card: m === perRoot - 1 && r % 5 === 0 ? { kind: `question`, question: `Ship it?` } : null,
          answeredAt: null, consumedAt: null, createdAt: `2026-12-02T0${m % 10}:00:00.000Z`,
        })
      }
      if (r % 3 === 0) {
        // Two reads of one root: the first one counts.
        reads.push({ sessionId: id, readAt: `2026-12-02T04:00:00.000Z`, archivedAt: r % 9 === 0 ? `2026-12-02T04:00:00.000Z` : null })
        reads.push({ sessionId: id, readAt: `2026-12-02T09:00:00.000Z`, archivedAt: null })
      }
    }
    return { groups: [{ key: `recent` as const, title: `Recent`, rows }], messages, reads }
  }
  const now = `2026-12-03T06:00:00.000Z`

  test(`each row reads its own root like the whole list`, () => {
    const { groups, messages, reads } = account(60, 6)
    const visibleSessionIds = groups[0]!.rows.map((row) => row.sessionId)
    for (const view of [`list`, `archived`] as const) {
      const list = chatList({ groups, messages, reads, view, now, utcOffsetMinutes: 60, visibleSessionIds, me: `u1` })
      expect(list.rows.length).toBeGreaterThan(0)
      for (const row of list.rows) {
        expect(row.preview).toEqual(
          chatPreview({ rootId: row.sessionId, messages, needsYou: row.needsYou, busy: row.busy, visibleSessionIds, me: `u1` })
        )
        expect(row.unreadCount).toBe(unreadCount(row.sessionId, messages, reads))
      }
    }
  })

  test(`a large account builds in linear time`, () => {
    // Reads of the input, not time (#EXP-2940): one run's CPU time tripled on a
    // starved CI runner. Every element and field `chatList` reads is counted, so
    // the result is the same on any machine.
    const inputReads = (roots: number) => {
      let count = 0
      const counted = <T extends object>(target: T): T =>
        new Proxy(target, {
          get(object, key, receiver) {
            count++
            return Reflect.get(object, key, receiver)
          },
        })
      const { groups, messages, reads } = account(roots, 6)
      const list = chatList({
        groups,
        messages: counted(messages.map(counted)),
        reads: counted(reads.map(counted)),
        now,
        utcOffsetMinutes: 60,
        visibleSessionIds: counted(groups[0]!.rows.map((row) => row.sessionId)),
      })
      expect(list.rows.length + list.archived).toBe(roots)
      return count
    }
    // Four times the chats: about 4 times the reads when grouped once, up to 16
    // times when a row scans every message, read or visible id.
    const growth = inputReads(400) / inputReads(100)
    expect(growth).toBeGreaterThan(3)
    expect(growth).toBeLessThan(5)
  })
})

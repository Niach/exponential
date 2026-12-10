// The fixture is the contract; the server replays it through these.
import { describe, expect, test } from "bun:test"

import fixture from "../fixtures/events.json" with { type: "json" }
import {
  classifyDelivery,
  cursorTruncated,
  grantTtl,
  nextAttemptDelayMs,
  parseWebhookSecret,
  recordDeliveryAttempt,
  signWebhook,
  webhookMessageId,
  webhookSubscriptionId,
  webhookWatermark,
  type WebhookErrorCategory,
  decodeEventCursor,
  emitsSessionEnded,
  encodeEventCursor,
  eventAbout,
  eventMatches,
  eventPayloadSchema,
  issueUpdatedDiff,
  parseEventFilter,
  positionAfter,
  type EventRowLike,
} from "./events"

describe(`eventAbout`, () => {
  for (const entry of fixture.subjectCases) {
    test(entry.name, () =>
      expect(eventAbout(entry.input.name, entry.input.payload as Record<string, unknown>)).toEqual(entry.expected)
    )
  }
})

describe(`issueUpdatedDiff`, () => {
  for (const entry of fixture.issueUpdatedCases) {
    test(entry.name, () =>
      expect(
        issueUpdatedDiff(entry.input.before as Record<string, unknown>, entry.input.after as Record<string, unknown>)
      ).toEqual(entry.expected as never)
    )
  }
  test(`a Date and its ISO string are the same instant`, () => {
    const at = new Date(`2026-12-24T00:00:00.000Z`)
    expect(issueUpdatedDiff({ dueDate: at }, { dueDate: at.toISOString() })).toBeNull()
  })
})

describe(`emitsSessionEnded`, () => {
  for (const entry of fixture.sessionEndedCases) {
    test(entry.name, () => expect(emitsSessionEnded(entry.input)).toBe(entry.expected))
  }
})

describe(`SEP-3415 on /api/mcp (#EXP-2678)`, () => {
  for (const entry of fixture.mcp.filterCases) {
    test(`filter: ${entry.name}`, () => expect(parseEventFilter(entry.input)).toEqual(entry.expected as never))
  }
  for (const entry of fixture.mcp.cursorCases) {
    test(`cursor: ${entry.name}`, () => {
      expect(encodeEventCursor(entry.position, entry.issuedAtMs)).toBe(entry.cursor)
      expect(decodeEventCursor(entry.cursor)).toEqual({ position: entry.position, issuedAtMs: entry.issuedAtMs })
    })
  }
  test(`a malformed cursor decodes to null`, () => {
    for (const cursor of fixture.mcp.badCursors) expect(decodeEventCursor(cursor)).toBeNull()
  })
  for (const entry of fixture.mcp.orderCases) {
    test(`order: ${entry.name}`, () => expect(positionAfter(entry.a, entry.b)).toBe(entry.after))
  }
  for (const entry of fixture.mcp.truncatedCases) {
    test(`truncated: ${entry.name}`, () =>
      expect(cursorTruncated(entry.issuedAtMs, entry.nowMs, entry.retentionDays)).toBe(entry.truncated)
    )
  }
  for (const entry of fixture.mcp.matchCases) {
    test(`match: ${entry.name}`, () =>
      expect(eventMatches(entry.row as EventRowLike, entry.names, entry.filter)).toBe(entry.expected)
    )
  }
  test(`every builtin with a schema is an object schema; a custom name is permissive`, () => {
    for (const schema of Object.values(fixture.mcp.payloadSchemas)) expect(schema.type).toBe(`object`)
    expect(eventPayloadSchema(`ui-changed`)).toEqual({ type: `object` })
  })
})

describe(`SEP-3415 webhook delivery (#EXP-2679)`, () => {
  const w = fixture.webhook
  for (const entry of w.secretCases) {
    test(`secret: ${entry.name}`, () => {
      const parsed = parseWebhookSecret(entry.secret)
      if (entry.bytes === null) expect(typeof parsed).toBe(`string`)
      else expect((parsed as Uint8Array).length).toBe(entry.bytes)
    })
  }
  for (const entry of w.signCases) {
    test(`sign: ${entry.name}`, () => expect(signWebhook(entry.secrets, entry.webhookId, entry.timestamp, entry.body)).toBe(entry.expected))
  }
  for (const entry of w.idCases) {
    test(`id: ${entry.name}`, () =>
      expect(webhookSubscriptionId(entry.principal, entry.url, entry.eventName, entry.arguments)).toBe(entry.expected)
    )
  }
  for (const entry of w.ttlCases) {
    test(`ttl: ${entry.name}`, () =>
      expect(grantTtl(`ttlMs` in entry ? (entry.ttlMs as number | null) : undefined, entry.nowMs)).toBe(entry.expected)
    )
  }
  for (const entry of w.classifyCases) {
    test(`classify: ${entry.name}`, () =>
      expect(classifyDelivery(entry.outcome as { status: number } | { error: WebhookErrorCategory })).toEqual(entry.expected as never)
    )
  }
  for (const entry of w.retryCases) {
    test(`retry after ${entry.attempts} attempt(s)`, () => expect(nextAttemptDelayMs(entry.attempts)).toBe(entry.delayMs))
  }
  test(`the retry schedule stays within 15 minutes`, () => {
    expect(w.limits.retryDelaysMs.reduce((a, b) => a + b, 0)).toBeLessThanOrEqual(15 * 60_000)
  })
  for (const entry of w.watermarkCases) {
    test(`watermark: ${entry.name}`, () => expect(webhookWatermark(entry.enqueued, entry.oldestPending)).toEqual(entry.expected))
  }
  for (const entry of w.suspensionCases) {
    test(`suspension: ${entry.name}`, () => expect(recordDeliveryAttempt(entry.window, entry.nowMs, entry.ok)).toEqual(entry.expected))
  }
  for (const entry of w.messageIdCases) {
    test(`webhook-id: ${entry.kind}`, () =>
      expect(webhookMessageId(entry.kind as `event` | `gap` | `terminated`, entry.random)).toBe(entry.expected)
    )
  }
  test(`a webhook-id never carries a header-unsafe character`, () => expect(() => webhookMessageId(`event`, `a b`)).toThrow())
})

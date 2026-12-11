// The fixture is the contract; every mirror replays it.
import { describe, expect, test } from "bun:test"

import fixture from "../fixtures/upstream.json" with { type: "json" }
import {
  eventDelivery,
  eventsAdvertised,
  newUpstreamWebhookSecret,
  pollDelayMs,
  refreshDue,
  upstreamEventName,
  upstreamOccurrence,
  verifyStandardWebhook,
  webhookBody,
  type UpstreamOccurrence,
} from "./upstream-events"

const events = fixture.events

describe(`eventsAdvertised`, () => {
  for (const entry of events.advertisedCases) test(entry.name, () => expect(eventsAdvertised(entry.capabilities)).toEqual(entry.expected))
})

describe(`eventDelivery`, () => {
  for (const entry of events.deliveryCases) {
    test(entry.name, () => expect(eventDelivery(entry.delivery, entry.route as `server` | `device`, entry.ingressHttps)).toBe(entry.expected as never))
  }
})

describe(`upstreamEventName`, () => {
  for (const entry of events.nameCases) {
    test(`${entry.server} / ${entry.name.slice(0, 20)}`, () => expect(upstreamEventName(entry.server, entry.name)).toBe(entry.expected))
  }
})

describe(`verifyStandardWebhook`, () => {
  for (const entry of events.signatureCases) {
    test(entry.name, () => {
      expect(verifyStandardWebhook({ headers: entry.headers as Record<string, string>, body: entry.body, secret: entry.secret, now: entry.now })).toBe(entry.expected as never)
    })
  }
})

describe(`webhookBody`, () => {
  for (const entry of events.bodyCases) test(entry.name, () => expect(webhookBody(entry.body)).toEqual(entry.expected as never))
})

describe(`refreshDue`, () => {
  for (const entry of events.refreshCases) {
    test(`${entry.refreshBefore} @ ${entry.now}`, () => expect(refreshDue(entry.refreshBefore, new Date(entry.now))).toBe(entry.expected))
  }
})

describe(`pollDelayMs`, () => {
  for (const entry of events.pollCases) test(String(entry.nextPollMs), () => expect(pollDelayMs(entry.nextPollMs)).toBe(entry.expected))
})

describe(`upstreamOccurrence`, () => {
  for (const entry of events.occurrenceCases) {
    test(entry.name, () => expect(upstreamOccurrence(entry.server, entry.occurrence as UpstreamOccurrence)).toEqual(entry.expected as never))
  }
})

test(`a fresh secret is whsec_ + 32 random bytes`, () => {
  const secret = newUpstreamWebhookSecret()
  expect(secret.startsWith(`whsec_`)).toBe(true)
  expect(Buffer.from(secret.slice(6), `base64`).length).toBe(events.webhook.secretBytes)
})

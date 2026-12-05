import cloudDeviceFixture from "../fixtures/cloud-device.json" with { type: "json" }
import { describe, expect, it } from "bun:test"
import {
  activeSeconds,
  CLOUD_DEVICE,
  cloudAction,
  type CloudActionInput,
  type CloudEvent,
  type CloudState,
  type CloudTier,
  createProgress,
  egressMbit,
  kindIcon,
  limitAlert,
  menuItems,
  periodEnd,
  resetsLabel,
  restoreRetry,
  sessionStart,
  stateBadge,
  suspendDue,
  transition,
  usageRows,
  wakes,
  tierRows,
  createCard,
  devicePresence,
  sessionAlert,
  firstPrompt,
  loginReachable,
  nextStep,
  planStep,
  starterRemote,
  type CloudStepEvent,
} from "./cloud-device"

describe(`cloud-device.json`, () => {
  for (const c of cloudDeviceFixture.transitionCases)
    it(`transition: ${c.name}`, () => expect(transition(c.state as CloudState, c.event as CloudEvent)).toBe(c.expected as never))
  for (const c of cloudDeviceFixture.actionCases)
    it(`action: ${c.name}`, () => expect(cloudAction(c as CloudActionInput)).toEqual(c.expected as never))
  for (const c of cloudDeviceFixture.wakeCases) it(`wake: ${c.name}`, () => expect(wakes(c.trigger)).toBe(c.expected))
  for (const c of cloudDeviceFixture.suspendCases)
    it(`suspend: ${c.name}`, () =>
      expect(suspendDue({ ...c, state: c.state as CloudState, tier: c.tier as CloudTier })).toBe(c.expected as never))
  for (const c of cloudDeviceFixture.restoreCases)
    it(`restore: ${c.name}`, () => expect(restoreRetry(c.failures)).toEqual(c.expected))
  for (const c of cloudDeviceFixture.sessionCases)
    it(`session: ${c.name}`, () => expect(sessionStart(c.tier as CloudTier, c.busySessions)).toBe(c.expected as never))
  for (const c of cloudDeviceFixture.activeCases)
    it(`active: ${c.name}`, () => expect(activeSeconds(c.spans, c.periodStart, c.now)).toBe(c.expected))
  for (const c of cloudDeviceFixture.periodCases) it(`period: ${c.name}`, () => expect(periodEnd(c.periodStart)).toBe(c.expected))
  for (const c of cloudDeviceFixture.labelCases) it(`label: ${c.name}`, () => expect(resetsLabel(c.date)).toBe(c.expected))
  for (const c of cloudDeviceFixture.egressCases)
    it(`egress: ${c.name}`, () => expect(egressMbit(c.tier as CloudTier, c.bytes)).toBe(c.expected))
  for (const c of cloudDeviceFixture.usageCases)
    it(`usage: ${c.name}`, () => expect(usageRows({ ...c, tier: c.tier as CloudTier })).toEqual(c.expected as never))
  for (const c of cloudDeviceFixture.alertCases)
    it(`alert: ${c.name}`, () => expect(limitAlert({ ...c, tier: c.tier as CloudTier })).toEqual(c.expected as never))
  for (const c of cloudDeviceFixture.sessionAlertCases)
    it(`session alert: ${c.name}`, () =>
      expect(sessionAlert({ cloud: c.cloud as never, weeklyAlert: c.weeklyAlert })).toEqual(c.expected as never))
  for (const c of cloudDeviceFixture.presenceCases)
    it(`presence: ${c.name}`, () => expect(devicePresence({ online: c.online, cloud: c.cloud as never })).toEqual(c.expected as never))
  for (const c of cloudDeviceFixture.badgeCases)
    it(`badge: ${c.name}`, () => expect(stateBadge(c.state as CloudState, c.queued)).toEqual(c.expected as never))
  for (const c of cloudDeviceFixture.progressCases)
    it(`progress: ${c.name}`, () => expect(createProgress({ ...c, state: c.state as CloudState })).toEqual(c.expected as never))
  for (const c of cloudDeviceFixture.menuCases)
    it(`menu: ${c.name}`, () => expect(menuItems(c.state as CloudState)).toEqual(c.expected as never))
  for (const c of cloudDeviceFixture.kindCases) it(`kind: ${c.name}`, () => expect(kindIcon(c.kind)).toBe(c.expected))
  for (const c of cloudDeviceFixture.tierRowCases)
    it(`tier rows: ${c.name}`, () => expect(tierRows(c.selected as CloudTier | null)).toEqual(c.expected as never))
  for (const c of cloudDeviceFixture.cardCases)
    it(`card: ${c.name}`, () =>
      expect(createCard(c.state as CloudState | null, c.step, c.firstPrompt)).toBe(c.expected as never))
  for (const c of cloudDeviceFixture.firstPromptCases) it(`first prompt: ${c.name}`, () => expect(firstPrompt(c)).toBe(c.expected))
  for (const c of cloudDeviceFixture.stepCases)
    it(`step: ${c.name}`, () => expect(nextStep(c.step, c.event as CloudStepEvent, c.starterTeam)).toBe(c.expected))
  for (const c of cloudDeviceFixture.starterCases) it(`starter: ${c.name}`, () => expect(starterRemote(c.team)).toBe(c.expected))
  for (const c of cloudDeviceFixture.planCases) it(`plan: ${c.name}`, () => expect(planStep(c)).toBe(c.expected))
  for (const c of cloudDeviceFixture.loginCases)
    it(`login: ${c.name}`, () => expect(loginReachable({ ...c, cloudState: c.cloudState as CloudState | null })).toBe(c.expected))
  it(`every refusal is reached`, () => {
    const seen = new Set(cloudDeviceFixture.actionCases.map((c) => (c.expected as { refusal?: string }).refusal).filter(Boolean))
    expect([...seen].sort()).toEqual(Object.keys(CLOUD_DEVICE.refusals).sort())
  })
  it(`every state has a transition row and a badge or none`, () => {
    expect(Object.keys(CLOUD_DEVICE.transitions)).toEqual(CLOUD_DEVICE.states)
  })
})

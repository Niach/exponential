import { describe, expect, it, test } from "bun:test"

import fixture from "../fixtures/agent-settings.json" with { type: "json" }
import contract from "../contract.json" with { type: "json" }
import {
  triggerDetail,
  listTriggers,
  agentMcpServersValue,
  agentsInTeam,
  assistantPickAgent,
  launchPick,
  mergeTeamPicks,
  teamPick,
  assistantChatMembers,
  assistantChatTeams,
  assistantMoveOf,
  assistantOwnDevices,
  agentChatOf,
  groupAskRecipient,
  groupChatMoveOf,
  coordinatorOf,
  coordinatorOptions,
  leadOptions,
  rotationAccountsValue,
  rotationAccountOptions,
  rotationCandidates,
  agentRepositoryValue,
  nextTriggerFailure,
  failureReset,
  triggerPausedNotice,
  normalizeRotationAccounts,
  assistantFabBubble,
  assistantFabVisible,
  assistantWidgetSize,
  assistantModelValue,
  agentAccountValue,
  ASSISTANT_SCHEDULES,
  assigneeOptions,
  assistantScheduleOf,
  agentVoiceOf,
  wakeClash,
  wakeListeners,
  wakePhraseClash,
  wakeRow,
  wakeToggle,
  type WakeInput,
  checkInOf,
  checkInProblem,
  legacyCheckIn,
  listedTriggers,
  withCheckIn,
  assistantScheduleTriggers,
  issueActor,
  orderedAgents,
  runsOnDeviceIds,
  runsOnRows,
  triggerSummary,
  validateAgentForm,
  visibleAgent,
  type AgentRoleLike,
  type AgentTriggerLike,
} from "./agent-settings"

describe(`agent settings fixtures (EXP-1291)`, () => {
  test(`every builtin event name has a summary`, () => {
    for (const name of contract.events.builtinNames) {
      expect((fixture.copy.events as Record<string, string>)[name]).toBeTruthy()
    }
  })
  for (const entry of fixture.actor.actorCases) {
    test(`actor: ${entry.name}`, () => {
      expect(issueActor(entry.input, entry.agents)).toEqual(entry.expected as never)
    })
  }
  for (const entry of fixture.assignee.optionCases) {
    test(`assignee options: ${entry.name}`, () => {
      expect(assigneeOptions(entry.input)).toEqual(entry.expected)
    })
  }
  for (const entry of fixture.summaryCases) {
    test(`summary: ${entry.expected}`, () => {
      expect(triggerSummary(entry.trigger as never)).toBe(entry.expected)
    })
  }
  for (const entry of fixture.listRow.cases) {
    test(`list row: ${entry.name}`, () => {
      expect(listTriggers(entry.triggers as never)).toEqual(entry.expected as never)
    })
  }
  for (const entry of fixture.detailCases) {
    test(`detail: ${entry.expected}`, () => {
      expect(triggerDetail(entry.trigger as never)).toBe(entry.expected)
    })
  }
  for (const entry of fixture.validationCases) {
    test(`validation: ${entry.name}`, () => {
      expect(validateAgentForm(entry.form as never)).toEqual(entry.expected)
    })
  }
  for (const entry of fixture.accountValueCases) {
    test(`account value: ${entry.name}`, () => {
      const picked = agentAccountValue(entry.input as never) as { agent: string; email: string } | null
      expect(picked ? { agent: picked.agent, email: picked.email } : null).toEqual(entry.expected as never)
    })
  }
})

describe(`agent-settings.json assistant`, () => {
  for (const c of fixture.assistant.scheduleCases) {
    it(`scheduleCases: ${c.name}`, () => {
      expect(assistantScheduleOf(c.triggers as AgentTriggerLike[])).toBe(c.expected as never)
    })
  }
  for (const c of fixture.assistant.modelValueCases) {
    it(`modelValueCases: ${c.name}`, () => {
      expect(assistantModelValue(c.input)).toBe(c.expected)
    })
  }
  for (const c of fixture.assistant.runsOnCases) {
    it(`runsOnCases: ${c.name}`, () => {
      expect(runsOnDeviceIds(c.devices, c.boundId, c.assistant)).toEqual(c.expected)
    })
  }
  for (const c of fixture.assistant.runsOnRowCases) {
    it(`runsOnRowCases: ${c.name}`, () => {
      expect(runsOnRows(c.devices, c.boundId, c.assistant)).toEqual(c.expected)
    })
  }
  for (const c of fixture.assistant.visibleCases) {
    it(`visibleCases: ${c.name}`, () => {
      expect(visibleAgent(c.agent as AgentRoleLike, c.me)).toBe(c.expected)
    })
  }
  for (const c of fixture.assistant.fab.showCases) {
    it(`fab showCases: ${c.name}`, () => {
      expect(assistantFabVisible(c)).toBe(c.expected)
    })
  }

  for (const c of fixture.assistant.fab.bubble.cases) {
    it(`fab bubble.cases: ${c.name}`, () => {
      expect(assistantFabBubble(c)).toEqual(c.expected)
    })
  }

  it(`fab: clearance = inset + size + inset; the welcome has 8 en + de lines`, () => {
    const fab = fixture.assistant.fab
    expect(fab.clearance).toBe(fab.inset * 2 + fab.size)
    expect(fab.bubble.welcome).toHaveLength(8)
    for (const line of fab.bubble.welcome) expect(line.en && line.de).toBeTruthy()
  })
  for (const c of fixture.assistant.fab.widget.sizeCases) {
    it(`widget sizeCases: ${c.name}`, () => {
      expect(assistantWidgetSize({ card: c.card, stored: c.stored })).toEqual(c.expected)
    })
  }
  for (const c of fixture.assistant.teamAgentsCases) {
    it(`teamAgentsCases: ${c.name}`, () => {
      expect(agentsInTeam(c.agents, c.teamId, c.teamIds, c.me).map((agent) => agent.id)).toEqual(c.expected)
    })
  }
  for (const c of fixture.assistant.teamPicks.teamPickCases) {
    it(`teamPicks teamPickCases: ${c.name}`, () => {
      expect(teamPick(c.ids, c.rowTeams as Record<string, string>, c.teamId)).toEqual(c.expected)
    })
  }
  for (const c of fixture.assistant.teamPicks.mergeCases) {
    it(`teamPicks mergeCases: ${c.name}`, () => {
      expect(
        mergeTeamPicks({
          existing: c.existing,
          written: c.written,
          rowTeams: c.rowTeams as Record<string, string>,
          pickTeamId: c.pickTeamId,
          agentTeamId: c.agentTeamId,
        })
      ).toEqual(c.expected)
    })
  }
  for (const c of fixture.assistant.teamPicks.launchCases) {
    it(`teamPicks launchCases: ${c.name}`, () => {
      expect(launchPick(c.ids, c.rowTeams as Record<string, string>, c.launchTeams)).toEqual(c.expected)
    })
  }
  for (const c of fixture.assistant.teamPicks.pickAgentCases) {
    it(`teamPicks pickAgentCases: ${c.name}`, () => {
      expect(assistantPickAgent(c.agents, c.teamId, c.teamIds, c.me, c.pageAgentId)).toEqual(c.expected)
    })
  }
  for (const c of fixture.assistant.move.keepCases) {
    it(`move keepCases: ${c.name}`, () => {
      expect(assistantMoveOf(c.assistants, c.roots)).toEqual(c.expected)
    })
  }
  for (const c of fixture.groupChat.chatCases) {
    it(`groupChat chatCases: ${c.name}`, () => {
      expect(agentChatOf({ agent: c.agent, sessions: c.sessions, me: c.me })?.id ?? null).toBe(c.expected)
    })
  }
  for (const c of fixture.groupChat.moveCases) {
    it(`groupChat moveCases: ${c.name}`, () => {
      expect(groupChatMoveOf(c.agents, c.roots)).toEqual(c.expected)
    })
  }
  for (const c of fixture.groupChat.askCases) {
    it(`groupChat askCases: ${c.name}`, () => {
      expect(groupAskRecipient(c)).toEqual(c.expected)
    })
  }
  for (const c of fixture.assistant.orderCases) {
    it(`orderCases: ${c.name}`, () => {
      expect(orderedAgents(c.agents, c.me).map((agent) => agent.id)).toEqual(c.expected)
    })
  }
  it(`every preset round-trips`, () => {
    for (const schedule of ASSISTANT_SCHEDULES) {
      expect(assistantScheduleOf(assistantScheduleTriggers(schedule.id))).toBe(schedule.id)
    }
  })
})

describe(`agent-settings.json checkIn (#EXP-1846)`, () => {
  for (const c of fixture.checkIn.checkInCases) {
    it(`checkInCases: ${c.name}`, () => {
      expect(checkInOf(c.triggers as AgentTriggerLike[])).toBe(c.expected)
    })
  }
  for (const c of fixture.checkIn.withCheckInCases) {
    it(`withCheckInCases: ${c.name}`, () => {
      expect(withCheckIn(c.triggers as AgentTriggerLike[], c.preset as never, c.tz)).toEqual(c.expected)
    })
  }
  for (const c of fixture.checkIn.listedCases) {
    it(`listedCases: ${c.name}`, () => {
      expect(listedTriggers(c.triggers as (AgentTriggerLike & { id: string })[]).map((trigger) => trigger.id)).toEqual(c.expected)
    })
  }
  for (const c of fixture.checkIn.legacyCases) {
    it(`legacyCases: ${c.name}`, () => {
      expect(legacyCheckIn(c.triggers as AgentTriggerLike[])).toBe(c.expected)
    })
  }
  it(`every preset write reads back and passes the server rule`, () => {
    for (const schedule of ASSISTANT_SCHEDULES) {
      const written = withCheckIn([], schedule.id, `Europe/Vienna`)
      expect(checkInOf(written)).toBe(schedule.id)
      expect(checkInProblem(written)).toBeNull()
    }
  })
  it(`checkInProblem refuses a second preset and a foreign cron`, () => {
    expect(checkInProblem([{ kind: `schedule`, cron: `0 * * * *`, preset: `1h` }, { kind: `schedule`, cron: `0 9 * * *`, preset: `daily` }])).not.toBeNull()
    expect(checkInProblem([{ kind: `schedule`, cron: `*/10 * * * *`, preset: `1h` }])).not.toBeNull()
  })
})

describe(`agent-settings.json voice (#EXP-1847)`, () => {
  for (const c of fixture.voice.voiceOfCases) {
    it(`voiceOfCases: ${c.name}`, () => {
      expect(agentVoiceOf(c.agent, c.member)).toEqual(c.expected as never)
    })
  }
})

describe(`agent-settings.json voice.wake (#EXP-1859)`, () => {
  const wake = fixture.voice.wake
  const inputOf = (settings: Record<string, unknown>): WakeInput => ({
    settings: { ...wake.settings, ...settings } as WakeInput[`settings`],
    agents: wake.agents,
  })
  for (const c of wake.listenersCases) {
    it(`listenersCases: ${c.name}`, () => {
      expect(wakeListeners(inputOf(c.settings))).toEqual(c.expected)
    })
  }
  for (const c of wake.rowCases) {
    it(`rowCases: ${c.name}`, () => {
      expect(wakeRow(inputOf(c.settings), c.agentId)).toEqual(c.expected)
    })
  }
  for (const c of wake.toggleCases) {
    it(`toggleCases: ${c.name}`, () => {
      expect(wakeToggle(inputOf(c.settings), c.agentId, c.on)).toEqual(c.expected)
    })
  }
  for (const c of wake.clashCases) {
    it(`clashCases: ${c.a} / ${c.b}`, () => {
      expect(wakeClash(c.a, c.b)).toBe(c.clash)
      expect(wakeClash(c.b, c.a)).toBe(c.clash)
    })
  }
  for (const c of wake.phraseClashCases) {
    it(`phraseClashCases: ${c.name}`, () => {
      const agents = c.agents.map((id) => wake.agents.find((agent) => agent.id === id)!)
      expect(wakePhraseClash(c.phrase, c.agentId, agents)).toBe(c.expected)
    })
  }
})

describe(`coordinator (#EXP-1717)`, () => {
  for (const c of fixture.coordinator.optionCases) {
    it(`optionCases: ${c.name}`, () => {
      expect(coordinatorOptions(c.agents).map((option) => (typeof option === `string` ? option : option.id))).toEqual(c.expected)
    })
  }
  for (const c of fixture.coordinator.valueCases) {
    it(`valueCases: ${c.name}`, () => {
      expect(coordinatorOf(c.agents, c.teamId)).toBe(c.expected)
    })
  }
})

describe(`rotationAccounts (#EXP-2593)`, () => {
  for (const c of fixture.rotationAccounts.valueCases) {
    it(`valueCases: ${c.name}`, () => expect(rotationAccountsValue(c.names)).toBe(c.expected))
  }
  for (const c of fixture.rotationAccounts.optionCases) {
    it(`optionCases: ${c.name}`, () => expect(rotationAccountOptions(c.reported, c.picked)).toEqual(c.expected))
  }
  for (const c of fixture.rotationAccounts.candidateCases) {
    it(`candidateCases: ${c.name}`, () => {
      const profiles = c.profiles.map((entry) => {
        const [profileId, name] = entry.split(`:`)
        return { profileId, name }
      })
      expect(rotationCandidates(profiles, c.allowed, c.own).map((p) => p.profileId)).toEqual(c.expected)
    })
  }
  it(`a pick is stored trimmed, deduped and capped`, () => {
    const long = `x`.repeat(fixture.rotationAccounts.maxLength + 1)
    expect(normalizeRotationAccounts([` a@x.at `, `A@x.at`, ``, long, `b@x.at`])).toEqual([`a@x.at`, `b@x.at`])
    const many = Array.from({ length: 30 }, (_, i) => `u${i}@x.at`)
    expect(normalizeRotationAccounts(many)).toHaveLength(fixture.rotationAccounts.max)
  })
})

describe(`lead (#EXP-1735)`, () => {
  for (const c of fixture.lead.optionCases) {
    it(`optionCases: ${c.name}`, () => {
      expect(leadOptions(c.members).map((option) => (typeof option === `string` ? option : option.userId))).toEqual(c.expected)
    })
  }
})

describe(`MCP servers row (#EXP-1793)`, () => {
  for (const c of fixture.mcpValueCases) {
    it(`mcpValueCases: ${c.name}`, () => {
      expect(agentMcpServersValue(c.names)).toBe(c.expected)
    })
  }
})

describe(`#EXP-2079 the Assistant's chat reads the turn's teams (assistant.chatTeams)`, () => {
  for (const c of fixture.assistant.chatTeams.cases) {
    test(c.name, () => {
      expect(assistantChatTeams(c)).toEqual(c.expected)
    })
  }
  for (const c of fixture.assistant.chatTeams.memberCases) {
    test(`members: ${c.name}`, () => {
      expect(assistantChatMembers(c.members).map((m) => m.id)).toEqual(c.expected)
    })
  }
  for (const c of fixture.assistant.chatTeams.deviceCases) {
    test(`devices: ${c.name}`, () => {
      expect(assistantOwnDevices(c)).toBe(c.expected)
    })
  }
})

describe(`repository (#FEED-365)`, () => {
  for (const c of fixture.repository.valueCases) {
    test(c.name, () => expect(agentRepositoryValue(c.repositoryId, c.repositories)).toEqual(c.expected))
  }
})

describe(`triggerFailures (#FEED-365)`, () => {
  for (const c of fixture.triggerFailures.cases) {
    test(c.name, () => expect(nextTriggerFailure(c.entry, c.reason)).toEqual(c.expected))
  }
  for (const c of fixture.triggerFailures.resetCases) {
    test(c.name, () => expect(failureReset(c.entry)).toBe(c.expected))
  }
  test(`the owner's notice`, () => {
    expect(triggerPausedNotice(`Autotax`, `Every day at 09:00`, 3, `no device`)).toEqual({
      title: `Autotax: Every day at 09:00 is paused`,
      body: `It failed 3 times in a row: no device`,
    })
  })
})

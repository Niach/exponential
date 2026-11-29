import { describe, expect, it } from "vitest"
import { plainTeamsPick, removableTeamChips } from "./team-pick"
import fixture from "@exp/domain-contract/fixtures/composer-menu.json"
import searchList from "@exp/domain-contract/fixtures/search-list.json"
import icons from "@exp/icons/icons.json"
import { contract } from "@exp/domain-contract"
import {
  teamsPickValue,
  COMPOSER_FILE_CHOICES,
  COMPOSER_MENU_TEST_IDS,
  composerFileChoiceTestId,
  composerMenuLayout,
  composerMenuRowTestId,
  computerUseOffered,
  computerUseSendKey,
  implementButtonLabel,
  type ComposerMenuConditions,
  type ComposerMenuSurface,
} from "@/components/launch-dialog/composer-menu"

// EXP-1249: the "+" menu layout replays composer-menu.json — the same case
// names the desktop, iOS and Android suites run.

describe(`add-file's phone choices (EXP-1635)`, () => {
  it(`Camera, Photos, File, on concepts that exist`, () => {
    expect(COMPOSER_FILE_CHOICES.map((choice) => choice.label)).toEqual([`Camera`, `Photos`, `File`])
    for (const choice of COMPOSER_FILE_CHOICES) {
      expect(icons.semantic).toHaveProperty(choice.icon)
    }
  })

  it(`each carries its own test id under the row template`, () => {
    expect(composerFileChoiceTestId(`camera`)).toBe(`agent-composer-menu-add-file-camera`)
  })
})

describe(`composerMenuLayout`, () => {
  for (const testCase of fixture.cases) {
    it(testCase.name, () => {
      const layout = composerMenuLayout(
        testCase.surface as ComposerMenuSurface,
        testCase.conditions as Partial<ComposerMenuConditions>
      )
      expect(
        layout.map((entry) => (entry.kind === `separator` ? `-` : entry.id))
      ).toEqual(testCase.expected)
    })
  }

  it(`names every row's glyph by an existing concept`, () => {
    const concepts = new Set(Object.keys(icons.semantic))
    const all = composerMenuLayout(`launch`, {
      temporary: true,
      device: true,
      account: true,
      model: true,
      repositories: true,
      ultracode: true,
      mcp: true,
      mcpPick: true,
      skills: true,
      computerUse: true,
      computerUsePick: true,
      prompts: true,
      assistant: true,
      teams: true,
    })
    expect(all.filter((e) => e.kind !== `separator`)).toHaveLength(
      fixture.rows.filter((r) => r.kind !== `separator`).length
    )
    for (const entry of all) {
      if (entry.kind === `separator`) continue
      expect(concepts.has(entry.icon), entry.icon).toBe(true)
    }
  })

  it(`names the contract's computer-use payload key and cap`, () => {
    expect(contract.codingSession.launchKeys).toContain(
      fixture.computerUse.payloadKey
    )
    expect(fixture.computerUse.cap).toBe(contract.codingSession.computerUseCap)
  })

  it(`spells the row test ids from the fixture template`, () => {
    expect(composerMenuRowTestId(`computer-use`)).toBe(
      `agent-composer-menu-computer-use`
    )
  })
})

describe(`the submenus are the search list`, () => {
  it(`one row height, eight rows visible: the search list's own geometry`, () => {
    expect(fixture.submenuRowHeight).toBe(searchList.row.height)
    expect(fixture.submenuMaxRows).toBe(searchList.maxVisibleRows)
  })

  it(`names the submenu search field's test id`, () => {
    expect(COMPOSER_MENU_TEST_IDS.submenuSearch).toBe(`agent-composer-submenu-search`)
  })

  it(`carries no message-agent row any more (S-3)`, () => {
    expect(fixture.rows.some((r) => `id` in r && r.id === `message-agent`)).toBe(
      false
    )
  })

  it(`carries no suggestion rows and no brand mark any more (EXP-1270)`, () => {
    expect(`suggestions` in fixture).toBe(false)
    expect(`brandMark` in fixture.testIds).toBe(false)
  })
})

describe(`implementButtonLabel`, () => {
  for (const testCase of fixture.implementLabels) {
    it(`${testCase.count} → ${testCase.expected}`, () => {
      expect(implementButtonLabel(testCase.count)).toBe(testCase.expected)
    })
  }
})

describe(`teamsPickValue (#EXP-1715)`, () => {
  for (const testCase of fixture.teamsPick.removableCases) {
    it(`chip ×: ${testCase.name}`, () =>
      expect(removableTeamChips({ kind: testCase.kind, own: testCase.own } as never, testCase.chips)).toEqual(testCase.expected))
  }
  for (const testCase of fixture.teamsPick.plainCases) {
    it(`plain chat: ${testCase.name}`, () => {
      const { shown, scope } = plainTeamsPick(testCase)
      expect({ shown, scope: scope === undefined ? `unchanged` : scope }).toEqual(testCase.expected)
    })
  }
  for (const testCase of fixture.teamsPick.valueCases) {
    it(testCase.name, () => {
      expect(teamsPickValue(testCase.picked, testCase.teams)).toBe(testCase.expected)
    })
  }
})

// #EXP-1899: the Computer use row shows only where the device's switch is on
// and it can drive a screen (composer-menu.json `computerUse.offered`).
describe.each(fixture.computerUse.offered)(`computerUse.offered: $name`, (row) => {
  it(`offered = ${row.offered}`, () => {
    const doctor =
      row.doctorState === null
        ? null
        : {
            checkedAt: `2026-11-17T09:00:00.000Z`,
            items: [{ key: `computer_use`, group: `computer_use`, state: row.doctorState }],
          }
    expect(
      computerUseOffered({
        caps: row.caps,
        doctor,
        launchDefaults: { computerUse: row.launchDefault },
      })
    ).toBe(row.offered)
  })
})

// #FEED-316: the key a send carries (composer-menu.json `computerUse.sendCases`).
describe.each(fixture.computerUse.sendCases)(`computerUse.sendCases: $name`, (row) => {
  it(`carries ${String(row.expected)}`, () => {
    expect(computerUseSendKey(row.target as `temporary` | `agent`, row.offered, row.on, row.seed) ?? null).toBe(row.expected)
  })
})

import { fireEvent, render, screen, within } from "@testing-library/react"
import { describe, expect, it, vi } from "vitest"
import fixture from "@exp/domain-contract/fixtures/work-card.json"
import {
  workCard,
  workCardHold,
  workCardRowsHeight,
  type WorkCard as WorkCardModel,
  type WorkCardInput,
} from "@exp/domain-contract/work-card"

import { WorkCard } from "./work-card"

// EXP-1240: the card only PAINTS the contract's model — every fixture case's
// header, segments and rows land on screen, and a lane names its phase
// position and lane position back to the host.

const cases = fixture.cases as { name: string; input: WorkCardInput }[]
const caseNamed = (name: string): WorkCardModel => {
  const found = cases.find((c) => c.name === name)
  if (!found) throw new Error(name)
  return workCard(found.input)
}

describe(`WorkCard`, () => {
  for (const c of cases) {
    it(`paints: ${c.name}`, () => {
      const card = workCard(c.input)
      render(<WorkCard card={card} onOpenLane={() => {}} onOpenSubagent={() => {}} />)
      const root = screen.getByTestId(fixture.testIds.card)
      expect(root.getAttribute(`data-kind`)).toBe(card.kind)
      expect(root.textContent).toContain(card.name)
      if (card.progress) expect(root.textContent).toContain(card.progress)
      if (card.elapsed) expect(root.textContent).toContain(card.elapsed)
      const segments = root.querySelectorAll(`[data-slot="work-card-segments"] > [data-state]`)
      expect([...segments].map((node) => node.getAttribute(`data-state`))).toEqual(
        card.segments.map((segment) => segment.state)
      )
      const lanes = card.rows.flatMap((row) => (row.type === `phase` ? row.lanes : []))
      expect(screen.queryAllByTestId(fixture.testIds.lane)).toHaveLength(lanes.length)
      expect(screen.queryAllByTestId(fixture.testIds.folded)).toHaveLength(
        card.rows.filter((row) => row.type === `folded`).length
      )
      const more = card.rows.flatMap((row) => (row.type === `phase` && row.more ? [row.more] : []))
      expect(screen.queryAllByTestId(fixture.testIds.more).map((node) => node.textContent)).toEqual(more)
      const reserve = root.querySelector(`[data-slot="work-card-reserve"]`) as HTMLElement | null
      expect(reserve ? Number.parseFloat(reserve.style.height) : 0).toBe(card.reserve)
      // No report text, no token counts.
      expect(root.textContent).not.toMatch(/tokens/)
    })
  }

  it(`a running phase's lane opens with its phase POSITION after the fold`, () => {
    const card = caseNamed(
      `a workflow mid-review folds its finished phases and lists the running phase's lanes`
    )
    const onOpenLane = vi.fn()
    render(<WorkCard card={card} onOpenLane={onOpenLane} />)
    const lanes = screen.getAllByTestId(fixture.testIds.lane)
    fireEvent.click(lanes[3])
    // Contract · Implement · Conformance fold into one row: Review is phase 3.
    expect(onOpenLane).toHaveBeenCalledWith({ phase: 3, lane: 3 })
  })

  it(`the folded row opens the phases the host spelled out, in place`, () => {
    const card = caseNamed(`a completed workflow folds into one row`)
    const onOpenLane = vi.fn()
    render(
      <WorkCard
        card={card}
        onOpenLane={onOpenLane}
        foldedPhases={[
          {
            title: `Alpha`,
            duration: `1h`,
            lanes: [{ label: `a`, model: null, state: `done`, duration: `1h 0m` }],
          },
          {
            title: `Beta`,
            duration: `59m`,
            lanes: [{ label: `b`, model: null, state: `done`, duration: `59m 0s` }],
          },
        ]}
      />
    )
    const folded = screen.getByTestId(fixture.testIds.folded)
    expect(within(folded).queryAllByTestId(fixture.testIds.lane)).toHaveLength(0)
    fireEvent.click(within(folded).getByRole(`button`))
    const lanes = within(folded).getAllByTestId(fixture.testIds.lane)
    expect(lanes.map((lane) => lane.textContent)).toEqual([`a1h 0m`, `b59m 0s`])
    fireEvent.click(lanes[1])
    expect(onOpenLane).toHaveBeenCalledWith({ phase: 1, lane: 0 })
  })

  it(`#EXP-2630 a phase past lanesShown paints its lanes then one muted '+N more' line, no dot`, () => {
    const card = caseNamed(
      `#EXP-2630 a running phase past lanesShown lists its running lanes first and counts the rest`
    )
    const phase = card.rows.find((row) => row.type === `phase` && row.more !== null)
    if (phase?.type !== `phase`) throw new Error(`no capped phase`)
    render(<WorkCard card={card} onOpenLane={() => {}} />)
    const lanes = screen.getAllByTestId(fixture.testIds.lane)
    expect(lanes).toHaveLength(fixture.geometry.lanesShown)
    const more = screen.getByTestId(fixture.testIds.more)
    expect(more.textContent).toBe(phase.more)
    expect(more.className).toContain(`text-muted-foreground`)
    expect(more.querySelector(`[data-state]`)).toBeNull()
    expect(more.style.height).toBe(`${fixture.geometry.lane}px`)
    // The label's x = a lane label's: the indent + the 6px dot + its 8px gap.
    expect(more.style.paddingLeft).toBe(`${fixture.geometry.laneIndent + 14}px`)
    // It sits right under the phase's last lane.
    expect(lanes[lanes.length - 1].nextElementSibling).toBe(more)
  })

  it(`#EXP-2630 a running workflow's reserve is a blank block at the card's bottom`, () => {
    const card = caseNamed(`#EXP-2630 a running workflow keeps the space of the phase it folded`)
    expect(card.reserve).toBeGreaterThan(0)
    render(
      <WorkCard card={card}>
        <div data-testid="extra">warning</div>
      </WorkCard>
    )
    const root = screen.getByTestId(fixture.testIds.card)
    const reserve = root.lastElementChild as HTMLElement
    expect(reserve.getAttribute(`data-slot`)).toBe(`work-card-reserve`)
    expect(reserve.style.height).toBe(`${card.reserve}px`)
    expect(reserve.textContent).toBe(``)
  })

  it(`#EXP-2630 lanes opened under the folded row take from the reserve first`, () => {
    const card = caseNamed(`#EXP-2630 a running workflow keeps the space of the phase it folded`)
    const lane = { label: `a`, model: null, state: `done`, duration: `1m 0s` } as const
    // One phase: its title line + 2 lanes = 3 lane lines.
    const { unmount } = render(
      <WorkCard card={card} foldedPhases={[{ title: `Alpha`, duration: `1m`, lanes: [lane, lane] }]} />
    )
    const reserveHeight = () => {
      const node = screen
        .getByTestId(fixture.testIds.card)
        .querySelector(`[data-slot="work-card-reserve"]`) as HTMLElement | null
      return node ? Number.parseFloat(node.style.height) : 0
    }
    expect(reserveHeight()).toBe(card.reserve)
    const toggle = within(screen.getByTestId(fixture.testIds.folded)).getByRole(`button`)
    fireEvent.click(toggle)
    expect(reserveHeight()).toBe(card.reserve - 3 * fixture.geometry.lane)
    fireEvent.click(toggle)
    expect(reserveHeight()).toBe(card.reserve)
    unmount()
    // More opened than reserved: the block goes, never negative.
    render(
      <WorkCard
        card={card}
        foldedPhases={[{ title: `Alpha`, duration: `1m`, lanes: Array.from({ length: 20 }, () => lane) }]}
      />
    )
    fireEvent.click(within(screen.getByTestId(fixture.testIds.folded)).getByRole(`button`))
    expect(reserveHeight()).toBe(0)
  })

  it(`#EXP-2630 HOLD: two phases running side by side, one folding, keep the card's height`, () => {
    const agent = (index: number, phaseIndex: number, state: string) => ({
      index,
      label: `lane:${index}`,
      phaseIndex,
      model: null,
      state,
      durationMs: state === `done` ? 60_000 : null,
    })
    const input = (first: string): WorkCardInput => ({
      kind: `workflow`,
      name: `side-by-side`,
      status: `running`,
      elapsedMs: 60_000,
      phases: [
        { index: 1, title: `Explore` },
        { index: 2, title: `Verify` },
      ],
      agents: [
        agent(1, 1, first),
        agent(2, 1, first),
        agent(3, 1, first),
        agent(4, 2, `running`),
        agent(5, 2, `running`),
      ],
    })
    const both = workCard(input(`running`))
    const folded = workCard(input(`done`))
    // Both phases list their lanes; after Explore settles it folds.
    expect(both.rows.filter((row) => row.type === `phase` && row.lanes.length > 0)).toHaveLength(2)
    expect(folded.rows[0]?.type).toBe(`folded`)
    const total = (card: WorkCardModel) => {
      const node = screen
        .getByTestId(fixture.testIds.card)
        .querySelector(`[data-slot="work-card-reserve"]`) as HTMLElement | null
      return workCardRowsHeight(card) + (node ? Number.parseFloat(node.style.height) : 0)
    }
    let held = workCardHold(0, both)
    const { rerender } = render(<WorkCard card={both} hold={held} />)
    const before = total(both)
    held = workCardHold(held, folded)
    rerender(<WorkCard card={folded} hold={held} />)
    expect(workCardRowsHeight(folded)).toBeLessThan(before)
    expect(total(folded)).toBe(before)
    // Settled: the hold goes, so does the blank.
    const settled = workCard({ ...input(`done`), status: `completed` } as WorkCardInput)
    held = workCardHold(held, settled)
    expect(held).toBe(0)
    rerender(<WorkCard card={settled} hold={held} />)
    expect(total(settled)).toBe(workCardRowsHeight(settled))
  })

  it(`a subagent card opens its transcript; a task row does nothing`, () => {
    const onOpenSubagent = vi.fn()
    const { unmount } = render(
      <WorkCard card={caseNamed(`a finished subagent`)} onOpenSubagent={onOpenSubagent} />
    )
    fireEvent.click(screen.getByRole(`button`))
    expect(onOpenSubagent).toHaveBeenCalledTimes(1)
    unmount()
    render(<WorkCard card={caseNamed(`a task list shows the task in progress`)} />)
    expect(screen.queryAllByRole(`button`)).toHaveLength(0)
  })

  it(`the host's rows land under the card's own`, () => {
    render(
      <WorkCard card={caseNamed(`a finished subagent`)}>
        <div data-testid="extra">warning</div>
      </WorkCard>
    )
    expect(
      within(screen.getByTestId(fixture.testIds.card)).getByTestId(`extra`)
    ).toBeTruthy()
  })
})

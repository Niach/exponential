import { useMemo } from "react"
import type { NestedNode } from "@exponential_app/eui"
import {
  stepperSteps,
  TEAM_SETUP,
  TEAM_SETUP_COPY,
  type SetupEntry,
  type SetupStep,
} from "@exp/domain-contract/team-setup"
import { useIsMobile } from "@exp/ui"
import { CiSurface } from "@/components/ci/ci-surface"

// #EXP-2277 (team-setup.json PROGRESS): the catalog Stepper over
// `stepper[entry]`, horizontal on web, `Step n of N · label` on phones
// (collapse always). welcome and done are not in it: nothing renders there.
export function SetupStepper({ entry, step }: { entry: SetupEntry; step: SetupStep }) {
  const phone = useIsMobile()
  const steps = stepperSteps(entry)
  const current = steps.indexOf(step)
  const tree = useMemo<NestedNode>(
    () => ({
      id: `team-setup-stepper-node`,
      component: `Stepper`,
      props: {
        steps: steps.map((s) => ({
          label: TEAM_SETUP_COPY.stepLabels[s as keyof typeof TEAM_SETUP_COPY.stepLabels] ?? s,
        })),
        current,
        orientation: `horizontal`,
        collapse: phone ? `always` : `never`,
      },
    }),
    // `steps` is the fixture's array for the entry: stable per entry.
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [entry, current, phone]
  )
  if (current < 0) return null
  return (
    <div data-testid={TEAM_SETUP.testIds.stepper} className="min-w-0 flex-1">
      <CiSurface surfaceId={`team-setup-stepper-${entry}`} tree={tree} />
    </div>
  )
}

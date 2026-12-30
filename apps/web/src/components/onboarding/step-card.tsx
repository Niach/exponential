import { createContext, useContext } from "react"
import { TEAM_SETUP, TEAM_SETUP_COPY } from "@exp/domain-contract/team-setup"
import { Button, conceptIcon, GlassCard } from "@exp/ui"

const BackIcon = conceptIcon(`ui-back`)

const StepTitle = createContext<{ title: string; subtitle?: string }>({ title: `` })

// The frame every form step shares ×4 (#EXP-2277): ONE card (`StepBody`:
// the title, an optional muted line, the fields) with the step's buttons
// (`StepNav`) under it. The welcome, join preview and done steps wear none.
export function StepCard({
  title,
  subtitle,
  testId,
  children,
}: {
  title: string
  subtitle?: string
  /** The capture lanes' anchor (`onboarding-<step>-step`). */
  testId?: string
  children: React.ReactNode
}) {
  return (
    <StepTitle.Provider value={{ title, subtitle }}>
      <div className="flex flex-col gap-4" data-testid={testId}>
        {children}
      </div>
    </StepTitle.Provider>
  )
}

export function StepBody({ children }: { children: React.ReactNode }) {
  const { title, subtitle } = useContext(StepTitle)
  return (
    <GlassCard className="flex flex-col gap-4 p-5 max-md:p-4">
      <div className="space-y-1">
        <h2 className="text-lg font-semibold">{title}</h2>
        {subtitle && <p className="text-sm text-muted-foreground">{subtitle}</p>}
      </div>
      {children}
    </GlassCard>
  )
}

/** #EXP-2277 (team-setup.json): the row under every form step: Back
 *  (ghost, leading, never into a created team), Skip for now (ghost, a
 *  skippable step; the filled secondary where it stands alone, #EXP-2973),
 *  the primary (`onboarding-advance`). */
export function StepNav({
  onBack,
  onSkip,
  busy = false,
  primary,
}: {
  onBack?: () => void
  onSkip?: () => void
  busy?: boolean
  primary: {
    label: string
    onClick?: () => void
    /** A submit button of the step's form instead of a click. */
    submit?: boolean
    disabled?: boolean
  } | null
}) {
  return (
    <div className="flex items-center gap-1">
      {onBack && (
        <Button
          type="button"
          variant="ghost"
          onClick={onBack}
          disabled={busy}
          data-testid={TEAM_SETUP.testIds.back}
        >
          <BackIcon />
          {TEAM_SETUP_COPY.back}
        </Button>
      )}
      <span className="flex-1" />
      {onSkip && (
        <Button
          type="button"
          variant={primary ? `ghost` : `secondary`}
          onClick={onSkip}
          disabled={busy}
          data-testid={TEAM_SETUP.testIds.skip}
        >
          {TEAM_SETUP_COPY.skip}
        </Button>
      )}
      {primary && (
        <Button
          type={primary.submit ? `submit` : `button`}
          onClick={primary.submit ? undefined : primary.onClick}
          pending={busy}
          disabled={primary.disabled}
          data-testid={TEAM_SETUP.testIds.advance}
        >
          {primary.label}
        </Button>
      )}
    </div>
  )
}

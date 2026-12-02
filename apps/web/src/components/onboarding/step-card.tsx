import type { LucideIcon } from "lucide-react"
import { TEAM_SETUP, TEAM_SETUP_COPY } from "@exp/domain-contract/team-setup"
import { Button, conceptIcon, GlassGroup, IconDisc } from "@exp/ui"

const BackIcon = conceptIcon(`ui-back`)

// The wizard card the form steps share (EXP-698 r6 style contract: this is
// the desktop IDE's reference, `onboarding.rs` mirrors the chrome): a primary-
// tinted disc with the step's concept icon, the title, a muted subtitle,
// then the body section. The welcome step does NOT wear it (EXP-1176): it
// opens like the login page, `BrandHeading` over two buttons.
export function StepCard({
  icon: Icon,
  title,
  subtitle,
  testId,
  children,
}: {
  icon: LucideIcon
  title: string
  /** The capture lanes' anchor (`onboarding-<step>-step`). */
  testId?: string
  /** EXP-1196: optional — a step whose body speaks for itself (devices)
   *  wears no explanatory line. */
  subtitle?: string
  children: React.ReactNode
}) {
  return (
    <GlassGroup data-testid={testId}>
      <div className="flex flex-col gap-1.5 p-6 text-center max-md:p-4">
        <IconDisc icon={Icon} className="mx-auto" />
        <h2 className="text-xl font-semibold">{title}</h2>
        {subtitle && <p className="text-sm text-muted-foreground">{subtitle}</p>}
      </div>
      {children}
    </GlassGroup>
  )
}

/** #EXP-2277 (team-setup.json): the row under every form step: Back
 *  (ghost, leading, never into a created team), Skip for now (ghost, a
 *  skippable step), the primary (`onboarding-advance`). */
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
    <div className="flex items-center gap-1 px-6 py-4 max-md:px-4">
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
          variant="ghost"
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

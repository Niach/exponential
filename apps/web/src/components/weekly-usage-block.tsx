// #EXP-2370: THE weekly limit of the Exponential AI account — the usage
// overlay's first section (one SegmentedBar, a slice per model, the legend
// rows and the reset line) and the inline Alert over the composer once the
// week is used up. Everything it draws comes from `weeklyUsageView`
// (weekly-usage.json, fixture-locked ×4); this file only draws it.
import {
  Alert,
  AlertDescription,
  AlertTitle,
  Button,
  conceptIcon,
  SegmentedBar,
  segmentToneClass,
  Tooltip,
  TooltipContent,
  TooltipProvider,
  TooltipTrigger,
} from "@exp/ui"
import {
  WEEKLY_USAGE,
  WEEKLY_USAGE_TEST_IDS,
  type WeeklyUsageView,
} from "@exp/domain-contract/weekly-usage"
import { ROW_CLASS, TITLE_CLASS } from "@/components/context-window-block"
import { SessionAccountSwitchButton } from "@/components/session-account-switch"
import type { SessionRow } from "@/lib/session-tree"
import { cn } from "@/lib/utils"

const WarningIcon = conceptIcon(`ui-warning`)

/** The overlay section: header + headline, the bar, the rows, the reset. */
export function WeeklyUsageBlock({ view, className }: { view: WeeklyUsageView; className?: string }) {
  const details = (
    <div className="flex flex-col gap-0.5 text-xs">
      {view.rows.map((row) => (
        <span key={row.key} className="tabular-nums">
          {row.label} · {row.share}
        </span>
      ))}
      <span className="text-muted-foreground">{view.resets}</span>
    </div>
  )
  return (
    <div
      data-testid={WEEKLY_USAGE_TEST_IDS.section}
      data-blocked={view.blocked ? `true` : undefined}
      className={cn(`space-y-1.5 px-3 py-2.5`, className)}
    >
      <div className="flex items-center gap-2">
        <span className={TITLE_CLASS}>{view.title}</span>
        <span className="min-w-0 flex-1" />
        <span className="shrink-0 tabular-nums text-xs text-foreground">{view.headline}</span>
      </div>
      <TooltipProvider>
        <Tooltip>
          <TooltipTrigger asChild>
            <div className="py-1">
              <SegmentedBar segments={view.bar} data-testid={WEEKLY_USAGE_TEST_IDS.bar} />
            </div>
          </TooltipTrigger>
          <TooltipContent side="top">{details}</TooltipContent>
        </Tooltip>
      </TooltipProvider>
      <div className="flex flex-col">
        {view.rows.map((row) => (
          <div
            key={row.key}
            data-testid={WEEKLY_USAGE_TEST_IDS.row}
            data-key={row.key}
            className={ROW_CLASS}
            title={`${row.label} · ${row.share} · ${view.resets}`}
          >
            <span aria-hidden className={cn(`size-2.5 shrink-0 rounded-[3px]`, segmentToneClass(row.tone))} />
            <span className="min-w-0 truncate">{row.label}</span>
            <span className="ml-auto w-11 shrink-0 text-right font-medium tabular-nums text-foreground">
              {row.share}
            </span>
          </div>
        ))}
      </div>
      <div className="px-1 text-caption text-muted-foreground">{view.resets}</div>
    </div>
  )
}

/** The inline Alert over the composer: blocked on the Exponential AI
 *  account. `upgrade` opens the pricing page until Creem sells it
 *  (#EXP-2286); `ownAccount` is THE session account switch. */
export function WeeklyLimitAlert({
  view,
  session,
}: {
  view: WeeklyUsageView
  session: Pick<SessionRow, `id` | `cli` | `account` | `deviceId` | `userId` | `busy` | `shared`> | null
}) {
  const alert = view.alert
  if (!alert) return null
  return (
    <Alert data-testid={WEEKLY_USAGE_TEST_IDS.alert} className="border-yellow-400/60 bg-glass-card-opaque">
      <WarningIcon className="text-yellow-400" />
      <AlertTitle>{alert.title}</AlertTitle>
      <AlertDescription>
        {alert.detail && <span className="text-muted-foreground">{alert.detail}</span>}
        <div className="mt-1 flex flex-wrap items-center gap-2">
          {alert.actions.map((action, index) =>
            action.id === `upgrade` ? (
              <Button
                key={action.id}
                size="xs"
                variant={index === 0 ? `default` : `outline`}
                asChild
              >
                <a href={WEEKLY_USAGE.upgradeUrl} target="_blank" rel="noreferrer">
                  {action.label}
                </a>
              </Button>
            ) : session ? (
              <SessionAccountSwitchButton
                key={action.id}
                session={session}
                label={action.label}
                variant={index === 0 ? `default` : `outline`}
              />
            ) : null
          )}
        </div>
      </AlertDescription>
    </Alert>
  )
}

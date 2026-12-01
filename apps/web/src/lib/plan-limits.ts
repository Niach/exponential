// The limit table, client-safe (no db import): `billing.ts` enforces it on the
// server, and copy that quotes the limits reads the same numbers instead of
// restating them.
//
// #EXP-2251 (Danny 2026-12-01): there is no paid tier. Every cloud team is
// `free`: unlimited members and widgets, 1 GB storage, 25,000 app records.
// `unlimited` = a self-hosted instance or an admin override
// (teams.comp_tier). Future paid add-ons plug in where `getTeamPlan` resolves
// the limits, never as a new seat or storage tier here.

export type PlanTier = `free` | `unlimited`

export type PlanLimits = {
  // Members a team may hold. Unlimited on every tier since #EXP-2251; kept so
  // older clients reading `billing.teamPlan` keep their shape.
  seats: number
  // Storage budget per team, in megabytes (attachments, session results,
  // hosted repositories and CI logs; see getTeamUsage).
  storageMb: number
  // Feedback-widget configs a team may create. Unlimited since #EXP-2251.
  widgetConfigs: number
  // Widget submissions per hour, aggregated per TEAM: an abuse guard, not a
  // plan feature. Enforced only by the widget submit path on cloud
  // (lib/widget/submit-limit.ts); the per-IP abuse bucket stays global.
  widgetSubmissionsPerHour: number
  // VAPP-122: records an app may keep, counted per TEAM across its apps
  // (every record syncs to every member's clients). One record's data is
  // capped by contract `apps.recordMaxBytes` on every tier.
  appRecords: number
}

// The cloud's one storage budget per team.
export const FREE_STORAGE_MB = 1024
// The cloud's app-record ceiling per team; also the server read window.
export const FREE_APP_RECORDS = 25000

export const PLAN_LIMITS: Record<PlanTier, PlanLimits> = {
  free: {
    seats: Infinity,
    storageMb: FREE_STORAGE_MB,
    widgetConfigs: Infinity,
    widgetSubmissionsPerHour: 60,
    appRecords: FREE_APP_RECORDS,
  },
  unlimited: {
    seats: Infinity,
    storageMb: Infinity,
    widgetConfigs: Infinity,
    widgetSubmissionsPerHour: Infinity,
    appRecords: Infinity,
  },
}

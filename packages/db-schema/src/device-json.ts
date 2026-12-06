import { z } from "zod"

// #EXP-2467: the device row's jsonb schemas, drizzle-free so the client row
// schemas (`rows.ts`) read them without the Drizzle tables. Re-exported by
// `schema.ts`.

/** #FEED-164: a display id's length in Unicode code points, as the device
 * counts it (Rust `chars()`), never UTF-16 units (work-screen.json). */
export const displayIdLength = (id: string): number => [...id].length
/** #FEED-164: a display id, 1..128 code points. */
export const displayIdSchema = z
  .string()
  .refine((id) => displayIdLength(id) >= 1 && displayIdLength(id) <= 128, {
    message: `A display id is 1 to 128 characters.`,
  })
// Every field is `.nullish()`, not `.optional()`: an explicit `null` clears
// a field (EXP-495). `clampLaunchDefaults` strips the nulls; stored copies
// stay null-free.
// Plain `z.object` (strip mode) on purpose — never `.strict()`: an unknown
// key from a newer or older client is dropped, not a reason to 400 the
// register.
export const deviceLaunchDefaultsSchema = z.object({
  defaultAgent: z.string().min(1).max(32).nullish(),
  // EXP-1196: see DeviceLaunchDefaults.computerUse.
  computerUse: z.boolean().nullish(),
  // EXP-1236: see DeviceLaunchDefaults.computerUseModel.
  computerUseModel: z.string().max(32).nullish(),
  // NEW-59 / #FEED-161: see DeviceLaunchDefaults.computerUseDisplayId.
  computerUseDisplayId: displayIdSchema.nullish(),
  // #EXP-2524: see DeviceLaunchDefaults.genuiModel / genuiFallback.
  genuiModel: z.string().max(72).nullish(),
  genuiFallback: z.string().max(32).nullish(),
  agents: z
    .record(
      z.string().min(1).max(32),
      z.object({
        model: z.string().max(64).nullish(),
        effort: z.string().max(64).nullish(),
        // #EXP-1734: old devices may still send subagentModel/threadModel
        // (and pre-S-3 ones planMode); z.object
        // strips them (the settings are gone, every model = opus).
        // EXP-1082 §6: see DeviceAgentLaunchDefaults.autoRotateAccounts.
        autoRotateAccounts: z.boolean().nullish(),
      })
    )
    .refine((agents) => Object.keys(agents).length <= 16)
    .nullish(),
})

// Every field is `.nullish()` for the same reason the launch defaults are
// (EXP-495): a client serializing an absent field as explicit `null` must
// degrade that field, never 400 the whole register and leave the machine
// invisible. Structural bounds only — `clampAgentAccounts`/`clampAgentUsage`
// (lib/trpc/devices.ts) own the vocabulary and the stored copies stay
// null-free.
// EXP-792 (EXP-747 B5): N accounts per agent ride the SAME jsonb value —
// `signedIn`/`email`/`plan`/`checkedAt` stay the ACTIVE profile (old clients
// see exactly the pre-profile payload), `profiles` lists every profile the
// device holds (≤`MAX_AGENT_PROFILES`, exactly its profile dirs; a login is
// named by its email, never a label). No new column: an unknown devices
// column bricks older native sync.
export const deviceAgentProfileSchema = z.object({
  id: z.string().max(64),
  signedIn: z.boolean().nullish(),
  email: z.string().max(320).nullish(),
  plan: z.string().max(64).nullish(),
  active: z.boolean().nullish(),
  checkedAt: z.string().max(64).nullish(),
  // When a sign-in or import last COMMITTED into this profile (ISO).
  lastLoginAt: z.string().max(64).nullish(),
  // EXP-849: a STRING, not a z.enum — a device reporting a health value this
  // build has no name for must lose the field in the clamp, not 400 the
  // whole register (`clampAgentAccounts` owns the vocabulary).
  health: z.string().max(32).nullish(),
  // EXP-849: the device collects no usage for this login (it sits past its
  // own probe cap) — the row is identity-only, and the clients say so rather
  // than rendering an empty bar as "0%".
  unmonitored: z.boolean().nullish(),
  // EXP-1533: the long-lived claude login's expiry (ISO).
  tokenExpiresAt: z.string().max(64).nullish(),
  // EXP-1626: where a persisted login's usage comes from (a STRING, so an
  // unknown value loses the field in the clamp instead of 400ing).
  usageSource: z.string().max(16).nullish(),
  usage: z
    .object({
      fetchedAt: z.string().max(64).nullish(),
      stale: z.boolean().nullish(),
      windows: z
        .array(
          z
            .object({
              key: z.string().max(64).nullish(),
              label: z.string().max(64).nullish(),
              percent: z.number().nullish(),
              resetsAt: z.string().max(64).nullish(),
            })
            .nullish()
        )
        .nullish(),
    })
    .nullish(),
})
/** EXP-849: how many profiles per agent one device may report. A machine
 * reports EVERY login it holds, not just the ones it probes (the ones past
 * the desktop's usage-probe cap `coding::agent_usage::MAX_USAGE_PROFILES`
 * ride along flagged `unmonitored`), so this ceiling has to sit well above
 * that cap — silently dropping profiles here would hide logins the account
 * pickers are supposed to offer. */
export const MAX_AGENT_PROFILES = 24

export const deviceAgentAccountsSchema = z.record(
  z.string(),
  z
    .object({
      signedIn: z.boolean().nullish(),
      email: z.string().max(320).nullish(),
      plan: z.string().max(64).nullish(),
      checkedAt: z.string().max(64).nullish(),
      // EXP-849: see `deviceAgentProfileSchema.health`.
      health: z.string().max(32).nullish(),
      profiles: z.array(deviceAgentProfileSchema.nullish()).nullish(),
      // The install's CLI version (`DeviceAgentAccount.version`).
      version: z.string().max(64).nullish(),
      // EXP-1532: an old device's retired `importable` is stripped (zod
      // objects drop unknown keys).
    })
    .nullish()
)

export const deviceAgentUsageSchema = z.record(
  z.string(),
  z
    .object({
      fetchedAt: z.string().max(64).nullish(),
      stale: z.boolean().nullish(),
      windows: z
        .array(
          z
            .object({
              key: z.string().max(64).nullish(),
              label: z.string().max(64).nullish(),
              percent: z.number().nullish(),
              resetsAt: z.string().max(64).nullish(),
            })
            .nullish()
        )
        .nullish(),
    })
    .nullish()
)

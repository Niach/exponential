// #EXP-2715 (#EXP-1730 phase B): an agent's runner picks (device, CLI,
// login, model) live in `agents.defaults` only; the legacy
// `device_id`/`cli`/`account`/`model` columns are gone. Pure: the browser's
// agent rows read the same object.
import type { AgentDefaults } from "@exp/db-schema/domain"

/** The runner picks as the readers use them: `deviceId` '' = no device
 *  (an app agent's empty slot), like the legacy column. */
export type AgentRunner = {
  deviceId: string
  cli: string | null
  account: string | null
  model: string | null
}

type DefaultsHolder = { defaults?: Partial<AgentDefaults> | null }

/** The runner picks of an agent row. */
export function agentRunner(row: DefaultsHolder | null | undefined): AgentRunner {
  const d = row?.defaults ?? {}
  return {
    deviceId: d.deviceId ?? ``,
    cli: d.cli ?? null,
    account: d.account ?? null,
    model: d.model ?? null,
  }
}

/** `defaults` after a write naming some of the picks (undefined = keep;
 *  `deviceId` '' = none). The floor clients still SEND the legacy fields on
 *  `agents.create` / `agents.update`: they land here. */
export function agentDefaultsWrite(
  current: Partial<AgentDefaults> | null | undefined,
  patch: Partial<{ deviceId: string | null; cli: string | null; account: string | null; model: string | null }>
): AgentDefaults {
  const pick = <K extends keyof AgentDefaults>(key: K): string | null =>
    patch[key] !== undefined ? patch[key] : (current?.[key] ?? null)
  return {
    deviceId: pick(`deviceId`) || null,
    cli: pick(`cli`),
    account: pick(`account`),
    model: pick(`model`),
  }
}

/** The row plus the legacy fields, read from `defaults` (the API answers
 *  them as before #EXP-2715: the floor clients decode them). */
export function withAgentRunner<T extends DefaultsHolder>(row: T): T & AgentRunner {
  return { ...row, ...agentRunner(row) }
}

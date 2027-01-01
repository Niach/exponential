import { afterEach, beforeEach, describe, expect, it, vi } from "vitest"

// Isolate from a real DB: bootstrap-cloud only touches db.execute (custom SQL)
// and db.update().set().where() (admin promotion).
const execute = vi.fn()
const updateWhere = vi.fn()
vi.mock(`@/db/connection`, () => ({
  db: {
    execute: (...args: unknown[]) => execute(...args),
    update: () => ({
      set: () => ({ where: (...args: unknown[]) => updateWhere(...args) }),
    }),
  },
}))
vi.mock(`@/lib/email-enabled`, () => ({ emailEnabled: false }))
// #VAPP-213: the built-in skills' reconcile has its own real-DB test.
vi.mock(`@/lib/skills/builtin`, () => ({ reconcileBuiltinSkills: async () => {} }))
// VAPP-289: the migration has its own real-DB test.
const migrateA2ui10Once = vi.fn()
vi.mock(`@/lib/apps/a2ui10-migrate`, () => ({ migrateA2ui10Once: (...args: unknown[]) => migrateA2ui10Once(...args) }))
const migrateExpress7Once = vi.fn()
vi.mock(`@/lib/apps/express-migrate`, () => ({ migrateExpress7Once: (...args: unknown[]) => migrateExpress7Once(...args) }))
const makeKeysDeferrable = vi.fn()
vi.mock(`@/db/foreign-keys`, () => ({ makeKeysDeferrable: (...args: unknown[]) => makeKeysDeferrable(...args) }))
vi.mock(`@/lib/apps/automations-migrate`, () => ({ migrateAppAutomations: async () => 0 }))
vi.mock(`@/lib/apps/app-agent`, () => ({ backfillAppAgents: async () => 0 }))

// bootstrapCloud memoizes its promise in module state — re-import per test.
async function importModule() {
  vi.resetModules()
  return await import(`@/lib/bootstrap-cloud`)
}

describe(`bootstrap-cloud`, () => {
  beforeEach(() => {
    vi.clearAllMocks()
    execute.mockResolvedValue(undefined)
    updateWhere.mockResolvedValue(undefined)
    makeKeysDeferrable.mockReset().mockResolvedValue(0)
    delete process.env.INITIAL_ADMIN_EMAILS
  })

  afterEach(() => {
    vi.useRealTimers()
    vi.restoreAllMocks()
    delete process.env.INITIAL_ADMIN_EMAILS
    delete process.env.CLOUD_INSTANCE
  })

  it(`propagates a custom-SQL failure instead of swallowing it (REV-18)`, async () => {
    // Every statement in the file is idempotent, so any error is a real one —
    // the old catch-and-warn turned e.g. a missing TRIGGER privilege into a
    // silently trigger-less instance.
    execute.mockRejectedValueOnce(new Error(`permission denied`))
    const mod = await importModule()
    await expect(mod.runBootstrapPass()).rejects.toThrow(
      `applying 0001_triggers.sql failed`
    )
  })

  it(`resolves after one clean pass without logging errors`, async () => {
    const errorSpy = vi.spyOn(console, `error`).mockImplementation(() => {})
    const mod = await importModule()
    await mod.bootstrapCloud()
    // The triggers, then the optional embeddings SQL (#NEW-134).
    expect(execute).toHaveBeenCalledTimes(2)
    expect(errorSpy).not.toHaveBeenCalled()
  })

  it(`applies the embeddings SQL after the triggers and names it when it fails (#NEW-134)`, async () => {
    // The file itself never raises on a Postgres without pgvector (it checks
    // pg_available_extensions and catches its own errors); what reaches here
    // is a real failure (a dropped connection), retried like any other.
    execute.mockResolvedValueOnce(undefined).mockRejectedValueOnce(new Error(`connection reset`))
    const mod = await importModule()
    await expect(mod.runBootstrapPass()).rejects.toThrow(`applying 0002_issue_embeddings.sql failed`)
  })

  it(`retries a failed custom-SQL pass with backoff until it applies cleanly`, async () => {
    vi.useFakeTimers()
    const errorSpy = vi.spyOn(console, `error`).mockImplementation(() => {})
    execute
      .mockRejectedValueOnce(new Error(`connection refused`))
      .mockRejectedValueOnce(new Error(`connection refused`))
      .mockResolvedValue(undefined)
    const mod = await importModule()
    const promise = mod.bootstrapCloud()
    // Attempt 1 fails → 5s backoff, attempt 2 fails → 10s backoff, attempt 3
    // succeeds and the promise finally resolves.
    await vi.advanceTimersByTimeAsync(5_000)
    expect(execute).toHaveBeenCalledTimes(2)
    await vi.advanceTimersByTimeAsync(10_000)
    await promise
    // Two failed first statements, then the clean pass's two files.
    expect(execute).toHaveBeenCalledTimes(4)
    expect(errorSpy).toHaveBeenCalledTimes(2)
  })

  it(`retries when admin promotion fails, re-running the idempotent SQL too`, async () => {
    vi.useFakeTimers()
    vi.spyOn(console, `error`).mockImplementation(() => {})
    process.env.INITIAL_ADMIN_EMAILS = `admin@example.com`
    updateWhere
      .mockRejectedValueOnce(new Error(`pool exhausted`))
      .mockResolvedValue(undefined)
    const mod = await importModule()
    const promise = mod.bootstrapCloud()
    await vi.advanceTimersByTimeAsync(5_000)
    await promise
    // Promotion twice (the failed pass + the clean one), the grant strip once.
    expect(updateWhere).toHaveBeenCalledTimes(3)
    expect(execute).toHaveBeenCalledTimes(4)
  })

  // FEED-159: a deploy that made an action owner-only strips the stored
  // grants on boot (the SQL keeps only GRANTABLE_ACTIONS, in order).
  it(`strips the app grants that are no longer grantable on every pass`, async () => {
    const mod = await importModule()
    await mod.runBootstrapPass()
    expect(updateWhere).toHaveBeenCalledTimes(1)
  })

  // VAPP-289: an operator of the cloud runs the migration, a self-host boot does.
  it(`never migrates at boot on the cloud`, async () => {
    process.env.CLOUD_INSTANCE = `true`
    const mod = await importModule()
    await mod.runBootstrapPass()
    expect(migrateA2ui10Once).not.toHaveBeenCalled()
    expect(migrateExpress7Once).not.toHaveBeenCalled()
  })

  // #VAPP-324: the format 7 flag day migrates a self-hosted instance after the A2UI 1.0 one.
  it(`runs the format 7 migration after the A2UI 1.0 one`, async () => {
    const mod = await importModule()
    await mod.runBootstrapPass()
    expect(migrateA2ui10Once.mock.invocationCallOrder[0]!).toBeLessThan(migrateExpress7Once.mock.invocationCallOrder[0]!)
  })

  it(`runs the A2UI 1.0 migration after the custom SQL, before the grant strip`, async () => {
    const mod = await importModule()
    await mod.runBootstrapPass()
    expect(execute.mock.invocationCallOrder[0]!).toBeLessThan(migrateA2ui10Once.mock.invocationCallOrder[0]!)
    expect(migrateA2ui10Once.mock.invocationCallOrder[0]!).toBeLessThan(updateWhere.mock.invocationCallOrder[0]!)
  })

  it(`retries the foreign keys on their own, never the pass`, async () => {
    vi.useFakeTimers()
    const errorSpy = vi.spyOn(console, `error`).mockImplementation(() => {})
    makeKeysDeferrable.mockRejectedValueOnce(new Error(`busy`)).mockRejectedValueOnce(new Error(`busy`))
    const mod = await importModule()
    await mod.bootstrapCloud()
    await vi.advanceTimersByTimeAsync(5_000)
    expect(makeKeysDeferrable).toHaveBeenCalledTimes(2)
    await vi.advanceTimersByTimeAsync(10_000)
    expect(makeKeysDeferrable).toHaveBeenCalledTimes(3)
    await vi.advanceTimersByTimeAsync(600_000)
    expect(makeKeysDeferrable).toHaveBeenCalledTimes(3)
    expect(errorSpy).toHaveBeenCalledTimes(2)
    // One pass: its two files, once.
    expect(execute).toHaveBeenCalledTimes(2)
  })

  it(`a self-hosted server listens while the foreign keys still wait`, async () => {
    makeKeysDeferrable.mockReturnValue(new Promise(() => {}))
    const mod = await importModule()
    await mod.bootstrapBeforeListen()
    await vi.waitFor(() => expect(makeKeysDeferrable).toHaveBeenCalledTimes(1))
  })

  it(`leaves the foreign keys alone until a pass succeeded`, async () => {
    vi.useFakeTimers()
    vi.spyOn(console, `error`).mockImplementation(() => {})
    execute.mockRejectedValueOnce(new Error(`connection refused`))
    const mod = await importModule()
    const promise = mod.bootstrapCloud()
    await vi.advanceTimersByTimeAsync(1_000)
    expect(makeKeysDeferrable).not.toHaveBeenCalled()
    await vi.advanceTimersByTimeAsync(4_000)
    await promise
    expect(makeKeysDeferrable).toHaveBeenCalledTimes(1)
  })

  it(`returns the same in-flight promise on repeat calls`, async () => {
    const mod = await importModule()
    expect(mod.bootstrapCloud()).toBe(mod.bootstrapCloud())
    await mod.bootstrapCloud()
  })
})

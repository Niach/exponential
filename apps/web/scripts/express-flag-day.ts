/**
 * #VAPP-324: the format 7 flag day's stored-data migration, by hand
 * (docs/spec/apps-flag-day.md). The logic lives in `lib/apps/express-migrate/`.
 * On the cloud only an operator runs it, here; a self-hosted instance runs it
 * once at its first boot. Idempotent; safe beside a live server.
 *
 * Usage (from apps/web; DATABASE_URL = the instance's database, the app's own role):
 *   bun scripts/express-flag-day.ts --report dry.json                 # dry run: one read-only transaction, writes nothing
 *   bun scripts/express-flag-day.ts --apply --report apply.json       # writes
 *   bun scripts/express-flag-day.ts --apply --only <app id|slug>,...  # just these apps
 *   bun scripts/express-flag-day.ts --apply --publish-held <app id|slug>,...
 *   bun scripts/express-flag-day.ts --rollback --report rollback-dry.json     # what a rollback would do
 *   bun scripts/express-flag-day.ts --rollback --apply --report rollback.json # undo (BEFORE redeploying the previous image)
 *
 * Exit 1: a dry run or `--apply` found a failed app (a `held` app is listed,
 * not a failure). A dry run exits 0 otherwise; read its report.
 */
import "@dotenvx/dotenvx/config"
import { writeFileSync } from "node:fs"
import { formatExpress7Report, formatRollbackReport, rollbackExpress7, runExpress7Migration } from "@/lib/apps/express-migrate"
import { connectMigration } from "@/lib/apps/a2ui10-migrate/connect"

function valueOf(args: string[], flag: string): string | undefined {
  const at = args.indexOf(flag)
  if (at < 0) return undefined
  const value = args[at + 1]
  if (!value || value.startsWith(`--`)) throw new Error(`${flag} needs a value`)
  return value
}

const list = (v: string | undefined) => (v ? v.split(`,`).map((s) => s.trim()).filter(Boolean) : undefined)

async function main(): Promise<number> {
  const args = process.argv.slice(2)
  const known = new Set([`--apply`, `--dry-run`, `--report`, `--only`, `--publish-held`, `--rollback`])
  const unknown = args.filter((a) => a.startsWith(`--`) && !known.has(a))
  if (unknown.length) throw new Error(`unknown flag ${unknown.join(`, `)}`)
  const apply = args.includes(`--apply`)
  if (apply && args.includes(`--dry-run`)) throw new Error(`--apply or --dry-run, not both`)
  const url = process.env.DATABASE_URL
  if (!url) throw new Error(`DATABASE_URL is not set`)
  // Its own connection, read-only for a dry run; no server module is loaded.
  const connection = connectMigration(url, { readOnly: !apply })
  const reportPath = valueOf(args, `--report`)
  if (args.includes(`--rollback`)) {
    if (args.includes(`--publish-held`)) throw new Error(`--rollback takes no --publish-held`)
    const rolled = await rollbackExpress7(connection.db as never, { apply, only: list(valueOf(args, `--only`)) }).finally(() => connection.close())
    console.log(formatRollbackReport(rolled))
    if (reportPath) writeFileSync(reportPath, `${JSON.stringify(rolled, null, 2)}\n`)
    return 0
  }
  const report = await runExpress7Migration(connection.db as never, { apply, only: list(valueOf(args, `--only`)), publishHeld: list(valueOf(args, `--publish-held`)) }).finally(() => connection.close())
  console.log(formatExpress7Report(report))
  if (reportPath) writeFileSync(reportPath, `${JSON.stringify(report, null, 2)}\n`)
  return report.ok ? 0 : 1
}

main()
  .then((code) => process.exit(code))
  .catch((error) => {
    console.error(error)
    process.exit(1)
  })

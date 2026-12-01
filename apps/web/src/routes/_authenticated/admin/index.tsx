import { createFileRoute } from "@tanstack/react-router"
import { trpc } from "@/lib/trpc-client"
import { ListEmpty, Meter } from "@exp/ui"
import {
  AdminCard,
  DayBars,
  formatStorageMb,
  platformLabel,
  StatCard,
} from "./-shared"
import { pageTitle } from "@/lib/page-title"

// Spelled out from the tRPC client, not inferred through `Route`: TanStack
// Router's loader-data inference via the route tree gives up (falls to `any`)
// as the tree grows, so the page pins its own type.
type LoaderData = {
  overview: Awaited<ReturnType<typeof trpc.admin.overview.query>>
  platforms: Awaited<ReturnType<typeof trpc.admin.platforms.query>>
}

export const Route = createFileRoute(`/_authenticated/admin/`)({
  head: () => ({
    meta: [{ title: pageTitle(`Overview`, `Admin`) }],
  }),
  loader: async (): Promise<LoaderData> => {
    const [overview, platforms] = await Promise.all([
      trpc.admin.overview.query(),
      trpc.admin.platforms.query(),
    ])
    return { overview, platforms }
  },
  component: AdminOverview,
})

function pct(part: number, whole: number): string {
  if (whole <= 0) return `0%`
  return `${Math.round((part / whole) * 100)}%`
}

function AdminOverview() {
  const { overview, platforms }: LoaderData = Route.useLoaderData()
  const { totals } = overview
  const signupTotal = overview.signupsByDay.reduce((s, r) => s + r.count, 0)
  const wsTotal = overview.teamsByDay.reduce((s, r) => s + r.count, 0)
  const platformMax = Math.max(1, ...platforms.byPlatform.map((p) => p.users))
  const { activation } = overview
  const activationSteps = [
    { label: `Signed up`, users: activation.users },
    { label: `Joined a team`, users: activation.inTeam },
    { label: `Connected GitHub`, users: activation.githubConnected },
    { label: `Team has a repository`, users: activation.teamHasRepo },
    { label: `Registered a device`, users: activation.hasDevice },
    { label: `Started a coding session`, users: activation.startedSession },
  ]

  return (
    <div className="mx-auto max-w-5xl space-y-4 p-4 md:p-6">
      <div>
        <h1 className="text-2xl font-bold">Overview</h1>
        <p className="text-sm text-muted-foreground">
          Instance totals and 30-day growth. Hover a bar for the day’s count.
        </p>
      </div>

      <div className="grid grid-cols-2 gap-3 md:grid-cols-4">
        <StatCard label="Users" value={String(totals.users)} />
        <StatCard label="Teams" value={String(totals.teams)} />
        <StatCard
          label="Issues"
          value={String(totals.issues)}
          hint={`${totals.boards} boards`}
        />
        <StatCard label="Storage" value={formatStorageMb(totals.storageMb)} />
        {/* #EXP-2251: nothing is sold; paid-era Creem subscriptions still
            running show until every one is cancelled. */}
        {(totals.activeSubscriptions ?? 0) > 0 && (
          <StatCard
            label="Legacy subscriptions"
            value={String(totals.activeSubscriptions)}
            hint="paid-era, still running in Creem"
          />
        )}
      </div>

      <div className="grid gap-3 md:grid-cols-2">
        <AdminCard
          title="Signups (last 30 days)"
          description={<>{signupTotal} new {signupTotal === 1 ? `user` : `users`}</>}
        >
          <DayBars rows={overview.signupsByDay} unit="signup" />
        </AdminCard>
        <AdminCard
          title="Teams created (last 30 days)"
          description={<>{wsTotal} new {wsTotal === 1 ? `team` : `teams`}</>}
        >
          <DayBars rows={overview.teamsByDay} unit="team" />
        </AdminCard>
      </div>

      {/* EXP-835: where users stop on the way to their first coding run. */}
      <AdminCard
        title="Activation"
        description="Users who reached each step themselves, as a share of all users. Steps are not strictly nested: a teammate’s GitHub connection lets a member code without connecting."
      >
        <div className="space-y-2">
          {activationSteps.map((step) => (
            <div key={step.label} className="space-y-1">
              <div className="flex items-center justify-between text-xs">
                <span>{step.label}</span>
                <span className="tabular-nums text-muted-foreground">
                  {step.users} ({pct(step.users, activation.users)})
                </span>
              </div>
              <Meter
                className="h-2"
                value={(step.users / Math.max(1, activation.users)) * 100}
              />
            </div>
          ))}
        </div>
      </AdminCard>

      {/* EXP-759: who uses which client. */}
      <div className="grid gap-3 md:grid-cols-2">
        <AdminCard
          title="Platforms"
          description={
            <>
              Users seen per client (any time / last 30 days / last 7 days).{` `}
              {platforms.usersWithAny} of {platforms.usersTotal} users have a
              record; {platforms.multiPlatform} use two or more clients.
            </>
          }
        >
          {platforms.byPlatform.length === 0 ? (
            <ListEmpty>No client activity recorded yet</ListEmpty>
          ) : (
            <div className="space-y-2">
              {platforms.byPlatform.map((row) => (
                <div key={row.platform} className="space-y-1">
                  <div className="flex items-center justify-between text-xs">
                    <span>{platformLabel(row.platform)}</span>
                    <span className="tabular-nums text-muted-foreground">
                      {row.users} · 30d {row.active30d} · 7d {row.active7d}
                    </span>
                  </div>
                  <Meter
                    className="h-2"
                    value={(row.users / platformMax) * 100}
                    title={`${platformLabel(row.platform)}: ${row.users} users (${pct(row.users, platforms.usersTotal)} of all users)`}
                  />
                </div>
              ))}
            </div>
          )}
        </AdminCard>
        <AdminCard
          title="First client used"
          description="The client each user was first seen on. Accounts older than the ledger (Sep 2026) are the migration backfill’s best guess from sessions, devices and push tokens."
        >
          {platforms.firstPlatform.length === 0 ? (
            <ListEmpty>Nothing yet</ListEmpty>
          ) : (
            <div className="space-y-1">
              {platforms.firstPlatform.map((row) => (
                <div
                  key={row.platform}
                  className="flex items-center justify-between text-xs"
                >
                  <span>{platformLabel(row.platform)}</span>
                  <span className="tabular-nums text-muted-foreground">
                    {row.users} ({pct(row.users, platforms.usersWithAny)})
                  </span>
                </div>
              ))}
            </div>
          )}
        </AdminCard>
      </div>
    </div>
  )
}

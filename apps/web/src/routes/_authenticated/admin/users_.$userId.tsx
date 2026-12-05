import { useState } from "react"
import { promptActions, WEB_PROMPTS } from "@/lib/prompts"
import { createFileRoute, Link, useNavigate, useRouter } from "@tanstack/react-router"
import { trpc } from "@/lib/trpc-client"
import { useSession } from "@/hooks/use-session"
import { failedAction, SKIP_ERROR_TOAST } from "@/lib/action-error"
import {
  Pill,
  Button,
  Switch,
  Prompt,
  UserAvatar,
  ListEmpty,
  conceptIcon,
} from "@exp/ui"
import {
  AdminCard,
  EmailDeliveriesTable,
  PlanBadge,
  PlatformPills,
  formatDate,
  formatDateTime,
  formatRelative,
  platformLabel,
} from "./-shared"
import { pageTitle } from "@/lib/page-title"

const ArrowLeft = conceptIcon(`ui-back`)
const Trash2 = conceptIcon(`ui-delete`)

// Spelled out from the tRPC client, not inferred through `Route`: TanStack
// Router's loader-data inference via the route tree gives up (falls to `any`)
// as the tree grows, so the page pins its own type.
type LoaderData = {
  detail: Awaited<ReturnType<typeof trpc.admin.getUserDetail.query>>
}

export const Route = createFileRoute(`/_authenticated/admin/users_/$userId`)({
  loader: async ({ params }): Promise<LoaderData> => {
    const detail = await trpc.admin.getUserDetail.query({
      userId: params.userId,
    })
    return { detail }
  },
  head: ({ loaderData }) => {
    const user = loaderData?.detail.user
    return {
      meta: [
        { title: pageTitle(user?.name || user?.email, `Users`, `Admin`) },
      ],
    }
  },
  component: AdminUserDetail,
})

function AdminUserDetail() {
  const router = useRouter()
  const navigate = useNavigate()
  const { detail }: LoaderData = Route.useLoaderData()
  const { data: session } = useSession()
  const isSelf = session?.user?.id === detail.user.id
  const [busy, setBusy] = useState(false)
  const [confirmDelete, setConfirmDelete] = useState(false)

  const { user } = detail

  const handleToggleAdmin = async (next: boolean) => {
    setBusy(true)
    try {
      await trpc.admin.setUserAdmin.mutate(
        { userId: user.id, isAdmin: next },
        SKIP_ERROR_TOAST
      )
      await router.invalidate()
    } catch (err) {
      failedAction(`update`, `admin access`, err, {
        retry: () => void handleToggleAdmin(next),
      })
    } finally {
      setBusy(false)
    }
  }

  const handleDelete = async () => {
    setBusy(true)
    try {
      await trpc.admin.deleteUser.mutate({ userId: user.id }, SKIP_ERROR_TOAST)
      await navigate({ to: `/admin/users` })
    } catch (err) {
      failedAction(`delete`, `the user`, err)
      setBusy(false)
    }
  }

  const deleteCopy = WEB_PROMPTS.adminDeleteUser(user.email)

  return (
    <div className="mx-auto max-w-5xl space-y-4 p-4 md:p-6">
      <Button asChild variant="ghost" size="sm" className="-ml-2">
        <Link to="/admin/users">
          <ArrowLeft className="h-4 w-4" />
          All users
        </Link>
      </Button>

      <AdminCard contentClassName="flex flex-col gap-4 md:flex-row md:items-center">
        <div className="flex items-center gap-4 min-w-0 flex-1">
          <UserAvatar size={48} className="shrink-0" user={user} />
          <div className="min-w-0">
            <div className="text-lg font-semibold truncate">
              {user.name || user.email}
              {isSelf && (
                <span className="text-muted-foreground font-normal text-sm">
                  {` (you)`}
                </span>
              )}
            </div>
            {/* Name-less accounts show the email as the heading; don't
                repeat it below. */}
            {user.name && user.name !== user.email && (
              <div className="text-sm text-muted-foreground truncate">
                {user.email}
              </div>
            )}
            <div className="mt-1 flex flex-wrap items-center gap-1.5 text-xs text-muted-foreground">
              {user.providers.length === 0 ? (
                <Pill>password</Pill>
              ) : (
                user.providers.map((p) => (
                  <Pill key={p}>{p}</Pill>
                ))
              )}
              <span>joined {formatDate(user.createdAt)}</span>
              <span aria-hidden>·</span>
              <span>
                {detail.createdIssuesCount}{` `}
                {detail.createdIssuesCount === 1 ? `issue` : `issues`} created
              </span>
              {detail.platforms.length > 0 && (
                <>
                  <span aria-hidden>·</span>
                  <PlatformPills
                    platforms={detail.platforms.map((p) => p.platform)}
                  />
                </>
              )}
            </div>
          </div>
        </div>
        <div className="flex items-center gap-4 shrink-0">
          <div className="flex items-center gap-2 text-sm">
            <span className="text-muted-foreground">Admin</span>
            <Switch
              checked={user.isAdmin}
              disabled={busy}
              onCheckedChange={handleToggleAdmin}
            />
          </div>
          <Button
            variant="destructive"
            size="sm"
            disabled={isSelf || busy}
            onClick={() => setConfirmDelete(true)}
          >
            <Trash2 className="h-4 w-4" />
            Delete
          </Button>
        </div>
      </AdminCard>

      <AdminCard
        title="Teams"
        description={
          <>
            {detail.teams.length}{` `}
            {detail.teams.length === 1 ? `membership` : `memberships`}
          </>
        }
      >
        {detail.teams.length === 0 ? (
          <ListEmpty>No memberships</ListEmpty>
        ) : (
          <div className="rounded-md border">
            <div className="hidden md:grid grid-cols-[1fr_90px_110px_120px] items-center gap-3 border-b px-3 py-2 text-xs font-medium text-muted-foreground">
              <div>Team</div>
              <div>Role</div>
              <div>Plan</div>
              <div>Member since</div>
            </div>
            {detail.teams.map((ws) => (
              <div
                key={ws.id}
                className="flex flex-col md:grid md:grid-cols-[1fr_90px_110px_120px] md:items-center gap-1 md:gap-3 border-b px-3 py-2 last:border-b-0"
              >
                <Link
                  to="/admin/teams/$teamId"
                  params={{ teamId: ws.id }}
                  className="min-w-0 hover:underline"
                >
                  <span className="text-sm font-medium truncate block">
                    {ws.name}
                    <span className="text-xs text-muted-foreground font-normal">
                      {` `}/{ws.slug}
                    </span>
                  </span>
                </Link>
                <div>
                  <Pill className="capitalize">{ws.role}</Pill>
                </div>
                <div>
                  <PlanBadge plan={ws.plan} compApplied={ws.compApplied} />
                </div>
                <div className="text-xs text-muted-foreground">
                  {formatDate(ws.memberSince)}
                </div>
              </div>
            ))}
          </div>
        )}
      </AdminCard>

      {/* EXP-835: how far this user got through the GitHub connect flow. */}
      <AdminCard
        title="GitHub"
        description={
          <>
            {detail.github.connected ? `Connected` : `Not connected`}
            {` · `}
            {detail.github.sharedRepos.length}{` `}
            {detail.github.sharedRepos.length === 1 ? `repo` : `repos`} shared
            {` · `}
            {detail.codingSessionCount}{` `}
            {detail.codingSessionCount === 1 ? `coding session` : `coding sessions`}
          </>
        }
        contentClassName="space-y-3 text-xs"
      >
        {!detail.github.connected ? (
          <p className="text-sm text-muted-foreground">
            Never connected a GitHub account.
          </p>
        ) : (
          <p className="text-sm text-muted-foreground">
            GitHub account linked
            {detail.github.connectedAt
              ? ` ${formatDate(detail.github.connectedAt)}`
              : ``}
            .
          </p>
        )}
        {detail.github.sharedRepos.length > 0 && (
          <div className="rounded-md border">
            <div className="grid grid-cols-[1fr_1fr_100px] items-center gap-3 border-b px-3 py-2 font-medium text-muted-foreground">
              <div>Repository</div>
              <div>Team</div>
              <div>Connected</div>
            </div>
            {detail.github.sharedRepos.map((repo) => (
              <div
                key={repo.id}
                className="grid grid-cols-[1fr_1fr_100px] items-center gap-3 border-b px-3 py-2 last:border-b-0"
              >
                <div className="truncate font-medium">
                  {repo.fullName}
                  {repo.archivedAt ? (
                    <span className="font-normal text-muted-foreground">
                      {` `}archived
                    </span>
                  ) : repo.inaccessibleAt ? (
                    <span className="font-normal text-destructive">
                      {` `}inaccessible
                    </span>
                  ) : null}
                </div>
                <Link
                  to="/admin/teams/$teamId"
                  params={{ teamId: repo.teamId }}
                  className="truncate hover:underline"
                >
                  {repo.teamName}
                </Link>
                <div
                  className="text-muted-foreground"
                  title={formatDateTime(repo.createdAt)}
                >
                  {formatDate(repo.createdAt)}
                </div>
              </div>
            ))}
          </div>
        )}
      </AdminCard>

      {/* EXP-759: which clients this user runs, and their registered machines. */}
      <div className="grid gap-4 md:grid-cols-2">
        <AdminCard
          title="Platforms"
          description="Clients seen on authenticated requests, first use first."
        >
          {detail.platforms.length === 0 ? (
            <ListEmpty>No client activity recorded yet</ListEmpty>
          ) : (
            <div className="rounded-md border">
              <div className="grid grid-cols-[90px_1fr_1fr_80px] items-center gap-3 border-b px-3 py-2 text-xs font-medium text-muted-foreground">
                <div>Client</div>
                <div>First seen</div>
                <div>Last seen</div>
                <div>Version</div>
              </div>
              {detail.platforms.map((p) => (
                <div
                  key={p.platform}
                  className="grid grid-cols-[90px_1fr_1fr_80px] items-center gap-3 border-b px-3 py-2 last:border-b-0 text-xs"
                >
                  <div className="font-medium">{platformLabel(p.platform)}</div>
                  <div
                    className="text-muted-foreground"
                    title={formatDateTime(p.firstSeenAt)}
                  >
                    {formatDate(p.firstSeenAt)}
                  </div>
                  <div title={formatDateTime(p.lastSeenAt)}>
                    {formatRelative(p.lastSeenAt)}
                  </div>
                  <div className="text-muted-foreground tabular-nums">
                    {p.lastVersion ?? `—`}
                  </div>
                </div>
              ))}
            </div>
          )}
        </AdminCard>
        <AdminCard title="Devices" description="Registered desktops and CLI daemons.">
          {detail.devices.length === 0 ? (
            <ListEmpty>No devices</ListEmpty>
          ) : (
            <div className="rounded-md border">
              <div className="grid grid-cols-[1fr_70px_80px_70px_80px] items-center gap-3 border-b px-3 py-2 text-xs font-medium text-muted-foreground">
                <div>Device</div>
                <div>Kind</div>
                <div>OS</div>
                <div>Version</div>
                <div>Last seen</div>
              </div>
              {detail.devices.map((d) => (
                <div
                  key={d.id}
                  className="grid grid-cols-[1fr_70px_80px_70px_80px] items-center gap-3 border-b px-3 py-2 last:border-b-0 text-xs"
                >
                  <div className="min-w-0">
                    <div className="truncate font-medium">{d.label}</div>
                    <div className="truncate text-muted-foreground">
                      {d.agents.length > 0 ? d.agents.join(`, `) : `no agents`}
                      {d.sharedTeamIds.length > 0 ? ` · shared` : ``}
                    </div>
                  </div>
                  <div>{d.kind === `server` ? `CLI` : `Desktop`}</div>
                  <div className="text-muted-foreground">{d.platform ?? `—`}</div>
                  <div className="text-muted-foreground tabular-nums">
                    {d.version ?? `—`}
                  </div>
                  <div title={formatDateTime(d.lastSeenAt)}>
                    {formatRelative(d.lastSeenAt)}
                  </div>
                </div>
              ))}
            </div>
          )}
        </AdminCard>
      </div>

      <AdminCard
        title="Sessions"
        description={
          <>
            Latest {detail.sessions.length}{` `}
            {detail.sessions.length === 1 ? `session` : `sessions`}
          </>
        }
      >
        {detail.sessions.length === 0 ? (
          <ListEmpty>No sessions</ListEmpty>
        ) : (
          <div className="rounded-md border overflow-x-auto">
            <div className="min-w-[560px]">
              <div className="grid grid-cols-[120px_140px_130px_1fr] items-center gap-3 border-b px-3 py-2 text-xs font-medium text-muted-foreground">
                <div>Last active</div>
                <div>Signed in</div>
                <div>IP</div>
                <div>User agent</div>
              </div>
              {detail.sessions.map((s) => (
                <div
                  key={s.id}
                  className="grid grid-cols-[120px_140px_130px_1fr] items-center gap-3 border-b px-3 py-2 last:border-b-0 text-xs"
                >
                  <div title={formatDateTime(s.updatedAt)}>
                    {formatRelative(s.updatedAt)}
                  </div>
                  <div className="text-muted-foreground">
                    {formatDateTime(s.createdAt)}
                  </div>
                  <div className="text-muted-foreground truncate">
                    {s.ipAddress || `—`}
                  </div>
                  <div
                    className="text-muted-foreground truncate"
                    title={s.userAgent ?? undefined}
                  >
                    {s.userAgent || `—`}
                  </div>
                </div>
              ))}
            </div>
          </div>
        )}
      </AdminCard>

      <AdminCard
        title="Email deliveries"
        description={<>Latest {detail.emailDeliveries.length} outbound emails to this user</>}
      >
        {detail.emailDeliveries.length === 0 ? (
          <ListEmpty>No emails sent</ListEmpty>
        ) : (
          <EmailDeliveriesTable rows={detail.emailDeliveries} showSubject />
        )}
      </AdminCard>

      <Prompt
        open={confirmDelete}
        onOpenChange={setConfirmDelete}
        busy={busy}
        title={deleteCopy.title}
        body={deleteCopy.body}
        actions={promptActions(deleteCopy, {
          delete: { busy: busy, onSelect: () => handleDelete() },
        })}
      />
    </div>
  )
}

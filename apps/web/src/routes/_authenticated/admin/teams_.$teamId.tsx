import { useState } from "react"
import { deleteTeamPrompt, promptActions, WEB_PROMPTS } from "@/lib/prompts"
import { createFileRoute, Link, useNavigate, useRouter } from "@tanstack/react-router"
import { trpc } from "@/lib/trpc-client"
import { failedAction, SKIP_ERROR_TOAST } from "@/lib/action-error"
import {
  Pill,
  Button,
  Prompt,
  UserAvatar,
  ListEmpty,
  Picker,
  conceptIcon,
} from "@exp/ui"
import {
  issueEventActorFallback,
  issueEventPhrase,
} from "@/lib/issue-event-labels"
import {
  AdminCard,
  EmailDeliveriesTable,
  PlanBadge,
  formatDate,
  formatDateTime,
  formatLimit,
  formatRelative,
  formatStorageMb,
} from "./-shared"
import { pageTitle } from "@/lib/page-title"
import type { NestedNode } from "@exponential_app/eui"
import type { SurfaceActionEvent } from "@exponential_app/eui-react"
import { CiSurface } from "@/components/ci/ci-surface"
import { FREE_STORAGE_MB, MAX_STORAGE_BONUS_GB } from "@/lib/plan-limits"

const ArrowLeft = conceptIcon(`ui-back`)
const Trash2 = conceptIcon(`ui-delete`)

// Spelled out from the tRPC client, not inferred through `Route`: TanStack
// Router's loader-data inference via the route tree gives up (falls to `any`)
// as the tree grows, so the page pins its own type.
type LoaderData = {
  detail: Awaited<ReturnType<typeof trpc.admin.getTeamDetail.query>>
}

export const Route = createFileRoute(
  `/_authenticated/admin/teams_/$teamId`
)({
  loader: async ({ params }): Promise<LoaderData> => {
    const detail = await trpc.admin.getTeamDetail.query({
      teamId: params.teamId,
    })
    return { detail }
  },
  head: ({ loaderData }) => ({
    meta: [
      { title: pageTitle(loaderData?.detail.team.name, `Teams`, `Admin`) },
    ],
  }),
  component: AdminTeamDetail,
})

type CompChoice = `none` | `unlimited`

// #EXP-2251: the extra free storage an admin grants, in whole GB on top of
// the free 500 MB: the genUI Slider (no web-only control); a release saves.
function storageBonusSlider(storageBonusGb: number): NestedNode {
  return {
    id: `storage-bonus`,
    component: `Slider`,
    props: { label: `Extra free storage (GB)`, min: 0, max: MAX_STORAGE_BONUS_GB, step: 1, value: storageBonusGb },
    on: { change: { event: { name: `storage_bonus` } } },
  }
}

function AdminTeamDetail() {
  const router = useRouter()
  const navigate = useNavigate()
  const { detail }: LoaderData = Route.useLoaderData()
  const [busy, setBusy] = useState(false)
  const [confirmDelete, setConfirmDelete] = useState(false)
  const [pendingComp, setPendingComp] = useState<CompChoice | null>(null)

  const ws = detail.team
  const owners = detail.members.filter((m) => m.role === `owner`)
  // The override is `unlimited` or nothing; anything else reads as none.
  const currentComp: CompChoice = detail.compTier === `unlimited` ? `unlimited` : `none`

  const handleSetComp = async () => {
    if (pendingComp === null) return
    setBusy(true)
    try {
      await trpc.admin.setTeamCompTier.mutate(
        {
          teamId: ws.id,
          compTier: pendingComp === `none` ? null : pendingComp,
        },
        SKIP_ERROR_TOAST
      )
      setPendingComp(null)
      await router.invalidate()
    } catch (err) {
      failedAction(`update`, `the comp tier`, err, {
        retry: () => void handleSetComp(),
      })
    } finally {
      setBusy(false)
    }
  }

  const handleStorageBonus = async (event: SurfaceActionEvent) => {
    const storageBonusGb = Number(event.context.value)
    if (event.name !== `storage_bonus` || !Number.isInteger(storageBonusGb)) return
    if (storageBonusGb === detail.storageBonusGb) return
    try {
      await trpc.admin.setTeamStorageBonus.mutate({ teamId: ws.id, storageBonusGb }, SKIP_ERROR_TOAST)
      await router.invalidate()
    } catch (err) {
      failedAction(`update`, `the extra storage`, err, {
        retry: () => void handleStorageBonus(event),
      })
    }
  }

  const handleDelete = async () => {
    setBusy(true)
    try {
      await trpc.admin.deleteTeam.mutate({ teamId: ws.id }, SKIP_ERROR_TOAST)
      await navigate({ to: `/admin/teams` })
    } catch (err) {
      failedAction(`delete`, `the team`, err)
      setBusy(false)
    }
  }

  const compCopy =
    pendingComp === `none`
      ? WEB_PROMPTS.adminClearCompTier(ws.name)
      : WEB_PROMPTS.adminCompTier(ws.name, pendingComp ?? ``)
  const deleteCopy = deleteTeamPrompt(ws.name)

  return (
    <div className="mx-auto max-w-5xl space-y-4 p-4 md:p-6">
      <Button asChild variant="ghost" size="sm" className="-ml-2">
        <Link to="/admin/teams">
          <ArrowLeft className="h-4 w-4" />
          All teams
        </Link>
      </Button>

      {/* Header */}
      <AdminCard
        contentClassName="flex flex-col gap-2 md:flex-row md:items-center md:justify-between"
      >
        <div className="min-w-0">
          <div className="flex items-center gap-2">
            <h1 className="text-lg font-semibold truncate">{ws.name}</h1>
            <PlanBadge plan={detail.plan} compApplied={detail.compApplied} />
          </div>
          <div className="text-sm text-muted-foreground">
            /{ws.slug} · created {formatDate(ws.createdAt)}
          </div>
        </div>
        <div className="flex flex-wrap gap-1 shrink-0">
          {owners.length === 0 ? (
            <span className="text-xs text-muted-foreground">No owners</span>
          ) : (
            owners.map((o) => (
              <Pill
                key={o.userId}
                className="max-w-[180px] truncate"
                title={o.email}
              >
                {o.name || o.email}
              </Pill>
            ))
          )}
        </div>
      </AdminCard>

      <div className="grid gap-4 md:grid-cols-2">
        {/* Plan (#EXP-2251): the cloud is free; the one admin control is
            the `unlimited` override that lifts every limit. */}
        <AdminCard
          title="Plan"
          description={
            <>
              {detail.compApplied
                ? `The admin override lifts every limit.`
                : `The free cloud plan.`}
            </>
          }
          contentClassName="space-y-3"
        >
          <div className="flex items-center justify-between text-sm">
            <span className="text-muted-foreground">Effective plan</span>
            <PlanBadge plan={detail.plan} compApplied={detail.compApplied} />
          </div>
          <div className="flex items-center justify-between gap-3">
            <div className="text-sm text-muted-foreground">Override</div>
            <div className="w-[160px]">
              <Picker<CompChoice>
                mode="single"
                items={[
                  { value: `none`, label: `None` },
                  { value: `unlimited`, label: `Unlimited` },
                ]}
                value={currentComp}
                onChange={(value) => {
                  if (value !== currentComp) setPendingComp(value)
                }}
                triggerVariant="field"
                mobileTitle="Override"
              />
            </div>
          </div>
        </AdminCard>

        {/* Storage (#EXP-2251): the free 500 MB plus the GB granted here. */}
        <AdminCard
          title="Storage"
          description={`${formatStorageMb(FREE_STORAGE_MB)} free plus the extra GB granted here.`}
          contentClassName="space-y-3"
        >
          <CiSurface
            surfaceId={`admin-storage-bonus-${ws.id}`}
            tree={storageBonusSlider(detail.storageBonusGb)}
            onAction={(event) => void handleStorageBonus(event)}
          />
          <div className="flex items-center justify-between text-sm">
            <span className="text-muted-foreground">Budget</span>
            <span className="tabular-nums">
              {formatStorageMb(detail.usage.storageMb)} /{` `}
              {formatStorageMb(detail.limits.storageMb)}
            </span>
          </div>
        </AdminCard>

        {/* Usage */}
        <AdminCard title="Usage" description="Against the effective plan's limits.">
          <div className="space-y-2 text-sm">
            <div className="flex justify-between">
              <span className="text-muted-foreground">Members</span>
              <span className="tabular-nums">{detail.usage.members}</span>
            </div>
            <div className="flex justify-between">
              <span className="text-muted-foreground">Storage</span>
              <span className="tabular-nums">
                {formatStorageMb(detail.usage.storageMb)} /{` `}
                {formatStorageMb(detail.limits.storageMb)}
              </span>
            </div>
            <div className="flex justify-between">
              <span className="text-muted-foreground">Widget configs</span>
              <span className="tabular-nums">
                {detail.usage.widgetConfigs} /{` `}
                {formatLimit(detail.limits.widgetConfigs)}
              </span>
            </div>
            <div className="flex justify-between">
              <span className="text-muted-foreground">Boards</span>
              <span className="tabular-nums">{detail.boards.length}</span>
            </div>
            <div className="flex justify-between">
              <span className="text-muted-foreground">Issues</span>
              <span className="tabular-nums">{detail.issueCount}</span>
            </div>
          </div>
        </AdminCard>
      </div>

      {/* Members */}
      <AdminCard
        title="Members"
        description={
          <>
            {detail.members.length}{` `}
            {detail.members.length === 1 ? `member` : `members`} (including
            agent users)
          </>
        }
      >
        <div className="rounded-md border">
          <div className="hidden md:grid grid-cols-[1fr_90px_120px_120px] items-center gap-3 border-b px-3 py-2 text-xs font-medium text-muted-foreground">
            <div>Member</div>
            <div>Role</div>
            <div>Last active</div>
            <div>Member since</div>
          </div>
          {detail.members.map((m) => (
            <div
              key={m.userId}
              className="flex flex-col md:grid md:grid-cols-[1fr_90px_120px_120px] md:items-center gap-1 md:gap-3 border-b px-3 py-2 last:border-b-0"
            >
              <Link
                to="/admin/users/$userId"
                params={{ userId: m.userId }}
                className="flex items-center gap-2 min-w-0 group"
              >
                <UserAvatar
                  size={24}
                  className="shrink-0"
                  user={{ id: m.userId, name: m.name, email: m.email, image: m.image }}
                />
                <span className="text-sm truncate group-hover:underline">
                  {m.name || m.email}
                </span>
              </Link>
              <div>
                <Pill className="capitalize">{m.role}</Pill>
              </div>
              <div
                className="text-xs text-muted-foreground"
                title={formatDateTime(m.lastActiveAt)}
              >
                {formatRelative(m.lastActiveAt)}
              </div>
              <div className="text-xs text-muted-foreground">
                {formatDate(m.memberSince)}
              </div>
            </div>
          ))}
        </div>
      </AdminCard>

      {/* Boards */}
      <AdminCard
        title="Boards"
        description={
          <>
            {detail.boards.length}{` `}
            {detail.boards.length === 1 ? `board` : `boards`}
          </>
        }
      >
        {detail.boards.length === 0 ? (
          <ListEmpty>No boards</ListEmpty>
        ) : (
          <div className="rounded-md border">
            <div className="hidden md:grid grid-cols-[1fr_80px_120px] items-center gap-3 border-b px-3 py-2 text-xs font-medium text-muted-foreground">
              <div>Board</div>
              <div>Issues</div>
              <div>Created</div>
            </div>
            {detail.boards.map((p) => (
              <div
                key={p.id}
                className="flex flex-col md:grid md:grid-cols-[1fr_80px_120px] md:items-center gap-1 md:gap-3 border-b px-3 py-2 last:border-b-0"
              >
                <div className="min-w-0 flex items-center gap-2">
                  <span className="text-sm font-medium truncate">
                    {p.name}
                  </span>
                  <span className="text-xs text-muted-foreground truncate">
                    /{p.slug}
                  </span>
                  {p.deletedAt && (
                    <Pill className="shrink-0 text-destructive">
                      pending deletion
                    </Pill>
                  )}
                </div>
                <div className="text-sm tabular-nums">{p.issueCount}</div>
                <div className="text-xs text-muted-foreground">
                  {formatDate(p.createdAt)}
                </div>
              </div>
            ))}
          </div>
        )}
      </AdminCard>

      {/* Activity */}
      <AdminCard
        title="Recent activity"
        description={<>Latest {detail.events.length} issue events</>}
      >
        {detail.events.length === 0 ? (
          <ListEmpty>No activity yet</ListEmpty>
        ) : (
          <div className="space-y-1">
            {detail.events.map((e) => (
              <div
                key={e.id}
                className="flex items-baseline gap-2 text-xs text-muted-foreground"
              >
                <span
                  className="shrink-0 tabular-nums"
                  title={formatDateTime(e.createdAt)}
                >
                  {formatRelative(e.createdAt)}
                </span>
                <span className="truncate">
                  <span className="font-medium text-foreground">
                    {e.actorName ||
                      e.actorEmail ||
                      issueEventActorFallback(
                        (e.payload ?? null) as Record<string, unknown> | null
                      )}
                  </span>
                  {` `}
                  {issueEventPhrase(
                    e.type,
                    (e.payload ?? null) as Record<string, unknown> | null
                  )}
                  {` on `}
                  <span className="font-medium text-foreground">
                    {e.issueIdentifier}
                  </span>
                  {` · `}
                  {e.issueTitle}
                </span>
              </div>
            ))}
          </div>
        )}
      </AdminCard>

      {/* Email deliveries */}
      <AdminCard
        title="Email deliveries"
        description={
          <>
            Latest {detail.emailDeliveries.length} emails to members or about
            this team's issues
          </>
        }
      >
        {detail.emailDeliveries.length === 0 ? (
          <ListEmpty>No emails sent</ListEmpty>
        ) : (
          <EmailDeliveriesTable rows={detail.emailDeliveries} showSubject />
        )}
      </AdminCard>

      {/* Danger zone */}
      <AdminCard
        title="Danger zone"
        titleClassName="text-destructive"
        description={
          <>
            Deleting a team cascades to all boards, issues, comments,
            and attachments.
            {detail.subscription && !detail.subscription.cancelAtPeriodEnd
              ? ` This team still has a paid-era subscription. Cancel it in the Creem dashboard first; the delete is refused until then.`
              : ``}
          </>
        }
        className="border-destructive/50"
      >
        <Button
          variant="destructive"
          size="sm"
          disabled={busy}
          onClick={() => setConfirmDelete(true)}
        >
          <Trash2 className="h-4 w-4" />
          Delete team
        </Button>
      </AdminCard>

      {/* Comp-tier confirm */}
      <Prompt
        open={pendingComp !== null}
        onOpenChange={(open) => !open && setPendingComp(null)}
        busy={busy}
        title={compCopy.title}
        body={compCopy.body}
        actions={promptActions(compCopy, {
          [pendingComp === `none` ? `clear` : `comp`]: {
            busy,
            onSelect: () => handleSetComp(),
          },
        })}
      />

      {/* Delete confirm */}
      <Prompt
        open={confirmDelete}
        onOpenChange={setConfirmDelete}
        busy={busy}
        title={deleteCopy.title}
        body={deleteCopy.body}
        actions={promptActions(deleteCopy, {
          delete: { busy, onSelect: () => handleDelete() },
        })}
      />
    </div>
  )
}

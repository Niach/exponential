import { useCallback, useEffect, useMemo, useState } from "react"
import { deleteFilePrompt, promptActions, WEB_PROMPTS } from "@/lib/prompts"
import { Link } from "@tanstack/react-router"
import { useLiveQuery } from "@tanstack/react-db"
import type { Issue, Team } from "@/db/schema"
import { issueCollection } from "@/lib/collections"
import { trpc } from "@/lib/trpc-client"
import { failedAction, SKIP_ERROR_TOAST } from "@/lib/action-error"
import { Empty } from "@/components/empty"
import { useBillingPlan, invalidateBillingCache } from "@/hooks/use-billing"
import { useTeamBoards, useTeamUsers } from "@/hooks/use-team-data"
import {
  formatAttachmentSize,
  getAttachmentIcon,
  isMarkdownAttachment,
} from "@/lib/attachment-files"
import { AttachmentMarkdownPreviewDialog } from "@/components/attachment-markdown-preview"
import { buildAttachmentPosterUrl } from "@/lib/storage/issue-attachments"
import { formatDuration } from "@/lib/storage/video-metadata"
import { formatStorage, STORAGE_MORE_SOON, UsageBar } from "@/components/team/usage-bar"
import { formatStorageBytes, type StorageBreakdown } from "@/lib/storage-usage"
import {
  ImagePreviewDialog,
  Pill,
  Button,
  GlassSectionHeader,
  ListRow,
  SETTINGS_LIST_CLASS,
  Prompt,
  SkeletonRows,
  conceptIcon,
  toast,
} from "@exp/ui"

const Trash2 = conceptIcon(`ui-delete`)

const CleanIcon = conceptIcon(`ui-clean`)

type StorageList = Awaited<
  ReturnType<typeof trpc.attachments.listForTeam.query>
>
type StorageRow = StorageList[`attachments`][number]

function formatDate(value: Date | string) {
  return new Date(value).toLocaleDateString(undefined, {
    year: `numeric`,
    month: `short`,
    day: `numeric`,
  })
}

function StorageParts({ storage }: { storage: StorageBreakdown }) {
  const repos = storage.repos.filter(
    (repo) => repo.packBytes + repo.bundleBytes > 0
  )
  return (
    <div className="space-y-0.5 text-xs text-muted-foreground tabular-nums">
      {repos.map((repo) => (
        <p key={repo.repositoryId}>
          {repo.fullName} · {formatStorageBytes(repo.packBytes + repo.bundleBytes)}
          {repo.bundleBytes > 0 && (
            <>
              {` `}(backup bundles {formatStorageBytes(repo.bundleBytes)}, packs{` `}
              {formatStorageBytes(repo.packBytes)})
            </>
          )}
        </p>
      ))}
      <p>
        Attachments {formatStorageBytes(storage.attachmentsBytes)} · CI logs{` `}
        {formatStorageBytes(storage.ciLogsBytes)}
      </p>
    </div>
  )
}

/**
 * EXP-297 team file manager (web-only): what the team's
 * attachments cost, which images no markdown references any more, per-file
 * delete, and the bulk sweep of unreferenced images.
 */
export function TeamStorageSection({
  team,
  teamSlug,
}: {
  team: Team
  teamSlug: string
}) {
  const [list, setList] = useState<StorageList | null>(null)
  // FEED-79: a failed load = the empty list + a toast with Retry.
  const [loadFailed, setLoadFailed] = useState(false)
  const [pendingDelete, setPendingDelete] = useState<StorageRow | null>(null)
  const [previewRow, setPreviewRow] = useState<StorageRow | null>(null)
  const [deleting, setDeleting] = useState(false)
  const [sweepConfirmOpen, setSweepConfirmOpen] = useState(false)
  const [sweeping, setSweeping] = useState(false)

  const billingPlan = useBillingPlan(team.id)
  const boards = useTeamBoards(team.id)
  const { userMap } = useTeamUsers(team.id)

  const { data: issueRows } = useLiveQuery((query) =>
    query.from({ issues: issueCollection })
  )

  const issuesById = useMemo(
    () => new Map(((issueRows ?? []) as Issue[]).map((row) => [row.id, row])),
    [issueRows]
  )
  const boardSlugById = useMemo(
    () => new Map(boards.map((board) => [board.id, board.slug])),
    [boards]
  )

  const load = useCallback(async (): Promise<void> => {
    try {
      const result = await trpc.attachments.listForTeam.query({
        teamId: team.id,
      })
      setList(result)
      setLoadFailed(false)
    } catch {
      // FEED-79: the list loads on open and re-lists after an action, so a
      // failed load is quiet: the empty state.
      setLoadFailed(true)
    }
  }, [team.id])

  useEffect(() => {
    void load()
  }, [load])

  const rows = list?.attachments ?? []
  const sweepCandidateCount = rows.filter(
    (row) => row.isImage && !row.referenced
  ).length

  const handleDelete = async () => {
    if (!pendingDelete) return
    setDeleting(true)
    try {
      await trpc.attachments.delete.mutate({ id: pendingDelete.id }, SKIP_ERROR_TOAST)
      setPendingDelete(null)
      invalidateBillingCache()
      await load()
      toast.success(`Attachment deleted`)
    } catch (error) {
      failedAction(`delete`, `the attachment`, error)
    } finally {
      setDeleting(false)
    }
  }

  const handleSweep = async () => {
    setSweeping(true)
    try {
      const result = await trpc.attachments.sweepUnreferencedImages.mutate(
        { teamId: team.id },
        SKIP_ERROR_TOAST
      )
      setSweepConfirmOpen(false)
      invalidateBillingCache()
      await load()

      if (result.deletedCount === 0) {
        toast.success(
          result.skippedRecentCount > 0
            ? `Nothing swept. ${result.skippedRecentCount} recent upload${
                result.skippedRecentCount === 1 ? `` : `s`
              } are still inside the 24h grace window.`
            : `Nothing to sweep. Every image is still referenced.`
        )
        return
      }

      toast.success(
        `Swept ${result.deletedCount} image${
          result.deletedCount === 1 ? `` : `s`
        } (${formatAttachmentSize(result.freedBytes)}). Deleted in 30 days.`
      )
    } catch (error) {
      failedAction(`sweep`, `unreferenced images`, error)
    } finally {
      setSweeping(false)
    }
  }

  const deleteCopy = deleteFilePrompt(
    pendingDelete?.filename ?? `this attachment`
  )
  const sweepCopy = WEB_PROMPTS.sweepImages(sweepCandidateCount)

  return (
    <div className="space-y-4">
      <div>
        <GlassSectionHeader
          label="Storage"
          trailing={
            <Pill
              mode="action"
              disabled={sweepCandidateCount === 0 || sweeping}
              onClick={() => setSweepConfirmOpen(true)}
            >
              <CleanIcon />
              Sweep unreferenced images
              {sweepCandidateCount > 0 ? ` (${sweepCandidateCount})` : ``}
            </Pill>
          }
        />
        <div className="space-y-3">
          {/* The cloud's 500 MB per team (attachments + CI logs + hosted
              repos) plus any extra GB an admin granted; an unlimited team
              (self-hosted, override) shows no meter. Paid storage is not
              sold yet (#EXP-2251): the line under the meter says so. */}
          {billingPlan && billingPlan.plan !== `unlimited` && (
            <div className="space-y-1">
              <UsageBar
                label="Storage used"
                current={billingPlan.usage.storageMb}
                max={billingPlan.limits.storageMb}
                formatValue={formatStorage}
              />
              {/* #EXP-2785: what the use is made of, per repository with
                  its backup bundles apart. */}
              {billingPlan.usage.storage && (
                <StorageParts storage={billingPlan.usage.storage} />
              )}
              <p className="text-xs text-muted-foreground">{STORAGE_MORE_SOON}</p>
            </div>
          )}
          {list && (
            <p className="text-sm text-muted-foreground">
              {rows.length} attachment{rows.length === 1 ? `` : `s`} ·{` `}
              {formatAttachmentSize(list.totalBytes)}
              {/* EXP-878/EXP-2115: drafts, chats, results, icons and swept
                  images have no row here, but they are the team's bytes all the same. */}
              {list.draftBytes > 0 && (
                <>
                  {` `}(incl. {formatAttachmentSize(list.draftBytes)} not
                  listed here)
                </>
              )}
            </p>
          )}
        </div>
      </div>

      <div>
        {!list && !loadFailed ? (
          <SkeletonRows />
        ) : rows.length === 0 ? (
          <Empty id="attachments" />
        ) : (
          // IDE-parity rows (EXP-316) — the old fixed table overflowed the
          // settings column and clipped the status + delete controls.
          // EXP-718: in a wide enough list every cell but the filename is a
          // definite width (the desktop's STORAGE_COL_* ladder), so size/
          // issue/author/date/status stack in straight columns instead of
          // zig-zagging around each row's own content; author and date join
          // as the list widens. In a narrow one the same cells STACK under a
          // full-width filename, so a phone never truncates the name to
          // "imag…" while three trailing chips keep their full width. The
          // thresholds are CONTAINER queries on the list: the settings column
          // is ~450px at the `md` viewport (sidebar), so viewport breakpoints
          // overflowed the ladder exactly where the tab strip turns into it.
          <ul className={`@container ${SETTINGS_LIST_CLASS}`}>
            {rows.map((row) => {
              const Icon = getAttachmentIcon(row.contentType)
              // EXP-878: draft-owned rows carry no issue.
              const issue = row.issueId
                ? issuesById.get(row.issueId)
                : undefined
              const boardSlug = issue
                ? boardSlugById.get(issue.boardId)
                : undefined
              const uploader = row.uploaderId
                ? userMap.get(row.uploaderId)
                : undefined
              // EXP-824: clips preview in the same lightbox as images.
              // EXP-955: markdown files preview through the renderer.
              const isMarkdown = isMarkdownAttachment(
                row.contentType,
                row.filename
              )
              const previewable =
                row.isImage || row.isVideo || row.isAudio || isMarkdown

              return (
                <ListRow
                  key={row.id}
                  asChild
                  className="min-w-0 gap-2 px-3 py-2"
                >
                  <li>
                    <Icon className="size-4 shrink-0 text-muted-foreground" />
                    {/* Stacked when narrow; `@lg:contents` flattens the stack
                        so the cells become the row's own flex items. */}
                    <div className="flex min-w-0 flex-1 flex-col gap-1 @lg:contents">
                      {previewable ? (
                        <button
                          type="button"
                          className="min-w-0 cursor-pointer truncate text-left text-sm hover:underline @lg:flex-1"
                          title={`Preview ${row.filename}`}
                          onClick={() => setPreviewRow(row)}
                        >
                          {row.filename}
                        </button>
                      ) : (
                        <span
                          className="min-w-0 truncate text-sm @lg:flex-1"
                          title={row.filename}
                        >
                          {row.filename}
                        </span>
                      )}
                      <div className="flex min-w-0 flex-wrap items-center gap-x-2 gap-y-1 text-xs text-muted-foreground @lg:contents">
                        <span className="shrink-0 tabular-nums @lg:w-20">
                          {formatAttachmentSize(row.sizeBytes)}
                        </span>
                        {typeof row.durationMs === `number` &&
                        row.durationMs > 0 ? (
                          <span className="shrink-0 tabular-nums @lg:w-14">
                            {formatDuration(row.durationMs)}
                          </span>
                        ) : null}
                        <span className="flex shrink-0 @lg:w-24">
                          {issue && boardSlug ? (
                            <Pill mode="action" asChild className="font-mono">
                              <Link
                                to="/t/$teamSlug/boards/$boardSlug/issues/$issueIdentifier"
                                params={{
                                  teamSlug,
                                  boardSlug,
                                  issueIdentifier: issue.identifier,
                                }}
                                title={issue.title}
                              >
                                #{issue.identifier}
                              </Link>
                            </Pill>
                          ) : (
                            <span className="@max-lg:hidden">—</span>
                          )}
                        </span>
                        <span className="min-w-0 truncate @lg:hidden @lg:w-28 @2xl:inline">
                          {uploader?.name || uploader?.email || `—`}
                        </span>
                        <span className="shrink-0 whitespace-nowrap @lg:hidden @lg:w-24 @3xl:inline">
                          {formatDate(row.createdAt)}
                        </span>
                        <span className="flex shrink-0 @lg:w-26">
                          {!row.isImage && !row.isVideo && !row.isAudio ? (
                            <Pill>File</Pill>
                          ) : row.referenced ? (
                            <Pill>In use</Pill>
                          ) : (
                            <Pill>Unreferenced</Pill>
                          )}
                        </span>
                      </div>
                    </div>
                    <Button
                      variant="ghost"
                      size="icon-sm"
                      className="shrink-0 hover:text-destructive"
                      aria-label={`Delete ${row.filename}`}
                      onClick={() => setPendingDelete(row)}
                    >
                      <Trash2 />
                    </Button>
                  </li>
                </ListRow>
              )
            })}
          </ul>
        )}
      </div>

      {previewRow &&
        isMarkdownAttachment(previewRow.contentType, previewRow.filename) && (
          <AttachmentMarkdownPreviewDialog
            open
            onOpenChange={(open) => {
              if (!open) setPreviewRow(null)
            }}
            attachment={{
              id: previewRow.id,
              url: `/api/attachments/${previewRow.id}`,
              filename: previewRow.filename,
              sizeBytes: previewRow.sizeBytes,
            }}
          />
        )}

      {previewRow &&
        !isMarkdownAttachment(previewRow.contentType, previewRow.filename) && (
        <ImagePreviewDialog
          open
          onOpenChange={(open) => {
            if (!open) setPreviewRow(null)
          }}
          src={`/api/attachments/${previewRow.id}`}
          alt={previewRow.filename}
          label={previewRow.filename}
          kind={
            previewRow.isVideo
              ? `video`
              : previewRow.isAudio
                ? `audio`
                : `image`
          }
          poster={
            previewRow.posterStorageKey
              ? buildAttachmentPosterUrl(previewRow.id)
              : undefined
          }
        />
      )}

      <Prompt
        open={pendingDelete !== null}
        onOpenChange={(open) => {
          if (!open) setPendingDelete(null)
        }}
        busy={deleting}
        title={deleteCopy.title}
        body={deleteCopy.body}
        actions={promptActions(deleteCopy, {
          delete: { busy: deleting, onSelect: handleDelete },
        })}
      />

      <Prompt
        open={sweepConfirmOpen}
        onOpenChange={setSweepConfirmOpen}
        busy={sweeping}
        title={sweepCopy.title}
        body={sweepCopy.body}
        actions={promptActions(sweepCopy, {
          delete: { busy: sweeping, onSelect: handleSweep },
        })}
      />
    </div>
  )
}

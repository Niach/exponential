// #EXP-1616: the production EcodeHost behind `ecodeForge`. Refs are
// `repo_refs` rows (CAS, `git-store.ts`); PRs are `pull_requests` rows of
// the ecode repo; the bus is pr-sync's writers, the same ones GitHub's
// webhooks call (so issue status, wake-ups, the `pr.*` events and the merge
// train behave exactly as with GitHub); git jobs go to a team device
// (`jobs.ts`); a landing queues the bundle backup, every ref move the
// mirror push (#EXP-2176, `sync.ts`).
import { and, eq, sql } from "drizzle-orm"
import type { TrainCheck } from "@exp/domain-contract/merge-train"
import { db } from "@/db/connection"
import { commitChecks, pullRequests, repositories, type RepositorySync } from "@/db/schema"
import type { ForgeCredentials, ForgeRepo } from "@/lib/ecode/forge"
import type { EcodeEvent, EcodeHost, EcodePr } from "@/lib/ecode/forge-ecode"
import { HEADS, compareAndSwapRefs, listRefs } from "@/lib/ecode/git-store"
import { queueMaintenance, runJob } from "@/lib/ecode/jobs"
import { noteRefChangeLater } from "@/lib/ecode/sync"
import { repoObjects } from "@/lib/ecode/code/object-store"
import { defaultBranchProtected } from "@/lib/ecode/protected-branch"
import { emitEventInTx } from "@/lib/events"

/** #EXP-2866: a landing the server checked and logged (names and ids only). */
export const LANDING_CHECK_EVENT = `repository.landing_check`
/** #EXP-2866: a merge train's composed chain, checked. */
export const COMPOSE_CHECK_EVENT = `repository.compose_check`
import { appBaseUrl } from "@/lib/notification-email-policy"

interface RepoFacts {
  id: string
  teamId: string
  fullName: string
  defaultBranch: string
  providerConfig: Record<string, unknown>
  sync: RepositorySync
}

async function facts(repo: ForgeRepo): Promise<RepoFacts> {
  const [row] = await db
    .select({
      id: repositories.id,
      teamId: repositories.teamId,
      fullName: repositories.fullName,
      defaultBranch: sql<string>`coalesce(${repositories.defaultBranchOverride}, ${repositories.defaultBranch})`,
      providerConfig: repositories.providerConfig,
      sync: repositories.sync,
    })
    .from(repositories)
    .where(eq(repositories.id, repo.id))
    .limit(1)
  if (!row) throw new Error(`repository ${repo.id} not found`)
  return { ...row, providerConfig: (row.providerConfig ?? {}) as Record<string, unknown> }
}

/** `https://<app>/t/<team>/repos/<name>/pulls/<n>`: unique (the PR url key)
 *  and the repo page's own route (`repoFromPrUrl` reads it back). */
export function ecodePullUrl(fullName: string, number: number): string {
  const [team, name] = fullName.split(`/`)
  return `${appBaseUrl()}/t/${team}/repos/${name}/pulls/${number}`
}

async function rowId(repo: ForgeRepo, number: number): Promise<string | null> {
  const [row] = await db
    .select({ id: pullRequests.id })
    .from(pullRequests)
    .where(and(eq(pullRequests.repositoryId, repo.id), eq(pullRequests.number, number)))
    .limit(1)
  return row?.id ?? null
}

export const pgEcodeHost: EcodeHost = {
  async branches(repo) {
    const refs = await listRefs(repo.id)
    const out: Record<string, string> = {}
    for (const [ref, sha] of Object.entries(refs)) if (ref.startsWith(HEADS)) out[ref.slice(HEADS.length)] = sha
    return out
  },

  async moveBranches(repo, moves) {
    const refs = moves.map((m) => `${HEADS}${m.branch}`)
    const moved = await compareAndSwapRefs(
      repo.id,
      moves.map((m, i) => ({ ref: refs[i]!, old: m.expected, new: m.sha }))
    )
    // #EXP-2176: every ref change reaches the mirror (a landing, a deleted
    // or rebased branch; the train's `exp-train/*` never).
    if (moved) noteRefChangeLater(repo.id, refs)
    return moved
  },

  async nextNumber(repo) {
    // Never below a number a row already holds (rows imported from a mirror).
    const [row] = await db
      .update(repositories)
      .set({
        prSequence: sql`greatest(${repositories.prSequence}, (select coalesce(max(${pullRequests.number}), 0) from ${pullRequests} where ${pullRequests.repositoryId} = ${repo.id})) + 1`,
      })
      .where(eq(repositories.id, repo.id))
      .returning({ n: repositories.prSequence })
    return row!.n
  },

  pullUrl: (repo, number) => ecodePullUrl(repo.fullName, number),

  async prs(repo): Promise<EcodePr[]> {
    const rows = await db
      .select({
        number: pullRequests.number,
        url: pullRequests.url,
        head: pullRequests.head,
        base: pullRequests.base,
        title: pullRequests.title,
        body: pullRequests.body,
        state: pullRequests.state,
        headSha: pullRequests.headSha,
        mergedSha: pullRequests.mergedSha,
        createdAt: pullRequests.createdAt,
        mergedAt: pullRequests.mergedAt,
        updatedAt: pullRequests.updatedAt,
      })
      .from(pullRequests)
      .where(eq(pullRequests.repositoryId, repo.id))
    return rows.map((row) => ({ ...row, title: row.title ?? ``, authorLogin: null }))
  },

  async recordOpened(repo, pr) {
    const { teamId } = await facts(repo)
    const { findPrLinkIssueIds, recordPullRequestOpened } = await import(`@/lib/integrations/pr-sync`)
    // The `pr_opened` event: what GitHub's `opened` webhook records (the
    // issues its branch, title and body name). The in-app opener's own
    // record then gives the row its chat (pr-sync's "webhook first" path).
    // #FEED-396: an in-app opener already decided its links (an empty
    // `issueIds` links none, not even the branch's ident).
    const links = pr.issueIds
      ? { teamId, issueIds: pr.issueIds }
      : await findPrLinkIssueIds([teamId], { head: pr.head, title: pr.title, body: pr.body })
    await recordPullRequestOpened({
      teamId,
      rootSessionId: null,
      sessionId: null,
      repositoryId: repo.id,
      repoFullName: repo.fullName,
      number: pr.number,
      url: pr.url,
      title: pr.title,
      head: pr.head,
      base: pr.base,
      draft: pr.draft,
      issueIds: links?.teamId === teamId ? links.issueIds : [],
      actorUserId: null,
    })
    if (pr.body) {
      await db
        .update(pullRequests)
        .set({ body: pr.body })
        .where(and(eq(pullRequests.repositoryId, repo.id), eq(pullRequests.number, pr.number)))
    }
    // #EXP-1617: our CI on the new PR's head (GitHub's `opened` trigger).
    const sha = (await pgEcodeHost.branches(repo))[pr.head]
    if (sha) {
      const { onEcodePullRequestOpened } = await import(`@/lib/ci/triggers`)
      onEcodePullRequestOpened({ repositoryId: repo.id, number: pr.number, head: pr.head, base: pr.base, sha })
    }
  },

  async annotate(repo, number, patch) {
    if (Object.keys(patch).length === 0) return
    await db
      .update(pullRequests)
      .set({ ...patch, updatedAt: new Date() })
      .where(and(eq(pullRequests.repositoryId, repo.id), eq(pullRequests.number, number)))
  },

  async setDraft(repo, number, draft) {
    const id = await rowId(repo, number)
    if (!id) return
    const { applyPullRequestDraft } = await import(`@/lib/integrations/pr-sync`)
    await applyPullRequestDraft({ pullRequestId: id, draft })
  },

  async publish(repo, events: EcodeEvent[], opts) {
    const sync = await import(`@/lib/integrations/pr-sync`)
    for (const event of events) {
      switch (event.kind) {
        case `pr_merged`: {
          const [row] = await db
            .select({ id: pullRequests.id, base: pullRequests.base })
            .from(pullRequests)
            .where(and(eq(pullRequests.repositoryId, repo.id), eq(pullRequests.number, event.number)))
            .limit(1)
          if (!row) break
          await sync.applyPullRequestMerged({ pullRequestId: row.id, mergedAt: new Date(), actorUserId: null, trainLanding: opts?.trainLanding === true })
          // A squash moves the base like GitHub's push webhook would: our CI
          // plans its `push` run there (one the train tested is skipped,
          // #EXP-2192), so an untested landing still gets a run on the base.
          const { onEcodePush } = await import(`@/lib/ci/triggers`)
          onEcodePush({ repositoryId: repo.id, branch: row.base, sha: event.sha })
          break
        }
        case `pr_closed`: {
          const id = await rowId(repo, event.number)
          if (id) await sync.applyPullRequestClosed({ pullRequestId: id })
          break
        }
        case `pr_retargeted`: {
          const id = await rowId(repo, event.number)
          if (id) await sync.applyPullRequestBase({ pullRequestId: id, base: event.to })
          break
        }
        case `pushed`: {
          // GitHub's `push` webhook: the session on that branch gets the credit.
          const { attributePush } = await import(`@/lib/sessions/push-attribution`)
          await attributePush({ repositoryIds: [repo.id], branch: event.branch }).catch(() => null)
          // #EXP-1617: and our CI plans its runs (fire and forget).
          const { onEcodePush } = await import(`@/lib/ci/triggers`)
          onEcodePush({ repositoryId: repo.id, branch: event.branch, sha: event.sha })
          break
        }
        // `pr_opened` was recorded by `recordOpened`.
        default:
          break
      }
    }
  },

  async job(repo, job) {
    const { teamId } = await facts(repo)
    return runJob({ ...repo, teamId }, job)
  },

  // #EXP-2866: checked and logged everywhere; refused only where an owner
  // protects the default branch and the server is set to enforce.
  async landingCheck(repo) {
    const mode = process.env.ECODE_LANDING_CHECK
    if (mode === `off`) return `off`
    if (mode !== `enforce`) return `log`
    const [row] = await db.select({ ciConfig: repositories.ciConfig }).from(repositories).where(eq(repositories.id, repo.id)).limit(1)
    return defaultBranchProtected({ ciConfig: row?.ciConfig ?? null }) ? `enforce` : `log`
  },

  objects(repo) {
    return repoObjects(repo.id)
  },

  async noteLanding(repo, note) {
    const [row] = await db.select({ teamId: repositories.teamId }).from(repositories).where(eq(repositories.id, repo.id)).limit(1)
    const payload = {
      repositoryId: repo.id,
      number: note.number,
      method: note.method,
      sha: note.sha,
      ok: note.check.ok,
      ...(note.check.ok ? { both: note.check.both.slice(0, 50) } : { reason: note.check.reason, paths: note.check.paths ?? [] }),
    }
    if (!note.check.ok) console.error(`[ecode] ${repo.fullName} #${note.number}: landing check failed: ${note.check.reason}`)
    if (row) await db.transaction((tx) => emitEventInTx(tx, { teamId: row.teamId, name: LANDING_CHECK_EVENT, payload, emittedBy: { server: true } }))
  },

  async noteCompose(repo, note) {
    const [row] = await db.select({ teamId: repositories.teamId }).from(repositories).where(eq(repositories.id, repo.id)).limit(1)
    const { check } = note
    const payload = {
      repositoryId: repo.id,
      trainId: note.trainId,
      head: note.head,
      ok: check.ok,
      ...(check.ok ? { both: check.both.slice(0, 50), generated: check.generated.slice(0, 50) } : { reason: check.reason, paths: check.paths ?? [] }),
    }
    if (!check.ok) console.error(`[ecode] ${repo.fullName} train ${note.trainId}: compose check failed: ${check.reason}`)
    if (row) await db.transaction((tx) => emitEventInTx(tx, { teamId: row.teamId, name: COMPOSE_CHECK_EVENT, payload, emittedBy: { server: true } }))
  },

  landed(repo) {
    // A bundle snapshot per landing (best effort; a device runs it when one
    // is online). The mirror push came with the landing's ref move.
    void (async () => {
      await queueMaintenance(await facts(repo), { op: `backup` })
    })().catch((err: unknown) => console.error(`[ecode] queuing the backup of ${repo.fullName} failed`, err))
  },

  async defaultBranch(repo) {
    return (await facts(repo)).defaultBranch
  },

  async requiredChecks(repo) {
    const { providerConfig } = await facts(repo)
    const names = providerConfig.requiredChecks
    return Array.isArray(names) ? names.filter((n): n is string => typeof n === `string`) : []
  },

  async checksAt(repo, sha): Promise<TrainCheck[]> {
    // eCode CI (#EXP-1617) writes commit_checks itself: the rows ARE the truth.
    const rows = await db
      .select({ name: commitChecks.name, status: commitChecks.status, conclusion: commitChecks.conclusion })
      .from(commitChecks)
      .where(and(eq(commitChecks.repositoryId, repo.id), eq(commitChecks.sha, sha)))
    return rows.map((r) => ({ name: r.name, status: r.status, conclusion: r.conclusion }))
  },

  // A repo credential is minted per MEMBER (`repositories.credentials`);
  // the server itself never acts as one.
  async credentials(): Promise<ForgeCredentials | null> {
    return null
  },
}

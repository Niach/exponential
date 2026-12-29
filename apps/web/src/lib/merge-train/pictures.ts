// #EXP-2631 (merge-train.json READINESS `pictures`, Danny 2026-12-08: no UI
// merges without a real picture per platform): the train holds a PR a
// session opened while its diff touches a UI platform that no result
// picture of its opener's sessions shows. `pr open` only warns; `notRun`
// never counts. Entering the wait posts the opener ONE waking line per
// missing set (a session that cannot take a picture is not woken again by
// its own turn ends); the picture's upload is a train edge that releases it.
import { and, desc, eq, sql } from "drizzle-orm"
import { picturesText } from "@exp/domain-contract/merge-train"
import { messages, pullRequests, sessions } from "@/db/schema"
import type { Forge, ForgeRepo } from "@/lib/ecode/forge"
import { loadPrPictures } from "@/lib/pr-pictures"
import { missingPlatformPictures, uiPlatformsOfFiles, withDecidingPatches, type ChangedFile, type UiPlatform } from "@/lib/pr-ui-guard"
import { insertMessage } from "@/lib/sessions/messages"
import type { Tx } from "@/lib/sessions/tx"
import { generateTxId } from "@/lib/trpc"
import { supersedePrMerge } from "@/lib/merge-train/messages"

type PrRow = typeof pullRequests.$inferSelect

const KEPT_MAX = 64
const fileTexts = new Map<string, Promise<string | null>>()
const mergeBases = new Map<string, Promise<string | null>>()

/** An answer about commit shas (immutable), kept for the next passes; a
 *  failed read is asked again. */
function kept(cache: Map<string, Promise<string | null>>, key: string, load: () => Promise<string | null>): Promise<string | null> {
  const hit = cache.get(key)
  if (hit) return hit
  const read = load()
  read.catch(() => cache.delete(key))
  cache.set(key, read)
  if (cache.size > KEPT_MAX) cache.delete(cache.keys().next().value!)
  return read
}

/** The UI platforms the PR changes without a labelled result picture;
 *  none for a PR no session opened or a diff the forge cannot read. */
export async function missingPrPictures(forge: Forge, at: ForgeRepo, pr: PrRow): Promise<UiPlatform[]> {
  if (!pr.rootSessionId) return []
  let files: ChangedFile[]
  try {
    // #EXP-2725: eCode lists no patches; a release bump's few files are
    // read once per sha (the worker asks every pass): the head's at its
    // tip, the base's where the PR branched off (#FEED-418), as the listed
    // files are; the base's tip holds other people's lines too.
    const listed = await forge.files(at, pr.number)
    const tips = new Map<string, Promise<string | null>>()
    // #FEED-389: null = the file is absent there; an unread tip is no answer.
    const tip = async (branch: string) => {
      const sha = await (tips.get(branch) ?? tips.set(branch, forge.readBranch(at, branch)).get(branch)!)
      if (!sha) throw new Error(`${branch} has no readable tip`)
      return sha
    }
    files = await withDecidingPatches(listed, async (path, side) => {
      let sha = await tip(pr.head)
      if (side === `base`) {
        const base = await tip(pr.base)
        const origin = await kept(mergeBases, `${pr.repositoryId}:${base}:${sha}`, () => forge.mergeBase(at, base, sha))
        // No shared history: every line is the PR's own.
        if (!origin) return null
        sha = origin
      }
      return kept(fileTexts, `${pr.repositoryId}:${sha}:${path}`, () => forge.readFile(at, path, sha))
    })
  } catch (err) {
    console.warn(`[merge-train] picture check of #${pr.number} skipped`, err)
    return []
  }
  const platforms = uiPlatformsOfFiles(files)
  if (platforms.length === 0) return []
  const pictures = await loadPrPictures(pr.rootSessionId, pr.sessionId, {
    pullRequestId: pr.id,
    head: pr.head,
    repositoryId: pr.repositoryId,
  })
  return missingPlatformPictures(platforms, pictures)
}

/** The platforms the PR's newest pictures line named (`pr merge` / `pr
 *  get`'s `mergeQueue.missingPictures`); empty when none was posted. */
export async function postedMissingPictures(tx: Pick<Tx, `select`>, pr: Pick<PrRow, `id` | `rootSessionId`>): Promise<string[]> {
  if (!pr.rootSessionId) return []
  const [row] = await tx
    .select({ card: messages.card })
    .from(messages)
    .where(
      and(
        eq(messages.rootId, pr.rootSessionId),
        sql`${messages.card}->>'event' = 'pr_merge'`,
        sql`${messages.card}->>'mergeOutcome' = 'pictures'`,
        sql`${messages.card}->>'pullRequestId' = ${pr.id}`
      )
    )
    .orderBy(desc(messages.createdAt))
    .limit(1)
  const missing = (row?.card as { missingPictures?: unknown } | null)?.missingPictures
  return Array.isArray(missing) ? missing.filter((p): p is string => typeof p === `string`) : []
}

/** Post the opener (else the root) the waking pictures line, once per
 *  missing set. */
export async function postPicturesWait(tx: Tx, pr: PrRow, missing: readonly UiPlatform[]): Promise<void> {
  if ((await postedMissingPictures(tx, pr)).join() === missing.join()) return
  const cols = { id: sessions.id, rootId: sessions.rootId, teamId: sessions.teamId, shared: sessions.shared, userId: sessions.userId, status: sessions.status }
  const row = async (id: string | null) => (id ? ((await tx.select(cols).from(sessions).where(eq(sessions.id, id)).limit(1))[0] ?? null) : null)
  const opener = await row(pr.sessionId)
  const target = opener && opener.status !== `ended` ? opener : await row(pr.rootSessionId)
  if (!target) return
  await generateTxId(tx)
  await supersedePrMerge(tx, target.id, pr.id)
  await insertMessage(tx, target, {
    authorKind: `user`,
    authorId: target.userId,
    body: picturesText(pr.number, missing),
    card: { kind: `event`, event: `pr_merge`, pullRequestId: pr.id, mergeOutcome: `pictures`, missingPictures: [...missing] },
    // An ended root keeps it for display only: never woken.
    consumedAt: target.status === `ended` ? new Date() : null,
  })
}

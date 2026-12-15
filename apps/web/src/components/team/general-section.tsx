import { useEffect, useMemo, useRef, useState } from "react"
import type { Team } from "@/db/schema"
import { contract } from "@exp/domain-contract"
import { FEEDBACK_STATES } from "@exp/domain-contract/feedback-mark"
import { TEAM_ZONE_COPY, TEAM_ZONE_TEST_IDS } from "@exp/domain-contract/team-zone"
import { teamImageUploadPath } from "@exp/domain-contract/team-image"
import contractJson from "@exp/domain-contract/contract"
import { MERGE_TRAIN_COPY, MERGE_TRAIN_TEST_IDS } from "@exp/domain-contract/merge-train"
import { teamMergeModeValues, type TeamMergeModeValue as TeamMergeMode } from "@exp/db-schema/domain"
import {
  Button,
  FEEDBACK_ERRORS,
  FieldError,
  GlassGroup,
  GlassInputRow,
  GlassSectionHeader,
  InlineStatus,
  Picker,
  SkeletonRows,
  TeamImageRow,
  Textarea,
} from "@exp/ui"
import { relativeTime } from "@/components/comment-rows/format"
import { failedAction, SKIP_ERROR_TOAST } from "@/lib/action-error"
import {
  onTeamPromptSave,
  queueTeamPromptSave,
  registerTeamPromptDraft,
  teamPromptSaving,
} from "@/lib/team-prompt-saves"
import { trpc } from "@/lib/trpc-client"
import { TRPCClientError } from "@trpc/client"
import { useRouter } from "@tanstack/react-router"
import { RENAMES_COPY, SLUG_MAX, slugDraft, validSlug } from "@exp/domain-contract/renames"

/** EXP-1025: the team prompt's cap in UTF-8 bytes (the contract's; the
 *  server refuses more). Shown as the counter's denominator. */
export const TEAM_PROMPT_MAX_BYTES = contract.team.agentPromptMaxBytes

/** EXP-1025: the editor's copy, byte-identical on the IDE
 *  (`settings/team_general.rs`). EXP-1054: one short placeholder, no helper
 *  paragraph under the field — the counter is the footer. */
export const TEAM_PROMPT_TITLE = `Team prompt`
export const TEAM_PROMPT_PLACEHOLDER = `Rules every coding session of this team follows, as markdown.`

/** `12.3k` / `840` — the counter's short form. */
export function formatByteCount(bytes: number): string {
  if (bytes < 1000) return `${bytes}`
  return `${(bytes / 1024).toFixed(1)}k`
}

/** UTF-8 bytes — what the context pays for, and what the server counts. */
export function utf8ByteLength(text: string): number {
  return new TextEncoder().encode(text).byteLength
}

/** EXP-1025: the rough token readout beside the byte counter — the same
 *  chars÷4 estimate the context layout will draw (follow-up), labelled ≈ so
 *  nobody reads it as a measurement. */
export function approxTokens(bytes: number): string {
  const tokens = Math.round(bytes / 4)
  return tokens < 1000 ? `≈${tokens} tokens` : `≈${(tokens / 1000).toFixed(1)}k tokens`
}

/** #EXP-1645 (team-image.json): the General row: the mark, Upload, Remove. */
function TeamImageSetting({ team }: { team: Team }) {
  const [busy, setBusy] = useState(false)
  const upload = async (file: File) => {
    setBusy(true)
    try {
      const body = new FormData()
      body.append(`file`, file)
      const response = await fetch(teamImageUploadPath(team.id), {
        method: `POST`,
        body,
        credentials: `same-origin`,
      })
      if (!response.ok) {
        const result = (await response.json().catch(() => null)) as { error?: string } | null
        throw new Error(result?.error ?? `Upload failed`)
      }
    } catch (e) {
      failedAction(`upload`, `the team image`, e, { retry: () => void upload(file) })
    } finally {
      setBusy(false)
    }
  }
  const remove = async () => {
    setBusy(true)
    try {
      await trpc.teams.update.mutate({ teamId: team.id, iconUrl: null }, SKIP_ERROR_TOAST)
    } catch (e) {
      failedAction(`remove`, `the team image`, e, { retry: () => void remove() })
    } finally {
      setBusy(false)
    }
  }
  return (
    <TeamImageRow
      iconUrl={team.iconUrl}
      busy={busy}
      onUpload={(file) => void upload(file)}
      onRemove={() => void remove()}
    />
  )
}

// Team visibility is deliberately NOT configurable: every team is
// member-only (EXP-180), so this section is just the name.
export function TeamGeneralSection({ team }: { team: Team }) {
  const [name, setName] = useState(team.name)
  const [saving, setSaving] = useState(false)
  const router = useRouter()

  useEffect(() => {
    setName(team.name)
  }, [team.id, team.name])

  // #EXP-2767 (renames.json FORM): the URL row's draft follows the name
  // until typed into; saving the name saves the draft slug after it.
  const [slugText, setSlugText] = useState(team.slug)
  const [slugEdited, setSlugEdited] = useState(false)
  const [slugError, setSlugError] = useState<string | null>(null)
  const [slugSaving, setSlugSaving] = useState(false)
  useEffect(() => {
    setSlugText(team.slug)
    setSlugEdited(false)
    setSlugError(null)
  }, [team.id, team.slug])
  const slug = slugDraft({ savedName: team.name, savedSlug: team.slug, name, slug: slugText, edited: slugEdited })

  const saveSlug = async (next: string) => {
    if (next === team.slug) {
      setSlugError(null)
      return
    }
    if (!validSlug(next)) {
      setSlugText(next)
      setSlugEdited(true)
      setSlugError(RENAMES_COPY.slugInvalid)
      return
    }
    setSlugSaving(true)
    try {
      const from = team.slug
      await trpc.teams.update.mutate({ teamId: team.id, slug: next }, SKIP_ERROR_TOAST)
      setSlugError(null)
      setSlugEdited(false)
      // The page's own URL follows (the old one would redirect anyway).
      const path = window.location.pathname
      if (path.startsWith(`/t/${from}/`) || path === `/t/${from}`) {
        void router.navigate({ href: `/t/${next}${path.slice(`/t/${from}`.length)}${window.location.search}`, replace: true })
      }
    } catch (e) {
      setSlugText(next)
      setSlugEdited(true)
      if (e instanceof TRPCClientError && e.data?.code === `CONFLICT`) setSlugError(RENAMES_COPY.slugTaken)
      else failedAction(`save`, `the team URL`, e, { retry: () => void saveSlug(next) })
    } finally {
      setSlugSaving(false)
    }
  }

  // The toast's Retry fires from an older render: read the LIVE draft, so a
  // name typed after the failure is what gets saved, never the stale one.
  const nameRef = useRef(name)
  nameRef.current = name
  const slugRef = useRef(slug)
  slugRef.current = slug
  const handleSave = async () => {
    const draft = nameRef.current
    if (draft === team.name) return
    const nextSlug = slugRef.current
    setSaving(true)
    try {
      await trpc.teams.update.mutate(
        { teamId: team.id, name: draft.trim() || team.name },
        SKIP_ERROR_TOAST
      )
      if (nextSlug !== team.slug) void saveSlug(nextSlug)
    } catch (e) {
      failedAction(`save`, `the team name`, e, { retry: () => void handleSave() })
    } finally {
      setSaving(false)
    }
  }

  // VAPP-201 (team-zone.json): the team time zone, THE schedule zone picker
  // (contract `timeZones.names`) with `Device time zone` (= null) first;
  // saved at once.
  const [zoneQuery, setZoneQuery] = useState(``)
  const [zoneBusy, setZoneBusy] = useState(false)
  const zoneItems = useMemo(
    () => [
      { value: ``, label: TEAM_ZONE_COPY.device, keywords: [TEAM_ZONE_COPY.device] },
      ...contractJson.timeZones.names.map((zone: string) => ({ value: zone, label: zone, keywords: [zone, zone.replace(/[_/]/g, ` `)] })),
    ],
    []
  )
  const saveZone = async (timeZone: string | null) => {
    setZoneBusy(true)
    try {
      await trpc.teams.update.mutate({ teamId: team.id, timeZone }, SKIP_ERROR_TOAST)
    } catch (e) {
      failedAction(`save`, `the time zone`, e, { retry: () => void saveZone(timeZone) })
    } finally {
      setZoneBusy(false)
    }
  }

  // #EXP-1710 (merge-train.json `copy.settings`): the yolo switch is ONE
  // Merge select row over the synced `teams.merge_mode`, owner-set like the
  // rest of this page: Automatic (the train merges every ready PR) | After
  // approval (a ready PR waits for a person's Needs approval).
  const [mergeBusy, setMergeBusy] = useState(false)
  const mergeItems = useMemo(
    () =>
      teamMergeModeValues.map((value) => ({
        value,
        label: MERGE_TRAIN_COPY.settings[value],
      })),
    []
  )
  const saveMergeMode = async (mergeMode: TeamMergeMode) => {
    setMergeBusy(true)
    try {
      await trpc.teams.update.mutate({ teamId: team.id, mergeMode }, SKIP_ERROR_TOAST)
    } catch (e) {
      failedAction(`save`, `the merge mode`, e, { retry: () => void saveMergeMode(mergeMode) })
    } finally {
      setMergeBusy(false)
    }
  }

  // EXP-1025: the team prompt is NOT on the synced team row (server-only,
  // like an action's body), fetched once per team. EXP-1275 (EXP-1259 D9):
  // it AUTOSAVES `autosave.debounceMs` after the last keystroke and on blur;
  // the caption reads Saving → Saved (`savedHoldMs`) → Edited {ago}, never
  // Unsaved. `null` = still loading; the field is disabled until then so a
  // blur can never save an empty draft over a prompt that has not arrived.
  // FEED-79: the load runs on open, so a failure is quiet: the field's empty
  // state + Retry; only a failed Retry tap (the person's action) toasts.
  const [prompt, setPrompt] = useState<string | null>(null)
  const [savedPrompt, setSavedPrompt] = useState<string>(``)
  const [promptUpdatedAt, setPromptUpdatedAt] = useState<Date | null>(null)
  const [promptSaving, setPromptSaving] = useState(false)
  const [promptJustSaved, setPromptJustSaved] = useState(false)
  const [promptLoadFailed, setPromptLoadFailed] = useState(false)
  const [promptLoadAttempt, setPromptLoadAttempt] = useState(0)
  const promptRetried = useRef(false)
  // The team the loaded draft belongs to (the unmount flush sends it there,
  // never to a team switched to since).
  const promptTeamIdRef = useRef<string | null>(null)
  const retryPromptLoad = () => {
    promptRetried.current = true
    setPromptLoadAttempt((attempt) => attempt + 1)
  }

  useEffect(() => {
    let cancelled = false
    setPrompt(null)
    setPromptLoadFailed(false)
    trpc.teams.getAgentPrompt
      .query({ teamId: team.id })
      .then((res) => {
        if (cancelled) return
        promptTeamIdRef.current = team.id
        setPrompt(res.agentPrompt)
        setSavedPrompt(res.agentPrompt)
        setPromptUpdatedAt(
          res.agentPromptUpdatedAt ? new Date(res.agentPromptUpdatedAt) : null
        )
      })
      .catch((e: unknown) => {
        if (cancelled) return
        setPromptLoadFailed(true)
        const tapped = promptRetried.current
        promptRetried.current = false
        if (tapped) failedAction(`load`, `the team prompt`, e, { retry: retryPromptLoad })
      })
    return () => {
      cancelled = true
    }
  }, [team.id, promptLoadAttempt])

  const promptBytes = utf8ByteLength(prompt ?? ``)
  const promptOver = promptBytes > TEAM_PROMPT_MAX_BYTES
  const promptDirty = prompt !== null && prompt.trimEnd() !== savedPrompt

  // The draft whose save just failed: the timer never retries it on its own
  // (that would toast every debounce); a new keystroke, blur or Retry does.
  const failedPromptRef = useRef<string | null>(null)
  // Final review #8/B7: every save goes through the team's ONE queue
  // (`lib/team-prompt-saves.ts`): one in flight per team, the last edit
  // wins, a failed save's Retry resends that team's CURRENT text. The
  // caption follows the queue's events for this team.
  const promptRef = useRef(prompt)
  promptRef.current = prompt
  useEffect(() => {
    const teamId = team.id
    setPromptSaving(teamPromptSaving(teamId))
    const unregister = registerTeamPromptDraft(teamId, () =>
      promptTeamIdRef.current === teamId ? promptRef.current : null
    )
    const unsubscribe = onTeamPromptSave((event) => {
      if (event.teamId !== teamId) return
      if (event.kind === `saving`) {
        setPromptSaving(true)
        setPromptJustSaved(false)
        return
      }
      setPromptSaving(false)
      if (event.kind === `failed`) {
        failedPromptRef.current = event.text
        return
      }
      failedPromptRef.current = null
      setSavedPrompt(event.text.trimEnd())
      setPromptUpdatedAt(new Date())
      setPromptJustSaved(true)
    })
    return () => {
      unregister()
      unsubscribe()
    }
  }, [team.id])

  const handleSavePrompt = () => {
    if (prompt === null || !promptDirty || promptOver) return
    if (promptTeamIdRef.current !== team.id) return
    queueTeamPromptSave(team.id, prompt)
  }
  // The debounce timer runs the LATEST save (the newest draft).
  const savePromptRef = useRef(handleSavePrompt)
  savePromptRef.current = handleSavePrompt

  // A keystroke while a save is in flight queues behind it (last wins).
  useEffect(() => {
    if (!promptDirty || promptOver) return
    if (prompt === failedPromptRef.current) return
    const timer = setTimeout(
      () => savePromptRef.current(),
      FEEDBACK_STATES.autosave.debounceMs
    )
    return () => clearTimeout(timer)
  }, [prompt, promptDirty, promptOver])

  // Review #8: leaving the page (or switching team) inside the debounce
  // window must not drop the edit: the cleanup queues a dirty, under-cap
  // draft for the team it was typed for (the queue skips the text already
  // in flight), unless its save just failed (its toast holds the Retry).
  const unsavedPromptRef = useRef<{ teamId: string; prompt: string } | null>(null)
  unsavedPromptRef.current =
    prompt !== null &&
    promptDirty &&
    !promptOver &&
    promptTeamIdRef.current !== null &&
    prompt !== failedPromptRef.current
      ? { teamId: promptTeamIdRef.current, prompt }
      : null
  useEffect(
    () => () => {
      const unsaved = unsavedPromptRef.current
      if (!unsaved || unsaved.teamId !== team.id) return
      unsavedPromptRef.current = null
      queueTeamPromptSave(unsaved.teamId, unsaved.prompt)
    },
    [team.id]
  )

  useEffect(() => {
    if (!promptJustSaved) return
    const timer = setTimeout(
      () => setPromptJustSaved(false),
      FEEDBACK_STATES.autosave.savedHoldMs
    )
    return () => clearTimeout(timer)
  }, [promptJustSaved])

  const promptStatus = promptSaving ? `saving` : promptJustSaved ? `saved` : `idle`
  const promptEditedLabel = promptUpdatedAt
    ? FEEDBACK_STATES.autosave.captions.edited.replace(`{ago}`, relativeTime(promptUpdatedAt))
    : undefined

  return (
    <div className="space-y-5">
      <div>
        <GlassSectionHeader label="General" />
        {/* EXP-818: the Linear settings row — label left, value right, and
            it SAVES ITSELF on blur and on Enter (the device editor's Name row,
            the IDE's team_general.rs twin). No Save button. */}
        <GlassGroup>
          <GlassInputRow
            id="team-name"
            label="Name"
            value={name}
            maxLength={255}
            onChange={(e) => setName(e.target.value)}
            onBlur={() => void handleSave()}
            onKeyDown={(e) => {
              if (e.key === `Enter`) {
                e.preventDefault()
                e.currentTarget.blur()
              }
            }}
            trailing={saving ? <InlineStatus state="saving" className="shrink-0" /> : undefined}
          />
          <GlassInputRow
            id="team-slug"
            data-testid="team-slug"
            label={RENAMES_COPY.slugLabel}
            value={slug}
            maxLength={SLUG_MAX}
            spellCheck={false}
            autoCapitalize="off"
            aria-invalid={slugError ? true : undefined}
            aria-describedby={slugError ? `team-slug-error` : undefined}
            onChange={(e) => {
              setSlugText(e.target.value.toLowerCase())
              setSlugEdited(true)
              setSlugError(null)
            }}
            onBlur={() => {
              if (slugEdited) void saveSlug(slug)
            }}
            onKeyDown={(e) => {
              if (e.key === `Enter`) {
                e.preventDefault()
                e.currentTarget.blur()
              }
            }}
            trailing={slugSaving ? <InlineStatus state="saving" className="shrink-0" /> : undefined}
          />
          <TeamImageSetting team={team} />
          <Picker
            mode="single"
            triggerVariant="row"
            triggerLabel={TEAM_ZONE_COPY.row}
            mobileTitle={TEAM_ZONE_COPY.row}
            search
            query={zoneQuery}
            onQueryChange={setZoneQuery}
            value={team.timeZone ?? ``}
            onChange={(picked) => {
              setZoneQuery(``)
              if (picked === null) return
              const next = picked === `` ? null : picked
              if (next !== (team.timeZone ?? null)) void saveZone(next)
            }}
            items={zoneItems}
            width="md"
            disabled={zoneBusy}
            data-testid={TEAM_ZONE_TEST_IDS.row}
          />
        </GlassGroup>
        {slugError && (
          <FieldError id="team-slug-error" className="mt-2">
            {slugError}
          </FieldError>
        )}
      </div>

      <div>
        <GlassGroup>
          <Picker
            mode="single"
            triggerVariant="row"
            triggerLabel={MERGE_TRAIN_COPY.settings.label}
            mobileTitle={MERGE_TRAIN_COPY.settings.label}
            value={team.mergeMode ?? `auto`}
            onChange={(picked) => {
              if (picked === null || picked === team.mergeMode) return
              void saveMergeMode(picked as TeamMergeMode)
            }}
            items={mergeItems}
            width="md"
            disabled={mergeBusy}
            data-testid={MERGE_TRAIN_TEST_IDS.settingsRow}
          />
        </GlassGroup>
      </div>

      {/* EXP-1025: the team prompt — a RAW monospace field, never the
          markdown WYSIWYG: a prompt is read by a model, so the bytes shown
          must be the bytes it gets. Counter in bytes (the server's unit),
          token estimate beside it, autosaves (D9). */}
      <div>
        <GlassSectionHeader
          label={TEAM_PROMPT_TITLE}
          trailing={<InlineStatus state={promptStatus} savedLabel={promptEditedLabel} />}
        />
        <GlassGroup>
          {prompt === null && !promptLoadFailed ? (
            <SkeletonRows rows={2} dot={false} />
          ) : prompt === null ? (
            <div className="flex min-h-48 flex-col items-center justify-center gap-2 text-sm text-muted-foreground">
              Prompt unavailable
              <Button type="button" variant="outline" size="sm" onClick={retryPromptLoad}>
                {FEEDBACK_ERRORS.retry}
              </Button>
            </div>
          ) : (
            <Textarea
              id="team-agent-prompt"
              data-testid="team-agent-prompt"
              value={prompt ?? ``}
              onChange={(e) => setPrompt(e.target.value)}
              onBlur={handleSavePrompt}
              placeholder={prompt === null ? undefined : TEAM_PROMPT_PLACEHOLDER}
              disabled={prompt === null}
              aria-invalid={promptOver || undefined}
              aria-describedby={promptOver ? `team-agent-prompt-error` : undefined}
              rows={10}
              spellCheck={false}
              className="min-h-48 rounded-none border-0 bg-transparent px-4 py-3 font-mono text-xs shadow-none focus-visible:border-0"
            />
          )}
          <div className="flex items-start justify-end gap-4 border-t border-glass-stroke-card px-4 py-2 text-xs leading-snug text-muted-foreground">
            <span
              className={`shrink-0 tabular-nums ${promptOver ? `text-destructive` : ``}`}
              data-testid="team-agent-prompt-counter"
            >
              {`${formatByteCount(promptBytes)} / ${formatByteCount(TEAM_PROMPT_MAX_BYTES)} bytes · ${approxTokens(promptBytes)}`}
            </span>
          </div>
        </GlassGroup>
        {promptOver && (
          <FieldError id="team-agent-prompt-error" className="mt-2">
            {`Too long: ${promptBytes} of ${TEAM_PROMPT_MAX_BYTES} bytes`}
          </FieldError>
        )}
      </div>
    </div>
  )
}

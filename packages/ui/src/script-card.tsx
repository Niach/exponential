import { useMemo, useState } from "react"
import { contract } from "@exp/domain-contract"
import {
  scriptDiffFiles,
  type ScriptCard as ScriptCardModel,
} from "@exp/domain-contract/script-card"
import fixture from "@exp/domain-contract/fixtures-runtime/script-card.json"

import { cn } from "./cn"
import { ExponentialLogo } from "./exponential-logo"
import { Spinner } from "./feedback"
import { FileDiffCard } from "./file-diff-card"
import { truncatedLinesNote } from "./file-diff-list"
import { conceptIcon } from "./icons.generated"

// EXP-1279 (EXP-1259 D13): a code-mode call (`mcp__codemode__exec`, contract
// toolKind `script`) as ONE card: "Ran a script · 59 calls · 3.0 s", the
// calls it made grouped by tool (our brand mark on an Exponential tool, the
// generic tool glyph otherwise; first subject + "+n", ×count, failures in
// rose) and the script itself behind the "Script" disclosure. The model is
// the contract's (`scriptCard()`, fixture `script-card.json` ×4); this only
// paints it.
//
// #EXP-2297: an Edited file / Wrote file row carries the files it changed
// (`group.files`, out of the settle's `diff`): each is the edited-files card's
// own `FileDiffCard` row (flush, compact, collapsed; a tap opens its hunks)
// right under its group's row.

const TEST_IDS = fixture.testIds

const ScriptIcon = conceptIcon(`tool-script`)
const ToolIcon = conceptIcon(`coding-tool`)
const ChevronIcon = conceptIcon(`ui-chevron-right`)

export function ScriptCard({
  card,
  running = false,
  failed = false,
  source,
  diff,
  className,
}: {
  /** `scriptCard(input)` from `@exp/domain-contract/script-card`. */
  card: ScriptCardModel
  /** The call is still going: the title alone with the run's spinner. */
  running?: boolean
  /** The exec call itself failed (not one of its calls). */
  failed?: boolean
  /** The exec input's `script`; absent = no disclosure. */
  source?: string | null
  /** #EXP-2297: the settle's patch (`item.diff`), drawn under its rows. */
  diff?: string | null
  className?: string
}) {
  const [open, setOpen] = useState(false)
  const files = useMemo(
    () => new Map(scriptDiffFiles(diff).map((file) => [file.path, file])),
    [diff]
  )
  const [openPaths, setOpenPaths] = useState<ReadonlySet<string>>(() => new Set())
  const toggle = (path: string) =>
    setOpenPaths((prev) => {
      const next = new Set(prev)
      if (next.has(path)) next.delete(path)
      else next.add(path)
      return next
    })
  const script = source?.trim() ? source : null
  return (
    <div
      data-testid={TEST_IDS.card}
      className={cn(
        `min-w-0 overflow-clip rounded-lg border border-glass-stroke-card bg-glass-group text-xs`,
        className
      )}
    >
      <div className="flex h-10 min-w-0 items-center gap-2 px-3">
        <ScriptIcon
          className={cn(
            `size-3.5 shrink-0`,
            failed ? `text-rose-400` : `text-muted-foreground`
          )}
        />
        <span
          className={cn(`shrink-0 font-medium`, failed && `text-rose-400`)}
        >
          {card.title}
        </span>
        {running && <Spinner size={12} label={card.title} />}
        {card.meta && (
          <span className="-ml-1 min-w-0 truncate tabular-nums text-muted-foreground">
            {`· ${card.meta}`}
          </span>
        )}
        {script !== null && (
          <button
            type="button"
            aria-expanded={open}
            className="ml-auto flex shrink-0 items-center gap-1 rounded-sm text-muted-foreground hover:text-foreground"
            onClick={() => setOpen((value) => !value)}
          >
            {fixture.copy.script}
            <ChevronIcon
              className={cn(
                `size-3.5 transition-transform duration-fast ease-standard motion-reduce:transition-none`,
                open && `rotate-90`
              )}
            />
          </button>
        )}
      </div>
      {open && script !== null && (
        <pre
          data-testid={TEST_IDS.source}
          // #EXP-2502 (one card level): plain mono lines in the card, no box of their own.
          className="mx-3 mb-2 max-h-72 overflow-auto overscroll-contain whitespace-pre-wrap break-words py-1 font-mono text-caption leading-relaxed text-muted-foreground"
        >
          {script}
        </pre>
      )}
      {(card.groups.length > 0 || card.overflow) && (
        <div className="pb-1.5">
          {card.groups.map((group) => (
            <div key={group.tool} className="min-w-0">
            <div
              data-testid={TEST_IDS.group}
              className="flex h-7 min-w-0 items-center gap-2 px-3"
            >
              {group.exponential ? (
                <ExponentialLogo
                  variant="light"
                  size={12}
                  className="size-3 shrink-0 text-muted-foreground"
                />
              ) : (
                <ToolIcon className="size-3 shrink-0 text-muted-foreground" />
              )}
              <span className="shrink-0">{group.label}</span>
              {group.subject && (
                <span
                  className="min-w-0 truncate text-muted-foreground"
                  title={group.subject}
                >
                  {group.more ? `${group.subject} ${group.more}` : group.subject}
                </span>
              )}
              {(group.failed || group.count) && (
                <span
                  className={cn(
                    `ml-auto shrink-0 tabular-nums`,
                    group.failed ? `text-rose-400` : `text-muted-foreground`
                  )}
                >
                  {group.failed ?? group.count}
                </span>
              )}
            </div>
            {group.files.length > 0 && (
              <div
                data-testid={TEST_IDS.files}
                // #EXP-2502 (one card level): rows of the card, no box of their own.
                className="mb-1 ml-8 mr-3 min-w-0 divide-y divide-glass-stroke"
              >
                {group.files.map((entry) => {
                  const file = files.get(entry.path)
                  if (!file) return null
                  const isOpen = openPaths.has(entry.path)
                  return (
                    <div
                      key={entry.path}
                      className={cn(`min-w-0`, isOpen && `overflow-auto overscroll-contain`)}
                      style={isOpen ? { maxHeight: contract.diffUi.inlineDiffMaxHeight } : undefined}
                    >
                      <FileDiffCard
                        flush
                        eager
                        density="compact"
                        open={isOpen}
                        onOpenChange={() => toggle(entry.path)}
                        file={file}
                      />
                    </div>
                  )
                })}
              </div>
            )}
            </div>
          ))}
          {card.truncatedLines > 0 && (
            <div
              data-testid={TEST_IDS.truncated}
              className="flex h-7 min-w-0 items-center px-3 text-caption text-muted-foreground"
            >
              {truncatedLinesNote(card.truncatedLines)}
            </div>
          )}
          {card.overflow && (
            <div className="flex h-7 min-w-0 items-center px-3 text-muted-foreground">
              {card.overflow}
            </div>
          )}
        </div>
      )}
    </div>
  )
}

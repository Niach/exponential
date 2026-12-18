// #EDE-358 (docs/diff-graph-contract.md §1–§2, a11y.json Diff + Graph): the
// shell's two data pieces. Diff = one file's unified diff (the app's
// FileDiffCard): the header (status letter, the path halves, the previous
// path, the counts, `failed`, the chevron) toggles the body of `diffModel`
// rows (gaps, `@@` headers, numbered lines coloured by the CodeBlock
// tokenizer, `\` notes). Graph = the app's wave graph: `graphLayout`'s
// boxes over its cubic edges, a press selects. The rules are the core's
// (src/diff.ts, src/graph.ts), the painting helpers web/diff-graph.ts, so
// the Solid twin (natives/diff-graph.tsx there) builds the same DOM.

import { useMemo, type CSSProperties } from "react"
import { DIFF_STATUS_LETTER, GRAPH, diffCountLabels, diffModel, diffNote, diffPathParts, diffStatusOf, graphLayout } from "@exponential_app/eui"
import { DIFF_ROW_READS, GRAPH_DASH, diffLanguage, diffPhaseOf, diffTokens, graphEdgePath, graphNodeLabel, propColor } from "@exponential_app/eui/web"
import { useSurfaceContext } from "../context"
import { IconGlyph } from "../icons"
import type { NativeProps } from "../node-view"
import { useBoundState } from "./bound"
import { bool, Hidden, num, str, useParts, type Attrs } from "./shared"

const A = (a: Attrs) => a as Record<string, string>

export function DiffNative({ node, props, rootProps, emit, scope }: NativeProps) {
  const ctx = useSurfaceContext()
  const part = useParts(node, props)
  const path = str(props.path)
  const previousPath = str(props.previousPath)
  const status = diffStatusOf(props.status)
  const phase = diffPhaseOf(props.phase)
  const model = useMemo(() => diffModel(props.patch), [props.patch])
  const language = diffLanguage(props.language, path)
  const tokens = useMemo(() => diffTokens(model, language), [model, language])
  const [open, setOpen] = useBoundState<boolean>(node, scope, `open`, props.open === undefined || props.open === null ? true : bool(props.open))
  const ready = phase === `ready`
  const shown = ready && open
  const maxLines = props.maxLines === undefined || props.maxLines === null ? 0 : Math.max(0, Math.floor(num(props.maxLines)))
  const { dir, base } = diffPathParts(path)
  const counts = diffCountLabels(model)
  const toggle = () => {
    if (!ready) return
    const next = !open
    setOpen(next)
    void emit(`change`, { open: next }, { open: next })
  }
  const rows = shown
    ? model.rows.map((row, i) => {
        if (row.kind === `gap`) {
          return (
            <div key={i} {...A(part.at(`gap`, i))} role="listitem">
              <span className="xui-diff-gap-text">{row.count === 1 ? ctx.t(`unchangedLine`) : ctx.t(`unchangedLines`, { count: ctx.formatter.number(row.count) })}</span>
            </div>
          )
        }
        if (row.kind === `hunk`) {
          return (
            <div key={i} {...A(part.at(`hunk`, i))} role="listitem">
              {row.text}
            </div>
          )
        }
        if (row.kind === `meta`) {
          return (
            <div key={i} {...A(part.atWith(`line`, i, { kind: `meta` }))} role="listitem">
              <span {...A(part.with(`code`, { kind: `meta` }))}>{row.text}</span>
            </div>
          )
        }
        const own = tokens[i]
        const readsId = DIFF_ROW_READS[row.kind]
        const reads = readsId ? ctx.t(readsId) : undefined
        return (
          <div key={i} {...A(part.atWith(`line`, i, { kind: row.kind }))} role="listitem">
            <span {...A(part(`gutter`))} aria-hidden="true">
              {row.old ?? ``}
            </span>
            <span {...A(part(`gutter`))} aria-hidden="true">
              {row.new ?? ``}
            </span>
            <span {...A(part.with(`sign`, { kind: row.kind }))} aria-hidden="true">
              {row.kind === `add` ? `+` : row.kind === `del` ? `−` : ``}
            </span>
            {reads ? <Hidden>{`${reads} `}</Hidden> : null}
            <span {...A(part.with(`code`, { kind: row.kind }))}>
              {own
                ? own.map((t, j) => (
                    <span key={j} {...A(part.with(`token`, { kind: t.kind }))}>
                      {t.text}
                    </span>
                  ))
                : row.text}
            </span>
          </div>
        )
      })
    : null
  return (
    <div {...(rootProps as Record<string, unknown>)} role="group" aria-label={path || undefined}>
      <button
        type="button"
        {...A(part.with(`header`, { open }))}
        data-xui-open={shown ? `` : undefined}
        aria-expanded={ready ? (open ? `true` : `false`) : undefined}
        aria-label={ready ? `${path} ${counts.additions} ${counts.deletions}` : path || undefined}
        disabled={!ready || undefined}
        onClick={toggle}
      >
        <span {...A(part.with(`letter`, { status }))}>{DIFF_STATUS_LETTER[status]}</span>
        <span className="xui-diff-path">
          {dir ? (
            <span {...A(part(`dir`))}>
              <bdi>{dir}</bdi>
            </span>
          ) : null}
          <span {...A(part(`base`))}>{base}</span>
        </span>
        {previousPath ? <span {...A(part(`previousPath`))}>{`← ${previousPath}`}</span> : null}
        <span className="xui-diff-spacer" />
        {ready ? (
          <span className="xui-diff-counts">
            <span {...A(part(`additions`))}>{counts.additions}</span>
            {` `}
            <span {...A(part(`deletions`))}>{counts.deletions}</span>
          </span>
        ) : null}
        {phase === `failed` ? <span {...A(part(`failed`))}>{ctx.t(`diffFailed`)}</span> : null}
        {ready || phase === `pending` ? (
          <span {...A(part.with(`chevron`, { open }))}>
            <IconGlyph icons={ctx.host.icons} name="ui-chevron-down" />
          </span>
        ) : null}
      </button>
      {shown ? (
        <div {...A(part(`body`))} role="list" tabIndex={0} data-max-lines={maxLines > 0 ? maxLines : undefined} style={maxLines > 0 ? ({ "--xui-diff-lines": maxLines } as CSSProperties) : undefined}>
          <div className="xui-diff-rows">
            {model.rows.length === 0 ? (
              <div {...A(part(`note`))} role="listitem">
                {ctx.t(diffNote(model, status))}
              </div>
            ) : (
              rows
            )}
          </div>
        </div>
      ) : null}
    </div>
  )
}

export function GraphNative({ node, props, rootProps, emit, scope }: NativeProps) {
  const ctx = useSurfaceContext()
  const part = useParts(node, props)
  const compact = bool(props.compact)
  const layout = useMemo(() => graphLayout(props.nodes, props.edges, { orientation: props.orientation, compact }), [props.nodes, props.edges, props.orientation, compact])
  const [value, setValue] = useBoundState<string>(node, scope, `value`, str(props.value))
  const select = (id: string) => {
    setValue(id)
    void emit(`select`, { id }, { value: id })
  }
  return (
    <div {...(rootProps as Record<string, unknown>)} role="group" aria-label={ctx.t(`graph`)}>
      <div className="xui-graph-canvas" style={{ width: layout.width, height: layout.height }}>
        <svg className="xui-graph-edges" width={layout.width} height={layout.height} aria-hidden="true">
          {layout.edges.map((e, i) => (
            <path key={`${e.from}>${e.to}`} {...A(part.atWith(`edge`, i, { tone: e.tone }))} strokeWidth={GRAPH.edgeWidth} strokeDasharray={e.dashed ? GRAPH_DASH : undefined} d={graphEdgePath(e)} />
          ))}
        </svg>
        {layout.nodes.map((n, i) => {
          const color = propColor(n.iconColor)
          return (
            <button
              key={n.id}
              type="button"
              {...A(part.atWith(`node`, i, { ring: n.ring }, value === n.id && `selected`))}
              aria-label={graphNodeLabel(n)}
              aria-current={value === n.id ? `true` : undefined}
              style={{ left: n.x, top: n.y, width: n.width, height: n.height }}
              onClick={() => select(n.id)}
            >
              {n.icon ? (
                <span {...A(part.at(`icon`, i))} style={color ? { color } : undefined}>
                  <IconGlyph icons={ctx.host.icons} name={n.icon} />
                </span>
              ) : null}
              {n.identifier ? <span {...A(part.at(`identifier`, i))}>{n.identifier}</span> : null}
              {compact && n.identifier ? null : <span {...A(part.at(`title`, i))}>{n.title}</span>}
            </button>
          )
        })}
      </div>
    </div>
  )
}

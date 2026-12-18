// #EDE-358 (React's natives/diff-graph.tsx; docs/diff-graph-contract.md
// §1–§2, a11y.json Diff + Graph): the shell's two data pieces. Diff = one
// file's unified diff (the app's FileDiffCard): the header (status letter,
// the path halves, the previous path, the counts, `failed`, the chevron)
// toggles the body of `diffModel` rows (gaps, `@@` headers, numbered lines
// coloured by the CodeBlock tokenizer, `\` notes). Graph = the app's wave
// graph: `graphLayout`'s boxes over its cubic edges, a press selects. The
// rules are the core's, the painting helpers web/diff-graph.ts: the DOM is
// React's, element for element.

import { For, Show, createMemo, type Component, type JSX } from "solid-js"
import { DIFF_STATUS_LETTER, GRAPH, diffCountLabels, diffModel, diffNote, diffPathParts, diffStatusOf, graphLayout, type DiffRow, type GraphLayoutNode } from "@exponential_app/eui"
import { DIFF_ROW_READS, GRAPH_DASH, diffLanguage, diffPhaseOf, diffTokens, graphEdgePath, graphNodeLabel, propColor } from "@exponential_app/eui/web"
import { useSurfaceContext } from "../context"
import { IconGlyph } from "../icons"
import type { NativeProps } from "../node-view"
import { createBoundState } from "./bound"
import { bool, css, Hidden, num, parts, str } from "./shared"

export function DiffNative(props: NativeProps): JSX.Element {
  const ctx = useSurfaceContext()
  const part = parts(props)
  const path = () => str(props.props.path)
  const previousPath = () => str(props.props.previousPath)
  const status = () => diffStatusOf(props.props.status)
  const phase = () => diffPhaseOf(props.props.phase)
  const model = createMemo(() => diffModel(props.props.patch))
  const tokens = createMemo(() => diffTokens(model(), diffLanguage(props.props.language, path())))
  const [open, setOpen] = createBoundState<boolean>(
    () => props.node,
    () => props.scope,
    `open`,
    () => (props.props.open === undefined || props.props.open === null ? true : bool(props.props.open))
  )
  const ready = () => phase() === `ready`
  const shown = () => ready() && open()
  const maxLines = () => (props.props.maxLines === undefined || props.props.maxLines === null ? 0 : Math.max(0, Math.floor(num(props.props.maxLines))))
  const pathParts = () => diffPathParts(path())
  const counts = () => diffCountLabels(model())
  const toggle = () => {
    if (!ready()) return
    const next = !open()
    setOpen(next)
    void props.emit(`change`, { open: next }, { open: next })
  }
  const row = (r: DiffRow, i: () => number): JSX.Element => {
    if (r.kind === `gap`) {
      return (
        <div {...part.at(`gap`, i())} role="listitem">
          <span class="xui-diff-gap-text">{r.count === 1 ? ctx.t(`unchangedLine`) : ctx.t(`unchangedLines`, { count: ctx.formatter.number(r.count) })}</span>
        </div>
      )
    }
    if (r.kind === `hunk`) {
      return (
        <div {...part.at(`hunk`, i())} role="listitem">
          {r.text}
        </div>
      )
    }
    if (r.kind === `meta`) {
      return (
        <div {...part.atWith(`line`, i(), { kind: `meta` })} role="listitem">
          <span {...part.with(`code`, { kind: `meta` })}>{r.text}</span>
        </div>
      )
    }
    const readsId = DIFF_ROW_READS[r.kind]
    const reads = readsId ? ctx.t(readsId) : undefined
    const own = () => tokens()[i()]
    return (
      <div {...part.atWith(`line`, i(), { kind: r.kind })} role="listitem">
        <span {...part(`gutter`)} aria-hidden="true">
          {r.old ?? ``}
        </span>
        <span {...part(`gutter`)} aria-hidden="true">
          {r.new ?? ``}
        </span>
        <span {...part.with(`sign`, { kind: r.kind })} aria-hidden="true">
          {r.kind === `add` ? `+` : r.kind === `del` ? `−` : ``}
        </span>
        <Show when={reads}>
          <Hidden>{`${reads} `}</Hidden>
        </Show>
        <span {...part.with(`code`, { kind: r.kind })}>
          <Show when={own()} fallback={r.text}>
            {(list) => <For each={list()}>{(t) => <span {...part.with(`token`, { kind: t.kind })}>{t.text}</span>}</For>}
          </Show>
        </span>
      </div>
    )
  }
  return (
    <div {...props.rootProps} role="group" aria-label={path() || undefined}>
      <button
        type="button"
        {...part.with(`header`, { open: open() })}
        data-xui-open={shown() ? `` : undefined}
        aria-expanded={ready() ? (open() ? `true` : `false`) : undefined}
        aria-label={ready() ? `${path()} ${counts().additions} ${counts().deletions}` : path() || undefined}
        disabled={!ready() || undefined}
        onClick={toggle}
      >
        <span {...part.with(`letter`, { status: status() })}>{DIFF_STATUS_LETTER[status()]}</span>
        <span class="xui-diff-path">
          <Show when={pathParts().dir}>
            <span {...part(`dir`)}>
              <bdi>{pathParts().dir}</bdi>
            </span>
          </Show>
          <span {...part(`base`)}>{pathParts().base}</span>
        </span>
        <Show when={previousPath()}>
          <span {...part(`previousPath`)}>{`← ${previousPath()}`}</span>
        </Show>
        <span class="xui-diff-spacer" />
        <Show when={ready()}>
          <span class="xui-diff-counts">
            <span {...part(`additions`)}>{counts().additions}</span>
            {` `}
            <span {...part(`deletions`)}>{counts().deletions}</span>
          </span>
        </Show>
        <Show when={phase() === `failed`}>
          <span {...part(`failed`)}>{ctx.t(`diffFailed`)}</span>
        </Show>
        <Show when={ready() || phase() === `pending`}>
          <span {...part.with(`chevron`, { open: open() })}>
            <IconGlyph icons={ctx.host.icons} name="ui-chevron-down" />
          </span>
        </Show>
      </button>
      <Show when={shown()}>
        <div {...part(`body`)} role="list" tabindex={0} data-max-lines={maxLines() > 0 ? maxLines() : undefined} style={maxLines() > 0 ? css({ "--xui-diff-lines": maxLines() }) : undefined}>
          <div class="xui-diff-rows">
            <Show
              when={model().rows.length > 0}
              fallback={
                <div {...part(`note`)} role="listitem">
                  {ctx.t(diffNote(model(), status()))}
                </div>
              }
            >
              <For each={model().rows}>{(r, i) => row(r, i)}</For>
            </Show>
          </div>
        </div>
      </Show>
    </div>
  )
}

export function GraphNative(props: NativeProps): JSX.Element {
  const ctx = useSurfaceContext()
  const part = parts(props)
  const compact = () => bool(props.props.compact)
  const layout = createMemo(() => graphLayout(props.props.nodes, props.props.edges, { orientation: props.props.orientation, compact: compact() }))
  const [value, setValue] = createBoundState<string>(
    () => props.node,
    () => props.scope,
    `value`,
    () => str(props.props.value)
  )
  const select = (id: string) => {
    setValue(id)
    void props.emit(`select`, { id }, { value: id })
  }
  const nodeView = (n: GraphLayoutNode, i: () => number): JSX.Element => {
    const color = propColor(n.iconColor)
    return (
      <button
        type="button"
        {...part.atWith(`node`, i(), { ring: n.ring }, value() === n.id && `selected`)}
        aria-label={graphNodeLabel(n)}
        aria-current={value() === n.id ? `true` : undefined}
        style={css({ left: n.x, top: n.y, width: n.width, height: n.height })}
        onClick={() => select(n.id)}
      >
        <Show when={n.icon}>
          {(icon) => (
            <span {...part.at(`icon`, i())} style={color ? css({ color }) : undefined}>
              <IconGlyph icons={ctx.host.icons} name={icon()} />
            </span>
          )}
        </Show>
        <Show when={n.identifier}>
          <span {...part.at(`identifier`, i())}>{n.identifier}</span>
        </Show>
        <Show when={!(compact() && n.identifier)}>
          <span {...part.at(`title`, i())}>{n.title}</span>
        </Show>
      </button>
    )
  }
  return (
    <div {...props.rootProps} role="group" aria-label={ctx.t(`graph`)}>
      <div class="xui-graph-canvas" style={css({ width: layout().width, height: layout().height })}>
        <svg class="xui-graph-edges" width={layout().width} height={layout().height} aria-hidden="true">
          <For each={layout().edges}>{(e, i) => <path {...part.atWith(`edge`, i(), { tone: e.tone })} stroke-width={GRAPH.edgeWidth} stroke-dasharray={e.dashed ? GRAPH_DASH : undefined} d={graphEdgePath(e)} />}</For>
        </svg>
        <For each={layout().nodes}>{(n, i) => nodeView(n, i)}</For>
      </div>
    </div>
  )
}

export const NATIVES_DIFF_GRAPH: Record<string, Component<NativeProps>> = {
  Diff: DiffNative,
  Graph: GraphNative,
}

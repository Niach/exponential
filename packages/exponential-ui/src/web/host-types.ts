import type { Failure, RouteAnswer, RoutedCall } from "@exponential_app/eui"
// VAPP-87: what an EMBEDDING APP provides (the host plugin) and what a web
// renderer sends it, framework-free. The plugin knows no transport: actions
// and input edits are plain objects the host forwards wherever it likes.
// VAPP-91: the host API (`ExponentialHost`: transport, functions, bindings,
// negotiation, policy) plugs in through a renderer's `hostPlugin(host)`.
// FEED-128: generic over the renderer's component types (`Icon` = what an
// icon registry name maps to, `Markdown` = a richer markdown renderer), so
// React and Solid share ONE plugin shape.

import type { FunctionCallInfo, MediaOptions, MediaRequest, ThemeIssue, UiNode, UrlPolicy } from "@exponential_app/eui"
import type { ClientFunction } from "./data"
import type { MarkdownOptions } from "./markdown"
import type { QrScannerHost } from "./round5"
import type { PopupHost } from "./popup-host"
import type { ImageSourceVerdict } from "./image-actions"

/** A registry name → the renderer's icon component (a map or a lookup). */
export type IconMap<Icon = unknown> = Record<string, Icon | undefined> | ((name: string) => Icon | undefined)

/** A user action: a node's `on.<event>` with an `event` action, resolved. */
export interface SurfaceActionEvent {
  surfaceId: string
  /** The catalog event (`press`, `change`, `select`, `submit`…). */
  event: string
  /** The action's `event.name`. */
  name: string
  componentId: string
  context: Record<string, unknown>
  /** What the component adds (a Select's `value`, a Tabs' `value`…). */
  payload?: Record<string, unknown>
  timestamp: string
  /** #EXP-2067: the Action's resolved `event.userMessage`, when it has one. */
  userMessage?: string
}

/** A host-owned input edit. `change` fires debounced while typing with a
 *  monotonically increasing `revision`; `commit` on blur / Enter. The host's
 *  echo (a data model write at `path`) is applied only while no newer
 *  revision is outstanding and the field is not focused. */
export interface SurfaceInputEvent {
  surfaceId: string
  componentId: string
  /** The input's `name` prop. */
  name: string
  /** The bound data model pointer, when `value` is a binding. */
  path?: string
  value: unknown
  revision: number
  kind: `change` | `commit`
}

/** A painter that failed: the surface, the component, why. */
export interface PaintError {
  surfaceId: string
  componentId: string
  message: string
}

/** One option a host source supplies (the catalog's `option` shape). */
export interface SourceOption {
  label: string
  value: string
  icon?: string
  disabled?: boolean
}

/** #VAPP-258: a text link painted as the catalog Chip's look, inline in a
 *  Markdown's text (`catalog/host.json` markdown): an issue ref, a mention,
 *  an in-app entity. */
export interface TextLinkChip {
  kind: `issue` | `mention` | `entity`
  label: string
  /** An icon registry name. */
  icon?: string
  /** #VAPP-258: an identifier (`ABC-1`) painted mono before the label. */
  ident?: string
}

/** One piece of a host's `textLinks` answer. */
export interface TextLinkSegment {
  text: string
  href?: string
  /** #VAPP-258: paint this (allowed) link as a chip in a Markdown. */
  chip?: TextLinkChip
}

/** #VAPP-258: what a host's `attachment(href)` answers. */
export interface MarkdownAttachmentInfo {
  kind: `video` | `audio` | `file`
  name: string
}

export interface HostPlugin<Icon = unknown, Markdown = unknown> {
  /** The icon registry: the catalog's `Icon` names → components. */
  icons?: IconMap<Icon>
  /** Server events. Returning a promise keeps the source control in its
   *  optimistic pending state until it settles. */
  onAction?: (event: SurfaceActionEvent) => void | Promise<void>
  /** Host-owned input edits. Returning a promise acknowledges the revision
   *  when it settles; a sync host acknowledges at once. */
  onInput?: (event: SurfaceInputEvent) => void | Promise<void>
  /** Opens an href the URL policy allowed (`openUrl`, `Link`); default
   *  `window.open(url, "_blank")`. */
  openUrl?: (url: string) => void
  /** #EXP-1674 (`catalog/host.json` urls): the text of a `hostLinks` Text (the
   *  `Row` subtitle) as segments `{text, href?}` that concatenate back to it;
   *  null = no links. eUI knows nothing of what they mean. */
  textLinks?: (text: string) => TextLinkSegment[] | null
  /** #VAPP-258 (`catalog/host.json` markdown): a Markdown block image's
   *  natural size (asked with the src as written), so its box keeps the
   *  aspect ratio before it loads; null = the fixed box. */
  imageSize?: (src: string) => { width: number; height: number } | null
  /** #VAPP-258: a press on a Markdown block image (a lightbox); unset = not
   *  pressable. */
  onImagePress?: (src: string) => void
  /** #EXP-1945 (`catalog/host.json` media.imageSource, web/image-actions.ts):
   *  which pictures load at all (Image, ZoomableImage, Markdown images; asked
   *  with the src and alt as written): `load` = the media policy as before,
   *  `link` = an ordinary link in the picture's place, `text` = the alt as
   *  plain text. Unset (or null) = `load`. */
  imageSource?: (src: string, alt: string) => ImageSourceVerdict | null
  /** What a Markdown block image whose load FAILED shows in its box (asked
   *  with the src and alt as written): the text, with an icon over it; the
   *  box is then not pressable. Unset (or null) = the alt text. */
  imageFailed?: (src: string, alt: string) => { text: string; icon?: string } | null
  /** #VAPP-258: a Markdown paragraph that is exactly one link (asked with the
   *  destination as written) painted as a video, audio or file block; null =
   *  the paragraph. */
  attachment?: (href: string) => MarkdownAttachmentInfo | null
  /** #VAPP-258 step 5 (`catalog/host.json` markdown.options): how this
   *  host's Markdowns render: `breaks: hard` (every newline breaks),
   *  `density: chat` (the theme's chat rhythm), `selectable` (unset = the
   *  text selects), `streaming` (a growing prefix: only its tail reparses,
   *  its unfinished end paints as plain text). Unset = the defaults. */
  markdownOptions?: MarkdownOptions
  /** #VAPP-281 (round-7 contract): host anchored Popovers / Menus OUTSIDE
   *  the surface: `mount` gets the layer (anchor box in surface
   *  coordinates, side, align) and returns the element its content renders
   *  into (null = the in-surface overlay). Unset = in-surface. */
  popupHost?: PopupHost
  /** The URL policy EVERY href passes (Link, markdown links, FileUpload
   *  file urls, openUrl): `catalog/host.json` urls. Unset = the default
   *  schemes; relative urls resolve against `baseUrl`, else `media.baseUrl`,
   *  else the document's. A denied href paints as text. */
  urls?: UrlPolicy
  /** The media policy every src passes when there is no `mediaRequest`
   *  (schemes, hosts, private opt-ins, base, header rules):
   *  `catalog/host.json` media. */
  media?: MediaOptions
  /** Extra or overriding client functions, web renderers only (`{call,
   *  args}` in a prop; an action naming one runs it). Any OTHER action
   *  function name goes to onFunctionCall (the portable host functions). */
  functions?: Record<string, ClientFunction>
  /** An action `functionCall` to a name outside the built-ins (the host
   *  function registry + its policy gate, `ExponentialHost.callFunction`).
   *  A promise keeps the source control pending until it settles. */
  onFunctionCall?: (call: FunctionCallInfo) => unknown | Promise<unknown>
  /** Round 9 §6.5: a binding's call with no local function
   *  (`ExponentialHost.reactiveRoute`). */
  routeCall?: (surfaceId: string, call: RoutedCall) => RouteAnswer
  /** Round 9 §6.8: a routed call failed (`ExponentialHost.reportFailure`). */
  reportFailure?: (surfaceId: string, failure: Failure) => void
  /** Round 9 §5.5: the surface's default catalog. */
  surfaceCatalogId?: (surfaceId: string) => string | undefined
  /** The media loader's request for a source (absolute url + headers, e.g.
   *  auth for /api/attachments); null = denied. A request WITH headers is
   *  fetched (under the media limits) and shown as a blob url; without, its
   *  url is used as is. Its url is re-checked against `media`'s schemes,
   *  hosts and private opt-ins. */
  mediaRequest?: (src: string) => MediaRequest | null
  /** Video/Audio (`catalog/host.json` media: the byte limits do not apply,
   *  they stream): a url the browser's player loads WITHOUT headers for a
   *  request that carries some (a signed or cookie-authed url), so the
   *  player streams and seeks. Its result passes the media policy again.
   *  Unset = the request is fetched whole into a blob url under the media
   *  byte cap and timeout for the WHOLE download (VAPP-107), so a long
   *  video needs this hook. */
  mediaStreamUrl?: (request: MediaRequest) => string | Promise<string>
  /** A richer markdown renderer than the built-in one (a component taking
   *  `{text, className}` in the renderer's framework). */
  Markdown?: Markdown
  /** Rewrites a media src BEFORE the media policy (signed URLs). */
  resolveUrl?: (src: string) => string
  /** VAPP-271 (catalog/host.json media.appFile): the bytes of an app file
   *  for an `app-file:<fileId>` src (the Engine's runners: their BlobStore);
   *  null = missing. Loaded once, under the image limits, shown as a blob
   *  url. Unset = such a src loads nothing (the fallback paints). */
  appFile?: (fileId: string) => Promise<Blob | null>
  /** `onPaintError` (`catalog/host.json` paint): a component's painter
   *  failed; it paints an empty box. `hostPlugin(host)` forwards it to the
   *  agent as an A2UI `RENDER_FAILED` error. */
  onPaintError?: (error: PaintError) => void
  /** Called with the node for every Unknown placeholder painted. */
  onUnknown?: (node: UiNode) => void
  /** Round 4 (VAPP-103): the `theme` prop was unusable (an unknown built-in
   *  id, a theme file with issues). The surface never throws: it paints
   *  with the default theme and reports why here. */
  onThemeIssues?: (issues: ThemeIssue[]) => void
  /** Round 1, FileUpload: the picked/dropped files' BYTES (the `upload`
   *  event carries only `{name, size, type}`). Return a promise to keep the
   *  drop zone busy until it settles. */
  onUpload?: (files: File[], target: { nodeId: string; name: string }) => void | Promise<void>
  /** Round 1, Select `source`: a host list id (`exp:statuses`) → its
   *  options for a query (`""` when not searchable). */
  optionSource?: (source: string, query: string) => SourceOption[] | Promise<SourceOption[]>
  /** VAPP-162, QrScanner: THE camera (host-owned, like FileUpload's bytes):
   *  `start(feed, formats, onValue)` renders the live feed into `feed`,
   *  decodes codes of `formats` and calls `onValue` per decoded string;
   *  returns the stop. Unset (or `start` returning false) = no camera: the
   *  scanner shows its placeholder and `Camera unavailable`. */
  qrScanner?: QrScannerHost
}

/** Any renderer's plugin (what the framework-free helpers take). */
export type AnyHostPlugin = HostPlugin<unknown, unknown>

/** A registry lookup: the host's map (or function) first, then the
 *  renderer's own fallbacks. */
export function lookupIcon<Icon>(icons: IconMap<Icon> | undefined, name: string, fallbacks: Readonly<Record<string, Icon>> = {}): Icon | undefined {
  if (!icons) return fallbacks[name]
  const hit = typeof icons === `function` ? icons(name) : icons[name]
  return hit ?? fallbacks[name]
}

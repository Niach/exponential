// @exp/ui — the ONE barrel. Every consumer imports from `@exp/ui`; nothing
// reaches in by file path, so a component can be split or renamed without
// touching an app. Intra-package imports stay RELATIVE (never through this
// file) so the barrel cannot become a cycle.
//
// Adding a component: a GENERIC one goes into
// @exponential_app/eui-react/primitives with a one-line shim here (VAPP-87); a
// specialised one = `shadcn add` into src/, rewrite its `@/…` imports to
// relative ones, then add a line here (see README.md).
export * from "./agent-brand-mark"
export * from "./account-picker"
export * from "./agent-picker"
export * from "./alert"
export * from "./ask-card"
// N-12: THE Dock (the floating band over the transcript: DockCards, the pile, the sheet).
export * from "./dock"
// The keycap + S-3's push-to-talk binding as keycaps.
export * from "./kbd"
// EXP-1280: THE rich plan / question card's form parts (its specimen: ./specimens).
export * from "./plan-card"
export * from "./design-system-surface"
// #EXP-2696: THE genUI Tabs host (every app tab bar).
export * from "./genui-tabs"
export * from "./decision-card"
export * from "./decision-attach"
export * from "./plan-page"
export * from "./needs-you"
export * from "./results-tab"
export * from "./specimen-samples"
export * from "./outline"
export * from "./picture-group"
export * from "./elicitation-card"
export * from "./attachment-media"
export * from "./attachment-slot"
export * from "./attachment-source"
export * from "./attachment-thumb"
export * from "./message-files"
export * from "./auth-form-shell"
export * from "./brand-heading"
export * from "./avatar"
// EXP-962: the 16px COUNT badge (the rail's Drafts count; IDE `count_badge`).
export * from "./badge"
export * from "./board-glyph"
export * from "./board-icons"
export * from "./detail-chrome"
export * from "./device-icons"
export * from "./brand-icons"
export * from "./claude-spinner"
export * from "./claude-spinner.generated"
export * from "./brand-icons.generated"
export * from "./button"
export * from "./calendar"
export * from "./checkbox"
// EXP-1280: THE picture choice (the plan card questions = the eUI ChoiceTiles look).
export * from "./choice-tiles"
export * from "./cn"
export * from "./code-block"
export * from "./collapsible"
export * from "./color-picker"
export * from "./color-swatch-grid"
export * from "./command"
export * from "./composer"
export * from "./composer-frame"
export * from "./context-ring"
export * from "./date-picker"
export * from "./dialog"
export * from "./disclosure-header"
export * from "./diff-counts"
export * from "./dropdown-menu"
export * from "./edited-files-card"
export * from "./emoji-picker"
export * from "./emoji-search"
export * from "./empty-state"
export * from "./entity-chip"
export * from "./entity-preview-card"
export * from "./exponential-logo"
export * from "./fab-chrome"
export * from "./header-action"
export * from "./jump-to-bottom-button"
export * from "./transcript-window"
export * from "./file-diff-card"
export * from "./file-diff-list"
export * from "./file-diff-tree"
export * from "./floating-composer"
export * from "./glass-card"
export * from "./glass-rows"
export * from "./guide-picture-viewer"
export * from "./hover-card"
export * from "./icon-disc"
export * from "./icon-picker"
export * from "./icon-swatch-grid"
export * from "./icon-tooltip"
export * from "./icons.generated"
export * from "./image-actions"
export * from "./image-preview-dialog"
export * from "./annotator"
// EXP-1586: THE lightbox picture, the Exponential UI zoom view.
export * from "./zoomable-image"
export * from "./input"
export * from "./issue-chip"
export * from "./mention-pill"
export * from "./issue-group-band"
export * from "./label"
export * from "./label-colors"
export * from "./live-dot"
export * from "./exponential-ui-app-extension"
export * from "./menu-surface"
// THE menu (trigger | pointer | sheet, MenuEntry[]) and the issue menu's layout.
export * from "./menu"
export * from "./issue-menu"
export * from "./meter"
export * from "./mobile-popover"
export * from "./mobile-work-bar"
export * from "./password-input"
// EXP-1029: the shared picker API (primitive + typed pickers, EXP-1021) —
// the WHOLE directory, so a leaf never edits this file.
export * from "./picker"
export * from "./pill"
export * from "./popover"
// EXP-1248: THE PR row (+ PrNode, PrList trees, StackRail stacks).
export * from "./pr-row"
// EXP-1215: THE confirm/choice prompt.
export * from "./prompt"
// EXP-1097: the sub-issue completion ring.
export * from "./progress"
export * from "./progress-ring"
// SLOP-7: the "Ready to code?" checklist chrome and the repository picker
// body, shared by the web app and the styleguide specimens.
export * from "./readiness-checklist"
// EXP-1196: THE device readiness block (device-doctor.json).
export * from "./device-readiness"
export * from "./search-field"
export * from "./resize-handle"
export * from "./segmented-bar"
export * from "./select"
export * from "./separator"
export * from "./session-dot"
export * from "./session-results"
export * from "./session-results-view"
export * from "./session-chat-view"
export * from "./chats-list"
// Chat 58cb32df (chats.json): THE phone Chats list pieces + the phone tab bar.
export * from "./chat-list"
export * from "./chat-marks"
export * from "./composer-agent-row"
// #EXP-1388: THE bulk action bar capsule (issue list + Chats selection).
export * from "./bulk-bar"
export * from "./phone-tab-bar"
export * from "./phone-dock"
export * from "./page-header"
// EXP-1248: THE session row, small | big.
export * from "./session-row"
// #EXP-1611: the PR's CI faces (Merge pill states, the Checks submenu).
export * from "./pr-checks"
export * from "./sheet"
export * from "./sidebar"
export * from "./skeleton"
export * from "./status-glyph"
export * from "./status-icons"
// EXP-1029: sub-shell navigation for the settings shell (EXP-1020).
export * from "./sub-shell"
export * from "./device-account-panel"
export * from "./switch"
export * from "./scope-picker"
// NEW-2: THE schedule picker (`fixtures/schedule-picker.json`), the rows a
// schedule trigger is edited through ×4.
export * from "./schedule-fields"
export * from "./tabs"
export * from "./team-avatar"
export * from "./textarea"
// EXP-1031: THE toast (sonner + the fixture numbers) and its specimen.
export * from "./toast"
export * from "./tooltip"
export * from "./trace"
export * from "./schedule-run"
export * from "./tree-guides"
export * from "./tree-guides-view"
export * from "./truncate"
export * from "./typeahead"
export * from "./use-keyboard-inset"
export * from "./use-media-query"
export * from "./use-mobile"
// THE usage windows (full | mini | hover), one component ×3 densities.
export * from "./usage-windows"
export * from "./user-avatar"
export * from "./user-message-bubble"
// NEW-77: the voice level (the Exponential UI VoiceWave native as a primitive).
export * from "./voice-wave"
// S-3: THE call surface (the `voice-call` entry; web's full-height call).
export * from "./voice-call-card"
// S-3: the round call buttons, their rows and the call pill (`call-controls`).
export * from "./call-controls"
export * from "./call-view"
export * from "./wave-graph"
export * from "./work-header"
// EXP-1275: THE feedback states (Spinner, InlineStatus, useDelayedFlag,
// FeedbackMark, BlockingOverlay + blockWindow); pending Button and
// SkeletonRows live in ./button and ./skeleton.
export * from "./feedback"
// SLOP-28 (EXP-1259 D4): THE search list (`#` typeahead, the composer
// submenus, the issue pickers, the global search) + its caret popover.
export * from "./search-list"
// EXP-1259 D12-D14: the run transcript's cards — THE Work card (workflow,
// task list, subagent), the code-mode Script card and the comment call card.
export * from "./work-card"
export * from "./script-card"
export * from "./comment-call-card"
// EXP-1270 (EXP-1259 D6): THE Getting started block's face (header + one
// strip of square cards); the app derives the entries and runs the targets.
export * from "./getting-started-list"
// Chat 58cb32df (chats.json): the surface card, transcript divider and phone chat bubble.
export * from "./surface-card"
export * from "./express-message"
// NEW-15: THE phone detail header and its title block (moved from apps/web).
export * from "./mobile-detail-header"
export * from "./header-collapse"
export * from "./phone-header-title"
export * from "./app-markdown"
export * from "./color-mode"
export * from "./message-status-mark"
export * from "./card-design-system"

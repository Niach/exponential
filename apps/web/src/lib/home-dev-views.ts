import { isProductionBuild } from "@/lib/production-build"

// #EXP-2027: the home page's DEV specimens, read off Home's `?dev=`.
// EXP-1259 (DEV-ONLY): `?dev=feedback-states` swaps the page for the six
// feedback kinds side by side, for the view catalog's `feedback-states`
// capture; EXP-1324: `?dev=trace` / `?dev=code-block` the Trace and
// CodeBlock specimens (`?dev=ask-dock` THE ask dock's, FEED-160 `?dev=device-readiness` its specimen, EXP-1280 `?dev=plan-card`
// THE rich plan card's; chat 58cb32df `?dev=chat-list` / `chat-menus` /
// `chat-transcript` / `phone-tab-bar`, #EXP-1384
// `phone-page-header`, #EXP-1388 `chat-selection` the chats.json specimens;
// S-3 `voice-call` / `voice-call-overlay` / `call-controls` the voice-call.json
// ones: web's ringing and in-call surface, the desktop pill, the round
// buttons; EXP-1681 `call-pill` THE floating call pill; #EXP-1804 `ci-run` /
// `runner-settings` the CI run page and runner section over their fixtures'
// specimens; #EXP-2231 `device-sandbox` the sandbox's group, badges and chip; #EXP-2369 `cloud-device` the cloud device's cards, page and limit; #EXP-1611 `pr-checks` the
// Merge pill's check states + the Checks submenu; #FEED-191
// `results-tab` THE Results tab body, `needs-you` THE Needs you list; EXP-1558
// `mention-pill` / `schedule-picker` / `pr-row` / `sealed-locked` the
// styleguide boards the natives shoot as `sg_*`) (identical ×4) for theirs.
// Never parsed in a production build (`isProductionBuild`).
export const DEV_VIEWS = [
  `feedback-states`,
  `trace`,
  `code-block`,
  `ask-dock`,
  `relay-ask`,
  `dock-card`,
  `device-readiness`,
  `plan-card`,
  `elicitation-card`,
  `plan-page`,
  `annotate`,
  `chat-list`,
  `chat-menus`,
  `chat-selection`,
  `chat-transcript`,
  `phone-tab-bar`,
  `phone-page-header`,
  `chat-header`,
  `voice-call`,
  `voice-call-overlay`,
  `call-controls`,
  `call-pill`,
  `pr-checks`,
  `ci-run`,
  // #EXP-2172: THE CI page over ci-page.json's scenario.
  `ci`,
  // #EXP-2214: a merge queue run.
  `ci-run-queue`,
  `runner-settings`,
  `device-sandbox`,
  `cloud-device`,
  // #EXP-2873: a device whose sign-in was ended (devices-list.json `signedOut`).
  `device-signed-out`,
  `results-tab`,
  `needs-you`,
  `mention-pill`,
  `schedule-picker`,
  `pr-row`,
  `sealed-locked`,
] as const
export type DevView = (typeof DEV_VIEWS)[number]

export const devView = (value: unknown): DevView | undefined =>
  !isProductionBuild && DEV_VIEWS.includes(value as DevView)
    ? (value as DevView)
    : undefined


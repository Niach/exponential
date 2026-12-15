// #EXP-2422: the copy a route's kept options read (`head` titles, search
// values), straight from the runtime fixture slices. What a route file keeps
// after code splitting sits in the entry chunk EVERY page loads, so it reads
// these named JSON exports (the bundler keeps only the keys read) instead of
// the domain modules (`session-tree`, `agent-settings`, `apps`, …), which
// carry whole fixtures and their models (≈0.3–1.2 MB each).
import { copy as chatListCopy } from "@exp/domain-contract/fixtures-runtime/chat-list.json"
import { copy as agentSettingsCopy, assistant } from "@exp/domain-contract/fixtures-runtime/agent-settings.json"
import { copy as ciPageCopy } from "@exp/domain-contract/fixtures-runtime/ci-page.json"
import { copy as needsYouCopy, deepLink as needsYouDeepLink } from "@exp/domain-contract/fixtures-runtime/needs-you.json"
import { copy as shareTargetsCopy } from "@exp/domain-contract/fixtures-runtime/share-targets.json"
import { copy as appsCopy, editorTabs, preview } from "@exp/domain-contract/fixtures-runtime/apps.json"

/** chat-list.json `copy` (= `CHATS_LIST_COPY`). */
export const CHATS_TITLES = { title: chatListCopy.title, agents: chatListCopy.agents }
/** agent-settings.json `copy.newAgent` / `assistant.copy.title`. */
export const AGENT_TITLES = { newAgent: agentSettingsCopy.newAgent, assistant: assistant.copy.title }
/** ci-page.json `copy.title` (= `CI_PAGE_COPY.title`). */
export const CI_TITLE = ciPageCopy.title
/** needs-you.json `copy.entry` (= `NEEDS_YOU_COPY.entry`). */
export const NEEDS_YOU_TITLE = needsYouCopy.entry
/** needs-you.json `deepLink`: the search key naming a card (= `NEEDS_YOU_DEEP_LINK`). */
export const NEEDS_YOU_DEEP_LINK = needsYouDeepLink
/** share-targets.json `copy.title`. */
export const SHARE_TITLE = shareTargetsCopy.title
/** apps.json `copy.title` / `copy.newApp`, the editor's tab search key and
 *  preview frames (= `APPS_COPY`, `APPS_EDITOR_TABS.search`, `APPS_PREVIEW.frames`). */
export const APPS_ROUTE = {
  title: appsCopy.title,
  newApp: appsCopy.newApp,
  tabSearch: editorTabs.search,
  frames: preview.frames as readonly string[],
}

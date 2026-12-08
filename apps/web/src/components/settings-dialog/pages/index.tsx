import type { ReactNode } from "react"
import { devicePageDevice } from "@exp/domain-contract/settings-dialog"
import { DeviceSettingsPane } from "@/components/devices/device-page"
import { closeSettings } from "@/lib/settings-dialog-state"
import type { SettingsPageProps } from "@/components/settings-dialog/page-kit"
import { AccountPage, AssistantPage, NotificationsPage, SecurityPage } from "./personal"
import { SettingsGeneral } from "./team-general"
import { SettingsMembers } from "./team-members"
import { SettingsIssues } from "./team-issues"
import { SettingsLabels } from "./team-labels"
import { SettingsStatuses } from "./team-statuses"
import { SettingsRepositories } from "./team-repositories"
import { SettingsMcp } from "./team-mcp"
import { McpActivity } from "./team-mcp-activity"
import { SettingsWidget } from "./team-widget"
import { SettingsStorage } from "./team-storage"
import { SettingsImport } from "./team-import"
import { SettingsPromptsIndex } from "./team-prompts"
import { SettingsPrompt } from "./team-prompt"
import { SettingsNewPrompt } from "./team-prompt-new"
import { SettingsSkillsIndex } from "./team-skills"
import { SettingsSkill } from "./team-skill"
import { SettingsNewSkill } from "./team-skill-new"
import { SettingsDesignSystems } from "./team-design-systems"
import { SettingsDesignSystem } from "./team-design-system"
import { SettingsBoardsIndex } from "./team-boards"
import { SettingsBoard } from "./team-board"
import { SettingsAgentsIndex } from "./team-agents"
import { SettingsAgent } from "./team-agent"
import { SettingsNewAgent } from "./team-agent-new"

// #EXP-2549 (settings-nav.json `dialog`): THE pages of the settings dialog by
// id, each with its sub-pages (`/t/$teamSlug/settings/<id>/<sub>`). The old
// routes' bodies, unchanged, now drawn in the dialog's pane.

type Page = (props: SettingsPageProps) => ReactNode
type Entry = { page: Page; subs?: Record<string, Page>; sub?: Page }

const PAGES: Record<string, Entry> = {
  account: { page: AccountPage },
  assistant: { page: AssistantPage },
  notifications: { page: NotificationsPage },
  security: { page: SecurityPage },
  general: { page: SettingsGeneral },
  members: { page: SettingsMembers },
  issues: { page: SettingsIssues },
  labels: { page: SettingsLabels },
  statuses: { page: SettingsStatuses },
  repositories: { page: SettingsRepositories },
  prompts: { page: SettingsPromptsIndex, subs: { new: SettingsNewPrompt }, sub: SettingsPrompt },
  "design-systems": { page: SettingsDesignSystems, sub: SettingsDesignSystem },
  mcp: { page: SettingsMcp, subs: { activity: McpActivity } },
  skills: { page: SettingsSkillsIndex, subs: { new: SettingsNewSkill }, sub: SettingsSkill },
  widget: { page: SettingsWidget },
  storage: { page: SettingsStorage },
  import: { page: SettingsImport },
  "all-boards": { page: SettingsBoardsIndex, sub: SettingsBoard },
  boards: { page: SettingsBoardsIndex, sub: SettingsBoard },
  agents: { page: SettingsAgentsIndex, subs: { new: SettingsNewAgent }, sub: SettingsAgent },
}

/** Whether the dialog draws this page on web (a device page or an entry). */
export function settingsPageKnown(page: string): boolean {
  return devicePageDevice(page) !== null || page in PAGES
}

export function SettingsPageBody({
  page,
  sub,
  teamSlug,
  search,
  userId,
}: SettingsPageProps & { page: string; userId: string }) {
  const device = devicePageDevice(page)
  if (device !== null) return <DeviceSettingsPane key={device} deviceId={device} userId={userId} onRemoved={closeSettings} />
  const entry = PAGES[page]
  if (!entry) return null
  const Component = (sub && (entry.subs?.[sub] ?? entry.sub)) || entry.page
  return <Component teamSlug={teamSlug} sub={sub} search={search} />
}

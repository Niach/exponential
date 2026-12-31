import {
  PrChecksSpecimen,
  ResultsTabSpecimen,
  useIsMobile,
} from "@exp/ui"
import {
  CodeBlockSpecimen,
  FeedbackStatesSpecimen,
  TraceSpecimen,
  AskDockSpecimen,
  DockCardSpecimen,
  DeviceReadinessSpecimen,
  PlanCardSpecimen,
  ElicitationCardSpecimen,
  PlanPageSpecimen,
  AnnotateSpecimen,
  ChatListSpecimen,
  ChatSelectionSpecimen,
  ChatMenusSpecimen,
  ChatTranscriptSpecimen,
  PhoneTabBarSpecimen,
  ChatHeaderSpecimen,
  PhonePageHeaderSpecimen,
  CallControlsSpecimen,
  VoiceCallPillSpecimen,
  VoiceCallSpecimen,
  VoiceCallTabsSpecimen,
  VoiceOverlayCapsuleSpecimen,
  MentionPillSpecimen,
  SchedulePickerSpecimen,
  PrRowSpecimen,
  SealedLockedSpecimen,
  NeedsYouSpecimen,
  RelayAskSpecimen,
} from "@exp/ui/specimens"
import { CiPageSpecimen } from "@/components/ci/ci-page"
import { CiRunQueueSpecimen, CiRunSpecimen } from "@/components/ci/ci-run-page"
import { RunnerSettingsSpecimen } from "@/components/ci/runner-section"
import { DeviceSandboxSpecimen } from "@/components/devices/device-sandbox-specimen"
import { CloudDeviceSpecimen } from "@/components/devices/cloud-device-specimen"
import { DeviceSignedOutSpecimen } from "@/components/devices/device-signed-out-specimen"
import { PAGE_END_CLEARANCE } from "@/components/team/mobile-tab-bar"
import type { DevView } from "@/lib/home-dev-views"

/** EXP-1857: the web `voice-call` row of five (the fallback replaces
 *  "getting ready"); phones show all six. */
const WEB_CALL_SPECIMENS = [`ringing`, `in call, speaking`, `in call, listening`, `muted`, `in call, falling back`]

/** The `?dev=` page: one specimen board in the page's scroller. */
export function HomeDevView({ dev }: { dev: DevView }) {
  const isMobile = useIsMobile()
  return (
    <div className={`h-full min-h-0 overflow-y-auto p-6 max-md:p-4 ${PAGE_END_CLEARANCE}`}>
      {dev === `trace` ? (
        <TraceSpecimen />
      ) : dev === `ask-dock` ? (
        <AskDockSpecimen />
      ) : dev === `relay-ask` ? (
        <RelayAskSpecimen />
      ) : dev === `dock-card` ? (
        <DockCardSpecimen />
      ) : dev === `device-readiness` ? (
        <DeviceReadinessSpecimen />
      ) : dev === `plan-card` ? (
        <PlanCardSpecimen />
      ) : dev === `elicitation-card` ? (
        <ElicitationCardSpecimen />
      ) : dev === `plan-page` ? (
        <PlanPageSpecimen size={isMobile ? `phone` : `wide`} />
      ) : dev === `annotate` ? (
        <AnnotateSpecimen size={isMobile ? `phone` : `wide`} />
      ) : dev === `chat-list` ? (
        <ChatListSpecimen />
      ) : dev === `chat-menus` ? (
        <ChatMenusSpecimen />
      ) : dev === `chat-selection` ? (
        <ChatSelectionSpecimen />
      ) : dev === `chat-transcript` ? (
        <ChatTranscriptSpecimen single />
      ) : dev === `pr-checks` ? (
        <PrChecksSpecimen />
      ) : dev === `ci` ? (
        <CiPageSpecimen />
      ) : dev === `ci-run` ? (
        <CiRunSpecimen />
      ) : dev === `ci-run-queue` ? (
        <CiRunQueueSpecimen />
      ) : dev === `runner-settings` ? (
        <RunnerSettingsSpecimen />
      ) : dev === `device-sandbox` ? (
        <DeviceSandboxSpecimen />
      ) : dev === `cloud-device` ? (
        <CloudDeviceSpecimen />
      ) : dev === `device-signed-out` ? (
        <DeviceSignedOutSpecimen />
      ) : dev === `results-tab` ? (
        <ResultsTabSpecimen size={isMobile ? `phone` : `wide`} />
      ) : dev === `needs-you` ? (
        <NeedsYouSpecimen />
      ) : dev === `phone-tab-bar` ? (
        <PhoneTabBarSpecimen />
      ) : dev === `phone-page-header` ? (
        <PhonePageHeaderSpecimen />
      ) : dev === `chat-header` ? (
        <ChatHeaderSpecimen />
      ) : dev === `mention-pill` ? (
        <MentionPillSpecimen />
      ) : dev === `schedule-picker` ? (
        <SchedulePickerSpecimen />
      ) : dev === `pr-row` ? (
        <PrRowSpecimen />
      ) : dev === `sealed-locked` ? (
        <SealedLockedSpecimen />
      ) : dev === `code-block` ? (
        <CodeBlockSpecimen />
      ) : dev === `voice-call` ? (
        // voice-call.json `surfaceSpecimens`, each captioned: one row of
        // five on web (EXP-1857: the fallback's device line in place of
        // "getting ready", the ring's other status), all six in one
        // full-width column on phones.
        <div className="grid gap-6">
          <VoiceCallSpecimen
            platform="web"
            names={isMobile ? undefined : WEB_CALL_SPECIMENS}
            className={isMobile ? `grid grid-cols-1 gap-4` : `grid grid-cols-5 items-start gap-3`}
            frameClassName={isMobile ? `h-[640px] w-full` : `h-[704px] w-full`}
          />
          {/* FEED-272: the call's Chat and Voice tabs. */}
          <VoiceCallTabsSpecimen
            platform="web"
            className={isMobile ? `grid grid-cols-1 gap-4` : `grid grid-cols-2 items-start gap-3`}
            frameClassName={isMobile ? `h-[640px] w-full` : `h-[704px] w-full`}
          />
        </div>
      ) : dev === `voice-call-overlay` ? (
        // voice-call-overlay: the push-to-talk capsules, then the pills.
        <div className="grid gap-4">
          <VoiceOverlayCapsuleSpecimen />
          <VoiceCallPillSpecimen />
        </div>
      ) : dev === `call-controls` ? (
        <CallControlsSpecimen />
      ) : dev === `call-pill` ? (
        <VoiceCallPillSpecimen />
      ) : (
        <FeedbackStatesSpecimen />
      )}
    </div>
  )
}

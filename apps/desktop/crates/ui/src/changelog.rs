//! The in-app changelog (EXP-723) — the desktop half of EXP-164's "What's
//! new".
//!
//! The web app keeps the whole history in `apps/web/src/lib/changelog.ts` and
//! surfaces the HEAD entry as a dismissable card in its sidebar footer. The
//! desktop shows the same card in the rail footer, so it needs the same head
//! entry — mirrored here as a const rather than fetched, because the app must
//! be able to say what is new in the build the user is actually running (an
//! older desktop pinned to an older release must not advertise a newer web
//! entry).
//!
//! **The mirror is a contract**: [`LATEST`] is a verbatim copy of
//! `CHANGELOG[0]` — id, date, title, summary and body — and
//! `apps/web/src/lib/changelog-desktop-mirror.test.ts` reads this file and
//! fails the web suite when the ids or titles drift. Prepending a web entry
//! means updating this const in the same commit.
//!
//! Dismissal state is the per-install `settings.json` key `changelogSeenId`
//! (the desktop analog of the web's per-device `changelog-seen.ts`): the card
//! renders while the stored id differs from [`LATEST`]'s, and both the ✕ and
//! opening the dialog store it.

use gpui::{
    div, px, size, App, AppContext as _, IntoElement, ParentElement as _, Render,
    Styled as _, Window,
};
use gpui_component::{v_flex, ActiveTheme as _};

use crate::coding_flow;
use crate::native_dialog::{self, DialogContent, DialogSpec};

/// One changelog entry — the `ChangelogEntry` interface of
/// `apps/web/src/lib/changelog.ts`, field for field.
pub(crate) struct ChangelogEntry {
    /// Stable slug and dismissal key. Never reused.
    pub id: &'static str,
    /// ISO date, display only.
    pub date: &'static str,
    pub title: &'static str,
    /// One-line card preview (rendered truncated).
    pub summary: &'static str,
    /// GFM markdown, rendered read-only in the dialog.
    pub body: &'static str,
}

/// The head entry of the web `CHANGELOG` — see the module docs: this is a
/// verbatim mirror, gated by a web-side test.
pub(crate) const LATEST: ChangelogEntry = ChangelogEntry {
    id: "2026-12-03-app-catalogs",
    date: "2026-12-03",
    title: "Apps can bring their own components and theme",
    summary: "An app package can now ship its own components, built from the standard ones, and its own theme, and they look the same on the web, desktop, iPhone and Android.",
    body: r#"- **Own components**: an app brings a catalog of components composed from the standard set (an invoice page, a booking table), pinned to its exact content.
- **Safe by design**: these components only arrange what the app hands them; they never load data, call out or bring new drawing code.
- **Own theme**: an app's or catalog's theme builds on a built-in one and changes its colours, corners and spacing everywhere the app runs."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_419: ChangelogEntry = ChangelogEntry {
    id: "2026-12-03-web-chats-faster",
    date: "2026-12-03",
    title: "The web Chats list builds faster",
    summary: "On accounts with many chats, the web app builds the Chats list without re-reading every message for every row, and the Android home-screen widget no longer re-reads every chat on each refresh.",
    body: r#"- **Chats list (web)**: each row reads only its own chat's messages and read mark.
- **Android widget**: only a chat that changed is read again when the widget refreshes."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_BEFORE_WEB_CHATS_FASTER: ChangelogEntry = ChangelogEntry {
    id: "2026-12-03-ios-chats-no-freeze",
    date: "2026-12-03",
    title: "The iPhone Chats list no longer freezes",
    summary: "On accounts with many chats, the iPhone app no longer freezes for seconds while it syncs or when you come back to it.",
    body: r#"- **Chats list**: each row reads only its own chat's messages, so the list builds in milliseconds instead of seconds on a busy account.
- **Coming back**: returning to the app after a while no longer stalls it while the changes since then arrive."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_BEFORE_IOS_CHATS_NO_FREEZE: ChangelogEntry = ChangelogEntry {
    id: "2026-12-03-needs-you-no-freeze",
    date: "2026-12-03",
    title: "No more freezes from the sidebar's Needs you count",
    summary: "The desktop app no longer stalls while it saves which devices may read your chats, on a full or busy disk.",
    body: r#"- **Needs you stays live**: the sidebar and the app icon count Needs you without waiting for this device's trust file to reach the disk.
- **Full disks**: a disk that is full or slow no longer freezes the window for seconds."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_BEFORE_NEEDS_YOU_NO_FREEZE: ChangelogEntry = ChangelogEntry {
    id: "2026-12-03-team-setup",
    date: "2026-12-03",
    title: "Setting up a team, step by step",
    summary: "A new team now gets the same guided setup as your first one: name and image, board, people and devices, with anything optional skippable.",
    body: r#"- **New team**: start it from the team switcher; take your linked GitHub repositories and shared servers over from the team you came from.
- **People**: invite by email, by link, or pick people from your other teams.
- **Devices**: choose which of your servers to share, with the sandbox shown before you share.
- **Joining**: an invite shows the team, who invited you and its members, then walks you through your devices; the same steps on web, desktop, iOS and Android."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_BEFORE_TEAM_SETUP: ChangelogEntry = ChangelogEntry {
    id: "2026-12-03-desktop-cli-0-14-194",
    date: "2026-12-03",
    title: "Desktop and CLI 0.14.194: steadier sessions",
    summary: "Desktop and CLI 0.14.194: a session's agent is decided once at start, memory comes back after a session ends, a start refused for memory starts again by itself, failed MCP servers reconnect, and resumes are picked up.",
    body: r##"- **The agent you chose**: a session's agent is decided once when it starts, never the machine's default.
- **Memory comes back**: sessions that ended give their memory back, and a start refused for lack of memory starts again by itself once there is room.
- **MCP servers reconnect**: a failed MCP server is reconnected and gets 90 seconds to connect.
- **Resumes are picked up**, and a message that was left without a run gets a new one."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_418: ChangelogEntry = ChangelogEntry {
    id: "2026-12-03-audio-player-inline",
    date: "2026-12-03",
    title: "Audio plays inline in chats and apps",
    summary: "An audio player in a chat card or an app plays right where it is on desktop, Android, iOS and the web, and can start at a given moment.",
    body: r#"- **Plays inline**: an uploaded recording in a chat card or an app plays in place on the desktop app and Android too; a file that can't play says so instead of staying silent.
- **Start at a moment**: an app can start a recording at the point a sound happened, and attachments carry their length, so the clock shows it before you press play.
- **Compact player**: a small play control with its clock fits at the end of a list row."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_BEFORE_AUDIO_PLAYER: ChangelogEntry = ChangelogEntry {
    id: "2026-12-03-android-chats-faster",
    date: "2026-12-03",
    title: "The Android Chats list builds faster",
    summary: "On accounts with many chats, the Android app builds the Chats list in milliseconds while it syncs, instead of re-reading every message for every row.",
    body: r#"- **Chats list**: each row reads only its own chat's messages and read mark, so a sync on a busy account no longer redoes the whole list's work for every chat."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_BEFORE_ANDROID_CHATS_FASTER: ChangelogEntry = ChangelogEntry {
    id: "2026-12-03-end-spares-working-sessions",
    date: "2026-12-03",
    title: "Ending a session no longer stops its working children",
    summary: "A session below the one you end that is still working keeps running, finishes its turn, pushes and ends itself; every end now says who ended it and why.",
    body: r#"- **Working children keep going**: ending a session stops only what is idle below it; a child mid-turn (and the sessions above it) keeps running and is told to finish, commit, push and end itself.
- **Every end says why**: a session that ends shows who ended it (a person, or the session that called End), why, and where its work is (its branch, and the leftover branch its device saves uncommitted work to).
- **Its parent hears the same**: the report a parent gets names who ended its child instead of a bare "Ended without a summary.""#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_BEFORE_END_SPARES_WORKING_SESSIONS: ChangelogEntry = ChangelogEntry {
    id: "2026-12-03-computer-use-to-agents",
    date: "2026-12-03",
    title: "Computer use when you message an agent",
    summary: "The composer's Computer use switch now also works when you message an agent, and the sessions it starts for you get it too.",
    body: r#"- **Message an agent with Computer use**: the + menu shows the Computer use switch when you message an agent whose device offers computer use, on the home composer and in the agent's chat.
- **Kept for the conversation**: the switch starts from your conversation with that agent, and a change applies to it from that message on.
- **Sessions it starts**: sessions the agent starts for you follow the same setting."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_BEFORE_COMPUTER_USE_TO_AGENTS: ChangelogEntry = ChangelogEntry {
    id: "2026-12-03-leave-team-lands",
    date: "2026-12-03",
    title: "Leaving a team takes you out of it",
    summary: "After Leave team the app goes back to Home or your team list, and the team disappears at once from the team list, the switcher, the sidebar and Needs you.",
    body: r#"- **No empty Members page**: once you leave, the app leaves the team's screens instead of staying on its member list.
- **Gone at once**: the team and its boards, sessions and members leave your device straight away and stay gone after sync.
- **On every app**: web, desktop, iOS and Android behave the same; if leaving fails you see why and nothing changes."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_BEFORE_LEAVE_TEAM_LANDS: ChangelogEntry = ChangelogEntry {
    id: "2026-12-03-design-systems",
    date: "2026-12-03",
    title: "Design systems for your team",
    summary: "Settings › Design systems: your team's look as tokens, guidance and extensions, with a live specimen, an editor chat and imports from CSS, Tailwind, apps and screenshots.",
    body: r#"- **Specimen**: every design system shows its components and two sample screens in light and dark, painted with that version's tokens.
- **Editor**: chat with an agent beside the live preview, or change colours, type, radius, spacing, motion and icons yourself; save a draft, publish a version, make it the team default.
- **Imports**: paste CSS variables or a Tailwind config, pick an app or an App Express package, or attach a screenshot; each import lists what it could not map or had to guess."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_BEFORE_DESIGN_SYSTEMS: ChangelogEntry = ChangelogEntry {
    id: "2026-12-03-apps-format-7-native",
    date: "2026-12-03",
    title: "Desktop and phones run apps on App Express",
    summary: "Desktop, iOS and Android read every app as its format 7 App Express package: its actions run in the engine on the device, one checked transaction each.",
    body: r#"- **Same engine everywhere**: a button in an app runs its action in the App Express engine on your device; a failed check changes nothing and its message shows as a toast.
- **Format 7 only**: the app screens read each app's format 7 version; editors preview the draft, everyone else runs the published version.
- **Offline**: records an action writes still queue while you are offline and land in one batch."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_BEFORE_FORMAT_7_NATIVE: ChangelogEntry = ChangelogEntry {
    id: "2026-12-03-answer-attachments",
    date: "2026-12-03",
    title: "Attach pictures and files when you answer",
    summary: "Answering a question or a plan, you can attach pictures and files the way you do in the composer: pick them, paste them or drop them on the card.",
    body: r#"- **Where**: in a question's free text, a plan question's own answer and the plan's notes, on the pinned card and the plan page.
- **Like the composer**: a picture leaves an [Image #N] marker where you typed, the X takes it back out, and the same limits apply.
- **The agent gets them**: they reach it with your answer, as files it can open and pass on."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_BEFORE_ANSWER_ATTACHMENTS: ChangelogEntry = ChangelogEntry {
    id: "2026-12-03-team-scope-picker",
    date: "2026-12-03",
    title: "Pick several teams without the picker closing",
    summary: "The composer's team pill now stays open while you check teams, has All teams and Only this team shortcuts, and is the one place the pick shows.",
    body: r#"- **Stays open**: check and uncheck as many teams as you like; Escape, a click outside or Done on phones closes it.
- **Shortcuts**: All teams and Only this team sit above the list; on a computer Space toggles the highlighted team and Enter closes.
- **One pill**: the row of team chips above the composer is gone; hover the pill (or ask VoiceOver/TalkBack) for every picked team."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_BEFORE_SCOPE_PICKER: ChangelogEntry = ChangelogEntry {
    id: "2026-12-03-decision-card-full-question",
    date: "2026-12-03",
    title: "Read a long question in full",
    summary: "A question pinned over the composer now shows all of it, wrapped and formatted, with its answers right below.",
    body: r#"- **The whole question**: the open card wraps a long question over as many lines as it needs, with its formatting; a very long one scrolls inside the card while the answers stay in view.
- **Folded stays one line**: the folded card still shows the question's first line; a tap anywhere on it opens it."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_BEFORE_FULL_QUESTION: ChangelogEntry = ChangelogEntry {
    id: "2026-12-03-apps-format-7",
    date: "2026-12-03",
    title: "Apps run on App Express (format 7)",
    summary: "Every app now runs as a format 7 App Express package: actions run as one checked transaction, and app editors write format 7 versions.",
    body: r#"- **One engine**: on the web, an app's actions run in the App Express engine; a check that fails changes nothing and its message shows as a toast.
- **Your apps moved**: each app's published version and draft were converted to format 7; the old versions stay in its history.
- **Templates**: the gallery's apps install as signed format 7 packages.
- **Older apps on phones and desktop**: until those update, they keep running each app's last version from before today."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_BEFORE_FORMAT_7: ChangelogEntry = ChangelogEntry {
    id: "2026-12-02-local-app-install",
    date: "2026-12-02",
    title: "Install signed App Express apps from a file",
    summary: "Desktop: New, App, Install from file installs a signed format 7 app on this device, after a consent sheet for its ports.",
    body: r#"- **Install from file**: New, App, Install from file… checks the package's signature and content address, then shows what its ports may do; you allow each one.
- **Runs on this device**: actions run as one transaction each; a failed check changes nothing and its message shows as a toast. Mail and file writes leave only after a commit.
- **Local for now**: these apps stay on the device that installed them."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_BEFORE_LOCAL_APPS: ChangelogEntry = ChangelogEntry {
    id: "2026-12-02-merge-train-run-gates",
    date: "2026-12-02",
    title: "The merge train never lands a red batch",
    summary: "A batch lands only once every check of its train run is green, also on a repository that names no required check, and a lock file merged into duplicate entries bounces.",
    body: r#"- **Its own run gates it**: when the base names no required check, every check of the train's run must pass before the batch lands; a red one bounces it, a queued one waits.
- **Exactly what was tested**: the base moves to the tested commit itself, and no CI runner online is no longer read as a pass.
- **Lock files**: a `Cargo.lock` two PRs both changed that git merged into the same package listed twice bounces that PR on `Cargo.lock` instead of breaking the base."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_417_VOICE_GPU: ChangelogEntry = ChangelogEntry {
    id: "2026-12-02-desktop-cli-0-14-193-android",
    date: "2026-12-02",
    title: "Desktop and CLI 0.14.193 and Android 0.14.165: a GPU that's busy is never written off",
    summary: "Desktop and CLI 0.14.193 and Android 0.14.165: the desktop app keeps a busy GPU, and Android gets free 500 MB teams, file drops, one team picker and plans above the composer.",
    body: r##"- **A busy GPU is never written off**: the desktop app no longer falls back to software rendering when the GPU is only busy, and "No usable GPU" says what it found and why.
- **Android catches up**: Exponential is free with 500 MB per team, drop files into any composer, one team picker everywhere with issue moves between teams, plans and questions above the composer, card links that open where they point, and the # menu listing every team.
- **Ultracode is gone** from every app."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_417: ChangelogEntry = ChangelogEntry {
    id: "2026-12-02-voice-busy-gpu",
    date: "2026-12-02",
    title: "Voice no longer gives up on a busy GPU",
    summary: "A GPU that was busy for a few minutes no longer turns the voice off for a month, and No usable GPU now says what was found and why.",
    body: r#"- **Busy is not slow**: a GPU that spoke fine here before is retried while another job keeps it busy, never written off; a warm-up that still beats real time speaks.
- **Says why**: the Speech row reads what the device found, such as `No usable GPU · Intel UHD Graphics found: the voice runs on NVIDIA GPUs only on Linux` or `… has 2.1 GB: the voice needs 4.0 GB of GPU memory`.
- **Back on**: machines that were written off as too slow test their GPU again."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_416_ULTRACODE: ChangelogEntry = ChangelogEntry {
    id: "2026-12-02-ultracode-removed",
    date: "2026-12-02",
    title: "Ultracode is gone",
    summary: "The Ultracode switch is removed from the composer, device settings and agent settings on every platform.",
    body: r#"- **One less switch**: the + menu, launch options and device settings no longer offer Ultracode; pick an effort instead.
- **Older apps keep working**: a session started from an older app runs at its picked effort."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_415_SHARING: ChangelogEntry = ChangelogEntry {
    id: "2026-12-02-desktop-cli-0-14-192",
    date: "2026-12-02",
    title: "Desktop and CLI 0.14.192: your desktop app runs your team's git jobs",
    summary: "Desktop and CLI 0.14.192: share the desktop app with a team, and its CI runner runs eCode's git jobs like the server daemon.",
    body: r##"- **Share your desktop app with a team**: like a server; agents can share or unshare a device and switch its CI runner. See "Share your desktop app with a team" below.
- **The desktop runner runs eCode's git jobs**: pushes and merge-train landings on repositories hosted by Exponential run on a team's desktop app, not only on a server daemon."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_415: ChangelogEntry = ChangelogEntry {
    id: "2026-12-02-desktop-sharing",
    date: "2026-12-02",
    title: "Share your desktop app with a team",
    summary: "The desktop app can now be shared with your teams like a server, and the agent can share or unshare a device and switch its CI runner for you.",
    body: r#"- **Desktop sharing**: turn a team on under Sharing in a desktop device's settings; teammates' sessions on it run in the sandbox.
- **CI for shared teams**: a device's CI runner also serves the teams it is shared with.
- **Agents**: exponential_devices can share and unshare a device and switch its CI runner, with the owner's rights."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_414_ECODE: ChangelogEntry = ChangelogEntry {
    id: "2026-12-02-desktop-runner-ecode-jobs",
    date: "2026-12-02",
    title: "Your desktop runner now also runs hosted repositories' git jobs",
    summary: "A Linux computer running CI in its Exponential app now also plans, composes and lands CI for repositories hosted on Exponential, so they no longer need a separate daemon.",
    body: r#"- **Hosted repositories work again**: the app's runner reads a push's pipeline, composes the merge train and squashes or rebases the pull requests it lands.
- **Same limits as jobs**: these git jobs run apart from the app's data, with your runner's memory cap.
- **Out of your way**: the heavy ones wait while a game or a full-screen app runs; quick reads always answer."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_413_PLANS: ChangelogEntry = ChangelogEntry {
    id: "2026-12-02-plans-stay-open",
    date: "2026-12-02",
    title: "A new plan no longer closes a waiting one",
    summary: "When an agent posts a second plan while another still waits on you, both stay open until you answer each.",
    body: r#"- **Nothing lost**: an earlier plan, with its open questions, stays waiting above the composer and in Needs you when the agent posts another one.
- **Answer each**: step between the waiting plans and decide them one at a time.
- **Revisions stay one card**: an agent that rewrites its latest plan edits that card in place."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_412_DC: ChangelogEntry = ChangelogEntry {
    id: "2026-12-02-decision-card",
    date: "2026-12-02",
    title: "Plans and questions wait above the composer",
    summary: "A waiting plan or question now sits open right above the chat box, one page at a time, and the plan page reads the same way.",
    body: r#"- **Right where you type**: a plan or question waiting on you is a quiet card directly above the composer, in every chat and session. Fold it to one row when you want the room.
- **One page at a time**: Back and Next step through the plan's pages; the last page, Review, lists your answers with a notes field, then Request changes or Approve.
- **The plan page pages too**: an outline of the pages on the left, the page with its steps on top, and the same Review at the end.
- **Fewer chips**: the waiting chips in the chat header are gone; Needs you shows how many pages and questions a plan has."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_411_TAP: ChangelogEntry = ChangelogEntry {
    id: "2026-12-02-phone-tap-areas",
    date: "2026-12-02",
    title: "Easier to tap on phones",
    summary: "Buttons, checkboxes, switches, chips and rows in agent cards now answer a tap anywhere within 44 points, without changing how they look.",
    body: r#"- **Bigger tap areas**: on phones, small controls in agent cards answer taps around them up to 44 points, so you hit them more easily.
- **Same look**: nothing moves or grows on screen, and a tap that lands right on a neighbour still goes to that neighbour.
- **Everywhere**: the same in the phone-sized web app, on iPhone and on Android. The desktop app and wide windows stay as they are."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_411_DM: ChangelogEntry = ChangelogEntry {
    id: "2026-12-01-device-models",
    date: "2026-12-01",
    title: "See and manage your device's local models",
    summary: "Settings on the desktop app gain This device › Models: every model the machine holds, its size, state and download progress, also from your phone and the web.",
    body: r#"- **This device › Models**: voice models (speech to text, voice activity, speech, wake word) and the speech runtime, each with its version, size and hardware need, plus how much disk they take.
- **Progress and errors**: a download shows its progress; a failed one shows why and can be retried right away.
- **From anywhere**: a desktop's settings on the web, iPhone and Android show the same list, and Retry reaches the machine."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_411: ChangelogEntry = ChangelogEntry {
    id: "2026-12-02-no-side-pane",
    date: "2026-12-02",
    title: "No more side pane: tabs, details and settings as pages",
    summary: "A chat's Issues, Sessions and Results tabs now fill the screen, and an opened issue, session or plan is its own page with Back.",
    body: r#"- **Whole pages**: Issues, Sessions and Results switch the whole content instead of opening next to the chat.
- **Back**: an issue, a session or a plan you open is its own page; Back returns to where you were.
- **Session details**: the … menu of a chat has Session details: its device, model, account, branch, pull request and issues.
- **Settings pages**: Agent settings and App settings open as their own pages.
- **Apps**: the app editor keeps the chat next to the live Preview; Data, Events and Versions fill the screen."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_411_A: ChangelogEntry = ChangelogEntry {
    id: "2026-12-01-card-links-open-chats",
    date: "2026-12-01",
    title: "Links in agent cards open where they point",
    summary: "A row, link or button in an agent's card that points at a chat of another of your teams now opens that chat.",
    body: r#"- **Cards that link**: an agent's card (like the Assistant's Needs you list) opens the chat a row, link or button points at, also when that chat is in another of your teams.
- **Everywhere**: the same on the web, the desktop app, iPhone and Android."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_411_B: ChangelogEntry = ChangelogEntry {
    id: "2026-12-01-code-mode-built-ins",
    date: "2026-12-01",
    title: "Agents' scripts run commands and edit files",
    summary: "Code mode scripts in Claude and Codex sessions can now run shell commands and read, edit and search files in the session's worktree, not only call tools.",
    body: r#"- **Shell and files in one script**: an agent can batch shell commands, reads, edits, writes and searches in one script instead of one call each.
- **Same limits**: everything stays inside the session's worktree, with the session's own permissions, sandbox and time limits.
- **In the script card**: commands and file edits show as their own rows, like Ran command or Edited file."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_410: ChangelogEntry = ChangelogEntry {
    id: "2026-12-01-issue-refs-every-team",
    date: "2026-12-01",
    title: "Type # to find issues of all your teams",
    summary: "The # issue search in every editor and composer now lists the issues of all your teams, your current team first.",
    body: r#"- **Every team**: type # in a comment, a description or a chat and the list shows the issues of all your teams. Your current team's come first, then the others, each with its team's name.
- **Type the identifier**: typing another team's full identifier, like LAB-1, puts that issue on top.
- **Pills everywhere**: a #LAB-1 of another team now shows as a pill and opens its issue."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_409: ChangelogEntry = ChangelogEntry {
    id: "2026-12-01-team-picker-and-move",
    date: "2026-12-01",
    title: "One team picker, and issues move between teams",
    summary: "Every place that picks a team or a board now uses the same picker with a smart default, and an issue can move to a board of another team.",
    body: r#"- **One picker**: the chat composer, New issue and Share to show where things go in one pill. Open it to search every team and board; your recent ones come first.
- **Smart default**: it starts on the board or team you are looking at, then where you last were.
- **It reads along**: mention an issue (#EXP-12 or its link) or paste a GitHub repository link in a new chat or a new issue, and the pill moves to that team or board, flashes and says why. A pick by hand stays.
- **Keyboard**: ⌘⇧E (Ctrl+Shift+E) opens the picker where you are typing.
- **Move to another team**: Move to board lists the boards of all your teams. A dialog first shows what changes: the new identifier, status, labels, assignee, subscribers and relations.
- **What blocks a move**: an issue with a live session or an open pull request stays in its team until those are done."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_408: ChangelogEntry = ChangelogEntry {
    id: "2026-12-01-free-for-everyone",
    date: "2026-12-01",
    title: "Exponential is free, with 500 MB per team",
    summary: "There is no paid plan any more: every team on the cloud gets unlimited members and widgets, 25,000 app records and 500 MB of storage.",
    body: r#"- **No seats**: invite as many people as you like. The Team plan and its seat billing are gone.
- **500 MB per team**: attachments, session results, hosted repositories and CI logs share it. Settings → Storage shows the use and lets owners delete files.
- **Over 500 MB**: nothing is deleted. Everything stays readable; new uploads wait until the team is under its budget again.
- **More storage**: coming soon.
- **Self-hosted**: unchanged, free and without limits."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_407: ChangelogEntry = ChangelogEntry {
    id: "2026-12-01-drop-files-into-composers",
    date: "2026-12-01",
    title: "Drop files into any composer",
    summary: "Drag files from your computer onto the Assistant, a chat or a comment box: the box lights up while you hover and the files attach like a pick.",
    body: r#"- **Everywhere you attach**: the Assistant home, a new chat, every chat and an issue's comment box take dropped files, on the web, the desktop app, iPad and Android.
- **You see where they land**: while files hover a composer its border and fill light up; dropped images get their [Image #N] placeholder like a pasted one.
- **Same rules as the picker**: several files at once, the same size and count limits, the same messages when a file is refused.
- **No lost page**: on the web a file dropped beside the composer no longer opens in the tab."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_406: ChangelogEntry = ChangelogEntry {
    id: "2026-12-01-desktop-cli-0-14-191-android",
    date: "2026-12-01",
    title: "A sandbox for shared devices, faster tab switches, and a calmer CI page",
    summary: "Desktop and CLI 0.14.191, Android 0.14.164 and iOS 0.14.150 (after App Store review): a sandbox for shared team devices, tab switches without waits, a calmer CI page, and code view on big repositories.",
    body: r##"- **A sandbox for shared team devices**: sessions that teammates start on a shared machine run in a sandbox.
- **Tab switches without waits** on web and desktop; on Android the Assistant tab keeps its chat.
- **A calmer CI page**: Overview, Needs you and Running now, and a CI badge that means something.
- **Code view on big repositories**: every branch, slash-named branches open, the ref picker searches, and Go to file focuses its field.
- **Issue chips** in chat show their preview on hover again.
- **Apps**: an app's calls default to its own team, and app components draw on every platform.
- **Long sessions**: a capped transcript trims its oldest lines instead of freezing."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_405: ChangelogEntry = ChangelogEntry {
    id: "2026-12-01-device-page-account-limits",
    date: "2026-12-01",
    title: "Device page: every account shows its Fable limit and reset",
    summary: "On the desktop app's device page each account now shows the same limits as on the web: 5h, Week and the Fable window, with when each window resets.",
    body: r#"- **Same row everywhere**: the Accounts rows on the device page draw the same compact limits on the desktop app and the web: 5h, Week and the per-model window such as Fable, each with its percentage.
- **Reset times**: the 5h and Week bars say when they reset ("resets in 2d 11h") under the bar.
- **Lined up**: every account's bars sit at the same width, so they line up down the list. On a phone-sized browser they move under the email."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_404: ChangelogEntry = ChangelogEntry {
    id: "2026-12-01-web-opens-from-disk",
    date: "2026-12-01",
    title: "The web app opens from your browser's own copy",
    summary: "Reloading the web app shows your boards, chats and issues at once from a copy kept in the browser, and it opens and reads without a connection.",
    body: r#"- **Opens at once**: a reload or a new visit paints your teams, boards, issues and chat list from a copy in the browser, then catches up with the server.
- **Reads offline**: with the server out of reach the app still opens and shows what it last synced, under the "Can't reach the server" banner. Changes still need a connection.
- **One tab keeps the copy**: other tabs of the same browser load from the server as before.
- **Signing out removes it**: the copy is per account, and a sign-out or another account signing in deletes it from the browser. Sealed chat content is stored sealed."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_403: ChangelogEntry = ChangelogEntry {
    id: "2026-12-01-ci-overview",
    date: "2026-12-01",
    title: "A calmer CI page",
    summary: "The CI page opens on an overview: what needs you, what is running now, then every finished run by day. The CI badge counts only what needs you.",
    body: r#"- **Overview first**: Needs you lists your open pull requests whose checks failed or that the merge queue sent back or put on hold, plus any release build that failed, each with Open log or Resume. Running now shows the merge queue's batch with its time left and every live run.
- **One list, one filter bar**: finished runs are grouped by day, with a Kind filter (pull requests, merge queue, releases, branches) in place of the old Pull requests and Releases tabs.
- **Merge queue**: one caption per repository instead of four number tiles; repositories with nothing queued fold into Quiet.
- **The CI badge**: it counts only what needs you, and shows nothing otherwise. It no longer counts old branches whose last run failed."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_402: ChangelogEntry = ChangelogEntry {
    id: "2026-11-30-apps-team-default",
    date: "2026-11-30",
    title: "Apps start sessions in their own team",
    summary: "An app's button that starts a session or calls an Exponential operation now runs in the app's team without naming it.",
    body: r#"- **Team by default**: an app's Exponential operations that take a team (starting a new session, team events, devices, apps) use the app's own team when the package names none, so a package works in any team it is installed in.
- **The app's team in packages**: the new `exp:team` source gives a package its team's id, slug and name, read in an action as `data.team.id`."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_401: ChangelogEntry = ChangelogEntry {
    id: "2026-11-30-device-sandbox",
    date: "2026-11-30",
    title: "A sandbox for shared team devices",
    summary: "Teammates' sessions on a machine you share with your team now run in a sandbox: no access to your files, logins, local network or screen.",
    body: r#"- **Sandbox switch**: Device settings of a shared server have a Sandbox switch. The first share turns it on, and turning it off asks first.
- **What a sandboxed session sees**: its own worktree, a separate copy of the repository per team, its team's build caches and one login's short-lived token. It reaches the internet, but not your home folder, SSH keys, other logins, your local network, VPN, docker or screen.
- **Allowed hosts**: let sandboxed sessions reach chosen hosts on your network, such as a package registry, as host:port.
- **Badges**: shared devices show Sandboxed, Full access or Sandbox unavailable, and a sandboxed session says so in its header.
- **Already shared machines**: the sandbox is on for them now, and their owners get a notification. It runs on Linux servers; elsewhere teammates' sessions wait until the owner allows full access."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_400: ChangelogEntry = ChangelogEntry {
    id: "2026-11-29-hosted-repos-cleaner-trains",
    date: "2026-11-29",
    title: "Hosted repositories: tidier merge queue, one CI run per landing",
    summary: "A landing on a hosted repository runs CI once, leaves no merge queue branch behind, and its pull request replies show your own CI's checks.",
    body: r#"- **One CI run per landing**: a pull request the merge queue lands no longer runs CI a second time on the default branch when the queue already tested that commit.
- **No leftover branches**: the merge queue deletes its `exp-train/…` branch once a batch lands or stops.
- **Checks on hosted pull requests**: agents read your own CI's checks on a hosted pull request instead of a note about GitHub.
- **Repository sharer**: whoever creates a hosted repository can manage it, as with a connected GitHub repository."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_399: ChangelogEntry = ChangelogEntry {
    id: "2026-11-29-apps-and-cards-a2ui-1",
    date: "2026-11-29",
    title: "Apps and cards speak A2UI 1.0",
    summary: "Apps and cards now speak A2UI 1.0; your apps and chat cards move over on their own.",
    body: r#"- **A2UI 1.0**: apps and cards now speak A2UI 1.0, and only that. Your apps and chat cards move over on their own.
- **Older encrypted cards**: a card from before this release in an encrypted chat cannot be moved and shows a short line instead of its view; its title, question and plan text stay."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_398: ChangelogEntry = ChangelogEntry {
    id: "2026-11-29-desktop-cli-0-14-189-android-ede",
    date: "2026-11-29",
    title: "The CI page around the merge queue, Inter on your phone, and a smoother desktop",
    summary: "Desktop and CLI 0.14.189, Android 0.14.162 and Exponential Desktop 0.2.42: the CI page built around the merge queue, Inter on Android, a desktop app that stays responsive, and the Windows app again.",
    body: r##"- **The CI page around the merge queue**: Merge queue, Pull requests, Releases and Runners, and pull request rows fold their runs.
- **Code views**: files and blame from GitHub and hosted repositories load faster and look like GitHub's.
- **Inter on Android**: the same typeface, sizes and spacing as the web, with real italics. iOS follows after App Store review.
- **A smoother desktop app**: no more freezes while a busy machine syncs, and idle windows stop redrawing on X11.
- **Windows is back**: the Windows app updates to 0.14.189.
- **Exponential Desktop 0.2.42**: System Settings' Exponential category opens your account and team pages, taskbar buttons group by application, and computer-use steps are easier to read."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_397: ChangelogEntry = ChangelogEntry {
    id: "2026-11-29-smoother-desktop",
    date: "2026-11-29",
    title: "A smoother desktop app on busy machines",
    summary: "The desktop app no longer freezes for seconds while sessions, messages and devices sync on a machine running many agents.",
    body: r##"- **Session pickup off the main thread**: deciding which sessions this machine runs now happens in the background, so a busy machine's disk no longer stalls the window.
- **A lighter sidebar**: the sidebar no longer copies every session and pull request on each update, and its CI and repository marks are reused until a run or pull request moves.
- **A lighter session dock**: the dock and the composer stop rereading this machine's run records on every frame."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_396: ChangelogEntry = ChangelogEntry {
    id: "2026-11-28-ci-merge-queue",
    date: "2026-11-28",
    title: "The CI page, sorted out",
    summary: "CI has four tabs now: Merge queue, Pull requests, Releases and Runners. The merge queue shows what is being tested, what is next, what was sent back and why, and what landed.",
    body: r##"- **Merge queue first**: what is being tested right now, on which commit of main, and about how long it has left; what is next in line; what was sent back, with Open log one click away; what landed.
- **"Merge train" is now "Merge queue"** everywhere you see it.
- **Pull requests**: one row per pull request with its latest result and its place in the merge queue.
- **Releases**: tag builds, release suites, nightlies and runs on main, on their own tab.
- **Run pages say why they ran**: a merge queue run lists each pull request it tested and what happened to it."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_395: ChangelogEntry = ChangelogEntry {
    id: "2026-11-28-inter-on-phones",
    date: "2026-11-28",
    title: "Inter on iPhone and Android",
    summary: "The iOS and Android apps now draw their text in Inter at the same sizes and spacing as the web and desktop apps, and agent views on phones use it too.",
    body: r##"- **One typeface everywhere**: iPhone and Android switch from the system font to Inter, the face of the web and desktop apps.
- **The same type scale**: body, labels, captions and titles use the shared sizes with the web's letter spacing, and Dynamic Type still scales them on iPhone.
- **Agent views match**: generated views and their controls on phones draw Inter as well."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_394: ChangelogEntry = ChangelogEntry {
    id: "2026-11-28-lighter-linux-desktop",
    date: "2026-11-28",
    title: "Lighter desktop app on Linux",
    summary: "On Linux the desktop app now sits at almost no CPU while nothing changes, and its first window opens faster.",
    body: r##"- **Idle means idle**: a still window stops redrawing until something changes, so it uses a fraction of the CPU it did.
- **Faster start**: the app picks its graphics card without starting OpenGL first and reads the system fonts in the background.
- **Less memory**: about 25 MB less and less than half the threads."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_393: ChangelogEntry = ChangelogEntry {
    id: "2026-11-28-ede-taskbar-ungrouped",
    date: "2026-11-28",
    title: "One taskbar button per window, if you like",
    summary: "Exponential Desktop: System Settings › Panel can turn off \"Group windows by application\" to give every window its own taskbar button, a raised window stops flashing at once, and hovering an app with no windows shows no empty preview.",
    body: r##"- **Group windows by application**: switch it off in System Settings › Panel and each window gets its own button, next to its app's other windows; a pinned app without a window keeps its launcher. The choice is remembered.
- **Flashing stops when you answer**: when one of an app's windows comes to the front, its taskbar button stops flashing, as in Cinnamon.
- **No empty previews**: hovering an app whose windows are not open (yet) shows no blank thumbnail box."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_392: ChangelogEntry = ChangelogEntry {
    id: "2026-11-28-readable-computer-use-steps",
    date: "2026-11-28",
    title: "Readable computer-use steps",
    summary: "A computer-use session's steps now read as words everywhere you see them: \"Taking screenshot\", \"Typed\", \"Clicked\" instead of tool names like mcp__computer__type.",
    body: r##"- **Readable steps**: screenshots, clicks, typing, keys, scrolling, dragging, windows, the clipboard and app launches each read as a short caption, in the tense the step is in.
- **Everywhere**: the computer-use tray, the session area and the transcript on the web, desktop, iPhone and Android read the same words."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_391: ChangelogEntry = ChangelogEntry {
    id: "2026-11-28-desktop-cli-0-14-188",
    date: "2026-11-28",
    title: "Quiet check-ins on your machines, and the same ⌘ everywhere",
    summary: "Desktop and CLI 0.14.188: agents on your computers and servers end a quiet check-in right away, and shortcut keys draw their symbols from one bundled font.",
    body: r##"- **Quiet check-ins stay quiet on your machines**: the desktop app and the CLI end an agent's turn as soon as it has nothing to say, with no repeated tries. See "Quiet check-ins stay quiet" below.
- **The same key symbols everywhere**: ⌘, ⌥, ⇧ and the arrows in shortcut keys draw from one bundled font instead of whatever the system has.
- **Everything from 0.14.187**: the AppImage on Ubuntu 22.04 and other older Linux systems."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_390: ChangelogEntry = ChangelogEntry {
    id: "2026-11-28-genui-event-args",
    date: "2026-11-28",
    title: "Menus and toggles in agent views answer right",
    summary: "A pick in a menu now reaches the agent's or the desktop's function with the item you picked, and a toggle with only a change action responds to a click on every platform.",
    body: r##"- **Menus pass your pick**: a menu whose item runs a function hands it the item you picked instead of nothing.
- **Toggles respond**: a toggle that only reacts to a change now takes the click on the desktop app, iOS and Android, like on the web.
- **Voice tray Mute is a toggle again**: in Exponential Desktop's Voice tray, Mute stays pressed while you are muted."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_389: ChangelogEntry = ChangelogEntry {
    id: "2026-11-28-quiet-check-ins",
    date: "2026-11-28",
    title: "Quiet check-ins stay quiet",
    summary: "A team agent's check-in with nothing new now ends right away: no repeated tries, no note in your name and no filler reply in the chat.",
    body: r##"- **Quiet ends the turn**: when an agent has nothing to say, its turn stops right there, every time.
- **No filler**: a scheduled or event check-in is never pushed into a reply like "Nothing new since the last update."
- **No notes in your name**: a note the device hands the agent is no longer shown as your own message.
- **No echoed results**: a reply that only repeats what a tool returned is not posted."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_388: ChangelogEntry = ChangelogEntry {
    id: "2026-11-27-desktop-cli-0-14-187-ede-0-2-41",
    date: "2026-11-27",
    title: "Linux AppImage on older distros, and a fresh Exponential Desktop",
    summary: "Desktop and CLI 0.14.187 and Exponential Desktop 0.2.41: the AppImage runs on Ubuntu 22.04 and other older Linux systems, and eDE gets the Voice and computer-use tray items, Cinnamon's taskbar and System Settings.",
    body: r##"- **The AppImage on older Linux**: it is built on Ubuntu 22.04 now, so it starts on systems with glibc 2.35 or newer.
- **No black window on older graphics drivers**: on Mesa older than 24 without a GPU, the app draws with OpenGL instead of Vulkan.
- **Exponential Desktop 0.2.41**: a Voice tray item to call your Assistant, a computer-use tray item to watch, pause or take over, taskbar buttons you can drag, and System Settings in one window with a category grid and search.
- **CI and repositories look like the rest of the app**: the same header, switcher, rows and pickers as your boards and devices."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_387: ChangelogEntry = ChangelogEntry {
    id: "2026-11-27-ci-repo-one-look",
    date: "2026-11-27",
    title: "CI and repositories look like the rest of the app",
    summary: "The CI page, a run and a repository's page now use the same header, switcher, rows and pickers as your boards and devices.",
    body: r##"- **One switcher**: Runs, Merge train and Runners use the same switcher as a board's All issues and My issues.
- **Plain pickers**: the run filters are three ordinary pickers (status, repository, source) in one row.
- **A repository's runs**: its Runs tab lists runs exactly like the CI page, grouped by day.
- **Familiar headers**: CI and a repository get the device page's heading on wide screens; a run page has no breadcrumb, like an issue."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_386: ChangelogEntry = ChangelogEntry {
    id: "2026-11-27-ede-taskbar-drag",
    date: "2026-11-27",
    title: "Taskbar buttons you can drag, and windows that ask for you",
    summary: "On Exponential Desktop you drag taskbar buttons into your own order, a window that needs you flashes its button, and the button's menu puts a window on every workspace.",
    body: r##"- **Drag to reorder**: drag a taskbar button onto another to move it there. Pinned apps keep their new order after a restart; pinned and running apps stay in their own groups, as on Cinnamon.
- **Windows that need you**: when a window asks for attention (a chat message, a finished download, an app that may not take the focus by itself), its button flashes and stays highlighted until you look at it. A click brings that window forward.
- **Visible on all workspaces**: right click a button for Visible on all workspaces, or Only on this workspace for a window that is already there."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_385: ChangelogEntry = ChangelogEntry {
    id: "2026-11-27-ede-cu-stop-parks",
    date: "2026-11-27",
    title: "Stop in the computer-use tray stays stopped",
    summary: "On Exponential Desktop, Stop in the computer-use tray now turns computer use off for that session until you allow it again; the agent is told it was stopped instead of opening a new space.",
    body: r##"- **Stop stays stopped**: Stop ends the agent's space and keeps that session's computer use off. Its next step comes back to the agent as "stopped by user", so it can tell you instead of quietly starting over in a new space.
- **Allow computer use again**: the stopped session stays in the computer-use tray, in its popup and its right-click menu, until you allow it again; the next step then gets a new space."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_384: ChangelogEntry = ChangelogEntry {
    id: "2026-11-27-ede-voice-tray",
    date: "2026-11-27",
    title: "Voice in the tray",
    summary: "On Exponential Desktop a Voice icon in the taskbar calls your Assistant: the call's wave, what was said, Mute, Open chat and End, and the voice settings on a right click.",
    body: r##"- **A Voice tray item**: on your voice device the taskbar shows a Voice icon. Click it to call the Assistant; during a call it shows the wave, the timer, the last lines said, Mute, Open chat and End.
- **The voice menu on a right click**: wake word, microphone mute, meeting mode and Voice settings, the same rows as the tray menu had.
- **One icon**: the app no longer adds its own tray icon on Exponential Desktop."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_383: ChangelogEntry = ChangelogEntry {
    id: "2026-11-27-ede-cu-tray",
    date: "2026-11-27",
    title: "Background computer use in the tray",
    summary: "On Exponential Desktop the taskbar's computer-use icon shows what an agent does in its space: a live picture, its steps, and Stop, Pause, Watch and Take over.",
    body: r##"- **A tray item for computer use**: while an agent works in its own space, the taskbar shows a computer-use icon. Click it for a live picture of the space, the session and its latest steps; right click for the same actions as a menu.
- **Pause and take over**: Pause stops the agent's clicks and keys in its space until you resume. Take over lets you drive the space yourself through its view; Hand back gives it to the agent again.
- **Stop ends the space**, never the session; Watch pins the live view at the bottom right."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_382: ChangelogEntry = ChangelogEntry {
    id: "2026-11-27-desktop-cli-0-14-186-android",
    date: "2026-11-27",
    title: "CI and repositories in the app, one header everywhere, and your Assistant on a team's machine",
    summary: "Desktop and CLI 0.14.186 and Android 0.14.161: a CI page and repositories in the sidebar, the same header on every page, Confirm it's you, and file copies between your machines. iOS 0.14.148 follows after App Store review.",
    body: r##"- **CI in one place**: a CI page lists your runs and GitHub Actions together, and repositories sit in the sidebar and on the Teams tab. See "CI: our runs and GitHub Actions in one place" and "Repositories in the sidebar" below.
- **The desktop app runs CI on Linux**: turn on Run CI jobs for a Linux computer and its app runs your team's pipelines, and CI secrets reach only trusted runs. See "The desktop app runs your CI on Linux" below.
- **One header everywhere**: every page has the same round back button, the title on the left and round actions on the right, on web, desktop and phones.
- **Confirm it's you**: adding a passkey on an older sign-in asks you to confirm it's you, then carries on.
- **Your Assistant on a team's machine**: run your private Assistant on a server shared with your team, once its owner allows it.
- **Copy files between your machines**: agents copy a file or folder from one of your machines to another over P2P.
- **Quiet schedule ticks**: a run of quiet scheduled check-ins is one line.
- **MCP**: Claude and other MCP hosts get your team's skills, follow sessions as tasks and ask before deletes.
- **Hosted repositories**: pull requests on repositories hosted by Exponential land through the merge train, and a restore takes a fresh backup first.
- **Everything from 0.14.185**: Teams as one tree on phones, Dismiss in Needs you, and ended chats keep their transcript."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_381: ChangelogEntry = ChangelogEntry {
    id: "2026-11-27-ede-session-area",
    date: "2026-11-27",
    title: "Your running sessions in the taskbar",
    summary: "On Exponential Desktop the taskbar shows the sessions your sidebar's Active list shows; approve, stop or open them from there, and the Assistant is one window on Super+A.",
    body: r##"- **Sessions in the taskbar**: the sessions running or waiting on you sit as chips at the right of the taskbar, the same ones as the sidebar's Active list.
- **Answer in place**: click the chips for each session's latest steps, Stop, Open, and Approve or Decline a waiting plan or pick a question's answer; right click for All chats and Needs you.
- **One Assistant window**: Super+A or the taskbar's Assistant button brings up the Assistant, and the start menu's composer sends into it. It comes back after a restart.
- **The start menu fits**: on small screens it shrinks to the screen and its lists scroll."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_380: ChangelogEntry = ChangelogEntry {
    id: "2026-11-27-ci-page",
    date: "2026-11-27",
    title: "CI: our runs and GitHub Actions in one place",
    summary: "A CI row under Devices (on phones: More › CI) lists every run across your teams, ours and GitHub Actions alike, by commit and by day, with the merge train and the runners beside them.",
    body: r##"- **One list**: runs from Exponential's CI and from GitHub Actions side by side, titled by their commit and grouped into In progress, Today and earlier days; filter by Running, Failed or Mine, by repository and by source.
- **The CI row's badge**: it counts your runs that failed until they run green again; while yours run, it shows them muted.
- **Merge train and Runners tabs**: what waits to land, and each runner with its labels, busy slots and queue.
- **Run page**: the commit, branch, pull request and runner at a glance, one button to re-run what failed (or cancel while it runs), the first error line of a failed job, and Fix with an agent, which opens a chat on that repository with the failing job named."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_379: ChangelogEntry = ChangelogEntry {
    id: "2026-11-27-device-file-transfers",
    date: "2026-11-27",
    title: "Copy files between your own machines",
    summary: "Agents copy a file or folder of any size from one of your machines to another over P2P, resumable and checksummed, with no prompt.",
    body: r##"- **Machine to machine**: a session sends a file or folder between two of your own computers running the app or the CLI daemon, end-to-end encrypted, without passing through Exponential's servers or a size limit.
- **Picks up where it stopped**: a dropped connection or a restart continues the copy, and every file's checksum is verified when it lands.
- **Your machines only**: another person's machine is always refused; keys, credentials and Exponential's own data are never sent, and a copy never overwrites what is already there."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_378: ChangelogEntry = ChangelogEntry {
    id: "2026-11-27-repositories-in-navigation",
    date: "2026-11-27",
    title: "Repositories in the sidebar",
    summary: "Your team's repositories now sit in the sidebar and on the Teams tab beside boards, agents and apps, with their checks at a glance.",
    body: r##"- **A row per repository**: each one shows whether its checks pass, opens its page, and moves into folders like any other row. Its menu starts a chat in it, opens its pull requests or runs, and copies its clone URL.
- **New › Repository**: owners create one hosted on Exponential, or link one from GitHub, on one page.
- **A board names a default repository**: a chat on an issue uses the repository of the issue's open pull request, then the board's default, then the team's only repository. Pull requests may link issues from any board of the team, and removing a repository just clears that default.
- **More on phones**: the last tab opens Devices and Settings."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_377: ChangelogEntry = ChangelogEntry {
    id: "2026-11-27-ci-runner-in-the-app",
    date: "2026-11-27",
    title: "The desktop app runs your CI on Linux",
    summary: "Turn on Run CI jobs for a Linux computer and its Exponential app runs your team's pipelines itself, kept away from the app's data, capped and out of your way.",
    body: r##"- **CI inside the app**: on Linux the Exponential app runs CI jobs itself, no separate daemon to install.
- **Kept apart**: a job cannot see the app's data, your agents' sign-ins or your SSH keys, and each step runs with the memory cap and the lowest CPU priority.
- **Out of your way**: no new job starts while a game or a full-screen app runs.
- **Updates wait for jobs**: a ready update waits for the running jobs, at most until their timeout; Restart to update asks before it stops them, and a stopped job runs again."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_376: ChangelogEntry = ChangelogEntry {
    id: "2026-11-27-ede-start-menu-navigation",
    date: "2026-11-27",
    title: "The start menu is how you get around",
    summary: "On Exponential Desktop the start menu holds your teams, boards, chats, devices and the Assistant, with search across all of them; the left rail is gone.",
    body: r##"- **Your sidebar in the menu**: the Assistant, Home, Needs you, Chats, Devices, each team with its boards, folders, agents, apps and sessions, and your Local desktops sit as categories beside the apps.
- **Search everything**: type to find a board, a chat, a device, a Settings page, an app or an issue; Enter opens it in its own window.
- **The keyboard you know**: hover or arrow through the categories, Right and Left move between the columns, Escape closes.
- **Ask the Assistant**: its latest answer and a composer sit right in the menu."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_375: ChangelogEntry = ChangelogEntry {
    id: "2026-11-27-ci-secrets-trusted-runs",
    date: "2026-11-27",
    title: "CI secrets stay out of pull requests",
    summary: "Your CI secrets now reach only runs on the default branch, tags and the merge train, unless a repository lets pull requests have them.",
    body: r##"- **Secrets for trusted runs**: a pull request run gets no secrets, and its log says which ones were held back and why. Turn on **Secrets for pull requests** in a repository's CI settings to give them those too. Every secret change shows in the team's events.
- **A cut-off job runs again**: a job whose runner crashed or quit goes back to the queue once instead of failing.
- **Runner limits**: a device's CI runner settings now have **Memory per job** and **Pause for games and full-screen apps**.
- **Linux and servers only for now**: the desktop app on macOS and Windows can't run CI jobs yet. Run them on Linux or on a server."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_374: ChangelogEntry = ChangelogEntry {
    id: "2026-11-27-ede-page-windows",
    date: "2026-11-27",
    title: "Every page of Exponential is its own window",
    summary: "On Exponential Desktop each board, issue, chat and device opens in a window of its own, grouped under the Exponential button on the taskbar.",
    body: r##"- **A window per page**: boards, issues, chats, devices and every other page open as windows of their own, without a sidebar or tabs; a link to a page that is already open brings its window forward.
- **One taskbar button**: Exponential's windows group under its button, and hovering it shows each window's thumbnail with its page's icon and title.
- **Back after a restart**: the windows you had open come back when the app restarts or recovers from a crash."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_373: ChangelogEntry = ChangelogEntry {
    id: "2026-11-26-ede-app-built-in",
    date: "2026-11-26",
    title: "Exponential Desktop brings the app with it",
    summary: "Exponential Desktop now ships the Exponential app itself: no AppImage to download, no prompt about an unknown program at login.",
    body: r##"- **No AppImage needed**: Exponential Desktop starts the Exponential app with your session, already signed in with your desktop's account. Its windows wear the desktop's frame and come to the front from any link in the shell.
- **One Exponential**: an AppImage you installed before hands over to it and closes, keeps the same data, and its own start menu entry stays out of the menu, search, favourites and pins while the built-in app runs.
- **Updates**: the app updates with the Exponential Desktop package."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_371: ChangelogEntry = ChangelogEntry {
    id: "2026-11-26-ede-rerusted-look",
    date: "2026-11-26",
    title: "Exponential Desktop wears its own colours",
    summary: "Exponential Desktop paints every shell surface in a warm dark palette with roomier spacing, from a theme you can edit.",
    body: r##"- **New look**: the taskbar, start menu, applets, notifications and Settings use a warm dark palette with a rust accent, and controls and rows have more room.
- **Your theme**: the desktop paints the theme.json in its ui folder; an edit redraws everything at once, a broken one keeps the last good theme, and Version history undoes it."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_372: ChangelogEntry = ChangelogEntry {
    id: "2026-11-26-mcp-skills-tasks-questions",
    date: "2026-11-26",
    title: "Skills, tasks and questions over MCP",
    summary: "Claude, Claude Code and other MCP hosts get your team's skills, follow sessions as tasks and ask before deletes, and MCP servers' questions reach you as a card.",
    body: r##"- **Skills over MCP**: Claude, Claude Code and other MCP hosts list and load your teams' skills plus Exponential's genUI and workflow skills, each checked against its digest.
- **Sessions as tasks**: a session started from Claude Code becomes a task it follows; plans and questions show up there, and the first answer, there or in Exponential, counts.
- **Confirm before deleting**: deletes and stops from an MCP host ask you first, and sign-ins and payments open on Exponential's own pages.
- **Questions from MCP servers**: when a team MCP server or Codex asks something, it reaches you as a card on every platform that names the server; a link opens in your browser only after you tap it.
- **One entry for team servers**: agents reach team MCP servers through your device as `mcp__team__<server>__<tool>`, and an expired login is renewed mid-session."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_370: ChangelogEntry = ChangelogEntry {
    id: "2026-11-26-ede-app-screen-without-asking",
    date: "2026-11-26",
    title: "Exponential Desktop lets the Exponential app use the screen without asking",
    summary: "On Exponential Desktop, the genuine Exponential app no longer asks for your screen at login. Other programs still ask.",
    body: r##"- **No prompt for the app**: Exponential Desktop checks the app's signature and lets it use your screen at login without the Allow Exponential to use your screen question. A copy that was changed, or another program, is still asked. Needs the next desktop release and eDE 0.2.39."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_369: ChangelogEntry = ChangelogEntry {
    id: "2026-11-26-confirm-its-you",
    date: "2026-11-26",
    title: "Confirm it's you instead of signing in again",
    summary: "Adding a passkey on a sign-in older than a day now asks you to confirm it's you, then carries on.",
    body: r##"- **Confirm it's you**: when an action needs a recent sign-in, such as adding a passkey, a sheet asks you to confirm with your passkey, a code to your email or your password. Then the action finishes by itself, without signing you out and without losing what you typed."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_368: ChangelogEntry = ChangelogEntry {
    id: "2026-11-26-quiet-schedule-ticks",
    date: "2026-11-26",
    title: "Quiet schedule ticks fold into one line",
    summary: "A run of schedule ticks the agent answered quietly is one Schedule line with the count and time range, opening to each tick.",
    body: r##"- **One line per run**: consecutive schedule ticks the agent ended quietly draw as one line, such as Schedule ×5 · 11:15–12:15, instead of a Schedule line and an Ended turn quietly line each. Open it to see every tick.
- **Answers stay**: a tick the agent answered still shows Schedule above its message."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_367: ChangelogEntry = ChangelogEntry {
    id: "2026-11-26-assistant-on-team-device",
    date: "2026-11-26",
    title: "Your Assistant on a team's machine",
    summary: "Run your private Assistant on a server shared with your team, once its owner allows it.",
    body: r##"- **Runs on**: Settings › Assistant › Runs on lists the servers your teams allow, under each team's name. Picking one starts a new conversation there; it stays private to you, but the machine's owner and admins can read what it does.
- **For device owners**: Device settings › Sharing has a Members' Assistants switch per team. Members use the logins on the machine, each in a separate, closed-off space, and you can remove any of them.
- **Approval**: the new device asks for your approval in Needs you before it reads anything."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_366: ChangelogEntry = ChangelogEntry {
    id: "2026-11-26-desktop-cli-0-14-185-phones",
    date: "2026-11-26",
    title: "Teams as one tree on phones, Dismiss in Needs you, and ended chats keep their transcript",
    summary: "Desktop and CLI 0.14.185, Android 0.14.160 and iOS 0.14.147: the phone Teams tab is one tree, badges count the same everywhere, every Needs you row can be dismissed, and an ended chat keeps its transcript.",
    body: r##"- **Teams on your phone**: the Teams tab is one tree of your teams with their folders, boards, agents, apps and chats, in the sidebar's order. Headers stay pinned, and every page shows its actions as the same round buttons, with + and … last.
- **One set of badges**: menus and sidebar items count the same way on every platform: a number up to 99+, yellow when something waits on you, muted for unread.
- **Dismiss in Needs you**: every plan and question row has a Dismiss button, and you can dismiss any card of your own conversation, also over MCP.
- **New issue in any team**: the board picker of New issue offers the boards of every team you are in.
- **Long-press menus on phones**: every navigation row has the same menu as on the desktop's sidebar.
- **Teams in every composer**: a plain chat's Teams pick is in the composer of every chat, not only on Home, and two teams' agents with the same name wear their team's mark in New chat.
- **Ended chats keep their transcript**: ending a chat keeps its transcript under Keep session history; deleting a chat, its agent or its team removes it from your devices. A new line in an ended chat no longer hides the answers it already had.
- **After the usage limit**: a turn the usage limit stopped continues once when the limit resets, also after a restart.
- **Faster restarts**: a restarted daemon takes over its sessions at once instead of after about 45 seconds, and a ready update restarts the desktop app within a bound while sessions resume.
- **Encrypted chats and calls**: a call no longer makes the agent answer the chat's first message, a retried first message keeps the chat's own key, and a message waiting to send is drawn once.
- **Computer use**: a computer-use session that cannot run says why in its own chat.
- **Storage**: Clean up in Settings → Storage only takes issue images that nothing refers to, and deletes them 30 days later.
- **Pull requests**: merging a base pull request never merges the ones stacked on it.
- **Low disk**: a device low on disk can raise the team event device.disk_low (opt-in).
- **Everything from 0.14.184**: message your agents from your editor and your shell, and /new starts a new conversation in group chats."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_365: ChangelogEntry = ChangelogEntry {
    id: "2026-11-25-desktop-cli-0-14-184",
    date: "2026-11-25",
    title: "Message your agents from your editor and shell",
    summary: "Desktop and CLI 0.14.184: connect Claude Code and other MCP clients to your encrypted chats, and New conversation works in group chats again.",
    body: r##"- **Message agents from your editor and shell**: `exponential mcp serve`, or the desktop app started with `mcp`, connects Claude Code and other MCP clients to your encrypted chats; `exponential agents message` and `exponential sessions message` do the same from a shell. Your device encrypts every message before it leaves.
- **New conversation in group chats**: it starts a new conversation again, and changed instructions apply."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_364: ChangelogEntry = ChangelogEntry {
    id: "2026-11-25-desktop-cli-0-14-183-android",
    date: "2026-11-25",
    title: "A woken agent answers from its own device",
    summary: "Desktop and CLI 0.14.183 and Android 0.14.159: what you say after a wake phrase runs on the agent's own device, and a failed Add passkey on Android says why.",
    body: r##"- **Wake phrases on the desktop**: what you say after a wake phrase now runs on the agent's own device, with that device's voice. When the device is offline or does not answer, your own device takes over and nothing is lost.
- **Encrypted chats on the desktop**: a first message that had to be sent again keeps the right key.
- **Android**: a failed Add passkey now says why."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_363: ChangelogEntry = ChangelogEntry {
    id: "2026-11-25-desktop-cli-0-14-182",
    date: "2026-11-25",
    title: "An agent's chat keeps its answers",
    summary: "Desktop and CLI 0.14.182: a team agent's chat keeps its answers on the desktop after the server ended its run.",
    body: r##"- **Agent chats on the desktop**: a team agent's chat keeps the answers it already showed after the server ended the agent's run.
- **Everything from 0.14.181**: a team agent you wake by its phrase answers out loud, and a chat locked by a new device opens again by itself."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_362: ChangelogEntry = ChangelogEntry {
    id: "2026-11-25-desktop-cli-0-14-181",
    date: "2026-11-25",
    title: "A woken team agent answers out loud",
    summary: "Desktop and CLI 0.14.181: when you wake a team agent by its own phrase, its reply is spoken in its voice, and chats locked by a new device open again by themselves.",
    body: r##"- **Wake phrases**: when you wake a team agent by its own phrase, its reply is spoken in that agent's voice.
- **New devices**: a device that waits for your approval can no longer lock a chat for the others, and a chat that was locked that way opens again by itself.
- **Everything from 0.14.180**: a wake phrase for every agent, your Assistant on top of the sidebar, a menu on every sidebar row, and tabs for every page."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_361: ChangelogEntry = ChangelogEntry {
    id: "2026-11-25-desktop-cli-0-14-180-phones",
    date: "2026-11-25",
    title: "A wake phrase for every agent, and menus in the sidebar",
    summary: "Desktop and CLI 0.14.180, Android 0.14.158 and iOS 0.14.146: a team agent can listen for its own wake phrase, the sidebar has the Assistant on top and a menu on every row, and a newly approved device reads a chat's older messages.",
    body: r##"- **Wake phrases per agent**: a team agent's settings page has a Wake word switch, on every platform. Turn it on and your voice device listens for that agent's own phrase next to your Assistant's, for up to five agents, and what you say after the phrase goes to that agent. A short tone confirms each wake, and the tray's Wake word item names the phrases it listens for.
- **Sidebar menus on the desktop**: your Assistant is the first row of the sidebar, every sidebar row has a right-click menu, the + next to the tabs starts a chat, agent, app or board in any team, and boards, apps, devices, Home, Chats, Needs you and Drafts open as tabs. See "Sidebar menus" below.
- **Older messages on a new device**: a device you approve now also receives the keys of a chat's earlier messages, so what was written before the chat's keys last changed is readable there.
- **No false "offline"**: an ended chat no longer says its device is offline while that device is online.
- **Desktop**: an agent's chat stays in place while its device's daemon restarts instead of showing as ended, and a message you sent no longer shows twice for a moment when the agent wakes up.
- **Android**: opening a chat that no longer exists says so and offers a way back instead of staying empty.
- **iOS**: the approval notice leaves a chat as soon as the device is approved.
- **Search on your phone**: the issue search also lists issues by meaning, and `similar:NEW-12` finds an issue's likely duplicates. See "Search finds issues by meaning" below.
- **New phone layout**: on Android and iOS a bar docked at the bottom holds Teams, the Assistant in the centre, New and Settings. There is no active team to switch any more: the Teams tab lists every team with its boards, agents and apps.
- **Everything from 0.14.179**: what you say in a voice call is never sent unencrypted."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_360: ChangelogEntry = ChangelogEntry {
    id: "2026-11-25-desktop-cli-0-14-179",
    date: "2026-11-25",
    title: "Spoken words in a call stay encrypted",
    summary: "Desktop and CLI 0.14.179: what you say in a voice call is never sent unencrypted, even when its encryption is not ready.",
    body: r##"- **Voice calls**: when the app or the daemon could not encrypt what you said in a call, it sent the words unencrypted. Now nothing leaves the device in that case.
- **Everything from 0.14.178**: new devices need your OK, sessions start again on Windows, and cards stay encrypted."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_359: ChangelogEntry = ChangelogEntry {
    id: "2026-11-24-sidebar-menus",
    date: "2026-11-24",
    title: "Sidebar menus",
    summary: "The Assistant sits on top of the sidebar, every sidebar row has a right-click menu, and the + next to the tabs opens a menu to start a chat, agent, app or board in any team. Boards, apps and devices open as tabs.",
    body: r##"- **The Assistant**: your Assistant is the first row of the sidebar and opens its chat.
- **Right-click menus**: every sidebar row has one, in the same order everywhere: open, what the row does, arrange, settings.
- **New tab menu**: the + next to the tabs starts a chat, agent, app or board in any team.
- **Tabs for every page**: boards, apps, devices, Home, Chats, Needs you and Drafts open as tabs, and Open in new tab adds one in the background."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_358: ChangelogEntry = ChangelogEntry {
    id: "2026-11-24-search-translate-on-your-device",
    date: "2026-11-24",
    title: "Translate a sentence into a search",
    summary: "Desktop and iOS: when the issue search does not understand a sentence, Translate to a search turns it into filters with a model on your own device or login.",
    body: r##"- **Translate to a search**: type a longer sentence the search does not recognise and pick the top row. The field is rewritten into filters and words you can still edit.
- **Desktop**: it uses the Claude login you are already signed in with on this device. One short request, no session, nothing stored.
- **iPhone and iPad**: it uses Apple Intelligence on the device, on iOS 26 or later. Nothing leaves the phone.
- **Only when you ask**: typing never calls a model. Without a signed-in Claude on the desktop, or without Apple Intelligence on the phone, the row does not appear."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_357: ChangelogEntry = ChangelogEntry {
    id: "2026-11-24-search-sentences-and-filters",
    date: "2026-11-24",
    title: "Search understands sentences and filters",
    summary: "Web, desktop, Android and iOS: the issue search takes filters such as is:open or created:7d, and a sentence in English or German becomes those filters with one pick.",
    body: r##"- **Filters**: narrow the issue search with `is:open` or `is:closed`, `status:` and a status name, and `created:` or `updated:` with a time such as `7d`, `today`, `2026-11` or `>=2026-11-01`, next to `by:` and plain words.
- **Sentences**: type what you are looking for, in English or German, for example "open issues by Lukas about the editor from last week". The top row then reads `Search: is:open by:lukas created:7d editor`, and picking it puts those filters into the field.
- **Teammates by name**: a name after "by" or "von" becomes `by:` when it is one of your teammates, and stays a plain word otherwise."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_356: ChangelogEntry = ChangelogEntry {
    id: "2026-11-24-desktop-cli-0-14-177",
    date: "2026-11-24",
    title: "Sessions keep going, and calls are end-to-end encrypted",
    summary: "Desktop and CLI 0.14.177: sessions no longer stop by themselves, they start and pick up reliably, and calls between up-to-date apps are end-to-end encrypted.",
    body: r##"- **Sessions keep going**: a session no longer stops by itself with "I've stopped as you asked".
- **Reliable starts**: a session starts and picks up its messages reliably, also in an encrypted chat.
- **Calls are end-to-end encrypted**: a call between up-to-date apps is sealed with the chat's key, so the relay cannot read or hear it.
- **Views in chat**: an agent's views draw in the chat, in a subagent's tab and in a call's transcript.
- **Busy machines**: builds on a busy machine no longer block new sessions.
- **Chat fixes**: a child's reply no longer shows twice after a restart, an open question or plan stays at the end of the chat, and a teammate's message the agent has not read yet shows as pending."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_355: ChangelogEntry = ChangelogEntry {
    id: "2026-11-24-phones-views-in-chat",
    date: "2026-11-24",
    title: "Views in your phone's chats",
    summary: "Android 0.14.156 and iOS 0.14.144: an agent's views draw in the chat, in subagent tabs and in calls, calls from Android are end-to-end encrypted, and iOS asks you to approve a new install.",
    body: r##"- **Views in chat**: when an agent writes a view into its message, the chat shows it in place; subagent tabs and a call's transcript show views too.
- **Encrypted calls from Android**: calls are end-to-end encrypted between up-to-date apps.
- **Approve a new install on iOS**: when a new install joins your account, Needs you shows it with its whole code, and you approve or remove it there.
- **Your Assistant across teams**: in your Assistant's chat, issues, people, MCP servers and prompts come from all your teams, and its notifications and inbox rows open its chat.
- **Questions and plans at the end**: an open question or plan card now sits after the chat's last message instead of above it.
- **No doubled replies**: a subagent's reply no longer shows twice after you reopen the app.
- **iOS**: a teammate's message the agent has not picked up yet shows as waiting, and one tap on Reconnect dials a dropped call afresh."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_354: ChangelogEntry = ChangelogEntry {
    id: "2026-11-24-assistant-chat-all-teams",
    date: "2026-11-24",
    title: "Your Assistant's chat works across all your teams",
    summary: "Web, desktop, CLI, Android and iOS: in your Assistant's chat, issues, people, MCP servers and prompts come from all your teams, and its live view and devices work wherever it runs.",
    body: r##"- **Issues and people from every team**: in your Assistant's chat, # lists and resolves the issues of all your teams (or the teams you picked for the turn), and @ lists their people.
- **MCP servers and prompts from every team**: the composer's MCP servers and prompts list every team's, and each MCP server names its team when there is more than one.
- **Link or file an issue from the chat**: Link an issue searches all your teams, and New issue opens a board of your first team.
- **Your own machines**: Settings › Assistant › Device and Start on list all your own computers, also one you share with a team.
- **Live view on your devices**: your computers hand the Assistant's chat to your other apps again, and your apps catch up its history in the background.
- **Opens from anywhere**: a notification or inbox row of your Assistant opens its chat from Home and from a cold start.
- **No leftover to-do**: a run that restarts between turns no longer leaves its old background task card above the message field."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_353: ChangelogEntry = ChangelogEntry {
    id: "2026-11-24-views-in-subagents-and-calls",
    date: "2026-11-24",
    title: "Views in subagent tabs and calls",
    summary: "An agent's views now show in a subagent's tab and in a call's transcript, and a call only speaks the words around them.",
    body: r##"- **Subagent tabs**: when a subagent writes a view into its message, its tab now shows the view in place, and its buttons work like they do in the chat.
- **Calls**: a call's transcript shows the agent's views in place; pressing a button posts into the call while it runs.
- **Spoken and summed up in words only**: the call reads out and captions only the agent's words, never the view's code, and a call's summary line shows only its words."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_352: ChangelogEntry = ChangelogEntry {
    id: "2026-11-23-desktop-cli-0-14-176",
    date: "2026-11-23",
    title: "Screen memory keeps working when your displays change",
    summary: "Desktop and CLI 0.14.176: screen memory keeps working when your displays change, find in chat reaches older messages, and menus line up.",
    body: r##"- **Screen memory across display changes**: plugging in or removing a display no longer stops screen memory; it picks the new displays up on its own.
- **Find in chat reaches older messages**: find in chat now also finds messages further back in the chat, and Ctrl/Cmd+F opens it when a chat is open.
- **Menus line up**: menu rows line up again, and the Work screen's popup is wide enough for its longest option.
- **Quiet until a device picks up**: a chat no device has picked up yet no longer shows a status.
- **Device service survives updates**: the device service keeps running while the app restarts after an update."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_351: ChangelogEntry = ChangelogEntry {
    id: "2026-11-23-phones-chat-order",
    date: "2026-11-23",
    title: "Every chat message shows up, and find in chat reaches it",
    summary: "Android 0.14.155 and iOS 0.14.143: messages that sync late show up in their place, find in chat reaches older messages, and a chat no device has picked up yet stays quiet.",
    body: r##"- **Late messages in their place**: a message that reaches your phone after newer ones no longer goes missing from the chat, find in chat or search.
- **Find in chat**: find reaches older messages and your own unsent ones, and previous and next land on each hit's bubble.
- **Quiet until picked up**: a chat that no device has picked up yet no longer shows a waiting notice.
- **Android**: the last line of a very long message is no longer cut off, and the New chat shortcut puts the cursor in the composer.
- **iOS**: the chat no longer goes blank after you send while scrolled up; the share sheet is dark throughout and names the agent you share to; the New chat quick action focuses the composer on a cold start."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_350: ChangelogEntry = ChangelogEntry {
    id: "2026-11-22-desktop-cli-0-14-175",
    date: "2026-11-22",
    title: "The desktop app stays light with many sessions",
    summary: "Desktop and CLI 0.14.175: the desktop app stays light with many sessions running, and background git no longer causes stalls.",
    body: r##"- **Light with many sessions**: every session running on your computer now shares one engine, so many sessions at once use far fewer threads and the app stays quick.
- **No more stalls from background git**: the app's background git checks no longer briefly stall it, and idle sessions check for changes less often."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_349: ChangelogEntry = ChangelogEntry {
    id: "2026-11-22-desktop-cli-0-14-174",
    date: "2026-11-22",
    title: "The desktop app no longer freezes with several teams",
    summary: "Desktop and CLI 0.14.174: the desktop app no longer freezes while your teams sync, and a stalled or full disk no longer stops it.",
    body: r##"- **No freeze with several teams**: with three or more teams the desktop app could stop responding while chats synced; the sidebar now stays quick and typing and clicks keep working.
- **Full disk**: a log write that stalls no longer freezes the desktop app, and a full disk shows up as a warning in Doctor."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_348: ChangelogEntry = ChangelogEntry {
    id: "2026-11-22-phones-sealed-cards",
    date: "2026-11-22",
    title: "Reply and suggestion cards work in encrypted chats",
    summary: "Android 0.14.154 and iOS 0.14.142: tapping a reply or suggestion card in an end-to-end encrypted chat sends it, as on the web and the desktop.",
    body: r##"- **Cards in encrypted chats**: in a chat whose messages are end-to-end encrypted, tapping one of an agent's suggested replies or a suggestion card sends your pick, and the card shows it as answered."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_347: ChangelogEntry = ChangelogEntry {
    id: "2026-11-22-desktop-cli-0-14-173",
    date: "2026-11-22",
    title: "One sidebar for all teams, computer use in every Claude Code, card taps",
    summary: "Desktop and CLI 0.14.173: one sidebar for all your teams, computer use and code mode stay on with every Claude Code version, the account menu opens inside the window, and taps on reply and suggestion cards work in encrypted chats, with eDE 0.2.32 for agent spaces.",
    body: r##"- **One sidebar for all your teams**: Home, Chats, your devices, then each team as a folder with its boards, agents, apps and your own folders; no team switcher.
- **Computer use and code mode**: some Claude Code versions dropped Exponential's computer use, code mode and local servers; they now stay on with every version.
- **Account menu**: the account menu in the sidebar's footer opens above its row, inside the window, so Sign out can always be reached.
- **Card taps**: tapping a reply or a suggestion on a card works in encrypted chats too.
- **eDE 0.2.32** comes with this release and brings agent spaces to Exponential Desktop."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_346: ChangelogEntry = ChangelogEntry {
    id: "2026-11-21-agent-spaces",
    date: "2026-11-21",
    title: "Agents work in a space of their own on Exponential Desktop",
    summary: "With Computer use on, a session on Exponential Desktop now drives a desktop of its own instead of your screen, and you keep your keyboard and pointer.",
    body: r##"- **Agent spaces**: every session with Computer use gets a space of its own and keeps it for as long as the session lives, so its next message finds the apps it left open.
- **Signed out**: apps in a space start signed out, and what an agent signs into there stays signed in until its space closes.
- **Watch or close**: on that machine the taskbar shows the agent spaces that are open: pin one to watch it, or close it.
- **Work screen**: Device settings › Work screen picks where agents work: Auto, Agent space only, or one of your displays.
- **Agent space row**: device settings show whether a device offers an agent space, and why not."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_345: ChangelogEntry = ChangelogEntry {
    id: "2026-11-21-desktop-cli-0-14-172",
    date: "2026-11-21",
    title: "Stop a spoken reply, one call host, steadier computer use",
    summary: "Desktop and CLI 0.14.172: a Speaking banner with Stop while a call's reply is spoken, one call host for the desktop app and the CLI, computer use fixes on every system, and the agent space on the Work screen, with eDE 0.2.31.",
    body: r##"- **Stop a spoken reply**: while a call's reply is spoken, its chat shows a Speaking banner with Stop.
- **Calls**: the desktop app runs calls on the same call host as the CLI, so a call behaves the same on both.
- **Computer use**: a key and its modifiers arrive in the right order, and the screen lock, the display list and Esc work the same on macOS, Windows and Linux.
- **Agent spaces on the Work screen**: when a device offers an agent space, the Work screen lists "Auto · Agent space" and "Agent space only".
- **eDE 0.2.31** comes with this release."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_344: ChangelogEntry = ChangelogEntry {
    id: "2026-11-21-phones-agent-space",
    date: "2026-11-21",
    title: "An agent space on the phones' Work screen",
    summary: "Android 0.14.153 and iOS 0.14.141: the Work screen lists an agent space when your device offers one.",
    body: r##"- **Agent space on the Work screen**: while your device offers an agent space, the Work screen picker in a device's settings reads Auto · Agent space, followed by Agent space only; a device without one shows the picker as before."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_343: ChangelogEntry = ChangelogEntry {
    id: "2026-11-20-sidebar-tree",
    date: "2026-11-20",
    title: "One sidebar for all your teams",
    summary: "The sidebar shows every team at once: Home, Chats, your devices, then each team with its boards, agents, apps and the chats you placed there, in your own folders.",
    body: r##"- **No team switcher**: Home, Chats, Needs you and Drafts cover all your teams; each row shows its team.
- **Devices**: each device is a row that opens its accounts, limits and running sessions; its gear opens its settings.
- **Teams**: each team is a folder with its boards, agents and apps in one list; drag a chat from Active into it, and right-click a team for New, New folder and Settings.
- **New board, agent and app** open as pages.
- **Settings**: the gear next to your name opens your own settings; a team's settings open from its menu."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_342: ChangelogEntry = ChangelogEntry {
    id: "2026-11-20-phones-calls-find-search",
    date: "2026-11-20",
    title: "Calls, find in chat and sharing on phones",
    summary: "Android 0.14.152 and iOS 0.14.140: phone calls follow the same call rules as the desktop, find in chat reaches older messages, and global search finds chats.",
    body: r##"- **Calls**: a call from your phone follows the same rules as on the desktop: it reaches the device you picked, falls back the same way, and an opening line that arrives late is said at pickup instead of crashing the app.
- **Find in chat**: finds and lands on every message of the chat, older synced messages and the ones already shown included.
- **Global search finds chats**: the search tab lists the chats that mention your words; a pick opens the chat on that message.
- **iOS sharing**: sharing pictures into Exponential stages them like the chat's composer: the same limits, and removing one renumbers the rest.
- **iOS settings**: values in settings rows draw in the muted value colour."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_341: ChangelogEntry = ChangelogEntry {
    id: "2026-11-20-desktop-cli-0-14-171",
    date: "2026-11-20",
    title: "Calls in their own session, computer use on every keyboard, chats in global search",
    summary: "Desktop and CLI 0.14.171: every call gets its own session, computer use works on non-US keyboards, global search finds chats, long words wrap, outside pictures show as links, and find in chat reaches older messages, with eDE 0.2.30.",
    body: r##"- **Calls**: each call gets its own session again, and the agent's opening line no longer crashes it.
- **Computer use**: keys and shortcuts work on non-US keyboard layouts, and bringing a window to the front works on macOS and Windows.
- **Global search finds chats**: matching chats show under the issues; pick one and it opens on that message.
- **Long words wrap**: a long unbroken word or link in a chat bubble wraps instead of being cut off.
- **Pictures from other websites** in an issue description show as a link and are never loaded.
- **Find in chat reaches older messages**: matches further back in a chat are found too.
- **eDE 0.2.30** comes with this release."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_340: ChangelogEntry = ChangelogEntry {
    id: "2026-11-20-desktop-agent-entry",
    date: "2026-11-20",
    title: "Agent is back in the desktop sidebar",
    summary: "The desktop app's sidebar lists Agent first again, so the page for starting a new chat is one click away.",
    body: r##"- **Desktop sidebar**: Agent leads the list, above Chats and Devices, like on the web; it opens the page where you start a new chat."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_338: ChangelogEntry = ChangelogEntry {
    id: "2026-11-20-assistant-skills-mcp-per-team",
    date: "2026-11-20",
    title: "Your Assistant's skills and MCP servers, per team",
    summary: "Settings › Assistant now shows Skills and MCP servers for each of your teams, and work in a team uses that team's picks.",
    body: r##"- **Settings › Assistant**: one section per team, each with its own Skills and MCP servers rows.
- **Work in a team**: your Assistant's chats and sessions in a team start with the skills and MCP servers you picked for that team."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_337: ChangelogEntry = ChangelogEntry {
    id: "2026-11-20-assistant-account-settings",
    date: "2026-11-20",
    title: "Your Assistant has its own place in Settings",
    summary: "Settings › Assistant moves to your personal settings, next to Account, and your Assistant's notifications show in every team's inbox.",
    body: r##"- **Settings › Assistant**: your Assistant's page is now under Personal, right after Account, on every app. The team's Agents list shows the team's agents only.
- **Inbox**: notifications from your Assistant show and count in the inbox of every team you are in, and open its chat.
- **iOS**: a chat that briefly disappeared while syncing gets its message field back without restarting the app."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_336: ChangelogEntry = ChangelogEntry {
    id: "2026-11-20-global-search-chats",
    date: "2026-11-20",
    title: "Global search finds chats",
    summary: "Search now finds your chats too: a Chats section under the issues, each chat with the matching line highlighted; pick one and it opens on that message with find in chat on your words.",
    body: r##"- **Chats under Issues**: the global search (the search button, or ⌘F / Ctrl+F outside a chat; the phones' search tab) lists the chats that mention your words after the matching issues, newest first.
- **The matching line**: each chat shows its title, the line that matched with your words highlighted, and when it was said.
- **Straight to the message**: picking a chat opens it on that message with find in chat already on your search, so previous and next walk the other matches.
- **From this device's copy**: chats are searched in the local chat store, so it works offline; a private chat's messages are found once they open on this device."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_335: ChangelogEntry = ChangelogEntry {
    id: "2026-11-20-desktop-description-foreign-pictures",
    date: "2026-11-20",
    title: "A picture from another website in an issue description is a link",
    summary: "On the desktop app, a picture from another website in an issue description shows as a link while you edit, and is never loaded.",
    body: r##"- **Issue descriptions on the desktop app**: a picture from another website shows as a link with its alt text, or the site's name, and opens in your browser. It is never loaded.
- **Pictures that can't be shown**: while you edit, one without alt text shows its address, so you can find it and remove it."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_334: ChangelogEntry = ChangelogEntry {
    id: "2026-11-19-repo-less-sessions-full-access",
    date: "2026-11-19",
    title: "Chats without a repository reach your whole machine",
    summary: "Chats and agents without a repository, like your Assistant, now have the same access as a coding session: your files, ssh and the apps on the machine.",
    body: r##"- **Chats without a repository**: a chat, a team agent or your Assistant running without a repository is no longer kept inside its own folder. It can read and edit your files, use ssh and run the tools on the device, like a coding session in a worktree.
- **Coding sessions**: nothing changes for sessions on a repository."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_333: ChangelogEntry = ChangelogEntry {
    id: "2026-11-19-calls-own-session-on-every-host",
    date: "2026-11-19",
    title: "Every call opens with the agent's own line",
    summary: "Calls the desktop app answers or runs, and encrypted calls on the CLI, get their own session again: the agent's opening line and the summary in the chat. A device that can't write into an encrypted chat no longer listens without answering.",
    body: r##"- **Desktop app calls**: a call the desktop app answers or runs itself gets its own session again, so the agent opens with its own line and the summary lands in the chat when you hang up.
- **Encrypted calls**: a call whose audio is end-to-end encrypted gets its own session too, on the desktop app and the CLI.
- **A device without its keys**: a desktop or CLI whose key holder isn't running no longer takes a call into an encrypted chat and swallows every word; the call ends at once and says the device couldn't get its voice ready."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_332: ChangelogEntry = ChangelogEntry {
    id: "2026-11-19-desktop-cli-0-14-170-calls-find-copy-image",
    date: "2026-11-19",
    title: "Calls with their own opening line, find in chat, and Copy image",
    summary: "Desktop and CLI 0.14.170: calls open with the agent's own line and show as one card with Chat and Voice tabs, find in chat, Copy image, chat messages show in full, and encryption fixes, with eDE 0.2.29.",
    body: r##"- **Calls**: a call runs in its own session and the agent opens with its own line; each call is one card in the chat, and Chat and Voice tabs let you read and write while you talk.
- **Find in chat**: search the chat you have open with Ctrl/Cmd+F, every match marked, with previous and next.
- **Copy image**: right-click a picture in a chat and pick Copy image, on the desktop app, eDE and Linux. Pictures from other websites show as a link.
- **Messages show in full**: long chat messages no longer fold behind "Show more".
- **Encryption fixes**: a desktop whose P2P node fails to start now says so, and a message sent into a chat that hasn't synced yet asks the server for the chat's key and never goes out unencrypted.
- **On the web**: a quick reply you tap in an encrypted chat is stored like the card's own text, which is not encrypted yet.
- **eDE 0.2.29**: the start menu works with the keyboard, prompts show over fullscreen windows, screenshots are right on scaled screens, and a taskbar click restores a minimized window."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_331: ChangelogEntry = ChangelogEntry {
    id: "2026-11-19-phones-calls-find-in-chat",
    date: "2026-11-19",
    title: "Calls, find in chat and full messages on phones",
    summary: "Android 0.14.151 and iOS 0.14.139: calls open with the agent's own words, a call is one card in the chat with Chat and Voice tabs, find in chat, and long messages show in full.",
    body: r##"- **Calls**: a call opens with the agent's own words in its own voice and runs in its own session; when you hang up, a summary lands in the chat.
- **One card per call**: the call shows as one card in the chat; during the call, Chat and Voice tabs let you read and write while you talk.
- **Find in chat**: search the chat you have open, “2/7” with up and down.
- **Long messages show in full**: no more Show more.
- **Agent chats**: the header has no tabs.
- **Chats kept on the phone**: every chat is stored on the phone, older messages included.
- **Sending into an older chat** no longer waits and fails."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_330: ChangelogEntry = ChangelogEntry {
    id: "2026-11-19-call-chat-tab",
    date: "2026-11-19",
    title: "Read the chat during a call",
    summary: "A call now has Chat and Voice tabs at the top: switch to Chat to read and write in the agent's chat while you keep talking.",
    body: r##"- **Chat and Voice**: a call opens on Voice as before; Chat shows the agent's chat with the call on top, mute and hang up one tap away.
- **Type while you talk**: what you write goes to the chat, the call reads it before its next answer.
- **The call keeps going**: switching tabs never mutes or ends it."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_329: ChangelogEntry = ChangelogEntry {
    id: "2026-11-18-call-card",
    date: "2026-11-18",
    title: "A call is one card in the chat",
    summary: "Each call shows as one card in the agent chat, “In a call · 02:14” while it runs and “Call ended after 4 min” with its summary afterwards; a tap opens the call: its summary on top, then what was said.",
    body: r##"- **One card per call**: the spoken turns stay out of the chat; the card ticks while the call runs, and a call you pick up again within ten minutes updates the same card.
- **The summary as its caption**: once the call ends, its summary reads under “Call ended after 4 min” instead of a separate report bubble.
- **The call's own view**: “Call · 4 min”, the date and time range with the agent's name, the summary under its band, then every spoken turn as bubbles.
- **On web, desktop, iOS and Android**."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_328: ChangelogEntry = ChangelogEntry {
    id: "2026-11-18-find-in-chat",
    date: "2026-11-18",
    title: "Find in a chat",
    summary: "Search inside the chat you have open: Search in chat in its … menu or Ctrl/Cmd+F, every match marked, “2 of 7” with previous and next, older messages included.",
    body: r##"- **Search in chat**: open it from the chat's … menu or with Ctrl/Cmd+F (⌘K and Ctrl+K stay the global search).
- **Every match marked**: the current one stands out; previous and next walk them in reading order and wrap around.
- **The whole chat**: older messages from this device's local copy count too, and a folded tool group with a match opens itself.
- **On web, desktop, eDE, iOS and Android**: on phones the bar takes the chat header's place, “2/7” with up and down."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_327: ChangelogEntry = ChangelogEntry {
    id: "2026-11-18-calls-own-session",
    date: "2026-11-18",
    title: "Calls run in their own session",
    summary: "A call with your agent now runs in its own session under the chat: the agent opens with its own words in its own voice, and when you hang up a summary lands in the chat.",
    body: r##"- **Its own words**: the agent writes and says its own opening line while the phone rings; no fixed "Hello?" any more. If it has nothing ready in time, the call picks up and listens.
- **Its own session**: the call reads where the chat stands and what you type there, does small things itself and hands bigger work to the chat.
- **A summary after**: when the call ends, its summary arrives in the chat, and calling back within 10 minutes picks up the same call."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_326: ChangelogEntry = ChangelogEntry {
    id: "2026-11-18-whole-chat-messages",
    date: "2026-11-18",
    title: "Chat messages always show in full",
    summary: "Every chat message shows its whole text again, on web, desktop, iOS and Android: no more \"Show more\" under long messages.",
    body: r##"- **No more "Show more"**: long messages in a chat, your own, an agent's and those from other sessions, show their whole text; long links or codes still wrap inside the bubble."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_325: ChangelogEntry = ChangelogEntry {
    id: "2026-11-18-phones-keep-your-chats",
    date: "2026-11-18",
    title: "Your phone keeps your chats",
    summary: "The iOS and Android apps keep every chat on the phone: a chat opens at once, offline too, and fills in from your other devices over P2P. Tool steps are kept for 30 days; Keep tool steps in Settings changes that.",
    body: r##"- **Opens at once**: a chat opens from your phone's own copy before the live stream attaches, even when the device that ran it is offline.
- **Fills in on its own**: on Wi-Fi your phone fetches what it is missing straight from your other devices over P2P, never through the server; in the background only while it charges.
- **Keep tool steps**: messages and replies stay; tool steps go after 30 days. Pick 7 days, 90 days, 1 year or Forever in the General section of the Team tab.
- **Stays on the phone**: the copy lives in the app's protected storage, is not backed up, and signing out deletes it."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_324: ChangelogEntry = ChangelogEntry {
    id: "2026-11-18-phones-copy-image-and-encrypted-chats",
    date: "2026-11-18",
    title: "Copy image on phones, and chats encrypted by default",
    summary: "Android 0.14.150 and iOS 0.14.138: long-press a picture to copy or share it, pictures from other websites show as links, new chats are encrypted by default, and calls hold up better.",
    body: r##"- **Copy image and Share**: long-press a picture in a comment, chat, plan, result or the viewer to copy it or share it.
- **Pictures from other websites**: a picture or video from another website shows as a link and is never loaded.
- **Chats encrypted by default**: new chats are encrypted; a chat's mark shows when it is shared with the team or not encrypted.
- **Calls**: on Android a call follows a headset you connect mid-call and keeps going when you leave the app while it rings; on both phones a call whose connection died says so instead of hanging.
- **Computer use** follows the device's switch in the + menu."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_323: ChangelogEntry = ChangelogEntry {
    id: "2026-11-18-copy-image-everywhere",
    date: "2026-11-18",
    title: "Copy image everywhere",
    summary: "Right-click a picture on the web or the desktop app, or long-press it on a phone, and pick Copy image. Pictures from other websites show as a link and are never loaded.",
    body: r##"- **Copy image**: right-click a picture in a description, comment, chat, result, plan or the full-screen viewer and pick Copy image; on iOS, Android and phone browsers, long-press it. The picture itself goes to the clipboard as PNG, at full size, ready to paste into another app.
- **Share on phones**: the same menu shares the picture as a PNG file (on iOS the share sheet also saves it to Photos). A phone browser offers Share where it can share files.
- **Desktop and Exponential Desktop**: right-click works on macOS, Windows and Linux (X11 and Wayland).
- **Pictures from other websites**: a picture from another website is never loaded. It shows as a link with its description (or the website's name) and opens in your browser."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_320: ChangelogEntry = ChangelogEntry {
    id: "2026-11-17-chats-encrypted-by-default",
    date: "2026-11-17",
    title: "Chats are encrypted by default",
    summary: "Every new chat is end-to-end encrypted, including chats a trigger, a schedule or an app starts. Only a chat an MCP client outside Exponential starts stays in clear.",
    body: r##"- **Every new chat is encrypted**: messages, cards and titles are sealed before they leave your device. A device that holds no key yet waits a moment, then says so; your draft stays.
- **Started for you, sealed too**: a chat a trigger, a schedule, an app or a suggestion starts is sealed by the device that picks it up.
- **Outside MCP clients**: a chat an MCP client outside Exponential starts stays in clear for life, so that client can keep reading and writing it.
- **Older chats**: chats already in clear stay as they are.
- **Update your desktop app and CLI**: version 0.14.96 or later is required."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_319: ChangelogEntry = ChangelogEntry {
    id: "2026-11-17-computer-use-follows-the-device-switch",
    date: "2026-11-17",
    title: "Computer use follows your device's switch",
    summary: "Computer use runs only while the device's Computer use switch is on. A new session follows the switch, and you can turn it off for that one session in the + menu; an agent cannot turn it on for itself.",
    body: r##"- **The device's switch decides**: a session gets computer use only while its device's Computer use switch is on. Turning the switch off ends computer use in every running session on that device at once.
- **Off for one session**: the + menu shows Computer use only where the device's switch is on and it can drive the screen. It starts on; turn it off to start that session without computer use.
- **Agents cannot turn it on**: a session or agent can turn computer use off for itself, never on.
- **Why a device cannot**: a device that cannot drive its screen (a Wayland session, no display) says why under its Computer use switch."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_318: ChangelogEntry = ChangelogEntry {
    id: "2026-11-17-phones-offline-chats-and-waiting",
    date: "2026-11-17",
    title: "Offline chats keep their messages, and sessions say what they wait on",
    summary: "Android 0.14.148 and iOS 0.14.137: a chat whose device is offline shows the messages synced so far, a waiting session says what it waits on, and large accounts use less memory.",
    body: r##"- **Offline chats keep their messages**: when the device running a session is offline, its chat shows every message synced so far and ends with a line saying the device is offline.
- **Waiting on**: a session waiting for CI, a merge or another session says what it is waiting on in the chat row and header.
- **Walls read as walls**: a session that hit a wall says so instead of showing "needs input", and blank agent turns no longer show as empty messages.
- **Large accounts**: Android opens a very large chat with less than half the memory and slides back the way it came; on iOS, screens that read a whole list share one read."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_317: ChangelogEntry = ChangelogEntry {
    id: "2026-11-16-android-notification-taps-and-big-chats",
    date: "2026-11-16",
    title: "A notification opens its chat on the Agent tab",
    summary: "Android: tapping a notification opens its chat or issue over the Agent tab, so Back goes there instead of through every chat opened before, and opening a very large chat uses less than half the memory it did.",
    body: r##"- **Notifications open over the Agent tab**: a notification or push link replaces what was open instead of stacking on it; Back returns to the Agent tab, then leaves the app.
- **Large accounts use less memory**: opening the biggest chat on a large account peaks at about 107 MB instead of about 234 MB, and the app no longer asks Android for its larger memory allowance."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_316: ChangelogEntry = ChangelogEntry {
    id: "2026-11-16-phones-issue-chip-punctuation",
    date: "2026-11-16",
    title: "An issue reference keeps its punctuation",
    summary: "Android 0.14.147 and iOS 0.14.136: an issue reference in a chat message or description no longer leaves the full stop or comma that follows it alone at the start of the next line.",
    body: r##"- **Punctuation stays with the chip**: when a line wraps right after an issue reference, the full stop, comma or closing bracket touching it moves with it instead of starting the next line."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_315: ChangelogEntry = ChangelogEntry {
    id: "2026-11-16-desktop-cli-0-14-167-quiet-check-ins-and-build-cache",
    date: "2026-11-16",
    title: "Quiet check-ins on one line, and a self-cleaning build cache",
    summary: "Desktop and CLI 0.14.167: when a coding device's disk runs under 20 GB free, stale build output in the shared cargo target is cleared, and the device page shows what it freed in a \"Build cache\" row; a scheduled check-in with nothing to do is one line in the chat.",
    body: r##"- **A self-cleaning build cache**: when free disk on a coding device drops under 20 GB, the desktop and the `exponential` daemon clear stale build output from the repository's shared cargo target, keeping the newest two builds of each crate and anything built in the last two hours; turn it off with `cargoSweep.enabled` in settings.json.
- **Quiet check-ins on one line**: a scheduled check-in where the agent had nothing to do shows as one "Checked in, nothing to do" line, and several in a row share one line; a check-in where the agent wrote still shows its message.
- **A "Build cache" row**: after a sweep, the device page shows what it freed and when."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_314: ChangelogEntry = ChangelogEntry {
    id: "2026-11-16-phones-quiet-check-ins",
    date: "2026-11-16",
    title: "A quiet check-in is one line",
    summary: "Android 0.14.146 and iOS 0.14.135: when a scheduled agent checks in with nothing to do, the chat shows one line, \"Checked in, nothing to do\", and consecutive ones group together.",
    body: r##"- **Quiet check-ins are one line**: a scheduled check-in where the agent had nothing to do reads "Checked in, nothing to do" instead of a full turn.
- **Grouped**: several quiet check-ins in a row collapse into one line; a check-in where the agent wrote something still shows its schedule line and the message."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_313: ChangelogEntry = ChangelogEntry {
    id: "2026-11-16-phones-bubbles-hug-and-call-reason",
    date: "2026-11-16",
    title: "Phone bubbles that hug their text, and a call button that says why",
    summary: "Android 0.14.145 and iOS 0.14.134: your own short messages hug their text, your picture shows beside the offline placeholder, and a tap on the greyed call button says why.",
    body: r##"- **Bubbles hug their text** (Android): your own short messages sit in a bubble as wide as their text, not the whole column.
- **Your picture offline**: the placeholder shown while an agent's desktop is offline has your own picture beside it.
- **The call button says why**: a tap on the greyed call button shows the reason you can't call right now."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_312: ChangelogEntry = ChangelogEntry {
    id: "2026-11-16-desktop-cli-0-14-166-assistant-button-and-bubble-tails",
    date: "2026-11-16",
    title: "A new Assistant button and chat bubble tails",
    summary: "Desktop and CLI 0.14.166: the Assistant button is the 60 px Exponential mark with a soft shadow and sheen, greets you with a speech bubble, and chat bubbles get tails.",
    body: r##"- **A new Assistant button**: the Assistant button is now the 60 px Exponential mark with a soft shadow and a glassy sheen; it slides in the first time it shows and speaks up in a speech bubble to welcome you or when an agent needs you.
- **Chat bubble tails**: the first bubble of each group in a chat has a tail pointing at its sender, on the right for your own messages."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_311: ChangelogEntry = ChangelogEntry {
    id: "2026-11-16-phones-bubble-tails-and-server-calls",
    date: "2026-11-16",
    title: "Bubble tails on your phone, and calls a GPU server answers",
    summary: "Android 0.14.144 and iOS 0.14.133: chat bubbles get a tail on the first message of each group, and a call to an agent on a GPU server is answered there or falls back with the reason.",
    body: r##"- **Bubble tails**: the first bubble of each group gets a tail beside the sender's picture, and your own bubbles sit on the right with theirs on the left.
- **Servers answer calls**: calling an agent that runs on a server with a GPU speaks there; a server without one says "No usable GPU" and another desktop takes the call."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_310: ChangelogEntry = ChangelogEntry {
    id: "2026-11-16-desktop-cli-0-14-165-voice-and-assistant",
    date: "2026-11-16",
    title: "Agent calls on every desktop and server, and a bigger Assistant",
    summary: "Desktop and CLI 0.14.165: calls ring the agent's own desktop or GPU server and fall back with \"Voice on\" another desktop, and the Assistant widget opens bigger, resizes and sits on the page's dark ground.",
    body: r##"- **Calls ring the agent's desktop**: a call to an agent speaks on the desktop it runs on; when that desktop can't, another of your desktops answers and the call shows "Voice on" with its name.
- **Servers with a GPU answer too**: the `exponential` daemon on a server with a GPU takes its agents' calls, loading the voice only while a call needs it; a server without one says "No usable GPU" and hands the call to a desktop.
- **A bigger Assistant**: the Assistant widget opens larger, sized to the window, sits on the page's dark ground, and you can drag its edge to resize it."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_309: ChangelogEntry = ChangelogEntry {
    id: "2026-11-15-calls-ring-the-agents-server",
    date: "2026-11-15",
    title: "Call an agent on your server",
    summary: "An agent that runs on a server with a GPU now takes its calls itself. A server without one hands the call to one of your desktops, as before.",
    body: r##"- **The server speaks**: the `exponential` daemon on a server answers a call to an agent that runs there, in the agent's own voice, with no microphone or speakers of its own.
- **Only while it's needed**: the voice is checked once, loads when a call rings and is unloaded after ten quiet minutes, so the GPU is free the rest of the time.
- **A server without a GPU**: its device page says "No usable GPU", and calls go to the desktop you're at or your newest desktop that can speak, which the call shows as "Voice on" with its name."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_308: ChangelogEntry = ChangelogEntry {
    id: "2026-11-15-phones-calls-ring-the-agents-desktop",
    date: "2026-11-15",
    title: "Calls from your phone ring the agent's desktop",
    summary: "Android 0.14.143 and iOS 0.14.132: a call to an agent rings the desktop it runs on, and when another desktop has to answer the call shows \"Voice on\" with its name.",
    body: r##"- **The agent's desktop answers**: calling an agent from your phone rings the desktop the agent runs on and speaks in its voice there.
- **A fallback that says so**: when that desktop is offline, has no usable GPU or the agent runs on a server, your newest desktop that can speak takes the call, and the call shows "Voice on" with its name.
- **A clear reason**: with no desktop that can speak, the call says so instead of waiting."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_307: ChangelogEntry = ChangelogEntry {
    id: "2026-11-15-calls-ring-the-agents-desktop",
    date: "2026-11-15",
    title: "Calls ring the agent's own desktop",
    summary: "A call to an agent rings the desktop it runs on. When that desktop can't speak, another of your desktops answers and the call shows which one.",
    body: r##"- **The agent's desktop answers**: calling an agent from your phone, the web or the desktop app rings the desktop the agent runs on and speaks in its voice there.
- **A fallback that says so**: when that desktop is offline, has no usable GPU or the agent runs on a server, the desktop you're at or your newest desktop that can speak takes the call, and the call shows "Voice on" with its name.
- **Call from any desktop**: the desktop app calls an agent on another machine like your phone does, over the relay. Push to talk works on the desktop you're at."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_306: ChangelogEntry = ChangelogEntry {
    id: "2026-11-15-desktop-assistant-button-clear",
    date: "2026-11-15",
    title: "Nothing under the Assistant button on the desktop",
    summary: "Desktop and CLI 0.14.164: the floating Assistant button no longer covers the plan tab's Next button, the board's bulk bar, the Chats selection bar or the last rows of a scrolled pane.",
    body: r##"- **Plan tab**: with a question waiting, Next sits beside the Assistant button instead of under it.
- **Selection bars**: the board's bulk bar and the Chats selection bar keep clear of the button when you select issues or chats.
- **Scroll ends**: scroll any long pane to the end and its last row stays clear of the button."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_305: ChangelogEntry = ChangelogEntry {
    id: "2026-11-15-desktop-voice-per-agent",
    date: "2026-11-15",
    title: "A voice for every agent on the desktop",
    summary: "Desktop and CLI 0.14.163 with eDE 0.2.26: every agent's settings page on the desktop has a Voice section, your voice device speaks each agent's replies in that agent's voice, and your own chat bubbles in eDE take the new bubble colour.",
    body: r##"- **Voice per agent**: open an agent's settings on the desktop, a team agent or the Assistant, and set its language, a voice clip, what the clip says and its wake phrase.
- **Spoken in its voice**: the desktop's voice features read each agent's replies and calls in that agent's own voice; rows you leave empty use your own voice settings.
- **eDE chat bubbles**: your own messages in eDE's chats use the same bubble colour as the desktop app."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_304: ChangelogEntry = ChangelogEntry {
    id: "2026-11-15-phones-bubbles-app-chat-voice",
    date: "2026-11-15",
    title: "Chat bubbles, one chat per app and a voice per agent on your phone",
    summary: "Android 0.14.142 and iOS 0.14.131 bring chat bubbles with a time on each, one chat per app with its agent, a Voice section on every agent's settings page, and the / menu's notes above the card.",
    body: r##"- **Chat bubbles**: messages sit in bubbles of their own colour, every bubble shows its time, and a turn that ended quietly says so on its own line.
- **One chat per app**: an app's chat is your own chat with the app's agent, and the app's settings pick where that agent runs.
- **Voice per agent**: every agent's settings page has a Voice group with its language, a voice clip, the clip's transcript and the wake phrase.
- **The / menu**: its notes and the Home menu draw above the card, as on the web."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_303: ChangelogEntry = ChangelogEntry {
    id: "2026-11-15-voice-per-agent",
    date: "2026-11-15",
    title: "Every agent gets its own voice",
    summary: "Each agent's settings page has a Voice group: its language, a voice clip, the clip's transcript and its wake phrase. Your voice device speaks each agent's replies in that voice.",
    body: r##"- **Voice per agent**: every agent's settings page, team agents and the Assistant, has a Voice group with the language, a voice clip (a WAV upload you can remove again), what the clip says and the wake phrase.
- **Spoken in its voice**: your voice device reads each agent's replies and calls in that agent's own voice. Rows you leave empty use your own voice settings."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_302: ChangelogEntry = ChangelogEntry {
    id: "2026-11-15-desktop-events-tab-key-reseal",
    date: "2026-11-15",
    title: "The Events tab, one chat per app and sturdier agent chats on the desktop",
    summary: "Desktop and CLI 0.14.162: an app's Events tab and one chat per app on the desktop, clearer chat bubbles, messages to an agent or app that no longer fail on a chat the desktop had not caught up on, and nothing hidden under the Assistant button.",
    body: r##"- **Events tab**: open an app on the desktop and pick Events to see its agent's triggers, the app's webhooks and the last week's runs.
- **One chat per app**: the chat in an app's editor is your own chat with the app's agent, and the app's settings pick where that agent runs.
- **Chat bubbles**: every bubble shows its time, and a turn that ended quietly says so on its own line.
- **Agent and app chats catch up**: when your chat with an agent or app moved on elsewhere (a new chat or new keys) before the desktop synced it, the desktop app asks the server, seals your message again and sends it once instead of failing.
- **Nothing under the Assistant button**: the floating Assistant button no longer covers the last row or a page's buttons in the bottom-right corner."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_301: ChangelogEntry = ChangelogEntry {
    id: "2026-11-15-one-chat-per-app",
    date: "2026-11-15",
    title: "One chat per app, and where its agent runs",
    summary: "An app's editor chat is now your chat with the app's agent: one per member, never ended when you leave, and the app's settings pick where it runs.",
    body: r##"- **One chat per app**: the chat in an app's editor is your own chat with the app's agent. It shows once in Chats (as the app), triggers land in it, and leaving the editor no longer ends it.
- **Where it runs**: the app's settings have a new Agent group. Runs on each member's own device by default, or pick a device shared with the team to run everyone's chat there, with its account, model, skills and MCP servers.
- **Same headers everywhere**: every group on an app's settings page now uses the same section header as the agent settings page."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_300: ChangelogEntry = ChangelogEntry {
    id: "2026-11-15-phones-events-tab-memory",
    date: "2026-11-15",
    title: "An Events tab on your phone, and Android stays open in big accounts",
    summary: "Android 0.14.141 and iOS 0.14.130 bring every app's Events tab, re-seal a chat whose keys changed before sending, and Android keeps a large account inside its memory.",
    body: r##"- **Events tab**: open an app and pick Events to see its agent's triggers, its webhooks and the last week's runs.
- **Changed keys**: a message into an encrypted chat whose keys changed meanwhile is re-sealed and sent again once, instead of failing.
- **Android memory**: a large account syncs one table at a time, so the app no longer closes itself after a while in a big chat or session list."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_299: ChangelogEntry = ChangelogEntry {
    id: "2026-11-14-app-events-tab",
    date: "2026-11-14",
    title: "An Events tab on every app",
    summary: "Apps get an Events tab beside Preview and Data: the app agent's triggers, the app's webhooks and the runs of the last week.",
    body: r##"- **Events tab**: open an app and pick Events to see its agent's triggers (schedules, team events, record writes, webhooks), switch them on or off, add schedules and events, and delete the rest.
- **What each trigger does**: a trigger that runs a binding says what it runs on a second line.
- **Recent runs**: the last week's runs with their outcome: Ran, Woke agent, Failed, Dropped (over 30 a minute), Paused (the agent's owner can't write) or Refused (a webhook delivery that didn't verify).
- **Webhooks** moved from the app's settings to the Events tab; the Automations group in settings is gone."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_298: ChangelogEntry = ChangelogEntry {
    id: "2026-11-14-desktop-chat-shell-folders",
    date: "2026-11-14",
    title: "Folders, one chat menu and a floating Assistant on the desktop",
    summary: "Desktop and CLI 0.14.161 and eDE 0.2.25: sidebar folders you can drag, one chat shell with a single … menu, the floating Assistant, one settings page for every agent, and [Image #N] in chat composers.",
    body: r##"- **Sidebar folders**: group boards, agents and apps into folders and drag them into the order you want; the order follows you to every device.
- **One chat shell**: every chat has one … menu, no gear, and your own messages show your avatar on the right.
- **Floating Assistant**: a round button in the bottom-right corner opens your Assistant's chat over the page.
- **One agent settings page**: your Assistant and your team agents share one settings page, with a Model, a Check in and triggers for every agent; an app's automations are now its agent's triggers.
- **Images in the composer**: an image you attach shows up as [Image #1] right where you are typing.
- **My issues tabs**: a board's My issues lists only your issues on that board."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_297: ChangelogEntry = ChangelogEntry {
    id: "2026-11-14-android-memory-stopgap",
    date: "2026-11-14",
    title: "Android stays open in long sessions",
    summary: "Android 0.14.140 gives the app more memory, so it no longer crashes over and over on some phones while a large chat or session list is open.",
    body: r##"- **Fewer crashes**: on phones where Exponential kept closing itself after a while in a big chat, the app now has more room and stays open. A proper fix for the memory use follows."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_296: ChangelogEntry = ChangelogEntry {
    id: "2026-11-14-app-triggers",
    date: "2026-11-14",
    title: "App automations are the app agent's triggers",
    summary: "An app's automations now live on its agent as triggers: the same list as every agent's, and they can also wake the agent instead of running a binding.",
    body: r##"- **One trigger list**: an app's automations moved onto its agent, so a schedule, a team event, a record write or a webhook is one trigger in the same list every agent has. Nothing to do on your side: existing automations moved over with their history and keep firing.
- **Wake the agent**: a trigger without a binding wakes the app's agent with a card in its chat (and an optional prompt), so judgement goes to the agent, not a fixed binding.
- **Runs as the owner**: a binding runs as the app agent's owner, the app's creator, like every trigger. It pauses while they lack write access, and the team's owners are told.
- **Rate cap**: the 30 runs a minute per app counts only runs that actually ran, so a burst no longer blocks the next minute."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_295: ChangelogEntry = ChangelogEntry {
    id: "2026-11-14-one-agent-settings-page",
    date: "2026-11-14",
    title: "One settings page for every agent",
    summary: "Your Assistant and your team agents now share one settings page: every agent gets a Model, a Check in and its own triggers.",
    body: r##"- **Same page for every agent**: Runs on (device, account, model, skills, MCP servers), then Triggers, in the same order for your Assistant and your team agents.
- **Check in for every agent**: the first Triggers row picks how often an agent checks in (every 15 or 30 minutes, every hour, every day, or off).
- **More triggers for your Assistant**: add schedules and events to your Assistant too, not just its check in.
- **Model for team agents**: pick the model a team agent runs on, like your Assistant's."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_294: ChangelogEntry = ChangelogEntry {
    id: "2026-11-14-phones-chat-shell-release",
    date: "2026-11-14",
    title: "One chat menu and sidebar folders on your phone",
    summary: "Android 0.14.139 and iOS 0.14.129 bring the one `…` chat menu, your sidebar folders, My issues tabs on a board and [Image #1] placeholders in every chat composer.",
    body: r##"- **One `…` menu**: every chat, agent and app shares one menu; the settings gear is gone and your own messages carry your picture on the right.
- **Sidebar folders**: the folders you make on the desktop app or the web show on your phone.
- **My issues**: a board's All issues, My issues and Drafts are tabs, and My issues lists only yours on that board.
- **Image placeholders**: attaching an image in a chat puts `[Image #1]` at the cursor."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_293: ChangelogEntry = ChangelogEntry {
    id: "2026-11-14-assistant-floating-button",
    date: "2026-11-14",
    title: "Your Assistant floats over every page",
    summary: "On the desktop app and the wide web, your Assistant moved out of the sidebar into a round button in the bottom-right corner that opens its chat right there.",
    body: r##"- **Always at hand**: the round button with the Exponential mark sits in the bottom-right corner of every page and shows the same count badge as before, yellow when it needs you.
- **Chat without leaving**: press it to chat with your Assistant in a small window over the page; the arrow opens the full chat and the minus tucks it away again.
- **Phones unchanged**: on iOS and Android your Assistant stays the first row in Chats."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_292: ChangelogEntry = ChangelogEntry {
    id: "2026-11-14-board-my-issues-tabs",
    date: "2026-11-14",
    title: "My issues shows this board's issues",
    summary: "A board's My issues tab now lists only your issues on that board, and its count matches.",
    body: r##"- **My issues**: the tab counts and lists the issues assigned to you on the board you are looking at, not across every board of the team.
- **Board tabs**: All issues, My issues and Drafts now use the same tab strip as a session."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_291: ChangelogEntry = ChangelogEntry {
    id: "2026-11-14-image-placeholders-in-every-chat",
    date: "2026-11-14",
    title: "[Image #1] in every chat",
    summary: "An image you attach in an open chat now drops its [Image #1] placeholder at the cursor, just like a new message does.",
    body: r##"- **Placeholders everywhere**: attaching an image in a chat, an agent chat, the Assistant or an app editor puts `[Image #1]`, `[Image #2]` and so on at the cursor, so you can say which image you mean.
- **Removing an image**: its placeholder goes too and the others renumber.
- **Same limits**: four images and four files per message, with the same messages when a pick does not fit."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_290: ChangelogEntry = ChangelogEntry {
    id: "2026-11-14-one-chat-shell",
    date: "2026-11-14",
    title: "One menu for every chat",
    summary: "Chats, agents and apps share one `…` menu with settings opening beside the chat, a collapse button instead of Back, your own picture on your messages, and long messages fold.",
    body: r##"- **One `…` menu**: a chat, an agent, the Assistant and an app now share the same menu: Link or file an issue (chats and agents), Compact conversation, New conversation, the agent or app settings, then Export and Delete. The settings gear in the header and the + over the Issues tab are gone.
- **Empty tabs**: Issues, Sessions and Results stay greyed out until there is something in them.
- **Settings beside the chat**: Agent settings and App settings open next to the conversation on wide screens and as their own page on phones, never on the Settings screen. Right-clicking an agent in the sidebar offers the same menu.
- **Collapse**: on wide screens the pane next to the chat starts with a collapse button that brings the chat back to full width; pressing a tab, even the one already selected, closes whatever was open over it.
- **Apps**: the editor's tabs are Preview, Data and Versions, with the chat always on the left; Export and Delete app moved from the app's settings into the `…` menu, and leaving the editor no longer stops its session.
- **Sidebar**: an app's agent is listed under Apps only, in the sidebar and in Settings › Agents.
- **Your messages**: your own messages carry your picture on the right and may use the full width of the conversation.
- **Long messages**: every message longer than six lines, including reports from other sessions, folds behind Show more, and long links or codes wrap instead of stretching the bubble."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_289: ChangelogEntry = ChangelogEntry {
    id: "2026-11-14-sidebar-folders",
    date: "2026-11-14",
    title: "Sidebar folders",
    summary: "Drag boards, agents and apps to reorder them. Drop one onto another to make a folder; your layout follows you to your phone.",
    body: r##"- **Reorder**: on the desktop app and wide web, drag a board, agent or app; a line shows where it lands.
- **Folders**: drop a row onto another and both move into a new folder, named in place (Enter saves, Esc keeps "New folder"); drop onto a folder to move in. Right-click a folder to rename or ungroup it. Folders open and close, and each device remembers which ones you folded.
- **Phones**: the board pickers and the Apps list show your folders."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_288: ChangelogEntry = ChangelogEntry {
    id: "2026-11-14-phones-widgets-release",
    date: "2026-11-14",
    title: "Widgets and agent shortcuts on your phone",
    summary: "Android 0.14.138 and iOS 0.14.128 bring the home screen widgets, agent chat shortcuts that open their chat from a cold start, and Everyone else access for apps.",
    body: r##"- **Home screen widgets**: Board, My issues and Needs you; a tap opens the issue or chat.
- **Agent chat shortcuts**: long-press the app icon for your Assistant; a pinned shortcut opens that chat whether the app was closed or open.
- **App access**: owners set an app's Everyone else access in Settings › MCP › Access on phones too."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_287: ChangelogEntry = ChangelogEntry {
    id: "2026-11-14-phone-widgets-agent-shortcuts",
    date: "2026-11-14",
    title: "Home screen widgets and agent chat shortcuts",
    summary: "Phones get Board, My issues and Needs you widgets, and a shortcut to an agent's chat now opens that chat.",
    body: r##"- **Agent chat shortcuts**: long-press the app icon for your Assistant next to New issue and New chat; a shortcut you pinned to the home screen now opens that chat instead of wherever the app was, and Back returns to the Agent tab.
- **Home screen widgets**: add a board's open issues, your issues in the teams you pick, or the plans and questions waiting on you; a tap opens the issue or chat.
- **Siri and Shortcuts**: on iOS, ask to open an agent's chat in Exponential."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_286: ChangelogEntry = ChangelogEntry {
    id: "2026-11-14-app-agents-render",
    date: "2026-11-14",
    title: "App agents can check their screens",
    summary: "An agent building an app can render or screenshot each screen as a member sees it, read the catalog in parts, and name members by user id, member id or email.",
    body: r##"- **Render before publish**: an app's agent reads any screen as text, bound to real data as you or another member would see it, with the problems it finds (empty lists, failed expressions).
- **Screenshots**: on a Linux or Apple silicon device, the agent can also take a picture of a screen to check it and show you.
- **Smaller catalog reads**: agents fetch only the parts of the app catalog they need.
- **Members by any id**: writing a record for a member takes their user id, member id or email."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_285: ChangelogEntry = ChangelogEntry {
    id: "2026-11-14-desktop-sessions-start-at-once",
    date: "2026-11-14",
    title: "Queued sessions start at once on the desktop",
    summary: "Desktop and CLI 0.14.159: a newly queued session starts right away even after a long sync backlog, typing ü through an X input method no longer crashes the app, a session nobody picked up now tells its parent, and CI runs no longer lose their runner.",
    body: r##"- **Sessions start at once**: the desktop app folds a long backlog of sync changes in one step, so a session you queue starts right away instead of after the backlog.
- **No crash on ü**: typing an umlaut through an X input method on Linux no longer crashes the desktop app, and crash reports still arrive when the reporting tunnel refuses a connection.
- **Not picked up**: when a device never starts a session's first turn, the session reads Not picked up and its parent hears about it.
- **Recently touched issues**: app lists can show the issues you (or a teammate) touched within a time range.
- **CI runs keep their runner**: the CLI runs CI job steps at idle priority while the daemon keeps normal priority, so long builds no longer end as runner lost, and the desktop Runs table shows when each run started."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_284: ChangelogEntry = ChangelogEntry {
    id: "2026-11-14-app-default-access",
    date: "2026-11-14",
    title: "Choose who can use each app",
    summary: "Owners can now set an app's access for everyone else, so an app can be limited to the members you pick.",
    body: r##"- **Everyone else**: in Settings › MCP › Access each app has an Everyone else row. Set it to None and only the members you give access, the app's creator and owners see the app; Read only lets them look without changing anything.
- **Agents can set it too**: owners' agents set the default and per-member access with the apps tool."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_283: ChangelogEntry = ChangelogEntry {
    id: "2026-11-14-widget-reporter-emails",
    date: "2026-11-14",
    title: "Choose which emails widget reporters get",
    summary: "Each widget can now turn off the confirmation and the resolved email its reporters get.",
    body: r##"- **Reporter emails**: a widget's General tab has two switches, one for the confirmation on submit and one for the email when the issue is closed; Reply to reporter still always sends."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_282: ChangelogEntry = ChangelogEntry {
    id: "2026-11-13-phones-one-native-library",
    date: "2026-11-13",
    title: "Smaller phone apps",
    summary: "Android 0.14.137 and iOS 0.14.127 ship one native library instead of three, so both apps download and install smaller.",
    body: r##"- **Smaller phone apps**: the Android and iOS apps now carry a single native library, about 3.5 MB less on Android and 2.9 MB less on iOS."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_281: ChangelogEntry = ChangelogEntry {
    id: "2026-11-13-desktop-notifications-ticks",
    date: "2026-11-13",
    title: "Desktop notifications, delivery ticks and a lighter daemon",
    summary: "Desktop and CLI 0.14.158: notifications in the desktop app follow the new rules, sent messages show delivery ticks, the window drags by its tab band again, and the CLI daemon uses far less memory.",
    body: r##"- **Desktop notifications**: while the app has focus you get a short in-app notice instead of a system notification; reading something clears its notification, and each source can be switched off.
- **Delivery ticks**: a message you send is your own bubble right away, with ticks for received by the device and processed by the agent; a failed send offers Retry, and an unprocessed one can be cancelled.
- **The window drags again**: the desktop app's top tab band moves the window again, and its +N menu opens below the band.
- **CI runner fixes**: a new push supersedes a repository's pending runs, and the runner keeps its token out of the process list.
- **A lighter daemon**: the CLI daemon idles at a fraction of its old memory, and `exponential devices` lists your devices as clean rows."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_280: ChangelogEntry = ChangelogEntry {
    id: "2026-11-13-android-8-notifications-fix",
    date: "2026-11-13",
    title: "Notifications work on Android 8",
    summary: "Android 0.14.136 fixes a crash on Android 8.0 and 8.1 when the first agent notification arrived.",
    body: r##"- **Android 8.0 and 8.1**: the first notification from an agent no longer crashes the app while it sets up its notification channels."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_279: ChangelogEntry = ChangelogEntry {
    id: "2026-11-13-phones-notifications-ticks",
    date: "2026-11-13",
    title: "Notifications and delivery ticks on your phone",
    summary: "Android 0.14.135 and iOS 0.14.126: quieter notifications that clear when read elsewhere, delivery ticks on what you send, and new Android sessions stream at once.",
    body: r##"- **Quieter notifications**: while the app is open a notification shows as a short notice, or not at all when that chat is on screen; reading it on another device clears it from your phone.
- **Delivery ticks**: a message you send shows a clock until it is sent, then one tick, then two once its session has it.
- **Android chats**: a session you start from the phone streams right away, images shared from other apps reach the composer, and pasted images no longer end up in session titles."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_278: ChangelogEntry = ChangelogEntry {
    id: "2026-11-13-share-picked-team",
    date: "2026-11-13",
    title: "Shared items land in the team you pick",
    summary: "Sharing into Exponential on Android or iPhone now files the new issue in the team you picked, on one of its boards. Issue chips have the same spacing on every platform.",
    body: r##"- **Sharing**: picking a team on the Share to page now drives the whole new issue: that team's boards, its last used board as the default, and its members, labels and statuses.
- **Issue chips**: the assignee picture and label dots in an issue's chips have the same size and spacing on Android, iPhone, web and desktop."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_277: ChangelogEntry = ChangelogEntry {
    id: "2026-11-13-quieter-notifications",
    date: "2026-11-13",
    title: "Quieter notifications",
    summary: "While the app is open you get a short notice instead of a system notification, and nothing at all when you are already looking at it. Reading something on one device clears its notification everywhere.",
    body: r##"- **In the app**: a new notification shows as a toast with Open, or not at all when the chat or issue is already on screen.
- **Read once, cleared everywhere**: opening a chat or an issue, or marking things read, removes its notifications from your other devices too.
- **Choose who notifies you**: Settings › Notifications has a switch for your Personal Assistant, one per team agent and one for temporary sessions. They apply to push, desktop and email."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_276: ChangelogEntry = ChangelogEntry {
    id: "2026-11-13-desktop-ci-runner",
    date: "2026-11-13",
    title: "Desktop and CLI run your team's CI",
    summary: "Desktop and CLI 0.14.157: the CLI daemon is a CI runner for your team, repositories show their CI runs and CI settings, and Exponential repositories work from the desktop app and the CLI.",
    body: r##"- **A CI runner in the daemon**: `exponential daemon` runs your team's CI jobs once its device's CI runner is turned on in the device settings; it can also serve GitHub Actions for repositories that opt in.
- **Runs on the repository page**: the Runs tab lists the repository's CI runs; open one for its jobs, steps and live log, and re-run or cancel it.
- **CI settings**: a repository's Settings tab holds its pipelines, required checks, secrets and the GitHub switches.
- **Exponential repositories**: `git clone exp://<team>/<name>` works through the CLI and the desktop app, and the IDE sidebar shows a repository's pull requests as a tree."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_275: ChangelogEntry = ChangelogEntry {
    id: "2026-11-13-repo-runs-ci-settings",
    date: "2026-11-13",
    title: "Runs and CI settings on the repository page",
    summary: "A repository's Runs tab lists its CI runs, and its Settings tab holds the CI setup: required checks, secrets and the GitHub switches.",
    body: r##"- **Runs**: every run of the repository's CI, newest first, with its status, commit, branch, trigger and duration. Open one to see its jobs and log.
- **CI settings**: the repository's pipelines with their state, the checks the merge queue waits for, and secrets your pipelines can use (values are never shown again).
- **GitHub repositories**: report our checks to GitHub as commit statuses, and let team devices with a CI runner also run the repository's GitHub Actions jobs."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_274: ChangelogEntry = ChangelogEntry {
    id: "2026-11-13-own-ci-run-page",
    date: "2026-11-13",
    title: "Our own CI: a run page and a runner on your devices",
    summary: "A check from Exponential's own CI opens its run: the jobs, their steps and the log as it streams. Any desktop or server can run your team's jobs.",
    body: r##"- **The run page**: a check's Details open the run in the app: status, duration, runner and commit, every job, the steps of the one you pick and its log following along live. Re-run the failed jobs or cancel a run from there.
- **Runners on your devices**: a device's settings have a CI runner section: turn it on, add labels, choose how many jobs it runs at once and their timeout, and see its recent jobs. Phones set a runner up; jobs run on desktops and servers."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_273: ChangelogEntry = ChangelogEntry {
    id: "2026-11-13-exponential-repositories",
    date: "2026-11-13",
    title: "Repositories without GitHub",
    summary: "Create a repository that lives on your team's storage: git push to exp://, open pull requests and let the merge queue land them, with backups after every merge and an optional GitHub mirror.",
    body: r##"- **Exponential repositories**: Settings › Repositories › Add repository now offers GitHub or Exponential. An Exponential repository lives in your team's storage and counts toward it; `git clone exp://<team>/<name>` works through the CLI and the desktop app.
- **The repository page**: tap a repository to see its pull requests as a tree with checks and merge status, its branches, and its settings.
- **Backups and mirror**: every merge saves a backup you can restore, and owners can mirror the repository to GitHub."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_272: ChangelogEntry = ChangelogEntry {
    id: "2026-11-13-android-memory-fix",
    date: "2026-11-13",
    title: "Android stays within memory in large chats",
    summary: "The Android app fixes a crash from running out of memory, and a sign-out race.",
    body: r##"- **No more out-of-memory crash**: Android keeps a chat's memory bounded however large its session tree grows, so long chats no longer crash the app.
- **No surprise sign-out**: a late answer from an old login no longer signs you out of a newer one."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_271: ChangelogEntry = ChangelogEntry {
    id: "2026-11-13-composer-drafts-on-phones",
    date: "2026-11-13",
    title: "Drafts follow you to your phone",
    summary: "iPhone, iPad and Android keep what you type in any composer as a synced draft, links open right at their card, and tables fit their columns.",
    body: r##"- **Synced drafts**: text you type in a chat, comment or issue composer on a phone stays as a draft and shows up on your other devices until you send it.
- **Links land on their card**: a notification, an inbox row or a link to a question, plan or result opens the chat scrolled to that card.
- **Tables fit**: Markdown tables size their columns by the same rule on every app."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_270: ChangelogEntry = ChangelogEntry {
    id: "2026-11-13-desktop-drafts-badges",
    date: "2026-11-13",
    title: "Drafts follow you into the desktop app",
    summary: "Desktop and CLI 0.14.156: unsent text syncs between your devices, every count is a number, tabs are back on top, tables fit their columns and Windows notifications no longer stall the app.",
    body: r##"- **Synced composer drafts**: text you start in any composer (a chat, a comment, a new issue) is kept as a draft and picks up where you left it on the web, the desktop app, your phones and Local desktops.
- **Count badges**: Needs you, Chats, the Inbox and the rest show a number in one badge instead of a dot.
- **Tabs on top**: the desktop app's tabs sit in the top band again, terminals included; inside Exponential Desktop they stay at the bottom.
- **Jumps land on their card**: opening a plan or question from Needs you or a link scrolls to it, and dragging in the desktop chat selects text again.
- **Tables fit**: Markdown tables size their columns by one shared rule on every platform.
- **Windows fixes**: notifications no longer block the window, and a window closed from the taskbar no longer crashes the app.
- **Faster and lighter**: agent usage refreshes for every login in parallel, agent runs and builds run at background priority, and the desktop app hangs less on busy frames."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_269: ChangelogEntry = ChangelogEntry {
    id: "2026-11-13-deep-links-land",
    date: "2026-11-13",
    title: "Jumps to a plan or question land on it",
    summary: "Opening a plan or question from Needs you, a link or a waiting chip now loads the chat around it, scrolls it into view and rings it, on every platform.",
    body: r##"- **Older messages too**: a card older than what the chat has loaded pages the earlier messages in first, then scrolls to it.
- **Holds still**: while it gets there the chat no longer jumps back to the newest message; scrolling yourself cancels the jump.
- **Select text in the desktop chat**: dragging across a message selects its text again instead of scrolling the chat; the chat only scrolls once you drag to its edge."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_268: ChangelogEntry = ChangelogEntry {
    id: "2026-11-13-tabs-on-top",
    date: "2026-11-13",
    title: "Tabs are back on top in the desktop app",
    summary: "The desktop app draws its tabs on top again, terminals included, in one strip; inside Exponential Desktop they stay at the bottom.",
    body: r##"- **Tabs on top**: on macOS, Windows and Linux the desktop app's tabs sit in the top band again, next to the window controls; the empty space beside them still moves the window.
- **Terminals are tabs like any other**: a terminal sits in the same strip as issues and chats, and Close others and Close all take terminals too; closing a terminal that still runs something asks first.
- **Exponential Desktop**: inside Exponential Desktop the tabs stay at the bottom."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const COUNT_BADGES: ChangelogEntry = ChangelogEntry {
    id: "2026-11-12-phones-todo-title-cards",
    date: "2026-11-12",
    title: "Tidier session sheets on phones",
    summary: "A session's to-do sheet shows its title once on every app, question cards stay with the step that posted them, and iPhone chats full of issue links no longer stall.",
    body: r##"- **One to-do title**: a session's to-do sheet lists its items under one title instead of repeating it, on the web, the desktop app, iPhone, iPad and Android.
- **Cards stay put**: a question or plan card stays next to the step that posted it, even after the Assistant edits its status card.
- **No stall on iPhone**: a chat with many issue links no longer freezes the iPhone or iPad app while it syncs."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_267: ChangelogEntry = ChangelogEntry {
    id: "2026-11-12-count-badges",
    date: "2026-11-12",
    title: "One count badge everywhere",
    summary: "Every unread or waiting signal is now a number in the same badge on every platform: yellow when something waits on you, grey for plain unread.",
    body: r##"- **Numbers, not dots**: Needs you, Chats, your agents, the Inbox, Drafts, chat rows and the team picker each show how many things need you, in one badge with the same size and colours everywhere; past 99 it reads 99+.
- **Yellow means waiting on you**: a plan, a question or a ready PR turns the badge yellow; plain unread stays grey.
- **App icon**: the app icon shows how many things wait on you across all your teams.
- **Running is not a count**: the green running dots left the menu; running work shows on its own row."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_266: ChangelogEntry = ChangelogEntry {
    id: "2026-11-12-desktop-selection-todo",
    date: "2026-11-12",
    title: "Code blocks select cleanly in the desktop app",
    summary: "Selecting text across a code block highlights every line, a session's todo list shows its title once, and busy session trees answer faster.",
    body: r##"- **Code block selection**: selecting text in a code block in the desktop app highlights every selected line, not only the first.
- **Todo title once**: a session's todo list shows its title once, on every app.
- **Faster session trees**: replies and End no longer wait on each other in a busy session tree, and held trees load in batches."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_265: ChangelogEntry = ChangelogEntry {
    id: "2026-11-12-trash-desktop",
    date: "2026-11-12",
    title: "Deleted issues come back in the desktop app",
    summary: "The desktop app and the CLI move a deleted issue to the team's trash, Local desktops included, and computer use can work with the clipboard.",
    body: r##"- **Trash on the desktop**: deleting an issue in the desktop app moves it to the team's trash, and team settings › Boards lists it with Restore. A Local desktop keeps its own trash, offline.
- **Clipboard for computer use**: agents can paste text, copy the selection and read the clipboard on Linux (X11), eDE, macOS and Windows.
- **Dismissed cards stay dismissed**: a card you dismissed in a chat stays dismissed after the desktop app restarts.
- **Fable 5.2 everywhere**: every Claude child, Local runs included, runs Fable 5.2."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_264: ChangelogEntry = ChangelogEntry {
    id: "2026-11-12-issue-trash-on-phones",
    date: "2026-11-12",
    title: "Deleted issues come back on phones",
    summary: "iPhone, iPad and Android move a deleted issue to the team's trash, and team settings › Boards lists it with Restore.",
    body: r##"- **Trash on phones**: deleting an issue on iPhone, iPad or Android moves it to the team's trash with its comments, files and relations, for 30 days.
- **Deleted issues**: team settings › Boards on a phone lists the deleted issues with Restore for every member, and Delete forever for owners."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_263: ChangelogEntry = ChangelogEntry {
    id: "2026-11-12-issue-trash",
    date: "2026-11-12",
    title: "Deleted issues go to a trash",
    summary: "Deleting an issue moves it to the team's trash for 30 days, with its comments, relations and links, and anyone on the team can restore it.",
    body: r##"- **Issue trash**: deleting an issue, one or many, from any app or over MCP moves it to the team's trash. It disappears everywhere, keeps its comments, files, relations and links, and is deleted for good after 30 days.
- **Restore**: team settings › Boards lists the deleted issues with Restore for every member, and Delete forever for owners. Agents restore with the MCP issues_write restore operation.
- **In the event stream**: issue.deleted, issue.restored and issue.purged go to the team's events, so agents and apps can react.
- **Local desktops too**: a Local desktop's deleted issues go to its own trash the same way, offline, with Restore and Delete forever in its settings."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_262: ChangelogEntry = ChangelogEntry {
    id: "2026-11-12-large-chats-desktop",
    date: "2026-11-12",
    title: "Large chats open fast in the desktop app",
    summary: "The desktop app opens long chats at once and starts without a pause, long chats scroll smoothly on the web, and desktop crash symbols upload smaller.",
    body: r##"- **Large chats open fast**: the desktop app and the CLI load a long chat in windows from the device instead of all at once, start without blocking the window, and Results covers the whole chat. On the web, long chats scroll smoothly.
- **One MCP list**: Settings › MCP lists the built-in and your team's servers together, and every row unfolds to its tools.
- **Smaller crash symbols**: desktop and CLI builds upload only what crash reports need."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_261: ChangelogEntry = ChangelogEntry {
    id: "2026-11-12-instant-large-chats-on-phones",
    date: "2026-11-12",
    title: "Large chats open instantly on phones",
    summary: "Phones show a long chat from what they stored last time while the rest loads, the MCP picker rows match the web, and Settings › MCP is one list.",
    body: r##"- **Instant large chats**: iPhone, iPad and Android paint a long chat from the tail they stored last time, then catch up, so it opens without a wait.
- **MCP picker like the web**: choosing a session's MCP servers on a phone shows the same rows with each server's brand mark.
- **One MCP list**: Settings › MCP lists the built-in and your team's servers together, and every row unfolds to its tools.
- **Smaller crash symbols**: phone builds upload only what crash reports need, so symbol uploads stay small."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_260: ChangelogEntry = ChangelogEntry {
    id: "2026-11-12-mcp-read-and-write-tools",
    date: "2026-11-12",
    title: "Exponential's MCP tools come as reads and writes",
    summary: "Every MCP tool now comes as a read-only tool plus a _write twin with titles and hints, ready for Claude's connector directory.",
    body: r##"- **Reads and writes apart**: each area of Exponential's MCP server is now two tools, one that only reads (exponential_issues) and a _write twin for changes (exponential_issues_write), so Claude reads without asking and asks before it changes something.
- **Titles and hints**: every tool carries a title and a read-only or destructive hint, as Claude's connector directory asks for.
- **Use Exponential in Claude**: a new docs page covers connecting claude.ai, Claude Desktop, the mobile apps and Claude Code."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_259: ChangelogEntry = ChangelogEntry {
    id: "2026-11-12-crash-reports",
    date: "2026-11-12",
    title: "Crash reports from the desktop app, the CLI and Exponential Desktop",
    summary: "When the desktop app, the CLI daemon or Exponential Desktop crashes, the next start sends a crash report if diagnostics are on, and every Claude login on a device now shares one set of conversations.",
    body: r##"- **Crash reports**: a crash of the desktop app, the CLI daemon or Exponential Desktop is written down on the device and sent at the next start, so it can be fixed. Only with "Send diagnostics" on: when it is off, the report is deleted unsent.
- **One conversation store per device**: every Claude login shares the same conversations, plans and rewind checkpoints. The desktop app or the CLI moves existing ones over on its next start, and "Remove account" keeps a login's chats.
- **Exponential Desktop 0.2.19**: carries the same crash reports."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_258: ChangelogEntry = ChangelogEntry {
    id: "2026-11-12-large-chats-on-phones",
    date: "2026-11-12",
    title: "Large chats open fast on phones",
    summary: "Long chats on iPhone, iPad and Android open on their newest messages and load earlier ones as you scroll up, and Android sends crash reports from the first start.",
    body: r##"- **Large chats open fast**: a long chat opens on its newest messages and loads earlier ones as you scroll up, on every app.
- **Smooth scrolling**: phones read and lay out a chat off the main thread, so a busy session no longer stutters.
- **Android crash fixes**: the live feed and calls no longer crash, and crash reports are sent even before you pick a server."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_257: ChangelogEntry = ChangelogEntry {
    id: "2026-11-12-mcp-servers-one-list",
    date: "2026-11-12",
    title: "One list for every MCP server",
    summary: "Settings › MCP lists the built-in Exponential and Team apps servers with your team's own, each unfolds to its tools, and Clients moved to the bottom.",
    body: r##"- **One Servers list**: the built-in Exponential server (and Team apps, once an app exposes tools) sits in the same list as the servers your team added, with its URL and a Copy button for clients like Claude. The old Endpoint box is gone.
- **Tools on every row**: unfold any server to see its tools. Exponential's stay grouped (Work, Tracker, …) behind the filter, Team apps' by app, and a connected server lists its own.
- **Clients last**: the connected clients moved to the bottom of the page."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_256: ChangelogEntry = ChangelogEntry {
    id: "2026-11-12-one-conversation-store",
    date: "2026-11-12",
    title: "Every Claude login shares one set of conversations",
    summary: "All Claude logins on a device now read and write the same conversations, so switching accounts carries the whole chat along and removing a login keeps its history.",
    body: r##"- **One conversation store per device**: every Claude login on a device keeps its conversations, plans and rewind checkpoints in one place, so a session continues on another account with its full history and its plan.
- **Removing a login keeps its chats**: "Remove account" deletes the login and its credential from the device; the conversations it ran stay and resume on any other login.
- **Moved over on its own**: the desktop app or the CLI moves existing conversations over on its next start, skipping any login with a running session until it is idle. Nothing is deleted: a copy that differs between logins is kept aside and shown in the device's readiness list."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_255: ChangelogEntry = ChangelogEntry {
    id: "2026-11-12-quiet-scheduled-ticks",
    date: "2026-11-12",
    title: "Scheduled agents stay quiet when there is nothing to say",
    summary: "A team agent's scheduled check that finds nothing new now ends silently instead of posting a note that it had no visible output.",
    body: r##"- **Silent quiet ticks**: when a team agent's schedule fires and there is nothing to report, the turn ends without a message, so agent chats only show ticks that did something."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_254: ChangelogEntry = ChangelogEntry {
    id: "2026-11-12-agents-keep-mcp-servers",
    date: "2026-11-12",
    title: "Agents keep their MCP servers",
    summary: "An agent now remembers the MCP servers it works with, its chat can change them from the + menu, and API-key servers can ask for several headers.",
    body: r##"- **MCP servers on the agent page**: a new MCP servers row under Skills picks the team servers every run of the agent starts with: its chat, its triggers and the sessions it starts. Owners change it, members read it.
- **MCP servers in the agent chat**: the + menu of an agent's chat has MCP servers too; a change rides your next message and sticks to that conversation.
- **Several headers per key**: an API-key server can declare more than one header or variable (for example Cloudflare Access's client id and secret), and Set key asks for each one."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_253: ChangelogEntry = ChangelogEntry {
    id: "2026-11-11-accounts-and-slash-menu",
    date: "2026-11-11",
    title: "Accounts, the / menu and long first turns read right",
    summary: "Account usage and the / menu work in every chat again, the desktop app no longer pauses when an old session reopens, and long first turns show the right context size.",
    body: r##"- **Account usage loads**: the usage popover shows the session's account and numbers instead of staying on "Checking…", and says so when no login or usage is reported.
- **The / menu is back**: chats started without a coding agent list their slash commands again on every platform.
- **No pause on reopening**: the desktop app reads a reopened session off the main thread, so a busy sync no longer stalls the window.
- **1M context from the first turn**: Claude 5 sessions start out with a one-million-token context window instead of 200k."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_252: ChangelogEntry = ChangelogEntry {
    id: "2026-11-11-smooth-on-a-busy-team",
    date: "2026-11-11",
    title: "The desktop app stays smooth on a busy team",
    summary: "A team with many running sessions no longer stalls the desktop app, and the edited-files row stays in its column.",
    body: r##"- **No more stalls**: the desktop app reads synced data off the main thread and refreshes busy lists in small steps, so a team with many running sessions no longer freezes the window.
- **Faster session titles**: long session lists work out their titles in one pass.
- **The edited-files row stays put**: a chat's edited-files row keeps its counts in its own column on every platform, however long the file names.
- **Exponential Desktop 0.2.18**: carries the same shared text measuring."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_251: ChangelogEntry = ChangelogEntry {
    id: "2026-11-11-busy-sessions-stay-online",
    date: "2026-11-11",
    title: "Busy sessions no longer read offline by mistake",
    summary: "A session your device is still running no longer flips to \"device offline\" while the desktop app is busy with background work, and comes back as soon as the device is seen.",
    body: r##"- **Stays running**: the desktop app keeps telling the server it is online while it refreshes usage or scans worktrees, so a long turn is never shown as cut off.
- **A run that talks counts**: a session that just called Exponential itself is never marked offline, even when its device's check-in is late.
- **Back at once**: when the device is seen again, a session it still runs reads running again with no flag left behind."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_250: ChangelogEntry = ChangelogEntry {
    id: "2026-11-11-one-chat-composer",
    date: "2026-11-11",
    title: "One chat composer for the desktop app and Exponential Desktop",
    summary: "The desktop app and Exponential Desktop now share one chat composer and one transcript, so a chat looks and works the same on both.",
    body: r##"- **One composer, one look**: the desktop app's chat and Exponential Desktop's chat are now the same composer and the same transcript, so they look and behave alike.
- **The "+" menu**: attach files and pick an issue, prompt, team, model or account from the composer's "+" button.
- **Quick menus while you type**: "/" opens the CLI's commands and the team's prompts, "#" issues, "@" people and ":" emoji, right where you type.
- **Files in the card**: attached files and images sit inside the composer card, above the text.
- **Exponential Desktop 0.2.16**: the shared composer plus the chat fixes since 0.2.15 (the text field keeps the cursor while a menu is open, cleaner send button)."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_249: ChangelogEntry = ChangelogEntry {
    id: "2026-11-11-waiting-in-the-header",
    date: "2026-11-11",
    title: "Waiting plans and questions are back in the header",
    summary: "A chat's header shows every plan and question waiting on you again, from the chat and its sessions: tap one to open it.",
    body: r#"- **In the header**: every waiting plan and question of the chat and of its sessions sits in the chat's header again, on every platform; on a phone it is one button with the count.
- **One tap**: a plan opens the plan page, a question takes you to its card (in its session when a session asked it), ready to answer."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_248: ChangelogEntry = ChangelogEntry {
    id: "2026-11-10-chat-ends-at-composer",
    date: "2026-11-10",
    title: "The chat ends at the composer",
    summary: "No more shadow over the composer: the conversation scrolls up to the composer's top edge and stops there, and the newest message sits fully visible just above it.",
    body: r#"- **No shadow**: the dark fade over the bottom of a chat is gone, on every platform.
- **A clean edge**: the conversation ends at the top of the composer (or the cards above it), so nothing scrolls behind the composer."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_247: ChangelogEntry = ChangelogEntry {
    id: "2026-11-10-no-more-freezes",
    date: "2026-11-10",
    title: "No more freezes with many sessions",
    summary: "The desktop app no longer freezes for seconds when you have many sessions: the sidebar and a chat that streams elsewhere update only what changed.",
    body: r#"- **No more freezes**: with thousands of sessions the desktop app's sidebar and session list update only what changed, so another chat streaming or a new event no longer freezes the window.
- **Live replies in long chats**: an agent's streamed reply now just adds to the open chat, so even a very long chat keeps up while it writes.
- **Exponential Desktop 0.2.15**: the same fix, plus the chat and genUI changes since 0.2.14."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_246: ChangelogEntry = ChangelogEntry {
    id: "2026-11-10-quieter-agent-chats",
    date: "2026-11-10",
    title: "Quieter agent chats",
    summary: "Only your messages and the agent's real replies are bubbles: schedule ticks and PR or session updates are small centred markers, and a relayed message names its session above the bubble.",
    body: r#"- **Relayed messages**: a message from another session shows that session's name above the bubble; tap the name to open the session. The whole message shows, never folded.
- **Small markers**: schedule ticks, merged or opened pull requests, CI and session updates are a small centred line instead of a bubble. A schedule tick only shows when the agent answered it.
- **No empty replies**: an agent turn with nothing to say shows nothing."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_245: ChangelogEntry = ChangelogEntry {
    id: "2026-11-10-smoother-scrolling",
    date: "2026-11-10",
    title: "Smoother scrolling through chats and lists",
    summary: "Scrolling a long chat or list in the desktop app redraws only what moves, and Exponential Desktop 0.2.14 brings Fable 5.2 and the wider chat.",
    body: r#"- **Smoother scrolling**: a long chat's first cards and a scrolled list in the desktop app redraw only what moves into view.
- **Exponential Desktop 0.2.14**: Fable 5.2 and the wider chat with the one-line composer, like the desktop app."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_244: ChangelogEntry = ChangelogEntry {
    id: "2026-11-10-fable-5-2",
    date: "2026-11-10",
    title: "Fable is always Fable 5.2",
    summary: "Picking Fable, from a model picker or with /model fable, always runs Fable 5.2.",
    body: r#"- **Fable 5.2**: every Fable pick, /model fable and a saved Fable 5.1 setting run on Fable 5.2, never an older Fable. Opus stays the default."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_243: ChangelogEntry = ChangelogEntry {
    id: "2026-11-10-wide-chat",
    date: "2026-11-10",
    title: "A wider chat and a one-line composer",
    summary: "The chat uses the width of the window, the composer is one flat line that grows as you type, and the tabs sit on the header line.",
    body: r#"- **Wider chat**: the conversation spreads across the window like a messenger, with the agent's messages on the left and yours on the right.
- **One-line composer**: the reply box starts as one flat line with + on the left and the context ring and send on the right, and grows as you type.
- **One header line**: on a wide screen the Chat, Issues, Sessions and Results tabs sit on the same line as the title, the status and the menu."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_242: ChangelogEntry = ChangelogEntry {
    id: "2026-11-09-smooth-chats-reliable-updates",
    date: "2026-11-09",
    title: "Smooth long chats, updates without GitHub's limit",
    summary: "A long chat in the desktop app stays smooth while you type and scroll, and the desktop app and the CLI find updates through Exponential instead of GitHub's rate-limited API.",
    body: r#"- **Long chats stay smooth**: typing, scrolling and an idle long chat in the desktop app no longer redo their work every frame.
- **The chat transcript**: the desktop app's Chat tab draws its messages the same way as the rest of the app.
- **Updates always show up**: the desktop app and `exponential update` learn about new versions from Exponential itself and download straight from the release, so a busy network that has used up GitHub's request limit no longer hides an update.
- **Exponential Desktop 0.2.13**: a chat with no agent set up offers to set up Claude Code right there."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_241: ChangelogEntry = ChangelogEntry {
    id: "2026-11-09-one-session-screen",
    date: "2026-11-09",
    title: "One screen for every chat",
    summary: "Chats, agents, the Assistant and app editors share one screen: Chat, Issues, Sessions and Results tabs with counts, settings behind the gear.",
    body: r#"- **One screen everywhere**: a chat, a team agent, the Assistant and an app's editor now open the same screen, with the avatar, the title and one status line on top.
- **Tabs with counts**: Chat, Issues, Sessions and Results sit under the header with how many each holds; an app adds Preview, Data and Versions. The chip strip and the plan tab are gone: plans and questions stay in the chat.
- **Side by side**: on a wide screen any other tab opens next to the chat, so you keep talking while you look at an issue, a session or the results.
- **The gear**: an agent's, the Assistant's and an app's settings open from the gear in the header."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_240: ChangelogEntry = ChangelogEntry {
    id: "2026-11-09-faster-quieter-desktop",
    date: "2026-11-09",
    title: "A faster, quieter desktop app",
    summary: "The desktop app uses about a quarter of the CPU it did while idle, Home and the first issue open two to three times faster, and crashes and lag report themselves.",
    body: r#"- **Quieter when idle**: animations share one timer, repaint only what moves and stop in an unfocused window, so the desktop app uses about a quarter of the CPU it did while idle.
- **Faster to open**: Home's first frame and the first issue you open draw two to three times faster.
- **Diagnostics**: the desktop app and the `exponential` CLI report crashes and lag, so problems get fixed faster.
- **Local desktops**: an agent's answer keeps its paragraph breaks, and its turn ends when it is done.
- **Devices**: the + menu's device list follows your devices live."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_239: ChangelogEntry = ChangelogEntry {
    id: "2026-11-09-ede-chat-images",
    date: "2026-11-09",
    title: "Images in Exponential Desktop's chat",
    summary: "Exponential Desktop 0.2.12: attach images in the agent chat like in the desktop app, a Local desktop's messages carry their attachments, and crashes and hangs report themselves.",
    body: r#"- **Images in the chat**: Exponential Desktop's agent chat takes image attachments, like the desktop app's, and a Local desktop's messages carry their attachments to the agent.
- **Diagnostics**: Exponential Desktop and its background services report crashes, hangs and slow frames, so problems get fixed faster.
- **Under the hood**: a newer window compositor and UI toolkit."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_238: ChangelogEntry = ChangelogEntry {
    id: "2026-11-09-swipe-app-screens",
    date: "2026-11-09",
    title: "Swipe between an app's screens",
    summary: "On a phone, swipe sideways to move between an app's screens; the tab bar follows.",
    body: r#"- **Swipe between app screens**: on a phone, an app with screens in its bottom tab bar pages between them with a sideways swipe, like the inbox and chat tabs; the tab bar follows.
- **Sideways content stays yours**: a swipe that starts on a table, chart, carousel or slider scrolls that, not the screen."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_237: ChangelogEntry = ChangelogEntry {
    id: "2026-11-09-android-diagnostics",
    date: "2026-11-09",
    title: "Android diagnostics, opt-out in Settings",
    summary: "Android sends crash, ANR and performance diagnostics only through our own servers, with your user id only; turn it off with Send diagnostics.",
    body: r#"- **Crash and performance diagnostics**: the Android app reports crashes, ANRs and performance through our own servers only, never straight to a third party, with your user id and nothing else, deleted after 30 days.
- **Send diagnostics**: on by default, off in Settings → Account → Privacy, per device."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_236: ChangelogEntry = ChangelogEntry {
    id: "2026-11-09-desktop-diagnostics",
    date: "2026-11-09",
    title: "Send diagnostics, your choice",
    summary: "The desktop app and the CLI send crash and performance diagnostics through our own servers, with your user id only; turn it off in Settings → Account → Privacy.",
    body: r#"- **Diagnostics**: the desktop app and the `exponential` CLI send crash reports and performance traces, so we can find what makes the app slow. They only ever go through our own servers, carry your user id and nothing else, and are deleted after 30 days.
- **Send diagnostics**: switch it off in Settings → Account → Privacy; for the CLI, set `EXP_DIAGNOSTICS=0` or run `exponential diagnostics off`."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_235: ChangelogEntry = ChangelogEntry {
    id: "2026-11-09-send-diagnostics",
    date: "2026-11-09",
    title: "Crash and performance diagnostics on the web",
    summary: "The web app reports crashes and slow spots to our own servers, and Send diagnostics in Settings → Account turns it off in this browser.",
    body: r#"- **Diagnostics on the web**: the web app reports crashes, errors and performance timings, so we find and fix problems faster.
- **Only to our own servers**: reports go through Exponential to our self-hosted error tracker in Germany, carry your user id and never your name or email, and are deleted after 30 days.
- **Privacy policy**: it says what diagnostics collect, why, and for how long.
- **Send diagnostics**: Settings → Account → Privacy on the web turns it off in this browser."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_234: ChangelogEntry = ChangelogEntry {
    id: "2026-11-09-exponential-desktop-diagnostics",
    date: "2026-11-09",
    title: "Exponential Desktop diagnostics, through our servers",
    summary: "Exponential Desktop sends crash and performance diagnostics only through Exponential's own servers, with your user id only; turn it off with Send diagnostics in Settings → About.",
    body: r#"- **Diagnostics through our servers**: Exponential Desktop reports crashes, errors and slow frames only through your Exponential server, never straight to a third party. Reports carry your user id and nothing else about you (no email, name or IP address), and are deleted after 30 days.
- **Send diagnostics**: Settings → About has a switch to turn it off, or start with `EXP_DIAGNOSTICS=0`.
- **Settings stick again**: settings like the keyboard layout are no longer ignored after you pick a theme."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_233: ChangelogEntry = ChangelogEntry {
    id: "2026-11-09-ios-crash-reports",
    date: "2026-11-09",
    title: "Crash reports from iPhone",
    summary: "The iPhone app sends crash, hang and performance diagnostics only through our own servers; turn it off with Send diagnostics in Settings → Account → Privacy.",
    body: r#"- **Crash and hang reports**: the iPhone app reports crashes, freezes and slow screens so we can fix them, sent only through our own servers and deleted after 30 days.
- **Only your user id**: reports carry no email, name or IP, and passwords, tokens and cookies are removed before anything leaves your phone.
- **Send diagnostics**: on by default, turn it off in Settings → Account → Privacy."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_232: ChangelogEntry = ChangelogEntry {
    id: "2026-11-08-install-claude-code-in-the-app",
    date: "2026-11-08",
    title: "Install Claude Code from the app",
    summary: "When Claude Code is missing, Install in the desktop app runs Anthropic's own installer for you; then sign in as usual.",
    body: r#"- **Install Claude Code from the app**: on a device without Claude Code, Install in the device checklist runs Anthropic's official installer right there, instead of opening the docs. Sign in next, like always: Exponential never touches your login.
- **Update installs it too**: asking a device without Claude Code to update installs it the same way."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_231: ChangelogEntry = ChangelogEntry {
    id: "2026-11-08-search-by-creator",
    date: "2026-11-08",
    title: "Search by creator, boards in one list",
    summary: "Issue search finds who created an issue with by:<name>, Settings → Boards lists live, archived and trashed boards together, every session runs on Opus, and the desktop app's corner is the Assistant.",
    body: r#"- **Search by creator**: issue search matches who created an issue, like `by:dana`, on the web, desktop, iPhone and Android.
- **Settings → Boards**: live, archived and trashed boards are one list.
- **Opus everywhere**: every session runs on Opus, so the thread and subagent model settings are gone.
- **The Assistant in the corner**: the desktop app's corner opens the Assistant, + opens the composer, and the Computer button sits beside the Assistant and the gear.
- **Exponential Desktop chat**: the composer takes @ and # mentions and : emoji, like the desktop app.
- **Screen readers**: every desktop button, row, tab and card has a name and role."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_230: ChangelogEntry = ChangelogEntry {
    id: "2026-11-08-every-chat-a-group-chat",
    date: "2026-11-08",
    title: "Every chat reads like a group chat",
    summary: "Every message shows who sent it: a person's avatar and name, an agent's mark, a session's title; a message from another session opens it.",
    body: r#"- **Every chat reads like a group chat**: on every device, messages from anyone but you sit under the sender's avatar and name, and back-to-back messages from one sender share them; yours stay on the right.
- **Messages between sessions**: a report or message from another session is a bubble with that session's name and a ›; tap it to open that session. The separate "Started by", "Report from" and "Message from" lines are gone.
- **The agent's replies are bubbles** on the web and the desktop app too, like on the phones."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_229: ChangelogEntry = ChangelogEntry {
    id: "2026-11-08-app-editor-says-why",
    date: "2026-11-08",
    title: "The app editor says why nothing starts",
    summary: "The app editor's header shows its status and device, like queued · no device online, and its + menu picks the Device, Account and Model it builds on.",
    body: r#"- **App editor**: the header shows what the editor session is doing and on which device, for example `queued · no device online`, so a stuck start is never silent.
- **Pick where it builds**: the app editor's + menu has Device, Account and Model, like every chat, and the first message starts on what you picked."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_228: ChangelogEntry = ChangelogEntry {
    id: "2026-11-08-auto-merge-for-every-team",
    date: "2026-11-08",
    title: "Auto-merge for every team",
    summary: "When a pull request is ready, the merge train tests it with others and lands it on its own; Hold or Merge now from the … menu.",
    body: r#"- **Auto-merge for every team**: when a pull request is ready, the merge train tests it together with others and lands it on its own, then tells the agent that opened it.
- **Hold or Merge now**: the … menu of a pull request holds its auto-merge, and team owners can merge it now.
- **Settings → Merge**: pick Automatic or After approval; with After approval a ready pull request waits for Needs approval first.
- **Local desktops stay on Exponential Desktop**: outside Exponential Desktop the desktop app no longer offers Local desktops, and anyone left on one starts back on their signed-in account and teams, with no new sign-in."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_227: ChangelogEntry = ChangelogEntry {
    id: "2026-11-08-local-desktops-complete",
    date: "2026-11-08",
    title: "Local desktops are complete",
    summary: "A Local desktop's apps keep their own records, new issues and drafts work there, its chat lists the desktop's agents, and Settings open in the sidebar; Alt-Tab picks the tile you hover.",
    body: r#"- **Local desktops**: a Local desktop's apps keep their own records, the new-issue button opens the app's new issue there and its draft saves, and the chat lists the desktop's own agents.
- **Sidebar**: Settings open into the sidebar like in the desktop app, and the rail's team chats show unread and open in the chat panel; agents' icons draw in their colour.
- **Alt-Tab**: the tile you hover is the one Alt-Tab picks, like on Mint."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_226: ChangelogEntry = ChangelogEntry {
    id: "2026-11-08-desktop-follows-exponential-desktop",
    date: "2026-11-08",
    title: "The desktop app follows Exponential Desktop",
    summary: "On Exponential Desktop the app starts on the right account and desktop and follows you onto Local desktops; Alt-Tab, the icon rail, the shared chat and start-menu search arrive with eDE 0.2.9.",
    body: r#"- **Follows Exponential Desktop**: on Exponential Desktop the app starts on the account that owns the desktop's team, where the switcher is, and follows you onto Local desktops.
- **Exponential Desktop 0.2.9**: Alt-Tab with icons and thumbnails, the IDE's icon rail as the sidebar, the shared agent chat in its panel, the inbox in the bell, and start-menu search across every team and Local desktop."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_225: ChangelogEntry = ChangelogEntry {
    id: "2026-11-08-desktop-on-exponential-desktop",
    date: "2026-11-08",
    title: "The desktop app on Exponential Desktop",
    summary: "On Exponential Desktop the app runs once as your device and fills the screen, windows get one title bar, switching teams lands, and an idle desktop stops redrawing; password fields are masked.",
    body: r#"- **Password fields are masked**: password fields in apps and on the Exponential Desktop lock screen show dots instead of the typed text.
- **One app per desktop**: on Exponential Desktop the desktop app runs once per session, stays resident as your device and fills the screen.
- **Windows**: every window has one title bar with the usual window controls, and dragging a window out of a tile works better.
- **Switching teams**: picking a team in the switcher lands on it, and the connection state is shown clearly.
- **Screens and taskbar**: the taskbar, sidebar and desktop follow a screen's new size, taskbar previews keep their pictures in their box, and a failed frame redraws the whole screen.
- **Less work when idle**: an idle desktop stops redrawing, so it uses less power."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_224: ChangelogEntry = ChangelogEntry {
    id: "2026-11-07-app-forms-save-on-phones",
    date: "2026-11-07",
    title: "App forms save again on phones",
    summary: "Saving a record in an app works again on iPhone and Android.",
    body: r#"- **App forms on phones**: on iPhone and Android, saving a record in an app form was silently refused; it saves again, and no half-sent change stays stuck in the outbox."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_223: ChangelogEntry = ChangelogEntry {
    id: "2026-11-07-canvas-and-a2ui",
    date: "2026-11-07",
    title: "Drawing in apps, and the next app format",
    summary: "Apps can draw on a canvas, show half-checked boxes and richer progress, and every app now reads the next version of the app format ahead of the switch.",
    body: r#"- **Canvas**: apps can draw shapes, text and paths on a canvas and react to taps and drags, the same on the web, desktop, iPhone and Android.
- **Controls**: a checkbox can be half-checked, a progress bar can show its value as text with a detail line, and a stepper can collapse its finished steps.
- **Checks and accessibility**: an app's checks can warn instead of only failing, and screen readers hear live updates and skip hidden parts.
- **The next app format**: every app now reads A2UI 1.0 and still reads today's format, so apps keep working when the switch comes."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_222: ChangelogEntry = ChangelogEntry {
    id: "2026-11-07-assistant-in-every-team",
    date: "2026-11-07",
    title: "Your Assistant in every team, and team Coordinators",
    summary: "Your Assistant works across all your teams, each team's owners can name a Coordinator agent that the team's work goes to, and plans on desktop no longer overlap.",
    body: r#"- **One Assistant across teams**: your Assistant is found in every team you are in, and the composer's + menu lets you pick which teams it works with.
- **Coordinator**: in Team settings › Agents, owners pick one team agent as the team's Coordinator; members' Assistants hand that team's work to it.
- **Chats report back**: a chat an agent started reports to that agent again after it is revived.
- **Plans on desktop**: each plan block is as tall as its content, so blocks no longer overlap.
- **Picks marked**: Teams, MCP servers and Skills picks show a check on iPhone and Android, like on the web and desktop."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_221: ChangelogEntry = ChangelogEntry {
    id: "2026-11-06-trees-popovers-and-folding-rows",
    date: "2026-11-06",
    title: "Trees, popovers and folding rows in apps",
    summary: "Apps can show trees, rows that fold open, popovers and menus anchored to any element, and a compact sidebar rail; a value an action sets now reaches a field you are typing in.",
    body: r#"- **Trees**: apps can show a tree that expands and collapses, loads children on demand and works with the keyboard.
- **Folding rows**: a row with children folds open under its head.
- **Popovers and menus**: an app's popover or menu opens anchored to the element you pressed, flips to stay on screen and closes with Escape.
- **Sidebar rail**: an app's sidebar can collapse to a rail of icons with badges and tooltips.
- **Typing**: when an app's action sets a value, it reaches the field you are typing in instead of being overwritten.
- **Fixes**: an app screen without a shell scrolls, and a refused action's toast reads as plain words."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_220: ChangelogEntry = ChangelogEntry {
    id: "2026-11-06-one-markdown-everywhere",
    date: "2026-11-06",
    title: "One Markdown on every app",
    summary: "Issues, comments and chats render Markdown the same way on the web, desktop, iPhone and Android, apps get an inline calendar and a richer slider, and screenshots match the new look.",
    body: r#"- **Markdown**: issue descriptions, comments and chat messages now render through one Markdown renderer on the web, desktop, iPhone and Android, so headings, lists, code, tables and images look the same everywhere.
- **Apps**: date pickers can show an inline calendar with marked days and today, and a slider can show an icon, an end label and its value.
- **Apps need the latest version**: apps now use a new package format; on an older version an app asks you to update before it opens.
- **Store pictures**: the screenshots on every store and the site show today's look."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_219: ChangelogEntry = ChangelogEntry {
    id: "2026-11-06-exponential-desktop-packages",
    date: "2026-11-06",
    title: "Exponential Desktop: install and update it from our package repositories",
    summary: "The Linux desktop environment is now Exponential Desktop, with signed repositories for Ubuntu, Mint, Debian, Fedora and Arch.",
    body: r#"- **Install with one line**: `curl -fsSL https://exponential.at/desktop/setup.sh | sudo sh` adds the repository and installs it; updates arrive with your system's own updates.
- **Seven systems tested**: Ubuntu 24.04 and 26.04, Linux Mint 22, Debian 13, Fedora 44 and 45, and Arch install it on every release.
- **System check in Settings**: About lists what the machine needs (GPU, displays, Xwayland, NVIDIA) with the fix for anything missing.
- **New name**: Exponential Desktop replaces eDE; an installed `ede` package upgrades in place and keeps your documents and history."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_218: ChangelogEntry = ChangelogEntry {
    id: "2026-11-06-merge-status-ipad-and-siri",
    date: "2026-11-06",
    title: "Merge status, a real iPad layout, Siri and Spotlight",
    summary: "Pull requests show where they stand with Merge now and Hold, the iPad gets sidebar, list and detail, and iPhone gets Live Activities, Spotlight and Siri.",
    body: r#"- **Merge status**: every pull request shows a status pill (checks running, failing, conflict, needs approval, ready) with Merge now, Hold and Resume, a stuck pull request shows up in Needs you, and Settings has a Merge row for the team's merge mode.
- **iPad**: the iPad gets the desktop's shape, with a sidebar, a list and the detail side by side.
- **iPhone**: running sessions show as a Live Activity on the Lock Screen and in the Dynamic Island, issues and chats appear in Spotlight, and Siri and Shortcuts can create an issue or start a chat.
- **Android**: Google Assistant can create an issue or a message, and issues and chats show up in the phone's search.
- **Markdown**: code blocks are highlighted, and long answers render smoothly while they stream in.
- **Desktop**: right-click a message in any chat to copy it.
- **Same look**: dialogs keep their bottom edge, and the last differences between the apps are gone."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_217: ChangelogEntry = ChangelogEntry {
    id: "2026-11-06-lock-screen-and-notification-answers",
    date: "2026-11-06",
    title: "Lock screen sessions and answers from notifications",
    summary: "On Android, running sessions show on the lock screen and you can answer a plan or question straight from its notification; Mark all read works on desktop again.",
    body: r#"- **Lock screen (Android)**: a session that is running shows on the lock screen as a live update.
- **Answer from the notification (Android)**: approve a plan or ask for changes, pick a question's option, or reply to a mention without opening the app.
- **App icon shortcuts (Android)**: long-press the app icon for New issue, New chat, Search and your newest chat.
- **Mark all read**: works on desktop again, and if it fails on any app you get a message with Retry instead of nothing.
- **App forms**: a number field that starts with a value selects it when you tap in, so the first Save works; date-times in record tables read as dates.
- **Markdown in apps**: app text renders the same on the web, desktop, iPhone and Android."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_216: ChangelogEntry = ChangelogEntry {
    id: "2026-11-06-issues-reach-done",
    date: "2026-11-06",
    title: "Issues reach Done reliably",
    summary: "An issue moves when its pull request merges, even if a webhook was missed, and unlinking a PR keeps a reference to it.",
    body: r#"- **Issues reach Done reliably**: when a linked pull request merges, its issues move to Done even if GitHub's webhook never arrived; quiet open PRs are re-checked in the background.
- **Links**: unlinking a pull request from an issue keeps a reference to it, and a parent issue rolls up its sub-issues' pull requests."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_215: ChangelogEntry = ChangelogEntry {
    id: "2026-11-06-plans-and-offline-devices",
    date: "2026-11-06",
    title: "Plans settle, offline devices say so",
    summary: "An approved plan gets a check and decided plans leave the tab list, Needs you shows every waiting card, and a session on an offline device says so with a way to move it.",
    body: r#"- **Plans**: an approved plan's tab gets a check, and a plan you decided leaves the chat's tab list instead of staying open. On wide screens the plan page keeps its questions beside it.
- **Needs you**: one flat list with every waiting plan and question, including several from the same chat.
- **Offline devices**: a session whose device went offline reads Device offline instead of an empty Needs you, says the device is offline with a Move button to run it elsewhere, and reconnects as soon as the device is back.
- **Desktop and Linux**: the icon set gains power and the eDE desktop icons."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_214: ChangelogEntry = ChangelogEntry {
    id: "2026-11-05-apps-automations-and-rollback",
    date: "2026-11-05",
    title: "Dropped runs, rollback warnings, via on issues",
    summary: "Automations rows show the runs the rate limit dropped, publishing an older app version warns that migrated data stays, and issues an app created read via that app.",
    body: r#"- **Automations**: an app's record automations that fire more than 30 times a minute are dropped, not retried, and the Automations row shows how many were dropped.
- **Rollback warning**: publishing an older version of an app, past a version that migrated its records, asks first: the records stay in the newer shape.
- **Via the app**: board and My issues rows end with "via" the app that created the issue, on every app."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_213: ChangelogEntry = ChangelogEntry {
    id: "2026-11-05-same-look-and-fixes",
    date: "2026-11-05",
    title: "One look on every app, and fixes",
    summary: "Issues, settings, chats and shared pieces look the same on every app; long chats open without freezing desktop, and date-times in app records stay put.",
    body: r#"- **Same look everywhere**: issues, settings, sessions, chats, calls and apps now look the same on the web, desktop, iPhone and Android: one primary button, one yellow, inline chips on one line and the same transcript rows.
- **Long chats**: opening a long agent chat no longer freezes the desktop app, also when it reopens that chat on launch.
- **Dates in apps**: saving a date-time record on a phone no longer shifts it by your time zone, and desktop reads app date-times in your zone instead of UTC.
- **Drawers**: a top or bottom drawer in an app spans the whole window on desktop, iPhone and Android, and a top drawer on Android opens from the top.
- **Offline devices**: when a session's device goes offline mid-run and stays offline, the session reaches Needs you after 30 minutes with a notice saying so, instead of waiting silently.
- **Android**: signing out no longer crashes the app.
- **Guest pages**: a public page that shows an app's own screen opens instead of reading as a dead link, and a file uploaded to a session is a link instead of an empty tile."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_212: ChangelogEntry = ChangelogEntry {
    id: "2026-11-05-apps-polish",
    date: "2026-11-05",
    title: "Apps polish",
    summary: "Records get date-time pickers and an Author field for owners, owners set public link expiry, app writes say which app made them, and app actions behave the same on every device.",
    body: r#"- **Records**: a date-time field is a date and a time picker in the team's time zone, a team owner can pick a record's author, and a save the server refuses says why under the form instead of closing it. On a phone, a table row has its own Delete.
- **Owners only**: the time tracker's Team settings card shows only to team owners, and apps can read whether you are an owner.
- **Public links**: an owner sets when a public link expires from Settings, and a public view link can show an app's own screen.
- **Via the app**: changes made through an app's screens read "via" that app in the history, on every device.
- **Every device**: an app's actions that set values or open links run on every app, and on desktop a button press saves the field you were still typing in first.
- **Quota**: restoring a deleted record counts against the team's record limit, like creating one.
- **Known limit**: CLI daemons still on 0.14.79 cannot Continue a run, so a restarted run reaches Needs you 5 minutes later and its parent session is not woken. Update the CLI to fix it."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_211: ChangelogEntry = ChangelogEntry {
    id: "2026-11-05-exponential-sdk",
    date: "2026-11-05",
    title: "The open libraries are now the Exponential SDK",
    summary: "genUI, Motion, Voice, P2P, Computer Use, MCP Proxy, Agents, Core and Apps are its modules; docs moved to /docs/sdk/.",
    body: r#"- **New names**: genUI, Motion, Voice, P2P, Computer Use, MCP Proxy, Agents, Core and Apps replace the old library names everywhere you read them; package names and release tags stay.
- **Docs**: product pages live under /sdk/ and docs under /docs/sdk/, and every old link still lands on the right page.
- **Built-in skills**: exponential-ui is now exponential-genui, and picks and agents that used it follow.
- **Same look everywhere**: one chat header on every app, one warning colour, and a file in an encrypted chat shows as a file line instead of a broken image.
- **Needs you**: a pull request stacked on a draft waits until the draft is ready.
- **App forms**: a date and time field has real pickers, a team owner can pick a record's author, a refused save shows under the form, and a record can be deleted on a phone."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_210: ChangelogEntry = ChangelogEntry {
    id: "2026-11-05-chats-grouped-stories-gone",
    date: "2026-11-05",
    title: "Chats are grouped and stories are gone",
    summary: "Needs you lists every plan and question, Results keeps what agents show you, Inbox opens from an icon.",
    body: r#"- **Chats**: the list groups into Needs you, Working, Unread and Chats, with no circles or filter chips above it.
- **Needs you**: every plan and question waiting on you and every PR ready to merge, in one list across the team.
- **Results**: a chat's last tab keeps everything its agents showed you, and a picture opens full size.
- **Plans**: a decision on the Plan tab returns you to the conversation, where the agent carries on.
- **Inbox**: opens from an icon next to Search on wide screens, and My issues is a pill on the board.
- **App connections**: a team owner picks which of the team's MCP servers fills each connection an app needs, now on iPhone and Android too.
- **Fixes**: a finished session can always be ended, even in an encrypted chat, and the Windows app starts again by itself after an update."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_209: ChangelogEntry = ChangelogEntry {
    id: "2026-11-05-plans-stay-open",
    date: "2026-11-05",
    title: "Plans stay open",
    summary: "A session's plan opens as its tab again and stays open with its strip, long answers wrap in cards, and desktop downloads always find a build.",
    body: r#"- **Plans**: opening a session's plan in an agent chat keeps it open, with its tab strip, on every app.
- **Cards**: long answers wrap inside their card on desktop instead of running off the edge.
- **Downloads**: the desktop download links fall back to the newest release that has your platform's build.
- **Starting sessions**: a start whose base branch is not on GitHub says what to do, and the desktop app recovers starts it had not finished.
- **Reconnecting**: the desktop app reconnects to the relay sooner after a dropped connection."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_208: ChangelogEntry = ChangelogEntry {
    id: "2026-11-04-apps-read-better-on-phones",
    date: "2026-11-04",
    title: "Apps read better on phones",
    summary: "Timelines and wide tables in apps read well on narrow phones, an app that fails to load keeps its shell, and #issue references in app text link up.",
    body: r#"- **Narrow phones**: an app's timeline and three-column tables stay readable on a narrow phone, scrolling sideways instead of squeezing.
- **Apps that fail to load**: when a stored app no longer validates, it keeps its shell and says what is wrong instead of a blank page.
- **Dialogs and drawers**: on iPhone and desktop, an app's dialogs and drawers open above the whole window.
- **Links**: #issue references in an app's text link to the issue, and an app's own links work on desktop and iPhone.
- **Attention and usage**: the attention ring and the 5-hour and weekly usage windows look the same on every app."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_207: ChangelogEntry = ChangelogEntry {
    id: "2026-11-04-app-fixes",
    date: "2026-11-04",
    title: "App fixes",
    summary: "Closing an app's form or drawer keeps it closed, tapping a row in a record table opens the record, and side drawers fit their content.",
    body: r#"- **Forms and drawers**: closing an app's form, dialog or drawer keeps it closed instead of opening it again.
- **Record rows**: tapping a row in an app's record table opens that record on every app.
- **Drawers**: a side drawer is as wide as its content, not the whole screen.
- **Text**: counts read correctly ("1 record", "3 records"), and long captions wrap instead of being cut off."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_206: ChangelogEntry = ChangelogEntry {
    id: "2026-11-04-links-open-in-the-app",
    date: "2026-11-04",
    title: "Links open in the app",
    summary: "Links in chats, cards and apps now open the right screen in Exponential instead of the browser, apps can open each other's screens, and owners can share an app through a public link.",
    body: r#"- **In-app links**: a link to an issue, a session, a settings page or a plan in a chat, a card or an app opens that screen in the app, on every platform.
- **Apps open apps**: an app can expose screens, and other apps link straight to them.
- **Public links**: owners can share an app through a link people outside the team can open and fill in.
- **Update your apps**: apps are now format 4; an app you haven't updated shows an update prompt until it is."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_205: ChangelogEntry = ChangelogEntry {
    id: "2026-11-04-share-into-chats",
    date: "2026-11-04",
    title: "Share into a chat or to an agent",
    summary: "Sharing into Exponential now asks where it goes, and the + menu takes photos directly.",
    body: r#"- **Share to**: a share opens New issue, New chat or any agent, and nothing is sent until you tap Send
- **Share sheet**: agents and recent chats appear in the system share sheet on iOS and Android
- **Files**: the Android and iOS apps now accept shared files as well as images and text
- **Selected text**: on Android, select text in any app and share it to Exponential
- **Camera**: the + menu on phones offers Camera, Photos and File, and Photos and File let you pick several at once
- **Web app**: an installed Exponential web app can receive shares too"#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_204: ChangelogEntry = ChangelogEntry {
    id: "2026-11-04-app-public-links",
    date: "2026-11-04",
    title: "Public links for apps",
    summary: "An app can offer a public form or a read-only list through a private link, on web first.",
    body: r#"- **Form links**: a guest fills one form and creates one record, shown as Guest in the app.
- **View links**: a guest reads a snapshot of the fields the app names, nothing else.
- **Owner control**: an owner turns a link on in the app's Settings, copies it, or replaces it with a new one."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_203: ChangelogEntry = ChangelogEntry {
    id: "2026-11-04-app-record-macros",
    date: "2026-11-04",
    title: "Record forms and tables in apps",
    summary: "An app can show a kind's records as a sortable table and its add/edit form from one building block each.",
    body: r#"- **Record table**: the records of one kind with a count, Add, sortable typed columns and Edit and Delete per row; phones show the same records as a list.
- **Record form**: one field per field of the kind, checked as you type; saving adds or updates the record.
- **CRM template**: the Contacts screen uses the record table."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_202: ChangelogEntry = ChangelogEntry {
    id: "2026-11-04-plan-is-a-tab",
    date: "2026-11-04",
    title: "The plan is a tab",
    summary: "A session's plan opens as its own tab under the strip, the conversation keeps one row for it, and questions float above the composer.",
    body: r#"- **Plan tab**: the plan opens in its own tab, full width under the session strip, on the same background as the conversation; the tabs stay where they are.
- **One row**: the conversation shows the plan as a single row that opens the tab, instead of the whole plan inline.
- **Questions**: a plan's open questions float above the composer until you answer them."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_200:ChangelogEntry = ChangelogEntry {
    id: "2026-11-04-team-images-device-cards",
    date: "2026-11-04",
    title: "Team images and device cards",
    summary: "Teams can have their own image, phones get the team switcher, and device cards expand to show an account's plan and limits.",
    body: r#"- **Team image**: owners can give a team its own image; it shows as the team mark everywhere, with the switcher caret beside it, and phones get the team switcher too.
- **Device cards**: tap an account on a device card to expand it and see its email, plan and limits; the card remembers it. On phones the actions open as a bottom sheet.
- **Sending into a locked chat**: a message sent into an idle end-to-end encrypted chat without a key now sets the key up instead of failing."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_201: ChangelogEntry = ChangelogEntry {
    id: "2026-11-04-agent-chats-reach-agents",
    date: "2026-11-04",
    title: "Start coding to an agent now reaches it",
    summary: "Start coding to an agent now reaches it; agent chats stay a plain conversation.",
    body: r#"- **Agents get the issue**: Start coding (and any send) to an agent now always reaches it, with the issue as a message.
- **Plain agent chats**: an agent's chat is just the conversation; it no longer collects linked issues."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_199: ChangelogEntry = ChangelogEntry {
    id: "2026-11-04-agent-keys-off-argv",
    date: "2026-11-04",
    title: "Agent keys stay off the command line on Linux",
    summary: "Security fix for Linux: on systemd 258 or newer the agent's API key could appear in process listings; update to 0.14.119.",
    body: r#"- **Security fix**: Linux on systemd 258 or newer (e.g. Ubuntu 26.04): the agent's API key could appear in process listings. Fixed in 0.14.119. If that machine is shared or logs command lines, rotate your personal key and team MCP credentials.
- **Forwarded images**: the agent's run playbook tells it to forward pasted images when it hands work on."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_198: ChangelogEntry = ChangelogEntry {
    id: "2026-11-04-pasted-images",
    date: "2026-11-04",
    title: "Pasted images reach the agent and show in chats",
    summary: "Images you paste travel with the message when an agent hands work on, and chat messages with text and images show their thumbnails.",
    body: r#"- **Handed-on images**: when an agent delegates a task, the images you pasted go with it by reference, instead of being lost or re-uploaded.
- **Thumbnails**: a chat message with text and images shows the images as thumbnails under the text, on every app."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_197: ChangelogEntry = ChangelogEntry {
    id: "2026-11-03-apps-run-full-screen",
    date: "2026-11-03",
    title: "Apps open full screen",
    summary: "Clicking an app in the sidebar runs it full screen, as your team uses it; the gear opens the editor.",
    body: r#"- **Run**: an app's row in the sidebar (on phones, the Apps tab) opens the published app full screen, with its screens.
- **Edit**: the editor opens from the row's gear, from Settings, or on phones from the app's ⋯ menu (Edit app).
- **New app**: the Apps + opens a menu with New app and Import….
- **Links**: links to an app's screen open the running app.
- **No Apps page**: the separate Apps list page and Settings › Apps are gone; the sidebar lists your apps."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_196: ChangelogEntry = ChangelogEntry {
    id: "2026-11-03-web-settings-sidebar",
    date: "2026-11-03",
    title: "Web Settings match the desktop app",
    summary: "On the web, Settings no longer folds the sidebar into icons: the settings list takes its place, like in the desktop app.",
    body: r#"- **Settings list**: the settings list replaces the sidebar while Settings is open, and the back arrow returns to where you were.
- **No tabs in Settings**: the tab strip stays empty while Settings is open, like in the desktop app."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_195: ChangelogEntry = ChangelogEntry {
    id: "2026-11-03-compact-trigger-switches",
    date: "2026-11-03",
    title: "Smaller trigger switches",
    summary: "An agent's trigger rows carry the compact switch, the same size on web, desktop, iOS and Android.",
    body: r#"- **Trigger rows**: the on/off switch beside each trigger in an agent's settings is the compact switch on every platform, so it no longer outweighs the row on phones."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_194: ChangelogEntry = ChangelogEntry {
    id: "2026-11-03-phone-call-pill",
    date: "2026-11-03",
    title: "Keep a call going while you use the app",
    summary: "On your phone, minimize a call with your agent into a small floating pill and keep working; tap it to go back to the call.",
    body: r#"- **Minimize**: the chevron at the call screen's top left, a swipe down (iPhone) or Back (Android) turns the call into a floating pill over every screen; the call goes on.
- **The pill**: the agent, the call's timer, the voice wave, Mute and End call, the same pill the desktop app shows while its windows are in the background.
- **Move it**: drag the pill anywhere; it stays where you put it. Tap it to open the call screen again."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_193: ChangelogEntry = ChangelogEntry {
    id: "2026-11-03-sealed-open-at-launch",
    date: "2026-11-03",
    title: "Encrypted chats open at launch",
    summary: "End-to-end encrypted messages open the moment the app starts, offline too, instead of waiting for the key.",
    body: r#"- **Encrypted chats**: the keys this device already holds open its end-to-end encrypted messages on the first screen after a launch, before it reconnects; a key that arrives later opens the waiting messages right away."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_192: ChangelogEntry = ChangelogEntry {
    id: "2026-11-03-inbox-keeps-sidebar",
    date: "2026-11-03",
    title: "The Inbox keeps the sidebar",
    summary: "On the web, opening the Inbox no longer folds the sidebar into icons: the notifications sit beside it, like in the desktop app.",
    body: r#"- **Full sidebar**: the Inbox keeps the whole sidebar; its list is a column inside the page, with the selected notification to its right.
- **Resizable**: drag the list's right edge to make it wider or narrower."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_191: ChangelogEntry = ChangelogEntry {
    id: "2026-11-03-e2e-encrypted-wording",
    date: "2026-11-03",
    title: "End-to-end encrypted, in plain words",
    summary: "Chats, errors and the website now say end-to-end encrypted where they used to say sealed.",
    body: r#"- **Wording**: what used to read "sealed" now reads "end-to-end encrypted", in the apps, their messages and on exponential.at."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_190: ChangelogEntry = ChangelogEntry {
    id: "2026-11-03-device-mcp-servers",
    date: "2026-11-03",
    title: "MCP servers on your own machine",
    summary: "A team MCP server can run on an owner's desktop app or CLI daemon, so apps can use command servers and servers only your network reaches.",
    body: r#"- **Runs on**: when adding or editing a server, a team owner picks one of their own machines to run it on; the server's row reads "Runs on <device>".
- **Apps**: that owner's app tools, upstream reads and the automations they sponsor run there; nobody else's calls use the machine.
- **Offline**: while the machine is offline, apps keep their default values and show "<server> runs on <device>, offline".
- **LAN addresses**: plain http:// is accepted for local addresses (192.168.x.x, .local, .lan)."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_189: ChangelogEntry = ChangelogEntry {
    id: "2026-11-03-app-screens",
    date: "2026-11-03",
    title: "Apps with several screens",
    summary: "An app can have several screens: the preview shows them in a sidebar, or a tab bar on phones, and a link can open any screen.",
    body: r#"- **Screens**: an app can list up to five screens; the editor's preview shows them as a sidebar on wide frames and as the bottom tab bar on phones and in the Phone frame.
- **Links to a screen**: a link like /t/team/apps/crm/deals?stage=won opens the app's editor on that screen, on the web and in the apps.
- **Navigation from the app**: buttons and actions in an app can open another of its screens, with parameters."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_188: ChangelogEntry = ChangelogEntry {
    id: "2026-11-03-spreadsheet-import",
    date: "2026-11-03",
    title: "Import spreadsheets into apps",
    summary: "Bring a CSV into an app's records from the Data tab, or hand a CSV or Excel file to the app's editor agent.",
    body: r#"- **Import in the Data tab**: Import… takes a pasted or chosen CSV, matches its columns to the kind's fields, shows each row's problems before anything is written, and imports the ready rows at once, with Undo for 10 seconds.
- **Authors**: team owners can map a column to the member each row belongs to, by email or name.
- **Agents**: attach a CSV or Excel file in an app's editor chat; the agent maps it, shows a dry run and imports it after you confirm."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_187: ChangelogEntry = ChangelogEntry {
    id: "2026-11-03-steadier-live-sessions",
    date: "2026-11-03",
    title: "Steadier live sessions, apps that work offline",
    summary: "Live sessions on Android reconnect only what you are looking at, app edits made offline are sent when you are back, and apps can run automations and step records through states.",
    body: r#"- **Live sessions on Android**: coming back to the app reconnects only the screens you can see, a chat keeps one live stream for its queue, and a refused connection no longer retries in a loop.
- **Offline app edits**: records you add or change in an app without a connection are kept and sent once you are back online, exactly once.
- **Automations**: an app can run actions on a schedule or when a record changes; its Settings tab lists them.
- **States**: an app can move a record through states (open, in review, done) with rules for who may make each step.
- **Record migrations**: publishing a new app version can rename, fill or convert the fields of existing records."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_186: ChangelogEntry = ChangelogEntry {
    id: "2026-11-03-record-history",
    date: "2026-11-03",
    title: "Undo and history for app records",
    summary: "Changes to an app's records can be undone for 10 seconds, and every record keeps a history you can restore from.",
    body: r#"- **Undo**: adding, saving or deleting a record in an app's Data tab, and an app action that writes records, shows Undo for 10 seconds.
- **History**: editing a record shows its history, who changed what and when, and Restore puts back any earlier state.
- **Agents**: exponential_apps gained records_history and records_restore."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_185: ChangelogEntry = ChangelogEntry {
    id: "2026-11-03-computed-fields",
    date: "2026-11-03",
    title: "Computed fields in apps",
    summary: "An app can compute a field from a record's other fields, and filter, sort and group on it like any other field.",
    body: r#"- **Computed fields**: an app's record kind can define fields computed from the record (a total, a due-in-days count); they update as the record changes and work in filters, sorting and grouping.
- **Team time zone on desktop**: the desktop app knows every time zone a team can pick, older names included."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_184: ChangelogEntry = ChangelogEntry {
    id: "2026-11-03-publish-apps",
    date: "2026-11-03",
    title: "Publish apps when they are ready",
    summary: "App edits are drafts until someone presses Publish, a team can set its own time zone for apps, and read-only members see an app's inputs disabled.",
    body: r#"- **Draft and publish**: every edit to an app, by you or its editor agent, is a draft; the team keeps using the published version until someone presses Publish. Publishing an older version rolls back.
- **Team time zone**: owners pick the team's time zone in Settings › General; apps read today and dates in it, so everyone sees the same month.
- **Read-only access**: a member with read access sees an app's own inputs and save buttons disabled instead of a refusal after pressing.
- **Safer installs**: an app that names a missing component or reads a value that can be empty is refused when it is saved, with the path to fix."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_183: ChangelogEntry = ChangelogEntry {
    id: "2026-11-03-built-in-skills",
    date: "2026-11-03",
    title: "Built-in skills for apps, UI and Motion",
    summary: "Every team now has three read-only built-in skills that teach agents eApps, Exponential UI and Motion, and every app editor session runs with them.",
    body: r#"- **Built-in skills**: exponential-apps, exponential-ui and exponential-motion are in every team's Settings › Skills, marked Built-in and read-only.
- **App editor**: every app editor session runs with them, so the agent knows the package format, records, queries, actions and tests.
- **Everywhere else**: pick them from the + menu, set them as an agent's skills, or read them with exponential_skills get."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_182: ChangelogEntry = ChangelogEntry {
    id: "2026-11-03-sessions-start-fast",
    date: "2026-11-03",
    title: "Sessions start fast again",
    summary: "Fresh sessions start in seconds, a login stuck behind a wall no longer holds a launch, and encrypted messages open as soon as the key holder starts.",
    body: r#"- **Fast starts**: a fresh session starts in seconds again instead of waiting on a 3-minute git stall.
- **Stuck logins**: a login that needs you to act no longer holds up a launch, and a start that dies or hangs says so.
- **Encrypted messages**: end-to-end encrypted messages open as soon as the device holding the key starts."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_181: ChangelogEntry = ChangelogEntry {
    id: "2026-11-03-app-buttons-work-on-desktop",
    date: "2026-11-03",
    title: "App buttons work on desktop",
    summary: "Pressing an app's action button no longer closes the desktop app, and apps get record rules per kind and a Data tab.",
    body: r#"- **Desktop**: pressing a button that runs an app's action no longer crashes the desktop app.
- **Missing fields**: an app reads a record's missing field as empty instead of failing the whole view.
- **Record rules**: an app can say per kind who may add, change or delete its records; the Data tab follows them on every app.
- **Run as**: owners can preview an app in the editor as another member."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_180: ChangelogEntry = ChangelogEntry {
    id: "2026-11-03-reliability-fixes",
    date: "2026-11-03",
    title: "Reliability fixes",
    summary: "The Linux app starts without PipeWire, Update tells you when there is nothing to install, and moving a session leaves its pull request alone.",
    body: r#"- **Linux**: the AppImage starts on a system without PipeWire; screen sharing and audio stay unavailable there.
- **Update**: on a machine running the CLI, Update says why when it finds nothing to install (already newest, no build for that machine, a failed check).
- **Moving a session**: moving a session to another device no longer pushes commits to its open pull request; the work follows it as before.
- **Merging**: Merge no longer reports a pull request as queued forever when GitHub's merge got stuck.
- **CI**: sessions hear when their pull request's checks finish, even when no one is looking at the pull request."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_179: ChangelogEntry = ChangelogEntry {
    id: "2026-11-03-team-skills",
    date: "2026-11-03",
    title: "Team skills",
    summary: "Owners keep a library of skills in Settings › Skills; pick them for a run in the + menu, or give an agent its own.",
    body: r#"- **Settings › Skills**: write a skill once (a name, when to use it and its instructions) and the whole team can run with it; owners edit, everyone reads.
- **+ menu › Skills**: pick the skills a new session runs with; the ones set to Pre-select in new sessions start picked.
- **Agents**: an agent's page has a Skills row, so every run of that agent starts with them."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_178: ChangelogEntry = ChangelogEntry {
    id: "2026-11-03-exponential-tools-in-groups",
    date: "2026-11-03",
    title: "Exponential tools in groups",
    summary: "Settings › MCP lists Exponential's own tools in groups, and agents get one tool per kind of thing: labels, statuses, prompts, agents, MCP servers and repositories.",
    body: r#"- **Grouped tools**: Settings › MCP shows Exponential's tools in bands: Work, Tracker, Team, Agents, Sessions, Apps and Activity. The filter searches every band.
- **One tool per kind**: agents now use separate tools for labels, statuses, prompts, agents, MCP servers and repositories, so each one is easier to find. An agent can also read one agent's setup.
- **Old sessions**: transcripts from before the change still show these calls with their names."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_177: ChangelogEntry = ChangelogEntry {
    id: "2026-11-03-voice-works-on-windows",
    date: "2026-11-03",
    title: "Voice works on Windows",
    summary: "Voice loads on every Windows machine again, Stop silences a spoken reply at once, and calls tell your voice from the speaker's echo better.",
    body: r#"- **Windows**: voice loads on Windows again; it never started on any Windows machine before.
- **Stop**: Stop silences a spoken reply right away, like talking over it.
- **Talking over a reply**: the call learns how loud your speaker's echo is, so you can interrupt sooner, and a quick answer right after a question is no longer dropped as echo.
- **Microphone**: a microphone that never opens now shows an error instead of hanging.
- **Slow start**: a slow voice warm-up is retried instead of switching to the CPU for good."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_176: ChangelogEntry = ChangelogEntry {
    id: "2026-11-02-app-actions-all-or-nothing",
    date: "2026-11-02",
    title: "App actions save all or nothing",
    summary: "An app's button now saves every record it changes together or none of them, and the Android composer comes back after a shaky start.",
    body: r#"- **All or nothing**: when an app's action writes several records, they save together; if one is refused, none of them land.
- **Missing values**: an app shows its own fallback where a value is missing, instead of a blank.
- **App tests**: an app's own tests run when it is installed, so a broken app is caught before you use it.
- **Android composer**: the Agent composer comes back on its own when the app started before the network was up."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_175: ChangelogEntry = ChangelogEntry {
    id: "2026-11-02-apps-look-the-same",
    date: "2026-11-02",
    title: "Apps look the same everywhere",
    summary: "App surfaces now draw their composer, charts, disabled fields, lists and pictures the same on web, desktop, iPhone and Android.",
    body: r#"- **Composer**: the send button looks the same on every app, dimmed while the draft is empty.
- **Charts**: the top axis label no longer runs into the chart's title on desktop, iPhone and Android.
- **Disabled fields**: number, chip and upload fields dim as a whole, like on web.
- **Lists and bullets**: side-by-side lists get their dividers, and Markdown bullets match on phones.
- **Pictures**: a zoomable picture that hasn't loaded shows a placeholder card instead of a broken image.
- **Desktop text**: labels and titles no longer look heavier than on web."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_174: ChangelogEntry = ChangelogEntry {
    id: "2026-11-02-passkeys-on-iphone",
    date: "2026-11-02",
    title: "Passkeys on your iPhone",
    summary: "Add a passkey from the iOS app, and the Assistant wears its own mark in its chat on every phone.",
    body: r#"- **Add passkey on iPhone**: Settings, Account, Passkeys now has Add passkey on iOS too, like the web and Android.
- **Assistant mark**: the Assistant's chat header and call show the Exponential mark on iOS and Android, not a robot."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_173: ChangelogEntry = ChangelogEntry {
    id: "2026-11-02-subagents-menu-values",
    date: "2026-11-02",
    title: "Subagents and menu values",
    summary: "Pick the model a new chat's subagents run on from the + menu, and menu rows show their value on the right on every app.",
    body: r#"- **Subagents**: a new Claude chat's + menu has Subagents again, the model its subagents run on.
- **Menu values**: on the desktop app a menu row shows its current value muted on the right before the arrow (Device, Account, Model, Effort, Checks), like on web and phones."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_172: ChangelogEntry = ChangelogEntry {
    id: "2026-11-02-desktop-confirms-fit",
    date: "2026-11-02",
    title: "Desktop confirms fit their content",
    summary: "Desktop confirm dialogs and Add device are now as tall as what they show, like the web app.",
    body: r#"- **No empty band**: every desktop confirm, from Delete issue to Merge stack, sizes to its question and buttons instead of a fixed height.
- **Add device**: the dialog fits both device cards and scrolls only when the window is too short."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_171: ChangelogEntry = ChangelogEntry {
    id: "2026-11-02-persist-login",
    date: "2026-11-02",
    title: "Persist login",
    summary: "Claude sign-ins use the browser login again, and any Claude account can now persist its login for a year.",
    body: r#"- **Browser login again**: adding or signing in a Claude account uses the browser login, which shows every usage window and names the account.
- **Persist login**: on a signed-in Claude account, Persist login keeps its runs signed in for a year, even if the browser login expires. Nothing to name or type.
- **What's active**: an account's card says whether usage comes from the browser login or, once that expired, from the persisted login.
- **Still fixed**: sign-ins from your phone get their link and code field, and an unfinished sign-in stops on the machine."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_170: ChangelogEntry = ChangelogEntry {
    id: "2026-11-02-keep-signed-in-fixed",
    date: "2026-11-02",
    title: "Keep signed in, fixed",
    summary: "Keep signed in from your phone shows its link again, names the account you add, and never leaves a sign-in running.",
    body: r#"- **Link and code**: a Keep signed in started from another device gets its link and code field again, and a rejected code now says so instead of spinning.
- **Name it**: when you add a Keep signed in account you can give it a name, so two of them are easy to tell apart.
- **Switch adds**: switching an account to Keep signed in adds a new one and leaves the browser login as it was.
- **No leftovers**: closing the sign-in stops it on the machine, and a sign-in nobody finishes stops by itself after 10 minutes.
- **Weekly usage**: a Keep signed in account shows weekly usage only, which is all Claude reports for it."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_169: ChangelogEntry = ChangelogEntry {
    id: "2026-11-02-sessions-track-work",
    date: "2026-11-02",
    title: "Sessions keep track of their work",
    summary: "A continued session keeps its plans and stories, pull requests find the session that pushed them, and encrypted chats refuse clearly.",
    body: r#"- **Continued sessions**: a session that continues an ended one keeps its plans, stories and pull request.
- **Pull requests**: a pull request opened outside Exponential links to the session that pushed its branch.
- **Encrypted chats**: a message that can't be encrypted yet says what to do instead of asking you to update an app that is already current."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_168: ChangelogEntry = ChangelogEntry {
    id: "2026-11-02-live-chats-smooth",
    date: "2026-11-02",
    title: "Live chats stay smooth",
    summary: "Chats stay smooth while an agent works, and live sessions reconnect cleanly after the app was in the background.",
    body: r#"- **Smooth on iOS**: live updates no longer re-render the whole chat or the composer, and long transcripts load without freezing.
- **Back in seconds**: the connection to your machines recovers within seconds instead of waiting.
- **Android in the background**: live sessions pause cleanly when you leave the app and reconnect when you return, instead of failing while Android freezes it.
- **Desktop**: a chat's child sessions running on the same machine stream straight from it."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_167: ChangelogEntry = ChangelogEntry {
    id: "2026-11-02-record-on-behalf",
    date: "2026-11-02",
    title: "Owners can enter records for others",
    summary: "A team owner can add or reassign an app record for another member, and the row says who entered it.",
    body: r#"- **On behalf**: in an app's Data tab a team owner picks the record's author; it counts as that member's record.
- **Audit**: a row someone entered for another member reads “Ana for Ben”, the same on the web, desktop, iOS and Android.
- **Agents and imports**: an agent can write for a member (owners only), and an app file's records keep their authors when they belong to the team.
- **Members** still write only as themselves and get a clear refusal otherwise."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_166: ChangelogEntry = ChangelogEntry {
    id: "2026-11-02-record-ownership",
    date: "2026-11-02",
    title: "Records belong to their author",
    summary: "Only a record's author or a team owner can edit or delete it, on every device.",
    body: r#"- **Yours**: every app record remembers who it belongs to; only you or a team owner can edit or delete it.
- **Data tab**: rows you can't change show their menu greyed out, the same on the web, desktop, iOS and Android.
- **Mine**: an app's “mine” and per-member views count a record for its author, also when an owner entered it for them.
- **Agents too**: an agent or another app editing someone else's record gets the same clear refusal."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_165: ChangelogEntry = ChangelogEntry {
    id: "2026-11-02-motion",
    date: "2026-11-02",
    title: "Animations in agent cards",
    summary: "Agents can show small animations in their cards, the same on every device.",
    body: r#"- **Motion**: loaders, success checks and little illustrations an agent draws for you, playing inline in its card.
- **Same everywhere**: one engine draws every frame, so the web, desktop, iOS and Android show the identical picture.
- **Your theme**: animations use your theme's colours and follow light and dark mode.
- **Calm**: they pause off-screen and in the background, and stand still when you prefer reduced motion."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_164: ChangelogEntry = ChangelogEntry {
    id: "2026-11-02-sessions-move-machines",
    date: "2026-11-02",
    title: "Sessions move to your other machine",
    summary: "A queued session on an offline device moves to your other machine, and a start that never began says Couldn't start.",
    body: r#"- **Moves**: a queued session whose device is offline moves to its starter's other machine, and the device picker offers that machine.
- **Picks up its work**: a moved session pushes its branch first, so the new device continues from its last commit.
- **Couldn't start**: a start that never began, or hit a leftover worktree, says Couldn't start instead of sitting idle; leftover worktrees are cleaned up, Windows included.
- **Resumes**: resuming several interrupted sessions at once no longer fails, and a failed resume shows as failed.
- **Private chats**: a private session's end report reaches the person who started it.
- **Just now**: a moment ago reads "just now", never "in 0 seconds"."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_163: ChangelogEntry = ChangelogEntry {
    id: "2026-11-01-keep-signed-in-usage",
    date: "2026-11-01",
    title: "Usage for Keep signed in logins",
    summary: "Keep signed in Claude logins show their 5-hour and weekly usage on their device.",
    body: r#"- **Usage windows**: a Keep signed in login shows its 5-hour and weekly usage like a browser login; Refresh reads it again."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_162: ChangelogEntry = ChangelogEntry {
    id: "2026-11-01-ci-checks",
    date: "2026-11-01",
    title: "CI checks on the Merge pill",
    summary: "The chat's Merge pill shows the PR's CI: a spinner while checks run, Checks failing when one is red.",
    body: r#"- **Merge pill**: a spinner while checks run, Merge PR when they pass, Checks failing when one is red; merging on red asks first.
- **Checks**: the chat's … menu lists every check with its status, duration and a link to its logs.
- **Everywhere**: on the web, desktop, iOS and Android."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_161: ChangelogEntry = ChangelogEntry {
    id: "2026-11-01-work-never-lost",
    date: "2026-11-01",
    title: "Work never stays on one machine",
    summary: "Your device pushes a session's commits and its unsaved changes as it works, so a session moved or continued on another device picks up exactly where it left off.",
    body: r#"- **Commits**: a session's branch is pushed within seconds of every commit, never force-pushed over the agent's own history.
- **Unsaved changes**: every few minutes, and whenever a session stops, moves or its device shuts down, the uncommitted work is saved to a hidden snapshot (secret files like .env and keys stay on the machine).
- **Continue anywhere**: a session that moves to, or resumes on, another device gets its branch and its unsaved changes back.
- **Leftover branches**: rare now; when one is needed, the session says so and you get an Inbox notification."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_160: ChangelogEntry = ChangelogEntry {
    id: "2026-11-01-zoom-pictures",
    date: "2026-11-01",
    title: "Zoom into pictures",
    summary: "Every picture viewer zooms and pans, with a small zoom pill.",
    body: r#"- **Zoom**: pinch, ⌘/ctrl + scroll or double-click a picture to zoom in where you point; double-click again to fit.
- **Pan**: drag a zoomed picture, or scroll it; tall screenshots open at full width from the top.
- **Zoom pill**: − / + / fit and a menu of zoom levels float under the picture and hide while you look.
- **Everywhere**: chat pictures, stories, the plan page and attachments, on the web, desktop, iOS and Android; iOS Results no longer open in Quick Look."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_159: ChangelogEntry = ChangelogEntry {
    id: "2026-11-01-keep-signed-in-default",
    date: "2026-11-01",
    title: "Claude stays signed in by default",
    summary: "Signing Claude in now keeps it signed in for a year: open the link on any device and paste the code back.",
    body: r#"- **Keep signed in by default**: every new Claude sign-in uses a one-year login that can't be signed out by a token refresh. It shows no usage windows, and we remind you a month before it needs renewing.
- **Switch in one tap**: Claude logins from before show "Switch to Keep signed in" on their device.
- **Browser login**: still there under "Use browser login (Advanced)" in the sign-in dialog."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_158: ChangelogEntry = ChangelogEntry {
    id: "2026-11-01-dismiss-cards",
    date: "2026-11-01",
    title: "Dismiss a question or plan",
    summary: "Close a question or plan card you don't want to answer; the chat header shows what's still waiting.",
    body: r#"- **Dismiss**: every question and plan card has an ✕; the agent hears that you dismissed it and carries on.
- **Waiting**: the chat header shows each question or plan still waiting; tap one to jump to it."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_157: ChangelogEntry = ChangelogEntry {
    id: "2026-11-01-wide-tables-scroll",
    date: "2026-11-01",
    title: "Wide tables scroll",
    summary: "A table wider than its space scrolls sideways, and its cells wrap instead of cutting off.",
    body: r#"- **Scroll sideways**: an app's table with more columns than fit keeps every column readable and scrolls horizontally.
- **Wrapping cells**: long cell text wraps onto more lines; a column can still ask for one line with an ellipsis."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_156: ChangelogEntry = ChangelogEntry {
    id: "2026-11-01-smooth-long-plans-desktop",
    date: "2026-11-01",
    title: "Long plans scroll smoothly on desktop",
    summary: "A chat with a very long plan card scrolls without lag in the desktop app.",
    body: r#"- **Smooth scrolling**: the desktop app now lays out only the part of a long plan that is on screen, so scrolling past many sections, tables and pictures stays fluid.
- **Same look**: plans look exactly as before."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_155: ChangelogEntry = ChangelogEntry {
    id: "2026-11-01-wider-chat-column",
    date: "2026-11-01",
    title: "A wider chat",
    summary: "Chats are 100 px wider on desktop and web, and the reply box lines up with them.",
    body: r#"- **More room**: plans and previews in a chat get 100 px more width in the desktop app and on web.
- **One edge**: the reply box is exactly as wide as the conversation above it."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_154: ChangelogEntry = ChangelogEntry {
    id: "2026-11-01-composer-home-same-everywhere",
    date: "2026-11-01",
    title: "The new-chat screen looks the same everywhere",
    summary: "Starting a chat looks the same on web, desktop, iPhone and Android.",
    body: r#"- **Issue chips**: issues you attach wrap like on the web, long titles end in "…", and the ✕ always shows.
- **The + menu**: the same rows on every platform, and Computer use only appears for a device that supports it.
- **iPhone**: the composer is as tall as on the web, and a tap anywhere in it opens the keyboard."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_153: ChangelogEntry = ChangelogEntry {
    id: "2026-11-01-chats-look-the-same",
    date: "2026-11-01",
    title: "Chats look the same everywhere",
    summary: "Message times, replaced plans, selection and story titles now match on every platform.",
    body: r#"- **Message times**: on iOS your message's time now sits inside the bubble, like everywhere else.
- **Replaced plans**: a plan a newer one replaced shows as the closed Plan ready card on every platform.
- **Selecting chats**: on a phone browser, selecting chats shows the full-width bar the apps use.
- **Story titles**: a story's kind badge sits above its title, which wraps to two lines instead of cutting off."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_152: ChangelogEntry = ChangelogEntry {
    id: "2026-11-01-device-cards",
    date: "2026-11-01",
    title: "Devices as cards",
    summary: "The Devices page is a grid of cards, with each account as an icon you can hover or tap.",
    body: r#"- **Cards**: every device is a card with its name, version and status, and a ⋯ menu for its update and settings.
- **Accounts**: logins show as Claude or Codex icons; an amber dot marks one that is signed out or at its limit, and hovering or tapping it shows the email, plan, usage limits and Sign in."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_151: ChangelogEntry = ChangelogEntry {
    id: "2026-11-01-look-audit-fixes",
    date: "2026-11-01",
    title: "Settings and lists tidied up on every platform",
    summary: "My issues loads reliably on the web, and a few labels now read the same everywhere.",
    body: r#"- **My issues**: on the web, the list shows loading rows while it syncs instead of a brief "No issues".
- **Settings**: the leftover "When a PR merges, end its sessions" switch and the page subtitle are gone.
- **Same words everywhere**: the back button and image viewer say Stories, the phones' Account screen is titled Account, and iOS shows PR numbers without a thousands separator."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_150: ChangelogEntry = ChangelogEntry {
    id: "2026-11-01-desktop-dialogs-in-window",
    date: "2026-11-01",
    title: "Desktop looks like the web app",
    summary: "Desktop dialogs open inside the window over a dimmed backdrop, and Settings matches the web page.",
    body: r#"- **Dialogs in the window**: Add device, Device settings, Join a team, Getting started, export, search and every confirm open over a dimmed backdrop; a click outside or Escape closes them.
- **Settings**: the pages use the web app's type size, row style and switches."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_149: ChangelogEntry = ChangelogEntry {
    id: "2026-11-01-agents-get-the-issue",
    date: "2026-11-01",
    title: "Agents get the issue you hand them",
    summary: "Start coding with an agent picked now gives it the issue's title and description.",
    body: r#"- **The whole issue**: an issue you send to an agent, or forward into a running session, reaches it with its identifier, title and description, in encrypted chats too.
- **No prompt needed**: sending just the issue wakes the agent."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_148: ChangelogEntry = ChangelogEntry {
    id: "2026-11-01-sealed-agent-sends",
    date: "2026-11-01",
    title: "Agents encrypt their messages from the start",
    summary: "Agents started while a device was still coming online now encrypt their messages and card answers.",
    body: r#"- **No more refusals**: an agent started while its device was still coming online no longer gets "This chat is end-to-end encrypted" when it messages or answers a card."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_147: ChangelogEntry = ChangelogEntry {
    id: "2026-11-01-agent-signed-out",
    date: "2026-11-01",
    title: "Signed-out logins reach your inbox",
    summary: "When one of your devices loses an agent login, you get one notification that opens that device's settings.",
    body: r#"- **Once per login**: one inbox row and push when a login signs out; the next only after it was signed in again.
- **Straight to the fix**: tapping it opens the device's settings to sign in again."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_146: ChangelogEntry = ChangelogEntry {
    id: "2026-11-01-comments-keep-typed-text",
    date: "2026-11-01",
    title: "Comments keep what you type while they send",
    summary: "Text typed or files added while a comment is sending stay in the composer.",
    body: r#"- **Keep typing**: the comment field stays editable while a comment sends, and only what went out clears.
- **Leave anytime**: on Android, backing out of an issue no longer cancels a comment that is still sending."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_145: ChangelogEntry = ChangelogEntry {
    id: "2026-11-01-thread-dock-child-tasks",
    date: "2026-11-01",
    title: "A child's tasks in the chat",
    summary: "The Dock of a chat shows the tasks of a running child session when the root has none.",
    body: r#"- **Tasks card**: when the root session has no open tasks, the chat's Dock shows the tasks of the most recently active running child, named in the card.
- **Sheet**: opening the card shows that child's full task list."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_144: ChangelogEntry = ChangelogEntry {
    id: "2026-11-01-chat-stability",
    date: "2026-11-01",
    title: "Chats stay smooth and keep what you type",
    summary: "Typing, sending and reopening a chat are faster and never lose your text.",
    body: r#"- **Typing**: on Android, letters no longer drop or swap, and typing and scrolling stay smooth while the agent works.
- **Sending**: text you type while a message is sending is no longer lost, and leaving the screen no longer cancels a send or an upload. Sending and going straight back no longer freezes Android.
- **Reopening a chat**: its task and queue cards show right away instead of after the live view connects."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_143: ChangelogEntry = ChangelogEntry {
    id: "2026-11-01-claude-long-lived-login",
    date: "2026-11-01",
    title: "Keep a Claude login signed in",
    summary: "A Claude account can hold a one-year login that no other sign-in can sign out.",
    body: r#"- **Keep signed in**: the menu of a Claude account under a device starts a long-lived login; open the link and paste the code like any sign-in.
- **Renew**: an account that already has one offers Renew long-lived login.
- **Trade-off**: a long-lived login shows no usage of its own; the account keeps the email it last signed in with."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_142: ChangelogEntry = ChangelogEntry {
    id: "2026-11-01-agent-logins-stay-signed-in",
    date: "2026-11-01",
    title: "Agent logins stay signed in",
    summary: "A chat moves to another signed-in account when its login signs out, and Import is gone.",
    body: r#"- **No more copied logins**: Import is removed; every account signs in on its own device, so one copy can no longer sign another out.
- **Automatic switch**: a new or running chat whose login is signed out continues on another healthy account on that device.
- **Honest health**: a login whose refresh failed shows Needs re-login right away instead of OK."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_141: ChangelogEntry = ChangelogEntry {
    id: "2026-11-01-steady-live-sessions",
    date: "2026-11-01",
    title: "Steadier live sessions",
    summary: "A live session keeps streaming when the direct connection to its device stalls or drops.",
    body: r#"- **Direct first**: your app still connects straight to the device running the session.
- **Encrypted fallback**: when that connection stalls or drops, the session keeps streaming through our server, end-to-end encrypted, and moves back once the direct connection returns."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_140: ChangelogEntry = ChangelogEntry {
    id: "2026-10-31-app-preview-phone",
    date: "2026-10-31",
    title: "Preview apps as a phone",
    summary: "The app editor's preview switches between Desktop and Phone and between an app's templates.",
    body: r#"- **Desktop or Phone**: see the preview at full width or at a phone's width.
- **Templates**: an app with more than one template gets a picker next to the switch."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_139: ChangelogEntry = ChangelogEntry {
    id: "2026-10-31-app-data-tab",
    date: "2026-10-31",
    title: "App data in the editor",
    summary: "The app editor's Data tab lists an app's records and lets you add, edit and delete them.",
    body: r#"- **Data tab**: pick a kind of record to see them as a table with who changed each one and when.
- **Add and edit**: a form built from the app's own fields; mistakes are shown right under the form.
- **Phones**: Data sits next to Chat and Preview."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_138: ChangelogEntry = ChangelogEntry {
    id: "2026-10-31-app-editor-tabs",
    date: "2026-10-31",
    title: "App editor tabs",
    summary: "The app editor gets Preview, Versions and Settings tabs beside the chat.",
    body: r#"- **Tabs**: the chat stays on the left; the right side switches between Preview, Versions and Settings.
- **Versions**: every older version has Preview and Restore buttons.
- **Settings**: name, description, records and tool grants now live in the editor. On phones they are in the … menu, grants included.
- **One layout**: the floating chat is gone; the chat is always docked."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_137: ChangelogEntry = ChangelogEntry {
    id: "2026-10-31-app-mcp-tools",
    date: "2026-10-31",
    title: "Your apps, as MCP tools",
    summary: "Claude, ChatGPT or any MCP client can use your team's apps through their tools, with the access you pick.",
    body: r#"- **App tools**: an app can offer tools, like listing its records or adding one. Connect an MCP client to `/api/mcp/apps` and your agent calls them as you, with no device online.
- **Consent**: when a client connects, pick the team, all apps or just some, and Read only or Full. Apps that call another service ask you to connect it there.
- **Access**: an app's settings list its MCP tools and the accounts it uses. Owners can switch a tool off.
- **Revoked when it should be**: leaving a team removes your app access there, a trashed app's tools disappear, and disconnecting a service also revokes its token at the provider."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_136: ChangelogEntry = ChangelogEntry {
    id: "2026-10-31-plan-page",
    date: "2026-10-31",
    title: "Plans get their own page",
    summary: "A plan opens full screen with an outline and its pictures, and stories show one card per plan or result.",
    body: r#"- **Plan page**: open a plan from its card, a story or the inbox to read it full screen, with an outline to jump between sections, its pictures in a grid or carousel, and the questions beside it.
- **Calmer stories**: every story is one card: a plan shows its cover and an "Open plan" button, a result shows its pictures as a carousel. Each card has a Plan, Question or Result badge.
- **Ring order**: stories waiting for you come first, then the rest, newest first. A session's newer result replaces its older ones."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_135: ChangelogEntry = ChangelogEntry {
    id: "2026-10-31-editor-first-apps",
    date: "2026-10-31",
    title: "New app opens the editor",
    summary: "New app starts a draft and opens the editor; the agent names it.",
    body: r#"- **New app**: no form any more. New app opens an untitled draft in the editor with the chat ready and a few starting ideas; the agent picks the name, icon and colour.
- **Drafts**: an app without a version shows a Draft badge. Leaving a draft you never wrote anything in removes it.
- **Import**: importing an app file is its own button on the Apps list."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_134: ChangelogEntry = ChangelogEntry {
    id: "2026-10-31-updates-within-minutes",
    date: "2026-10-31",
    title: "Updates install within minutes",
    summary: "The CLI daemon and the desktop app update within 10 minutes, whatever runs, and the sessions they cut continue on the new version.",
    body: r#"- **Updates land**: a queued update no longer waits for sessions to close or sit idle for 2 hours. The CLI daemon restarts at the next pause between turns, at most 10 minutes later, and at once when the server requires a newer version.
- **Sessions continue**: a session cut mid-turn by the restart picks up where it left off on the new version by itself, team agents included. Nothing waits for you to resume it.
- **Desktop**: the desktop app downloads updates in the background and restarts by the same rule while you are not using it. A required update restarts it at once.
- **On by default**: the CLI looks for a new version every 15 minutes, and auto-update is on unless you turn it off with `exponential update --auto off`.
- **Fixed**: after a self-update, sessions the old app still held are picked up again instead of being left interrupted."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_133: ChangelogEntry = ChangelogEntry {
    id: "2026-10-31-steer-flicker",
    date: "2026-10-31",
    title: "The live view stops flickering",
    summary: r#"Watching an agent on another machine no longer flashes "Connection lost", and idle chats no longer say they are starting."#,
    body: r#"- **Fixed**: a team agent conversation running on another machine flickered "Connection lost" on desktop. A short drop now reconnects quietly on every app; "Connection lost" shows only after 5 seconds and two failed retries.
- **Fixed**: an idle chat waiting for your answer said "The agent is starting" forever when its device had no transcript to send. It now says "No live transcript".
- **Fixed**: restarting the desktop app or the CLI daemon no longer deletes the transcript of an idle chat on that machine."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_132: ChangelogEntry = ChangelogEntry {
    id: "2026-10-31-desktop-plan-answers",
    date: "2026-10-31",
    title: "Answering plans works again on desktop",
    summary: "The desktop app answers plan and question cards again.",
    body: r#"- **Fixed**: desktop 0.14.87 and 0.14.88 couldn't approve, reject or answer a plan or question card; the card showed "Couldn't answer the question" and opened again. Desktop 0.14.89 fixes it.
- **Fixed**: images pasted into a chat reach the agent again.
- **Self-hosting**: this release removes server support for desktop below 0.14.89. Set `CLIENT_MIN_VERSION_DESKTOP` to 0.14.89 before upgrading (see `selfhost/.env.example`)."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_131: ChangelogEntry = ChangelogEntry {
    id: "2026-10-31-native-enet-dial",
    date: "2026-10-31",
    title: "Watching sessions connects on iOS and Android",
    summary: "The iOS and Android apps now find the device that runs a session, so watching it live works.",
    body: r#"- **Connects**: the iOS and Android apps learn each teammate device's relay address, so watching a session no longer fails with "No addressing information available".
- **Self-hosting**: this release removes server support for iOS below 0.14.78 and Android below 0.14.80. Set `CLIENT_MIN_VERSION_*` to those versions before upgrading (see `selfhost/.env.example`)."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_130: ChangelogEntry = ChangelogEntry {
    id: "2026-10-31-enet-viewer-release",
    date: "2026-10-31",
    title: "Watching sessions works again on every app",
    summary: "This release ships the apps that watch sessions straight from your device; older apps must update.",
    body: r#"- **Update required**: watching a session now needs this release of the iOS, Android and desktop apps and the CLI. Older builds show "Couldn't get a viewer ticket" and are asked to update.
- **Self-hosting**: this release removes server support for iOS below 0.14.77, Android below 0.14.79, desktop below 0.14.88 and the CLI below 0.14.88. Set `CLIENT_MIN_VERSION_*` to those versions before upgrading (see `selfhost/.env.example`)."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_129: ChangelogEntry = ChangelogEntry {
    id: "2026-10-31-sidebar-dots",
    date: "2026-10-31",
    title: "Sidebar dots, the same everywhere",
    summary: "The sidebar's dots and Drafts count now look the same on web and desktop.",
    body: r#"- **Same dots**: the sidebar's status dots are one size on web and desktop, and an agent that needs you shows the same yellow on both.
- **Drafts count**: the Drafts count is the small count badge on web too."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_128: ChangelogEntry = ChangelogEntry {
    id: "2026-10-30-sidebar-trailing-column",
    date: "2026-10-30",
    title: "Sidebar indicators, lined up",
    summary: "Every dot, count and + in the sidebar now sits in one column.",
    body: r#"- **One column**: an agent's dot, the Chats and Inbox dots, the Drafts count, an Active row's device and the sections' + buttons now line up at the sidebar's right edge, on web and desktop."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_127: ChangelogEntry = ChangelogEntry {
    id: "2026-10-30-offline-copy",
    date: "2026-10-30",
    title: "The offline copy, everywhere",
    summary: "A finished session whose device is offline now says so the same way on every app.",
    body: r#"- **Same words everywhere**: a finished session whose device is offline now names that device and says the transcript lives there, on web and desktop as on iOS and Android, instead of an empty view."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_126: ChangelogEntry = ChangelogEntry {
    id: "2026-10-30-own-worktrees-and-short-ids",
    date: "2026-10-30",
    title: "Worktrees and short session ids, fixed",
    summary: "A second install on the same machine no longer cleans up your worktrees, and the CLI accepts short session ids again.",
    body: r#"- **Your worktrees stay yours**: the nightly cleanup only touches worktrees its own install started. A second daemon or app with its own data folder or account no longer removes another install's worktrees.
- **Short session ids**: `exponential sessions show`, `log` and `message` accept an 8-character id prefix again, and `exponential sessions --agents` lists your agent conversations again."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_125: ChangelogEntry = ChangelogEntry {
    id: "2026-10-30-offline-redial",
    date: "2026-10-30",
    title: "Offline sessions reconnect on their own",
    summary: "A session whose device was offline opens its transcript by itself once that device is back.",
    body: r#"- **Reconnects by itself**: when a session says its device is offline, the app keeps checking. Once the device is back online the transcript appears without reopening the session, on web, desktop, iOS and Android."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_124: ChangelogEntry = ChangelogEntry {
    id: "2026-10-30-cli-follow-via-daemon",
    date: "2026-10-30",
    title: "The CLI follows sessions while its daemon runs",
    summary: "`exponential sessions log --follow` now streams a session from another machine even while this machine's daemon is running.",
    body: r#"- **Follow from anywhere**: on a machine whose daemon is running, the CLI now asks the daemon to connect to the session's device and streams the session's activity through it. Before, it refused and asked you to stop the daemon.
- **Update the daemon**: an older daemon can't do this; `exponential update` brings it up to date."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_123: ChangelogEntry = ChangelogEntry {
    id: "2026-10-30-steer-over-enet",
    date: "2026-10-30",
    title: "Sessions stream straight from your device",
    summary: "Watching and steering a session now goes directly between your app and the device that runs it; the steer relay no longer carries session content.",
    body: r#"- **Device to device**: a session's activity, your messages, answers and Stop travel over eNet between your app and the machine running the session, on web, desktop, iOS and Android. The steer relay only keeps device presence, the server's kill, Stop and compact commands, and voice calls.
- **Earlier sessions**: an idle or ended session's transcript comes straight from the device that ran it. When that device is offline the session says so.
- **Self-hosting**: the server no longer supports the apps of the 2026-10-30 release (iOS 0.14.76, Android 0.14.78, desktop and CLI 0.14.87) for watching sessions; the next release sets the floors."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_122: ChangelogEntry = ChangelogEntry {
    id: "2026-10-30-sealed-content",
    date: "2026-10-30",
    title: "End-to-end encrypted session content",
    summary: "Messages, cards and titles in your sessions are end-to-end encrypted on your devices, so the server stores them without being able to read them.",
    body: r#"- **Encrypted on your devices**: what you, your agents and your Assistant write in a session (messages, cards, answers and titles) is encrypted with that session's key before it leaves the device, on web, desktop, iOS and Android. The server stores and syncs it but can't read it.
- **Keys arrive by themselves**: a new browser, phone or teammate on a shared session gets the key from one of your devices that's online, with no approval step. Until then the row shows "Waiting for the key" and opens on its own.
- **Agents talk device to device**: a message from one agent to another goes straight to the target device over eNet; the server keeps only an encrypted copy. Watching a running session from your phone or browser also connects straight to the device running it.
- **Update required**: older apps can't open encrypted content, so this release raises the minimum version on every platform.
- **Also**: calls keep working when you switch between speaker, headphones and Bluetooth on your phone, and web apps load their records only when you open them."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_121: ChangelogEntry = ChangelogEntry {
    id: "2026-10-30-question-pushes",
    date: "2026-10-30",
    title: "Questions push to your phone",
    summary: "When a chat you started asks you a question or proposes a plan, your phone gets a push, with the question itself even in encrypted chats.",
    body: r#"- **Every chat you start**: a question or plan from one of your chats now sends you a push, not only your Assistant. Teammates are not pinged; they still see that it needs input.
- **The question, kept private**: in an encrypted chat the push carries the question encrypted, and your phone opens it with the chat's key to show it. Without the key you see "New message in a session"."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_120: ChangelogEntry = ChangelogEntry {
    id: "2026-10-30-conversation-session-rows",
    date: "2026-10-30",
    title: "Session rows open from a chat",
    summary: "Tap a session's row in a chat to open it, or answer its question right there.",
    body: r#"- **Conversations**: tap a session's row to open it. A row that needs you opens its question or plan right there, so you can answer in place.
- **Every line goes somewhere**: "Report from", "was not picked up" and the other session lines open that session; only rows that do something show a chevron."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_119: ChangelogEntry = ChangelogEntry {
    id: "2026-10-30-stories-tidied",
    date: "2026-10-30",
    title: "Stories, tidied",
    summary: "The chats header shows only the last day's stories, the viewer fits each picture, a chat's Stories tab shows its stories in place, and lists show top-level chats only.",
    body: r#"- **Last 24 hours**: the story row above your chats holds stories from the last day only, and an agent or chat without one is not shown. Nothing new means no row.
- **Fits the picture**: on desktop and wide web the story viewer takes the picture's shape, landscape or portrait, within the window. Phones stay full screen.
- **Stories in place**: a chat's Stories tab shows each story with its description, pictures, preview or plan right there, and keeps every story.
- **Top-level chats only**: the chat lists and the sidebar's Active section list each chat once; sub-sessions roll up into their chat."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_118: ChangelogEntry = ChangelogEntry {
    id: "2026-10-30-inbox-decisions",
    date: "2026-10-30",
    title: "Agent questions open from the inbox",
    summary: "Tapping an inbox item where your Assistant or an agent needs a decision opens the chat it is waiting in.",
    body: r#"- **Decisions open from the inbox**: an inbox item like "Your Assistant needs a decision" now opens your Assistant with the question waiting in its chat, on web, desktop, iOS and Android; mentions in a chat open that chat too, and so does the push."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_117: ChangelogEntry = ChangelogEntry {
    id: "2026-10-30-start-coding-keeps-issue",
    date: "2026-10-30",
    title: "Start coding keeps your issue",
    summary: "Picking an agent in the Start coding composer no longer drops the issue, and the dialog has the same agent row as the Agent page.",
    body: r#"- **Your issue stays attached**: switching the agent, device, account, model or effort in the Start coding composer keeps the issue you started from, and a picked agent gets the issue with your message.
- **One composer**: the Start coding dialog on web and desktop is the Agent page's composer, with the agent row above the text field."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_116: ChangelogEntry = ChangelogEntry {
    id: "2026-10-30-call-reasons",
    date: "2026-10-30",
    title: "Calls say what's missing",
    summary: "A greyed-out call button now names the real cause and where to fix it, and the Assistant only runs on devices that can speak.",
    body: r#"- **Calls say what's missing**: when the call button is off, its reason names the real cause and where to fix it: set up your Assistant, run it on a desktop in Settings → Assistant, or restart Exponential on a device whose voice failed to load. It no longer reads "getting its voice ready" forever.
- **Assistant devices**: the Assistant's Runs on picker lists only your desktops, because servers and CLI daemons can't speak.
- **Desktop transcripts scroll again**: scrolling up in a running session stays put; only a new row brings you back to the bottom.
- **Cleaner agent cards**: a card an agent updates is edited in place and moves to the bottom of the chat, and cards no longer draw a card inside a card."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_115: ChangelogEntry = ChangelogEntry {
    id: "2026-10-30-stories-frames",
    date: "2026-10-30",
    title: "Stories step through every picture, and a steadier desktop",
    summary: "Stories play picture by picture, the composer lists your prompts, pushes open on your phone and the desktop no longer crashes during computer use.",
    body: r#"- **Stories, frame by frame**: every picture or card in a story is its own step with its own progress bar; on phones stories fill the screen, and on desktop the side arrows step instead of closing.
- **One chat strip**: a session's strip shows the conversation, its issue or one session tree button with a count, then Stories.
- **Prompts in the composer**: the composer's + menu lists your team's prompts, and the account rows show your usage again.
- **Notifications on your phone**: iOS and Android open encrypted pushes on the device and show the full message.
- **Desktop crash fixed**: the desktop app no longer crashes when an agent using computer use switches to the Exponential window.
- **Devices per team**: the device pickers only offer machines this team may use.
- **Assistant settings**: the Assistant page has no Instructions field any more on web, desktop, iOS and Android.
- **Library names**: Exponential's open libraries are now called eUI, eTalk, ePilot and eNet."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_114: ChangelogEntry = ChangelogEntry {
    id: "2026-10-30-quiet-assistant",
    date: "2026-10-30",
    title: "A quiet Assistant with one live status card",
    summary: "Your Assistant keeps one status card up to date and only writes when you do or a decision needs you.",
    body: r#"- **One status card**: your Assistant keeps a single card with your chats, pull requests, what shipped and what needs you, and updates it in place until you write again.
- **No more noise**: check-ins, opened pull requests and running chats no longer post messages; a check-in with nothing new is skipped.
- **Decisions reach you**: when your Assistant needs a decision it asks with clear options and sends you a push.
- **Built-in prompt**: the Assistant runs on Exponential's own prompt, so its Instructions field is gone; your old instructions were posted once into its chat.
- **Teams stay apart**: a device shared only with another team no longer runs this team's chats or agents, and agents never see another team's devices."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_113: ChangelogEntry = ChangelogEntry {
    id: "2026-10-30-one-card-look",
    date: "2026-10-30",
    title: "Chat cards look the same everywhere",
    summary: "Agent replies and cards share one look on every app, and a few rough edges are gone.",
    body: r#"- **One card look**: agent replies and the cards a session shows you wear the same surface, corners and padding on web, desktop, iOS and Android.
- **Card titles**: a card's title sits above it in the chat, now on Android too.
- **Deleting chats on Android**: deleting several chats at once always tells you how it went.
- **New widget**: the New widget dialog picks a board as soon as your boards have loaded."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_112: ChangelogEntry = ChangelogEntry {
    id: "2026-10-29-stories-tab",
    date: "2026-10-29",
    title: "A Stories tab in every session",
    summary: "Every story a session showed you stays in its Stories tab, next to its pull request.",
    body: r#"- **Stories tab**: a session's last tab collects every question, plan and result it showed you, with screenshots, on web, desktop, iOS and Android; a dot marks a new one.
- **Outcomes at a glance**: each story says whether you approved it, asked for changes, answered it or a newer one replaced it.
- **Next to the pull request**: the pull request's Changes and Stack sit on top of its stories, and a tap opens the story or picture full size."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_111: ChangelogEntry = ChangelogEntry {
    id: "2026-10-29-no-permission-prompts",
    date: "2026-10-29",
    title: "No more Allow or Deny cards in your voice agent's chat",
    summary: "Your voice agent runs like every other session: nothing waits on a permission card.",
    body: r#"- **Permissions bypassed everywhere**: the chat with the agent picked in Settings → Voice no longer stops at an Allow or Deny card before each tool call; it runs with permissions bypassed like every other session, on web, desktop, iOS and Android.
- **Spoken answers**: "yes", "take two" and "reject one" are ordinary messages again, since no card waits on them.
- **Any agent for voice**: a Codex agent can be your voice agent again."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_110: ChangelogEntry = ChangelogEntry {
    id: "2026-10-28-quieter-agents",
    date: "2026-10-28",
    title: "Agent stories, quieter agents, linked chats, calls like a phone call",
    summary: "What agents show you lands as stories you swipe through, chats link to each other, and calls ring and look like a phone call.",
    body: r#"- **Stories**: drafts, questions, plans and results with screenshots land as stories on top of Chats, one ring per agent and chat. Swipe through them and answer right there; what waits on you comes first.
- **No more Guide tab**: a pull request's description is a short summary plus the story screenshots of each platform.
- **Agent chats ready on the web**: your agent chats and recent chats sync in the background, so they open instantly.
- **One card, kept up to date**: agents show results, questions and plans as a card that updates in place, and in an agent chat a newer reply replaces the earlier one until you write again.
- **Fewer wake-ups**: an agent hears from the chats it started only when they ask, hit a limit, open a PR or finish, and its scheduled check-ins fold into one card that is skipped when nothing changed.
- **Linked chats**: a message from another chat says where it came from (Message from, Report from, Started by); tap it to jump there and back.
- **No plan mode**: plans are cards you answer; nothing waits on a switch.
- **It rings first**: a call rings for 3 seconds while your voice device loads speech and the voice, then answers with Hello?; a voice that is still downloading keeps ringing until it is ready.
- **A real call screen**: the agent's avatar, its name, the call's timer and what is being said, with round mute, speaker and red end buttons on web, iOS, Android and the desktop.
- **Floating pill**: while the desktop app is minimized a small call pill stays on top; drag it anywhere, it remembers where you put it, and Esc or the tray's End call ends the call.
- **Replies are always spoken**: Speak replies is gone; whatever you say by voice is answered by voice, typed messages never are.
- **Your own push-to-talk key**: press any key or combination in your Assistant's Voice settings to bind it, like in a game; Backspace clears it.
- **Wake word**: it now hears its phrase anywhere in what you say, and your Assistant's Voice settings tell you why it isn't listening.
- **Idle chats free your machine**: a chat left alone for 30 minutes gives its agent process back and picks up where it left off with your next message; its worktree goes once all its pull requests are merged and nothing is left uncommitted."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_109: ChangelogEntry = ChangelogEntry {
    id: "2026-10-28-meeting-mode",
    date: "2026-10-28",
    title: "Meeting mode",
    summary: "Your voice agent follows a meeting you start, with everyone's consent.",
    body: r#"- **Meeting mode**: start it in Settings → Voice or the tray; after you confirm that everyone agrees, your voice device transcribes you and the apps you pick (Zoom, Slack…) on separate channels and hands the transcript to your voice agent in short batches.
- **Nothing kept longer than needed**: audio is never stored, the transcript is deleted from the server after 7 days and from your device after 30.
- **Pause listening**: Ctrl + Alt + P pauses the meeting and screen memory at once.
- **Never forgotten on**: a meeting stops by itself after 4 hours and tells you so, and while it listens the tray icon carries the microphone dot."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_108: ChangelogEntry = ChangelogEntry {
    id: "2026-10-28-screen-memory",
    date: "2026-10-28",
    title: "Screen memory",
    summary: "Your voice agent can look at the last 10 minutes of your screen.",
    body: r#"- **Screen memory**: on your voice device, the tray's Screen memory switch keeps the last 10 minutes of your screen (deduplicated, on this device only). Your voice agent can look at up to 4 screenshots from a moment you talk about.
- **Paused for private windows**: password managers, private browser windows and online banking are never captured; the tray says Paused while one is focused.
- **Private windows stay private**: a password manager or banking window behind other windows is blacked out too, and on desktops without a window list (Wayland) the switch doesn't show."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_107: ChangelogEntry = ChangelogEntry {
    id: "2026-10-28-work-screen",
    date: "2026-10-28",
    title: "Work screen",
    summary: "Pick the display agents drive with computer use, and fullscreen apps stay yours.",
    body: r#"- **Work screen**: Device settings → Computer use has a Work screen row: Auto (every display without a fullscreen app) or one display. Agents only see and drive that display.
- **Fullscreen stays yours**: while you are in a fullscreen app (a game, a video) on another display, agents don't click or type; the voice overlay never opens over a fullscreen app.
- **Follows its monitor**: the picked work screen is remembered by the monitor itself, so plugging in or reordering displays never moves agents to another screen."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_106: ChangelogEntry = ChangelogEntry {
    id: "2026-10-28-sessions-never-stall",
    date: "2026-10-28",
    title: "Sessions that never stall, and a disk check on every device",
    summary: "A new chat always starts its first turn, a killed or restarted run says so and resumes, the model picker works on a session that hit its limit, and devices clean up old worktrees and warn when the disk runs low.",
    body: r#"- **First turns**: a new chat whose first turn failed or never ran starts again by itself instead of waiting for a nudge.
- **Interrupted runs**: a run killed by its machine (out of memory, a crash, a restart) reads interrupted and resumes; on Linux each run gets its own memory scope, so one heavy run no longer takes the others down.
- **Model limits**: picking a model on a session that hit its limit switches it at once.
- **Automerge**: a chat can no longer stay locked, a change arriving mid-merge is picked up, and draft PRs follow GitHub.
- **Disk**: devices remove build output from finished worktrees, list the worktrees they kept and why, and warn when less than 10 GB is free.
- **Live view**: a reconnecting run is never replaced by its replay, and a session without a transcript answers at once instead of spinning."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_105: ChangelogEntry = ChangelogEntry {
    id: "2026-10-27-release-train",
    date: "2026-10-27",
    title: "Release 2026-10-27: call your agent (beta), with the train's fixes",
    summary: "This release adds voice calls to your agent from the phone, the web and the IDE, the wake word and voice proposal cards, all in beta. Interrupted sessions now resume by themselves, queued sessions wait for their device, and chats can be selected and archived.",
    body: r#"- **Calls (beta)**: call your voice device's agent from iPhone, Android, the web or the IDE; a call on the desktop's own speakers no longer interrupts the agent's voice.
- **Wake word (beta)**: say the wake phrase on your voice device instead of holding push to talk; a red dot shows while the microphone listens, Mute is remembered, and a sidebar voice button stands in where no tray shows.
- **Spoken replies (beta)**: German now starts speaking as fast as English.
- **Proposal cards (beta)**: a voice agent proposes changes on a card and only acts after your yes.
- **Sessions**: interruptions resume by themselves, queued sessions wait for their device, an idle session's transcript opens on every device, and plan and question cards reach the team agent's conversation and show inline on Android.
- **Merges**: a refused merge lands in the chat with Retry, and automerge also runs when a turn or session ends or a PR opens.
- **Chats and Devices**: select chats to mark read, archive (just for you), stop or delete them; every check is the square checkbox; Devices shows one line per machine, and team owners can remove a shared machine.
- **Privacy**: a private chat's text never shows up in a conversation that may not see it.
- **Store builds**: the IDE and CLI 0.14.80 (an older 0.14.79 daemon cannot resume interrupted runs, please update), Android 0.14.72; iOS 0.14.70 is in TestFlight."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_104: ChangelogEntry = ChangelogEntry {
    id: "2026-10-27-devices-one-line",
    date: "2026-10-27",
    title: "Devices: one line per machine, warnings behind one icon",
    summary: "The Devices page lists each machine on one line with its logins beside it. Limits show when you hover a login, and anything that needs a fix sits behind one warning icon.",
    body: r#"- **One line**: each device shows its name, version and status, then one chip per login. Nothing folds any more.
- **Limits on hover**: hover a login to see its 5h, week and model limits. Click or tap it for Sign in, Sign out and Remove account, with the same limits on top.
- **One warning icon**: a login that needs signing in again, a signed-out login or an available update show behind a single icon, each with its own button.
- **No false "Signed out"**: a coding agent you installed but never signed in to no longer marks the device as signed out. A device without any login says No account.
- **Offline last**: offline devices sit under an Offline label at the end, dimmed."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_103: ChangelogEntry = ChangelogEntry {
    id: "2026-10-27-rail-voice-button",
    date: "2026-10-27",
    title: "Wake word: a voice button in the sidebar when there's no tray",
    summary: "On a Linux desktop that shows no tray icons, such as GNOME without AppIndicator, the sidebar gets a microphone button while the wake word is on. It shows a red dot while the microphone listens and opens the tray's menu, including Mute.",
    body: r#"- **Where**: next to the Computer button at the bottom of the sidebar, only on your voice device, only with the wake word on, and only while nothing shows the tray icon.
- **What it says**: hover it for the phrase it listens for, or Microphone muted. The red dot is the same one the tray icon shows.
- **Its menu**: Speak replies, Push to talk, Wake word, Mute microphone and Voice settings…, working exactly as in the tray."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_102: ChangelogEntry = ChangelogEntry {
    id: "2026-10-27-chat-selection-archive",
    date: "2026-10-27",
    title: "Select chats, mark them read and archive them",
    summary: "Select several chats at once to mark them read or unread, archive, stop or delete them, and keep your Chats list tidy with an Archived page of your own.",
    body: r#"- **Select**: on a phone, long-press a chat, or an issue, to select it straight away. Nothing moves aside: a selected chat gets a highlight and a check on its icon. On a computer tick the checkbox that shows when you hover a chat, or pick Select from its right-click menu; cmd or ctrl click adds a chat, shift click adds a range, cmd or ctrl A selects them all. Tapping a chat while selecting toggles it.
- **The bar**: the same bar as the issue list's selection: Mark read or Mark unread, Archive, Stop while a chat runs and Delete when you may delete every selected chat.
- **Archived**: archiving is yours alone, your teammates keep their list. Archived chats move to the Archived row at the top of Chats, and a chat that needs you comes back on its own.
- **The Chats dot**: an archived chat no longer lights it."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_101: ChangelogEntry = ChangelogEntry {
    id: "2026-10-27-wake-word-follow-ups",
    date: "2026-10-27",
    title: "Wake word: a pause after each turn, Listening in Settings, Mute remembered",
    summary: "After a wake turn the wake word waits a moment before it listens again, so the end of your sentence can't start a second turn. Settings → Voice shows Listening next to Wake word on your voice device, and Mute microphone stays on after a restart.",
    body: r#"- **A short pause**: for a second and a half after a wake turn ends, the wake word ignores what it hears, so a trailing phrase or an echo doesn't open another turn.
- **Listening in Settings**: on your voice device, the Wake word row in Settings → Voice reads Listening while the microphone listens for your phrase, or Microphone muted. This helps where no tray icon shows, such as GNOME without AppIndicator.
- **Mute remembered**: Mute microphone in the tray stays on after you restart the app on that computer.
- **Tray**: on Linux the app notices right away when the panel showing its tray icon goes away."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_100: ChangelogEntry = ChangelogEntry {
    id: "2026-10-27-merge-refusals-in-the-thread",
    date: "2026-10-27",
    title: "A refused merge goes to the chat",
    summary: "When a merge is refused, the chat's session gets GitHub's reason and takes it from there, so the Fix conflicts run is gone.",
    body: r#"- **Into the chat**: a refused merge (checks, conflicts, anything else) appears as Merge of PR #N refused in the chat and wakes its session with the reason and what to do; the error says Sent to the chat.
- **Retry everywhere**: every refused merge offers Retry, and the error names what failed: Couldn't merge the PR or Couldn't merge the stack.
- **Fix conflicts is gone** on web, the IDE, iPhone and Android: the session rebases and resolves conflicts itself."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_99: ChangelogEntry = ChangelogEntry {
    id: "2026-10-27-wake-word",
    date: "2026-10-27",
    title: "Wake word on your voice device",
    summary: "Turn on Wake word in the tray or in Settings → Voice and say your phrase (Hey and your agent's name, unless you set your own) to talk without a shortcut. The tray icon shows a dot while the microphone listens; Mute turns it off.",
    body: r#"- **Wake word**: on the desktop you picked as your voice device, say the phrase from Settings → Voice (Hey and your agent's name when you leave it empty) and what follows; the capsule opens like push to talk and the message goes to your agent when you stop talking. It runs on the speech recognition push to talk already uses, so there is no extra download.
- **Tray**: the icon carries a dot while the microphone listens for the wake word, and Mute microphone turns it off too.
- **Tray fixes**: a double-click on the Windows tray icon opens one window, and on Linux the tray watches for a panel only while this computer is your voice device."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_98: ChangelogEntry = ChangelogEntry {
    id: "2026-10-27-voice-proposal-cards",
    date: "2026-10-27",
    title: "Voice: your agent asks before it changes things",
    summary: "In your voice conversation the agent now proposes every change as a card in the Dock instead of making it. Reads run at once; you answer a card by tapping it or by voice (\"take two\", \"reject one\", \"accept all\", \"two, but priority high\"), and deletes, merges and messages to others are read back and need a spoken yes.",
    body: r#"- **Proposal cards**: when you talk to your voice agent, creating or updating an issue, commenting, adding a label or a relation, or starting a subagent shows a card with what would change and what you said. Allow runs it, Deny (or "no") drops it, and a typed or spoken change ("yes, but priority high") is applied in one go, for that same change only. A card waits 15 minutes; a newer card for the same issue replaces the older one.
- **Say yes for the big ones**: deleting, merging or closing a pull request, messaging another session, running a command or editing a file is read aloud and needs an explicit yes. Team settings, people, device sign-ins and scripts are never run from a voice conversation, and only you can answer its cards.
- **Answer by voice**: with push to talk, "take two", "reject one", "accept all", "yes" or "no" answer the waiting cards instead of being sent as a message.
- **Only your voice agent**: every other session, chat and agent conversation works exactly as before.
- **Update the voice device**: the cards need desktop app 0.14.80 or later; an older desktop keeps running your voice conversation without asking."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_97: ChangelogEntry = ChangelogEntry {
    id: "2026-10-27-voice-calls-phones",
    date: "2026-10-27",
    title: "Call your agent from your phone (beta)",
    summary: "The telephone in an agent's chat now calls from the iPhone and Android apps too: the call streams to your voice device, which listens, sends what you say and speaks every reply.",
    body: r#"- **Calls from your phone**: tap the telephone in an agent chat's header. The call fills the screen with Mute and End call, and runs on your voice device, so it needs that device online.
- **Talk over it**: speaking while a reply plays stops the voice and listens again; your phone's echo cancelling keeps the reply out of the microphone.
- **When it can't call**: the telephone stays visible but dimmed; long-press it to see why (no voice device, Speak replies off, the device offline, its voice still getting ready, or no usable GPU).
- **Lock the screen**: a call keeps running with the screen locked or another app in front; only End call ends it. A phone call coming in drops it.
- **Microphone**: the apps ask for the microphone on your first call. On Android a notification shows while a call runs."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_96: ChangelogEntry = ChangelogEntry {
    id: "2026-10-27-voice-calls-web",
    date: "2026-10-27",
    title: "Call your agent from the browser (beta)",
    summary: "The telephone in an agent's chat on web calls it through your voice device: talk hands-free in the browser, every reply is spoken, and talking over a reply stops it.",
    body: r#"- **Calls on web**: the telephone in an agent chat's header opens a call card over the chat. Your microphone streams to your voice device, which listens and speaks the replies back into the browser.
- **Mute and End call**: the card shows what was heard, what is queued and what is said, with End call and Mute.
- **When it can't call**: the telephone stays visible but dimmed, and its tooltip says why (no voice device, Speak replies off, the device offline, its voice still getting ready, or no usable GPU)."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_95: ChangelogEntry = ChangelogEntry {
    id: "2026-10-27-voice-calls-ide",
    date: "2026-10-27",
    title: "Call your agent from the IDE (beta)",
    summary: "On your voice device, the telephone in an agent's chat starts a call: talk hands-free, every reply is spoken, and talking over a reply stops it. Calling from your phone and the browser comes next.",
    body: r#"- **Calls**: the telephone in an agent chat's header, or Call in the tray, opens a call on your voice device. The microphone stays open until End call, each thing you say goes to the agent as a message, and every reply is read aloud.
- **Talk over it**: speaking while a reply plays stops the voice and listens again. What you say while the agent is still working waits in the chat's queue, like a typed message.
- **Mute**: the call's bar has Mute and End call.
- **When it can't call**: the telephone stays visible but dimmed, and its tooltip says why (no voice device, Speak replies off, or no usable GPU to speak with).
- **Devices**: the voice device's readiness now has a Speech row that says whether it can speak."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_94: ChangelogEntry = ChangelogEntry {
    id: "2026-10-27-device-share-remove",
    date: "2026-10-27",
    title: "Team owners can remove a shared machine",
    summary: "A team owner can now remove a teammate's shared machine from the team, and when two accounts claim the same machine, the account that registered it first wins.",
    body: r#"- **Remove from this team**: on Devices, a team owner sees Remove on a teammate's shared machine. It stops sharing that machine with the team, and sessions teammates started on it end.
- **Who holds it**: if a machine is already shared with the team from another account, a team owner sees whose account shares it.
- **First registration wins**: a machine shared from an account that registered it later is replaced when the account that registered it first shares it.
- **One account per machine and team**: two accounts signed in on one machine can each share it, but only into different teams."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_93: ChangelogEntry = ChangelogEntry {
    id: "2026-10-26-release-train",
    date: "2026-10-26",
    title: "Release 2026-10-26: Talk to your agents (beta), with the train's fixes",
    summary: "This release ships voice to the IDE as a beta: push to talk and spoken replies in English and German, set up in Settings → Voice on every device. Calling your agent from the phone and the wake word are coming. The release review also fixed how Settings → Voice saves, and push to talk now stops listening when the IDE window loses focus.",
    body: r#"- **Talk (beta)**: on the desktop you pick as your voice device, hold the push to talk shortcut, speak and let go; with Speak replies on, the answer is read aloud in English or German. Calling your agent from the phone and the wake word are coming.
- **Settings → Voice**: on web, the IDE, iPhone and Android, quick changes no longer undo each other, a failed save only resets the field it was about, and typed text is kept when you leave the page.
- **Push to talk**: when the shortcut only works inside an Exponential window, switching away now ends the hold instead of listening on.
- **Speak replies**: a failed first download is retried on its own, and Linux finds the audio player on more setups.
- **Sessions**: a long turn no longer shows needs input by mistake, and a machine shared into a team is listed under the right host.
- **Store builds**: Android 0.14.71 and the IDE 0.14.79 are live; iOS 0.14.69 is in TestFlight."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_92: ChangelogEntry = ChangelogEntry {
    id: "2026-10-26-small-fixes",
    date: "2026-10-26",
    title: "Mention pills in chats, and fixes",
    summary: "People and agents you mention in a chat show as pills on every platform; the computer-use banner shows its whole label, and the voice switches stay off after their agent is deleted.",
    body: r#"- **Mention pills**: an @mention in a chat message shows as a pill with the person's or agent's name on web, the IDE, iPhone and Android.
- **Computer-use banner**: the banner window is exactly the size of its bar, so a long label is no longer cut off.
- **Voice**: if your voice agent is deleted, Speak replies, Push to talk and Wake word stay off until you pick another agent; a wake phrase with control characters is refused."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_91: ChangelogEntry = ChangelogEntry {
    id: "2026-10-26-push-to-talk",
    date: "2026-10-26",
    title: "Push to talk on your voice device",
    summary: "Hold a shortcut anywhere on your voice device, speak, and let go: what you said goes to your agent as a plain message, and a small overlay shows it listening, thinking and speaking the reply.",
    body: r#"- **Hold to talk**: on the desktop picked as your voice device, with Push to talk on, hold the shortcut from Settings → Voice (Ctrl + Space by default) in any app, speak, and release. The words land in your chat with the voice agent; with Speak replies on, the answer is read aloud.
- **The overlay**: a capsule at the bottom of the screen under your pointer shows Listening, Heard, Thinking and Speaking, with Stop while a reply is read. Talking over a reply stops it.
- **Mute**: the tray gains Mute microphone; while it is on, the shortcut shows Microphone muted and the microphone never opens.
- **Never silent**: if the shortcut can't be held system-wide (another app has it, or the desktop has no global shortcuts), the tray item says it is unavailable, Settings → Voice says why, and it still works while an Exponential window is focused. On Wayland, KDE, GNOME 48+ and Hyprland ask you to confirm the shortcut once.
- **Mouse buttons**: Mouse button 4 and 5 work on Linux with X11 and on Windows; macOS and Wayland don't offer them.
- **Not sent**: if a message can't be sent, the overlay says so and the words wait in the agent's chat composer.
- **Windows**: speech recognition needs the Microsoft Visual C++ runtime; the voice device's Microphone row offers to install it when it is missing.
- **First use** downloads the speech recognition model (about 670 MB)."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_90: ChangelogEntry = ChangelogEntry {
    id: "2026-10-26-voice-german",
    date: "2026-10-26",
    title: "Speak replies in German and in your own voice",
    summary: "The IDE now speaks replies in English or German with one voice that runs on your GPU, cloned from your own clip or a built-in voice; without a usable GPU, replies are shown, not spoken.",
    body: r#"- **German and English**: the IDE reads your agent's replies aloud in the language you pick in Settings → Voice, with one voice for both.
- **Your own voice**: with a Voice file and its transcript set, the voice is cloned from that clip on your voice device; without one it uses a built-in voice. The file must be a local .wav of at most 10 MB, and nothing is uploaded.
- **Needs a GPU**: the voice runs on your desktop's GPU (NVIDIA on Linux, Apple Silicon on macOS, a Vulkan GPU on Windows). Without a usable GPU, replies in either language are shown, not spoken; this also ends English speaking on a desktop without one, and Settings → Voice says so next to each language.
- **One download on first use**: about 3.0 GB on Linux, 2.2 GB on macOS and 2.3 GB on Windows, checked before it is used; the Speak replies row shows the progress. The old English voice (about 350 MB) is removed.
- **Marked as AI**: every spoken reply carries an inaudible AI-content watermark."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_89: ChangelogEntry = ChangelogEntry {
    id: "2026-10-26-voice-tray",
    date: "2026-10-26",
    title: "The IDE in your system tray",
    summary: "The desktop you picked as your voice device now sits in the system tray: open the IDE and switch Speak replies, push to talk and the wake word from there, even with every window closed.",
    body: r#"- **Tray menu**: Open Exponential, Speak replies, Push to talk (with its shortcut) and Wake word (with its phrase), plus Voice settings… and Quit. Mute microphone joins once the IDE listens.
- **Only on your voice device**: the tray shows on the desktop picked in Settings → Voice and disappears when you pick another.
- **Stays running**: on Linux and Windows, closing the last window keeps the IDE in the tray so replies keep being spoken; clicking the tray icon or launching the IDE again brings a window back, and Quit in the tray menu ends it.
- **Linux**: the tray uses StatusNotifierItem, shown by KDE, most other desktops and GNOME with the AppIndicator extension."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_88: ChangelogEntry = ChangelogEntry {
    id: "2026-10-26-voice-language",
    date: "2026-10-26",
    title: "Settings → Voice: German and your own voice",
    summary: "Settings → Voice gains a Language row (English or Deutsch) and a Voice file with its transcript, so a reply can soon be spoken in German or in a voice cloned from your own clip.",
    body: r#"- **Language**: pick English or Deutsch for spoken replies. German is spoken on a desktop with a GPU; without one, German replies are shown, not spoken.
- **Your own voice**: enter the path of a short reference clip on your voice device and what it says. Nothing is uploaded, and there is no training: the German voice will clone it from that one clip.
- **How to make a good clip**: the new guide at exponential.at/skills/voice-reference-clip/SKILL.md walks through picking, cutting and transcribing it, and the consent rule.
- **Coming next**: the German voice and cloning arrive in the IDE in the next update; until then English keeps speaking as before."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_87: ChangelogEntry = ChangelogEntry {
    id: "2026-10-25-voice-settings",
    date: "2026-10-25",
    title: "Settings → Voice: one voice device, one agent, for you",
    summary: "Voice moved out of Device settings into its own Settings → Voice page: pick the desktop that speaks and listens for you and the agent it talks to, once for all your devices.",
    body: r#"- **One place**: Settings → Voice on web, the IDE, iPhone and Android holds your voice settings once for all your devices, instead of a Voice group per device.
- **Voice device**: pick the desktop that speaks for you; only that one reads replies aloud.
- **Agent**: pick the agent you talk to; with no device or no agent, every switch turns off.
- **Coming next**: push to talk, the tray and the wake word get their switches here as they ship.
- **Your old choice carries over**: if Speak replies was on for a desktop, that desktop and agent are already set."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_86: ChangelogEntry = ChangelogEntry {
    id: "2026-10-25-speak-replies",
    date: "2026-10-25",
    title: "Speak replies: your assistant answers out loud in the IDE",
    summary: "Pick the agent that speaks for you and switch on Speak replies in Settings → Voice: the IDE reads its replies aloud with a voice that runs on your machine.",
    body: r#"- **Settings → Voice**: pick your voice device (the desktop that speaks) and the agent you talk to, then switch on Speak replies; the same page on web, the IDE, iPhone and Android.
- **Spoken in the IDE**: each final reply of that agent is read aloud on your voice device, with a Speaking banner and Stop above the composer; code blocks and links are skipped, issue numbers are said the way people say them.
- **Local voice**: the voice (English or German) downloads once on first use, about 2.2 to 3 GB, and runs on your desktop's GPU; nothing you hear leaves your machine."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_85: ChangelogEntry = ChangelogEntry {
    id: "2026-10-25-release-train",
    date: "2026-10-25",
    title: "Release 2026-10-25: Apps keep data, read the team and act as you, with the train's fixes",
    summary: "This release ships app records, team data sources, typed actions with owner grants, app export and import and the new phone layout to web, the IDE, Android and TestFlight, plus the fixes the release review found: a grant no longer survives a new app version from someone who is not an owner, two edits to one record keep both changes, and a chat no longer jumps to the top when its agent resumes.",
    body: r#"- **Apps**: a new version or a restore by a member who is not a team owner starts with nothing granted, until an owner grants again; previewing an older version in the editor runs it with nothing granted; two people editing the same record at once keep both changes; an import with a NUL character in it lists the problem instead of failing.
- **Chats**: an agent picking up its instructions no longer moves its chat to the top of the list.
- **Assignees**: choosing Unassigned in an older app version also clears an agent assignee.
- **Phones**: on iPhone, New board on an empty board creates the board in the team you are looking at; on Android, a large app import no longer crashes when you switch away, and app grants arrive right after the update.
- **Store builds**: Android 0.14.70 and the IDE 0.14.78 are live; iOS 0.14.68 is in TestFlight."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_84: ChangelogEntry = ChangelogEntry {
    id: "2026-10-25-app-export",
    date: "2026-10-25",
    title: "Share an app as one file: export and import",
    summary: "Export any app as a .app.json file, with its records if you like, and import one in the New app dialog by pasting it or choosing the file; anything wrong with it is listed line by line before you import.",
    body: r#"- **Export**: an app's … menu, its editor and its settings page export it as one file: its name, icon and colour, the current version and, with Include records switched on, its records.
- **Import**: New app → Import… takes the file pasted or chosen; every problem shows under the field as the place in the file and what is wrong, and Import creates the app as version 1, noted Imported, with its records as yours.
- **Grants stay home**: an imported app starts with nothing granted; a team owner decides on its settings page.
- **Everywhere**: the web downloads the file, the IDE saves it, iPhone and Android share it."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_83: ChangelogEntry = ChangelogEntry {
    id: "2026-10-24-app-actions",
    date: "2026-10-24",
    title: "Apps act as you: every Exponential operation, granted per app",
    summary: "An app calls any Exponential operation as a typed function (exponential.issues.update, exponential.comments.create, exponential.sessions.send, …); its settings page lists what it uses and you decide which run without asking; the rest ask with the operation's own words.",
    body: r#"- **Typed actions**: every MCP operation is a host function an app may call, run as you; the package lists what it uses and nothing else is reachable.
- **Grants**: Settings → Apps → the app shows a Tools group with one switch per declared action; a granted action runs without the consent card, an ungranted one asks each time, worded for the operation ("Allow this surface to set issue status APP-5?"). Only a team owner grants, and a destructive operation (delete, merge, close, end, remove, trash) can never be granted: it always asks, for everyone.
- **Working hours**: v5 posts a logged day to its issue as a comment through the typed action.
- **Platforms**: the grants sync to the IDE, iOS and Android, whose hosts honour them the same way."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_82: ChangelogEntry = ChangelogEntry {
    id: "2026-10-24-phone-shell",
    date: "2026-10-24",
    title: "Phones: one bar for every page, a board menu in the Board tab, search in your team",
    summary: "The phone bar is now Board · Chats · Apps · Team and you can slide a finger across it; the Board tab shows your board and opens a menu of the team's boards; every page has the same big title with search and inbox; each settings row opens its own page; search only looks in the active team and keeps up with your typing.",
    body: r#"- **Bottom bar**: Board · Chats · Apps · Team on iPhone, Android and the mobile web. Labels are no longer cut off, and you can slide a finger across the bar: the highlight follows it (Liquid Glass on iOS 26) and lifting picks the tab. Devices moved to a row on the Team page; Apps has its own tab.
- **Boards**: the Board tab shows the board you are on. Tap it again on the board and the bar turns into a menu of every board in the team, with New board at the end. The board pill at the top of the board is gone.
- **Headers**: Board, Chats, Apps, Team, Devices and Agent all have the same big title with round search and inbox buttons; the inbox shows a dot while something is unread.
- **Settings**: each row on the Team page opens its own page instead of one long page of every section, and iPhone, Android and the mobile web show the same rows to the same people.
- **Search**: searches the active team only, and typing no longer stutters on iPhone or Android."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_81: ChangelogEntry = ChangelogEntry {
    id: "2026-10-24-fast-chats",
    date: "2026-10-24",
    title: "Long chats open instantly, and the Chats list comes to the IDE and the web",
    summary: "Long chats open in a fraction of a second on every platform and stay light while open; the web loads only what you look at, and the IDE and wide web get the same Chats list as phones.",
    body: r#"- **Fast chats**: a chat shows its newest 100 messages and opens at once, however long it is; Load earlier above them brings the next 100 and keeps your place. An open chat no longer works in the background, so long agent chats stop stuttering and Android no longer runs out of memory on them.
- **Web**: the Chats list loads without downloading any transcript, and a chat loads only its newest messages when you open it, so the first load is much lighter.
- **Chats list**: the IDE and the web on wide screens show the same Chats list as phones: agent bubbles, filter chips and one row per chat with its last message, time and unread count.
- **Jump to bottom**: the jump button shows as soon as you scroll up in any chat, phones included, and takes you back to the newest message.
- **Working**: an agent chat ends on the same Working line as a session while the agent works."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_80: ChangelogEntry = ChangelogEntry {
    id: "2026-10-24-agents-as-themselves",
    date: "2026-10-24",
    title: "Agents act as themselves, stay in their team and take assigned issues",
    summary: "Agents now show under their own name and mark in an issue's activity and comments, work only inside their own team, can be assigned issues, and their chat says when its instructions changed.",
    body: r#"- **Agents as themselves**: what an agent does reads under its own name and mark: "Triage changed status to In Review", its comments, the issues it files and the notifications they send.
- **Assign to agents**: the assignee picker lists the team's agents after its members; assigning one nudges your chat with that agent and emits the new `issue.assigned` event for triggers.
- **Instructions changed**: after you edit an agent's instructions its chat shows a banner with Start new conversation; a new conversation restarts the agent so it runs on the new instructions.
- **Team boundary**: an agent and everything it starts work only inside the agent's team, on a key that reaches no other team."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_79: ChangelogEntry = ChangelogEntry {
    id: "2026-10-24-app-sources",
    date: "2026-10-24",
    title: "Apps read the team: boards, members, sessions, comments and files",
    summary: "An app binds exp:boards, exp:members, exp:sessions, exp:comments and exp:attachments beside a richer exp:issues, the same rows on every platform; the Working hours app shows a teammate's month and suggests your issues.",
    body: r#"- **Sources**: exp:issues now filters by board, status, priority, assignee (or me) and a search, sorts by list order or time; exp:boards, exp:members (with the viewer), exp:sessions, exp:comments and exp:attachments join it. One shared fixture pins the derivation on web, desktop, iOS and Android.
- **Options**: issue, board and member rows carry value and label, so an app binds them straight into a Select or a ChipInput.
- **Working hours**: v4 picks a teammate's month through the member picker and suggests your assigned issues when you log a day.
- **Catalog**: the apps catalog describes every source with its query and value, so the editor session binds them without guessing."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_78: ChangelogEntry = ChangelogEntry {
    id: "2026-10-24-app-records",
    date: "2026-10-24",
    title: "Apps keep their own data: records",
    summary: "An app declares record kinds in its manifest, reads them live through exp:records and writes them without a consent card; agents fill them through the apps MCP noun.",
    body: r#"- **Records**: an app's manifest declares its kinds with a small JSON schema; the server validates every write, every client syncs the rows, and the editor's preview shows them live.
- **Bindings**: exp:records?kind=... filters, sorts, sums and lays out a month; the new bind action re-follows a path from a button, so a month switcher is one action.
- **Agents**: exponential_apps gained records_list, records_upsert and records_delete, so an agent or another app can fill an app's data.
- **Quota**: Free teams keep 1,000 records, Team plans 25,000, one record at most 16 KB; the app's settings page shows the count.
- **Working hours**: the demo app that replaces a spreadsheet: a month view with a switcher, hours and notes per day, built through the editor and seeded as the Apps pictures."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_77: ChangelogEntry = ChangelogEntry {
    id: "2026-10-24-release-train",
    date: "2026-10-24",
    title: "Release 2026-10-24: Chats on every platform, with the train's fixes",
    summary: "This release ships Chats, the new phone layout, agent compact and new conversation, live previews and the Apps cleanup to web, the IDE, Android and TestFlight, plus the fixes the release review found: a chat's menu offers Delete only to who may delete it, a team switch on phones moves the board along, an agent's rename reaches its chats, and a moved agent's chats stay readable for the team.",
    body: r#"- **Chats**: the menu offers Stop and delete or Delete only to the chat's starter or a team owner; everyone else who can steer the chat gets Stop. In the IDE a preview or tool card posted before the loaded part of the chat sits at the top instead of under the newest reply, and deleting a chat closes its child tabs too.
- **Phones**: switching team on Android moves the Board tab to that team's board, so a new issue files into the team you are looking at; the inbox dot counts the active team only; the agent chat's menu shows Agent settings for owners. On iPhone, opening an issue from a push or link switches to its team, a team without boards shows an empty board instead of the previous team's, and an inbox push opens the team it belongs to.
- **Agents**: renaming an agent renames its chats (a chat you named yourself keeps its name); an agent moved to another device keeps its chats readable for the team; a stop on an idle chat no longer says the device missed it; a newer plan no longer replaces a waiting plan the coding engine itself asked.
- **Web**: a brand-new chat waits for its conversation to arrive instead of flashing Untitled.
- **Store builds**: Android 0.14.69 and the IDE 0.14.77 are live; iOS 0.14.67 is in TestFlight."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_76: ChangelogEntry = ChangelogEntry {
    id: "2026-10-24-chats",
    date: "2026-10-24",
    title: "Chats: a WhatsApp-like phone app, stop and delete from the list, agents that compact and start over, and live previews in the chat",
    summary: "One name, Chats, everywhere. Phones get a new bottom bar, a chat list with agent bubbles, chat bubbles and a Team tab; every platform can stop or delete a chat from its row, compact an agent or start it fresh, and agents can draw live previews right into the chat.",
    body: r#"- **Chats**: chats are called chats on every platform. On phones the bottom bar is Board · Devices · Chats · Team, and the Chats tab lists your active team's chats like a messenger: agents as bubbles on top (a ring when they need you or wrote something new), filter chips, and one row per chat with its last message, time and unread count.
- **Stop and delete**: right-click a chat (long-press on phones) to Stop it or Stop and delete it; an ended chat offers Delete. The Stop button in a chat's header now ends the chat, and a stop the device never received says so.
- **Agents**: Compact conversation and New conversation in an agent chat's menu, or type `/compact` and `/new`; both leave a marker in the chat.
- **Live previews**: agents can draw an interactive preview (charts, stats, buttons) straight into the chat, and it animates in as it arrives.
- **Plans**: a waiting plan always shows in the chat with its buttons, and a newer plan replaces the waiting one.
- **Phones**: one active team at a time, switched on the Team tab, which also holds the settings; My issues and Drafts are chips on the board, and the inbox has its own page.
- **Triggers**: agents can wake every 5, 10, 15, 20 or 30 minutes; hourly and shorter schedules no longer show a time zone, and the minute and hour lists scroll."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_75: ChangelogEntry = ChangelogEntry {
    id: "2026-10-24-no-built-in-apps",
    date: "2026-10-24",
    title: "Apps lists only your team's apps",
    summary: "The built-in Devices app is gone: Apps, the sidebar's Apps group and the IDE rail list only the apps your team makes.",
    body: r#"- **Apps**: Apps lists only your team's apps; the built-in Devices app is gone. A team without apps sees the empty list. The Devices page stays where it was."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_74: ChangelogEntry = ChangelogEntry {
    id: "2026-10-23-conversations-on-every-client",
    date: "2026-10-23",
    title: "Every app reads chats through conversations, and actions are retired",
    summary: "Web, the IDE, iOS and Android now load a chat's messages through its conversation and stop syncing the retired actions, ready for the server cleanup that follows.",
    body: r#"- **Chats**: messages load through their conversation on every platform, so direct messages and channels can follow without another app update.
- **Actions**: the apps no longer sync actions (prompts replaced them); an action pinned in the sidebar disappears.
- **Devices**: moving a session to another device takes effect at once; the Moving to pin and its cancel are gone.
- **Session cards**: the old caption line under a session's name is gone."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_73: ChangelogEntry = ChangelogEntry {
    id: "2026-10-23-threads-follow-ups",
    date: "2026-10-23",
    title: "Chats: the Conversation tab on every chat, filed issues stay where they are, and pickup after an update",
    summary: "Every chat's strip shows Conversation again, which on a one-session chat is that session's own work; an issue a session files keeps its status until a session takes it up; a session whose device updated itself under it picks up its waiting message; and the pull request tools find an issue's own pull request.",
    body: r#"- **Conversation tab**: every chat's strip starts with Conversation. On a chat with one session it is that session's work with its composer; the first child session turns it into the chat's conversation as before. On web, the IDE and Android; on iPhone in the TestFlight build.
- **Filed issues**: an issue a session files is linked to its chat but keeps its status. It moves to In Progress only when a session takes it up: a start, a forward, a link or your message into the session that holds it.
- **Pickup after an update**: a chat whose desktop app or daemon updated itself mid-turn picks up its waiting message instead of sitting idle with it.
- **Pull request tools**: an issue's pull request resolves to the one opened by the session that holds the issue, so the MCP pr tools no longer refuse a choice they can make."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_72: ChangelogEntry = ChangelogEntry {
    id: "2026-10-23-release-train",
    date: "2026-10-23",
    title: "Release 2026-10-23: the Dock, Apps and the inline pickers on every platform, with the train's fixes",
    summary: "This release ships the Dock, the Apps editor, the inline pickers and the Exponential UI layout components to web, the IDE, Android and TestFlight, plus the fixes the release review found: a refused launch ends its chat, a closed Dock sheet stays closed, editor sessions stay out of issue chats, and the app host's private-range filter covers CGNAT and the IPv6 forms that embed an IPv4.",
    body: r#"- **Chats**: a chat whose launch was refused ends instead of waiting idle and nudging its device every minute; a message to an ended chat still resumes the same session.
- **The Dock**: a sheet you closed stays closed when its card comes back later (the Tasks sheet no longer reopens on the next run's first todo); on phones the transcript keeps its room above the composer. Android's Connection lost banner has its Reconnect button.
- **Apps**: an app survives its creator leaving the team (ownership passes to the owners), a trashed app's slug can be reused, and a version written from the editor session names its author. An app editor session no longer shows up as an issue chat or in the IDE's Running list.
- **App host**: the private-range URL filter also denies carrier-grade NAT (100.64/10) and the IPv4-compatible, NAT64 and 6to4 IPv6 forms, and the web renderers re-check a redirect's target before reading it.
- **Store builds**: Android 0.14.68 and the IDE 0.14.76 are live; iOS 0.14.66 is in TestFlight."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_71: ChangelogEntry = ChangelogEntry {
    id: "2026-10-23-exponential-ui-ergonomics",
    date: "2026-10-23",
    title: "Apps: live counts and icons, six layout components, and better defaults",
    summary: "App packages bind a count, an icon, a tone or a selection to their data, build screens from Page, Toolbar, SplitView, FieldGroup, FormActions and StatTile, and get centred control rows and the Section's own spacing without tuning.",
    body: r#"- **Live data props**: a Section count, a row's icon, chevron and selection, a chip's tone, an image's alt text, a slider's range and more now take a binding, so an app's counts and states follow its data.
- **Layout components**: Page, Toolbar, SplitView (list and detail, one at a time on phones), FieldGroup, FormActions and StatTile join the catalog, drawn from the existing parts on every platform.
- **Better defaults**: a horizontal Stack centres its controls unless told otherwise, a Section keeps one small gap under its band, and the built-in Devices app shows its device count in the band.
- **Agents**: the catalog prompt names the layout components, asks for one primary button per screen and for List rows instead of Markdown bullets."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_70: ChangelogEntry = ChangelogEntry {
    id: "2026-10-22-exponential-apps",
    date: "2026-10-22",
    title: "Exponential apps: build small apps with the editor session, previewed live and kept in versions",
    summary: "A team's Apps are declarative Exponential UI packages rendered inside every client; the editor shows your chat with the app's own session beside a live preview, every published package is a version you can view and restore, and agents publish apps over the new exponential_apps tool.",
    body: r#"- **Apps**: the sidebar gains an Apps section drawn like Agents and Boards, the built-in Devices app first; the plus names a new app and opens the editor, the hover gear opens its settings page under Settings → Apps. Phones keep the Apps list behind the Chats header button.
- **The editor**: your chat with the app's editor session sits beside the live preview; the first message starts the session on your device, leaving the editor ends it, the next message continues it. Phones switch between Chat, Preview and Versions.
- **Versions**: every package the session publishes is a version with a note; open Versions to preview an older one and restore it as the new head. No git involved.
- **MCP**: the sixteenth tool, exponential_apps, lists, reads, publishes and deletes apps and hands an agent the catalog of components, bindings and host functions a package may use.
- **SDK**: the Exponential UI package API is named for apps (AppPackage, createAppHost); the dev-only Devices template route is gone, the Devices package is the built-in app."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_69: ChangelogEntry = ChangelogEntry {
    id: "2026-10-22-the-dock",
    date: "2026-10-22",
    title: "The Dock: one scroll, floating cards above the composer, and plans that open as a sheet",
    summary: "A session's transcript is the one scroll again; what waits on you (a plan, a question, the task queue, queued messages, a usage wall) floats above the composer as cards that pile like toasts, and a plan opens as a bottom sheet you can scroll, with Yes and No, keep planning in its footer; the composer is one row on every platform.",
    body: r#"- **One scroll**: the transcript runs from the header to the bottom edge; nothing splits the session view into panes any more, and the plan is never cut off below the window.
- **The Dock**: a plan, a question, the suggested tasks, the task queue, the queued messages and the status banners (offline, connection lost, usage wall, compacting, rate limit) are floating cards above the composer; several pile like the toasts and fan out on hover or tap; the composer stays put. Suggested tasks open as a sheet with Start and a small menu per task.
- **One gray**: every card, the composer and the sheets wear the same opaque card tone on every platform.
- **Plans open as a sheet**: a tap (or a plan arriving while you watch) opens a bottom sheet with the plan, one page per question, and the decision in its footer: No, keep planning (with your feedback) or Yes (its menu starts with a fresh context).
- **One composer row**: the + menu is the only tool; the device glyph, the model pin and Plan sit in the card and the usage ring beside Send, on web, the IDE and the phones alike.
- **Exponential UI**: DockCard joins the catalog as a one-row card that opens its children in a bottom sheet with a pinned footer."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_68: ChangelogEntry = ChangelogEntry {
    id: "2026-10-22-threads-survive-a-quit",
    date: "2026-10-22",
    title: "A chat survives an app quit, and a message to an ended chat resumes it",
    summary: "Quitting the desktop app or losing a chat's process no longer ends the chat: it waits, and your next message resumes the same session with its context. A chat you ended on purpose resumes the same way instead of starting a copy.",
    body: r#"- **Chats survive their process**: a chat's own session goes idle when the app quits, the daemon stops or the agent crashes, exactly like an agent's conversation; only End or the agent's own close ends it. Sub-sessions still end with their process and report to their parent.
- **Resume, not copy**: a message to an ended chat resumes that same session (its branch, title, issues and context) instead of starting a one-turn copy that ended after its reply, left your answer unread and showed an identically named session waiting forever.
- **Desktop quit**: ⌘Q suspends the sessions it hosts the way the daemon already did on stop; their worktrees stay where the agent left them for the resume."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_67: ChangelogEntry = ChangelogEntry {
    id: "2026-10-22-new-session-system",
    date: "2026-10-22",
    title: "Release 2026-10-22: the new session system, agents with their own conversations, prompts instead of actions, and 15 MCP tools",
    summary: "Every chat is one session that works itself and is woken by messages; agents are definitions that run as a conversation per member with server-fired triggers and an events stream; prompts replace actions in the / menu and Settings; the MCP surface is 15 noun tools with one runbook; devices re-claim their sessions after a restart and clean up their worktrees.",
    body: r#"- **A chat is its session**: the root works the task itself, no dispatcher; children are started only when the work calls for them, every child transition lands in the parent as a waking message, and a one-minute watchdog flags a session that stalls. The plan card asks one question at a time, with a stepper.
- **Agents**: an agent is a definition (name, icon, instructions, device, model) and runs as its own conversation per member; triggers fire from the server on a schedule or on team events, and the Agents page shows the Events stream. Message an agent from the Home composer's + menu; the reply opens in your DM with it.
- **Prompts replace actions**: a prompt is a name, an icon and a body; it lives in the / menu of every composer and under Settings → Prompts. Inputs, picks and per-action triggers are gone (triggers belong to agents). Existing actions were converted.
- **15 MCP tools**: one tool per noun (issues, comments, sessions, pr, ...) taking an op, plus sessions_send and guide_write; one runbook under 6 KB written around the bus (end your turn, you are woken by messages). An op you lack errors instead of vanishing.
- **Devices**: a restarted daemon or IDE re-claims every session its dead process left behind and continues a turn that was cut mid-way; a session's worktree is removed when it ends (uncommitted work becomes a WIP commit on an exp/leftover branch); repo-less runs are confined to their scratch folder; the dispatcher checkout and the handoff package are gone.
- **Phones**: Android and iPhone follow with the same screens (chats, agents with DMs, Events, Settings → Prompts, prompts in the / menus). The iPhone build you have keeps working until the new one is live; the Android update is required."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_66: ChangelogEntry = ChangelogEntry {
    id: "2026-10-21-release-train-pre-cleanup",
    date: "2026-10-21",
    title: "Release 2026-10-21: a faster iPhone app, moves that clean up after themselves, an unlink tool for pull requests, and the review fixes",
    summary: "The iPhone app stops syncing while idle and does far less work per keystroke, a moved session's source cleans up its worktree once the target has restored it, agents can detach a mislinked issue from a pull request, and the release review hardened computer use and the move flow.",
    body: r#"- **iPhone, faster**: the idle sync drumbeat is gone, lists, the session view and the editors do far less work per keystroke and per sync tick, and the Chats title sits in the sticky bar like every other tab.
- **Moves clean up**: the source device keeps a moved session's worktree and branch until the target reports the restore, then removes them; a move keeps its index, drops the unpacked package on any outcome and consumes owed messages once.
- **Unlink from a pull request**: the exponential_pr_unlink tool detaches one mislinked issue from a pull request; the issue's status stays as is and the chat keeps the issue.
- **Android capture lanes** bundle the Exponential UI FFI, so the plan card's Preview renders in the store and gallery shots.
- **Review fixes**: the computer-use Esc abort is answered only by your next message, never by a turn the agent opens itself, the X11 backend keeps an Escape on a keymap without one and reads back wheel releases, the Windows hook start no longer waits forever, a week-old package no longer expires a move you just requested, a restore marker from a later move no longer deletes the first source's recovery copy, a moved package with staged changes still restores on a device that has not updated yet, a board that is still syncing no longer flashes the "Syncing team" banner on iPhone, and a renamed status reaches the #EXP chips at once."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_65: ChangelogEntry = ChangelogEntry {
    id: "2026-10-19-computer-use-foreground",
    date: "2026-10-19",
    title: "Computer use works in the foreground, with your input held and Esc to take it back",
    summary: "An agent now drives the screen the way you would, in front of you: while it works your keyboard and mouse are held, a banner says so, and Esc hands them back and stops the turn. The background mode and its second pointer are gone.",
    body: r#"- **Foreground only**: the agent moves the real pointer and types on the real keyboard, one display at a time, the same way on Linux (X11), macOS and Windows.
- **Your input is held**: while a session drives, your keys and clicks reach no window, and the banner at the bottom of the screen names the session.
- **Esc takes it back**: Esc releases your input at once, stops the session's turn and tells the agent; your next message lets it continue.
- **Gone**: the background mode, the second pointer on X11, the agent cursor overlay and the linked driver. A Wayland session says so in the device doctor; sign in with the X11 session to use it."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_64: ChangelogEntry = ChangelogEntry {
    id: "2026-10-19-release-train-pre-cleanup",
    date: "2026-10-19",
    title: "Release 2026-10-19: sessions with real names, the Ask dock and plan card, moving a session between devices, and the review fixes",
    summary: "Every session carries a real name on every device, a waiting question or plan takes the composer's place, a running session moves to another of your devices with its worktree, quick replies sit above the composer, and the release review fixed what those changes left open on older apps.",
    body: r#"- **Sessions name themselves**: every session, tab and row shows a real name instead of "Session 2", and a chat's dispatcher groups related issues into one session, on web, IDE, iPhone and Android.
- **Ask dock and plan card**: a waiting question or plan sits where the composer was, several stack up and open one at a time, and a plan reads as one rich card with pictures, choice questions and an inline Exponential UI surface, answered in the card on every platform.
- **Move a session**: the Device pin in a session's options moves a running session, with its worktree and conversation, to another of your online devices; the source keeps its worktree and branch as the recovery point until the move is fully restored.
- **Quick replies**: short answers the agent suggests sit above the composer and send with one tap.
- **Chats**: chat rows drop the private lock and the merged word, the Chats tab carries the live dot, the Inbox tab shows a dot while you have drafts on phones, and the session page lives inside its chat with one Stop in the header that hands queued messages back to the composer.
- **Issues and pull requests**: follow-up work moves an issue back to In Progress and its end returns it to In Review, issue-targeted PR tools resolve to the issue's own PR, and a Guide remove reaches the caller's subtree.
- **Accounts**: switching accounts keeps the model, shows itself in the session, and names accounts by email.
- **Review fixes**: a move keeps the source's worktree and branch until the target has restored it, a re-targeted or cancelled move never loses the uploaded package, a plan approved with a fresh context starts fresh even after the daemon restarted, a refused Stop puts the queued text back exactly once, the session transcript on iPhone shows the agent's own plan and question cards, a plan card's links and media open nothing, moving to a device on an older build is refused with an update note on every platform, and an agent on an older desktop build asks inline instead of posting a card it could never see answered."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_63: ChangelogEntry = ChangelogEntry {
    id: "2026-10-19-cli-cargo-target-gc",
    date: "2026-10-19",
    title: "Command line devices keep the shared build cache bounded",
    summary: "Devices running only the exponential command line daemon now trim a repository's shared Rust build cache once it grows past 20 GiB, like the desktop app already does.",
    body: r#"- **Same rule as the desktop**: once a repository's shared cargo build cache passes 20 GiB, build units untouched for three days are evicted, plus examples and incremental data.
- **Safe while you build**: a running build keeps its profile untouched, built binaries are never removed, and each repository is checked at most once an hour."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_62: ChangelogEntry = ChangelogEntry {
    id: "2026-10-18-follow-up-in-progress",
    date: "2026-10-18",
    title: "Follow-up work moves an issue back to In Progress",
    summary: "When a session starts follow-up work on an issue in review, the issue moves back to In Progress, and returns to In Review once the work ends with its pull request still open.",
    body: r#"- **Back to In Progress**: a new sub-session, or a message to a working sub-session, in a chat whose pull request is open moves its In Review issues back to In Progress.
- **Back to In Review**: once no session in the chat is still working and the pull request is still open, the issue returns to In Review on its own.
- **Your status wins**: an issue you set by hand is never moved, and a status you change while the work runs stays where you put it.
- **Same switch**: a team that turned off the pull request opened automation gets neither move."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_61: ChangelogEntry = ChangelogEntry {
    id: "2026-10-17-quick-replies",
    date: "2026-10-17",
    title: "Quick replies above the composer",
    summary: "When an agent finishes a step it can offer its likely next messages as one-tap replies above the composer; tap one to send it, the others stay.",
    body: r#"- **One tap instead of typing**: an agent offers a few likely next messages, like "Raise the version numbers" or "Open the PR", as small buttons right above the composer of the session or chat.
- **Sends at once**: a tap sends that reply as your next message, even while the agent is still working; the other replies stay, so you can queue another right away.
- **Stays until replaced**: the replies stay across turns until the agent offers new ones; the × dismisses them.
- **Everywhere**: the same row on the web, the desktop app, iOS and Android."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_60: ChangelogEntry = ChangelogEntry {
    id: "2026-10-17-custom-plan-mode",
    date: "2026-10-17",
    title: "Plans you can see and shape",
    summary: "A plan now arrives as a visual card with pictures of the proposed UI, choice questions and a live preview, and you answer it in the card on every device.",
    body: r#"- **Visual plans**: a session in plan mode presents its plan with screenshots and design drafts inline, instead of a wall of text with a bare yes or no.
- **Choices, not just approval**: the plan asks what it needs to know as single or multiple choice, as text options or picture tiles, with a free-text answer where it fits; Yes waits until every question is answered, No keeps planning with your note.
- **Live preview**: an agent can draw the proposed screen itself as an Exponential UI surface inside the card; what you set in it travels back with your answer.
- **Rich questions anywhere**: outside a plan, an agent can ask one question the same way, with pictures and several picks.
- **Same on every device**: the card, the tiles and the answers look and work the same on web, iOS, Android and the desktop app, and a session cannot open a pull request before its plan is approved."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_59: ChangelogEntry = ChangelogEntry {
    id: "2026-10-17-move-session-device",
    date: "2026-10-17",
    title: "Move a session to another device",
    summary: "A running session moves to another of your devices with its worktree and conversation, and continuing or stopping a session no longer loses its place.",
    body: r#"- **Move to device**: the Device pin in a session's options moves it to another online device that can run its agent. It moves after its current turn, taking its worktree, unpushed commits and conversation along; logins stay on each device, and the session keeps the same account when the other device has it.
- **Moving…**: while a move waits, the pin reads "Moving to Studio…" with the other device's name; pick the current device again to cancel.
- **Continue where it ended**: a message to an ended sub-session continues it next to the original, on the same branch with the same issues, instead of starting over from the chat.
- **Stop always frees a session**: a session whose device went away no longer stays busy forever; Stop sets it idle, and its account shows in the session list."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_58: ChangelogEntry = ChangelogEntry {
    id: "2026-10-17-ask-dock",
    date: "2026-10-17",
    title: "Questions and plans take the composer's place",
    summary: "A waiting question or plan replaces the composer in a session and a chat alike, several stack up and open one at a time, and every plan offers the same three answers.",
    body: r#"- **One place to answer**: a question or plan waiting on you now sits where the composer was, in a session and in a chat alike, so a chat with one waiting card looks exactly like the session that asked.
- **Several at once**: when sub-sessions wait on you together, their cards stack above each other with the plan's first line and the session that asked; tap one to open it in place, answer it, or go back to the stack with the arrow.
- **Long plans**: a plan never stretches the conversation any more; it scrolls inside its card.
- **The same plan answers everywhere**: Yes, Yes and start with a fresh context, or No, keep planning with a note, from a chat as well as a session, on every device."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_57: ChangelogEntry = ChangelogEntry {
    id: "2026-10-17-session-names-grouped-work",
    date: "2026-10-17",
    title: "Sessions name themselves, and the dispatcher groups the work",
    summary: "Every session has a real name, never \"Session 2\", and a chat's dispatcher groups related issues into one session.",
    body: r##"- **Session names**: every session, tab and row shows a real name: the one it was started with, else the name the agent gives its own conversation, else its issues ("#EXP-12 Login fails on Safari + 1"), else its action, else the first line of its request. "Session 2" is gone everywhere.
- **Grouped work**: a chat's dispatcher hands related or dependent issues to ONE session and independent ones to separate sessions, and names each one. A newly linked issue goes to the session already doing related work, or to a new one.
- **Pull requests**: a session's pull request closes exactly the issues handed to it.
- **Agents**: a team agent that was running when its device went away starts again when the device comes back."##,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_56: ChangelogEntry = ChangelogEntry {
    id: "2026-10-17-threads-live-dot",
    date: "2026-10-17",
    title: "Chats: the live dot on the phone",
    summary: "On the phone the running-session dot sits on Chats, not the chat launcher.",
    body: r#"- **Chats dot**: on Android, iOS and the mobile web the green running-session dot now sits on the Chats tab, like the sidebar on web and desktop; the chat launcher no longer wears one."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_55: ChangelogEntry = ChangelogEntry {
    id: "2026-10-17-account-switch-keeps-model",
    date: "2026-10-17",
    title: "Account switching keeps your model and shows itself",
    summary: "Switching a session to another account, by hand or by auto-rotate, keeps the model you picked, and every device shows the switch while it happens.",
    body: r#"- **Model stays put**: a model you pick with /model stays when the session moves to another account, by hand or by auto-rotate, instead of falling back to the one the session started on.
- **You see the switch**: while auto-rotate checks your other accounts, the session reads "Checking other accounts…"; while it moves, its card spins with "Switching to you@example.com…".
- **Emails only**: the note a rotated session starts with names accounts by email, never an internal name.
- **No needless pushes**: a usage limit the device rotates past no longer notifies you."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_54: ChangelogEntry = ChangelogEntry {
    id: "2026-10-17-thread-header-one-composer",
    date: "2026-10-17",
    title: "Chats: a header that never scrolls, one composer, and options mid-session",
    summary: "A chat header that never scrolls, one composer, and options that change mid-session.",
    body: r#"- **Chat header**: nothing scrolls any more. "+" and Conversation sit on the left, Guide on the right, and issues then sessions fill the middle, shortening to identifiers and folding into "+N" when space runs out. Sub-issues fold under their parent issue and deeper sessions under their top-level session; click a folded chip to open its tree.
- **Link an issue**: the "+" left of Conversation offers Link an issue and New issue on every device; linking posts "Link #IDENT" so the chat hands it to the right session.
- **The chat is its dispatcher**: no extra session chip or card for it, and a sub-session's question or plan appears in the chat's conversation, answered right there.
- **One composer**: the chat, a session and a new start share one composer, "Type / for commands", with image, file, # and emoji in the box and the model, Plan and usage under it.
- **Options mid-session**: plan mode switches at once; effort, ultracode, computer use and MCP servers apply from the next message, in the same session.
- **Issue status**: linking an issue moves it to In progress; a pull request moves only its own session's issues to In review and, once merged into the default branch, to Done; a parent issue waits for its linked sub-issues."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_53: ChangelogEntry = ChangelogEntry {
    id: "2026-10-16-release-train-trace-queue",
    date: "2026-10-16",
    title: "Release 2026-10-16: the transcript as trace lines, the Queue, and the review fixes",
    summary: "A session's work reads as one trace line per step with its output as a code block, the bottom of a session shows what is left to do and what is done, /btw works on web, Android gains Auto-rotate accounts, and the release review kept chat renames working on older apps.",
    body: r#"- **Trace transcript**: every step in a session is one line, "Ran bun test", "Thought for 5s", "Ran the Explore agent" with its duration, shimmering while it runs and red when it failed; a command's output opens under its line as a code block with a copy button, coloured like its terminal output.
- **Failed tests**: a command whose output is a failing test run reads as its result, "Failed: 1 of 12 tests", instead of the command.
- **The Queue**: the bottom of a session shows what is left to do and what is done as two folds, the running work first, with a background task's elapsed time ticking.
- **Issue activity**: event lines on an issue use the same trace line, with the time on the right.
- **Review fixes**: /btw on web asks its side question as a short fork instead of sending it to the session, and a /btw fork can no longer change issues or pull requests; the chat's model switch is off once the chat ended on iPhone; Android gains the Auto-rotate accounts toggle; parallel tool calls read as running until each one settles; a sub-session's report lands exactly once; a shared chat is not marked unread for everyone the moment this release lands; and renaming a chat keeps working from Android 0.14.61 and the desktop 0.14.68 until they update."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_52: ChangelogEntry = ChangelogEntry {
    id: "2026-10-15-session-tree-talk",
    date: "2026-10-15",
    title: "Sessions talk back: reports, suggestions, live status and /btw",
    summary: "A sub-session's end lands as a report in its parent's conversation, agents propose follow-ups you start with one tap, every running session shows what it is doing right now, unread chats stand out and /btw asks a side question without interrupting.",
    body: r#"- **Reports**: when a sub-session ends, a Report line in its parent's conversation opens it, and the parent picks the summary up as its next turn.
- **Suggestions**: an agent can propose follow-up tasks as one card. Start one as a sub-session, do it in the same session, file it as an issue or dismiss it, or start them all at once.
- **Live status**: a running session's card shows its current step under the name, and sub-sessions nest under their chat in the Chats list.
- **Unread**: a chat with agent messages you have not read yet shows its title in bold, on every device.
- **/btw**: ask a running claude session a side question; the answer comes from a short fork and the session keeps working."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_51: ChangelogEntry = ChangelogEntry {
    id: "2026-10-15-thread-dispatcher",
    date: "2026-10-15",
    title: "Chats hand work to their own sessions",
    summary: "A chat now runs a small dispatcher on the chat model (Haiku by default): it answers quick questions itself and starts a session for real work, with the same reply box and model switch as a session. Every model pick is explicit.",
    body: r#"- **Chats**: starting a chat or a new agent runs a dispatcher on the chat model (agents created before this release keep running on their own model). Quick questions get answered in the chat, real work starts its own session with your model, effort and plan mode, and the dispatcher reports back in a line or two.
- **Reply box**: the chat and agent channel use the session's reply box on every device, with the model switch, the context ring, slash commands and Stop.
- **Chat model**: device settings gain a Chat model under Model for each agent, Haiku for Claude by default.
- **Models**: every model picker lists Fable, Opus, Sonnet and Haiku (Codex its three models) with no Default entry. Saved CLI defaults become Fable for the model and Opus for subagents."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_50: ChangelogEntry = ChangelogEntry {
    id: "2026-10-15-compat-cleanup",
    date: "2026-10-15",
    title: "Older apps and older servers retired",
    summary: "This release drops the server's compatibility paths for app builds older than the ones in the stores and on the desktop fleet, and every app now expects a server from the same release.",
    body: r#"- **Update your apps**: the oldest builds this server speaks to are iPhone 0.14.59, Android 0.14.61 and the desktop app or CLI 0.14.68. Older builds should update now; the update screen follows when the floors move.
- **Self-hosting**: upgrade the server before the apps, since new apps no longer work against an older server, and set the `CLIENT_MIN_VERSION_*` floors to the builds your users run (see `selfhost/.env.example`)."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_49: ChangelogEntry = ChangelogEntry {
    id: "2026-10-15-release-train-described-options",
    date: "2026-10-15",
    title: "Release 2026-10-15: described options everywhere, the phone dawn, and the review fixes",
    summary: "An agent's question options can carry a short description on web, IDE, iPhone and Android, Home on phones puts the composer on the dawn, a walled session switches accounts again, and the release review fixed sending from Safari and chat renames on older apps.",
    body: r#"- **Described options**: when an agent asks a question, each option can carry a short description under its label, on every device. Older phones and desktops still see the plain labels.
- **Phones**: Home puts the composer on the dawn at the bottom, and the floating reply box no longer folds away when you tap Send in Safari.
- **IDE**: New agent opens the Settings page like on web, animations repaint only on their own step, a chat never carries the Inbox beside it and pictures in chat messages load.
- **Accounts**: a session that hits its usage limit can switch to another signed-in account from its wall on every device, and switching on its own now also covers chats without a repository.
- **Members**: adding a person without an invite and inviting them at the same time no longer fails on the invite side.
- **Sign-in**: a personal API key the server rejects answers with a plain sign-in error instead of a server failure.
- **Older apps**: renaming a chat by hand keeps working from Android 0.14.61 and the desktop 0.14.69 until they update."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_48: ChangelogEntry = ChangelogEntry {
    id: "2026-10-15-add-without-inviting",
    date: "2026-10-15",
    title: "Add a teammate without inviting them",
    summary: "Settings → Members puts a person on the team by name and email without sending a link: assignable and mentionable right away, no seat, no mail, invited whenever you choose.",
    body: r#"- **Add without inviting**: next to Send invite, Members gains a button that adds the person to the team without mailing them. They can be assigned issues and mentioned at once, cost no seat and get no mail. The row reads Not invited until you use Send invite on it, and signing in or accepting that invite makes the account theirs.
- **Agents**: the exponential_members_add tool does the same, and exponential_members_list says which members have no account yet."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_47: ChangelogEntry = ChangelogEntry {
    id: "2026-10-14-threads-consistency",
    date: "2026-10-14",
    title: "Chats look the same everywhere: titles, header chips, lists and the Guide's pictures",
    summary: "A chat is named after its work, its header chips stand as tall as its tabs, lists drop their dividers, the Guide's pictures open with their notes and phones get a floating reply box.",
    body: r#"- **Chat titles**: a chat is named after its work, like Implement EXP-12 or Run Triage, or the name the agent gave it. Chats are no longer renamed by hand.
- **Header chips**: the issue chips in a chat's header are the same height as Conversation and Guide, and an issue opened in a chat shows only the issue, without its own Start button or bar.
- **Questions**: a question in a chat is the same card as in the session, so you can type your own answer there too, and a queued message has an X to take it back.
- **Lists**: every list shows its rows without dividers, and the rail's Active section keeps chats that wait on a merge.
- **Pictures and phones**: a picture in the Guide opens next to its topic's notes with arrows to the next one, and on phones the reply box floats over the conversation."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_46: ChangelogEntry = ChangelogEntry {
    id: "2026-10-13-threads-v2",
    date: "2026-10-13",
    title: "Chats v2: one list of your work, team agents, and one way to start",
    summary: "Chats replace Reviews and the session history: every piece of work is one conversation with its sessions as cards, team agents look after a board from their own device, and everything starts from the same composer.",
    body: r#"- **Chats**: the rail's Chats page lists your work as Needs you, Running and Recent. Reviews and the Agent page's history are gone.
- **One conversation**: a chat shows the people, the agent's replies and one card per session. Tap a card to see the session's raw work. Reply in the same composer you start sessions with.
- **Private or shared**: a chat started on a device shared with the team is visible to the whole team, who can reply, answer and stop it. A chat on your own device stays yours.
- **Team agents**: Settings → Agents adds agents like boards: a name, an icon, a color, a device, an account, a schedule and instructions. An agent waits for messages or its schedule and starts a chat for each piece of work. Agents sit in the rail above Boards.
- **One start**: the composer, Start on an issue, an action, an agent's schedule and a follow-up all start a session the same way, in the team you have open.
- **Actions are saved prompts**: an action is a name, an icon, a prompt and the things it asks for. Schedules moved to team agents.
- **Pull requests**: a chat can open several pull requests, and each one's body is the chat's Guide. Merging no longer ends a session."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_45: ChangelogEntry = ChangelogEntry {
    id: "2026-10-12-threads",
    date: "2026-10-12",
    title: "Chats: one place for a piece of work, its issues and its sessions",
    summary: "A chat holds the issues and sessions of one piece of work. The agent links the issues it files or picks up, the chat shows every session and link as one conversation, and lists show chats instead of single sessions.",
    body: r#"- **Chats**: every session starts in a chat. A session on an issue joins that issue's chat, a resume continues its chat, and anything else opens a new one.
- **The agent links its work**: the agent files new issues into its chat, links existing ones and detaches what does not belong. Each link shows as a row in the conversation.
- **One page**: the tabs across the top read Conversation, each linked issue, a plus button and Guide. On phones they are the pager.
- **Many sessions**: resumes continue the conversation, ended sessions fold to one line with Show work, and sessions one session started side by side share one card.
- **One PR, one Guide**: a chat's PR covers every issue in it by default, and its Guide is the PR body.
- **Menus**: link an issue, file a new issue into the chat, start a session in it or unlink an issue from the plus button or an issue's menu.
- **Lists**: Running and Recent show chats with their issue and session counts, and an issue names the chats it sits in."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_44: ChangelogEntry = ChangelogEntry {
    id: "2026-10-12-home-and-feedback",
    date: "2026-10-12",
    title: "The Agent page is home, one issue search, Getting started as a checklist, one way to wait and fail, and sessions",
    summary: "Every app opens on the Agent page with a greeting over the composer, # opens a real issue search with every match, Getting started is one short checklist, sessions started elsewhere no longer take over the desktop app, and loading and errors look the same everywhere.",
    body: r#"- **Home**: web, desktop, iOS and Android open on the Agent page. It greets you by time of day and asks what you want to build; nothing else sits under the composer. The suggestion rows are gone.
- **Tabs**: on the web and the desktop app the close button shows on hover, and a plus button after the last tab opens a New session tab that becomes the session's tab once it starts.
- **Issue search**: typing # opens a search box at the cursor (a bottom sheet on phones) that takes spaces and lists every match, not six. The plus menu's Implement issue and Run action open the same list beside the menu.
- **Getting started**: one checklist of eight steps in the order you need them, with a Docs button. The next step opens with one sentence on why and a button to do it. It shows on an empty board and on the Agent page of a team without boards; done steps stay clickable. Action suggestions are gone.
- **Starting a session**: after Start the composer shows the Exponential mark and where the session is starting until it lands. A session started from another device, a teammate or an agent no longer takes over the desktop app; it appears in Running with a toast to open it.
- **Loading and errors**: skeleton rows replace loading text, buttons show a spinner while they work, and a failed action is a toast with Retry. Mistakes in a form still show under the field. The team prompt saves as you type.
- **Session chats**: workflows, task lists and subagents share one Work card, a code-mode script shows the tools it called, and a comment the agent posted shows the real comment and opens it on the issue.
- **Polish**: the session chat's fades no longer tint or blur the card border, the desktop diff page scrolls as one page, and menus, popovers and buttons follow one set of motion rules.
- **Sessions**: what used to be called a run is a session everywhere: tabs, menus, toasts and the docs."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_43: ChangelogEntry = ChangelogEntry {
    id: "2026-10-12-issue-activity-mcp",
    date: "2026-10-12",
    title: "Issue history over MCP, and renames in the activity timeline",
    summary: "Agents can read who changed an issue's status, assignee, labels, priority, estimate or title and when, including whether a person, an agent run or an automation did it; renames now show in the timeline.",
    body: r#"- **Issue history for agents**: the new `exponential_issues_activity` MCP tool lists an issue's changes oldest first, each with the field, the old and new value, who made it, whether it was a person, an agent or an automation, the run behind an agent's change and the time. `since` returns only what changed after a point in time.
- **Renames in the timeline**: changing an issue's title adds a "changed the title to" row to its activity on web, desktop, iOS and Android, folded like other quick edits."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_42: ChangelogEntry = ChangelogEntry {
    id: "2026-10-11-one-empty-state",
    date: "2026-10-11",
    title: "One empty state, no refresh buttons, and a filter for the built-in tools",
    summary: "Every empty list on web, desktop, iOS and Android says the same short thing under the same glyph, refresh buttons are gone from lists that reload on their own, and the MCP settings show the built-in Exponential tools expanded with a filter box.",
    body: r#"- **One empty state**: every list, page and picker with nothing in it draws the same block on every client: a glyph, a short title and, on a page, one sentence and a button. The copy is shared across web, desktop, iOS and Android.
- **No refresh buttons**: lists that load from the server reload when you open them, when you come back to the tab and after every change; a small spinner in the list band shows a reload. Refresh stays only where the source is outside Exponential, like GitHub or the local disk. Pull to refresh on the phone issue lists is gone too: they are live.
- **MCP servers**: the built-in Exponential tools are always listed with a filter box, the explanatory line under the band is gone, and Add server is always there for owners.
- **Link previews**: an Exponential link pasted into Linear, Slack and similar tools shows the Exponential logo and the issue identifier instead of a blank link."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_41: ChangelogEntry = ChangelogEntry {
    id: "2026-10-11-compat-cleanup",
    date: "2026-10-11",
    title: "Older apps must update: the compatibility paths for pre-October builds are gone",
    summary: "The server now requires iOS 0.14.57, Android 0.14.59 and desktop or CLI 0.14.66, and the code that kept older builds working is removed.",
    body: r#"- **Older clients must update**: the server now requires iOS 0.14.57, Android 0.14.59 and desktop or CLI 0.14.66. An older app shows the update screen until it is updated.
- **Files for runs**: attaching a non-image file to a run works on every device; the "needs the device on 0.14.66 or newer" refusal is gone from web, desktop, iOS and Android.
- **Cleanup**: the automations table and shape that mirrored action triggers for pre-October apps, the empty workflow shapes, the retired GitHub claim tables and the old `exponential_sessions_results` tool name are removed. Nothing changes for apps on the required versions."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_40: ChangelogEntry = ChangelogEntry {
    id: "2026-10-10-accounts-by-email",
    date: "2026-10-10",
    title: "Accounts by email, Import your terminal login, and no duplicate logins",
    summary: "Every agent login is named by its email, runs only use logins added in Exponential, the device check offers to import your terminal login, and signing in as an account you already have refreshes it instead of adding it twice.",
    body: r#"- **One login per email**: account rows and pickers no longer carry names like "Claude Code account 2" or "Default"; a login is its email on every client.
- **No shared terminal login**: runs, usage and rotation only use logins added in Exponential, so switching accounts in your own claude or codex CLI never changes what a run uses. A run that used the terminal login resumes on your last used account.
- **Import**: when a device still has a terminal login, its device check offers Import next to Sign in. Import moves that login into Exponential (sign in again outside of it), on web, desktop, iOS and Android.
- **No duplicates**: signing in as an account the device already has refreshes that account, leaves the others untouched and says so in a warning."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_39: ChangelogEntry = ChangelogEntry {
    id: "2026-10-10-release-train",
    date: "2026-10-10",
    title: "Fix merge conflicts from a refused merge, Reviews across teams, and a polish round",
    summary: "A merge refused for conflicts offers the Fix merge conflicts run, Reviews names the issue of a pull request whose repository is connected in another team, stacked merges heal their base first, and rows, spacing and copy line up on every client.",
    body: r#"- **Fix merge conflicts**: when a merge is refused because the branch has conflicts, the Merge control opens the composer on the built-in Fix merge conflicts action with the pull request picked, on web, desktop, iOS and Android. The run rebases, resolves and merges; a pull request inside an open stack is pushed and left for Merge stack.
- **Reviews**: a pull request linked to an issue in another team no longer lists as "not linked to an issue", and a plain merge refused on a stack member explains that Merge stack lands it with the pull requests below it.
- **Stacks**: Merge stack heals a landing whose bottom pull request still sits on a merged base, a pull request that failed to join its GitHub stack still opens with a warning instead of an error, and a report topic's pull request link is matched whatever form the agent wrote it in.
- **Files for runs**: attaching a non-image file to a run needs the device on 0.14.66 or newer; images keep working with older devices, and the composer says so.
- **Polish round**: relative times read "5h" and "3d", status changes read "from Backlog to In Progress", list bands drop their counts, settings rows share one layout, and dozens of small alignment and copy fixes land on web, desktop, iOS and Android.
- **Android**: the Work screen no longer redraws every frame while idle (battery), and pictures an agent shows inline render under the transcript call.
- **iOS**: session text no longer overlaps and the doubled Discard button is gone.
- **Code mode**: scripts can no longer import files from the host machine, a runaway script is stopped at its deadline, and bulk tool calls run on a bounded worker pool.
- **MCP**: `exponential_sessions_get` waits up to 10 minutes for a run to go idle without the request timing out, and a chat run's report survives the client ending the row.
- **Older apps**: apps from before this release keep working."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_38: ChangelogEntry = ChangelogEntry {
    id: "2026-10-10-agent-links",
    date: "2026-10-10",
    title: "Links in agent replies: sources, runs and issues",
    summary: "Agents cite sources as links in their replies and Guides, a link to a run or issue on your instance opens inside the app, and a placeholder link opens nothing.",
    body: r#"- **Sources**: agents now cite documentation and references as inline links, and a link to another run opens it.
- **In-app links**: on web, desktop, iOS and Android a link in a run's chat, transcript or Guide that points at a run or issue on your instance opens it in the app instead of a browser tab. On iOS and Android every other web link opens in the in-app browser; on web and desktop in your browser.
- **Bare URLs**: plain URLs in the desktop transcript and the iOS chat and Guide are now clickable, and the iOS Guide shows issue pills."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_37: ChangelogEntry = ChangelogEntry {
    id: "2026-10-09-guide",
    date: "2026-10-09",
    title: "The Guide, runs as a conversation, and one Merge stack button",
    summary: "Changes and Results become one Guide with a diff per section, a run reads turn by turn with your messages, a stacked pull request merges with one Merge stack control, and the composer, lists and menus get quieter.",
    body: r#"- **Guide**: an issue's Changes and Results faces are now one Guide face on every client. Each section of the agent's report ends in a Changes row (files and line counts) that opens just that section's diff with a back button, files no section names land in Other changes, and Show complete diff sits at the bottom.
- **Runs as a conversation**: the run chat reads turn by turn, with a status row per turn and your own messages in between. Teammates still see the single status row.
- **Merge stack**: a pull request in an open stack has one Merge stack control that lands the whole chain, and hovering a member offers Merge through here. Merging a stack member on its own is refused with the list of what would land.
- **GitHub stacks**: an agent's pull request opened on another open pull request's branch joins its native GitHub stack, and the base is picked for it when the agent leaves it out.
- **Composer**: the + button opens one menu (implement an issue, run an action, add a file, effort, subagents, ultracode, MCP servers) with computer use switchable per run. Suggestions are quiet text rows under the box, and the Agent page shows a faint brand mark.
- **Lists**: run rows drop their chevrons and keep the run mark aligned at every depth, Reviews rows are one line without merge buttons (stacks draw as a rail), and list headers no longer carry counts.
- **Navigation**: a second sidebar shows only for the Inbox and the Agent page's recent runs, stepping through them reuses one tab, and the desktop keeps each team's tabs when you switch teams.
- **Drafts**: a draft's Files list no longer repeats its inline images, a picture attached with the paperclip stays a file, and the × on the New issue page is gone (leaving still asks what to do).
- **MCP**: `exponential_sessions_results` is now `exponential_sessions_guide`; the old name keeps working."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_36: ChangelogEntry = ChangelogEntry {
    id: "2026-10-08-code-mode",
    date: "2026-10-08",
    title: "Code mode: scripts that drive many tools at once, and a model for the screen",
    summary: "Every coding run gets a Code mode server whose scripts call the run's other tools in bulk and in parallel, computer-use tool calls run side by side, and a device setting picks the model the screen-driving subagents use.",
    body: r#"- **Code mode**: every coding run gets a `codemode` MCP server whose `codemode_exec` tool runs JavaScript that calls the run's other MCP tools in bulk and in parallel (Exponential, team servers, computer use); only the script's output comes back.
- **Computer use**: a run's tool calls now execute side by side, so a script can drive several windows at once.
- **Computer use model**: a device setting under Computer use picks the model the run's screen-driving subagents use; Haiku 5.5 by default for speed."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_35: ChangelogEntry = ChangelogEntry {
    id: "2026-10-07-release-train",
    date: "2026-10-07",
    title: "Runs open as a chat, drafts stay in step, and team actions bring their own MCP servers",
    summary: "A run opens as a status row over its results with Show work for the transcript, a draft created or discarded on another device follows you, an action carries the team MCP servers every run connects to, Agent leads the navigation, and Codex needs no CLI install.",
    body: r#"- **Runs read as a chat**: on web, desktop, iOS and Android a run opens as a status row (Building on your machine, elapsed time, the last tool line) over its results in publish order, with the agent's open question in place. Show work expands the full transcript and remembers your choice.
- **Drafts in step**: an issue created from a draft on another tab or device lands on that issue here, and a draft discarded elsewhere closes with a note, on every client.
- **Team actions with MCP servers**: an action lists the team MCP servers every run of it connects to. A member can share their own connection with the team (Share with team / Stop sharing in Settings, MCP servers), and the server spends it only for that action's runs.
- **Navigation**: Agent is the first entry on web, matching the desktop rail.
- **Codex**: the IDE and the CLI fetch a pinned Codex build on the first sign-in (checked against its published checksum); no CLI install and no doctor step.
- **Desktop**: right-click a run row or the transcript for its menu, and every confirm and choice prompt takes its words and button roles from the shared prompts fixture. Deleting an action asks first on every client.
- **Fixes**: merging or updating an agent's pull request that has no issue no longer fails with a GitHub error, and results pictures upload reliably when the file store is rate-limiting.
- **Linux**: the desktop AppImage now needs glibc 2.39 or newer (Ubuntu 24.04 and later); the CLI binaries are unchanged.
- **Older apps**: apps from before this release keep working."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_34: ChangelogEntry = ChangelogEntry {
    id: "2026-10-06-release-train",
    date: "2026-10-06",
    title: "Computer use, one dialog style, and drafts that ask before they leave",
    summary: "Agents can drive the screen from the IDE and the CLI, every confirm prompt looks the same on web, iOS and Android, leaving a draft with content asks what to do, a run reads Working until the agent is really done, and a session that started a run can read its transcript.",
    body: r#"- **Computer use**: a per-device switch (off by default) lets Claude see and drive the screen on macOS, Linux and Windows from the IDE and the CLI daemon. The doctor block on every client says whether the machine is ready.
- **One dialog style**: every confirm and choice prompt on web, iOS and Android uses the same card with the same wording, and Return never picks a destructive answer.
- **Drafts**: the × asks before discarding a draft, and leaving a draft with content asks Create, Keep as draft or Discard, on web, desktop, iOS and Android.
- **Runs**: a run keeps reading Working while the agent continues after a background task finishes, a live tool row shows only its headline, the run mark leads every list row, and the red needs-you dot is gone (an amber badge still marks a run waiting for you).
- **MCP**: `exponential_sessions_messages` lets the session that started a run read that run's transcript, `exponential_sessions_get` can wait for the run to go idle, and `exponential_sessions_end` is registered in every run (a person-started run calls it only when asked).
- **Account**: unlink a sign-in method as long as another way in remains; the email code no longer counts as one.
- **Phones**: the board picker no longer shows the other-teams dot.
- **Desktop**: the markdown editor keeps a paragraph's leading spaces and Tab works on images, and Claude runs show an Exponential tool's preview (chips, inline pictures).
- **Older apps**: apps from before this release keep working."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_33: ChangelogEntry = ChangelogEntry {
    id: "2026-10-05-release-train",
    date: "2026-10-05",
    title: "Agent first, and run pull requests you can read in the app",
    summary: "Phones open on the Agent page, tabs swipe sideways, a chat or action run's pull request opens its changes in the app, Actions and Drafts are top-level entries again, and Exponential's MCP server draws issue, run and inbox views inside MCP clients.",
    body: r#"- **Phones open on the Agent page**: web, iOS and Android land on the Agent page with the tab bar kept, and the chat button is lit while you are there.
- **Swipe between tabs**: Inbox, My Issues and Drafts page sideways like the issue tabs, and so do Actions and Suggestions and the action page on the phone web.
- **Run pull requests**: a pull request from a chat or action run opens the run's Changes tab on web, desktop, iOS and Android instead of GitHub. Teammates get a read-only view of the diff.
- **Navigation**: the More menu is gone on web and desktop. Actions and Drafts (while you have any) are top-level entries, actions wear a rocket, and the desktop footer has a Computer menu with Terminal, Files and Source Control.
- **Desktop sidebar**: the sidebar stays expanded everywhere and the app opens on Agent. Inbox, a Reviews detail and the Agent page's recent runs open a second list inside the content card; the Reviews list there includes pull requests from agent runs, and the file tree only shows when the diff keeps enough room.
- **Issue and run pages**: the properties stay in view under the header on every tab, the transcript fades into the composer, an arrow jumps to the newest message, the task list shows its progress, a plain × discards a draft, and Merge is a circle in the phone's bottom bar.
- **MCP Apps**: in MCP clients that support MCP Apps, Exponential's server draws the issue list with issue detail, runs, the inbox and devices as interactive views. New tools: `exponential_issues_show` and `exponential_devices_account_login`. An OpenClaw plugin ships in the repository.
- **Safer by default**: signing a machine's agent account in through MCP needs a full-access key, and a run's pull request diff is readable only when its repository belongs to the run's team."#,
};

/// An earlier head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_32: ChangelogEntry = ChangelogEntry {
    id: "2026-10-04-release-train",
    date: "2026-10-04",
    title: "Fixes on top of the one-path wave",
    summary: "Reporter replies reach the team, Reply to reporter switches off after each send, the GitHub connection stays signed in, phone lists span every team, and the issue title collapses into the header as you scroll.",
    body: r#"- **Reporter replies**: a widget reporter's answer reaches every team member when nobody is assigned to or following the issue, and the Reply to reporter toggle switches off after each send on web and desktop, so a follow-up note stays inside the team. A comment an agent sent to the reporter reads "to reporter · via MCP", and comments from people who left the team read "Former member" on every client.
- **GitHub connection**: refreshing the connection no longer signs you out when two screens refresh at once, the GitHub user token stays on the server (API keys cannot read it), Continue with GitHub only works when the instance enables it, and the connect page never leaves the site after the flow.
- **Pull requests**: an issue-less run's pull request keeps its base branch across a close and reopen, old links to the separate review page open the issue's Changes face, and opening an issue with an open pull request no longer asks GitHub for the diff on every visit.
- **Phones**: Reviews, runs, actions and devices list every team you belong to, grouped by team; the Actions tab replaces the More menu; the issue title collapses into the header as you scroll and content slides under a blurred edge on iOS, Android, web and desktop.
- **Runs**: a run shows a screenshot while it works, filed under its Results; queued merges report as queued; the Run face collapses to a status row when there is nothing live.
- **Joining a team**: the invite flow offers the device setup step when you own no device yet, on web, iOS and Android.
- **Emails**: report confirmation and resolution emails show the title as plain text, and the resolution subject no longer repeats it.
- **Android**: reporter comments an earlier version failed to show appear after updating.
- **Older apps**: apps from before this release keep working. App Store iOS and current Android builds do not show reporter comments until they update; older desktops' email settings save again."#,
};

/// The previous head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS: ChangelogEntry = ChangelogEntry {
    id: "2026-10-04-review-on-the-issue",
    date: "2026-10-04",
    title: "Review the pull request on the issue",
    summary: "A pull request's diff is the issue's Changes face now, and Results reads as a numbered guide whose text is also the pull request's description on GitHub.",
    body: r#"- **One page**: a Reviews row, the issue's pull request row and the Related work rows open the issue on its Changes face, with the file tree beside it, Merge PR in the properties and GitHub in the header. The separate review screen is gone on web, desktop, iOS and Android.
- **Close PR**: closing a pull request without merging moved into the issue's actions menu.
- **Results as a guide**: the summary leads, then one numbered section per change with the files it touched and its screenshots. A file opens the Changes face on that file. An open pull request without a report shows its GitHub description.
- **Pull request description**: the agent's report is the pull request's description, so the two never disagree; screenshots stay in Exponential.
- **Phones**: Merge PR is the white button on the bottom bar again, on every face."#,
};

/// The previous head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_1: ChangelogEntry = ChangelogEntry {
    id: "2026-10-04-run-status",
    date: "2026-10-04",
    title: "Run status at a glance",
    summary: "Every live run says what it is doing wherever it is named: Claude's spark spins while it works, amber waits on you, green has an open pull request, blue is done.",
    body: r#"- **Working**: while the agent works, its mark is Claude's own spark, spinning in the sidebar's Running rows, the run lists, the tabs and the Run face. Other agents pulse their mark.
- **Waiting on you**: an amber badge, also when the run already has a pull request open and asks again.
- **In review**: a green badge once the agent finished and its pull request is open.
- **Done**: a blue badge once the agent finished with no open pull request, or after the merge.
- **Follow-ups**: a follow-up on a run in review shows it working again and returns to green when the turn ends; the issue's status does not change."#,
};

/// The previous head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_2: ChangelogEntry = ChangelogEntry {
    id: "2026-10-04-one-github-flow",
    date: "2026-10-04",
    title: "One way to connect GitHub",
    summary: "Connect GitHub, install the app, pick a repository: one guided page that every Start coding checklist, board form and settings section opens, listing the repositories you can push to.",
    body: r#"- **One flow**: Connect GitHub links your GitHub account to your Exponential account (any login works), installs the Exponential app on the accounts you choose, and lists the repositories you can push to. The team claim step, the install round-trip and the stale-access banners are gone.
- **Start coding**: the checklist's Connect GitHub fix opens that page over the issue; coming back ticks the row off.
- **Settings → Repositories**: your GitHub connection with its accounts and a Configure link per account, Install on another account, and Add repository from the live list or by name.
- **Self-hosting**: the GitHub App now needs its OAuth client id and secret, and its callback URL is the login callback; INSTALL.md walks through it."#,
};

/// The previous head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_3: ChangelogEntry = ChangelogEntry {
    id: "2026-10-03-one-path-for-feedback",
    date: "2026-10-03",
    title: "One path for feedback",
    summary: "Every widget submission is an issue, you reply to the reporter from the comment composer, and their answers come back as comments and Inbox rows. The helpdesk and its Support inbox are gone.",
    body: r#"- **Widget submissions are issues**: whatever a visitor sends through the widget lands as an issue on the widget's board, with their screenshot, page context and contact attached. The widget has no modes any more.
- **Reply to the reporter**: the comment composer on such an issue carries a Reply to reporter toggle. Switch it on and your comment is emailed to the reporter, marked "to reporter" in the chat.
- **Reporter answers**: the reporter answers from the emailed link. Their reply shows up as a comment on the issue, marked "reporter", and reaches you as an Inbox row and a notification. A reply on a done issue reopens it.
- **Helpdesk removed**: the helpdesk, its Support inbox and the Support entries in the sidebar are gone. Old conversations were moved to issues on a Support board so nothing is lost."#,
};

/// The previous head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_4: ChangelogEntry = ChangelogEntry {
    id: "2026-10-03-new-issue-page",
    date: "2026-10-03",
    title: "New issue is a page",
    summary: "New issue opens as the issue detail in draft mode on web, desktop, iOS and Android, saving a draft as you type until you press Create.",
    body: r#"- **New issue page**: the create dialog is gone. New issue opens a blank issue page with the same title, properties, description and files you know from the detail, on every platform.
- **Drafts as you type**: what you write is kept as a draft a moment after you stop typing, when you pick a property and when you leave the page. Come back from Drafts and continue where you stopped.
- **Create**: the Create button in the header files the issue and lands you on it. Discard draft in the menu throws it away.
- **Files on drafts**: paste or attach files before the issue exists; they move onto the issue when you create it."#,
};

/// The previous head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_5: ChangelogEntry = ChangelogEntry {
    id: "2026-10-01-one-run",
    date: "2026-10-01",
    title: "One kind of run",
    summary: "Workflows are gone: a run plans and fans out its own work. Batches, stacked pull requests and the Related work badge keep working.",
    body: r#"- **Runs**: workflows are removed. A run splits its own work with subagents and starts further runs for the follow-ups it files, each on its own pull request.
- **Batches**: starting several issues as one batch run with one combined pull request works as before.
- **Dependent work**: a pull request can still be based on another one. Merge the first one first: its merge moves the ones built on it to the default branch.
- **Reviews**: one flat list of open pull requests. The Workflows group is gone.
- **Blocked issues**: starting a blocked issue asks Cancel, Start anyway or Stacked PR. A stacked start builds the whole line bottom-up: the lowest issue without a pull request starts first, and each run starts the next one on top of its own.
- **Header**: the Related work badge stays (blockers, batch, stack). A batch run's title also lists its issues.
- **Merging**: Merge on a stacked pull request asks Merge stack or Merge this pull request, and lands the stack bottom-up.
- **MCP**: the `exponential_workflows_*` tools and `stackOnIssueId` are gone. `exponential_pr_open` takes `base`, and `exponential_pr_merge` merges `issueIds` in the given order or a stack with `mergeStack`.
- **Older apps**: older apps keep working and show an empty Workflows page."#,
};

/// The previous head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_6: ChangelogEntry = ChangelogEntry {
    id: "2026-10-01-release-train",
    date: "2026-10-01",
    title: "Triggers, accounts and connections, tightened",
    summary: "Fixes on top of today's changes: trigger switches that no longer undo each other, older apps that keep editing their automations, and steadier account picks, retries and desktop connections.",
    body: r#"- **Triggers**: two quick changes to an action's triggers no longer undo each other on web, desktop, iOS and Android, and an action that came out of the move with more than ten triggers stays editable.
- **Older apps**: an app from before the triggers release still pauses, edits, creates and deletes automations, and its Set as default on an account answers instead of failing.
- **Accounts**: a run started without an account skips a last used login that is signed out. A desktop app or CLI that had a default account keeps it as its last used login when it updates.
- **API errors**: the automatic retry stops after three failed attempts, even when each attempt got a few words out first.
- **Desktop connection**: slow requests no longer make the app rebuild its connection, apps do not all reconnect in the same second, and after wake the new connection is in place before sync restarts.
- **Phone tabs**: on Android the keyboard closes when you change the tab, and on iOS Stop and Resume stay correct after swiping between Run and Changes, the issue page runs to the screen edge again and Properties opens on the first tap.
- **Desktop**: the list beside an open issue or run is wider and its edge can be dragged, the run dialog of an action fits its content, and the compaction bar is smaller.
- **Stacks and batches**: one quiet badge in the header opens Related work with what blocks the issue, what shares its pull request and its stack. Closed rows are dimmed on desktop too."#,
};

/// The previous head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_7: ChangelogEntry = ChangelogEntry {
    id: "2026-10-01-action-triggers",
    date: "2026-10-01",
    title: "Actions have triggers",
    summary: "Automations are now triggers on the action they run: one Actions list, and each action is a page with its prompt, its triggers and its runs.",
    body: r#"- **Triggers**: a schedule or an event that starts an action now lives on that action. Your automations became triggers on their action and keep firing on the same device, with the same account, model and effort.
- **Action page**: opening an action shows its prompt, its triggers and its runs, as sections of one page on desktop and as tabs on a phone. The Automations page and tab are gone.
- **Actions list**: a clock marks an action with a schedule, a bolt one that an event starts. The mark is dimmed while that trigger is paused.
- **Runs**: an action lists every run of it, the triggered ones marked. It replaces Recent automated runs.
- **Tidy up**: a team that had scheduled Tidy up now owns it as an action with the same prompt, free to edit.
- **MCP**: `exponential_actions_update` takes `triggers`. The `exponential_automations_*` tools are gone.
- **Older apps**: apps from before this release keep firing their triggers and still pause, edit and delete them as automations."#,
};

/// The previous head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_8: ChangelogEntry = ChangelogEntry {
    id: "2026-10-01-last-used-account",
    date: "2026-10-01",
    title: "Last used account",
    summary: "There is no default account any more: every start picks the account you last used on that device.",
    body: r#"- **Last used**: the composer on every client starts on the account you last started or switched a run on, per device, and a run that names no account (an automation without a pinned account, a CLI or MCP start) runs on it too.
- **Removed**: the Default account row in Device settings and Settings > Agents, and Set as default in a device's account menu.
- **Unattended runs**: automations, workflows, agent-started runs and automatic account rotation never change it."#,
};

/// The previous head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_9: ChangelogEntry = ChangelogEntry {
    id: "2026-10-01-runs-recover",
    date: "2026-10-01",
    title: "Runs recover from API errors and dead connections",
    summary: "A run whose turn died on an API error retries by itself, a child run that switches accounts is never resumed twice, and the desktop app drops a dead server connection instead of showing cached data for minutes.",
    body: r#"- **API errors**: when a turn stops on an API outage, a timeout or a dropped connection, the run sends its own "continue" after 30 seconds, then 2 and 10 minutes, and says in the transcript that the retry was automatic. Three failures in a row stop the retries, and Stop cancels a pending one.
- **Accounts**: a new run counts the runs already live on each account, so two runs started close together go to different accounts instead of sharing one usage window. A run you start on a named account stays on it. The rate-limit banner says the limit is per account on web, desktop, iOS and Android.
- **Child runs**: a child run that its machine moves to another account tells its parent that it resumes itself and under which new id, instead of "ended without a report". Resuming a run that is already live again under another id is refused and names that run.
- **Desktop connection**: the desktop app and the CLI detect a dead server connection within seconds, rebuild their connection after repeated failures, on wake and on Retry, and log the cause of a failed request."#,
};

/// The previous head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_10: ChangelogEntry = ChangelogEntry {
    id: "2026-09-30-phone-face-pager",
    date: "2026-09-30",
    title: "Phone tabs follow your finger",
    summary: "Issue, Run, Changes and Results on the phone drag like native tabs on web, iOS and Android, and the Changes tab shows the diff counts.",
    body: r#"- **Dragging**: the Issue, Run, Changes and Results faces of the phone's Work screen move with your finger and settle on the neighbour, as a native pager on iOS and Android and as a slide on web. Tapping a tab animates the same way. Before, the face switched only after the swipe ended.
- **Changes counts**: the Changes tab reads the diff's added and removed line counts, as the desktop app does, once the run's diff or the pull request's files are known.
- **Styleguide**: the face strip has its own entry, Work face tabs, so every client draws the same control."#,
};

/// The previous head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_11: ChangelogEntry = ChangelogEntry {
    id: "2026-09-30-api-errors",
    date: "2026-09-30",
    title: "API errors are not rate limits",
    summary: "An API outage or dropped connection inside a run shows as a warning line in the transcript instead of a rate limit and never switches the account; the banners under the transcript sit in the reading column.",
    body: r#"- **API errors**: when the agent's API times out, drops the connection or rejects a request, the run shows the error as a warning line where it happened. It no longer reads as a rate limit, no longer marks the run blocked and no longer resumes it on another account.
- **Banners**: the rate-limit, paused, connection-lost and compaction banners under the transcript sit in the same centered column as the transcript rows on web, desktop, iPad and Android tablets."#,
};

/// The previous head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_12: ChangelogEntry = ChangelogEntry {
    id: "2026-09-30-release-train",
    date: "2026-09-30",
    title: "Release train 2026-09-30",
    summary: "Runs report on Results and notifications open them, tall screenshots and markdown attachments preview in-app, one stacking toast everywhere, yolo mode, a Tidy up action, editable pull request descriptions, and honest session tools for agents.",
    body: r#"- **Results**: a run's close-out report sits beside its screenshots on the issue's Results, visible to every member, and a notification an agent sends can open it directly. Runs publish screenshots of their visible changes by default. A tall screenshot shows a framed tile and opens a scrolling viewer; Android pinches to zoom.
- **Markdown attachments**: .md files open in an in-app preview on the desktop app, iPhone and Android, with Download beside it.
- **Toasts**: one stacking toast on every platform, bottom-right on a pointer and top-centre on touch, tap to expand, swipe to dismiss. Alerts that only informed became toasts; destructive actions still confirm.
- **Yolo mode**: an owner switch under Settings › General. A pull request an agent opens merges at once, a follow-up tree merges root first once every run in it is done, and Reviews leaves the navigation unless a merge failed.
- **Tidy up**: a built-in action for non-destructive board cleanup (duplicates, labels, relations), the one builtin an automation can run, with matching icons for stacks, batches and workflows.
- **Pull requests**: agents update a pull request's title or description with exponential_pr_update, and Reviews shows the description with Edit while it is open. A merge that GitHub answered with a server error after landing reads as merged, and an issue moved across boards mid-run still resolves.
- **Session tools**: a failed remote start names its reason, a message reports whether the agent consumed it, queued messages reach the agent together, and a run you stop keeps its uncommitted work as a WIP commit on its branch.
- **Fixes**: a signed-out default agent login no longer blocks a signed-in named profile, MCP credentials reach only the run that picked them, an invite to a still referenced placeholder binds and merges on accept, a sub-issue composed with an attachment leaves no draft behind, the desktop app's Files and Source Control no longer flash "No repository linked" on cold start, stacked issue chips draw as outlines, and the web onboarding wizard shows who is signed in with a Sign out."#,
};

/// The previous head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_13: ChangelogEntry = ChangelogEntry {
    id: "2026-09-30-phone-work-tabs",
    date: "2026-09-30",
    title: "Issue, Run, Changes and Results are tabs on the phone",
    summary: "The phone's Work screen shows its faces as swipeable tabs in the header, with Merge beside them while the pull request is open, on web, iOS and Android.",
    body: r#"- **Tabs**: Issue, Run, Changes and Results sit in one segmented strip inside the header, under the title, the same control as the Inbox strip, listing only the faces the issue has. Tap one or swipe the body left or right to move between them. The bottom-right switcher circle is gone.
- **Runs**: with several runs on an issue the strip reads Runs, and the run menu opens from it.
- **Merge beside the tabs**: while the pull request is open, the Merge button sits next to the tabs on every face, so a run can be merged without leaving it. It left the properties card and the Changes bar.
- **Bars**: the Issue face keeps Properties, Comment and Start coding; Changes keeps the file list; the Run face offers Start coding once a run has ended for good; Results has no bar."#,
};

/// The previous head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_14: ChangelogEntry = ChangelogEntry {
    id: "2026-09-30-sign-in-methods",
    date: "2026-09-30",
    title: "Sign-in methods and a changeable email",
    summary: "Settings › Account lists every way into your account: change your email with a code, link or unlink Google, Apple and OIDC logins, and manage passkeys, on web, desktop, iOS and Android.",
    body: r#"- **One primary email**: it starts as the address you registered with (the Google or Apple address for those sign-ups) and Change under Settings › Account swaps it for any other after a code sent to the new address. Sign-in codes, notifications and new mentions use it from then on; earlier @mentions keep the address they were written with.
- **Sign-in methods**: Google, Apple and every OIDC provider your instance offers appear with Link or Unlink, a password row shows while one is set, and passkeys sit right below (moved back from Security, which keeps the API keys). Every method is optional, but the last way in can never be removed.
- **Natives**: the same list on the desktop app, iPhone and Android. Linking runs through the browser as sign-in does and returns to the app; passkeys are still added from the web.
- **Admins**: an email change never grants admin. INITIAL_ADMIN_EMAILS keeps promoting only the address an account registered and verified with."#,
};

/// The previous head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_15: ChangelogEntry = ChangelogEntry {
    id: "2026-09-29-stack-merge-asks",
    date: "2026-09-29",
    title: "Merging a stacked pull request asks first",
    summary: "Merge on a pull request that belongs to a stack asks whether to merge the whole stack or this pull request only, on every client.",
    body: r#"- **Stacked pull requests**: the Merge button on the Changes face, the issue header and the run view asks first when the pull request is part of a stack with other open members. Merge stack lands every open pull request bottom-up; Merge this pull request lands it and the open ones below it, while the ones above stay open on the base branch. A pull request whose stack has nothing else open merges as before.
- **Agents**: the result of exponential_pr_merge on a stack member names the pull requests it landed below and the ones it left open, and never lists an already merged one."#,
};

/// The previous head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_16: ChangelogEntry = ChangelogEntry {
    id: "2026-09-29-account-sign-out",
    date: "2026-09-29",
    title: "Sign agent accounts out",
    summary: "Every agent login under a device has a Sign out entry in its menu, and the machine's own login can be removed too.",
    body: r#"- **Devices**: every agent login listed under a machine offers Sign out in its "..." menu, on the web, in the desktop app and on iOS and Android. The machine's own login (the one the CLI in your terminal uses) can now be removed as well: it is signed out there and hidden until it signs in again. Removing never touches the account itself. Update the desktop app or CLI on the machine to pick this up."#,
};

/// The previous head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_17: ChangelogEntry = ChangelogEntry {
    id: "2026-09-29-release-train",
    date: "2026-09-29",
    title: "Release train 2026-09-29",
    summary: "Start coding is always on an issue with a \"Ready to code?\" checklist that fixes what is missing, sub-issues and relations get their own bands, sign-up asks for your name, the CLI adds devices and sessions commands, and a new machine installs with one command.",
    body: r#"- **Start coding**: every issue shows Start coding on every client. When something is missing (GitHub, the board's repository, an online machine) it opens a "Ready to code?" checklist with one fix per step, including picking the repository right there; the bulk bar, the Agent composer and Getting started use the same checklist.
- **Issues**: a sub-issue names its parent above the title, sub-issues sit in their own band with a progress ring and a +, and every other relation folds into its own band. The stack, batch and runs badge shows on every face of a piece of work.
- **Sign-up**: signing up with an email code asks for your name instead of guessing it from the address.
- **Devices**: Add device shows an install command carrying a one-time token, so a new machine signs in, installs the daemon and turns on auto-update with one command. The CLI adds `exponential devices` and `exponential sessions` (list, show, log, message, kill) and starts runs on another machine with `--device`.
- **Desktop app and CLI**: fetches and pushes that stall stop and clean up after themselves instead of hanging, account rotation probes each agent once per beat and keeps an account you picked, and workflow node tooltips always say what the node is.
- **Self-hosting**: this release removes server support for iOS below 0.14.45, Android below 0.14.46 and desktop or CLI below 0.14.54. Set `CLIENT_MIN_VERSION_*` to those versions before upgrading (see `selfhost/.env.example`)."#,
};

/// The previous head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_18: ChangelogEntry = ChangelogEntry {
    id: "2026-09-28-release-train",
    date: "2026-09-28",
    title: "Release train 2026-09-28",
    summary: "Plan-mode claude runs use their tools again, a run on an empty repository starts instead of hanging, the Recent runs panel has a back row, and phones wait for their issues instead of flashing an empty board.",
    body: r#"- **Agent runs**: a claude run in plan mode no longer falls into the auto-mode classifier that refused every tool call, because the desktop app and the CLI pin auto mode off for every run they launch (update the machine to pick it up). A run on an empty repository creates its first commit and starts instead of hanging.
- **Agent page**: the Recent runs panel on the web and in the desktop app wears the back row every side panel does, and the history button hides while the panel is up.
- **Phones**: after a fresh sign-in or a full resync a board shows a spinner until its issues arrive, instead of flashing "No issues yet" and the getting-started checklist, and the iPhone waits for its boards the same way."#,
};

/// The previous head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_19: ChangelogEntry = ChangelogEntry {
    id: "2026-09-25-work-header-badge",
    date: "2026-09-25",
    title: "The work header badge",
    summary: "The stack, batch and runs badge in the work header stands as tall as the controls beside it, the runs badge wears the workflow glyph, and the web shows it too.",
    body: r#"- **One height**: the badge that says what a piece of work is part of (a stacked pull request, a batch, the runs around this one) now stands at the face toggle's height beside Stop, Resume and Merge, on the web and in the desktop app, instead of a small chip next to tall controls.
- **Runs badge**: on the Run face of a run that started or was started by other runs, the badge wears the workflow glyph instead of the robot, and the web shows it where only the desktop app did.
- **Styleguide**: the badge and its popover have their own entry, with the glyph per relation and the rung it stands at."#,
};

/// The previous head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_20: ChangelogEntry = ChangelogEntry {
    id: "2026-09-25-issue-context-menu",
    date: "2026-09-25",
    title: "One issue context menu",
    summary: "The issue context menu opens from every list, the sidebar and issue chips, no longer closes on its own, takes the estimate, and every web menu is tighter.",
    body: r#"- **Everywhere**: a right-click (or a long-press on a phone) opens the issue menu on a board row, the sidebar list beside an issue, a reviews row and any issue chip, with the same items in the same order.
- **Stays open**: the menu no longer fires the item under the cursor when the right button is released a few pixels into it, which is what made it open and close in one go.
- **Estimate**: the menu sets the estimate on the team's scale, beside status, assignee, priority, labels and due date.
- **Menu density**: menus on the web at desktop widths use tighter rows, matching the desktop app's rhythm at the web's text size; phones keep their touch-sized rows. The values are shared design tokens, shown in the styleguide with the issue context menu as its own entry."#,
};

/// The head before that, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_21: ChangelogEntry = ChangelogEntry {
    id: "2026-09-24-release-train",
    date: "2026-09-24",
    title: "Release train 2026-09-24",
    summary: "The usage popover shows what fills a run's context, owners add a team prompt to every run, machines update their agent CLIs remotely, and fixes for invited members and the Linear import.",
    body: r#"- **Context window**: the usage popover shows a segmented bar of what fills a run's context, with a legend per segment (base, tools, playbook, team prompt, project instructions, task) on every client, and the account switch says why a switch is refused right where the control is.
- **Team prompt**: owners write a prompt in Settings, General that every run on every member's machine carries in its system prompt, on the web and in the desktop app.
- **Machines**: the machine settings update the Claude and Codex CLIs remotely and show each login's version, on the web and in the desktop app.
- **Sidebar**: one look for the sidebar sections on the web and the desktop app, with the What's new card floating above the footer.
- **Workflows**: the node strip reuses the work face toggle, and the MCP workflows update takes the runner machine so an agent can bind it.
- **Invited members**: an invite can no longer seat another team's invited member or move their address, an existing member who opens a colleague's invite link is not merged into it, invited members count once against the seats, signing in with Google, Apple or an identity provider claims the invite, and the invite page welcomes the person instead of calling the link used.
- **Linear import**: cancelling holds against a finishing discovery, attachments stream with a size cap and a timeout, bundle attachments are checked against private addresses, duplicates keep their target, and finished imports drop their snapshot after a week."#,
};

/// The previous head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_22: ChangelogEntry = ChangelogEntry {
    id: "2026-09-23-linear-import",
    date: "2026-09-23",
    title: "Import from Linear",
    summary: "Bring a Linear workspace into a team from Settings, with its issues, comments, images, labels, statuses, relations and estimates, keeping identifiers and dates.",
    body: r#"- **Import from Linear**: a new owner-only Settings section connects to Linear with a personal API key, previews what it found, lets you map teams to boards, statuses onto yours, labels and members, dry-runs the plan and then imports. Issues keep their identifiers, timestamps, priorities, assignees and comments; inline images are rehosted; activity history is optional.
- **Relations come along**: sub-issues, blocking, duplicate and related links are recreated between imported issues.
- **Members before they sign in**: an email invite puts the person on the team at once, with their name, so issues and comments can be theirs before they ever sign in; when they do, everything carries over. The Linear import invites a workspace's members straight from its member mapping, and the Members settings show who has not joined yet, with a way to resend the invite.
- **Archived issues**: an option puts a source's archived issues on a separate board per team, archived once the import is through, or leaves them out.
- **Estimates**: a team setting picks an estimate scale (exponential, fibonacci, linear or t-shirt sizes), off by default. With one on, issues take an estimate from their properties row on every client, over the API and the agent tools; a Linear import brings its estimates and switches the matching scale on.
- **Settings**: a new Issues section holds the estimate scale and the pull request automation, with Labels and Statuses as its sub-pages, on the web and in the desktop app alike.
- **Resumable and repeatable**: an import that stops resumes where it left off, and running it again adds nothing twice.
- **Bundles**: the same importer accepts a provider-neutral bundle over the API, so other trackers can follow without a new code path."#,
};

/// The previous head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_23: ChangelogEntry = ChangelogEntry {
    id: "2026-09-23-release-train",
    date: "2026-09-23",
    title: "Release train 2026-09-23",
    summary: "Automations pick an account, the issue list shows its blocking arrows as a rail, and a round of fixes for the desktop app and the CLI.",
    body: r#"- **Automations**: the editor picks an account on the bound machine, with its brand mark and email, instead of an agent alone, on every client. A machine switch re-seeds the pick from the new machine.
- **Blocking arrows**: on wide screens the issue list draws its blocks relations as a rail at the right edge, with a dot per node at rest, the arrows on hover or keyboard focus, and the mini graph on click. Phones keep the badge.
- **Tree lines**: nested issues draw a tighter corner and one unbroken vertical where a later sibling follows, on every client.
- **Desktop and CLI**: a workflow node keeps its identity across an account switch or a resume, the remote sign-in dialog takes the code from the browser again, and the Agent entry no longer duplicates the Running section's dot.
- **MCP**: merging a plain pull request based on your default branch no longer reports it as a stacked merge."#,
};

#[allow(dead_code)]
const PREVIOUS_24: ChangelogEntry = ChangelogEntry {
    id: "2026-09-22-release-train",
    date: "2026-09-22",
    title: "Release train 2026-09-22",
    summary: "One account picker with live limits, a calmer issue activity, MCP servers per machine, and workflows that are always reviewed by an agent.",
    body: r#"- **Accounts**: the composer has one account picker across Claude and Codex with each login's limits inline, a default account per machine, and every login is named by its email, signed out ones included.
- **Activity**: an issue's activity folds quick back and forth edits into their net change, and Show all brings every event back.
- **Runs**: tool calls to Exponential show the issues, runs and pull requests they touched as chips with a preview, resumed runs sit behind one run menu, the GitHub button lives on Changes, and phones show the changed line counts.
- **Search**: open work ranks above done work, the same way on every client and over MCP.
- **MCP servers per machine**: a machine can carry its own MCP servers, picked up from your Claude and Codex config in the desktop app or the CLI, and they ride every run there. Entries that carry a secret are never imported.
- **MCP tools**: agents can list an issue's attachments, upload large files through a signed link, and compact their own session.
- **Workflows**: every node is reviewed by an agent before it lands, the review gate setting is gone, and a pull request merged outside the workflow lands where its code actually is.
- **Fixes**: the link field in the create issue dialog takes focus again, uploaded files no longer show zero bytes, markdown attachments preview in the app, and the comment edit button has its icon back."#,
};

/// The previous head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_25: ChangelogEntry = ChangelogEntry {
    id: "2026-09-19-release-train",
    date: "2026-09-19",
    title: "Release train 2026-09-19",
    summary: "Workflows ship on every client, the phone tab bar keeps its Agents and New issue buttons, and a round of fixes from the release review.",
    body: r#"- **Workflows**: plan a set of backlog issues as one dependency graph, let a device run them in parallel with a merge train and a review gate, and follow it from the web, the desktop app, iOS and Android.
- **Phones**: the tab bar shows the Agents and New issue buttons on every tab, the Agent page keeps past runs behind a history button, and the board switcher lists teams and boards only.
- **Review fixes**: a workflow dependent can no longer be merged into your default branch behind the final pull request, a node's approval is bound to the reviewer run and the commit it reviewed, the metrics beat is recorded again, a skipped node's issue no longer moves to done with the final pull request, and a stacked start refuses a blocking cycle that runs through a closed issue.
- **Cleanup**: batch runs are named from their stored issue list on every client (older runs were backfilled), the staleness sweep only deletes runs whose machine is gone, and retired external-agent run records are dropped when the desktop app or CLI loads them."#,
};


/// The previous head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_26: ChangelogEntry = ChangelogEntry {
    id: "2026-09-18-release-train",
    date: "2026-09-18",
    title: "Release train 2026-09-18",
    summary: "Device icons, the run's task list, one picker everywhere, and a round of fixes from the release review.",
    body: r#"- **Device icons**: every machine can carry its own icon, and the board and action picker grows to 96 icons.
- **The run's task list**: the strip under a run leads with the agent's own task list, a background lane keeps its tab while it runs, and calls to Exponential group as "Read 3 issues" instead of a generic tool run.
- **One picker**: every picker on the web opens the same searchable menu, and the keyboard works in every one of them again, including the status, priority, effort, model and device menus and the phone's issue search.
- **Runs**: several runs on one issue fold behind a caret on the Runs tab, an empty task list clears instead of sticking, and a turn that changed no file no longer shows an empty edits card.
- **Phones**: the Work screen's menu sits on the Issue face only, Stop and Resume are plain bar buttons, the face switcher counts the run's changed files and tucks into the composer, and a batch run's issues open in a sheet.
- **Devices**: machines fold to one row each, usage windows say when they reset, and a login can be removed from a machine.
- **Under the hood**: the transcript no longer re-parses every patch per frame on the desktop, iOS and Android, a stray invisible character can no longer leak from the desktop editor into a description, and typing with an IME no longer sends a message mid-composition."#,
};

/// The previous head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_27: ChangelogEntry = ChangelogEntry {
    id: "2026-09-18-device-icons",
    date: "2026-09-18",
    title: "Device icons and 36 more board icons",
    summary: "Give each machine its own icon, from a desktop, server or laptop to the Apple, Windows and Linux marks, and pick from 96 icons for boards and actions.",
    body: r#"- **Device icons**: the device settings carry an icon picker next to the name, on web, desktop, iOS and Android. Choose a monitor, a server, a laptop or the Apple, Windows or Linux mark; the pick shows on the devices list and in every device picker, for you and for teammates who see a shared server.
- **Defaults stay**: a machine you never touched keeps what it had, the monitor for a desktop app and the server for a CLI daemon.
- **More icons**: the board and action icon picker grows from 60 to 96 icons, with music, camera, gift, store, truck, map, mountain, flame, crown, brain, fingerprint, wallet, smartphone and more."#,
};

/// The previous head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_28: ChangelogEntry = ChangelogEntry {
    id: "2026-09-18-component-foundation",
    date: "2026-09-18",
    title: "One picker, one search field, one date picker",
    summary: "Every picker on the web now looks and behaves the same, search fields carry a glyph and a clear button, and the styleguide sorts into Views, Components and Style.",
    body: r#"- **One picker**: assignee, board, labels, actions, branches, MCP servers, automation filters and the batch issue picker share a single searchable picker. A picked row shows a trailing check; in a multi-select every row carries the same filled or empty circle the iOS and Android sheets draw, and "Unassign" or "None" is a real row instead of a hidden placeholder value.
- **Search fields**: the Reviews file filter, the emoji search and the issue search sheet are one field with the search glyph inside it and a clear button that appears once you type, the same field iOS and Android already had.
- **Due dates**: the three date pickers on the issue page, the editor chips and the phone properties tray are one calendar popover, and a date never shifts by a day west of Greenwich anymore.
- **Autocomplete**: the @, #, : and / menus under the composers share one keyboard model: arrows wrap, Enter or Tab picks, Cmd or Ctrl plus Enter still sends.
- **Styleguide**: a top bar switches between Views (the screenshots), Components (the live controls, grouped by kind) and Style (colours, shape, type, motion and the icon registry). Each component names which app surfaces still draw it by hand.
- **Desktop**: the IDE draws the same set: one search field, one searchable picker, one fold header, one text button and one count capsule. The @, # and : menus in the editors and the composer, and the / menu over the run composer, are one menu now, and it opens above the caret when the window runs out of room below. A run that is working ripples its green dot like the web does; the loading bars, the bulk-select boxes and the checklist boxes are the same shapes as on the web."#,
};

/// The previous head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_29: ChangelogEntry = ChangelogEntry {
    id: "2026-09-17-release-train",
    date: "2026-09-17",
    title: "Release train 2026-09-17",
    summary: "Every diff reads the same, tabs keep what you typed, issue search is one engine on every client, and the Devices page holds your logins and usage.",
    body: r#"- **One diff design**: a review, a run's changes and the transcript draw the same file card on all four clients, a run's edits collect into one card in the conversation, and the file list beside a diff is a folder tree with counts and a filter.
- **Tabs keep their state**: on the web and the desktop app a half-typed comment, an open reply box and the scroll position come back when you return to a work tab, and a chat run carries the title the agent gave it.
- **One issue search**: every picker, the # autocomplete and the search sheet rank issues the same way on web, desktop, iOS and Android, with the top row preselected and Enter or Tab to pick. The desktop search sheet finds issues only now; files stay in the Files rail.
- **Accounts and usage**: the context ring opens one usage view that names the account a run spends, the Devices page lists each machine's logins with their usage in place, and idle runs no longer pin a stale rate-limit reading.
- **Runs that are still there stay**: the crash sweep no longer deletes a run whose transcript still exists on its device, and the issue page keeps a run's diff after the merge.
- **Merge and conflicts**: a merge refused by a real conflict turns the Merge PR button into Fix conflicts wherever you clicked it, and the Merge PR pill sits on the small phone rung too.
- **Desktop app**: Back returns where you came from, the sidebar list no longer re-derives every row per frame, the terminal copies and pastes, and long chips and diff headers no longer overlap.
- **Web**: every page has a title, and the composers share one attachment thumbnail and one floating-bar chrome."#,
};

/// The previous head entry, kept so the mirror's history reads in place.
#[allow(dead_code)]
const PREVIOUS_30: ChangelogEntry = ChangelogEntry {
    id: "2026-09-tab-shell-polish",
    date: "2026-09-17",
    title: "Tabs keep their state, chats get their names",
    summary: "Switching work tabs no longer drops a half-typed comment, a live run's tab no longer cuts its label off, and a chat run is named after what the agent called it.",
    body: r#"- **Tabs keep what you typed**: on the web and the desktop app, a comment or reply you started, the reply box you opened and how far you had scrolled come back when you return to the tab. Closing the tab forgets them.
- **Room on the right**: a live run's tab has no close button, so its label now gets the same padding on both sides instead of touching the edge, on the web and the desktop app alike.
- **Chats named by the agent**: a chat run shows the title Claude Code or codex gave the conversation instead of "Chat", in every session list, tab and review row on the web, the desktop app, iOS and Android. Renaming it in the agent renames it here."#,
};

/// The entry before that.
#[allow(dead_code)]
const PREVIOUS_31: ChangelogEntry = ChangelogEntry {
    id: "2026-09-diff-ui-one-design",
    date: "2026-09-17",
    title: "One diff design, everywhere",
    summary: "Every diff in Exponential is now built from the same file card, the files a run edits appear in the transcript itself, and the file list beside a diff is a tree.",
    body: r#"- **One file card**: a review, a run's changes and a transcript all draw the same card now, with the same header, the same counts and the same way to open the lines it hides. Cards start open, so a diff reads top to bottom without a click.
- **Edits in the transcript**: the files a run touches in a row are collected into one "N files edited" card in the conversation, with the file it is writing right now open and the rest a tap away. No jumping to another screen to see what changed.
- **A file tree**: the list beside a diff is a tree of folders now, with the counts per folder, a filter, and long folder chains folded into one line. On a review it sits in the sidebar, where every other page keeps its context.
- **Reviews polish**: a review's header says which issue it is, how big the diff is and what the pull request's state is, with reject, Merge PR and the GitHub link beside it. Batch rows in the review queue no longer lose their first column. On phones the floating bottom bar is now the same on web, iOS and Android: one geometry, no drop shadow, and Merge PR is one white pill centred between the circles, on a review and on a run's changes alike."#,
};

/// Whether the rail's "What's new" card renders, given the stored
/// `changelogSeenId`. Pure so the rule is testable without a gpui App: a
/// user who has never dismissed anything sees the card, and a user whose
/// stored id is an OLDER entry sees it again (that is the point of the id
/// being the dismissal key rather than a boolean).
pub(crate) fn whats_new_visible(seen: Option<&str>) -> bool {
    seen != Some(LATEST.id)
}

/// Persist [`LATEST`]'s id as seen — the ✕ on the card, and opening the
/// dialog. Idempotent: a no-op write still costs one settings save, so the
/// callers gate on [`whats_new_visible`] where it matters.
pub(crate) fn mark_seen(cx: &mut App) {
    let hub = coding_flow::CodingHub::global(cx);
    let mut settings = hub.read(cx).settings.clone();
    if settings.changelog_seen_id.as_deref() == Some(LATEST.id) {
        return;
    }
    settings.changelog_seen_id = Some(LATEST.id.to_string());
    if let Err(err) = coding_flow::CodingHub::save_settings(&hub, settings, cx) {
        log::warn!("[ui] persisting the changelog dismissal failed: {err}");
    }
}

/// Open the "What's new" dialog: date, title and the entry's GFM body. Also
/// marks the entry seen — reading it IS dismissing it, exactly like the web
/// card's "open the sheet" path.
pub(crate) fn open_whats_new(window: &mut Window, cx: &mut App) {
    mark_seen(cx);
    // Roughly the web sheet's `sm:max-w-lg`; the body is a handful of bullets
    // and the view scrolls when a longer entry lands.
    let spec = DialogSpec::new("What's new", size(px(520.), px(440.)))
        .resizable(size(px(360.), px(240.)));
    native_dialog::open_dialog_window(window, cx, spec, move |_window, cx| {
        DialogContent::new(cx.new(|_| WhatsNewView))
    });
}

/// The dialog body — a pure read-only render of [`LATEST`].
struct WhatsNewView;

impl Render for WhatsNewView {
    fn render(&mut self, _window: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        v_flex()
            .w_full()
            .gap_1()
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(LATEST.date),
            )
            .child(
                div()
                    .text_base()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(LATEST.title),
            )
            .child(
                div().pt_2().text_sm().child(
                    // #VAPP-258: the app's one read-only Markdown.
                    crate::markdown::MarkdownView::new("whats-new-body", LATEST.body).selectable(true),
                ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_card_shows_until_the_head_entry_itself_is_seen() {
        assert!(whats_new_visible(None), "a fresh install sees the card");
        assert!(
            whats_new_visible(Some("2026-09-merge-agent-run-prs")),
            "an OLDER dismissal re-surfaces the card — the id is the key"
        );
        assert!(!whats_new_visible(Some(LATEST.id)));
    }

    /// The mirror's shape, so a bad copy/paste fails here rather than in the
    /// web suite that reads this file.
    #[test]
    fn the_mirrored_entry_is_filled_in() {
        assert!(LATEST.id.starts_with("2026-"));
        assert_eq!(LATEST.date.len(), 10, "ISO date, display only");
        assert!(!LATEST.title.is_empty());
        assert!(!LATEST.summary.is_empty());
        assert!(LATEST.body.starts_with("- **"), "GFM bullets");
        // The authoring convention the web file documents.
        assert!(!LATEST.summary.contains('—'), "no em dashes in changelog copy");
        assert!(!LATEST.body.contains('—'), "no em dashes in changelog copy");
    }
}

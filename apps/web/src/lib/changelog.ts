// In-app changelog (EXP-164). Entries power the dismissable "What's new" card
// in the sidebar footer and the detailed changelog sheet it opens.
//
// Authoring convention: every user-facing release prepends ONE entry at the
// HEAD of `CHANGELOG` with a fresh `id`. The card re-surfaces for a user
// whenever the head entry's id differs from the one they last dismissed
// (per-device, see `changelog-seen.ts`). Keep `summary` to a single short
// line (it renders truncated in the card) and `body` to a few GFM bullets.
// Body bullets read `- **Title**: text`, with the colon outside the bold and
// the next word lowercase. No em dashes anywhere in changelog copy.

export interface ChangelogEntry {
  // Stable slug, e.g. `2026-07-whats-new-card`. Never reuse an id: it is
  // the dismissal key.
  id: string
  // ISO date (display only).
  date: string
  title: string
  // One-line card preview.
  summary: string
  // GFM markdown, rendered read-only in the changelog sheet.
  body: string
}

// Newest first.
export const CHANGELOG: ChangelogEntry[] = [
  {
    id: `2026-12-31-release-0-14-230`,
    date: `2026-12-31`,
    title: `Exponential 0.14.230 for Mac, Windows and Linux, iPhone 0.14.166 and Android 0.14.194`,
    summary: `A new logo, code reviews that remember which files you read, and a calmer voice on your ARC.`,
    body: `- **New logo**: every app has the new Exponential logo.
- **Code review**: the changes of a pull request remember which files you viewed and take you to the next unread one.
- **Approving a pull request**: your approval counts for the commit you looked at. Newer commits ask again.
- **Questions on your ARC**: questions from your Assistant can be answered on the ARC. Long questions are left to the app.
- **Voice on your ARC**: answers no longer overdrive.
- **Talking over the ARC**: the open chat no longer jumps or goes empty, and only your spoken words are shown.
- **Speech on your computer**: the app and every paired ARC share one copy on Windows and Linux, which takes less graphics memory.
- **Updates**: updating the command line tool no longer interrupts sessions running in the background.
- **Hosted repositories**: automatic saves upload only what changed, and take less storage.
- **Agents**: the list shows what starts each agent and its device.
- **Apps**: publishing names the version that goes live.
- **Import CSV**: keeps the text you pasted when you close it without Cancel.
- **Devices**: removing a device names the other devices it signs out.`,
  },
  {
    id: `2026-12-30-desktop-0-14-229`,
    date: `2026-12-30`,
    title: `Exponential 0.14.229 for Mac, Windows and Linux`,
    summary: `Spoken answers on your ARC no longer stutter.`,
    body: `- **ARC**: spoken answers from your computer no longer stutter.`,
  },
  {
    id: `2026-12-30-android-0-14-193`,
    date: `2026-12-30`,
    title: `Exponential 0.14.193 for Android`,
    summary: `A chat always shows the text you had started typing there.`,
    body: `- **Chats**: a chat always shows the text you had started typing there.`,
  },
  {
    id: `2026-12-30-desktop-0-14-228`,
    date: `2026-12-30`,
    title: `Exponential 0.14.228 for Mac, Windows and Linux`,
    summary: `Computer use works again on Windows.`,
    body: `- **Computer use on Windows**: works again. The banner that says it is in progress now also shows when sessions run in the background service.`,
  },
  {
    id: `2026-12-30-release-0-14-227`,
    date: `2026-12-30`,
    title: `Exponential 0.14.227 for Mac, Windows and Linux, iPhone 0.14.165 and Android 0.14.192`,
    summary: `What waits for you comes first, on every device: in the inbox, on boards and in running chats.`,
    body: `- **Inbox**: questions and plans that wait for you stand above the notifications.
- **Boards and issues**: an issue with a waiting question or failing checks shows it, and one tap opens it.
- **Running chats**: questions that arrive while you read further up collect in one row, and your place stays where it is.
- **Getting started**: shows the next step first, and ends with your first issue or session.
- **Missing pictures and files**: say that they are missing instead of leaving an empty space.
- **New**: Issue, the agent and Device stay within reach when the tabs don't fit.
- **Out of memory**: a session that was stopped because the computer ran out of memory says so in its chat.
- **Git on Windows**: repositories hosted on Exponential can be cloned, fetched and pushed.
- **Android**: an upload waits when the file store is slow, instead of failing.`,
  },
  {
    id: `2026-12-30-release-0-14-225`,
    date: `2026-12-30`,
    title: `Exponential 0.14.225 for Mac, Windows and Linux`,
    summary: `Claude sessions on Windows continue after a restart.`,
    body: `- **Claude on Windows**: a session continues again after the background service restarted, for example after an update.`,
  },
  {
    id: `2026-12-29-android-0-14-191`,
    date: `2026-12-29`,
    title: `Android 0.14.191`,
    summary: `The chats list on Android loads again when a chat is waiting with a question or a plan.`,
    body: `- **Chats list**: the list loads again when a chat is waiting with a question or a plan.`,
  },
  {
    id: `2026-12-28-release-0-14-222`,
    date: `2026-12-28`,
    title: `Exponential 0.14.222 for Mac, Windows and Linux`,
    summary: `One icon in the tray shows what your computer is doing for you, and the app now brings everything along to keep working in the background.`,
    body: `- **One icon for your computer**: a single icon in the menu bar or tray opens a small window for CI and the voice agent, where you can turn each of them off.
- **Run in the background**: the desktop app now brings along everything it needs for this, without installing the command line tool. The switch is in the computer's settings.
- **Mac with the background service from the command line tool**: macOS asks for access to your local network one last time after this update. Later updates don't ask again.`,
  },
  {
    id: `2026-12-27-release-0-14-217`,
    date: `2026-12-27`,
    title: `Exponential 0.14.217 for Mac, Windows and Linux, iPhone 0.14.164 and Android 0.14.190`,
    summary: `A computer shows up as one device, you choose whether it keeps working when the app is closed, and answers from the phone no longer get lost.`,
    body: `- **One computer, one device**: a computer that runs both the app and the background service is one entry in your devices, with its sessions and agents.
- **Run in the background**: a switch in the computer's settings decides whether sessions, CI and ARC keep working when you close the app. If it is off and sessions are still working, closing asks first.
- **Remove a computer**: removing a computer from your devices also ends its sign-in.
- **Answers from the phone**: an answer the server can't take yet is kept on the phone and sent by itself, and "You're offline" only shows when the phone really has no connection.
- **Text in cards**: selecting text in a question or plan card on the desktop no longer scrolls it.
- **iPhone**: text you typed is still there after the app crashed or was closed.
- **arcOS**: the Linux desktop, Exponential Desktop, is called arcOS now and moves over with its next update.`,
  },
  {
    id: `2026-12-27-arcos`,
    date: `2026-12-27`,
    title: `Exponential Desktop is arcOS`,
    summary: `The Linux desktop is called arcOS now: the package is arcos and the login screen says arcOS, and your settings come along.`,
    body: `- **arcOS**: the package is \`arcos\`, the programs are \`arcos-*\` and the login screen entry is arcOS. An installed Exponential Desktop moves onto it with its next update.
- **Your settings**: your folders move to \`~/.config/arcos\` (and the state, data and cache folders beside it) at your first login.
- **One manual step**: if the Updates button holds the update back, or the page says Up to date although you haven't got arcOS yet, run \`sudo apt update && sudo apt full-upgrade\` once.`,
  },
  {
    id: `2026-12-27-android-0-14-189`,
    date: `2026-12-27`,
    title: `Android 0.14.189`,
    summary: `Android no longer closes the app in the background while it tidies up older chats, and app widgets are easier to tap.`,
    body: `- **Fewer closes in the background**: the app is no longer closed in the background while it tidies up older chats.
- **App widgets**: the buttons of an app's home screen widget have larger tap areas.`,
  },
  {
    id: `2026-12-23-android-0-14-188`,
    date: `2026-12-23`,
    title: `Android 0.14.188`,
    summary: `Android no longer closes again and again after an update, and text you typed is still there after the app was closed.`,
    body: `- **No more crash loop after an update**: tidying up the local data of an account with a lot of data no longer needs memory the size of all that data, which could close the app again and again.
- **Your text stays**: what you typed in a chat is still there after the app crashed or Android closed it.`,
  },
  {
    id: `2026-12-22-release-0-14-216`,
    date: `2026-12-22`,
    title: `Exponential 0.14.216 for Mac, Windows and Linux, iPhone 0.14.163 and Android 0.14.187`,
    summary: `Apps send their own notifications and put a value on your home screen, and the iPhone and Android apps stay responsive with a lot of data.`,
    body: `- **App notifications**: an app sends you a push itself, without waking an agent, and a tap opens the app's screen.
- **Answer in the notification**: Done, a number or a short text on an app's notification is saved straight to the app's records.
- **App widgets on the home screen**: on iPhone and Android an app can show a value, such as a streak, and log with one tap or a typed value.
- **iPhone**: opening New issue or sending a message no longer freezes the app while it is syncing.
- **Android**: an open chat uses less memory in teams with many issues.
- **Voice on Linux**: the voice now also runs on AMD and Intel graphics cards.`,
  },
  {
    id: `2026-12-22-release-0-14-215`,
    date: `2026-12-22`,
    title: `Exponential 0.14.215 for Mac, Windows and Linux, iPhone 0.14.162 and Android 0.14.186`,
    summary: `Claude Opus 5.6 is the default in every app, and Android's issue pickers stay smooth while you type.`,
    body: `- **Opus 5.6**: every Claude session that never picked a model, and every one set to Opus, runs Claude Opus 5.6; the model pickers list Fable, Opus and Haiku.
- **Sonnet and Opus 5.5**: gone from every picker; a device, agent or session set to Sonnet runs Opus 5.6.
- **Android issue pickers**: the list no longer stutters while you search.`,
  },
  {
    id: `2026-12-21-opus-5-6`,
    date: `2026-12-21`,
    title: `Opus 5.6 is the default`,
    summary: `Every Claude session, team agent and the Assistant now run Claude Opus 5.6; the model pickers list Fable, Opus and Haiku.`,
    body: `- **Opus 5.6**: picking Opus, and every session that never picked a model, runs Claude Opus 5.6, on web, desktop, iPhone, Android and Exponential Desktop.
- **Fewer models**: Sonnet and Opus 5.5 are gone from every model picker. A device, agent or session set to Sonnet now runs Opus 5.6, nothing to change by hand.
- **genUI**: the hosted genUI models are Claude Haiku and Claude Opus.`,
  },
  {
    id: `2026-12-21-release-0-14-214`,
    date: `2026-12-21`,
    title: `Exponential 0.14.214 for Mac, Windows and Linux, iPhone 0.14.161 and Android 0.14.185`,
    summary: `Android stays steady in long chats, each device picks its teams, a password reset signs you out everywhere, and pictures pasted on Exponential Desktop arrive whole.`,
    body: `- **Android in long chats**: Android no longer runs out of memory when it opens or catches up on a long chat.
- **A device's teams**: each device's settings pick which teams can start sessions on it and which teams' CI it runs.
- **Password reset**: a password reset by email now signs you out of every browser, app and server signed in with your account.
- **Plans in your design system**: plan and question cards draw their previews in the design system their session uses.
- **Mac**: starting the app with Computer use on asks macOS for nothing; only turning the switch on does.
- **Exponential Desktop**: a large picture copied from an X11 app pastes whole, the Updates button also installs new dependencies, and the first-run wizard has Computer Use and Agent steps.
- **ARC**: pairing a new ARC with your computer needs the next ARC app; ARCs already paired keep working.`,
  },
  {
    id: `2026-12-21-plan-previews-design-system`,
    date: `2026-12-21`,
    title: `Plans paint in your design system`,
    summary: `A plan or question card now draws its previews in the design system its session uses, named above each preview.`,
    body: `- **Previews in your design system**: the previews in a plan or question card, on every page, use the design system version the session was pinned to, on web, desktop, iPhone and Android.
- **Named**: the caption above a preview names the design system and its version.`,
  },
  {
    id: `2026-12-21-device-teams`,
    date: `2026-12-21`,
    title: `A device's teams, on every app`,
    summary: `Each device's settings pick which teams can start sessions on it and which teams' CI it runs, the same on web, desktop, iPhone and Android.`,
    body: `- **Teams**: a device's settings list Sessions, CI and Members' Assistants, each with a team picker, on web, the desktop app, iPhone and Android. A phone shows Sessions only.
- **CI per team**: a device runs CI only for the teams you pick. A device whose runner was on now runs CI for every team you are in; one that was off runs none.
- **Your own devices**: you can always use your own devices, whatever teams they are shared with.
- **Agents and the CLI**: agents share and unshare a device per setting, and the CLI's devices share command does it from the terminal.`,
  },
  {
    id: `2026-12-20-release-0-14-213`,
    date: `2026-12-20`,
    title: `Exponential 0.14.213 for Mac, Windows and Linux, iPhone 0.14.160 and Android 0.14.184`,
    summary: `Computer use on the desktop app is asked once with one switch to take it back, every composer takes 25 images and files, and the iPhone's Devices page opens again.`,
    body: `- **Computer use, asked once**: on a Mac the system permissions are asked once and kept, grants you gave an earlier version carry over, and the device's Computer use switch takes your screen back at once.
- **25 per message**: the desktop app, iPhone and Android take up to 25 images and files in one message.
- **Every signed-in server**: on iPhone and Android, Needs you, Search, New, widgets and share read every server you are signed in to.
- **iPhone Devices**: the Devices page opens again.
- **New button**: no draft dot on the New button.`,
  },
  {
    id: `2026-12-20-computer-use-simpler`,
    date: `2026-12-20`,
    title: `Computer use, simpler: asked once, one switch, Esc and Stop`,
    summary: `Computer use is asked once per app and the answer is kept; one switch takes it back. Exponential Desktop no longer asks at every reply and its prompts no longer need Ctrl+Alt+Delete.`,
    body: `- **Asked once**: the first time Exponential (the app and the CLI together) wants your screen, it is asked once and the answer is kept across restarts, logins and updates: on a Mac the two system permissions, on Exponential Desktop one question.
- **One switch**: the device's Computer use switch takes your screen back at once, and Screen memory and voice follow it. On Exponential Desktop, **Settings › Privacy › Computer Use › Exponential** also takes your screen back from every chat.
- **Banner, Esc and Stop**: while an agent works on your screen the banner shows and Esc takes your screen back until its next turn. On Exponential Desktop the computer-use icon lists the chats on your screen, each with Stop, which holds until you log out.
- **Agent space only**: agents work only in their own agent space, and nothing is asked.
- **No more per-reply questions**: Exponential Desktop no longer asks at every reply, for a voice conversation or for a call, and its prompts answer to a click or Enter without Ctrl+Alt+Delete.
- **Mac update**: grants you gave to an earlier Exponential carry over; an older copy of the app keeps its permissions too.
- **Screen tools**: a run reaches its computer use, screen memory and code mode tools with its own token again.`,
  },
  {
    id: `2026-12-19-25-attachments`,
    date: `2026-12-19`,
    title: `Send up to 25 images and files in one message`,
    summary: `Every chat composer now takes up to 25 images and files together in one message, on the web, the desktop app, Exponential Desktop, iPhone and Android.`,
    body: `- **25 per message**: attach up to 25 images and files in any mix (it was four images and four files). The share sheet on iPhone and Android takes as many.
- **All of them reach the agent**: Claude Code and Codex get every one as a file on the machine running the session.
- **Same limits per file**: images up to 10 MB, files up to 50 MB.`,
  },
  {
    id: `2026-12-19-ede-0-2-60`,
    date: `2026-12-19`,
    title: `eDE: a clipboard manager, taskbar widgets, tooltips and a calm lock screen`,
    summary: `eDE 0.2.58 to 0.2.61: copy and paste work across all your apps, a fullscreen game keeps the pointer, a login started behind another screen no longer gets lost, and the desktop gets a clipboard manager, taskbar widgets, tooltips and a new lock screen.`,
    body: `- **Clipboard**: copying and pasting work between every app, the primary selection included; text from a password or a protected field never reaches older X11 apps.
- **Games**: a fullscreen game keeps the pointer on its own display.
- **Logging in**: a login started while another screen is in front waits for its displays instead of ending in safe mode.
- **Clipboard manager and taskbar widgets**: a clipboard history and taskbar widgets on Linux.
- **Tooltips**: every icon-only button names itself on hover.
- **Lock screen**: a calm lock screen with one column and a clear Unlock state.
- **Text fields**: the caret shows and blinks, and fields keep their text, caret and selection.
- **Menus**: a tall tray menu stops above the panel and scrolls, and app popups stay inside the work area.
- **Password and approval prompts**: only eDE itself can show them.`,
  },
  {
    id: `2026-12-18-ede-agent-spaces-window`,
    date: `2026-12-18`,
    title: `Exponential Desktop: every agent space in one window`,
    summary: `Super+G opens Agent spaces: every agent space live in one window, each full screen with a double-click; take over, hand back or stop from there.`,
    body: `- **Agent spaces window**: Super+G, All spaces in the computer-use tray or Agent spaces in the start menu opens one window with every agent space as a live tile, the agent's pointer included. Each tile shows what the session is doing now, with Take over, Full screen and Stop.
- **Full screen**: double-click a tile to fill its display with that space. The bar at the top goes to the previous or next space, takes over or stops; Escape goes back to all spaces.
- **Tray**: Watch is now Open, which shows that space full screen.
- **A normal window**: move it, resize it, maximise it or put it on another display; it replaces the small view in the corner.`,
  },
  {
    id: `2026-12-18-ede-ctrl-alt-delete`,
    date: `2026-12-18`,
    title: `Exponential Desktop: Ctrl+Alt+Delete for its own prompts`,
    summary: `Exponential Desktop's consent, screen-share, secret and password prompts answer only after you press Ctrl+Alt+Delete; then read the line at the top of the screen.`,
    body: `- **Ctrl+Alt+Delete**: a consent, screen-share, secret or password prompt of Exponential Desktop takes your answer only after you press Ctrl+Alt+Delete. No app ever receives that key.
- **Read the line at the top**: after Ctrl+Alt+Delete, Exponential Desktop says at the top of the screen what it armed ("Exponential Desktop prompt armed: administrator password"), or "This is not an Exponential Desktop prompt. Do not type a password here.", so a window that only looks like a prompt gives itself away. Over the lock screen it says "Locked by Exponential Desktop".
- **Virtual machines and remote desktops**: their window keeps Ctrl+Alt+Delete for itself; use its own Send Ctrl+Alt+Delete.
- **Keyboard grabs**: only the shell, its prompts and system apps you start from the menu can hold the keyboard over other windows; any other overlay takes it on a click.`,
  },
  {
    id: `2026-12-18-desktop-0-14-212`,
    date: `2026-12-18`,
    title: `The Mac app catches up, and the update notice on a Mac only holds back the asking`,
    summary: `Desktop 0.14.212 for macOS, Linux and Windows: Macs get everything from 0.14.211, the update notice on a Mac no longer blocks the rest of the app, and agent runs no longer share the app's macOS permissions.`,
    body: `- **macOS**: the Mac app gets everything from 0.14.211 (faster board switches, worktrees that are saved or removed but never both, a CI runner that keeps working during updates).
- **Update notice on a Mac**: while the update's permission notice is open, switching Computer use off and the banner still work; the notice holds back only the asking.
- **Screen access on a Mac**: agent runs and the commands they start no longer use Exponential's macOS privacy permissions. While Computer use is on, sessions with it see and control your Mac without a question per session.
- **eDE**: one + in the panel opens the New composer, and activating an app brings back its minimized and parked windows.
- **Getting started**: a refresh that returns the same answer no longer redraws the window.
- **Linux and Windows**: installed apps now offer updates automatically again.`,
  },
  {
    id: `2026-12-18-arc-tray-app`,
    date: `2026-12-18`,
    title: `ARC on your computer: one installer for Mac, Windows and Linux`,
    summary: `ARC.dmg, ARC-Setup.exe and a .deb or .rpm install ARC with the Exponential runner; Pip sits in the menu bar or tray and shows a code to scan with your phone.`,
    body: `- **Install**: one file per system installs ARC and the runner it uses, and starts it when you sign in.
- **First run**: scan the code with the ARC app on your phone, compare the code, then sign in to Claude or ChatGPT.
- **New phone**: Settings has Connect a new phone; the old phone stops using this computer.
- **Windows**: the installer is not signed, so Edge asks twice before it opens: Keep, then Keep anyway.
- **Mac**: the runner ARC starts answers to macOS for its own permissions and never uses ARC's.`,
  },
  {
    id: `2026-12-17-desktop-0-14-211`,
    date: `2026-12-17`,
    title: `Faster board switches, worktrees that are never saved and removed at once, and a CI runner that keeps working during updates`,
    summary: `Desktop 0.14.211 for Linux and Windows: board switches draw faster, a worktree is either saved or removed, never both, and the CI runner keeps taking jobs while an update waits.`,
    body: `- **IDE**: switching boards draws faster, and the expanded New composer gives its room to the text.
- **Worktrees**: a worktree is saved or removed, never both at once, and auto-push never puts a worktree snapshot on a public remote.
- **Agent runs**: a session's run no longer inherits your screen's display variables (DISPLAY, WAYLAND_DISPLAY, XAUTHORITY), and starting a run no longer fails now and then with "text file busy".
- **CI runner**: the CI runner keeps taking jobs while an update waits for busy sessions; a clean file cache and a run's own memory cap no longer hold sessions back.
- **Hosted repositories**: fetching an exp:// repository downloads only what is new and keeps no leftover pack.
- **Public repositories**: importing a public repository no longer uses your own git settings; a proxy or certificate authority set only in your user git config does not apply to it.
- **ARC**: a computer can listen for its person's phone, and one runner answers both Exponential and the ARC.
- **macOS and the CLI**: this release is for Linux and Windows; the Mac app and the CLI follow in a later release.`,
  },
  {
    id: `2026-12-16-macos-agent-permissions`,
    date: `2026-12-16`,
    title: `Agent runs on a Mac no longer share the app's screen access`,
    summary: `Desktop and CLI on macOS: an agent run and every command it starts answer for their own privacy permissions, so none of them can record the screen on the app's Screen Recording access.`,
    body: `- **Screen access**: agent runs on macOS no longer use Exponential's privacy permissions: macOS judges the agent's own program, and so for everything the app starts on a run's behalf (git, CI steps, sign-in, tools).
- **Still true**: with Computer use on, a session that has it sees and controls your Mac through the app, and macOS shows no question per run; the switch is stored on this Mac where programs of yours can change it. Your own Shell tab has the app's permissions, like any terminal. An agent can start another app that has permissions of its own. An agent CLI you start by hand in your tab runs with the tab's permissions.
- **Folder prompts**: repositories in Desktop, Documents or Downloads now ask for the agent's program.`,
  },
  {
    id: `2026-12-16-desktop-0-14-210`,
    date: `2026-12-16`,
    title: `Sign in for a signed-out agent login, screen memory off the disk, and eDE's start menu with every team's apps`,
    summary: `Desktop/CLI 0.14.210, eDE 0.2.55 and Android 0.14.183: a signed-out or expired agent login offers Sign in, screen memory is no longer kept in files, and eDE lists every team's published apps.`,
    body: `- **Agent logins**: a signed-out or expired agent login offers Sign in instead of Sign out on every client, and signing out an expired login works.
- **Screen memory**: screen memory is no longer stored in files an agent run can read. A crash dump of the app can still contain the newest frame.
- **Computer use on a Mac**: on macOS, computer use asks no question per run, and its switch is stored on the Mac, where your own programs can change it, so the switch does not yet protect you from a run.
- **CI on other systems**: a device that can't run CI shows one line in its settings: CI is only available on Linux.
- **Voice**: stopping the speech worker no longer crashes the desktop app.
- **eDE**: the start menu lists the published apps of every team, its first issue opens in its own window, the tray's device button shows the device's status with a Reconnect, and the theme is a quieter zinc.
- **Android**: Back from the Assistant's chat returns to Needs you.`,
  },
  {
    id: `2026-12-16-screen-tools-by-connection`,
    date: `2026-12-16`,
    title: `Screen tools reached by who holds the connection, not by a token`,
    summary: `Desktop and CLI: on Linux and macOS a run's computer use, screen memory and code mode are reached by who holds the connection, not by a token, so nothing a program can copy from a run lets it in.`,
    body: `- **Screen tools**: on Linux and macOS a run's screen tools are reached by who holds the connection, not by a token: nothing a program can copy from a run lets it in.
- **What still gets in**: anything that runs or relays inside the run: code the agent executes, a forwarding server the run starts (a dev-server proxy route, socat, an SSH forward: whoever reaches the forwarder reaches the run's access), a browser the run starts (the endpoint checks that requests come for its own address and not from a web page), and text written into pipes between the run's own processes.
- **Debuggers**: a debugger that may attach to your processes (Yama 0 on Linux, developer mode on macOS) owns any run.
- **macOS**: the peer is pinned by its start time, with a gap of an instant at connect.
- **Windows**: keeps the token in the environment.`,
  },
  {
    id: `2026-12-16-screen-memory-in-memory`,
    date: `2026-12-16`,
    title: `Screen memory stays in the app's memory`,
    summary: `Desktop: Screen memory keeps the last ten minutes of your screen in the app's memory only, so agent sessions on the same computer can no longer read it from disk. The old files are deleted at the first start.`,
    body: `- **Screen memory**: the last ten minutes of your screen (pictures and window titles) now live only in the desktop app's memory. No file holds them, so an agent session on the same computer cannot read them from disk.
- **Old files**: the files earlier versions kept in Exponential's data folder are deleted the first time the new version starts, whether Screen memory is on or off.
- **Restart**: quitting or restarting the app forgets the ten minutes.
- **Still true**: a picture your Assistant fetched stays in that conversation's transcript on the computer.`,
  },
  {
    id: `2026-12-15-screen-memory-known-limit`,
    date: `2026-12-15`,
    title: `Screen memory: a known limit`,
    summary: `While Screen memory is on, agent sessions on the same computer can read the last ten minutes of your screen from Exponential's data folder. A fix is in work.`,
    body: `- **Screen memory**: while it is on, the last ten minutes of your screen (pictures and window titles) are kept as files in Exponential's data folder on that computer, and any agent session running there can read them without asking you. Password managers, private browser windows and banking sites are left out.
- **Until the fix**: turning Screen memory off in the tray deletes the files. An update that keeps them out of reach of agent sessions is in work.`,
  },
  {
    id: `2026-12-15-android-memory`,
    date: `2026-12-15`,
    title: `Android uses about half the memory on large accounts`,
    summary: `Android 0.14.182: large accounts use about half the memory, so the app no longer runs out, and chat previews take two lines.`,
    body: `- **Android memory**: the Chats list keeps one copy of each preview, and long issue descriptions are cut for lists, so a large account uses about half the memory.
- **Chat previews**: previews in Chats take two lines.
- **Crash reports**: out-of-memory crashes are easier to trace.`,
  },
  {
    id: `2026-12-15-decision-cards-code-blocks`,
    date: `2026-12-15`,
    title: `Needs you as decision cards, code blocks that scroll, and design systems in the sidebar`,
    summary: `Android 0.14.181 and iOS 0.14.159 (after App Store review): Needs you is a column of decision cards you answer in place, code blocks in chat scroll sideways with a copy button, design systems sit in the sidebar, and Android uses much less memory on large accounts.`,
    body: `- **Needs you**: a column of decision cards you answer in place, also in the phone widgets.
- **Code in chat**: a long command in a code block scrolls sideways instead of being cut off, and every code block has a copy button, on every platform.
- **Design systems**: design systems sit in the sidebar's team tree and in the New list.
- **Android memory**: Android keeps one copy of a large account's chats in memory, so it no longer runs out.
- **Renames on phones**: owners can rename a team's address, a board's address and its issue prefix; old links keep working.`,
  },
  {
    id: `2026-12-15-renames-reconnect`,
    date: `2026-12-15`,
    title: `Rename teams and boards, and devices that stay connected`,
    summary: `Desktop and CLI 0.14.209: owners can rename a team's address, a board's address and its issue prefix while old links keep working, a device that loses its server connection reconnects on its own, and a new install next to a trusted one is approved without asking.`,
    body: `- **Renames**: owners can change a team's address, a board's address and a board's issue prefix. Old links, issue IDs and git remotes keep working.
- **Staying online**: a device whose server connection drops reconnects by itself, and restarts its link if it stays offline. Under Exponential Desktop the device keeps its heartbeat beside Home.
- **New installs**: a new desktop or CLI install of your account next to an already trusted one is approved by it, so encrypted chats open right away.
- **CI on the CLI**: hosted CI jobs run again on devices that use the CLI daemon.
- **Account picker**: the account picker with weekly limits is back, and a running chat picks its account in the + menu.
- **Exponential Desktop**: the Assistant opens your own conversation.`,
  },
  {
    id: `2026-12-14-plan-pages-held-prs`,
    date: `2026-12-14`,
    title: `Wider plan pages, and held pull requests go back to their agent`,
    summary: `Desktop and CLI 0.14.208: plan pages are as wide as the chat, a pull request on hold goes back to its agent instead of asking you, and the desktop sidebar no longer lists pull requests.`,
    body: `- **Plan pages**: a wide plan page matches the chat column, and its pictures are never cropped.
- **Held pull requests**: a pull request on hold goes back to its agent instead of asking you.
- **Desktop sidebar**: the Pull requests section is gone.
- **Cards**: an agent can withdraw or replace one of its earlier cards from any device.`,
  },
  {
    id: `2026-12-14-held-pr-cards-new-composer`,
    date: `2026-12-14`,
    title: `Held pull requests ask as a card, picture annotations, and the new composer`,
    summary: `Desktop and CLI 0.14.207, Android 0.14.180 and iOS 0.14.158 (after App Store review): a held pull request asks you as a question card, you can draw on pictures in cards you answer, New has a quieter composer with drafts, and phones' Needs you widgets show real titles.`,
    body: `- **Held pull requests**: a pull request waiting for you asks as a question card in Needs you.
- **Annotate pictures**: draw on a picture in a plan or question before you answer, on every platform.
- **New composer**: quiet tabs, a team filter and drafts; the team picker appears only for new chats.
- **Mark all read** on the Chats page.
- **New team**: a bigger, clearer repository step on the phones.
- **Widgets**: the Needs you widgets on Android and iOS show the titles you opened and follow every sync.
- **Lighter sync**: the desktop and iOS stream large sync responses instead of holding them in memory.
- **Desktop on X11**: drawing never waits for a window image.`,
  },
  {
    id: `2026-12-13-astra-inline-chips`,
    date: `2026-12-13`,
    title: `GPT-6.3 Astra for Codex, inline chips for repos, PRs and commits, and real cards for forwarded plans`,
    summary: `Desktop and CLI 0.14.206 and Android 0.14.177: Codex sessions default to GPT-6.3 Astra, messages show repositories, pull requests, branches, commits and CI runs as chips, a child session's plan or question appears as the real card in its parent chat, and a held pull request waits in Needs you.`,
    body: `- **Codex**: GPT-6.3 Astra is the default Codex model; the desktop manages Codex 0.177.3.
- **Inline chips**: repositories, pull requests, branches, commits and CI runs show as chips in messages, on every platform.
- **Forwarded plans and questions**: a child session's plan or question shows as the real card in the parent chat.
- **Holds**: a pull request you hold waits in Needs you, and hosted pull request links open the right repository.
- **Old CI runs** keep their status, jobs and suggestions.
- **Desktop on X11**: windows no longer stall for two seconds while presenting.`,
  },
  {
    id: `2026-12-12-board-chip-webhooks`,
    date: `2026-12-12`,
    title: `New issues start from their board, App webhooks on the desktop, and a lighter CI badge`,
    summary: `Desktop and CLI 0.14.205, Android 0.14.176 and iOS 0.14.157 (after App Store review): a new issue's board is its first property chip, App Express webhooks reach the desktop, scripts show their local edits, and the CI views read only the jobs they need.`,
    body: `- **New issue**: the board is the first property chip, on every platform.
- **App webhooks**: App Express webhook triggers reach the desktop through a local listener or the public relay, set up in a Webhooks sheet.
- **Scripts**: a script's local edits show their patch on the Script card.
- **Lighter CI views**: the CI badge counts only running jobs, and the run page reads only the jobs it shows, so big CI histories no longer slow the apps down.
- **Faster board switch**: switching boards on the desktop updates only the rows that change.`,
  },
  {
    id: `2026-12-11-steadier-under-load`,
    date: `2026-12-11`,
    title: `A steadier desktop under load, live apps, and MCP events`,
    summary: `Desktop and CLI 0.14.204 and Android 0.14.175: the desktop stays responsive under load and keeps slow work off its main thread, apps and MCP clients follow the team's events live, and Android sheets with lists scroll calmly; Android no longer runs out of memory at startup on a big CI history.`,
    body: `- **Steadier desktop**: under load the desktop redraws only what changed, switching boards answers faster, and saving settings, starting a hosted run, the speech worker and removing an account no longer block the window.
- **Keyboard**: Tab walks the desktop's controls with nothing focused, and Enter or Space opens a row's picker.
- **Live apps and MCP events**: apps listen to and emit team events, a board's kanban stays live inside MCP Apps hosts, and MCP clients can poll, stream or receive webhooks for events.
- **Quieter tabs**: tabs and segmented controls slide their indicator, and menus can pick several items.
- **Android**: bottom sheets with a list no longer bounce, lock up or close on a fling, and an untitled plan page is named by its heading.
- **Fix**: the CI badge reads only running jobs, so Android starts again on a team with a long CI history.`,
  },
  {
    id: `2026-12-10-local-genui-models`,
    date: `2026-12-10`,
    title: `Private local models for generated UI`,
    summary: `Desktop and CLI 0.14.203: a device can generate UI with your own local model, shared only with you over P2P, with Claude Haiku as the fallback.`,
    body: `- **Local genUI models**: import a model on your device; it runs on a pinned llama-server, always grammar-constrained, and only you can use it over P2P.
- **Fallback**: when the local model can't answer, Claude Haiku takes over.
- **Steadier sessions**: settings overlays stay on top, skills that are on by default reach every session, and an ended session is reported once.`,
  },
  {
    id: `2026-12-10-ci-runs-list`,
    date: `2026-12-10`,
    title: `CI as one runs list, issue links that open the right team, and steadier apps`,
    summary: `Desktop and CLI 0.14.202, Android 0.14.174 and iOS 0.14.156 (after App Store review): CI is one runs list with a job graph and logs on every platform, issue links open the issue's own team, and the apps no longer crash on too many open files or a closed chats index.`,
    body: `- **CI runs list**: the CI page is one list of runs; a run shows its job graph and logs, and the CI badge counts running jobs.
- **Issue links**: chat issue chips and #IDENT links open the issue in its own team.
- **Plan pages**: the page's question sits in a centred footer, clear of the floating button.
- **Quieter badges**: the Chats badge is always muted, and the Teams tree never shows a badge.
- **Fixes**: the desktop and CLI fail softly when out of file descriptors, Android survives a closed chats index, and eDE services react to their daemons instead of polling.`,
  },
  {
    id: `2026-12-09-quicker-frames`,
    date: `2026-12-09`,
    title: `Quicker frames on the desktop, a quieter idle eDE, and one picker`,
    summary: `Desktop and CLI 0.14.201 and Android 0.14.172: the desktop redraws only what changed and answers typing at once, an idle desktop and eDE stop drawing, and Move to board and sharing use the same picker everywhere.`,
    body: `- **Quicker desktop**: a frame redraws only what changed, and a keystroke's frame draws at once on Wayland.
- **Quiet when idle**: an idle desktop app stops drawing, and an idle eDE screen parks instead of re-rendering every refresh.
- **One picker**: Move to board and the share page open the same Select on every platform, with board glyphs and colours.
- **Fixes**: the CI page no longer rebuilds its tree on every session update, and pills in rows are properly round.`,
  },
  {
    id: `2026-12-09-desktop-0-14-200`,
    date: `2026-12-09`,
    title: `Shared agent memory, steadier sessions and a calmer desktop`,
    summary: `Desktop and CLI 0.14.200: agents share their memories across the team's devices, sign-in codes and missing rows no longer stall or end sessions, and one session write draws one frame.`,
    body: `- **Shared agent memory**: each run's memories go to the team, and every device imports its existing store once.
- **Steadier sessions**: an answered sign-in code no longer holds a pending update, a child holding work is never ended by a stale process report, and a run is no longer killed while its row refetches.
- **Agents**: every app has its agent, an agent can have a repository, and a trigger pauses after 3 identical failures.
- **Faster desktop**: one session write draws one frame, and a running workflow lays out only its own rows.
- **Clearer errors**: a refused sign-out or login removal shows the machine's own reason.`,
  },
  {
    id: `2026-12-08-one-settings`,
    date: `2026-12-08`,
    title: `One Settings dialog, sealed app writes, and a steadier desktop environment`,
    summary: `Desktop and CLI 0.14.199, Android 0.14.171 and iOS 0.14.155 (after App Store review): Settings is one dialog with search on every platform, apps write sealed like your own messages, and eDE stays responsive under load.`,
    body: `- **One Settings dialog**: navigation with search, This device, Devices and the team switcher in one place; phones show it as a full-screen list.
- **Sealed app writes**: a session an app starts and a card it answers leave sealed, like your own messages.
- **Chats**: phones follow the bottom only when you are there, with a hint for new messages, and no "waiting on" line while the tree is busy.
- **Find in chat**: counts only what the screen draws, and finds older sent inputs on the web.
- **CI Secrets**: a repository's CI secrets get their own section.
- **Steadier desktop**: eDE keeps its main loop free (captures, Xwayland and journald off the loop) and always restarts Xwayland; the desktop app survives a lost X server.`,
  },
  {
    id: `2026-12-07-settings-dialog`,
    date: `2026-12-07`,
    title: `Settings in one dialog, with search`,
    summary: `Settings open as one dialog over whatever you were looking at, on every platform: your pages, your devices and your teams in one list, and a search that finds any setting and lets you change it right in the results.`,
    body: `- **One dialog**: Settings open over the page you were on, with every page in one list on the left: you, this device, your other devices and your teams.
- **Team switcher**: the Team group's caption switches which team's settings you see.
- **Devices inside**: a device's settings, including its CI runner, models and Remove device, open inside the dialog.
- **Search**: type to find any setting across every page and change it right in the results; Open jumps to its page.
- **Phones**: the same list as a full-screen sheet, each page with its title in the top bar.
- **Links keep working**: every old settings link opens the dialog on its page.`,
  },
  {
    id: `2026-12-07-answer-in-the-card`,
    date: `2026-12-07`,
    title: `Answer in the card, chats that keep your place, and generated UI on your device`,
    summary: `Desktop and CLI 0.14.198, Android 0.14.170 and iOS 0.14.154 (after App Store review): you type a card's answer right in the card, chats keep your place when new messages arrive, and each device can pick the model that generates its UI.`,
    body: `- **Answer in the card**: a question or plan card has its own answer field; the composer no longer switches into an answer mode.
- **Chats keep your place**: reading older messages, a new one shows a hint instead of jumping; your own send scrolls to the bottom.
- **Generated UI**: pick a device's genUI model (Off, Claude Haiku or Sonnet, with a fallback).
- **Calls**: a voice call opens in your voice language.
- **CI**: the desktop runner pauses only for games, and a waiting update no longer stops CI before the restart is due.
- **Fixes**: Android approves plans again, iOS keeps the last line of wrapped list items, and the desktop no longer stalls while trimming memory.`,
  },
  {
    id: `2026-12-06-one-look`,
    date: `2026-12-06`,
    title: `One look on every device, action sheets on phones, and clearer CI waits`,
    summary: `Desktop and CLI 0.14.197, Android 0.14.169 and iOS 0.14.153 (after App Store review): buttons, fields, dialogs and type match on every platform, cards no longer nest inside cards, phones open menus as action sheets, and a CI job held by a paused runner says so.`,
    body: `- **One look everywhere**: buttons, text fields, dialogs, hairlines and type sizes match the web on desktop, iOS and Android.
- **Flatter cards**: questions, plans, decisions, comments and onboarding no longer put a card inside a card.
- **Phone menus**: a menu opens as a bottom action sheet, and a long press on a row opens its menu.
- **CI**: a job waiting on a paused runner says which runner and why, and agents see the same reason.
- **Devices**: the device page drops Recent jobs, and This device in the desktop's settings opens your device's page.
- **Chats**: a chat follows new messages consistently on every platform.`,
  },
  {
    id: `2026-12-06-genui-model`,
    date: `2026-12-06`,
    title: `A genUI model per device`,
    summary: `Pick the model that writes cards and views for sessions on a device: Off, Claude Haiku or Claude Sonnet, with a fallback when it is unavailable.`,
    body: `- **genUI model**: device settings on every app gain a genUI block next to Computer use. Off keeps today's behaviour; Claude Haiku or Sonnet run on the device's own Claude login.
- **generate_ui**: while a model is set, sessions on that device get a \`generate_ui\` tool. Every view it returns passed the Express compiler and the catalog checks; after two failed tries it uses the fallback, and if nothing works the session is told why.
- **Fallback**: choose Haiku, Sonnet or Off for when the model is unavailable.`,
  },
  {
    id: `2026-12-05-faster-desktop`,
    date: `2026-12-05`,
    title: `A faster, lighter desktop, a calmer CI page, and Waiting on`,
    summary: `Desktop and CLI 0.14.196, Android 0.14.168 and iOS 0.14.152 (after App Store review): the desktop scrolls and updates without lag and uses less memory, the CI run page gets a job filter, and a new Waiting on view on the web lists what needs you.`,
    body: `- **Faster desktop**: the sidebar scrolls smoothly, the CI page and long chat lists stay quick, and a session update redraws only what changed.
- **Less memory**: the desktop app returns freed memory regularly and keeps CI jobs lighter.
- **CI run page**: filter the job list, see full counts, and open the … menu on desktop; job details no longer sit in nested cards.
- **Waiting on**: a new view on the web of the questions, plans and checks that wait for you; agents withdraw cards they no longer need.
- **Updates**: a waiting desktop update stops CI only when the restart is actually due.`,
  },
  {
    id: `2026-12-04-app-express-clients`,
    date: `2026-12-04`,
    title: `Apps on App Express everywhere, design systems, and files in your answers`,
    summary: `Desktop and CLI 0.14.195, Android 0.14.167 and iOS 0.14.151 (after App Store review): apps run on the App Express engine on every platform, teams get design systems, and you can attach pictures and files when you answer a question or plan.`,
    body: `- **Apps on App Express**: every app runs on the new engine on web, desktop, iOS and Android, including apps that start sessions or create issues, after a consent card.
- **Design systems**: give your team its own look, edit it live, export it to CSS, Tailwind, SwiftUI, Compose or Figma tokens; agents pick it up.
- **Files in your answers**: attach pictures and files when you answer a question or a plan.
- **Teams**: leave a team from its settings, and pick several teams at once in the team picker.
- **Steadier phones**: fewer out-of-memory crashes on Android, and decision cards keep the header, composer and answer field visible.`,
  },
  {
    id: `2026-12-04-android-0-14-166`,
    date: `2026-12-04`,
    title: `Android 0.14.166: fewer out-of-memory crashes, decision cards stay usable`,
    summary: `Android 0.14.166: fewer out-of-memory crashes, and a tall plan or question card keeps the header, the composer and its answer field in view.`,
    body: `- **Fewer out-of-memory crashes**: the Chats list and the home widgets keep much less in memory on accounts with many sessions.
- **Tall cards stay usable**: a long plan or question keeps the session header and the composer in view, and shows the whole question.
- **The answer field stays above the keyboard**: typing in a question's Other field keeps it and Send answer visible, and a long answer wraps.`,
  },
  {
    id: `2026-12-03-app-catalogs`,
    date: `2026-12-03`,
    title: `Apps can bring their own components and theme`,
    summary: `An app package can now ship its own components, built from the standard ones, and its own theme, and they look the same on the web, desktop, iPhone and Android.`,
    body: `- **Own components**: an app brings a catalog of components composed from the standard set (an invoice page, a booking table), pinned to its exact content.
- **Safe by design**: these components only arrange what the app hands them; they never load data, call out or bring new drawing code.
- **Own theme**: an app's or catalog's theme builds on a built-in one and changes its colours, corners and spacing everywhere the app runs.`,
  },
  {
    id: `2026-12-03-web-chats-faster`,
    date: `2026-12-03`,
    title: `The web Chats list builds faster`,
    summary: `On accounts with many chats, the web app builds the Chats list without re-reading every message for every row, and the Android home-screen widget no longer re-reads every chat on each refresh.`,
    body: `- **Chats list (web)**: each row reads only its own chat's messages and read mark.
- **Android widget**: only a chat that changed is read again when the widget refreshes.`,
  },
  {
    id: `2026-12-03-ios-chats-no-freeze`,
    date: `2026-12-03`,
    title: `The iPhone Chats list no longer freezes`,
    summary: `On accounts with many chats, the iPhone app no longer freezes for seconds while it syncs or when you come back to it.`,
    body: `- **Chats list**: each row reads only its own chat's messages, so the list builds in milliseconds instead of seconds on a busy account.
- **Coming back**: returning to the app after a while no longer stalls it while the changes since then arrive.`,
  },
  {
    id: `2026-12-03-needs-you-no-freeze`,
    date: `2026-12-03`,
    title: `No more freezes from the sidebar's Needs you count`,
    summary: `The desktop app no longer stalls while it saves which devices may read your chats, on a full or busy disk.`,
    body: `- **Needs you stays live**: the sidebar and the app icon count Needs you without waiting for this device's trust file to reach the disk.
- **Full disks**: a disk that is full or slow no longer freezes the window for seconds.`,
  },
  {
    id: `2026-12-03-team-setup`,
    date: `2026-12-03`,
    title: `Setting up a team, step by step`,
    summary: `A new team now gets the same guided setup as your first one: name and image, board, people and devices, with anything optional skippable.`,
    body: `- **New team**: start it from the team switcher; take your linked GitHub repositories and shared servers over from the team you came from.
- **People**: invite by email, by link, or pick people from your other teams.
- **Devices**: choose which of your servers to share, with the sandbox shown before you share.
- **Joining**: an invite shows the team, who invited you and its members, then walks you through your devices; the same steps on web, desktop, iOS and Android.`,
  },
  {
    id: `2026-12-03-desktop-cli-0-14-194`,
    date: `2026-12-03`,
    title: `Desktop and CLI 0.14.194: steadier sessions`,
    summary: `Desktop and CLI 0.14.194: a session's agent is decided once at start, memory comes back after a session ends, a start refused for memory starts again by itself, failed MCP servers reconnect, and resumes are picked up.`,
    body: `- **The agent you chose**: a session's agent is decided once when it starts, never the machine's default.
- **Memory comes back**: sessions that ended give their memory back, and a start refused for lack of memory starts again by itself once there is room.
- **MCP servers reconnect**: a failed MCP server is reconnected and gets 90 seconds to connect.
- **Resumes are picked up**, and a message that was left without a run gets a new one.`,
  },
  {
    id: `2026-12-03-audio-player-inline`,
    date: `2026-12-03`,
    title: `Audio plays inline in chats and apps`,
    summary: `An audio player in a chat card or an app plays right where it is on desktop, Android, iOS and the web, and can start at a given moment.`,
    body: `- **Plays inline**: an uploaded recording in a chat card or an app plays in place on the desktop app and Android too; a file that can't play says so instead of staying silent.
- **Start at a moment**: an app can start a recording at the point a sound happened, and attachments carry their length, so the clock shows it before you press play.
- **Compact player**: a small play control with its clock fits at the end of a list row.`,
  },
  {
    id: `2026-12-03-android-chats-faster`,
    date: `2026-12-03`,
    title: `The Android Chats list builds faster`,
    summary: `On accounts with many chats, the Android app builds the Chats list in milliseconds while it syncs, instead of re-reading every message for every row.`,
    body: `- **Chats list**: each row reads only its own chat's messages and read mark, so a sync on a busy account no longer redoes the whole list's work for every chat.`,
  },
  {
    id: `2026-12-03-end-spares-working-sessions`,
    date: `2026-12-03`,
    title: `Ending a session no longer stops its working children`,
    summary: `A session below the one you end that is still working keeps running, finishes its turn, pushes and ends itself; every end now says who ended it and why.`,
    body: `- **Working children keep going**: ending a session stops only what is idle below it; a child mid-turn (and the sessions above it) keeps running and is told to finish, commit, push and end itself.
- **Every end says why**: a session that ends shows who ended it (a person, or the session that called End), why, and where its work is (its branch, and the leftover branch its device saves uncommitted work to).
- **Its parent hears the same**: the report a parent gets names who ended its child instead of a bare "Ended without a summary."`,
  },
  {
    id: `2026-12-03-computer-use-to-agents`,
    date: `2026-12-03`,
    title: `Computer use when you message an agent`,
    summary: `The composer's Computer use switch now also works when you message an agent, and the sessions it starts for you get it too.`,
    body: `- **Message an agent with Computer use**: the + menu shows the Computer use switch when you message an agent whose device offers computer use, on the home composer and in the agent's chat.
- **Kept for the conversation**: the switch starts from your conversation with that agent, and a change applies to it from that message on.
- **Sessions it starts**: sessions the agent starts for you follow the same setting.`,
  },
  {
    id: `2026-12-03-leave-team-lands`,
    date: `2026-12-03`,
    title: `Leaving a team takes you out of it`,
    summary: `After Leave team the app goes back to Home or your team list, and the team disappears at once from the team list, the switcher, the sidebar and Needs you.`,
    body: `- **No empty Members page**: once you leave, the app leaves the team's screens instead of staying on its member list.
- **Gone at once**: the team and its boards, sessions and members leave your device straight away and stay gone after sync.
- **On every app**: web, desktop, iOS and Android behave the same; if leaving fails you see why and nothing changes.`,
  },
  {
    id: `2026-12-03-design-systems`,
    date: `2026-12-03`,
    title: `Design systems for your team`,
    summary: `Settings › Design systems: your team's look as tokens, guidance and extensions, with a live specimen, an editor chat and imports from CSS, Tailwind, apps and screenshots.`,
    body: `- **Specimen**: every design system shows its components and two sample screens in light and dark, painted with that version's tokens.
- **Editor**: chat with an agent beside the live preview, or change colours, type, radius, spacing, motion and icons yourself; save a draft, publish a version, make it the team default.
- **Imports**: paste CSS variables or a Tailwind config, pick an app or an App Express package, or attach a screenshot; each import lists what it could not map or had to guess.`,
  },
  {
    id: `2026-12-03-apps-format-7-native`,
    date: `2026-12-03`,
    title: `Desktop and phones run apps on App Express`,
    summary: `Desktop, iOS and Android read every app as its format 7 App Express package: its actions run in the engine on the device, one checked transaction each.`,
    body: `- **Same engine everywhere**: a button in an app runs its action in the App Express engine on your device; a failed check changes nothing and its message shows as a toast.
- **Format 7 only**: the app screens read each app's format 7 version; editors preview the draft, everyone else runs the published version.
- **Offline**: records an action writes still queue while you are offline and land in one batch.`,
  },
  {
    id: `2026-12-03-answer-attachments`,
    date: `2026-12-03`,
    title: `Attach pictures and files when you answer`,
    summary: `Answering a question or a plan, you can attach pictures and files the way you do in the composer: pick them, paste them or drop them on the card.`,
    body: `- **Where**: in a question's free text, a plan question's own answer and the plan's notes, on the pinned card and the plan page.
- **Like the composer**: a picture leaves an [Image #N] marker where you typed, the X takes it back out, and the same limits apply.
- **The agent gets them**: they reach it with your answer, as files it can open and pass on.`,
  },
  {
    id: `2026-12-03-team-scope-picker`,
    date: `2026-12-03`,
    title: `Pick several teams without the picker closing`,
    summary: `The composer's team pill now stays open while you check teams, has All teams and Only this team shortcuts, and is the one place the pick shows.`,
    body: `- **Stays open**: check and uncheck as many teams as you like; Escape, a click outside or Done on phones closes it.
- **Shortcuts**: All teams and Only this team sit above the list; on a computer Space toggles the highlighted team and Enter closes.
- **One pill**: the row of team chips above the composer is gone; hover the pill (or ask VoiceOver/TalkBack) for every picked team.`,
  },
  {
    id: `2026-12-03-decision-card-full-question`,
    date: `2026-12-03`,
    title: `Read a long question in full`,
    summary: `A question pinned over the composer now shows all of it, wrapped and formatted, with its answers right below.`,
    body: `- **The whole question**: the open card wraps a long question over as many lines as it needs, with its formatting; a very long one scrolls inside the card while the answers stay in view.
- **Folded stays one line**: the folded card still shows the question's first line; a tap anywhere on it opens it.`,
  },
  {
    id: `2026-12-03-apps-format-7`,
    date: `2026-12-03`,
    title: `Apps run on App Express (format 7)`,
    summary: `Every app now runs as a format 7 App Express package: actions run as one checked transaction, and app editors write format 7 versions.`,
    body: `- **One engine**: on the web, an app's actions run in the App Express engine; a check that fails changes nothing and its message shows as a toast.
- **Your apps moved**: each app's published version and draft were converted to format 7; the old versions stay in its history.
- **Templates**: the gallery's apps install as signed format 7 packages.
- **Older apps on phones and desktop**: until those update, they keep running each app's last version from before today.`,
  },
  {
    id: `2026-12-02-local-app-install`,
    date: `2026-12-02`,
    title: `Install signed App Express apps from a file`,
    summary: `Desktop: New, App, Install from file installs a signed format 7 app on this device, after a consent sheet for its ports.`,
    body: `- **Install from file**: New, App, Install from file… checks the package's signature and content address, then shows what its ports may do; you allow each one.
- **Runs on this device**: actions run as one transaction each; a failed check changes nothing and its message shows as a toast. Mail and file writes leave only after a commit.
- **Local for now**: these apps stay on the device that installed them.`,
  },
  {
    id: `2026-12-02-merge-train-run-gates`,
    date: `2026-12-02`,
    title: `The merge train never lands a red batch`,
    summary: `A batch lands only once every check of its train run is green, also on a repository that names no required check, and a lock file merged into duplicate entries bounces.`,
    body: `- **Its own run gates it**: when the base names no required check, every check of the train's run must pass before the batch lands; a red one bounces it, a queued one waits.
- **Exactly what was tested**: the base moves to the tested commit itself, and no CI runner online is no longer read as a pass.
- **Lock files**: a \`Cargo.lock\` two PRs both changed that git merged into the same package listed twice bounces that PR on \`Cargo.lock\` instead of breaking the base.`,
  },
  {
    id: `2026-12-02-desktop-cli-0-14-193-android`,
    date: `2026-12-02`,
    title: `Desktop and CLI 0.14.193 and Android 0.14.165: a GPU that's busy is never written off`,
    summary: `Desktop and CLI 0.14.193 and Android 0.14.165: the desktop app keeps a busy GPU, and Android gets free 500 MB teams, file drops, one team picker and plans above the composer.`,
    body: `- **A busy GPU is never written off**: the desktop app no longer falls back to software rendering when the GPU is only busy, and "No usable GPU" says what it found and why.
- **Android catches up**: Exponential is free with 500 MB per team, drop files into any composer, one team picker everywhere with issue moves between teams, plans and questions above the composer, card links that open where they point, and the # menu listing every team.
- **Ultracode is gone** from every app.`,
  },
  {
    id: `2026-12-02-voice-busy-gpu`,
    date: `2026-12-02`,
    title: `Voice no longer gives up on a busy GPU`,
    summary: `A GPU that was busy for a few minutes no longer turns the voice off for a month, and No usable GPU now says what was found and why.`,
    body: `- **Busy is not slow**: a GPU that spoke fine here before is retried while another job keeps it busy, never written off; a warm-up that still beats real time speaks.
- **Says why**: the Speech row reads what the device found, such as \`No usable GPU · Intel UHD Graphics found: the voice runs on NVIDIA GPUs only on Linux\` or \`… has 2.1 GB: the voice needs 4.0 GB of GPU memory\`.
- **Back on**: machines that were written off as too slow test their GPU again.`,
  },
  {
    id: `2026-12-02-ultracode-removed`,
    date: `2026-12-02`,
    title: `Ultracode is gone`,
    summary: `The Ultracode switch is removed from the composer, device settings and agent settings on every platform.`,
    body: `- **One less switch**: the + menu, launch options and device settings no longer offer Ultracode; pick an effort instead.
- **Older apps keep working**: a session started from an older app runs at its picked effort.`,
  },
  {
    id: `2026-12-02-desktop-cli-0-14-192`,
    date: `2026-12-02`,
    title: `Desktop and CLI 0.14.192: your desktop app runs your team's git jobs`,
    summary: `Desktop and CLI 0.14.192: share the desktop app with a team, and its CI runner runs eCode's git jobs like the server daemon.`,
    body: `- **Share your desktop app with a team**: like a server; agents can share or unshare a device and switch its CI runner. See "Share your desktop app with a team" below.
- **The desktop runner runs eCode's git jobs**: pushes and merge-train landings on repositories hosted by Exponential run on a team's desktop app, not only on a server daemon.`,
  },
  {
    id: `2026-12-02-desktop-sharing`,
    date: `2026-12-02`,
    title: `Share your desktop app with a team`,
    summary: `The desktop app can now be shared with your teams like a server, and the agent can share or unshare a device and switch its CI runner for you.`,
    body: `- **Desktop sharing**: turn a team on under Sharing in a desktop device's settings; teammates' sessions on it run in the sandbox.
- **CI for shared teams**: a device's CI runner also serves the teams it is shared with.
- **Agents**: exponential_devices can share and unshare a device and switch its CI runner, with the owner's rights.`,
  },
  {
    id: `2026-12-02-desktop-runner-ecode-jobs`,
    date: `2026-12-02`,
    title: `Your desktop runner now also runs hosted repositories' git jobs`,
    summary: `A Linux computer running CI in its Exponential app now also plans, composes and lands CI for repositories hosted on Exponential, so they no longer need a separate daemon.`,
    body: `- **Hosted repositories work again**: the app's runner reads a push's pipeline, composes the merge train and squashes or rebases the pull requests it lands.
- **Same limits as jobs**: these git jobs run apart from the app's data, with your runner's memory cap.
- **Out of your way**: the heavy ones wait while a game or a full-screen app runs; quick reads always answer.`,
  },
  {
    id: `2026-12-02-plans-stay-open`,
    date: `2026-12-02`,
    title: `A new plan no longer closes a waiting one`,
    summary: `When an agent posts a second plan while another still waits on you, both stay open until you answer each.`,
    body: `- **Nothing lost**: an earlier plan, with its open questions, stays waiting above the composer and in Needs you when the agent posts another one.
- **Answer each**: step between the waiting plans and decide them one at a time.
- **Revisions stay one card**: an agent that rewrites its latest plan edits that card in place.`,
  },
  {
    id: `2026-12-02-decision-card`,
    date: `2026-12-02`,
    title: `Plans and questions wait above the composer`,
    summary: `A waiting plan or question now sits open right above the chat box, one page at a time, and the plan page reads the same way.`,
    body: `- **Right where you type**: a plan or question waiting on you is a quiet card directly above the composer, in every chat and session. Fold it to one row when you want the room.
- **One page at a time**: Back and Next step through the plan's pages; the last page, Review, lists your answers with a notes field, then Request changes or Approve.
- **The plan page pages too**: an outline of the pages on the left, the page with its steps on top, and the same Review at the end.
- **Fewer chips**: the waiting chips in the chat header are gone; Needs you shows how many pages and questions a plan has.`,
  },
  {
    id: `2026-12-02-no-side-pane`,
    date: `2026-12-02`,
    title: `No more side pane: tabs, details and settings as pages`,
    summary: `A chat's Issues, Sessions and Results tabs now fill the screen, and an opened issue, session or plan is its own page with Back.`,
    body: `- **Whole pages**: Issues, Sessions and Results switch the whole content instead of opening next to the chat.
- **Back**: an issue, a session or a plan you open is its own page; Back returns to where you were.
- **Session details**: the … menu of a chat has Session details: its device, model, account, branch, pull request and issues.
- **Settings pages**: Agent settings and App settings open as their own pages.
- **Apps**: the app editor keeps the chat next to the live Preview; Data, Events and Versions fill the screen.`,
  },
  {
    id: `2026-12-02-phone-tap-areas`,
    date: `2026-12-02`,
    title: `Easier to tap on phones`,
    summary: `Buttons, checkboxes, switches, chips and rows in agent cards now answer a tap anywhere within 44 points, without changing how they look.`,
    body: `- **Bigger tap areas**: on phones, small controls in agent cards answer taps around them up to 44 points, so you hit them more easily.
- **Same look**: nothing moves or grows on screen, and a tap that lands right on a neighbour still goes to that neighbour.
- **Everywhere**: the same in the phone-sized web app, on iPhone and on Android. The desktop app and wide windows stay as they are.`,
  },
  {
    id: `2026-12-01-device-models`,
    date: `2026-12-01`,
    title: `See and manage your device's local models`,
    summary: `Settings on the desktop app gain This device › Models: every model the machine holds, its size, state and download progress, also from your phone and the web.`,
    body: `- **This device › Models**: voice models (speech to text, voice activity, speech, wake word) and the speech runtime, each with its version, size and hardware need, plus how much disk they take.
- **Progress and errors**: a download shows its progress; a failed one shows why and can be retried right away.
- **From anywhere**: a desktop's settings on the web, iPhone and Android show the same list, and Retry reaches the machine.`,
  },
  {
    id: `2026-12-01-card-links-open-chats`,
    date: `2026-12-01`,
    title: `Links in agent cards open where they point`,
    summary: `A row, link or button in an agent's card that points at a chat of another of your teams now opens that chat.`,
    body: `- **Cards that link**: an agent's card (like the Assistant's Needs you list) opens the chat a row, link or button points at, also when that chat is in another of your teams.
- **Everywhere**: the same on the web, the desktop app, iPhone and Android.`,
  },
  {
    id: `2026-12-01-code-mode-built-ins`,
    date: `2026-12-01`,
    title: `Agents' scripts run commands and edit files`,
    summary: `Code mode scripts in Claude and Codex sessions can now run shell commands and read, edit and search files in the session's worktree, not only call tools.`,
    body: `- **Shell and files in one script**: an agent can batch shell commands, reads, edits, writes and searches in one script instead of one call each.
- **Same limits**: everything stays inside the session's worktree, with the session's own permissions, sandbox and time limits.
- **In the script card**: commands and file edits show as their own rows, like Ran command or Edited file.`,
  },
  {
    id: `2026-12-01-issue-refs-every-team`,
    date: `2026-12-01`,
    title: `Type # to find issues of all your teams`,
    summary: `The # issue search in every editor and composer now lists the issues of all your teams, your current team first.`,
    body: `- **Every team**: type # in a comment, a description or a chat and the list shows the issues of all your teams. Your current team's come first, then the others, each with its team's name.
- **Type the identifier**: typing another team's full identifier, like LAB-1, puts that issue on top.
- **Pills everywhere**: a #LAB-1 of another team now shows as a pill and opens its issue.`,
  },
  {
    id: `2026-12-01-team-picker-and-move`,
    date: `2026-12-01`,
    title: `One team picker, and issues move between teams`,
    summary: `Every place that picks a team or a board now uses the same picker with a smart default, and an issue can move to a board of another team.`,
    body: `- **One picker**: the chat composer, New issue and Share to show where things go in one pill. Open it to search every team and board; your recent ones come first.
- **Smart default**: it starts on the board or team you are looking at, then where you last were.
- **It reads along**: mention an issue (#EXP-12 or its link) or paste a GitHub repository link in a new chat or a new issue, and the pill moves to that team or board, flashes and says why. A pick by hand stays.
- **Keyboard**: ⌘⇧E (Ctrl+Shift+E) opens the picker where you are typing.
- **Move to another team**: Move to board lists the boards of all your teams. A dialog first shows what changes: the new identifier, status, labels, assignee, subscribers and relations.
- **What blocks a move**: an issue with a live session or an open pull request stays in its team until those are done.`,
  },
  {
    id: `2026-12-01-free-for-everyone`,
    date: `2026-12-01`,
    title: `Exponential is free, with 500 MB per team`,
    summary: `There is no paid plan any more: every team on the cloud gets unlimited members and widgets, 25,000 app records and 500 MB of storage.`,
    body: `- **No seats**: invite as many people as you like. The Team plan and its seat billing are gone.
- **500 MB per team**: attachments, session results, hosted repositories and CI logs share it. Settings → Storage shows the use and lets owners delete files.
- **Over 500 MB**: nothing is deleted. Everything stays readable; new uploads wait until the team is under its budget again.
- **More storage**: coming soon.
- **Self-hosted**: unchanged, free and without limits.`,
  },
  {
    id: `2026-12-01-drop-files-into-composers`,
    date: `2026-12-01`,
    title: `Drop files into any composer`,
    summary: `Drag files from your computer onto the Assistant, a chat or a comment box: the box lights up while you hover and the files attach like a pick.`,
    body: `- **Everywhere you attach**: the Assistant home, a new chat, every chat and an issue's comment box take dropped files, on the web, the desktop app, iPad and Android.
- **You see where they land**: while files hover a composer its border and fill light up; dropped images get their [Image #N] placeholder like a pasted one.
- **Same rules as the picker**: several files at once, the same size and count limits, the same messages when a file is refused.
- **No lost page**: on the web a file dropped beside the composer no longer opens in the tab.`,
  },
  {
    id: `2026-12-01-desktop-cli-0-14-191-android`,
    date: `2026-12-01`,
    title: `A sandbox for shared devices, faster tab switches, and a calmer CI page`,
    summary: `Desktop and CLI 0.14.191, Android 0.14.164 and iOS 0.14.150 (after App Store review): a sandbox for shared team devices, tab switches without waits, a calmer CI page, and code view on big repositories.`,
    body: `- **A sandbox for shared team devices**: sessions that teammates start on a shared machine run in a sandbox.
- **Tab switches without waits** on web and desktop; on Android the Assistant tab keeps its chat.
- **A calmer CI page**: Overview, Needs you and Running now, and a CI badge that means something.
- **Code view on big repositories**: every branch, slash-named branches open, the ref picker searches, and Go to file focuses its field.
- **Issue chips** in chat show their preview on hover again.
- **Apps**: an app's calls default to its own team, and app components draw on every platform.
- **Long sessions**: a capped transcript trims its oldest lines instead of freezing.`,
  },
  {
    id: `2026-12-01-device-page-account-limits`,
    date: `2026-12-01`,
    title: `Device page: every account shows its Fable limit and reset`,
    summary: `On the desktop app's device page each account now shows the same limits as on the web: 5h, Week and the Fable window, with when each window resets.`,
    body: `- **Same row everywhere**: the Accounts rows on the device page draw the same compact limits on the desktop app and the web: 5h, Week and the per-model window such as Fable, each with its percentage.
- **Reset times**: the 5h and Week bars say when they reset ("resets in 2d 11h") under the bar.
- **Lined up**: every account's bars sit at the same width, so they line up down the list. On a phone-sized browser they move under the email.`,
  },
  {
    id: `2026-12-01-web-opens-from-disk`,
    date: `2026-12-01`,
    title: `The web app opens from your browser's own copy`,
    summary: `Reloading the web app shows your boards, chats and issues at once from a copy kept in the browser, and it opens and reads without a connection.`,
    body: `- **Opens at once**: a reload or a new visit paints your teams, boards, issues and chat list from a copy in the browser, then catches up with the server.
- **Reads offline**: with the server out of reach the app still opens and shows what it last synced, under the "Can't reach the server" banner. Changes still need a connection.
- **One tab keeps the copy**: other tabs of the same browser load from the server as before.
- **Signing out removes it**: the copy is per account, and a sign-out or another account signing in deletes it from the browser. Sealed chat content is stored sealed.`,
  },
  {
    id: `2026-12-01-ci-overview`,
    date: `2026-12-01`,
    title: `A calmer CI page`,
    summary: `The CI page opens on an overview: what needs you, what is running now, then every finished run by day. The CI badge counts only what needs you.`,
    body: `- **Overview first**: Needs you lists your open pull requests whose checks failed or that the merge queue sent back or put on hold, plus any release build that failed, each with Open log or Resume. Running now shows the merge queue's batch with its time left and every live run.
- **One list, one filter bar**: finished runs are grouped by day, with a Kind filter (pull requests, merge queue, releases, branches) in place of the old Pull requests and Releases tabs.
- **Merge queue**: one caption per repository instead of four number tiles; repositories with nothing queued fold into Quiet.
- **The CI badge**: it counts only what needs you, and shows nothing otherwise. It no longer counts old branches whose last run failed.`,
  },
  {
    id: `2026-11-30-apps-team-default`,
    date: `2026-11-30`,
    title: `Apps start sessions in their own team`,
    summary: `An app's button that starts a session or calls an Exponential operation now runs in the app's team without naming it.`,
    body: `- **Team by default**: an app's Exponential operations that take a team (starting a new session, team events, devices, apps) use the app's own team when the package names none, so a package works in any team it is installed in.
- **The app's team in packages**: the new \`exp:team\` source gives a package its team's id, slug and name, read in an action as \`data.team.id\`.`,
  },
  {
    id: `2026-11-30-device-sandbox`,
    date: `2026-11-30`,
    title: `A sandbox for shared team devices`,
    summary: `Teammates' sessions on a machine you share with your team now run in a sandbox: no access to your files, logins, local network or screen.`,
    body: `- **Sandbox switch**: Device settings of a shared server have a Sandbox switch. The first share turns it on, and turning it off asks first.
- **What a sandboxed session sees**: its own worktree, a separate copy of the repository per team, its team's build caches and one login's short-lived token. It reaches the internet, but not your home folder, SSH keys, other logins, your local network, VPN, docker or screen.
- **Allowed hosts**: let sandboxed sessions reach chosen hosts on your network, such as a package registry, as host:port.
- **Badges**: shared devices show Sandboxed, Full access or Sandbox unavailable, and a sandboxed session says so in its header.
- **Already shared machines**: the sandbox is on for them now, and their owners get a notification. It runs on Linux servers; elsewhere teammates' sessions wait until the owner allows full access.`,
  },
  {
    id: `2026-11-30-desktop-cli-0-14-190-android-ios`,
    date: `2026-11-30`,
    title: `Repositories without GitHub, GitHub sync, and long chats that open on the newest message`,
    summary: `Desktop and CLI 0.14.190, Android 0.14.163 and iOS 0.14.149 (after App Store review): hosted repositories without GitHub, Sync with GitHub, the merge train saying why it waits, and long chats that open on their newest messages.`,
    body: `- **Repositories without GitHub**: start a repository hosted by Exponential, push to it and add CI steps, on every platform.
- **Sync with GitHub**: mirror a repository to GitHub, or import one once, from its Settings or when you create it. A repository's visibility and renames follow GitHub.
- **The merge train says why it waits**: a pill names the GitHub error or the missing check, only checks from the pull request's current head count, and cancelled checks no longer block.
- **Long chats open on their newest messages**, without jumping to older cards and back.
- **Teams on phones** is a flat list of edge-to-edge rows, like Chats.
- **Desktop updates on an idle machine**: an update no longer holds new sessions when nothing is running, a leftover process holding memory after a restart no longer blocks every new start, and the app logs why it quit.
- **An offline device says so**: when a session's device is offline the sender is told right away, its parent hears it once instead of waiting silently, and a late wake-up says when it was due.
- **Move an issue to another board**: agents move an issue to another board of its team over MCP; it gets a new identifier and keeps its comments, attachments and links.
- **App screenshots**: status dots draw as dots, and an app package can't use a component some platform can't draw.
- **iOS 0.14.149**: Inter, the same key symbols as your other devices, and the CI page around the merge queue reach iOS after App Store review.`,
  },
  {
    id: `2026-11-30-code-tab`,
    date: `2026-11-30`,
    title: `Browse your code in Exponential`,
    summary: `Every repository page opens on a Code tab now: browse folders and files, read blame, jump to any file with t and follow a file's history, on the web, desktop and phones.`,
    body: `- **Code tab**: pick a branch or tag, see the latest commit, how many commits it has and every folder's files with their last change, and read the README below.
- **Files**: line numbers you can link to (\`#L16-L22\`), Blame, Markdown preview, Raw, Copy and Download; images show inline, large, binary and Git LFS files say so.
- **Go to file**: press t (or the search button) and type a few letters of any path.
- **Commits**: a new tab with every commit by day; History on a file or folder opens it for that path.
- **Phones**: folders and files open as pages you drill into, with the same tabs scrolling sideways.`,
  },
  {
    id: `2026-11-30-long-chats-open-without-a-jump`,
    date: `2026-11-30`,
    title: `Long chats open on their newest messages`,
    summary: `Opening a long chat no longer jumps to older answered plan cards and back, and answered cards no longer pile up at the top.`,
    body: `- **No jump on open**: a long chat stays on its newest messages while its full transcript loads, even on a slow connection.
- **Cards in place**: answered plan and question cards appear next to the step that posted them as older messages load, never stacked at the top.
- **Whole conversation at once**: a chat no longer shows only your own messages for a moment before the agent's replies appear.`,
  },
  {
    id: `2026-11-29-start-without-github`,
    date: `2026-11-29`,
    title: `Start without GitHub: host your code and run CI on it`,
    summary: `Getting started now creates a repository hosted on Exponential, pushes your code to it and runs CI on your own computer. GitHub is optional.`,
    body: `- **Create a repository**: Getting started's second step creates a repository hosted on Exponential. Connecting GitHub moves to the end and is optional.
- **Push your code**: \`exponential repo add <team>/<name>\` adds the remote in your project's folder (\`--create\` creates the repository), then \`git push\`.
- **Run CI on this computer**: adding a device offers the switch on Linux desktops and servers.
- **See CI pass**: a chat on a hosted repository without CI proposes a starter pipeline in its pull request.`,
  },
  {
    id: `2026-11-29-github-sync`,
    date: `2026-11-29`,
    title: `Sync hosted repositories with GitHub`,
    summary: `A hosted repository can now mirror to GitHub on every change, or import a GitHub repository once.`,
    body: `- **Mirror to GitHub**: every push, new or deleted branch and landing reaches the mirror within about a minute. Exponential stays the source.
- **Import once**: copy a GitHub repository, even a large one, into a new hosted repository.
- **Sync status**: the repository's Settings show the last sync and any error. A failed sync is also an event in your team's stream.
- **Other hosts**: mirrors to GitLab or Gitea use a deploy token stored encrypted for that repository.`,
  },
  {
    id: `2026-11-29-hosted-repos-cleaner-trains`,
    date: `2026-11-29`,
    title: `Hosted repositories: tidier merge queue, one CI run per landing`,
    summary: `A landing on a hosted repository runs CI once, leaves no merge queue branch behind, and its pull request replies show your own CI's checks.`,
    body: `- **One CI run per landing**: a pull request the merge queue lands no longer runs CI a second time on the default branch when the queue already tested that commit.
- **No leftover branches**: the merge queue deletes its \`exp-train/…\` branch once a batch lands or stops.
- **Checks on hosted pull requests**: agents read your own CI's checks on a hosted pull request instead of a note about GitHub.
- **Repository sharer**: whoever creates a hosted repository can manage it, as with a connected GitHub repository.`,
  },
  {
    id: `2026-11-29-apps-and-cards-a2ui-1`,
    date: `2026-11-29`,
    title: `Apps and cards speak A2UI 1.0`,
    summary: `Apps and cards now speak A2UI 1.0; your apps and chat cards move over on their own.`,
    body: `- **A2UI 1.0**: apps and cards now speak A2UI 1.0, and only that. Your apps and chat cards move over on their own.
- **Older encrypted cards**: a card from before this release in an encrypted chat cannot be moved and shows a short line instead of its view; its title, question and plan text stay.`,
  },
  {
    id: `2026-11-29-desktop-cli-0-14-189-android-ede`,
    date: `2026-11-29`,
    title: `The CI page around the merge queue, Inter on your phone, and a smoother desktop`,
    summary: `Desktop and CLI 0.14.189, Android 0.14.162 and Exponential Desktop 0.2.42: the CI page built around the merge queue, Inter on Android, a desktop app that stays responsive, and the Windows app again.`,
    body: `- **The CI page around the merge queue**: Merge queue, Pull requests, Releases and Runners, and pull request rows fold their runs.
- **Code views**: files and blame from GitHub and hosted repositories load faster and look like GitHub's.
- **Inter on Android**: the same typeface, sizes and spacing as the web, with real italics. iOS follows after App Store review.
- **A smoother desktop app**: no more freezes while a busy machine syncs, and idle windows stop redrawing on X11.
- **Windows is back**: the Windows app updates to 0.14.189.
- **Exponential Desktop 0.2.42**: System Settings' Exponential category opens your account and team pages, taskbar buttons group by application, and computer-use steps are easier to read.`,
  },
  {
    id: `2026-11-29-smoother-desktop`,
    date: `2026-11-29`,
    title: `A smoother desktop app on busy machines`,
    summary: `The desktop app no longer freezes for seconds while sessions, messages and devices sync on a machine running many agents.`,
    body: `- **Session pickup off the main thread**: deciding which sessions this machine runs now happens in the background, so a busy machine's disk no longer stalls the window.
- **A lighter sidebar**: the sidebar no longer copies every session and pull request on each update, and its CI and repository marks are reused until a run or pull request moves.
- **A lighter session dock**: the dock and the composer stop rereading this machine's run records on every frame.`,
  },
  {
    id: `2026-11-28-ci-merge-queue`,
    date: `2026-11-28`,
    title: `The CI page, sorted out`,
    summary: `CI has four tabs now: Merge queue, Pull requests, Releases and Runners. The merge queue shows what is being tested, what is next, what was sent back and why, and what landed.`,
    body: `- **Merge queue first**: what is being tested right now, on which commit of main, and about how long it has left; what is next in line; what was sent back, with Open log one click away; what landed.
- **"Merge train" is now "Merge queue"** everywhere you see it.
- **Pull requests**: one row per pull request with its latest result and its place in the merge queue.
- **Releases**: tag builds, release suites, nightlies and runs on main, on their own tab.
- **Run pages say why they ran**: a merge queue run lists each pull request it tested and what happened to it.`,
  },
  {
    id: `2026-11-28-inter-on-phones`,
    date: `2026-11-28`,
    title: `Inter on iPhone and Android`,
    summary: `The iOS and Android apps now draw their text in Inter at the same sizes and spacing as the web and desktop apps, and agent views on phones use it too.`,
    body: `- **One typeface everywhere**: iPhone and Android switch from the system font to Inter, the face of the web and desktop apps.
- **The same type scale**: body, labels, captions and titles use the shared sizes with the web's letter spacing, and Dynamic Type still scales them on iPhone.
- **Agent views match**: generated views and their controls on phones draw Inter as well.`,
  },
  {
    id: `2026-11-28-lighter-linux-desktop`,
    date: `2026-11-28`,
    title: `Lighter desktop app on Linux`,
    summary: `On Linux the desktop app now sits at almost no CPU while nothing changes, and its first window opens faster.`,
    body: `- **Idle means idle**: a still window stops redrawing until something changes, so it uses a fraction of the CPU it did.
- **Faster start**: the app picks its graphics card without starting OpenGL first and reads the system fonts in the background.
- **Less memory**: about 25 MB less and less than half the threads.`,
  },
  {
    id: `2026-11-28-ede-taskbar-ungrouped`,
    date: `2026-11-28`,
    title: `One taskbar button per window, if you like`,
    summary: `Exponential Desktop: System Settings › Panel can turn off "Group windows by application" to give every window its own taskbar button, a raised window stops flashing at once, and hovering an app with no windows shows no empty preview.`,
    body: `- **Group windows by application**: switch it off in System Settings › Panel and each window gets its own button, next to its app's other windows; a pinned app without a window keeps its launcher. The choice is remembered.
- **Flashing stops when you answer**: when one of an app's windows comes to the front, its taskbar button stops flashing, as in Cinnamon.
- **No empty previews**: hovering an app whose windows are not open (yet) shows no blank thumbnail box.`,
  },
  {
    id: `2026-11-28-readable-computer-use-steps`,
    date: `2026-11-28`,
    title: `Readable computer-use steps`,
    summary: `A computer-use session's steps now read as words everywhere you see them: "Taking screenshot", "Typed", "Clicked" instead of tool names like mcp__computer__type.`,
    body: `- **Readable steps**: screenshots, clicks, typing, keys, scrolling, dragging, windows, the clipboard and app launches each read as a short caption, in the tense the step is in.
- **Everywhere**: the computer-use tray, the session area and the transcript on the web, desktop, iPhone and Android read the same words.`,
  },
  {
    id: `2026-11-28-desktop-cli-0-14-188`,
    date: `2026-11-28`,
    title: `Quiet check-ins on your machines, and the same ⌘ everywhere`,
    summary: `Desktop and CLI 0.14.188: agents on your computers and servers end a quiet check-in right away, and shortcut keys draw their symbols from one bundled font.`,
    body: `- **Quiet check-ins stay quiet on your machines**: the desktop app and the CLI end an agent's turn as soon as it has nothing to say, with no repeated tries. See "Quiet check-ins stay quiet" below.
- **The same key symbols everywhere**: ⌘, ⌥, ⇧ and the arrows in shortcut keys draw from one bundled font instead of whatever the system has.
- **Everything from 0.14.187**: the AppImage on Ubuntu 22.04 and other older Linux systems.`,
  },
  {
    id: `2026-11-28-genui-event-args`,
    date: `2026-11-28`,
    title: `Menus and toggles in agent views answer right`,
    summary: `A pick in a menu now reaches the agent's or the desktop's function with the item you picked, and a toggle with only a change action responds to a click on every platform.`,
    body: `- **Menus pass your pick**: a menu whose item runs a function hands it the item you picked instead of nothing.
- **Toggles respond**: a toggle that only reacts to a change now takes the click on the desktop app, iOS and Android, like on the web.
- **Voice tray Mute is a toggle again**: in Exponential Desktop's Voice tray, Mute stays pressed while you are muted.`,
  },
  {
    id: `2026-11-28-quiet-check-ins`,
    date: `2026-11-28`,
    title: `Quiet check-ins stay quiet`,
    summary: `A team agent's check-in with nothing new now ends right away: no repeated tries, no note in your name and no filler reply in the chat.`,
    body: `- **Quiet ends the turn**: when an agent has nothing to say, its turn stops right there, every time.
- **No filler**: a scheduled or event check-in is never pushed into a reply like "Nothing new since the last update."
- **No notes in your name**: a note the device hands the agent is no longer shown as your own message.
- **No echoed results**: a reply that only repeats what a tool returned is not posted.`,
  },
  {
    id: `2026-11-27-desktop-cli-0-14-187-ede-0-2-41`,
    date: `2026-11-27`,
    title: `Linux AppImage on older distros, and a fresh Exponential Desktop`,
    summary: `Desktop and CLI 0.14.187 and Exponential Desktop 0.2.41: the AppImage runs on Ubuntu 22.04 and other older Linux systems, and eDE gets the Voice and computer-use tray items, Cinnamon's taskbar and System Settings.`,
    body: `- **The AppImage on older Linux**: it is built on Ubuntu 22.04 now, so it starts on systems with glibc 2.35 or newer.
- **No black window on older graphics drivers**: on Mesa older than 24 without a GPU, the app draws with OpenGL instead of Vulkan.
- **Exponential Desktop 0.2.41**: a Voice tray item to call your Assistant, a computer-use tray item to watch, pause or take over, taskbar buttons you can drag, and System Settings in one window with a category grid and search.
- **CI and repositories look like the rest of the app**: the same header, switcher, rows and pickers as your boards and devices.`,
  },
  {
    id: `2026-11-27-ci-repo-one-look`,
    date: `2026-11-27`,
    title: `CI and repositories look like the rest of the app`,
    summary: `The CI page, a run and a repository's page now use the same header, switcher, rows and pickers as your boards and devices.`,
    body: `- **One switcher**: Runs, Merge train and Runners use the same switcher as a board's All issues and My issues.
- **Plain pickers**: the run filters are three ordinary pickers (status, repository, source) in one row.
- **A repository's runs**: its Runs tab lists runs exactly like the CI page, grouped by day.
- **Familiar headers**: CI and a repository get the device page's heading on wide screens; a run page has no breadcrumb, like an issue.`,
  },
  {
    id: `2026-11-27-ede-taskbar-drag`,
    date: `2026-11-27`,
    title: `Taskbar buttons you can drag, and windows that ask for you`,
    summary: `On Exponential Desktop you drag taskbar buttons into your own order, a window that needs you flashes its button, and the button's menu puts a window on every workspace.`,
    body: `- **Drag to reorder**: drag a taskbar button onto another to move it there. Pinned apps keep their new order after a restart; pinned and running apps stay in their own groups, as on Cinnamon.
- **Windows that need you**: when a window asks for attention (a chat message, a finished download, an app that may not take the focus by itself), its button flashes and stays highlighted until you look at it. A click brings that window forward.
- **Visible on all workspaces**: right click a button for Visible on all workspaces, or Only on this workspace for a window that is already there.`,
  },
  {
    id: `2026-11-27-ede-cu-stop-parks`,
    date: `2026-11-27`,
    title: `Stop in the computer-use tray stays stopped`,
    summary: `On Exponential Desktop, Stop in the computer-use tray now turns computer use off for that session until you allow it again; the agent is told it was stopped instead of opening a new space.`,
    body: `- **Stop stays stopped**: Stop ends the agent's space and keeps that session's computer use off. Its next step comes back to the agent as "stopped by user", so it can tell you instead of quietly starting over in a new space.
- **Allow computer use again**: the stopped session stays in the computer-use tray, in its popup and its right-click menu, until you allow it again; the next step then gets a new space.`,
  },
  {
    id: `2026-11-27-ede-voice-tray`,
    date: `2026-11-27`,
    title: `Voice in the tray`,
    summary: `On Exponential Desktop a Voice icon in the taskbar calls your Assistant: the call's wave, what was said, Mute, Open chat and End, and the voice settings on a right click.`,
    body: `- **A Voice tray item**: on your voice device the taskbar shows a Voice icon. Click it to call the Assistant; during a call it shows the wave, the timer, the last lines said, Mute, Open chat and End.
- **The voice menu on a right click**: wake word, microphone mute, meeting mode and Voice settings, the same rows as the tray menu had.
- **One icon**: the app no longer adds its own tray icon on Exponential Desktop.`,
  },
  {
    id: `2026-11-27-ede-cu-tray`,
    date: `2026-11-27`,
    title: `Background computer use in the tray`,
    summary: `On Exponential Desktop the taskbar's computer-use icon shows what an agent does in its space: a live picture, its steps, and Stop, Pause, Watch and Take over.`,
    body: `- **A tray item for computer use**: while an agent works in its own space, the taskbar shows a computer-use icon. Click it for a live picture of the space, the session and its latest steps; right click for the same actions as a menu.
- **Pause and take over**: Pause stops the agent's clicks and keys in its space until you resume. Take over lets you drive the space yourself through its view; Hand back gives it to the agent again.
- **Stop ends the space**, never the session; Watch pins the live view at the bottom right.`,
  },
  {
    id: `2026-11-27-desktop-cli-0-14-186-android`,
    date: `2026-11-27`,
    title: `CI and repositories in the app, one header everywhere, and your Assistant on a team's machine`,
    summary: `Desktop and CLI 0.14.186 and Android 0.14.161: a CI page and repositories in the sidebar, the same header on every page, Confirm it's you, and file copies between your machines. iOS 0.14.148 follows after App Store review.`,
    body: `- **CI in one place**: a CI page lists your runs and GitHub Actions together, and repositories sit in the sidebar and on the Teams tab. See "CI: our runs and GitHub Actions in one place" and "Repositories in the sidebar" below.
- **The desktop app runs CI on Linux**: turn on Run CI jobs for a Linux computer and its app runs your team's pipelines, and CI secrets reach only trusted runs. See "The desktop app runs your CI on Linux" below.
- **One header everywhere**: every page has the same round back button, the title on the left and round actions on the right, on web, desktop and phones.
- **Confirm it's you**: adding a passkey on an older sign-in asks you to confirm it's you, then carries on.
- **Your Assistant on a team's machine**: run your private Assistant on a server shared with your team, once its owner allows it.
- **Copy files between your machines**: agents copy a file or folder from one of your machines to another over P2P.
- **Quiet schedule ticks**: a run of quiet scheduled check-ins is one line.
- **MCP**: Claude and other MCP hosts get your team's skills, follow sessions as tasks and ask before deletes.
- **Hosted repositories**: pull requests on repositories hosted by Exponential land through the merge train, and a restore takes a fresh backup first.
- **Everything from 0.14.185**: Teams as one tree on phones, Dismiss in Needs you, and ended chats keep their transcript.`,
  },
  {
    id: `2026-11-27-ede-session-area`,
    date: `2026-11-27`,
    title: `Your running sessions in the taskbar`,
    summary: `On Exponential Desktop the taskbar shows the sessions your sidebar's Active list shows; approve, stop or open them from there, and the Assistant is one window on Super+A.`,
    body: `- **Sessions in the taskbar**: the sessions running or waiting on you sit as chips at the right of the taskbar, the same ones as the sidebar's Active list.
- **Answer in place**: click the chips for each session's latest steps, Stop, Open, and Approve or Decline a waiting plan or pick a question's answer; right click for All chats and Needs you.
- **One Assistant window**: Super+A or the taskbar's Assistant button brings up the Assistant, and the start menu's composer sends into it. It comes back after a restart.
- **The start menu fits**: on small screens it shrinks to the screen and its lists scroll.`,
  },
  {
    id: `2026-11-27-ci-page`,
    date: `2026-11-27`,
    title: `CI: our runs and GitHub Actions in one place`,
    summary: `A CI row under Devices (on phones: More › CI) lists every run across your teams, ours and GitHub Actions alike, by commit and by day, with the merge train and the runners beside them.`,
    body: `- **One list**: runs from Exponential's CI and from GitHub Actions side by side, titled by their commit and grouped into In progress, Today and earlier days; filter by Running, Failed or Mine, by repository and by source.
- **The CI row's badge**: it counts your runs that failed until they run green again; while yours run, it shows them muted.
- **Merge train and Runners tabs**: what waits to land, and each runner with its labels, busy slots and queue.
- **Run page**: the commit, branch, pull request and runner at a glance, one button to re-run what failed (or cancel while it runs), the first error line of a failed job, and Fix with an agent, which opens a chat on that repository with the failing job named.`,
  },
  {
    id: `2026-11-27-device-file-transfers`,
    date: `2026-11-27`,
    title: `Copy files between your own machines`,
    summary: `Agents copy a file or folder of any size from one of your machines to another over P2P, resumable and checksummed, with no prompt.`,
    body: `- **Machine to machine**: a session sends a file or folder between two of your own computers running the app or the CLI daemon, end-to-end encrypted, without passing through Exponential's servers or a size limit.
- **Picks up where it stopped**: a dropped connection or a restart continues the copy, and every file's checksum is verified when it lands.
- **Your machines only**: another person's machine is always refused; keys, credentials and Exponential's own data are never sent, and a copy never overwrites what is already there.`,
  },
  {
    id: `2026-11-27-repositories-in-navigation`,
    date: `2026-11-27`,
    title: `Repositories in the sidebar`,
    summary: `Your team's repositories now sit in the sidebar and on the Teams tab beside boards, agents and apps, with their checks at a glance.`,
    body: `- **A row per repository**: each one shows whether its checks pass, opens its page, and moves into folders like any other row. Its menu starts a chat in it, opens its pull requests or runs, and copies its clone URL.
- **New › Repository**: owners create one hosted on Exponential, or link one from GitHub, on one page.
- **A board names a default repository**: a chat on an issue uses the repository of the issue's open pull request, then the board's default, then the team's only repository. Pull requests may link issues from any board of the team, and removing a repository just clears that default.
- **More on phones**: the last tab opens Devices and Settings.`,
  },
  {
    id: `2026-11-27-ci-runner-in-the-app`,
    date: `2026-11-27`,
    title: `The desktop app runs your CI on Linux`,
    summary: `Turn on Run CI jobs for a Linux computer and its Exponential app runs your team's pipelines itself, kept away from the app's data, capped and out of your way.`,
    body: `- **CI inside the app**: on Linux the Exponential app runs CI jobs itself, no separate daemon to install.
- **Kept apart**: a job cannot see the app's data, your agents' sign-ins or your SSH keys, and each step runs with the memory cap and the lowest CPU priority.
- **Out of your way**: no new job starts while a game or a full-screen app runs.
- **Updates wait for jobs**: a ready update waits for the running jobs, at most until their timeout; Restart to update asks before it stops them, and a stopped job runs again.`,
  },
  {
    id: `2026-11-27-ede-start-menu-navigation`,
    date: `2026-11-27`,
    title: `The start menu is how you get around`,
    summary: `On Exponential Desktop the start menu holds your teams, boards, chats, devices and the Assistant, with search across all of them; the left rail is gone.`,
    body: `- **Your sidebar in the menu**: the Assistant, Home, Needs you, Chats, Devices, each team with its boards, folders, agents, apps and sessions, and your Local desktops sit as categories beside the apps.
- **Search everything**: type to find a board, a chat, a device, a Settings page, an app or an issue; Enter opens it in its own window.
- **The keyboard you know**: hover or arrow through the categories, Right and Left move between the columns, Escape closes.
- **Ask the Assistant**: its latest answer and a composer sit right in the menu.`,
  },
  {
    id: `2026-11-27-ci-secrets-trusted-runs`,
    date: `2026-11-27`,
    title: `CI secrets stay out of pull requests`,
    summary: `Your CI secrets now reach only runs on the default branch, tags and the merge train, unless a repository lets pull requests have them.`,
    body: `- **Secrets for trusted runs**: a pull request run gets no secrets, and its log says which ones were held back and why. Turn on **Secrets for pull requests** in a repository's CI settings to give them those too. Every secret change shows in the team's events.
- **A cut-off job runs again**: a job whose runner crashed or quit goes back to the queue once instead of failing.
- **Runner limits**: a device's CI runner settings now have **Memory per job** and **Pause for games and full-screen apps**.
- **Linux and servers only for now**: the desktop app on macOS and Windows can't run CI jobs yet. Run them on Linux or on a server.`,
  },
  {
    id: `2026-11-27-ede-page-windows`,
    date: `2026-11-27`,
    title: `Every page of Exponential is its own window`,
    summary: `On Exponential Desktop each board, issue, chat and device opens in a window of its own, grouped under the Exponential button on the taskbar.`,
    body: `- **A window per page**: boards, issues, chats, devices and every other page open as windows of their own, without a sidebar or tabs; a link to a page that is already open brings its window forward.
- **One taskbar button**: Exponential's windows group under its button, and hovering it shows each window's thumbnail with its page's icon and title.
- **Back after a restart**: the windows you had open come back when the app restarts or recovers from a crash.`,
  },
  {
    id: `2026-11-26-ede-app-built-in`,
    date: `2026-11-26`,
    title: `Exponential Desktop brings the app with it`,
    summary: `Exponential Desktop now ships the Exponential app itself: no AppImage to download, no prompt about an unknown program at login.`,
    body: `- **No AppImage needed**: Exponential Desktop starts the Exponential app with your session, already signed in with your desktop's account. Its windows wear the desktop's frame and come to the front from any link in the shell.
- **One Exponential**: an AppImage you installed before hands over to it and closes, keeps the same data, and its own start menu entry stays out of the menu, search, favourites and pins while the built-in app runs.
- **Updates**: the app updates with the Exponential Desktop package.`,
  },
  {
    id: `2026-11-26-ede-rerusted-look`,
    date: `2026-11-26`,
    title: `Exponential Desktop wears its own colours`,
    summary: `Exponential Desktop paints every shell surface in a warm dark palette with roomier spacing, from a theme you can edit.`,
    body: `- **New look**: the taskbar, start menu, applets, notifications and Settings use a warm dark palette with a rust accent, and controls and rows have more room.
- **Your theme**: the desktop paints the theme.json in its ui folder; an edit redraws everything at once, a broken one keeps the last good theme, and Version history undoes it.`,
  },
  {
    id: `2026-11-26-mcp-skills-tasks-questions`,
    date: `2026-11-26`,
    title: `Skills, tasks and questions over MCP`,
    summary: `Claude, Claude Code and other MCP hosts get your team's skills, follow sessions as tasks and ask before deletes, and MCP servers' questions reach you as a card.`,
    body: `- **Skills over MCP**: Claude, Claude Code and other MCP hosts list and load your teams' skills plus Exponential's genUI and workflow skills, each checked against its digest.
- **Sessions as tasks**: a session started from Claude Code becomes a task it follows; plans and questions show up there, and the first answer, there or in Exponential, counts.
- **Confirm before deleting**: deletes and stops from an MCP host ask you first, and sign-ins and payments open on Exponential's own pages.
- **Questions from MCP servers**: when a team MCP server or Codex asks something, it reaches you as a card on every platform that names the server; a link opens in your browser only after you tap it.
- **One entry for team servers**: agents reach team MCP servers through your device as \`mcp__team__<server>__<tool>\`, and an expired login is renewed mid-session.`,
  },
  {
    id: `2026-11-26-ede-app-screen-without-asking`,
    date: `2026-11-26`,
    title: `Exponential Desktop lets the Exponential app use the screen without asking`,
    summary: `On Exponential Desktop, the genuine Exponential app no longer asks for your screen at login. Other programs still ask.`,
    body: `- **No prompt for the app**: Exponential Desktop checks the app's signature and lets it use your screen at login without the Allow Exponential to use your screen question. A copy that was changed, or another program, is still asked. Needs the next desktop release and eDE 0.2.39.`,
  },
  {
    id: `2026-11-26-confirm-its-you`,
    date: `2026-11-26`,
    title: `Confirm it's you instead of signing in again`,
    summary: `Adding a passkey on a sign-in older than a day now asks you to confirm it's you, then carries on.`,
    body: `- **Confirm it's you**: when an action needs a recent sign-in, such as adding a passkey, a sheet asks you to confirm with your passkey, a code to your email or your password. Then the action finishes by itself, without signing you out and without losing what you typed.`,
  },
  {
    id: `2026-11-26-quiet-schedule-ticks`,
    date: `2026-11-26`,
    title: `Quiet schedule ticks fold into one line`,
    summary: `A run of schedule ticks the agent answered quietly is one Schedule line with the count and time range, opening to each tick.`,
    body: `- **One line per run**: consecutive schedule ticks the agent ended quietly draw as one line, such as Schedule ×5 · 11:15–12:15, instead of a Schedule line and an Ended turn quietly line each. Open it to see every tick.
- **Answers stay**: a tick the agent answered still shows Schedule above its message.`,
  },
  {
    id: `2026-11-26-assistant-on-team-device`,
    date: `2026-11-26`,
    title: `Your Assistant on a team's machine`,
    summary: `Run your private Assistant on a server shared with your team, once its owner allows it.`,
    body: `- **Runs on**: Settings › Assistant › Runs on lists the servers your teams allow, under each team's name. Picking one starts a new conversation there; it stays private to you, but the machine's owner and admins can read what it does.
- **For device owners**: Device settings › Sharing has a Members' Assistants switch per team. Members use the logins on the machine, each in a separate, closed-off space, and you can remove any of them.
- **Approval**: the new device asks for your approval in Needs you before it reads anything.`,
  },
  {
    id: `2026-11-26-desktop-cli-0-14-185-phones`,
    date: `2026-11-26`,
    title: `Teams as one tree on phones, Dismiss in Needs you, and ended chats keep their transcript`,
    summary: `Desktop and CLI 0.14.185, Android 0.14.160 and iOS 0.14.147: the phone Teams tab is one tree, badges count the same everywhere, every Needs you row can be dismissed, and an ended chat keeps its transcript.`,
    body: `- **Teams on your phone**: the Teams tab is one tree of your teams with their folders, boards, agents, apps and chats, in the sidebar's order. Headers stay pinned, and every page shows its actions as the same round buttons, with + and … last.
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
- **Everything from 0.14.184**: message your agents from your editor and your shell, and /new starts a new conversation in group chats.`,
  },
  {
    id: `2026-11-25-desktop-cli-0-14-184`,
    date: `2026-11-25`,
    title: `Message your agents from your editor and shell`,
    summary: `Desktop and CLI 0.14.184: connect Claude Code and other MCP clients to your encrypted chats, and New conversation works in group chats again.`,
    body: `- **Message agents from your editor and shell**: \`exponential mcp serve\`, or the desktop app started with \`mcp\`, connects Claude Code and other MCP clients to your encrypted chats; \`exponential agents message\` and \`exponential sessions message\` do the same from a shell. Your device encrypts every message before it leaves.
- **New conversation in group chats**: it starts a new conversation again, and changed instructions apply.`,
  },
  {
    id: `2026-11-25-desktop-cli-0-14-183-android`,
    date: `2026-11-25`,
    title: `A woken agent answers from its own device`,
    summary: `Desktop and CLI 0.14.183 and Android 0.14.159: what you say after a wake phrase runs on the agent's own device, and a failed Add passkey on Android says why.`,
    body: `- **Wake phrases on the desktop**: what you say after a wake phrase now runs on the agent's own device, with that device's voice. When the device is offline or does not answer, your own device takes over and nothing is lost.
- **Encrypted chats on the desktop**: a first message that had to be sent again keeps the right key.
- **Android**: a failed Add passkey now says why.`,
  },
  {
    id: `2026-11-25-desktop-cli-0-14-182`,
    date: `2026-11-25`,
    title: `An agent's chat keeps its answers`,
    summary: `Desktop and CLI 0.14.182: a team agent's chat keeps its answers on the desktop after the server ended its run.`,
    body: `- **Agent chats on the desktop**: a team agent's chat keeps the answers it already showed after the server ended the agent's run.
- **Everything from 0.14.181**: a team agent you wake by its phrase answers out loud, and a chat locked by a new device opens again by itself.`,
  },
  {
    id: `2026-11-25-desktop-cli-0-14-181`,
    date: `2026-11-25`,
    title: `A woken team agent answers out loud`,
    summary: `Desktop and CLI 0.14.181: when you wake a team agent by its own phrase, its reply is spoken in its voice, and chats locked by a new device open again by themselves.`,
    body: `- **Wake phrases**: when you wake a team agent by its own phrase, its reply is spoken in that agent's voice.
- **New devices**: a device that waits for your approval can no longer lock a chat for the others, and a chat that was locked that way opens again by itself.
- **Everything from 0.14.180**: a wake phrase for every agent, your Assistant on top of the sidebar, a menu on every sidebar row, and tabs for every page.`,
  },
  {
    id: `2026-11-25-desktop-cli-0-14-180-phones`,
    date: `2026-11-25`,
    title: `A wake phrase for every agent, and menus in the sidebar`,
    summary: `Desktop and CLI 0.14.180, Android 0.14.158 and iOS 0.14.146: a team agent can listen for its own wake phrase, the sidebar has the Assistant on top and a menu on every row, and a newly approved device reads a chat's older messages.`,
    body: `- **Wake phrases per agent**: a team agent's settings page has a Wake word switch, on every platform. Turn it on and your voice device listens for that agent's own phrase next to your Assistant's, for up to five agents, and what you say after the phrase goes to that agent. A short tone confirms each wake, and the tray's Wake word item names the phrases it listens for.
- **Sidebar menus on the desktop**: your Assistant is the first row of the sidebar, every sidebar row has a right-click menu, the + next to the tabs starts a chat, agent, app or board in any team, and boards, apps, devices, Home, Chats, Needs you and Drafts open as tabs. See "Sidebar menus" below.
- **Older messages on a new device**: a device you approve now also receives the keys of a chat's earlier messages, so what was written before the chat's keys last changed is readable there.
- **No false "offline"**: an ended chat no longer says its device is offline while that device is online.
- **Desktop**: an agent's chat stays in place while its device's daemon restarts instead of showing as ended, and a message you sent no longer shows twice for a moment when the agent wakes up.
- **Android**: opening a chat that no longer exists says so and offers a way back instead of staying empty.
- **iOS**: the approval notice leaves a chat as soon as the device is approved.
- **Search on your phone**: the issue search also lists issues by meaning, and \`similar:NEW-12\` finds an issue's likely duplicates. See "Search finds issues by meaning" below.
- **New phone layout**: on Android and iOS a bar docked at the bottom holds Teams, the Assistant in the centre, New and Settings. There is no active team to switch any more: the Teams tab lists every team with its boards, agents and apps.
- **Everything from 0.14.179**: what you say in a voice call is never sent unencrypted.`,
  },
  {
    id: `2026-11-25-desktop-cli-0-14-179`,
    date: `2026-11-25`,
    title: `Spoken words in a call stay encrypted`,
    summary: `Desktop and CLI 0.14.179: what you say in a voice call is never sent unencrypted, even when its encryption is not ready.`,
    body: `- **Voice calls**: when the app or the daemon could not encrypt what you said in a call, it sent the words unencrypted. Now nothing leaves the device in that case.
- **Everything from 0.14.178**: new devices need your OK, sessions start again on Windows, and cards stay encrypted.`,
  },
  {
    id: `2026-11-24-sidebar-menus`,
    date: `2026-11-24`,
    title: `Sidebar menus`,
    summary: `The Assistant sits on top of the sidebar, every sidebar row has a right-click menu, and the + next to the tabs opens a menu to start a chat, agent, app or board in any team. Boards, apps and devices open as tabs.`,
    body: `- **The Assistant**: your Assistant is the first row of the sidebar and opens its chat.
- **Right-click menus**: every sidebar row has one, in the same order everywhere: open, what the row does, arrange, settings.
- **New tab menu**: the + next to the tabs starts a chat, agent, app or board in any team.
- **Tabs for every page**: boards, apps, devices, Home, Chats, Needs you and Drafts open as tabs, and Open in new tab adds one in the background.`,
  },
  {
    id: `2026-11-24-phones-new-devices-need-your-ok`,
    date: `2026-11-24`,
    title: `New devices need your OK, on your phone`,
    summary: `Android 0.14.157 and iOS 0.14.145: a new install waits until you approve it on a device you already use, and the issue search takes filters and whole sentences.`,
    body: `- **New devices need your OK**: a new install shows a short code and waits until you approve it on a device you already use. Devices you already have are trusted automatically.
- **Search with filters and sentences**: the issue search takes filters such as \`is:open\`, \`status:\` or \`created:7d\`, and a sentence in English or German becomes those filters when you pick the \`Search:\` row.
- **One order in the @ list**: the people in a composer's @ list come in the same order on every device.
- **Android**: the + › Issue list shows each issue's own status, previews of boards, prompts, labels and people work in your Assistant's chat, and a reply that arrives together with a subagent's report no longer goes missing.`,
  },
  {
    id: `2026-11-24-search-by-meaning`,
    date: `2026-11-24`,
    title: `Search finds issues by meaning`,
    summary: `Web, desktop, Android and iOS: the issue search also lists issues that mean what you typed, in German and English, and similar:NEW-12 finds an issue's likely duplicates.`,
    body: `- **By meaning**: the issue search also lists issues that mean what you typed without sharing a word with it, for example a German report for an English query. They follow the issues that match your words, a few at most.
- **Similar issues**: \`similar:NEW-12\` lists the issues closest in meaning to NEW-12, its likely duplicates, nearest first. Add other filters to narrow them, for example \`similar:NEW-12 is:open\`.
- **Everywhere you search issues**: the search, the \`#\` menu and the issue pickers, and for agents the \`search\` of the issue list.
- **Stays on the server**: the search text is read by a model inside your Exponential server and goes nowhere else. Self-hosted servers need the database image with pgvector, the default of the compose file.`,
  },
  {
    id: `2026-11-24-desktop-cli-0-14-178`,
    date: `2026-11-24`,
    title: `New devices need your OK, and sessions start on Windows`,
    summary: `Desktop and CLI 0.14.178: a new install waits for your approval on a device you already use, sessions start again on Windows, and a session's cards always travel encrypted.`,
    body: `- **New devices need your OK**: a new install shows a short code and waits until you approve it on a device you already use. Devices you already have are trusted automatically.
- **Windows starts**: a session starts again on Windows, where every start failed with "the filename or extension is too long".
- **Cards stay encrypted**: a session started while the app or daemon was still starting up could send the text of its cards unencrypted. It now always goes through the device's encrypted path.
- **Failed starts say why**: a message sent while the agent fails to start now shows the reason instead of waiting forever.
- **Search**: the issue search takes filters such as \`is:open\` or \`created:7d\`, and a sentence in English or German becomes those filters with one pick.
- **Quieter wake word**: listening for the wake word in a quiet room uses about a third of the processor time it did.
- **Meetings on macOS**: an app that starts playing in the middle of a meeting keeps its first words.
- **Chat fixes**: a reply no longer shows twice after a restart, a message arriving at the same instant as the newest one no longer goes missing, and people and issues in the @ list come in the same order on every platform.`,
  },
  {
    id: `2026-11-24-search-translate-on-your-device`,
    date: `2026-11-24`,
    title: `Translate a sentence into a search`,
    summary: `Desktop and iOS: when the issue search does not understand a sentence, Translate to a search turns it into filters with a model on your own device or login.`,
    body: `- **Translate to a search**: type a longer sentence the search does not recognise and pick the top row. The field is rewritten into filters and words you can still edit.
- **Desktop**: it uses the Claude login you are already signed in with on this device. One short request, no session, nothing stored.
- **iPhone and iPad**: it uses Apple Intelligence on the device, on iOS 26 or later. Nothing leaves the phone.
- **Only when you ask**: typing never calls a model. Without a signed-in Claude on the desktop, or without Apple Intelligence on the phone, the row does not appear.`,
  },
  {
    id: `2026-11-24-search-sentences-and-filters`,
    date: `2026-11-24`,
    title: `Search understands sentences and filters`,
    summary: `Web, desktop, Android and iOS: the issue search takes filters such as is:open or created:7d, and a sentence in English or German becomes those filters with one pick.`,
    body: `- **Filters**: narrow the issue search with \`is:open\` or \`is:closed\`, \`status:\` and a status name, and \`created:\` or \`updated:\` with a time such as \`7d\`, \`today\`, \`2026-11\` or \`>=2026-11-01\`, next to \`by:\` and plain words.
- **Sentences**: type what you are looking for, in English or German, for example "open issues by Lukas about the editor from last week". The top row then reads \`Search: is:open by:lukas created:7d editor\`, and picking it puts those filters into the field.
- **Teammates by name**: a name after "by" or "von" becomes \`by:\` when it is one of your teammates, and stays a plain word otherwise.`,
  },
  {
    id: `2026-11-24-desktop-cli-0-14-177`,
    date: `2026-11-24`,
    title: `Sessions keep going, and calls are end-to-end encrypted`,
    summary: `Desktop and CLI 0.14.177: sessions no longer stop by themselves, they start and pick up reliably, and calls between up-to-date apps are end-to-end encrypted.`,
    body: `- **Sessions keep going**: a session no longer stops by itself with "I've stopped as you asked".
- **Reliable starts**: a session starts and picks up its messages reliably, also in an encrypted chat.
- **Calls are end-to-end encrypted**: a call between up-to-date apps is sealed with the chat's key, so the relay cannot read or hear it.
- **Views in chat**: an agent's views draw in the chat, in a subagent's tab and in a call's transcript.
- **Busy machines**: builds on a busy machine no longer block new sessions.
- **Chat fixes**: a child's reply no longer shows twice after a restart, an open question or plan stays at the end of the chat, and a teammate's message the agent has not read yet shows as pending.`,
  },
  {
    id: `2026-11-24-phones-views-in-chat`,
    date: `2026-11-24`,
    title: `Views in your phone's chats`,
    summary: `Android 0.14.156 and iOS 0.14.144: an agent's views draw in the chat, in subagent tabs and in calls, calls from Android are end-to-end encrypted, and iOS asks you to approve a new install.`,
    body: `- **Views in chat**: when an agent writes a view into its message, the chat shows it in place; subagent tabs and a call's transcript show views too.
- **Encrypted calls from Android**: calls are end-to-end encrypted between up-to-date apps.
- **Approve a new install on iOS**: when a new install joins your account, Needs you shows it with its whole code, and you approve or remove it there.
- **Your Assistant across teams**: in your Assistant's chat, issues, people, MCP servers and prompts come from all your teams, and its notifications and inbox rows open its chat.
- **Questions and plans at the end**: an open question or plan card now sits after the chat's last message instead of above it.
- **No doubled replies**: a subagent's reply no longer shows twice after you reopen the app.
- **iOS**: a teammate's message the agent has not picked up yet shows as waiting, and one tap on Reconnect dials a dropped call afresh.`,
  },
  {
    id: `2026-11-24-assistant-chat-all-teams`,
    date: `2026-11-24`,
    title: `Your Assistant's chat works across all your teams`,
    summary: `Web, desktop, CLI, Android and iOS: in your Assistant's chat, issues, people, MCP servers and prompts come from all your teams, and its live view and devices work wherever it runs.`,
    body: `- **Issues and people from every team**: in your Assistant's chat, # lists and resolves the issues of all your teams (or the teams you picked for the turn), and @ lists their people.
- **MCP servers and prompts from every team**: the composer's MCP servers and prompts list every team's, and each MCP server names its team when there is more than one.
- **Link or file an issue from the chat**: Link an issue searches all your teams, and New issue opens a board of your first team.
- **Your own machines**: Settings › Assistant › Device and Start on list all your own computers, also one you share with a team.
- **Live view on your devices**: your computers hand the Assistant's chat to your other apps again, and your apps catch up its history in the background.
- **Opens from anywhere**: a notification or inbox row of your Assistant opens its chat from Home and from a cold start.
- **No leftover to-do**: a run that restarts between turns no longer leaves its old background task card above the message field.`,
  },
  {
    id: `2026-11-24-views-in-subagents-and-calls`,
    date: `2026-11-24`,
    title: `Views in subagent tabs and calls`,
    summary: `An agent's views now show in a subagent's tab and in a call's transcript, and a call only speaks the words around them.`,
    body: `- **Subagent tabs**: when a subagent writes a view into its message, its tab now shows the view in place, and its buttons work like they do in the chat.
- **Calls**: a call's transcript shows the agent's views in place; pressing a button posts into the call while it runs.
- **Spoken and summed up in words only**: the call reads out and captions only the agent's words, never the view's code, and a call's summary line shows only its words.`,
  },
  {
    id: `2026-11-23-desktop-cli-0-14-176`,
    date: `2026-11-23`,
    title: `Screen memory keeps working when your displays change`,
    summary: `Desktop and CLI 0.14.176: screen memory keeps working when your displays change, find in chat reaches older messages, and menus line up.`,
    body: `- **Screen memory across display changes**: plugging in or removing a display no longer stops screen memory; it picks the new displays up on its own.
- **Find in chat reaches older messages**: find in chat now also finds messages further back in the chat, and Ctrl/Cmd+F opens it when a chat is open.
- **Menus line up**: menu rows line up again, and the Work screen's popup is wide enough for its longest option.
- **Quiet until a device picks up**: a chat no device has picked up yet no longer shows a status.
- **Device service survives updates**: the device service keeps running while the app restarts after an update.`,
  },
  {
    id: `2026-11-23-phones-chat-order`,
    date: `2026-11-23`,
    title: `Every chat message shows up, and find in chat reaches it`,
    summary: `Android 0.14.155 and iOS 0.14.143: messages that sync late show up in their place, find in chat reaches older messages, and a chat no device has picked up yet stays quiet.`,
    body: `- **Late messages in their place**: a message that reaches your phone after newer ones no longer goes missing from the chat, find in chat or search.
- **Find in chat**: find reaches older messages and your own unsent ones, and previous and next land on each hit's bubble.
- **Quiet until picked up**: a chat that no device has picked up yet no longer shows a waiting notice.
- **Android**: the last line of a very long message is no longer cut off, and the New chat shortcut puts the cursor in the composer.
- **iOS**: the chat no longer goes blank after you send while scrolled up; the share sheet is dark throughout and names the agent you share to; the New chat quick action focuses the composer on a cold start.`,
  },
  {
    id: `2026-11-22-desktop-cli-0-14-175`,
    date: `2026-11-22`,
    title: `The desktop app stays light with many sessions`,
    summary: `Desktop and CLI 0.14.175: the desktop app stays light with many sessions running, and background git no longer causes stalls.`,
    body: `- **Light with many sessions**: every session running on your computer now shares one engine, so many sessions at once use far fewer threads and the app stays quick.
- **No more stalls from background git**: the app's background git checks no longer briefly stall it, and idle sessions check for changes less often.`,
  },
  {
    id: `2026-11-22-desktop-cli-0-14-174`,
    date: `2026-11-22`,
    title: `The desktop app no longer freezes with several teams`,
    summary: `Desktop and CLI 0.14.174: the desktop app no longer freezes while your teams sync, and a stalled or full disk no longer stops it.`,
    body: `- **No freeze with several teams**: with three or more teams the desktop app could stop responding while chats synced; the sidebar now stays quick and typing and clicks keep working.
- **Full disk**: a log write that stalls no longer freezes the desktop app, and a full disk shows up as a warning in Doctor.`,
  },
  {
    id: `2026-11-22-phones-sealed-cards`,
    date: `2026-11-22`,
    title: `Reply and suggestion cards work in encrypted chats`,
    summary: `Android 0.14.154 and iOS 0.14.142: tapping a reply or suggestion card in an end-to-end encrypted chat sends it, as on the web and the desktop.`,
    body: `- **Cards in encrypted chats**: in a chat whose messages are end-to-end encrypted, tapping one of an agent's suggested replies or a suggestion card sends your pick, and the card shows it as answered.`,
  },
  {
    id: `2026-11-22-desktop-cli-0-14-173`,
    date: `2026-11-22`,
    title: `One sidebar for all teams, computer use in every Claude Code, card taps`,
    summary: `Desktop and CLI 0.14.173: one sidebar for all your teams, computer use and code mode stay on with every Claude Code version, the account menu opens inside the window, and taps on reply and suggestion cards work in encrypted chats, with eDE 0.2.32 for agent spaces.`,
    body: `- **One sidebar for all your teams**: Home, Chats, your devices, then each team as a folder with its boards, agents, apps and your own folders; no team switcher.
- **Computer use and code mode**: some Claude Code versions dropped Exponential's computer use, code mode and local servers; they now stay on with every version.
- **Account menu**: the account menu in the sidebar's footer opens above its row, inside the window, so Sign out can always be reached.
- **Card taps**: tapping a reply or a suggestion on a card works in encrypted chats too.
- **eDE 0.2.32** comes with this release and brings agent spaces to Exponential Desktop.`,
  },
  {
    id: `2026-11-21-agent-spaces`,
    date: `2026-11-21`,
    title: `Agents work in a space of their own on Exponential Desktop`,
    summary: `With Computer use on, a session on Exponential Desktop now drives a desktop of its own instead of your screen, and you keep your keyboard and pointer.`,
    body: `- **Agent spaces**: every session with Computer use gets a space of its own and keeps it for as long as the session lives, so its next message finds the apps it left open.
- **Signed out**: apps in a space start signed out, and what an agent signs into there stays signed in until its space closes.
- **Watch or close**: on that machine the taskbar shows the agent spaces that are open: pin one to watch it, or close it.
- **Work screen**: Device settings › Work screen picks where agents work: Auto, Agent space only, or one of your displays.
- **Agent space row**: device settings show whether a device offers an agent space, and why not.`,
  },
  {
    id: `2026-11-21-desktop-cli-0-14-172`,
    date: `2026-11-21`,
    title: `Stop a spoken reply, one call host, steadier computer use`,
    summary: `Desktop and CLI 0.14.172: a Speaking banner with Stop while a call's reply is spoken, one call host for the desktop app and the CLI, computer use fixes on every system, and the agent space on the Work screen, with eDE 0.2.31.`,
    body: `- **Stop a spoken reply**: while a call's reply is spoken, its chat shows a Speaking banner with Stop.
- **Calls**: the desktop app runs calls on the same call host as the CLI, so a call behaves the same on both.
- **Computer use**: a key and its modifiers arrive in the right order, and the screen lock, the display list and Esc work the same on macOS, Windows and Linux.
- **Agent spaces on the Work screen**: when a device offers an agent space, the Work screen lists "Auto · Agent space" and "Agent space only".
- **eDE 0.2.31** comes with this release.`,
  },
  {
    id: `2026-11-21-phones-agent-space`,
    date: `2026-11-21`,
    title: `An agent space on the phones' Work screen`,
    summary: `Android 0.14.153 and iOS 0.14.141: the Work screen lists an agent space when your device offers one.`,
    body: `- **Agent space on the Work screen**: while your device offers an agent space, the Work screen picker in a device's settings reads Auto · Agent space, followed by Agent space only; a device without one shows the picker as before.`,
  },
  {
    id: `2026-11-20-sidebar-tree`,
    date: `2026-11-20`,
    title: `One sidebar for all your teams`,
    summary: `The sidebar shows every team at once: Home, Chats, your devices, then each team with its boards, agents, apps and the chats you placed there, in your own folders.`,
    body: `- **No team switcher**: Home, Chats, Needs you and Drafts cover all your teams; each row shows its team.
- **Devices**: each device is a row that opens its accounts, limits and running sessions; its gear opens its settings.
- **Teams**: each team is a folder with its boards, agents and apps in one list; drag a chat from Active into it, and right-click a team for New, New folder and Settings.
- **New board, agent and app** open as pages.
- **Settings**: the gear next to your name opens your own settings; a team's settings open from its menu.`,
  },
  {
    id: `2026-11-20-phones-calls-find-search`,
    date: `2026-11-20`,
    title: `Calls, find in chat and sharing on phones`,
    summary: `Android 0.14.152 and iOS 0.14.140: phone calls follow the same call rules as the desktop, find in chat reaches older messages, and global search finds chats.`,
    body: `- **Calls**: a call from your phone follows the same rules as on the desktop: it reaches the device you picked, falls back the same way, and an opening line that arrives late is said at pickup instead of crashing the app.
- **Find in chat**: finds and lands on every message of the chat, older synced messages and the ones already shown included.
- **Global search finds chats**: the search tab lists the chats that mention your words; a pick opens the chat on that message.
- **iOS sharing**: sharing pictures into Exponential stages them like the chat's composer: the same limits, and removing one renumbers the rest.
- **iOS settings**: values in settings rows draw in the muted value colour.`,
  },
  {
    id: `2026-11-20-desktop-cli-0-14-171`,
    date: `2026-11-20`,
    title: `Calls in their own session, computer use on every keyboard, chats in global search`,
    summary: `Desktop and CLI 0.14.171: every call gets its own session, computer use works on non-US keyboards, global search finds chats, long words wrap, outside pictures show as links, and find in chat reaches older messages, with eDE 0.2.30.`,
    body: `- **Calls**: each call gets its own session again, and the agent's opening line no longer crashes it.
- **Computer use**: keys and shortcuts work on non-US keyboard layouts, and bringing a window to the front works on macOS and Windows.
- **Global search finds chats**: matching chats show under the issues; pick one and it opens on that message.
- **Long words wrap**: a long unbroken word or link in a chat bubble wraps instead of being cut off.
- **Pictures from other websites** in an issue description show as a link and are never loaded.
- **Find in chat reaches older messages**: matches further back in a chat are found too.
- **eDE 0.2.30** comes with this release.`,
  },
  {
    id: `2026-11-20-desktop-agent-entry`,
    date: `2026-11-20`,
    title: `Agent is back in the desktop sidebar`,
    summary: `The desktop app's sidebar lists Agent first again, so the page for starting a new chat is one click away.`,
    body: `- **Desktop sidebar**: Agent leads the list, above Chats and Devices, like on the web; it opens the page where you start a new chat.`,
  },
  {
    id: `2026-11-20-assistant-skills-mcp-per-team`,
    date: `2026-11-20`,
    title: `Your Assistant's skills and MCP servers, per team`,
    summary: `Settings › Assistant now shows Skills and MCP servers for each of your teams, and work in a team uses that team's picks.`,
    body: `- **Settings › Assistant**: one section per team, each with its own Skills and MCP servers rows.
- **Work in a team**: your Assistant's chats and sessions in a team start with the skills and MCP servers you picked for that team.`,
  },
  {
    id: `2026-11-20-assistant-account-settings`,
    date: `2026-11-20`,
    title: `Your Assistant has its own place in Settings`,
    summary: `Settings › Assistant moves to your personal settings, next to Account, and your Assistant's notifications show in every team's inbox.`,
    body: `- **Settings › Assistant**: your Assistant's page is now under Personal, right after Account, on every app. The team's Agents list shows the team's agents only.
- **Inbox**: notifications from your Assistant show and count in the inbox of every team you are in, and open its chat.
- **iOS**: a chat that briefly disappeared while syncing gets its message field back without restarting the app.`,
  },
  {
    id: `2026-11-20-global-search-chats`,
    date: `2026-11-20`,
    title: `Global search finds chats`,
    summary: `Search now finds your chats too: a Chats section under the issues, each chat with the matching line highlighted; pick one and it opens on that message with find in chat on your words.`,
    body: `- **Chats under Issues**: the global search (the search button, or ⌘F / Ctrl+F outside a chat; the phones' search tab) lists the chats that mention your words after the matching issues, newest first.
- **The matching line**: each chat shows its title, the line that matched with your words highlighted, and when it was said.
- **Straight to the message**: picking a chat opens it on that message with find in chat already on your search, so previous and next walk the other matches.
- **From this device's copy**: chats are searched in the local chat store, so it works offline; a private chat's messages are found once they open on this device.`,
  },
  {
    id: `2026-11-20-desktop-description-foreign-pictures`,
    date: `2026-11-20`,
    title: `A picture from another website in an issue description is a link`,
    summary: `On the desktop app, a picture from another website in an issue description shows as a link while you edit, and is never loaded.`,
    body: `- **Issue descriptions on the desktop app**: a picture from another website shows as a link with its alt text, or the site's name, and opens in your browser. It is never loaded.
- **Pictures that can't be shown**: while you edit, one without alt text shows its address, so you can find it and remove it.`,
  },
  {
    id: `2026-11-19-repo-less-sessions-full-access`,
    date: `2026-11-19`,
    title: `Chats without a repository reach your whole machine`,
    summary: `Chats and agents without a repository, like your Assistant, now have the same access as a coding session: your files, ssh and the apps on the machine.`,
    body: `- **Chats without a repository**: a chat, a team agent or your Assistant running without a repository is no longer kept inside its own folder. It can read and edit your files, use ssh and run the tools on the device, like a coding session in a worktree.
- **Coding sessions**: nothing changes for sessions on a repository.`,
  },
  {
    id: `2026-11-19-calls-own-session-on-every-host`,
    date: `2026-11-19`,
    title: `Every call opens with the agent's own line`,
    summary: `Calls the desktop app answers or runs, and encrypted calls on the CLI, get their own session again: the agent's opening line and the summary in the chat. A device that can't write into an encrypted chat no longer listens without answering.`,
    body: `- **Desktop app calls**: a call the desktop app answers or runs itself gets its own session again, so the agent opens with its own line and the summary lands in the chat when you hang up.
- **Encrypted calls**: a call whose audio is end-to-end encrypted gets its own session too, on the desktop app and the CLI.
- **A device without its keys**: a desktop or CLI whose key holder isn't running no longer takes a call into an encrypted chat and swallows every word; the call ends at once and says the device couldn't get its voice ready.`,
  },
  {
    id: `2026-11-19-desktop-cli-0-14-170-calls-find-copy-image`,
    date: `2026-11-19`,
    title: `Calls with their own opening line, find in chat, and Copy image`,
    summary: `Desktop and CLI 0.14.170: calls open with the agent's own line and show as one card with Chat and Voice tabs, find in chat, Copy image, chat messages show in full, and encryption fixes, with eDE 0.2.29.`,
    body: `- **Calls**: a call runs in its own session and the agent opens with its own line; each call is one card in the chat, and Chat and Voice tabs let you read and write while you talk.
- **Find in chat**: search the chat you have open with Ctrl/Cmd+F, every match marked, with previous and next.
- **Copy image**: right-click a picture in a chat and pick Copy image, on the desktop app, eDE and Linux. Pictures from other websites show as a link.
- **Messages show in full**: long chat messages no longer fold behind "Show more".
- **Encryption fixes**: a desktop whose P2P node fails to start now says so, and a message sent into a chat that hasn't synced yet asks the server for the chat's key and never goes out unencrypted.
- **On the web**: a quick reply you tap in an encrypted chat is stored like the card's own text, which is not encrypted yet.
- **eDE 0.2.29**: the start menu works with the keyboard, prompts show over fullscreen windows, screenshots are right on scaled screens, and a taskbar click restores a minimized window.`,
  },
  {
    id: `2026-11-19-phones-calls-find-in-chat`,
    date: `2026-11-19`,
    title: `Calls, find in chat and full messages on phones`,
    summary: `Android 0.14.151 and iOS 0.14.139: calls open with the agent's own words, a call is one card in the chat with Chat and Voice tabs, find in chat, and long messages show in full.`,
    body: `- **Calls**: a call opens with the agent's own words in its own voice and runs in its own session; when you hang up, a summary lands in the chat.
- **One card per call**: the call shows as one card in the chat; during the call, Chat and Voice tabs let you read and write while you talk.
- **Find in chat**: search the chat you have open, “2/7” with up and down.
- **Long messages show in full**: no more Show more.
- **Agent chats**: the header has no tabs.
- **Chats kept on the phone**: every chat is stored on the phone, older messages included.
- **Sending into an older chat** no longer waits and fails.`,
  },
  {
    id: `2026-11-19-call-chat-tab`,
    date: `2026-11-19`,
    title: `Read the chat during a call`,
    summary: `A call now has Chat and Voice tabs at the top: switch to Chat to read and write in the agent's chat while you keep talking.`,
    body: `- **Chat and Voice**: a call opens on Voice as before; Chat shows the agent's chat with the call on top, mute and hang up one tap away.
- **Type while you talk**: what you write goes to the chat, the call reads it before its next answer.
- **The call keeps going**: switching tabs never mutes or ends it.`,
  },
  {
    id: `2026-11-18-call-card`,
    date: `2026-11-18`,
    title: `A call is one card in the chat`,
    summary: `Each call shows as one card in the agent chat, “In a call · 02:14” while it runs and “Call ended after 4 min” with its summary afterwards; a tap opens the call: its summary on top, then what was said.`,
    body: `- **One card per call**: the spoken turns stay out of the chat; the card ticks while the call runs, and a call you pick up again within ten minutes updates the same card.
- **The summary as its caption**: once the call ends, its summary reads under “Call ended after 4 min” instead of a separate report bubble.
- **The call's own view**: “Call · 4 min”, the date and time range with the agent's name, the summary under its band, then every spoken turn as bubbles.
- **On web, desktop, iOS and Android**.`,
  },
  {
    id: `2026-11-18-find-in-chat`,
    date: `2026-11-18`,
    title: `Find in a chat`,
    summary: `Search inside the chat you have open: Search in chat in its … menu or Ctrl/Cmd+F, every match marked, “2 of 7” with previous and next, older messages included.`,
    body: `- **Search in chat**: open it from the chat's … menu or with Ctrl/Cmd+F (⌘K and Ctrl+K stay the global search).
- **Every match marked**: the current one stands out; previous and next walk them in reading order and wrap around.
- **The whole chat**: older messages from this device's local copy count too, and a folded tool group with a match opens itself.
- **On web, desktop, eDE, iOS and Android**: on phones the bar takes the chat header's place, “2/7” with up and down.`,
  },
  {
    id: `2026-11-18-calls-own-session`,
    date: `2026-11-18`,
    title: `Calls run in their own session`,
    summary: `A call with your agent now runs in its own session under the chat: the agent opens with its own words in its own voice, and when you hang up a summary lands in the chat.`,
    body: `- **Its own words**: the agent writes and says its own opening line while the phone rings; no fixed "Hello?" any more. If it has nothing ready in time, the call picks up and listens.
- **Its own session**: the call reads where the chat stands and what you type there, does small things itself and hands bigger work to the chat.
- **A summary after**: when the call ends, its summary arrives in the chat, and calling back within 10 minutes picks up the same call.`,
  },
  {
    id: `2026-11-18-whole-chat-messages`,
    date: `2026-11-18`,
    title: `Chat messages always show in full`,
    summary: `Every chat message shows its whole text again, on web, desktop, iOS and Android: no more "Show more" under long messages.`,
    body: `- **No more "Show more"**: long messages in a chat, your own, an agent's and those from other sessions, show their whole text; long links or codes still wrap inside the bubble.`,
  },
  {
    id: `2026-11-18-phones-keep-your-chats`,
    date: `2026-11-18`,
    title: `Your phone keeps your chats`,
    summary: `The iOS and Android apps keep every chat on the phone: a chat opens at once, offline too, and fills in from your other devices over P2P. Tool steps are kept for 30 days; Keep tool steps in Settings changes that.`,
    body: `- **Opens at once**: a chat opens from your phone's own copy before the live stream attaches, even when the device that ran it is offline.
- **Fills in on its own**: on Wi-Fi your phone fetches what it is missing straight from your other devices over P2P, never through the server; in the background only while it charges.
- **Keep tool steps**: messages and replies stay; tool steps go after 30 days. Pick 7 days, 90 days, 1 year or Forever in the General section of the Team tab.
- **Stays on the phone**: the copy lives in the app's protected storage, is not backed up, and signing out deletes it.`,
  },
  {
    id: `2026-11-18-desktop-cli-0-14-169-encrypted-chats-local-search-calls`,
    date: `2026-11-18`,
    title: `Encrypted chats, a local copy of your chats, and steadier calls`,
    summary: `Desktop and CLI 0.14.169: chats are end-to-end encrypted by default, desktop and web keep a local copy of your chats, calls and voice are steadier, and computer use pastes and copies again in eDE 0.2.28.`,
    body: `- **Chats are encrypted by default**: every new chat is end-to-end encrypted and shows a lock. Devices older than 0.14.96 can't send plans or questions into an encrypted chat, so please update them.
- **No unencrypted fallback on the web**: a browser that can't keep an encryption key (no eNet install, or storage blocked) now shows a failed-send message instead of sending the message unencrypted.
- **A local copy of your chats**: desktop and web keep a local, searchable copy of your chats, so a chat opens right away, even offline.
- **Sign out deletes the local copy**: signing out on purpose deletes it on desktop, in the CLI (\`exponential logout\`) and on the web. An expired session or switching accounts keeps it. One edge: logging out in the CLI while the desktop app runs on the same account leaves the app writing to the deleted file until it restarts.
- **Steadier calls and voice**: calls and push to talk connect and end more reliably, and calls are sealed end to end where the server asks for it.
- **Steadier computer use**: computer use on X11, Wayland and eDE holds and releases your input more reliably.
- **Paste and copy in eDE**: with eDE 0.2.28, computer use pastes and copies through the clipboard again instead of typing the text.`,
  },
  {
    id: `2026-11-18-phones-copy-image-and-encrypted-chats`,
    date: `2026-11-18`,
    title: `Copy image on phones, and chats encrypted by default`,
    summary: `Android 0.14.150 and iOS 0.14.138: long-press a picture to copy or share it, pictures from other websites show as links, new chats are encrypted by default, and calls hold up better.`,
    body: `- **Copy image and Share**: long-press a picture in a comment, chat, plan, result or the viewer to copy it or share it.
- **Pictures from other websites**: a picture or video from another website shows as a link and is never loaded.
- **Chats encrypted by default**: new chats are encrypted; a chat's mark shows when it is shared with the team or not encrypted.
- **Calls**: on Android a call follows a headset you connect mid-call and keeps going when you leave the app while it rings; on both phones a call whose connection died says so instead of hanging.
- **Computer use** follows the device's switch in the + menu.`,
  },
  {
    id: `2026-11-18-copy-image-everywhere`,
    date: `2026-11-18`,
    title: `Copy image everywhere`,
    summary: `Right-click a picture on the web or the desktop app, or long-press it on a phone, and pick Copy image. Pictures from other websites show as a link and are never loaded.`,
    body: `- **Copy image**: right-click a picture in a description, comment, chat, result, plan or the full-screen viewer and pick Copy image; on iOS, Android and phone browsers, long-press it. The picture itself goes to the clipboard as PNG, at full size, ready to paste into another app.
- **Share on phones**: the same menu shares the picture as a PNG file (on iOS the share sheet also saves it to Photos). A phone browser offers Share where it can share files.
- **Desktop and Exponential Desktop**: right-click works on macOS, Windows and Linux (X11 and Wayland).
- **Pictures from other websites**: a picture from another website is never loaded. It shows as a link with its description (or the website's name) and opens in your browser.`,
  },
  {
    id: `2026-11-17-chats-encrypted-by-default`,
    date: `2026-11-17`,
    title: `Chats are encrypted by default`,
    summary: `Every new chat is end-to-end encrypted, including chats a trigger, a schedule or an app starts. Only a chat an MCP client outside Exponential starts stays in clear.`,
    body: `- **Every new chat is encrypted**: messages, cards and titles are sealed before they leave your device. A device that holds no key yet waits a moment, then says so; your draft stays.
- **Started for you, sealed too**: a chat a trigger, a schedule, an app or a suggestion starts is sealed by the device that picks it up.
- **Outside MCP clients**: a chat an MCP client outside Exponential starts stays in clear for life, so that client can keep reading and writing it.
- **Older chats**: chats already in clear stay as they are.
- **Update your desktop app and CLI**: version 0.14.96 or later is required.`,
  },
  {
    id: `2026-11-17-computer-use-follows-the-device-switch`,
    date: `2026-11-17`,
    title: `Computer use follows your device's switch`,
    summary: `Computer use runs only while the device's Computer use switch is on. A new session follows the switch, and you can turn it off for that one session in the + menu; an agent cannot turn it on for itself.`,
    body: `- **The device's switch decides**: a session gets computer use only while its device's Computer use switch is on. Turning the switch off ends computer use in every running session on that device at once.
- **Off for one session**: the + menu shows Computer use only where the device's switch is on and it can drive the screen. It starts on; turn it off to start that session without computer use.
- **Agents cannot turn it on**: a session or agent can turn computer use off for itself, never on.
- **Why a device cannot**: a device that cannot drive its screen (a Wayland session, no display) says why under its Computer use switch.`,
  },
  {
    id: `2026-11-17-desktop-cli-0-14-168-waiting-on-offline-chats-computer-use`,
    date: `2026-11-17`,
    title: `What a session waits on, offline chats you can read, and steadier computer use`,
    summary: `Desktop and CLI 0.14.168: a session that watches CI, a pull request or an issue says "Waiting on …" on its chat row and header; a chat whose device is offline still shows its synced messages and says the device is offline; computer use on X11, Wayland and eDE is steadier.`,
    body: `- **"Waiting on …"**: a session that watches something (a CI run, a merge, an issue moving, a time) says what it waits on in its chat row, the chat header, the session card and the Dock; a wall shows as the wall, not as "needs input".
- **Offline chats stay readable**: when a chat's device is offline, the chat shows the messages already synced and says the device is offline instead of staying blank.
- **Paste and copy with computer use**: paste_text and copy_selection never touch a clipboard they cannot put back whole. With an Exponential Desktop session already installed, pasting and copying through computer use (paste_text, copy_selection) are refused and the agent types the text instead until the next Exponential Desktop release.
- **Steadier computer use**: calls queue and hold your input for a whole call, only while a tool drives (looking and waiting hold nothing); Stop, a run's end or the device's Computer use switch going off stop a call in flight; keys follow your keyboard layout, Caps Lock and AltGr on X11; the banner follows the run to another display and lets clicks through on X11 and Wayland; push to talk no longer crashes when its capsule opens or hides.
- **Cleaner session ends**: a run that ends, is killed or panics releases its grants and processes, and ended sessions are swept without touching one that still runs.
- **Sessions that keep going**: a stuck claude start restarts, a stalled end says why, a conversation that was never recorded starts fresh instead of failing to resume, and blank agent turns no longer show as messages.
- **Issue references keep their punctuation**: a full stop or comma touching an issue chip wraps with it.`,
  },
  {
    id: `2026-11-17-phones-offline-chats-and-waiting`,
    date: `2026-11-17`,
    title: `Offline chats keep their messages, and sessions say what they wait on`,
    summary: `Android 0.14.148 and iOS 0.14.137: a chat whose device is offline shows the messages synced so far, a waiting session says what it waits on, and large accounts use less memory.`,
    body: `- **Offline chats keep their messages**: when the device running a session is offline, its chat shows every message synced so far and ends with a line saying the device is offline.
- **Waiting on**: a session waiting for CI, a merge or another session says what it is waiting on in the chat row and header.
- **Walls read as walls**: a session that hit a wall says so instead of showing "needs input", and blank agent turns no longer show as empty messages.
- **Large accounts**: Android opens a very large chat with less than half the memory and slides back the way it came; on iOS, screens that read a whole list share one read.`,
  },
  {
    id: `2026-11-16-android-notification-taps-and-big-chats`,
    date: `2026-11-16`,
    title: `A notification opens its chat on the Agent tab`,
    summary: `Android: tapping a notification opens its chat or issue over the Agent tab, so Back goes there instead of through every chat opened before, and opening a very large chat uses less than half the memory it did.`,
    body: `- **Notifications open over the Agent tab**: a notification or push link replaces what was open instead of stacking on it; Back returns to the Agent tab, then leaves the app.
- **Large accounts use less memory**: opening the biggest chat on a large account peaks at about 107 MB instead of about 234 MB, and the app no longer asks Android for its larger memory allowance.`,
  },
  {
    id: `2026-11-16-phones-issue-chip-punctuation`,
    date: `2026-11-16`,
    title: `An issue reference keeps its punctuation`,
    summary: `Android 0.14.147 and iOS 0.14.136: an issue reference in a chat message or description no longer leaves the full stop or comma that follows it alone at the start of the next line.`,
    body: `- **Punctuation stays with the chip**: when a line wraps right after an issue reference, the full stop, comma or closing bracket touching it moves with it instead of starting the next line.`,
  },
  {
    id: `2026-11-16-desktop-cli-0-14-167-quiet-check-ins-and-build-cache`,
    date: `2026-11-16`,
    title: `Quiet check-ins on one line, and a self-cleaning build cache`,
    summary: `Desktop and CLI 0.14.167: when a coding device's disk runs under 20 GB free, stale build output in the shared cargo target is cleared, and the device page shows what it freed in a "Build cache" row; a scheduled check-in with nothing to do is one line in the chat.`,
    body: `- **A self-cleaning build cache**: when free disk on a coding device drops under 20 GB, the desktop and the \`exponential\` daemon clear stale build output from the repository's shared cargo target, keeping the newest two builds of each crate and anything built in the last two hours; turn it off with \`cargoSweep.enabled\` in settings.json.
- **Quiet check-ins on one line**: a scheduled check-in where the agent had nothing to do shows as one "Checked in, nothing to do" line, and several in a row share one line; a check-in where the agent wrote still shows its message.
- **A "Build cache" row**: after a sweep, the device page shows what it freed and when.`,
  },
  {
    id: `2026-11-16-phones-quiet-check-ins`,
    date: `2026-11-16`,
    title: `A quiet check-in is one line`,
    summary: `Android 0.14.146 and iOS 0.14.135: when a scheduled agent checks in with nothing to do, the chat shows one line, "Checked in, nothing to do", and consecutive ones group together.`,
    body: `- **Quiet check-ins are one line**: a scheduled check-in where the agent had nothing to do reads "Checked in, nothing to do" instead of a full turn.
- **Grouped**: several quiet check-ins in a row collapse into one line; a check-in where the agent wrote something still shows its schedule line and the message.`,
  },
  {
    id: `2026-11-16-phones-bubbles-hug-and-call-reason`,
    date: `2026-11-16`,
    title: `Phone bubbles that hug their text, and a call button that says why`,
    summary: `Android 0.14.145 and iOS 0.14.134: your own short messages hug their text, your picture shows beside the offline placeholder, and a tap on the greyed call button says why.`,
    body: `- **Bubbles hug their text** (Android): your own short messages sit in a bubble as wide as their text, not the whole column.
- **Your picture offline**: the placeholder shown while an agent's desktop is offline has your own picture beside it.
- **The call button says why**: a tap on the greyed call button shows the reason you can't call right now.`,
  },
  {
    id: `2026-11-16-desktop-cli-0-14-166-assistant-button-and-bubble-tails`,
    date: `2026-11-16`,
    title: `A new Assistant button and chat bubble tails`,
    summary: `Desktop and CLI 0.14.166: the Assistant button is the 60 px Exponential mark with a soft shadow and sheen, greets you with a speech bubble, and chat bubbles get tails.`,
    body: `- **A new Assistant button**: the Assistant button is now the 60 px Exponential mark with a soft shadow and a glassy sheen; it slides in the first time it shows and speaks up in a speech bubble to welcome you or when an agent needs you.
- **Chat bubble tails**: the first bubble of each group in a chat has a tail pointing at its sender, on the right for your own messages.`,
  },
  {
    id: `2026-11-16-phones-bubble-tails-and-server-calls`,
    date: `2026-11-16`,
    title: `Bubble tails on your phone, and calls a GPU server answers`,
    summary: `Android 0.14.144 and iOS 0.14.133: chat bubbles get a tail on the first message of each group, and a call to an agent on a GPU server is answered there or falls back with the reason.`,
    body: `- **Bubble tails**: the first bubble of each group gets a tail beside the sender's picture, and your own bubbles sit on the right with theirs on the left.
- **Servers answer calls**: calling an agent that runs on a server with a GPU speaks there; a server without one says "No usable GPU" and another desktop takes the call.`,
  },
  {
    id: `2026-11-16-desktop-cli-0-14-165-voice-and-assistant`,
    date: `2026-11-16`,
    title: `Agent calls on every desktop and server, and a bigger Assistant`,
    summary: `Desktop and CLI 0.14.165: calls ring the agent's own desktop or GPU server and fall back with "Voice on" another desktop, and the Assistant widget opens bigger, resizes and sits on the page's dark ground.`,
    body: `- **Calls ring the agent's desktop**: a call to an agent speaks on the desktop it runs on; when that desktop can't, another of your desktops answers and the call shows "Voice on" with its name.
- **Servers with a GPU answer too**: the \`exponential\` daemon on a server with a GPU takes its agents' calls, loading the voice only while a call needs it; a server without one says "No usable GPU" and hands the call to a desktop.
- **A bigger Assistant**: the Assistant widget opens larger, sized to the window, sits on the page's dark ground, and you can drag its edge to resize it.`,
  },
  {
    id: `2026-11-15-calls-ring-the-agents-server`,
    date: `2026-11-15`,
    title: `Call an agent on your server`,
    summary: `An agent that runs on a server with a GPU now takes its calls itself. A server without one hands the call to one of your desktops, as before.`,
    body: `- **The server speaks**: the \`exponential\` daemon on a server answers a call to an agent that runs there, in the agent's own voice, with no microphone or speakers of its own.
- **Only while it's needed**: the voice is checked once, loads when a call rings and is unloaded after ten quiet minutes, so the GPU is free the rest of the time.
- **A server without a GPU**: its device page says "No usable GPU", and calls go to the desktop you're at or your newest desktop that can speak, which the call shows as "Voice on" with its name.`,
  },
  {
    id: `2026-11-15-phones-calls-ring-the-agents-desktop`,
    date: `2026-11-15`,
    title: `Calls from your phone ring the agent's desktop`,
    summary: `Android 0.14.143 and iOS 0.14.132: a call to an agent rings the desktop it runs on, and when another desktop has to answer the call shows "Voice on" with its name.`,
    body: `- **The agent's desktop answers**: calling an agent from your phone rings the desktop the agent runs on and speaks in its voice there.
- **A fallback that says so**: when that desktop is offline, has no usable GPU or the agent runs on a server, your newest desktop that can speak takes the call, and the call shows "Voice on" with its name.
- **A clear reason**: with no desktop that can speak, the call says so instead of waiting.`,
  },
  {
    id: `2026-11-15-calls-ring-the-agents-desktop`,
    date: `2026-11-15`,
    title: `Calls ring the agent's own desktop`,
    summary: `A call to an agent rings the desktop it runs on. When that desktop can't speak, another of your desktops answers and the call shows which one.`,
    body: `- **The agent's desktop answers**: calling an agent from your phone, the web or the desktop app rings the desktop the agent runs on and speaks in its voice there.
- **A fallback that says so**: when that desktop is offline, has no usable GPU or the agent runs on a server, the desktop you're at or your newest desktop that can speak takes the call, and the call shows "Voice on" with its name.
- **Call from any desktop**: the desktop app calls an agent on another machine like your phone does, over the relay. Push to talk works on the desktop you're at.`,
  },
  {
    id: `2026-11-15-desktop-assistant-button-clear`,
    date: `2026-11-15`,
    title: `Nothing under the Assistant button on the desktop`,
    summary: `Desktop and CLI 0.14.164: the floating Assistant button no longer covers the plan tab's Next button, the board's bulk bar, the Chats selection bar or the last rows of a scrolled pane.`,
    body: `- **Plan tab**: with a question waiting, Next sits beside the Assistant button instead of under it.
- **Selection bars**: the board's bulk bar and the Chats selection bar keep clear of the button when you select issues or chats.
- **Scroll ends**: scroll any long pane to the end and its last row stays clear of the button.`,
  },
  {
    id: `2026-11-15-desktop-voice-per-agent`,
    date: `2026-11-15`,
    title: `A voice for every agent on the desktop`,
    summary: `Desktop and CLI 0.14.163 with eDE 0.2.26: every agent's settings page on the desktop has a Voice section, your voice device speaks each agent's replies in that agent's voice, and your own chat bubbles in eDE take the new bubble colour.`,
    body: `- **Voice per agent**: open an agent's settings on the desktop, a team agent or the Assistant, and set its language, a voice clip, what the clip says and its wake phrase.
- **Spoken in its voice**: the desktop's voice features read each agent's replies and calls in that agent's own voice; rows you leave empty use your own voice settings.
- **eDE chat bubbles**: your own messages in eDE's chats use the same bubble colour as the desktop app.`,
  },
  {
    id: `2026-11-15-phones-bubbles-app-chat-voice`,
    date: `2026-11-15`,
    title: `Chat bubbles, one chat per app and a voice per agent on your phone`,
    summary: `Android 0.14.142 and iOS 0.14.131 bring chat bubbles with a time on each, one chat per app with its agent, a Voice section on every agent's settings page, and the / menu's notes above the card.`,
    body: `- **Chat bubbles**: messages sit in bubbles of their own colour, every bubble shows its time, and a turn that ended quietly says so on its own line.
- **One chat per app**: an app's chat is your own chat with the app's agent, and the app's settings pick where that agent runs.
- **Voice per agent**: every agent's settings page has a Voice group with its language, a voice clip, the clip's transcript and the wake phrase.
- **The / menu**: its notes and the Home menu draw above the card, as on the web.`,
  },
  {
    id: `2026-11-15-voice-per-agent`,
    date: `2026-11-15`,
    title: `Every agent gets its own voice`,
    summary: `Each agent's settings page has a Voice group: its language, a voice clip, the clip's transcript and its wake phrase. Your voice device speaks each agent's replies in that voice.`,
    body: `- **Voice per agent**: every agent's settings page, team agents and the Assistant, has a Voice group with the language, a voice clip (a WAV upload you can remove again), what the clip says and the wake phrase.
- **Spoken in its voice**: your voice device reads each agent's replies and calls in that agent's own voice. Rows you leave empty use your own voice settings.`,
  },
  {
    id: `2026-11-15-desktop-events-tab-key-reseal`,
    date: `2026-11-15`,
    title: `The Events tab, one chat per app and sturdier agent chats on the desktop`,
    summary: `Desktop and CLI 0.14.162: an app's Events tab and one chat per app on the desktop, clearer chat bubbles, messages to an agent or app that no longer fail on a chat the desktop had not caught up on, and nothing hidden under the Assistant button.`,
    body: `- **Events tab**: open an app on the desktop and pick Events to see its agent's triggers, the app's webhooks and the last week's runs.
- **One chat per app**: the chat in an app's editor is your own chat with the app's agent, and the app's settings pick where that agent runs.
- **Chat bubbles**: every bubble shows its time, and a turn that ended quietly says so on its own line.
- **Agent and app chats catch up**: when your chat with an agent or app moved on elsewhere (a new chat or new keys) before the desktop synced it, the desktop app asks the server, seals your message again and sends it once instead of failing.
- **Nothing under the Assistant button**: the floating Assistant button no longer covers the last row or a page's buttons in the bottom-right corner.`,
  },
  {
    id: `2026-11-15-one-chat-per-app`,
    date: `2026-11-15`,
    title: `One chat per app, and where its agent runs`,
    summary: `An app's editor chat is now your chat with the app's agent: one per member, never ended when you leave, and the app's settings pick where it runs.`,
    body: `- **One chat per app**: the chat in an app's editor is your own chat with the app's agent. It shows once in Chats (as the app), triggers land in it, and leaving the editor no longer ends it.
- **Where it runs**: the app's settings have a new Agent group. Runs on each member's own device by default, or pick a device shared with the team to run everyone's chat there, with its account, model, skills and MCP servers.
- **Same headers everywhere**: every group on an app's settings page now uses the same section header as the agent settings page.`,
  },
  {
    id: `2026-11-15-phones-events-tab-memory`,
    date: `2026-11-15`,
    title: `An Events tab on your phone, and Android stays open in big accounts`,
    summary: `Android 0.14.141 and iOS 0.14.130 bring every app's Events tab, re-seal a chat whose keys changed before sending, and Android keeps a large account inside its memory.`,
    body: `- **Events tab**: open an app and pick Events to see its agent's triggers, its webhooks and the last week's runs.
- **Changed keys**: a message into an encrypted chat whose keys changed meanwhile is re-sealed and sent again once, instead of failing.
- **Android memory**: a large account syncs one table at a time, so the app no longer closes itself after a while in a big chat or session list.`,
  },
  {
    id: `2026-11-14-app-events-tab`,
    date: `2026-11-14`,
    title: `An Events tab on every app`,
    summary: `Apps get an Events tab beside Preview and Data: the app agent's triggers, the app's webhooks and the runs of the last week.`,
    body: `- **Events tab**: open an app and pick Events to see its agent's triggers (schedules, team events, record writes, webhooks), switch them on or off, add schedules and events, and delete the rest.
- **What each trigger does**: a trigger that runs a binding says what it runs on a second line.
- **Recent runs**: the last week's runs with their outcome: Ran, Woke agent, Failed, Dropped (over 30 a minute), Paused (the agent's owner can't write) or Refused (a webhook delivery that didn't verify).
- **Webhooks** moved from the app's settings to the Events tab; the Automations group in settings is gone.`,
  },
  {
    id: `2026-11-14-desktop-chat-shell-folders`,
    date: `2026-11-14`,
    title: `Folders, one chat menu and a floating Assistant on the desktop`,
    summary: `Desktop and CLI 0.14.161 and eDE 0.2.25: sidebar folders you can drag, one chat shell with a single … menu, the floating Assistant, one settings page for every agent, and [Image #N] in chat composers.`,
    body: `- **Sidebar folders**: group boards, agents and apps into folders and drag them into the order you want; the order follows you to every device.
- **One chat shell**: every chat has one … menu, no gear, and your own messages show your avatar on the right.
- **Floating Assistant**: a round button in the bottom-right corner opens your Assistant's chat over the page.
- **One agent settings page**: your Assistant and your team agents share one settings page, with a Model, a Check in and triggers for every agent; an app's automations are now its agent's triggers.
- **Images in the composer**: an image you attach shows up as [Image #1] right where you are typing.
- **My issues tabs**: a board's My issues lists only your issues on that board.`,
  },
  {
    id: `2026-11-14-android-memory-stopgap`,
    date: `2026-11-14`,
    title: `Android stays open in long sessions`,
    summary: `Android 0.14.140 gives the app more memory, so it no longer crashes over and over on some phones while a large chat or session list is open.`,
    body: `- **Fewer crashes**: on phones where Exponential kept closing itself after a while in a big chat, the app now has more room and stays open. A proper fix for the memory use follows.`,
  },
  {
    id: `2026-11-14-app-triggers`,
    date: `2026-11-14`,
    title: `App automations are the app agent's triggers`,
    summary: `An app's automations now live on its agent as triggers: the same list as every agent's, and they can also wake the agent instead of running a binding.`,
    body: `- **One trigger list**: an app's automations moved onto its agent, so a schedule, a team event, a record write or a webhook is one trigger in the same list every agent has. Nothing to do on your side: existing automations moved over with their history and keep firing.
- **Wake the agent**: a trigger without a binding wakes the app's agent with a card in its chat (and an optional prompt), so judgement goes to the agent, not a fixed binding.
- **Runs as the owner**: a binding runs as the app agent's owner, the app's creator, like every trigger. It pauses while they lack write access, and the team's owners are told.
- **Rate cap**: the 30 runs a minute per app counts only runs that actually ran, so a burst no longer blocks the next minute.`,
  },
  {
    id: `2026-11-14-one-agent-settings-page`,
    date: `2026-11-14`,
    title: `One settings page for every agent`,
    summary: `Your Assistant and your team agents now share one settings page: every agent gets a Model, a Check in and its own triggers.`,
    body: `- **Same page for every agent**: Runs on (device, account, model, skills, MCP servers), then Triggers, in the same order for your Assistant and your team agents.
- **Check in for every agent**: the first Triggers row picks how often an agent checks in (every 15 or 30 minutes, every hour, every day, or off).
- **More triggers for your Assistant**: add schedules and events to your Assistant too, not just its check in.
- **Model for team agents**: pick the model a team agent runs on, like your Assistant's.`,
  },
  {
    id: `2026-11-14-phones-chat-shell-release`,
    date: `2026-11-14`,
    title: `One chat menu and sidebar folders on your phone`,
    summary: `Android 0.14.139 and iOS 0.14.129 bring the one \`…\` chat menu, your sidebar folders, My issues tabs on a board and [Image #1] placeholders in every chat composer.`,
    body: `- **One \`…\` menu**: every chat, agent and app shares one menu; the settings gear is gone and your own messages carry your picture on the right.
- **Sidebar folders**: the folders you make on the desktop app or the web show on your phone.
- **My issues**: a board's All issues, My issues and Drafts are tabs, and My issues lists only yours on that board.
- **Image placeholders**: attaching an image in a chat puts \`[Image #1]\` at the cursor.`,
  },
  {
    id: `2026-11-14-assistant-floating-button`,
    date: `2026-11-14`,
    title: `Your Assistant floats over every page`,
    summary: `On the desktop app and the wide web, your Assistant moved out of the sidebar into a round button in the bottom-right corner that opens its chat right there.`,
    body: `- **Always at hand**: the round button with the Exponential mark sits in the bottom-right corner of every page and shows the same count badge as before, yellow when it needs you.
- **Chat without leaving**: press it to chat with your Assistant in a small window over the page; the arrow opens the full chat and the minus tucks it away again.
- **Phones unchanged**: on iOS and Android your Assistant stays the first row in Chats.`,
  },
  {
    id: `2026-11-14-board-my-issues-tabs`,
    date: `2026-11-14`,
    title: `My issues shows this board's issues`,
    summary: `A board's My issues tab now lists only your issues on that board, and its count matches.`,
    body: `- **My issues**: the tab counts and lists the issues assigned to you on the board you are looking at, not across every board of the team.\n- **Board tabs**: All issues, My issues and Drafts now use the same tab strip as a session.`,
  },
  {
    id: `2026-11-14-image-placeholders-in-every-chat`,
    date: `2026-11-14`,
    title: `[Image #1] in every chat`,
    summary: `An image you attach in an open chat now drops its [Image #1] placeholder at the cursor, just like a new message does.`,
    body: `- **Placeholders everywhere**: attaching an image in a chat, an agent chat, the Assistant or an app editor puts \`[Image #1]\`, \`[Image #2]\` and so on at the cursor, so you can say which image you mean.
- **Removing an image**: its placeholder goes too and the others renumber.
- **Same limits**: four images and four files per message, with the same messages when a pick does not fit.`,
  },
  {
    id: `2026-11-14-one-chat-shell`,
    date: `2026-11-14`,
    title: `One menu for every chat`,
    summary: `Chats, agents and apps share one \`…\` menu with settings opening beside the chat, a collapse button instead of Back, your own picture on your messages, and long messages fold.`,
    body: `- **One \`…\` menu**: a chat, an agent, the Assistant and an app now share the same menu: Link or file an issue (chats and agents), Compact conversation, New conversation, the agent or app settings, then Export and Delete. The settings gear in the header and the + over the Issues tab are gone.
- **Empty tabs**: Issues, Sessions and Results stay greyed out until there is something in them.
- **Settings beside the chat**: Agent settings and App settings open next to the conversation on wide screens and as their own page on phones, never on the Settings screen. Right-clicking an agent in the sidebar offers the same menu.
- **Collapse**: on wide screens the pane next to the chat starts with a collapse button that brings the chat back to full width; pressing a tab, even the one already selected, closes whatever was open over it.
- **Apps**: the editor's tabs are Preview, Data and Versions, with the chat always on the left; Export and Delete app moved from the app's settings into the \`…\` menu, and leaving the editor no longer stops its session.
- **Sidebar**: an app's agent is listed under Apps only, in the sidebar and in Settings › Agents.
- **Your messages**: your own messages carry your picture on the right and may use the full width of the conversation.
- **Long messages**: every message longer than six lines, including reports from other sessions, folds behind Show more, and long links or codes wrap instead of stretching the bubble.`,
  },
  {
    id: `2026-11-14-sidebar-folders`,
    date: `2026-11-14`,
    title: `Sidebar folders`,
    summary: `Drag boards, agents and apps to reorder them. Drop one onto another to make a folder; your layout follows you to your phone.`,
    body: `- **Reorder**: on the desktop app and wide web, drag a board, agent or app; a line shows where it lands.\n- **Folders**: drop a row onto another and both move into a new folder, named in place (Enter saves, Esc keeps "New folder"); drop onto a folder to move in. Right-click a folder to rename or ungroup it. Folders open and close, and each device remembers which ones you folded.\n- **Phones**: the board pickers and the Apps list show your folders.`,
  },
  {
    id: `2026-11-14-desktop-agent-picks-stick`,
    date: `2026-11-14`,
    title: `Agent Skills and MCP server picks stick on the desktop`,
    summary: `Desktop and CLI 0.14.160: the Skills, MCP servers and account you pick for an agent stay picked, and your desktop or CLI device can take the screenshots an app's agent asks for.`,
    body: `- **Picks stick**: in an agent's settings on the desktop app, opening or closing the Skills, MCP servers or account list no longer clears what you picked, and model and effort picks behave the same way.
- **App screenshots on your device**: on Linux and Apple silicon, the desktop app and the CLI paint the app screens an agent asks to see, so it can check a screen and show it to you.`,
  },
  {
    id: `2026-11-14-phones-widgets-release`,
    date: `2026-11-14`,
    title: `Widgets and agent shortcuts on your phone`,
    summary: `Android 0.14.138 and iOS 0.14.128 bring the home screen widgets, agent chat shortcuts that open their chat from a cold start, and Everyone else access for apps.`,
    body: `- **Home screen widgets**: Board, My issues and Needs you; a tap opens the issue or chat.
- **Agent chat shortcuts**: long-press the app icon for your Assistant; a pinned shortcut opens that chat whether the app was closed or open.
- **App access**: owners set an app's Everyone else access in Settings › MCP › Access on phones too.`,
  },
  {
    id: `2026-11-14-phone-widgets-agent-shortcuts`,
    date: `2026-11-14`,
    title: `Home screen widgets and agent chat shortcuts`,
    summary: `Phones get Board, My issues and Needs you widgets, and a shortcut to an agent's chat now opens that chat.`,
    body: `- **Agent chat shortcuts**: long-press the app icon for your Assistant next to New issue and New chat; a shortcut you pinned to the home screen now opens that chat instead of wherever the app was, and Back returns to the Agent tab.
- **Home screen widgets**: add a board's open issues, your issues in the teams you pick, or the plans and questions waiting on you; a tap opens the issue or chat.
- **Siri and Shortcuts**: on iOS, ask to open an agent's chat in Exponential.`,
  },
  {
    id: `2026-11-14-app-agents-render`,
    date: `2026-11-14`,
    title: `App agents can check their screens`,
    summary: `An agent building an app can render or screenshot each screen as a member sees it, read the catalog in parts, and name members by user id, member id or email.`,
    body: `- **Render before publish**: an app's agent reads any screen as text, bound to real data as you or another member would see it, with the problems it finds (empty lists, failed expressions).
- **Screenshots**: on a Linux or Apple silicon device, the agent can also take a picture of a screen to check it and show you.
- **Smaller catalog reads**: agents fetch only the parts of the app catalog they need.
- **Members by any id**: writing a record for a member takes their user id, member id or email.`,
  },
  {
    id: `2026-11-14-desktop-sessions-start-at-once`,
    date: `2026-11-14`,
    title: `Queued sessions start at once on the desktop`,
    summary: `Desktop and CLI 0.14.159: a newly queued session starts right away even after a long sync backlog, typing ü through an X input method no longer crashes the app, a session nobody picked up now tells its parent, and CI runs no longer lose their runner.`,
    body: `- **Sessions start at once**: the desktop app folds a long backlog of sync changes in one step, so a session you queue starts right away instead of after the backlog.
- **No crash on ü**: typing an umlaut through an X input method on Linux no longer crashes the desktop app, and crash reports still arrive when the reporting tunnel refuses a connection.
- **Not picked up**: when a device never starts a session's first turn, the session reads Not picked up and its parent hears about it.
- **Recently touched issues**: app lists can show the issues you (or a teammate) touched within a time range.
- **CI runs keep their runner**: the CLI runs CI job steps at idle priority while the daemon keeps normal priority, so long builds no longer end as runner lost, and the desktop Runs table shows when each run started.`,
  },
  {
    id: `2026-11-14-app-default-access`,
    date: `2026-11-14`,
    title: `Choose who can use each app`,
    summary: `Owners can now set an app's access for everyone else, so an app can be limited to the members you pick.`,
    body: `- **Everyone else**: in Settings › MCP › Access each app has an Everyone else row. Set it to None and only the members you give access, the app's creator and owners see the app; Read only lets them look without changing anything.
- **Agents can set it too**: owners' agents set the default and per-member access with the apps tool.`,
  },
  {
    id: `2026-11-14-widget-reporter-emails`,
    date: `2026-11-14`,
    title: `Choose which emails widget reporters get`,
    summary: `Each widget can now turn off the confirmation and the resolved email its reporters get.`,
    body: `- **Reporter emails**: a widget's General tab has two switches, one for the confirmation on submit and one for the email when the issue is closed; Reply to reporter still always sends.`,
  },
  {
    id: `2026-11-13-apps-touched-issues`,
    date: `2026-11-13`,
    title: `Apps can list the issues you touched`,
    summary: `App bindings to exp:issues can now list the issues a member worked on in a time window, newest touch first.`,
    body: `- **Touched issues**: \`exp:issues?touched=me&since=…&until=…\` lists the issues you changed, commented on or ran a session for in that window, with when and how you touched each one; a bare date covers that whole day in the team time zone.`,
  },
  {
    id: `2026-11-13-phones-one-native-library`,
    date: `2026-11-13`,
    title: `Smaller phone apps`,
    summary: `Android 0.14.137 and iOS 0.14.127 ship one native library instead of three, so both apps download and install smaller.`,
    body: `- **Smaller phone apps**: the Android and iOS apps now carry a single native library, about 3.5 MB less on Android and 2.9 MB less on iOS.`,
  },
  {
    id: `2026-11-13-desktop-notifications-ticks`,
    date: `2026-11-13`,
    title: `Desktop notifications, delivery ticks and a lighter daemon`,
    summary: `Desktop and CLI 0.14.158: notifications in the desktop app follow the new rules, sent messages show delivery ticks, the window drags by its tab band again, and the CLI daemon uses far less memory.`,
    body: `- **Desktop notifications**: while the app has focus you get a short in-app notice instead of a system notification; reading something clears its notification, and each source can be switched off.
- **Delivery ticks**: a message you send is your own bubble right away, with ticks for received by the device and processed by the agent; a failed send offers Retry, and an unprocessed one can be cancelled.
- **The window drags again**: the desktop app's top tab band moves the window again, and its +N menu opens below the band.
- **CI runner fixes**: a new push supersedes a repository's pending runs, and the runner keeps its token out of the process list.
- **A lighter daemon**: the CLI daemon idles at a fraction of its old memory, and \`exponential devices\` lists your devices as clean rows.`,
  },
  {
    id: `2026-11-13-android-8-notifications-fix`,
    date: `2026-11-13`,
    title: `Notifications work on Android 8`,
    summary: `Android 0.14.136 fixes a crash on Android 8.0 and 8.1 when the first agent notification arrived.`,
    body: `- **Android 8.0 and 8.1**: the first notification from an agent no longer crashes the app while it sets up its notification channels.`,
  },
  {
    id: `2026-11-13-phones-notifications-ticks`,
    date: `2026-11-13`,
    title: `Notifications and delivery ticks on your phone`,
    summary: `Android 0.14.135 and iOS 0.14.126: quieter notifications that clear when read elsewhere, delivery ticks on what you send, and new Android sessions stream at once.`,
    body: `- **Quieter notifications**: while the app is open a notification shows as a short notice, or not at all when that chat is on screen; reading it on another device clears it from your phone.
- **Delivery ticks**: a message you send shows a clock until it is sent, then one tick, then two once its session has it.
- **Android chats**: a session you start from the phone streams right away, images shared from other apps reach the composer, and pasted images no longer end up in session titles.`,
  },
  {
    id: `2026-11-13-share-picked-team`,
    date: `2026-11-13`,
    title: `Shared items land in the team you pick`,
    summary: `Sharing into Exponential on Android or iPhone now files the new issue in the team you picked, on one of its boards. Issue chips have the same spacing on every platform.`,
    body: `- **Sharing**: picking a team on the Share to page now drives the whole new issue: that team's boards, its last used board as the default, and its members, labels and statuses.
- **Issue chips**: the assignee picture and label dots in an issue's chips have the same size and spacing on Android, iPhone, web and desktop.`,
  },
  {
    id: `2026-11-13-quieter-notifications`,
    date: `2026-11-13`,
    title: `Quieter notifications`,
    summary: `While the app is open you get a short notice instead of a system notification, and nothing at all when you are already looking at it. Reading something on one device clears its notification everywhere.`,
    body: `- **In the app**: a new notification shows as a toast with Open, or not at all when the chat or issue is already on screen.
- **Read once, cleared everywhere**: opening a chat or an issue, or marking things read, removes its notifications from your other devices too.
- **Choose who notifies you**: Settings › Notifications has a switch for your Personal Assistant, one per team agent and one for temporary sessions. They apply to push, desktop and email.`,
  },
  {
    id: `2026-11-13-desktop-ci-runner`,
    date: `2026-11-13`,
    title: `Desktop and CLI run your team's CI`,
    summary: `Desktop and CLI 0.14.157: the CLI daemon is a CI runner for your team, repositories show their CI runs and CI settings, and Exponential repositories work from the desktop app and the CLI.`,
    body: `- **A CI runner in the daemon**: \`exponential daemon\` runs your team's CI jobs once its device's CI runner is turned on in the device settings; it can also serve GitHub Actions for repositories that opt in.
- **Runs on the repository page**: the Runs tab lists the repository's CI runs; open one for its jobs, steps and live log, and re-run or cancel it.
- **CI settings**: a repository's Settings tab holds its pipelines, required checks, secrets and the GitHub switches.
- **Exponential repositories**: \`git clone exp://<team>/<name>\` works through the CLI and the desktop app, and the IDE sidebar shows a repository's pull requests as a tree.`,
  },
  {
    id: `2026-11-13-repo-runs-ci-settings`,
    date: `2026-11-13`,
    title: `Runs and CI settings on the repository page`,
    summary: `A repository's Runs tab lists its CI runs, and its Settings tab holds the CI setup: required checks, secrets and the GitHub switches.`,
    body: `- **Runs**: every run of the repository's CI, newest first, with its status, commit, branch, trigger and duration. Open one to see its jobs and log.
- **CI settings**: the repository's pipelines with their state, the checks the merge queue waits for, and secrets your pipelines can use (values are never shown again).
- **GitHub repositories**: report our checks to GitHub as commit statuses, and let team devices with a CI runner also run the repository's GitHub Actions jobs.`,
  },
  {
    id: `2026-11-13-own-ci-run-page`,
    date: `2026-11-13`,
    title: `Our own CI: a run page and a runner on your devices`,
    summary: `A check from Exponential's own CI opens its run: the jobs, their steps and the log as it streams. Any desktop or server can run your team's jobs.`,
    body: `- **The run page**: a check's Details open the run in the app: status, duration, runner and commit, every job, the steps of the one you pick and its log following along live. Re-run the failed jobs or cancel a run from there.
- **Runners on your devices**: a device's settings have a CI runner section: turn it on, add labels, choose how many jobs it runs at once and their timeout, and see its recent jobs. Phones set a runner up; jobs run on desktops and servers.`,
  },
  {
    id: `2026-11-13-exponential-repositories`,
    date: `2026-11-13`,
    title: `Repositories without GitHub`,
    summary: `Create a repository that lives on your team's storage: git push to exp://, open pull requests and let the merge queue land them, with backups after every merge and an optional GitHub mirror.`,
    body: `- **Exponential repositories**: Settings › Repositories › Add repository now offers GitHub or Exponential. An Exponential repository lives in your team's storage and counts toward it; \`git clone exp://<team>/<name>\` works through the CLI and the desktop app.
- **The repository page**: tap a repository to see its pull requests as a tree with checks and merge status, its branches, and its settings.
- **Backups and mirror**: every merge saves a backup you can restore, and owners can mirror the repository to GitHub.`,
  },
  {
    id: `2026-11-13-android-memory-fix`,
    date: `2026-11-13`,
    title: `Android stays within memory in large chats`,
    summary: `The Android app fixes a crash from running out of memory, and a sign-out race.`,
    body: `- **No more out-of-memory crash**: Android keeps a chat's memory bounded however large its session tree grows, so long chats no longer crash the app.
- **No surprise sign-out**: a late answer from an old login no longer signs you out of a newer one.`,
  },
  {
    id: `2026-11-13-composer-drafts-on-phones`,
    date: `2026-11-13`,
    title: `Drafts follow you to your phone`,
    summary: `iPhone, iPad and Android keep what you type in any composer as a synced draft, links open right at their card, and tables fit their columns.`,
    body: `- **Synced drafts**: text you type in a chat, comment or issue composer on a phone stays as a draft and shows up on your other devices until you send it.
- **Links land on their card**: a notification, an inbox row or a link to a question, plan or result opens the chat scrolled to that card.
- **Tables fit**: Markdown tables size their columns by the same rule on every app.`,
  },
  {
    id: `2026-11-13-desktop-drafts-badges`,
    date: `2026-11-13`,
    title: `Drafts follow you into the desktop app`,
    summary: `Desktop and CLI 0.14.156: unsent text syncs between your devices, every count is a number, tabs are back on top, tables fit their columns and Windows notifications no longer stall the app.`,
    body: `- **Synced composer drafts**: text you start in any composer (a chat, a comment, a new issue) is kept as a draft and picks up where you left it on the web, the desktop app, your phones and Local desktops.
- **Count badges**: Needs you, Chats, the Inbox and the rest show a number in one badge instead of a dot.
- **Tabs on top**: the desktop app's tabs sit in the top band again, terminals included; inside Exponential Desktop they stay at the bottom.
- **Jumps land on their card**: opening a plan or question from Needs you or a link scrolls to it, and dragging in the desktop chat selects text again.
- **Tables fit**: Markdown tables size their columns by one shared rule on every platform.
- **Windows fixes**: notifications no longer block the window, and a window closed from the taskbar no longer crashes the app.
- **Faster and lighter**: agent usage refreshes for every login in parallel, agent runs and builds run at background priority, and the desktop app hangs less on busy frames.`,
  },
  {
    id: `2026-11-13-deep-links-land`,
    date: `2026-11-13`,
    title: `Jumps to a plan or question land on it`,
    summary: `Opening a plan or question from Needs you, a link or a waiting chip now loads the chat around it, scrolls it into view and rings it, on every platform.`,
    body: `- **Older messages too**: a card older than what the chat has loaded pages the earlier messages in first, then scrolls to it.
- **Holds still**: while it gets there the chat no longer jumps back to the newest message; scrolling yourself cancels the jump.
- **Select text in the desktop chat**: dragging across a message selects its text again instead of scrolling the chat; the chat only scrolls once you drag to its edge.`,
  },
  {
    id: `2026-11-13-tabs-on-top`,
    date: `2026-11-13`,
    title: `Tabs are back on top in the desktop app`,
    summary: `The desktop app draws its tabs on top again, terminals included, in one strip; inside Exponential Desktop they stay at the bottom.`,
    body: `- **Tabs on top**: on macOS, Windows and Linux the desktop app's tabs sit in the top band again, next to the window controls; the empty space beside them still moves the window.
- **Terminals are tabs like any other**: a terminal sits in the same strip as issues and chats, and Close others and Close all take terminals too; closing a terminal that still runs something asks first.
- **Exponential Desktop**: inside Exponential Desktop the tabs stay at the bottom.`,
  },
  {
    id: `2026-11-12-phones-todo-title-cards`,
    date: `2026-11-12`,
    title: `Tidier session sheets on phones`,
    summary: `A session's to-do sheet shows its title once on every app, question cards stay with the step that posted them, and iPhone chats full of issue links no longer stall.`,
    body: `- **One to-do title**: a session's to-do sheet lists its items under one title instead of repeating it, on the web, the desktop app, iPhone, iPad and Android.
- **Cards stay put**: a question or plan card stays next to the step that posted it, even after the Assistant edits its status card.
- **No stall on iPhone**: a chat with many issue links no longer freezes the iPhone or iPad app while it syncs.`,
  },
  {
    id: `2026-11-12-count-badges`,
    date: `2026-11-12`,
    title: `One count badge everywhere`,
    summary: `Every unread or waiting signal is now a number in the same badge on every platform: yellow when something waits on you, grey for plain unread.`,
    body: `- **Numbers, not dots**: Needs you, Chats, your agents, the Inbox, Drafts, chat rows and the team picker each show how many things need you, in one badge with the same size and colours everywhere; past 99 it reads 99+.
- **Yellow means waiting on you**: a plan, a question or a ready PR turns the badge yellow; plain unread stays grey.
- **App icon**: the app icon shows how many things wait on you across all your teams.
- **Running is not a count**: the green running dots left the menu; running work shows on its own row.`,
  },
  {
    id: `2026-11-12-desktop-selection-todo`,
    date: `2026-11-12`,
    title: `Code blocks select cleanly in the desktop app`,
    summary: `Selecting text across a code block highlights every line, a session's todo list shows its title once, and busy session trees answer faster.`,
    body: `- **Code block selection**: selecting text in a code block in the desktop app highlights every selected line, not only the first.
- **Todo title once**: a session's todo list shows its title once, on every app.
- **Faster session trees**: replies and End no longer wait on each other in a busy session tree, and held trees load in batches.`,
  },
  {
    id: `2026-11-12-trash-desktop`,
    date: `2026-11-12`,
    title: `Deleted issues come back in the desktop app`,
    summary: `The desktop app and the CLI move a deleted issue to the team's trash, Local desktops included, and computer use can work with the clipboard.`,
    body: `- **Trash on the desktop**: deleting an issue in the desktop app moves it to the team's trash, and team settings › Boards lists it with Restore. A Local desktop keeps its own trash, offline.
- **Clipboard for computer use**: agents can paste text, copy the selection and read the clipboard on Linux (X11), eDE, macOS and Windows.
- **Dismissed cards stay dismissed**: a card you dismissed in a chat stays dismissed after the desktop app restarts.
- **Fable 5.2 everywhere**: every Claude child, Local runs included, runs Fable 5.2.`,
  },
  {
    id: `2026-11-12-issue-trash-on-phones`,
    date: `2026-11-12`,
    title: `Deleted issues come back on phones`,
    summary: `iPhone, iPad and Android move a deleted issue to the team's trash, and team settings › Boards lists it with Restore.`,
    body: `- **Trash on phones**: deleting an issue on iPhone, iPad or Android moves it to the team's trash with its comments, files and relations, for 30 days.
- **Deleted issues**: team settings › Boards on a phone lists the deleted issues with Restore for every member, and Delete forever for owners.`,
  },
  {
    id: `2026-11-12-issue-trash`,
    date: `2026-11-12`,
    title: `Deleted issues go to a trash`,
    summary: `Deleting an issue moves it to the team's trash for 30 days, with its comments, relations and links, and anyone on the team can restore it.`,
    body: `- **Issue trash**: deleting an issue, one or many, from any app or over MCP moves it to the team's trash. It disappears everywhere, keeps its comments, files, relations and links, and is deleted for good after 30 days.
- **Restore**: team settings › Boards lists the deleted issues with Restore for every member, and Delete forever for owners. Agents restore with the MCP issues_write restore operation.
- **In the event stream**: issue.deleted, issue.restored and issue.purged go to the team's events, so agents and apps can react.
- **Local desktops too**: a Local desktop's deleted issues go to its own trash the same way, offline, with Restore and Delete forever in its settings.`,
  },
  {
    id: `2026-11-12-large-chats-desktop`,
    date: `2026-11-12`,
    title: `Large chats open fast in the desktop app`,
    summary: `The desktop app opens long chats at once and starts without a pause, long chats scroll smoothly on the web, and desktop crash symbols upload smaller.`,
    body: `- **Large chats open fast**: the desktop app and the CLI load a long chat in windows from the device instead of all at once, start without blocking the window, and Results covers the whole chat. On the web, long chats scroll smoothly.
- **One MCP list**: Settings › MCP lists the built-in and your team's servers together, and every row unfolds to its tools.
- **Smaller crash symbols**: desktop and CLI builds upload only what crash reports need.`,
  },
  {
    id: `2026-11-12-instant-large-chats-on-phones`,
    date: `2026-11-12`,
    title: `Large chats open instantly on phones`,
    summary: `Phones show a long chat from what they stored last time while the rest loads, the MCP picker rows match the web, and Settings › MCP is one list.`,
    body: `- **Instant large chats**: iPhone, iPad and Android paint a long chat from the tail they stored last time, then catch up, so it opens without a wait.
- **MCP picker like the web**: choosing a session's MCP servers on a phone shows the same rows with each server's brand mark.
- **One MCP list**: Settings › MCP lists the built-in and your team's servers together, and every row unfolds to its tools.
- **Smaller crash symbols**: phone builds upload only what crash reports need, so symbol uploads stay small.`,
  },
  {
    id: `2026-11-12-mcp-read-and-write-tools`,
    date: `2026-11-12`,
    title: `Exponential's MCP tools come as reads and writes`,
    summary: `Every MCP tool now comes as a read-only tool plus a _write twin with titles and hints, ready for Claude's connector directory.`,
    body: `- **Reads and writes apart**: each area of Exponential's MCP server is now two tools, one that only reads (exponential_issues) and a _write twin for changes (exponential_issues_write), so Claude reads without asking and asks before it changes something.
- **Titles and hints**: every tool carries a title and a read-only or destructive hint, as Claude's connector directory asks for.
- **Use Exponential in Claude**: a new docs page covers connecting claude.ai, Claude Desktop, the mobile apps and Claude Code.`,
  },
  {
    id: `2026-11-12-crash-reports`,
    date: `2026-11-12`,
    title: `Crash reports from the desktop app, the CLI and Exponential Desktop`,
    summary: `When the desktop app, the CLI daemon or Exponential Desktop crashes, the next start sends a crash report if diagnostics are on, and every Claude login on a device now shares one set of conversations.`,
    body: `- **Crash reports**: a crash of the desktop app, the CLI daemon or Exponential Desktop is written down on the device and sent at the next start, so it can be fixed. Only with "Send diagnostics" on: when it is off, the report is deleted unsent.
- **One conversation store per device**: every Claude login shares the same conversations, plans and rewind checkpoints. The desktop app or the CLI moves existing ones over on its next start, and "Remove account" keeps a login's chats.
- **Exponential Desktop 0.2.19**: carries the same crash reports.`,
  },
  {
    id: `2026-11-12-large-chats-on-phones`,
    date: `2026-11-12`,
    title: `Large chats open fast on phones`,
    summary: `Long chats on iPhone, iPad and Android open on their newest messages and load earlier ones as you scroll up, and Android sends crash reports from the first start.`,
    body: `- **Large chats open fast**: a long chat opens on its newest messages and loads earlier ones as you scroll up, on every app.
- **Smooth scrolling**: phones read and lay out a chat off the main thread, so a busy session no longer stutters.
- **Android crash fixes**: the live feed and calls no longer crash, and crash reports are sent even before you pick a server.`,
  },
  {
    id: `2026-11-12-mcp-servers-one-list`,
    date: `2026-11-12`,
    title: `One list for every MCP server`,
    summary: `Settings › MCP lists the built-in Exponential and Team apps servers with your team's own, each unfolds to its tools, and Clients moved to the bottom.`,
    body: `- **One Servers list**: the built-in Exponential server (and Team apps, once an app exposes tools) sits in the same list as the servers your team added, with its URL and a Copy button for clients like Claude. The old Endpoint box is gone.
- **Tools on every row**: unfold any server to see its tools. Exponential's stay grouped (Work, Tracker, …) behind the filter, Team apps' by app, and a connected server lists its own.
- **Clients last**: the connected clients moved to the bottom of the page.`,
  },
  {
    id: `2026-11-12-one-conversation-store`,
    date: `2026-11-12`,
    title: `Every Claude login shares one set of conversations`,
    summary: `All Claude logins on a device now read and write the same conversations, so switching accounts carries the whole chat along and removing a login keeps its history.`,
    body: `- **One conversation store per device**: every Claude login on a device keeps its conversations, plans and rewind checkpoints in one place, so a session continues on another account with its full history and its plan.
- **Removing a login keeps its chats**: "Remove account" deletes the login and its credential from the device; the conversations it ran stay and resume on any other login.
- **Moved over on its own**: the desktop app or the CLI moves existing conversations over on its next start, skipping any login with a running session until it is idle. Nothing is deleted: a copy that differs between logins is kept aside and shown in the device's readiness list.`,
  },
  {
    id: `2026-11-12-quiet-scheduled-ticks`,
    date: `2026-11-12`,
    title: `Scheduled agents stay quiet when there is nothing to say`,
    summary: `A team agent's scheduled check that finds nothing new now ends silently instead of posting a note that it had no visible output.`,
    body: `- **Silent quiet ticks**: when a team agent's schedule fires and there is nothing to report, the turn ends without a message, so agent chats only show ticks that did something.`,
  },
  {
    id: `2026-11-12-agents-keep-mcp-servers`,
    date: `2026-11-12`,
    title: `Agents keep their MCP servers`,
    summary: `An agent now remembers the MCP servers it works with, its chat can change them from the + menu, and API-key servers can ask for several headers.`,
    body: `- **MCP servers on the agent page**: a new MCP servers row under Skills picks the team servers every run of the agent starts with: its chat, its triggers and the sessions it starts. Owners change it, members read it.
- **MCP servers in the agent chat**: the + menu of an agent's chat has MCP servers too; a change rides your next message and sticks to that conversation.
- **Several headers per key**: an API-key server can declare more than one header or variable (for example Cloudflare Access's client id and secret), and Set key asks for each one.`,
  },
  {
    id: `2026-11-11-accounts-and-slash-menu`,
    date: `2026-11-11`,
    title: `Accounts, the / menu and long first turns read right`,
    summary: `Account usage and the / menu work in every chat again, the desktop app no longer pauses when an old session reopens, and long first turns show the right context size.`,
    body: `- **Account usage loads**: the usage popover shows the session's account and numbers instead of staying on "Checking…", and says so when no login or usage is reported.
- **The / menu is back**: chats started without a coding agent list their slash commands again on every platform.
- **No pause on reopening**: the desktop app reads a reopened session off the main thread, so a busy sync no longer stalls the window.
- **1M context from the first turn**: Claude 5 sessions start out with a one-million-token context window instead of 200k.`,
  },
  {
    id: `2026-11-11-smooth-on-a-busy-team`,
    date: `2026-11-11`,
    title: `The desktop app stays smooth on a busy team`,
    summary: `A team with many running sessions no longer stalls the desktop app, and the edited-files row stays in its column.`,
    body: `- **No more stalls**: the desktop app reads synced data off the main thread and refreshes busy lists in small steps, so a team with many running sessions no longer freezes the window.
- **Faster session titles**: long session lists work out their titles in one pass.
- **The edited-files row stays put**: a chat's edited-files row keeps its counts in its own column on every platform, however long the file names.
- **Exponential Desktop 0.2.18**: carries the same shared text measuring.`,
  },
  {
    id: `2026-11-11-busy-sessions-stay-online`,
    date: `2026-11-11`,
    title: `Busy sessions no longer read offline by mistake`,
    summary: `A session your device is still running no longer flips to "device offline" while the desktop app is busy with background work, and comes back as soon as the device is seen.`,
    body: `- **Stays running**: the desktop app keeps telling the server it is online while it refreshes usage or scans worktrees, so a long turn is never shown as cut off.
- **A run that talks counts**: a session that just called Exponential itself is never marked offline, even when its device's check-in is late.
- **Back at once**: when the device is seen again, a session it still runs reads running again with no flag left behind.`,
  },
  {
    id: `2026-11-11-one-chat-composer`,
    date: `2026-11-11`,
    title: `One chat composer for the desktop app and Exponential Desktop`,
    summary: `The desktop app and Exponential Desktop now share one chat composer and one transcript, so a chat looks and works the same on both.`,
    body: `- **One composer, one look**: the desktop app's chat and Exponential Desktop's chat are now the same composer and the same transcript, so they look and behave alike.
- **The "+" menu**: attach files and pick an issue, prompt, team, model or account from the composer's "+" button.
- **Quick menus while you type**: "/" opens the CLI's commands and the team's prompts, "#" issues, "@" people and ":" emoji, right where you type.
- **Files in the card**: attached files and images sit inside the composer card, above the text.
- **Exponential Desktop 0.2.16**: the shared composer plus the chat fixes since 0.2.15 (the text field keeps the cursor while a menu is open, cleaner send button).`,
  },
  {
    id: `2026-11-11-waiting-in-the-header`,
    date: `2026-11-11`,
    title: `Waiting plans and questions are back in the header`,
    summary: `A chat's header shows every plan and question waiting on you again, from the chat and its sessions: tap one to open it.`,
    body: `- **In the header**: every waiting plan and question of the chat and of its sessions sits in the chat's header again, on every platform; on a phone it is one button with the count.
- **One tap**: a plan opens the plan page, a question takes you to its card (in its session when a session asked it), ready to answer.`,
  },
  {
    id: `2026-11-10-chat-ends-at-composer`,
    date: `2026-11-10`,
    title: `The chat ends at the composer`,
    summary: `No more shadow over the composer: the conversation scrolls up to the composer's top edge and stops there, and the newest message sits fully visible just above it.`,
    body: `- **No shadow**: the dark fade over the bottom of a chat is gone, on every platform.
- **A clean edge**: the conversation ends at the top of the composer (or the cards above it), so nothing scrolls behind the composer.`,
  },
  {
    id: `2026-11-10-no-more-freezes`,
    date: `2026-11-10`,
    title: `No more freezes with many sessions`,
    summary: `The desktop app no longer freezes for seconds when you have many sessions: the sidebar and a chat that streams elsewhere update only what changed.`,
    body: `- **No more freezes**: with thousands of sessions the desktop app's sidebar and session list update only what changed, so another chat streaming or a new event no longer freezes the window.
- **Live replies in long chats**: an agent's streamed reply now just adds to the open chat, so even a very long chat keeps up while it writes.
- **Exponential Desktop 0.2.15**: the same fix, plus the chat and genUI changes since 0.2.14.`,
  },
  {
    id: `2026-11-10-quieter-agent-chats`,
    date: `2026-11-10`,
    title: `Quieter agent chats`,
    summary: `Only your messages and the agent's real replies are bubbles: schedule ticks and PR or session updates are small centred markers, and a relayed message names its session above the bubble.`,
    body: `- **Relayed messages**: a message from another session shows that session's name above the bubble; tap the name to open the session. The whole message shows, never folded.
- **Small markers**: schedule ticks, merged or opened pull requests, CI and session updates are a small centred line instead of a bubble. A schedule tick only shows when the agent answered it.
- **No empty replies**: an agent turn with nothing to say shows nothing.`,
  },
  {
    id: `2026-11-10-smoother-scrolling`,
    date: `2026-11-10`,
    title: `Smoother scrolling through chats and lists`,
    summary: `Scrolling a long chat or list in the desktop app redraws only what moves, and Exponential Desktop 0.2.14 brings Fable 5.2 and the wider chat.`,
    body: `- **Smoother scrolling**: a long chat's first cards and a scrolled list in the desktop app redraw only what moves into view.
- **Exponential Desktop 0.2.14**: Fable 5.2 and the wider chat with the one-line composer, like the desktop app.`,
  },
  {
    id: `2026-11-10-fable-5-2`,
    date: `2026-11-10`,
    title: `Fable is always Fable 5.2`,
    summary: `Picking Fable, from a model picker or with /model fable, always runs Fable 5.2.`,
    body: `- **Fable 5.2**: every Fable pick, /model fable and a saved Fable 5.1 setting run on Fable 5.2, never an older Fable. Opus stays the default.`,
  },
  {
    id: `2026-11-10-wide-chat`,
    date: `2026-11-10`,
    title: `A wider chat and a one-line composer`,
    summary: `The chat uses the width of the window, the composer is one flat line that grows as you type, and the tabs sit on the header line.`,
    body: `- **Wider chat**: the conversation spreads across the window like a messenger, with the agent's messages on the left and yours on the right.
- **One-line composer**: the reply box starts as one flat line with + on the left and the context ring and send on the right, and grows as you type.
- **One header line**: on a wide screen the Chat, Issues, Sessions and Results tabs sit on the same line as the title, the status and the menu.`,
  },
  {
    id: `2026-11-09-smooth-chats-reliable-updates`,
    date: `2026-11-09`,
    title: `Smooth long chats, updates without GitHub's limit`,
    summary: `A long chat in the desktop app stays smooth while you type and scroll, and the desktop app and the CLI find updates through Exponential instead of GitHub's rate-limited API.`,
    body: `- **Long chats stay smooth**: typing, scrolling and an idle long chat in the desktop app no longer redo their work every frame.
- **The chat transcript**: the desktop app's Chat tab draws its messages the same way as the rest of the app.
- **Updates always show up**: the desktop app and \`exponential update\` learn about new versions from Exponential itself and download straight from the release, so a busy network that has used up GitHub's request limit no longer hides an update.
- **Exponential Desktop 0.2.13**: a chat with no agent set up offers to set up Claude Code right there.`,
  },
  {
    id: `2026-11-09-one-session-screen`,
    date: `2026-11-09`,
    title: `One screen for every chat`,
    summary: `Chats, agents, the Assistant and app editors share one screen: Chat, Issues, Sessions and Results tabs with counts, settings behind the gear.`,
    body: `- **One screen everywhere**: a chat, a team agent, the Assistant and an app's editor now open the same screen, with the avatar, the title and one status line on top.
- **Tabs with counts**: Chat, Issues, Sessions and Results sit under the header with how many each holds; an app adds Preview, Data and Versions. The chip strip and the plan tab are gone: plans and questions stay in the chat.
- **Side by side**: on a wide screen any other tab opens next to the chat, so you keep talking while you look at an issue, a session or the results.
- **The gear**: an agent's, the Assistant's and an app's settings open from the gear in the header.`,
  },
  {
    id: `2026-11-09-faster-quieter-desktop`,
    date: `2026-11-09`,
    title: `A faster, quieter desktop app`,
    summary: `The desktop app uses about a quarter of the CPU it did while idle, Home and the first issue open two to three times faster, and crashes and lag report themselves.`,
    body: `- **Quieter when idle**: animations share one timer, repaint only what moves and stop in an unfocused window, so the desktop app uses about a quarter of the CPU it did while idle.
- **Faster to open**: Home's first frame and the first issue you open draw two to three times faster.
- **Diagnostics**: the desktop app and the \`exponential\` CLI report crashes and lag, so problems get fixed faster.
- **Local desktops**: an agent's answer keeps its paragraph breaks, and its turn ends when it is done.
- **Devices**: the + menu's device list follows your devices live.`,
  },
  {
    id: `2026-11-09-ede-chat-images`,
    date: `2026-11-09`,
    title: `Images in Exponential Desktop's chat`,
    summary: `Exponential Desktop 0.2.12: attach images in the agent chat like in the desktop app, a Local desktop's messages carry their attachments, and crashes and hangs report themselves.`,
    body: `- **Images in the chat**: Exponential Desktop's agent chat takes image attachments, like the desktop app's, and a Local desktop's messages carry their attachments to the agent.
- **Diagnostics**: Exponential Desktop and its background services report crashes, hangs and slow frames, so problems get fixed faster.
- **Under the hood**: a newer window compositor and UI toolkit.`,
  },
  {
    id: `2026-11-09-swipe-app-screens`,
    date: `2026-11-09`,
    title: `Swipe between an app's screens`,
    summary: `On a phone, swipe sideways to move between an app's screens; the tab bar follows.`,
    body: `- **Swipe between app screens**: on a phone, an app with screens in its bottom tab bar pages between them with a sideways swipe, like the inbox and chat tabs; the tab bar follows.
- **Sideways content stays yours**: a swipe that starts on a table, chart, carousel or slider scrolls that, not the screen.`,
  },
  {
    id: `2026-11-09-android-diagnostics`,
    date: `2026-11-09`,
    title: `Android diagnostics, opt-out in Settings`,
    summary: `Android sends crash, ANR and performance diagnostics only through our own servers, with your user id only; turn it off with Send diagnostics.`,
    body: `- **Crash and performance diagnostics**: the Android app reports crashes, ANRs and performance through our own servers only, never straight to a third party, with your user id and nothing else, deleted after 30 days.
- **Send diagnostics**: on by default, off in Settings → Account → Privacy, per device.`,
  },
  {
    id: `2026-11-09-desktop-diagnostics`,
    date: `2026-11-09`,
    title: `Send diagnostics, your choice`,
    summary: `The desktop app and the CLI send crash and performance diagnostics through our own servers, with your user id only; turn it off in Settings → Account → Privacy.`,
    body: `- **Diagnostics**: the desktop app and the \`exponential\` CLI send crash reports and performance traces, so we can find what makes the app slow. They only ever go through our own servers, carry your user id and nothing else, and are deleted after 30 days.
- **Send diagnostics**: switch it off in Settings → Account → Privacy; for the CLI, set \`EXP_DIAGNOSTICS=0\` or run \`exponential diagnostics off\`.`,
  },
  {
    id: `2026-11-09-send-diagnostics`,
    date: `2026-11-09`,
    title: `Crash and performance diagnostics on the web`,
    summary: `The web app reports crashes and slow spots to our own servers, and Send diagnostics in Settings → Account turns it off in this browser.`,
    body: `- **Diagnostics on the web**: the web app reports crashes, errors and performance timings, so we find and fix problems faster.
- **Only to our own servers**: reports go through Exponential to our self-hosted error tracker in Germany, carry your user id and never your name or email, and are deleted after 30 days.
- **Privacy policy**: it says what diagnostics collect, why, and for how long.
- **Send diagnostics**: Settings → Account → Privacy on the web turns it off in this browser.`,
  },
  {
    id: `2026-11-09-exponential-desktop-diagnostics`,
    date: `2026-11-09`,
    title: `Exponential Desktop diagnostics, through our servers`,
    summary: `Exponential Desktop sends crash and performance diagnostics only through Exponential's own servers, with your user id only; turn it off with Send diagnostics in Settings → About.`,
    body: `- **Diagnostics through our servers**: Exponential Desktop reports crashes, errors and slow frames only through your Exponential server, never straight to a third party. Reports carry your user id and nothing else about you (no email, name or IP address), and are deleted after 30 days.
- **Send diagnostics**: Settings → About has a switch to turn it off, or start with \`EXP_DIAGNOSTICS=0\`.
- **Settings stick again**: settings like the keyboard layout are no longer ignored after you pick a theme.`,
  },
  {
    id: `2026-11-09-ios-crash-reports`,
    date: `2026-11-09`,
    title: `Crash reports from iPhone`,
    summary: `The iPhone app sends crash, hang and performance diagnostics only through our own servers; turn it off with Send diagnostics in Settings → Account → Privacy.`,
    body: `- **Crash and hang reports**: the iPhone app reports crashes, freezes and slow screens so we can fix them, sent only through our own servers and deleted after 30 days.
- **Only your user id**: reports carry no email, name or IP, and passwords, tokens and cookies are removed before anything leaves your phone.
- **Send diagnostics**: on by default, turn it off in Settings → Account → Privacy.`,
  },
  {
    id: `2026-11-08-install-claude-code-in-the-app`,
    date: `2026-11-08`,
    title: `Install Claude Code from the app`,
    summary: `When Claude Code is missing, Install in the desktop app runs Anthropic's own installer for you; then sign in as usual.`,
    body: `- **Install Claude Code from the app**: on a device without Claude Code, Install in the device checklist runs Anthropic's official installer right there, instead of opening the docs. Sign in next, like always: Exponential never touches your login.
- **Update installs it too**: asking a device without Claude Code to update installs it the same way.`,
  },
  {
    id: `2026-11-08-search-by-creator`,
    date: `2026-11-08`,
    title: `Search by creator, boards in one list`,
    summary: `Issue search finds who created an issue with by:<name>, Settings → Boards lists live, archived and trashed boards together, every session runs on Opus, and the desktop app's corner is the Assistant.`,
    body: `- **Search by creator**: issue search matches who created an issue, like \`by:dana\`, on the web, desktop, iPhone and Android.
- **Settings → Boards**: live, archived and trashed boards are one list.
- **Opus everywhere**: every session runs on Opus, so the thread and subagent model settings are gone.
- **The Assistant in the corner**: the desktop app's corner opens the Assistant, + opens the composer, and the Computer button sits beside the Assistant and the gear.
- **Exponential Desktop chat**: the composer takes @ and # mentions and : emoji, like the desktop app.
- **Screen readers**: every desktop button, row, tab and card has a name and role.`,
  },
  {
    id: `2026-11-08-every-chat-a-group-chat`,
    date: `2026-11-08`,
    title: `Every chat reads like a group chat`,
    summary: `Every message shows who sent it: a person's avatar and name, an agent's mark, a session's title; a message from another session opens it.`,
    body: `- **Every chat reads like a group chat**: on every device, messages from anyone but you sit under the sender's avatar and name, and back-to-back messages from one sender share them; yours stay on the right.
- **Messages between sessions**: a report or message from another session is a bubble with that session's name and a ›; tap it to open that session. The separate "Started by", "Report from" and "Message from" lines are gone.
- **The agent's replies are bubbles** on the web and the desktop app too, like on the phones.`,
  },
  {
    id: `2026-11-08-app-editor-says-why`,
    date: `2026-11-08`,
    title: `The app editor says why nothing starts`,
    summary: `The app editor's header shows its status and device, like queued · no device online, and its + menu picks the Device, Account and Model it builds on.`,
    body: `- **App editor**: the header shows what the editor session is doing and on which device, for example \`queued · no device online\`, so a stuck start is never silent.
- **Pick where it builds**: the app editor's + menu has Device, Account and Model, like every chat, and the first message starts on what you picked.`,
  },
  {
    id: `2026-11-08-auto-merge-for-every-team`,
    date: `2026-11-08`,
    title: `Auto-merge for every team`,
    summary: `When a pull request is ready, the merge train tests it with others and lands it on its own; Hold or Merge now from the … menu.`,
    body: `- **Auto-merge for every team**: when a pull request is ready, the merge train tests it together with others and lands it on its own, then tells the agent that opened it.
- **Hold or Merge now**: the … menu of a pull request holds its auto-merge, and team owners can merge it now.
- **Settings → Merge**: pick Automatic or After approval; with After approval a ready pull request waits for Needs approval first.
- **Local desktops stay on Exponential Desktop**: outside Exponential Desktop the desktop app no longer offers Local desktops, and anyone left on one starts back on their signed-in account and teams, with no new sign-in.`,
  },
  {
    id: `2026-11-08-local-desktops-complete`,
    date: `2026-11-08`,
    title: `Local desktops are complete`,
    summary: `A Local desktop's apps keep their own records, new issues and drafts work there, its chat lists the desktop's agents, and Settings open in the sidebar; Alt-Tab picks the tile you hover.`,
    body: `- **Local desktops**: a Local desktop's apps keep their own records, the new-issue button opens the app's new issue there and its draft saves, and the chat lists the desktop's own agents.
- **Sidebar**: Settings open into the sidebar like in the desktop app, and the rail's team chats show unread and open in the chat panel; agents' icons draw in their colour.
- **Alt-Tab**: the tile you hover is the one Alt-Tab picks, like on Mint.`,
  },
  {
    id: `2026-11-08-desktop-follows-exponential-desktop`,
    date: `2026-11-08`,
    title: `The desktop app follows Exponential Desktop`,
    summary: `On Exponential Desktop the app starts on the right account and desktop and follows you onto Local desktops; Alt-Tab, the icon rail, the shared chat and start-menu search arrive with eDE 0.2.9.`,
    body: `- **Follows Exponential Desktop**: on Exponential Desktop the app starts on the account that owns the desktop's team, where the switcher is, and follows you onto Local desktops.
- **Exponential Desktop 0.2.9**: Alt-Tab with icons and thumbnails, the IDE's icon rail as the sidebar, the shared agent chat in its panel, the inbox in the bell, and start-menu search across every team and Local desktop.`,
  },
  {
    id: `2026-11-08-desktop-on-exponential-desktop`,
    date: `2026-11-08`,
    title: `The desktop app on Exponential Desktop`,
    summary: `On Exponential Desktop the app runs once as your device and fills the screen, windows get one title bar, switching teams lands, and an idle desktop stops redrawing; password fields are masked.`,
    body: `- **Password fields are masked**: password fields in apps and on the Exponential Desktop lock screen show dots instead of the typed text.
- **One app per desktop**: on Exponential Desktop the desktop app runs once per session, stays resident as your device and fills the screen.
- **Windows**: every window has one title bar with the usual window controls, and dragging a window out of a tile works better.
- **Switching teams**: picking a team in the switcher lands on it, and the connection state is shown clearly.
- **Screens and taskbar**: the taskbar, sidebar and desktop follow a screen's new size, taskbar previews keep their pictures in their box, and a failed frame redraws the whole screen.
- **Less work when idle**: an idle desktop stops redrawing, so it uses less power.`,
  },
  {
    id: `2026-11-07-app-forms-save-on-phones`,
    date: `2026-11-07`,
    title: `App forms save again on phones`,
    summary: `Saving a record in an app works again on iPhone and Android.`,
    body: `- **App forms on phones**: on iPhone and Android, saving a record in an app form was silently refused; it saves again, and no half-sent change stays stuck in the outbox.`,
  },
  {
    id: `2026-11-07-canvas-and-a2ui`,
    date: `2026-11-07`,
    title: `Drawing in apps, and the next app format`,
    summary: `Apps can draw on a canvas, show half-checked boxes and richer progress, and every app now reads the next version of the app format ahead of the switch.`,
    body: `- **Canvas**: apps can draw shapes, text and paths on a canvas and react to taps and drags, the same on the web, desktop, iPhone and Android.
- **Controls**: a checkbox can be half-checked, a progress bar can show its value as text with a detail line, and a stepper can collapse its finished steps.
- **Checks and accessibility**: an app's checks can warn instead of only failing, and screen readers hear live updates and skip hidden parts.
- **The next app format**: every app now reads A2UI 1.0 and still reads today's format, so apps keep working when the switch comes.`,
  },
  {
    id: `2026-11-07-assistant-in-every-team`,
    date: `2026-11-07`,
    title: `Your Assistant in every team, and team Coordinators`,
    summary: `Your Assistant works across all your teams, each team's owners can name a Coordinator agent that the team's work goes to, and plans on desktop no longer overlap.`,
    body: `- **One Assistant across teams**: your Assistant is found in every team you are in, and the composer's + menu lets you pick which teams it works with.
- **Coordinator**: in Team settings › Agents, owners pick one team agent as the team's Coordinator; members' Assistants hand that team's work to it.
- **Chats report back**: a chat an agent started reports to that agent again after it is revived.
- **Plans on desktop**: each plan block is as tall as its content, so blocks no longer overlap.
- **Picks marked**: Teams, MCP servers and Skills picks show a check on iPhone and Android, like on the web and desktop.`,
  },
  {
    id: `2026-11-06-trees-popovers-and-folding-rows`,
    date: `2026-11-06`,
    title: `Trees, popovers and folding rows in apps`,
    summary: `Apps can show trees, rows that fold open, popovers and menus anchored to any element, and a compact sidebar rail; a value an action sets now reaches a field you are typing in.`,
    body: `- **Trees**: apps can show a tree that expands and collapses, loads children on demand and works with the keyboard.
- **Folding rows**: a row with children folds open under its head.
- **Popovers and menus**: an app's popover or menu opens anchored to the element you pressed, flips to stay on screen and closes with Escape.
- **Sidebar rail**: an app's sidebar can collapse to a rail of icons with badges and tooltips.
- **Typing**: when an app's action sets a value, it reaches the field you are typing in instead of being overwritten.
- **Fixes**: an app screen without a shell scrolls, and a refused action's toast reads as plain words.`,
  },
  {
    id: `2026-11-06-one-markdown-everywhere`,
    date: `2026-11-06`,
    title: `One Markdown on every app`,
    summary: `Issues, comments and chats render Markdown the same way on the web, desktop, iPhone and Android, apps get an inline calendar and a richer slider, and screenshots match the new look.`,
    body: `- **Markdown**: issue descriptions, comments and chat messages now render through one Markdown renderer on the web, desktop, iPhone and Android, so headings, lists, code, tables and images look the same everywhere.
- **Apps**: date pickers can show an inline calendar with marked days and today, and a slider can show an icon, an end label and its value.
- **Apps need the latest version**: apps now use a new package format; on an older version an app asks you to update before it opens.
- **Store pictures**: the screenshots on every store and the site show today's look.`,
  },
  {
    id: `2026-11-06-exponential-desktop-packages`,
    date: `2026-11-06`,
    title: `Exponential Desktop: install and update it from our package repositories`,
    summary: `The Linux desktop environment is now Exponential Desktop, with signed repositories for Ubuntu, Mint, Debian, Fedora and Arch.`,
    body: `- **Install with one line**: \`curl -fsSL https://exponential.at/desktop/setup.sh | sudo sh\` adds the repository and installs it; updates arrive with your system's own updates.
- **Seven systems tested**: Ubuntu 24.04 and 26.04, Linux Mint 22, Debian 13, Fedora 44 and 45, and Arch install it on every release.
- **System check in Settings**: About lists what the machine needs (GPU, displays, Xwayland, NVIDIA) with the fix for anything missing.
- **New name**: Exponential Desktop replaces eDE; an installed \`ede\` package upgrades in place and keeps your documents and history.`,
  },
  {
    id: `2026-11-06-merge-status-ipad-and-siri`,
    date: `2026-11-06`,
    title: `Merge status, a real iPad layout, Siri and Spotlight`,
    summary: `Pull requests show where they stand with Merge now and Hold, the iPad gets sidebar, list and detail, and iPhone gets Live Activities, Spotlight and Siri.`,
    body: `- **Merge status**: every pull request shows a status pill (checks running, failing, conflict, needs approval, ready) with Merge now, Hold and Resume, a stuck pull request shows up in Needs you, and Settings has a Merge row for the team's merge mode.
- **iPad**: the iPad gets the desktop's shape, with a sidebar, a list and the detail side by side.
- **iPhone**: running sessions show as a Live Activity on the Lock Screen and in the Dynamic Island, issues and chats appear in Spotlight, and Siri and Shortcuts can create an issue or start a chat.
- **Android**: Google Assistant can create an issue or a message, and issues and chats show up in the phone's search.
- **Markdown**: code blocks are highlighted, and long answers render smoothly while they stream in.
- **Desktop**: right-click a message in any chat to copy it.
- **Same look**: dialogs keep their bottom edge, and the last differences between the apps are gone.`,
  },
  {
    id: `2026-11-06-lock-screen-and-notification-answers`,
    date: `2026-11-06`,
    title: `Lock screen sessions and answers from notifications`,
    summary: `On Android, running sessions show on the lock screen and you can answer a plan or question straight from its notification; Mark all read works on desktop again.`,
    body: `- **Lock screen (Android)**: a session that is running shows on the lock screen as a live update.
- **Answer from the notification (Android)**: approve a plan or ask for changes, pick a question's option, or reply to a mention without opening the app.
- **App icon shortcuts (Android)**: long-press the app icon for New issue, New chat, Search and your newest chat.
- **Mark all read**: works on desktop again, and if it fails on any app you get a message with Retry instead of nothing.
- **App forms**: a number field that starts with a value selects it when you tap in, so the first Save works; date-times in record tables read as dates.
- **Markdown in apps**: app text renders the same on the web, desktop, iPhone and Android.`,
  },
  {
    id: `2026-11-06-issues-reach-done`,
    date: `2026-11-06`,
    title: `Issues reach Done reliably`,
    summary: `An issue moves when its pull request merges, even if a webhook was missed, and unlinking a PR keeps a reference to it.`,
    body: `- **Issues reach Done reliably**: when a linked pull request merges, its issues move to Done even if GitHub's webhook never arrived; quiet open PRs are re-checked in the background.
- **Links**: unlinking a pull request from an issue keeps a reference to it, and a parent issue rolls up its sub-issues' pull requests.`,
  },
  {
    id: `2026-11-06-plans-and-offline-devices`,
    date: `2026-11-06`,
    title: `Plans settle, offline devices say so`,
    summary: `An approved plan gets a check and decided plans leave the tab list, Needs you shows every waiting card, and a session on an offline device says so with a way to move it.`,
    body: `- **Plans**: an approved plan's tab gets a check, and a plan you decided leaves the chat's tab list instead of staying open. On wide screens the plan page keeps its questions beside it.
- **Needs you**: one flat list with every waiting plan and question, including several from the same chat.
- **Offline devices**: a session whose device went offline reads Device offline instead of an empty Needs you, says the device is offline with a Move button to run it elsewhere, and reconnects as soon as the device is back.
- **Desktop and Linux**: the icon set gains power and the eDE desktop icons.`,
  },
  {
    id: `2026-11-05-apps-automations-and-rollback`,
    date: `2026-11-05`,
    title: `Dropped runs, rollback warnings, via on issues`,
    summary: `Automations rows show the runs the rate limit dropped, publishing an older app version warns that migrated data stays, and issues an app created read via that app.`,
    body: `- **Automations**: an app's record automations that fire more than 30 times a minute are dropped, not retried, and the Automations row shows how many were dropped.
- **Rollback warning**: publishing an older version of an app, past a version that migrated its records, asks first: the records stay in the newer shape.
- **Via the app**: board and My issues rows end with "via" the app that created the issue, on every app.`,
  },
  {
    id: `2026-11-05-same-look-and-fixes`,
    date: `2026-11-05`,
    title: `One look on every app, and fixes`,
    summary: `Issues, settings, chats and shared pieces look the same on every app; long chats open without freezing desktop, and date-times in app records stay put.`,
    body: `- **Same look everywhere**: issues, settings, sessions, chats, calls and apps now look the same on the web, desktop, iPhone and Android: one primary button, one yellow, inline chips on one line and the same transcript rows.
- **Long chats**: opening a long agent chat no longer freezes the desktop app, also when it reopens that chat on launch.
- **Dates in apps**: saving a date-time record on a phone no longer shifts it by your time zone, and desktop reads app date-times in your zone instead of UTC.
- **Drawers**: a top or bottom drawer in an app spans the whole window on desktop, iPhone and Android, and a top drawer on Android opens from the top.
- **Offline devices**: when a session's device goes offline mid-run and stays offline, the session reaches Needs you after 30 minutes with a notice saying so, instead of waiting silently.
- **Android**: signing out no longer crashes the app.
- **Guest pages**: a public page that shows an app's own screen opens instead of reading as a dead link, and a file uploaded to a session is a link instead of an empty tile.`,
  },
  {
    id: `2026-11-05-apps-polish`,
    date: `2026-11-05`,
    title: `Apps polish`,
    summary: `Records get date-time pickers and an Author field for owners, owners set public link expiry, app writes say which app made them, and app actions behave the same on every device.`,
    body: `- **Records**: a date-time field is a date and a time picker in the team's time zone, a team owner can pick a record's author, and a save the server refuses says why under the form instead of closing it. On a phone, a table row has its own Delete.
- **Owners only**: the time tracker's Team settings card shows only to team owners, and apps can read whether you are an owner.
- **Public links**: an owner sets when a public link expires from Settings, and a public view link can show an app's own screen.
- **Via the app**: changes made through an app's screens read "via" that app in the history, on every device.
- **Every device**: an app's actions that set values or open links run on every app, and on desktop a button press saves the field you were still typing in first.
- **Quota**: restoring a deleted record counts against the team's record limit, like creating one.
- **Known limit**: CLI daemons still on 0.14.79 cannot Continue a run, so a restarted run reaches Needs you 5 minutes later and its parent session is not woken. Update the CLI to fix it.`,
  },
  {
    id: `2026-11-05-exponential-sdk`,
    date: `2026-11-05`,
    title: `The open libraries are now the Exponential SDK`,
    summary: `genUI, Motion, Voice, P2P, Computer Use, MCP Proxy, Agents, Core and Apps are its modules; docs moved to /docs/sdk/.`,
    body: `- **New names**: genUI, Motion, Voice, P2P, Computer Use, MCP Proxy, Agents, Core and Apps replace the old library names everywhere you read them; package names and release tags stay.
- **Docs**: product pages live under /sdk/ and docs under /docs/sdk/, and every old link still lands on the right page.
- **Built-in skills**: exponential-ui is now exponential-genui, and picks and agents that used it follow.
- **Same look everywhere**: one chat header on every app, one warning colour, and a file in an encrypted chat shows as a file line instead of a broken image.
- **Needs you**: a pull request stacked on a draft waits until the draft is ready.
- **App forms**: a date and time field has real pickers, a team owner can pick a record's author, a refused save shows under the form, and a record can be deleted on a phone.`,
  },
  {
    id: `2026-11-05-chats-grouped-stories-gone`,
    date: `2026-11-05`,
    title: `Chats are grouped and stories are gone`,
    summary: `Needs you lists every plan and question, Results keeps what agents show you, Inbox opens from an icon.`,
    body: `- **Chats**: the list groups into Needs you, Working, Unread and Chats, with no circles or filter chips above it.
- **Needs you**: every plan and question waiting on you and every PR ready to merge, in one list across the team.
- **Results**: a chat's last tab keeps everything its agents showed you, and a picture opens full size.
- **Plans**: a decision on the Plan tab returns you to the conversation, where the agent carries on.
- **Inbox**: opens from an icon next to Search on wide screens, and My issues is a pill on the board.
- **App connections**: a team owner picks which of the team's MCP servers fills each connection an app needs, now on iPhone and Android too.
- **Fixes**: a finished session can always be ended, even in an encrypted chat, and the Windows app starts again by itself after an update.`,
  },
  {
    id: `2026-11-05-plans-stay-open`,
    date: `2026-11-05`,
    title: `Plans stay open`,
    summary: `A session's plan opens as its tab again and stays open with its strip, long answers wrap in cards, and desktop downloads always find a build.`,
    body: `- **Plans**: opening a session's plan in an agent chat keeps it open, with its tab strip, on every app.
- **Cards**: long answers wrap inside their card on desktop instead of running off the edge.
- **Downloads**: the desktop download links fall back to the newest release that has your platform's build.
- **Starting sessions**: a start whose base branch is not on GitHub says what to do, and the desktop app recovers starts it had not finished.
- **Reconnecting**: the desktop app reconnects to the relay sooner after a dropped connection.`,
  },
  {
    id: `2026-11-04-apps-read-better-on-phones`,
    date: `2026-11-04`,
    title: `Apps read better on phones`,
    summary: `Timelines and wide tables in apps read well on narrow phones, an app that fails to load keeps its shell, and #issue references in app text link up.`,
    body: `- **Narrow phones**: an app's timeline and three-column tables stay readable on a narrow phone, scrolling sideways instead of squeezing.
- **Apps that fail to load**: when a stored app no longer validates, it keeps its shell and says what is wrong instead of a blank page.
- **Dialogs and drawers**: on iPhone and desktop, an app's dialogs and drawers open above the whole window.
- **Links**: #issue references in an app's text link to the issue, and an app's own links work on desktop and iPhone.
- **Attention and usage**: the attention ring and the 5-hour and weekly usage windows look the same on every app.`,
  },
  {
    id: `2026-11-04-app-fixes`,
    date: `2026-11-04`,
    title: `App fixes`,
    summary: `Closing an app's form or drawer keeps it closed, tapping a row in a record table opens the record, and side drawers fit their content.`,
    body: `- **Forms and drawers**: closing an app's form, dialog or drawer keeps it closed instead of opening it again.
- **Record rows**: tapping a row in an app's record table opens that record on every app.
- **Drawers**: a side drawer is as wide as its content, not the whole screen.
- **Text**: counts read correctly ("1 record", "3 records"), and long captions wrap instead of being cut off.`,
  },
  {
    id: `2026-11-04-links-open-in-the-app`,
    date: `2026-11-04`,
    title: `Links open in the app`,
    summary: `Links in chats, cards and apps now open the right screen in Exponential instead of the browser, apps can open each other's screens, and owners can share an app through a public link.`,
    body: `- **In-app links**: a link to an issue, a session, a settings page or a plan in a chat, a card or an app opens that screen in the app, on every platform.
- **Apps open apps**: an app can expose screens, and other apps link straight to them.
- **Public links**: owners can share an app through a link people outside the team can open and fill in.
- **Update your apps**: apps are now format 4; an app you haven't updated shows an update prompt until it is.`,
  },
  {
    id: `2026-11-04-share-into-chats`,
    date: `2026-11-04`,
    title: `Share into a chat or to an agent`,
    summary: `Sharing into Exponential now asks where it goes, and the + menu takes photos directly.`,
    body: `- **Share to**: a share opens New issue, New chat or any agent, and nothing is sent until you tap Send
- **Share sheet**: agents and recent chats appear in the system share sheet on iOS and Android
- **Files**: the Android and iOS apps now accept shared files as well as images and text
- **Selected text**: on Android, select text in any app and share it to Exponential
- **Camera**: the + menu on phones offers Camera, Photos and File, and Photos and File let you pick several at once
- **Web app**: an installed Exponential web app can receive shares too`,
  },
  {
    id: `2026-11-04-app-public-links`,
    date: `2026-11-04`,
    title: `Public links for apps`,
    summary: `An app can offer a public form or a read-only list through a private link, on web first.`,
    body: `- **Form links**: a guest fills one form and creates one record, shown as Guest in the app.
- **View links**: a guest reads a snapshot of the fields the app names, nothing else.
- **Owner control**: an owner turns a link on in the app's Settings, copies it, or replaces it with a new one.`,
  },
  {
    id: `2026-11-04-app-record-macros`,
    date: `2026-11-04`,
    title: `Record forms and tables in apps`,
    summary: `An app can show a kind's records as a sortable table and its add/edit form from one building block each.`,
    body: `- **Record table**: the records of one kind with a count, Add, sortable typed columns and Edit and Delete per row; phones show the same records as a list.
- **Record form**: one field per field of the kind, checked as you type; saving adds or updates the record.
- **CRM template**: the Contacts screen uses the record table.`,
  },
  {
    id: `2026-11-04-plan-is-a-tab`,
    date: `2026-11-04`,
    title: `The plan is a tab`,
    summary: `A session's plan opens as its own tab under the strip, the conversation keeps one row for it, and questions float above the composer.`,
    body: `- **Plan tab**: the plan opens in its own tab, full width under the session strip, on the same background as the conversation; the tabs stay where they are.
- **One row**: the conversation shows the plan as a single row that opens the tab, instead of the whole plan inline.
- **Questions**: a plan's open questions float above the composer until you answer them.`,
  },
  {
    id: `2026-11-04-team-images-device-cards`,
    date: `2026-11-04`,
    title: `Team images and device cards`,
    summary: `Teams can have their own image, phones get the team switcher, and device cards expand to show an account's plan and limits.`,
    body: `- **Team image**: owners can give a team its own image; it shows as the team mark everywhere, with the switcher caret beside it, and phones get the team switcher too.
- **Device cards**: tap an account on a device card to expand it and see its email, plan and limits; the card remembers it. On phones the actions open as a bottom sheet.
- **Sending into a locked chat**: a message sent into an idle end-to-end encrypted chat without a key now sets the key up instead of failing.`,
  },
  {
    id: `2026-11-04-agent-chats-reach-agents`,
    date: `2026-11-04`,
    title: `Start coding to an agent now reaches it`,
    summary: `Start coding to an agent now reaches it; agent chats stay a plain conversation.`,
    body: `- **Agents get the issue**: Start coding (and any send) to an agent now always reaches it, with the issue as a message.
- **Plain agent chats**: an agent's chat is just the conversation; it no longer collects linked issues.`,
  },
  {
    id: `2026-11-04-agent-keys-off-argv`,
    date: `2026-11-04`,
    title: `Agent keys stay off the command line on Linux`,
    summary: `Security fix for Linux: on systemd 258 or newer the agent's API key could appear in process listings; update to 0.14.119.`,
    body: `- **Security fix**: Linux on systemd 258 or newer (e.g. Ubuntu 26.04): the agent's API key could appear in process listings. Fixed in 0.14.119. If that machine is shared or logs command lines, rotate your personal key and team MCP credentials.
- **Forwarded images**: the agent's run playbook tells it to forward pasted images when it hands work on.`,
  },
  {
    id: `2026-11-04-pasted-images`,
    date: `2026-11-04`,
    title: `Pasted images reach the agent and show in chats`,
    summary: `Images you paste travel with the message when an agent hands work on, and chat messages with text and images show their thumbnails.`,
    body: `- **Handed-on images**: when an agent delegates a task, the images you pasted go with it by reference, instead of being lost or re-uploaded.
- **Thumbnails**: a chat message with text and images shows the images as thumbnails under the text, on every app.`,
  },
  {
    id: `2026-11-03-apps-run-full-screen`,
    date: `2026-11-03`,
    title: `Apps open full screen`,
    summary: `Clicking an app in the sidebar runs it full screen, as your team uses it; the gear opens the editor.`,
    body: `- **Run**: an app's row in the sidebar (on phones, the Apps tab) opens the published app full screen, with its screens.
- **Edit**: the editor opens from the row's gear, from Settings, or on phones from the app's ⋯ menu (Edit app).
- **New app**: the Apps + opens a menu with New app and Import….
- **Links**: links to an app's screen open the running app.
- **No Apps page**: the separate Apps list page and Settings › Apps are gone; the sidebar lists your apps.`,
  },
  {
    id: `2026-11-03-web-settings-sidebar`,
    date: `2026-11-03`,
    title: `Web Settings match the desktop app`,
    summary: `On the web, Settings no longer folds the sidebar into icons: the settings list takes its place, like in the desktop app.`,
    body: `- **Settings list**: the settings list replaces the sidebar while Settings is open, and the back arrow returns to where you were.
- **No tabs in Settings**: the tab strip stays empty while Settings is open, like in the desktop app.`,
  },
  {
    id: `2026-11-03-compact-trigger-switches`,
    date: `2026-11-03`,
    title: `Smaller trigger switches`,
    summary: `An agent's trigger rows carry the compact switch, the same size on web, desktop, iOS and Android.`,
    body: `- **Trigger rows**: the on/off switch beside each trigger in an agent's settings is the compact switch on every platform, so it no longer outweighs the row on phones.`,
  },
  {
    id: `2026-11-03-phone-call-pill`,
    date: `2026-11-03`,
    title: `Keep a call going while you use the app`,
    summary: `On your phone, minimize a call with your agent into a small floating pill and keep working; tap it to go back to the call.`,
    body: `- **Minimize**: the chevron at the call screen's top left, a swipe down (iPhone) or Back (Android) turns the call into a floating pill over every screen; the call goes on.
- **The pill**: the agent, the call's timer, the voice wave, Mute and End call, the same pill the desktop app shows while its windows are in the background.
- **Move it**: drag the pill anywhere; it stays where you put it. Tap it to open the call screen again.`,
  },
  {
    id: `2026-11-03-sealed-open-at-launch`,
    date: `2026-11-03`,
    title: `Encrypted chats open at launch`,
    summary: `End-to-end encrypted messages open the moment the app starts, offline too, instead of waiting for the key.`,
    body: `- **Encrypted chats**: the keys this device already holds open its end-to-end encrypted messages on the first screen after a launch, before it reconnects; a key that arrives later opens the waiting messages right away.`,
  },
  {
    id: `2026-11-03-inbox-keeps-sidebar`,
    date: `2026-11-03`,
    title: `The Inbox keeps the sidebar`,
    summary: `On the web, opening the Inbox no longer folds the sidebar into icons: the notifications sit beside it, like in the desktop app.`,
    body: `- **Full sidebar**: the Inbox keeps the whole sidebar; its list is a column inside the page, with the selected notification to its right.
- **Resizable**: drag the list's right edge to make it wider or narrower.`,
  },
  {
    id: `2026-11-03-e2e-encrypted-wording`,
    date: `2026-11-03`,
    title: `End-to-end encrypted, in plain words`,
    summary: `Chats, errors and the website now say end-to-end encrypted where they used to say sealed.`,
    body: `- **Wording**: what used to read "sealed" now reads "end-to-end encrypted", in the apps, their messages and on exponential.at.`,
  },
  {
    id: `2026-11-03-device-mcp-servers`,
    date: `2026-11-03`,
    title: `MCP servers on your own machine`,
    summary: `A team MCP server can run on an owner's desktop app or CLI daemon, so apps can use command servers and servers only your network reaches.`,
    body: `- **Runs on**: when adding or editing a server, a team owner picks one of their own machines to run it on; the server's row reads "Runs on <device>".
- **Apps**: that owner's app tools, upstream reads and the automations they sponsor run there; nobody else's calls use the machine.
- **Offline**: while the machine is offline, apps keep their default values and show "<server> runs on <device>, offline".
- **LAN addresses**: plain http:// is accepted for local addresses (192.168.x.x, .local, .lan).`,
  },
  {
    id: `2026-11-03-app-screens`,
    date: `2026-11-03`,
    title: `Apps with several screens`,
    summary: `An app can have several screens: the preview shows them in a sidebar, or a tab bar on phones, and a link can open any screen.`,
    body: `- **Screens**: an app can list up to five screens; the editor's preview shows them as a sidebar on wide frames and as the bottom tab bar on phones and in the Phone frame.
- **Links to a screen**: a link like /t/team/apps/crm/deals?stage=won opens the app's editor on that screen, on the web and in the apps.
- **Navigation from the app**: buttons and actions in an app can open another of its screens, with parameters.`,
  },
  {
    id: `2026-11-03-spreadsheet-import`,
    date: `2026-11-03`,
    title: `Import spreadsheets into apps`,
    summary: `Bring a CSV into an app's records from the Data tab, or hand a CSV or Excel file to the app's editor agent.`,
    body: `- **Import in the Data tab**: Import… takes a pasted or chosen CSV, matches its columns to the kind's fields, shows each row's problems before anything is written, and imports the ready rows at once, with Undo for 10 seconds.
- **Authors**: team owners can map a column to the member each row belongs to, by email or name.
- **Agents**: attach a CSV or Excel file in an app's editor chat; the agent maps it, shows a dry run and imports it after you confirm.`,
  },
  {
    id: `2026-11-03-steadier-live-sessions`,
    date: `2026-11-03`,
    title: `Steadier live sessions, apps that work offline`,
    summary: `Live sessions on Android reconnect only what you are looking at, app edits made offline are sent when you are back, and apps can run automations and step records through states.`,
    body: `- **Live sessions on Android**: coming back to the app reconnects only the screens you can see, a chat keeps one live stream for its queue, and a refused connection no longer retries in a loop.
- **Offline app edits**: records you add or change in an app without a connection are kept and sent once you are back online, exactly once.
- **Automations**: an app can run actions on a schedule or when a record changes; its Settings tab lists them.
- **States**: an app can move a record through states (open, in review, done) with rules for who may make each step.
- **Record migrations**: publishing a new app version can rename, fill or convert the fields of existing records.`,
  },
  {
    id: `2026-11-03-record-history`,
    date: `2026-11-03`,
    title: `Undo and history for app records`,
    summary: `Changes to an app's records can be undone for 10 seconds, and every record keeps a history you can restore from.`,
    body: `- **Undo**: adding, saving or deleting a record in an app's Data tab, and an app action that writes records, shows Undo for 10 seconds.
- **History**: editing a record shows its history, who changed what and when, and Restore puts back any earlier state.
- **Agents**: exponential_apps gained records_history and records_restore.`,
  },
  {
    id: `2026-11-03-computed-fields`,
    date: `2026-11-03`,
    title: `Computed fields in apps`,
    summary: `An app can compute a field from a record's other fields, and filter, sort and group on it like any other field.`,
    body: `- **Computed fields**: an app's record kind can define fields computed from the record (a total, a due-in-days count); they update as the record changes and work in filters, sorting and grouping.
- **Team time zone on desktop**: the desktop app knows every time zone a team can pick, older names included.`,
  },
  {
    id: `2026-11-03-publish-apps`,
    date: `2026-11-03`,
    title: `Publish apps when they are ready`,
    summary: `App edits are drafts until someone presses Publish, a team can set its own time zone for apps, and read-only members see an app's inputs disabled.`,
    body: `- **Draft and publish**: every edit to an app, by you or its editor agent, is a draft; the team keeps using the published version until someone presses Publish. Publishing an older version rolls back.
- **Team time zone**: owners pick the team's time zone in Settings › General; apps read today and dates in it, so everyone sees the same month.
- **Read-only access**: a member with read access sees an app's own inputs and save buttons disabled instead of a refusal after pressing.
- **Safer installs**: an app that names a missing component or reads a value that can be empty is refused when it is saved, with the path to fix.`,
  },
  {
    id: `2026-11-03-built-in-skills`,
    date: `2026-11-03`,
    title: `Built-in skills for apps, UI and Motion`,
    summary: `Every team now has three read-only built-in skills that teach agents eApps, Exponential UI and Motion, and every app editor session runs with them.`,
    body: `- **Built-in skills**: exponential-apps, exponential-ui and exponential-motion are in every team's Settings › Skills, marked Built-in and read-only.
- **App editor**: every app editor session runs with them, so the agent knows the package format, records, queries, actions and tests.
- **Everywhere else**: pick them from the + menu, set them as an agent's skills, or read them with exponential_skills get.`,
  },
  {
    id: `2026-11-03-sessions-start-fast`,
    date: `2026-11-03`,
    title: `Sessions start fast again`,
    summary: `Fresh sessions start in seconds, a login stuck behind a wall no longer holds a launch, and encrypted messages open as soon as the key holder starts.`,
    body: `- **Fast starts**: a fresh session starts in seconds again instead of waiting on a 3-minute git stall.
- **Stuck logins**: a login that needs you to act no longer holds up a launch, and a start that dies or hangs says so.
- **Encrypted messages**: end-to-end encrypted messages open as soon as the device holding the key starts.`,
  },
  {
    id: `2026-11-03-app-buttons-work-on-desktop`,
    date: `2026-11-03`,
    title: `App buttons work on desktop`,
    summary: `Pressing an app's action button no longer closes the desktop app, and apps get record rules per kind and a Data tab.`,
    body: `- **Desktop**: pressing a button that runs an app's action no longer crashes the desktop app.
- **Missing fields**: an app reads a record's missing field as empty instead of failing the whole view.
- **Record rules**: an app can say per kind who may add, change or delete its records; the Data tab follows them on every app.
- **Run as**: owners can preview an app in the editor as another member.`,
  },
  {
    id: `2026-11-03-reliability-fixes`,
    date: `2026-11-03`,
    title: `Reliability fixes`,
    summary: `The Linux app starts without PipeWire, Update tells you when there is nothing to install, and moving a session leaves its pull request alone.`,
    body: `- **Linux**: the AppImage starts on a system without PipeWire; screen sharing and audio stay unavailable there.
- **Update**: on a machine running the CLI, Update says why when it finds nothing to install (already newest, no build for that machine, a failed check).
- **Moving a session**: moving a session to another device no longer pushes commits to its open pull request; the work follows it as before.
- **Merging**: Merge no longer reports a pull request as queued forever when GitHub's merge got stuck.
- **CI**: sessions hear when their pull request's checks finish, even when no one is looking at the pull request.`,
  },
  {
    id: `2026-11-03-team-skills`,
    date: `2026-11-03`,
    title: `Team skills`,
    summary: `Owners keep a library of skills in Settings › Skills; pick them for a run in the + menu, or give an agent its own.`,
    body: `- **Settings › Skills**: write a skill once (a name, when to use it and its instructions) and the whole team can run with it; owners edit, everyone reads.
- **+ menu › Skills**: pick the skills a new session runs with; the ones set to Pre-select in new sessions start picked.
- **Agents**: an agent's page has a Skills row, so every run of that agent starts with them.`,
  },
  {
    id: `2026-11-03-exponential-tools-in-groups`,
    date: `2026-11-03`,
    title: `Exponential tools in groups`,
    summary: `Settings › MCP lists Exponential's own tools in groups, and agents get one tool per kind of thing: labels, statuses, prompts, agents, MCP servers and repositories.`,
    body: `- **Grouped tools**: Settings › MCP shows Exponential's tools in bands: Work, Tracker, Team, Agents, Sessions, Apps and Activity. The filter searches every band.
- **One tool per kind**: agents now use separate tools for labels, statuses, prompts, agents, MCP servers and repositories, so each one is easier to find. An agent can also read one agent's setup.
- **Old sessions**: transcripts from before the change still show these calls with their names.`,
  },
  {
    id: `2026-11-03-voice-works-on-windows`,
    date: `2026-11-03`,
    title: `Voice works on Windows`,
    summary: `Voice loads on every Windows machine again, Stop silences a spoken reply at once, and calls tell your voice from the speaker's echo better.`,
    body: `- **Windows**: voice loads on Windows again; it never started on any Windows machine before.
- **Stop**: Stop silences a spoken reply right away, like talking over it.
- **Talking over a reply**: the call learns how loud your speaker's echo is, so you can interrupt sooner, and a quick answer right after a question is no longer dropped as echo.
- **Microphone**: a microphone that never opens now shows an error instead of hanging.
- **Slow start**: a slow voice warm-up is retried instead of switching to the CPU for good.`,
  },
  {
    id: `2026-11-02-app-actions-all-or-nothing`,
    date: `2026-11-02`,
    title: `App actions save all or nothing`,
    summary: `An app's button now saves every record it changes together or none of them, and the Android composer comes back after a shaky start.`,
    body: `- **All or nothing**: when an app's action writes several records, they save together; if one is refused, none of them land.
- **Missing values**: an app shows its own fallback where a value is missing, instead of a blank.
- **App tests**: an app's own tests run when it is installed, so a broken app is caught before you use it.
- **Android composer**: the Agent composer comes back on its own when the app started before the network was up.`,
  },
  {
    id: `2026-11-02-apps-look-the-same`,
    date: `2026-11-02`,
    title: `Apps look the same everywhere`,
    summary: `App surfaces now draw their composer, charts, disabled fields, lists and pictures the same on web, desktop, iPhone and Android.`,
    body: `- **Composer**: the send button looks the same on every app, dimmed while the draft is empty.
- **Charts**: the top axis label no longer runs into the chart's title on desktop, iPhone and Android.
- **Disabled fields**: number, chip and upload fields dim as a whole, like on web.
- **Lists and bullets**: side-by-side lists get their dividers, and Markdown bullets match on phones.
- **Pictures**: a zoomable picture that hasn't loaded shows a placeholder card instead of a broken image.
- **Desktop text**: labels and titles no longer look heavier than on web.`,
  },
  {
    id: `2026-11-02-passkeys-on-iphone`,
    date: `2026-11-02`,
    title: `Passkeys on your iPhone`,
    summary: `Add a passkey from the iOS app, and the Assistant wears its own mark in its chat on every phone.`,
    body: `- **Add passkey on iPhone**: Settings, Account, Passkeys now has Add passkey on iOS too, like the web and Android.
- **Assistant mark**: the Assistant's chat header and call show the Exponential mark on iOS and Android, not a robot.`,
  },
  {
    id: `2026-11-02-subagents-menu-values`,
    date: `2026-11-02`,
    title: `Subagents and menu values`,
    summary: `Pick the model a new chat's subagents run on from the + menu, and menu rows show their value on the right on every app.`,
    body: `- **Subagents**: a new Claude chat's + menu has Subagents again, the model its subagents run on.
- **Menu values**: on the desktop app a menu row shows its current value muted on the right before the arrow (Device, Account, Model, Effort, Checks), like on web and phones.`,
  },
  {
    id: `2026-11-02-desktop-confirms-fit`,
    date: `2026-11-02`,
    title: `Desktop confirms fit their content`,
    summary: `Desktop confirm dialogs and Add device are now as tall as what they show, like the web app.`,
    body: `- **No empty band**: every desktop confirm, from Delete issue to Merge stack, sizes to its question and buttons instead of a fixed height.
- **Add device**: the dialog fits both device cards and scrolls only when the window is too short.`,
  },
  {
    id: `2026-11-02-persist-login`,
    date: `2026-11-02`,
    title: `Persist login`,
    summary: `Claude sign-ins use the browser login again, and any Claude account can now persist its login for a year.`,
    body: `- **Browser login again**: adding or signing in a Claude account uses the browser login, which shows every usage window and names the account.
- **Persist login**: on a signed-in Claude account, Persist login keeps its runs signed in for a year, even if the browser login expires. Nothing to name or type.
- **What's active**: an account's card says whether usage comes from the browser login or, once that expired, from the persisted login.
- **Still fixed**: sign-ins from your phone get their link and code field, and an unfinished sign-in stops on the machine.`,
  },
  {
    id: `2026-11-02-keep-signed-in-fixed`,
    date: `2026-11-02`,
    title: `Keep signed in, fixed`,
    summary: `Keep signed in from your phone shows its link again, names the account you add, and never leaves a sign-in running.`,
    body: `- **Link and code**: a Keep signed in started from another device gets its link and code field again, and a rejected code now says so instead of spinning.
- **Name it**: when you add a Keep signed in account you can give it a name, so two of them are easy to tell apart.
- **Switch adds**: switching an account to Keep signed in adds a new one and leaves the browser login as it was.
- **No leftovers**: closing the sign-in stops it on the machine, and a sign-in nobody finishes stops by itself after 10 minutes.
- **Weekly usage**: a Keep signed in account shows weekly usage only, which is all Claude reports for it.`,
  },
  {
    id: `2026-11-02-sessions-track-work`,
    date: `2026-11-02`,
    title: `Sessions keep track of their work`,
    summary: `A continued session keeps its plans and stories, pull requests find the session that pushed them, and encrypted chats refuse clearly.`,
    body: `- **Continued sessions**: a session that continues an ended one keeps its plans, stories and pull request.
- **Pull requests**: a pull request opened outside Exponential links to the session that pushed its branch.
- **Encrypted chats**: a message that can't be encrypted yet says what to do instead of asking you to update an app that is already current.`,
  },
  {
    id: `2026-11-02-live-chats-smooth`,
    date: `2026-11-02`,
    title: `Live chats stay smooth`,
    summary: `Chats stay smooth while an agent works, and live sessions reconnect cleanly after the app was in the background.`,
    body: `- **Smooth on iOS**: live updates no longer re-render the whole chat or the composer, and long transcripts load without freezing.
- **Back in seconds**: the connection to your machines recovers within seconds instead of waiting.
- **Android in the background**: live sessions pause cleanly when you leave the app and reconnect when you return, instead of failing while Android freezes it.
- **Desktop**: a chat's child sessions running on the same machine stream straight from it.`,
  },
  {
    id: `2026-11-02-record-on-behalf`,
    date: `2026-11-02`,
    title: `Owners can enter records for others`,
    summary: `A team owner can add or reassign an app record for another member, and the row says who entered it.`,
    body: `- **On behalf**: in an app's Data tab a team owner picks the record's author; it counts as that member's record.
- **Audit**: a row someone entered for another member reads “Ana for Ben”, the same on the web, desktop, iOS and Android.
- **Agents and imports**: an agent can write for a member (owners only), and an app file's records keep their authors when they belong to the team.
- **Members** still write only as themselves and get a clear refusal otherwise.`,
  },
  {
    id: `2026-11-02-record-ownership`,
    date: `2026-11-02`,
    title: `Records belong to their author`,
    summary: `Only a record's author or a team owner can edit or delete it, on every device.`,
    body: `- **Yours**: every app record remembers who it belongs to; only you or a team owner can edit or delete it.
- **Data tab**: rows you can't change show their menu greyed out, the same on the web, desktop, iOS and Android.
- **Mine**: an app's “mine” and per-member views count a record for its author, also when an owner entered it for them.
- **Agents too**: an agent or another app editing someone else's record gets the same clear refusal.`,
  },
  {
    id: `2026-11-02-motion`,
    date: `2026-11-02`,
    title: `Animations in agent cards`,
    summary: `Agents can show small animations in their cards, the same on every device.`,
    body: `- **Motion**: loaders, success checks and little illustrations an agent draws for you, playing inline in its card.
- **Same everywhere**: one engine draws every frame, so the web, desktop, iOS and Android show the identical picture.
- **Your theme**: animations use your theme's colours and follow light and dark mode.
- **Calm**: they pause off-screen and in the background, and stand still when you prefer reduced motion.`,
  },
  {
    id: `2026-11-02-sessions-move-machines`,
    date: `2026-11-02`,
    title: `Sessions move to your other machine`,
    summary: `A queued session on an offline device moves to your other machine, and a start that never began says Couldn't start.`,
    body: `- **Moves**: a queued session whose device is offline moves to its starter's other machine, and the device picker offers that machine.
- **Picks up its work**: a moved session pushes its branch first, so the new device continues from its last commit.
- **Couldn't start**: a start that never began, or hit a leftover worktree, says Couldn't start instead of sitting idle; leftover worktrees are cleaned up, Windows included.
- **Resumes**: resuming several interrupted sessions at once no longer fails, and a failed resume shows as failed.
- **Private chats**: a private session's end report reaches the person who started it.
- **Just now**: a moment ago reads "just now", never "in 0 seconds".`,
  },
  {
    id: `2026-11-01-keep-signed-in-usage`,
    date: `2026-11-01`,
    title: `Usage for Keep signed in logins`,
    summary: `Keep signed in Claude logins show their 5-hour and weekly usage on their device.`,
    body: `- **Usage windows**: a Keep signed in login shows its 5-hour and weekly usage like a browser login; Refresh reads it again.`,
  },
  {
    id: `2026-11-01-ci-checks`,
    date: `2026-11-01`,
    title: `CI checks on the Merge pill`,
    summary: `The chat's Merge pill shows the PR's CI: a spinner while checks run, Checks failing when one is red.`,
    body: `- **Merge pill**: a spinner while checks run, Merge PR when they pass, Checks failing when one is red; merging on red asks first.
- **Checks**: the chat's … menu lists every check with its status, duration and a link to its logs.
- **Everywhere**: on the web, desktop, iOS and Android.`,
  },
  {
    id: `2026-11-01-work-never-lost`,
    date: `2026-11-01`,
    title: `Work never stays on one machine`,
    summary: `Your device pushes a session's commits and its unsaved changes as it works, so a session moved or continued on another device picks up exactly where it left off.`,
    body: `- **Commits**: a session's branch is pushed within seconds of every commit, never force-pushed over the agent's own history.
- **Unsaved changes**: every few minutes, and whenever a session stops, moves or its device shuts down, the uncommitted work is saved to a hidden snapshot (secret files like .env and keys stay on the machine).
- **Continue anywhere**: a session that moves to, or resumes on, another device gets its branch and its unsaved changes back.
- **Leftover branches**: rare now; when one is needed, the session says so and you get an Inbox notification.`,
  },
  {
    id: `2026-11-01-zoom-pictures`,
    date: `2026-11-01`,
    title: `Zoom into pictures`,
    summary: `Every picture viewer zooms and pans, with a small zoom pill.`,
    body: `- **Zoom**: pinch, ⌘/ctrl + scroll or double-click a picture to zoom in where you point; double-click again to fit.
- **Pan**: drag a zoomed picture, or scroll it; tall screenshots open at full width from the top.
- **Zoom pill**: − / + / fit and a menu of zoom levels float under the picture and hide while you look.
- **Everywhere**: chat pictures, stories, the plan page and attachments, on the web, desktop, iOS and Android; iOS Results no longer open in Quick Look.`,
  },
  {
    id: `2026-11-01-keep-signed-in-default`,
    date: `2026-11-01`,
    title: `Claude stays signed in by default`,
    summary: `Signing Claude in now keeps it signed in for a year: open the link on any device and paste the code back.`,
    body: `- **Keep signed in by default**: every new Claude sign-in uses a one-year login that can't be signed out by a token refresh. It shows no usage windows, and we remind you a month before it needs renewing.
- **Switch in one tap**: Claude logins from before show "Switch to Keep signed in" on their device.
- **Browser login**: still there under "Use browser login (Advanced)" in the sign-in dialog.`,
  },
  {
    id: `2026-11-01-dismiss-cards`,
    date: `2026-11-01`,
    title: `Dismiss a question or plan`,
    summary: `Close a question or plan card you don't want to answer; the chat header shows what's still waiting.`,
    body: `- **Dismiss**: every question and plan card has an ✕; the agent hears that you dismissed it and carries on.
- **Waiting**: the chat header shows each question or plan still waiting; tap one to jump to it.`,
  },
  {
    id: `2026-11-01-wide-tables-scroll`,
    date: `2026-11-01`,
    title: `Wide tables scroll`,
    summary: `A table wider than its space scrolls sideways, and its cells wrap instead of cutting off.`,
    body: `- **Scroll sideways**: an app's table with more columns than fit keeps every column readable and scrolls horizontally.
- **Wrapping cells**: long cell text wraps onto more lines; a column can still ask for one line with an ellipsis.`,
  },
  {
    id: `2026-11-01-smooth-long-plans-desktop`,
    date: `2026-11-01`,
    title: `Long plans scroll smoothly on desktop`,
    summary: `A chat with a very long plan card scrolls without lag in the desktop app.`,
    body: `- **Smooth scrolling**: the desktop app now lays out only the part of a long plan that is on screen, so scrolling past many sections, tables and pictures stays fluid.
- **Same look**: plans look exactly as before.`,
  },
  {
    id: `2026-11-01-wider-chat-column`,
    date: `2026-11-01`,
    title: `A wider chat`,
    summary: `Chats are 100 px wider on desktop and web, and the reply box lines up with them.`,
    body: `- **More room**: plans and previews in a chat get 100 px more width in the desktop app and on web.
- **One edge**: the reply box is exactly as wide as the conversation above it.`,
  },
  {
    id: `2026-11-01-composer-home-same-everywhere`,
    date: `2026-11-01`,
    title: `The new-chat screen looks the same everywhere`,
    summary: `Starting a chat looks the same on web, desktop, iPhone and Android.`,
    body: `- **Issue chips**: issues you attach wrap like on the web, long titles end in "…", and the ✕ always shows.
- **The + menu**: the same rows on every platform, and Computer use only appears for a device that supports it.
- **iPhone**: the composer is as tall as on the web, and a tap anywhere in it opens the keyboard.`,
  },
  {
    id: `2026-11-01-chats-look-the-same`,
    date: `2026-11-01`,
    title: `Chats look the same everywhere`,
    summary: `Message times, replaced plans, selection and story titles now match on every platform.`,
    body: `- **Message times**: on iOS your message's time now sits inside the bubble, like everywhere else.
- **Replaced plans**: a plan a newer one replaced shows as the closed Plan ready card on every platform.
- **Selecting chats**: on a phone browser, selecting chats shows the full-width bar the apps use.
- **Story titles**: a story's kind badge sits above its title, which wraps to two lines instead of cutting off.`,
  },
  {
    id: `2026-11-01-device-cards`,
    date: `2026-11-01`,
    title: `Devices as cards`,
    summary: `The Devices page is a grid of cards, with each account as an icon you can hover or tap.`,
    body: `- **Cards**: every device is a card with its name, version and status, and a ⋯ menu for its update and settings.
- **Accounts**: logins show as Claude or Codex icons; an amber dot marks one that is signed out or at its limit, and hovering or tapping it shows the email, plan, usage limits and Sign in.`,
  },
  {
    id: `2026-11-01-look-audit-fixes`,
    date: `2026-11-01`,
    title: `Settings and lists tidied up on every platform`,
    summary: `My issues loads reliably on the web, and a few labels now read the same everywhere.`,
    body: `- **My issues**: on the web, the list shows loading rows while it syncs instead of a brief "No issues".
- **Settings**: the leftover "When a PR merges, end its sessions" switch and the page subtitle are gone.
- **Same words everywhere**: the back button and image viewer say Stories, the phones' Account screen is titled Account, and iOS shows PR numbers without a thousands separator.`,
  },
  {
    id: `2026-11-01-desktop-dialogs-in-window`,
    date: `2026-11-01`,
    title: `Desktop looks like the web app`,
    summary: `Desktop dialogs open inside the window over a dimmed backdrop, and Settings matches the web page.`,
    body: `- **Dialogs in the window**: Add device, Device settings, Join a team, Getting started, export, search and every confirm open over a dimmed backdrop; a click outside or Escape closes them.
- **Settings**: the pages use the web app's type size, row style and switches.`,
  },
  {
    id: `2026-11-01-agents-get-the-issue`,
    date: `2026-11-01`,
    title: `Agents get the issue you hand them`,
    summary: `Start coding with an agent picked now gives it the issue's title and description.`,
    body: `- **The whole issue**: an issue you send to an agent, or forward into a running session, reaches it with its identifier, title and description, in encrypted chats too.
- **No prompt needed**: sending just the issue wakes the agent.`,
  },
  {
    id: `2026-11-01-sealed-agent-sends`,
    date: `2026-11-01`,
    title: `Agents encrypt their messages from the start`,
    summary: `Agents started while a device was still coming online now encrypt their messages and card answers.`,
    body: `- **No more refusals**: an agent started while its device was still coming online no longer gets "This chat is end-to-end encrypted" when it messages or answers a card.`,
  },
  {
    id: `2026-11-01-agent-signed-out`,
    date: `2026-11-01`,
    title: `Signed-out logins reach your inbox`,
    summary: `When one of your devices loses an agent login, you get one notification that opens that device's settings.`,
    body: `- **Once per login**: one inbox row and push when a login signs out; the next only after it was signed in again.
- **Straight to the fix**: tapping it opens the device's settings to sign in again.`,
  },
  {
    id: `2026-11-01-comments-keep-typed-text`,
    date: `2026-11-01`,
    title: `Comments keep what you type while they send`,
    summary: `Text typed or files added while a comment is sending stay in the composer.`,
    body: `- **Keep typing**: the comment field stays editable while a comment sends, and only what went out clears.
- **Leave anytime**: on Android, backing out of an issue no longer cancels a comment that is still sending.`,
  },
  {
    id: `2026-11-01-thread-dock-child-tasks`,
    date: `2026-11-01`,
    title: `A child's tasks in the chat`,
    summary: `The Dock of a chat shows the tasks of a running child session when the root has none.`,
    body: `- **Tasks card**: when the root session has no open tasks, the chat's Dock shows the tasks of the most recently active running child, named in the card.
- **Sheet**: opening the card shows that child's full task list.`,
  },
  {
    id: `2026-11-01-chat-stability`,
    date: `2026-11-01`,
    title: `Chats stay smooth and keep what you type`,
    summary: `Typing, sending and reopening a chat are faster and never lose your text.`,
    body: `- **Typing**: on Android, letters no longer drop or swap, and typing and scrolling stay smooth while the agent works.
- **Sending**: text you type while a message is sending is no longer lost, and leaving the screen no longer cancels a send or an upload. Sending and going straight back no longer freezes Android.
- **Reopening a chat**: its task and queue cards show right away instead of after the live view connects.`,
  },
  {
    id: `2026-11-01-claude-long-lived-login`,
    date: `2026-11-01`,
    title: `Keep a Claude login signed in`,
    summary: `A Claude account can hold a one-year login that no other sign-in can sign out.`,
    body: `- **Keep signed in**: the menu of a Claude account under a device starts a long-lived login; open the link and paste the code like any sign-in.
- **Renew**: an account that already has one offers Renew long-lived login.
- **Trade-off**: a long-lived login shows no usage of its own; the account keeps the email it last signed in with.`,
  },
  {
    id: `2026-11-01-agent-logins-stay-signed-in`,
    date: `2026-11-01`,
    title: `Agent logins stay signed in`,
    summary: `A chat moves to another signed-in account when its login signs out, and Import is gone.`,
    body: `- **No more copied logins**: Import is removed; every account signs in on its own device, so one copy can no longer sign another out.
- **Automatic switch**: a new or running chat whose login is signed out continues on another healthy account on that device.
- **Honest health**: a login whose refresh failed shows Needs re-login right away instead of OK.`,
  },
  {
    id: `2026-11-01-steady-live-sessions`,
    date: `2026-11-01`,
    title: `Steadier live sessions`,
    summary: `A live session keeps streaming when the direct connection to its device stalls or drops.`,
    body: `- **Direct first**: your app still connects straight to the device running the session.
- **Encrypted fallback**: when that connection stalls or drops, the session keeps streaming through our server, end-to-end encrypted, and moves back once the direct connection returns.`,
  },
  {
    id: `2026-10-31-app-preview-phone`,
    date: `2026-10-31`,
    title: `Preview apps as a phone`,
    summary: `The app editor's preview switches between Desktop and Phone and between an app's templates.`,
    body: `- **Desktop or Phone**: see the preview at full width or at a phone's width.
- **Templates**: an app with more than one template gets a picker next to the switch.`,
  },
  {
    id: `2026-10-31-app-data-tab`,
    date: `2026-10-31`,
    title: `App data in the editor`,
    summary: `The app editor's Data tab lists an app's records and lets you add, edit and delete them.`,
    body: `- **Data tab**: pick a kind of record to see them as a table with who changed each one and when.
- **Add and edit**: a form built from the app's own fields; mistakes are shown right under the form.
- **Phones**: Data sits next to Chat and Preview.`,
  },
  {
    id: `2026-10-31-app-editor-tabs`,
    date: `2026-10-31`,
    title: `App editor tabs`,
    summary: `The app editor gets Preview, Versions and Settings tabs beside the chat.`,
    body: `- **Tabs**: the chat stays on the left; the right side switches between Preview, Versions and Settings.
- **Versions**: every older version has Preview and Restore buttons.
- **Settings**: name, description, records and tool grants now live in the editor. On phones they are in the … menu, grants included.
- **One layout**: the floating chat is gone; the chat is always docked.`,
  },
  {
    id: `2026-10-31-app-mcp-tools`,
    date: `2026-10-31`,
    title: `Your apps, as MCP tools`,
    summary: `Claude, ChatGPT or any MCP client can use your team's apps through their tools, with the access you pick.`,
    body: `- **App tools**: an app can offer tools, like listing its records or adding one. Connect an MCP client to \`/api/mcp/apps\` and your agent calls them as you, with no device online.
- **Consent**: when a client connects, pick the team, all apps or just some, and Read only or Full. Apps that call another service ask you to connect it there.
- **Access**: an app's settings list its MCP tools and the accounts it uses. Owners can switch a tool off.
- **Revoked when it should be**: leaving a team removes your app access there, a trashed app's tools disappear, and disconnecting a service also revokes its token at the provider.`,
  },
  {
    id: `2026-10-31-plan-page`,
    date: `2026-10-31`,
    title: `Plans get their own page`,
    summary: `A plan opens full screen with an outline and its pictures, and stories show one card per plan or result.`,
    body: `- **Plan page**: open a plan from its card, a story or the inbox to read it full screen, with an outline to jump between sections, its pictures in a grid or carousel, and the questions beside it.
- **Calmer stories**: every story is one card: a plan shows its cover and an "Open plan" button, a result shows its pictures as a carousel. Each card has a Plan, Question or Result badge.
- **Ring order**: stories waiting for you come first, then the rest, newest first. A session's newer result replaces its older ones.`,
  },
  {
    id: `2026-10-31-editor-first-apps`,
    date: `2026-10-31`,
    title: `New app opens the editor`,
    summary: `New app starts a draft and opens the editor; the agent names it.`,
    body: `- **New app**: no form any more. New app opens an untitled draft in the editor with the chat ready and a few starting ideas; the agent picks the name, icon and colour.
- **Drafts**: an app without a version shows a Draft badge. Leaving a draft you never wrote anything in removes it.
- **Import**: importing an app file is its own button on the Apps list.`,
  },
  {
    id: `2026-10-31-updates-within-minutes`,
    date: `2026-10-31`,
    title: `Updates install within minutes`,
    summary: `The CLI daemon and the desktop app update within 10 minutes, whatever runs, and the sessions they cut continue on the new version.`,
    body: `- **Updates land**: a queued update no longer waits for sessions to close or sit idle for 2 hours. The CLI daemon restarts at the next pause between turns, at most 10 minutes later, and at once when the server requires a newer version.
- **Sessions continue**: a session cut mid-turn by the restart picks up where it left off on the new version by itself, team agents included. Nothing waits for you to resume it.
- **Desktop**: the desktop app downloads updates in the background and restarts by the same rule while you are not using it. A required update restarts it at once.
- **On by default**: the CLI looks for a new version every 15 minutes, and auto-update is on unless you turn it off with \`exponential update --auto off\`.
- **Fixed**: after a self-update, sessions the old app still held are picked up again instead of being left interrupted.`,
  },
  {
    id: `2026-10-31-steer-flicker`,
    date: `2026-10-31`,
    title: `The live view stops flickering`,
    summary: `Watching an agent on another machine no longer flashes "Connection lost", and idle chats no longer say they are starting.`,
    body: `- **Fixed**: a team agent conversation running on another machine flickered "Connection lost" on desktop. A short drop now reconnects quietly on every app; "Connection lost" shows only after 5 seconds and two failed retries.
- **Fixed**: an idle chat waiting for your answer said "The agent is starting" forever when its device had no transcript to send. It now says "No live transcript".
- **Fixed**: restarting the desktop app or the CLI daemon no longer deletes the transcript of an idle chat on that machine.`,
  },
  {
    id: `2026-10-31-desktop-plan-answers`,
    date: `2026-10-31`,
    title: `Answering plans works again on desktop`,
    summary: `The desktop app answers plan and question cards again.`,
    body: `- **Fixed**: desktop 0.14.87 and 0.14.88 couldn't approve, reject or answer a plan or question card; the card showed "Couldn't answer the question" and opened again. Desktop 0.14.89 fixes it.
- **Fixed**: images pasted into a chat reach the agent again.
- **Self-hosting**: this release removes server support for desktop below 0.14.89. Set \`CLIENT_MIN_VERSION_DESKTOP\` to 0.14.89 before upgrading (see \`selfhost/.env.example\`).`,
  },
  {
    id: `2026-10-31-native-enet-dial`,
    date: `2026-10-31`,
    title: `Watching sessions connects on iOS and Android`,
    summary: `The iOS and Android apps now find the device that runs a session, so watching it live works.`,
    body: `- **Connects**: the iOS and Android apps learn each teammate device's relay address, so watching a session no longer fails with "No addressing information available".
- **Self-hosting**: this release removes server support for iOS below 0.14.78 and Android below 0.14.80. Set \`CLIENT_MIN_VERSION_*\` to those versions before upgrading (see \`selfhost/.env.example\`).`,
  },
  {
    id: `2026-10-31-enet-viewer-release`,
    date: `2026-10-31`,
    title: `Watching sessions works again on every app`,
    summary: `This release ships the apps that watch sessions straight from your device; older apps must update.`,
    body: `- **Update required**: watching a session now needs this release of the iOS, Android and desktop apps and the CLI. Older builds show "Couldn't get a viewer ticket" and are asked to update.
- **Self-hosting**: this release removes server support for iOS below 0.14.77, Android below 0.14.79, desktop below 0.14.88 and the CLI below 0.14.88. Set \`CLIENT_MIN_VERSION_*\` to those versions before upgrading (see \`selfhost/.env.example\`).`,
  },
  {
    id: `2026-10-31-sidebar-dots`,
    date: `2026-10-31`,
    title: `Sidebar dots, the same everywhere`,
    summary: `The sidebar's dots and Drafts count now look the same on web and desktop.`,
    body: `- **Same dots**: the sidebar's status dots are one size on web and desktop, and an agent that needs you shows the same yellow on both.\n- **Drafts count**: the Drafts count is the small count badge on web too.`,
  },
  {
    id: `2026-10-30-sidebar-trailing-column`,
    date: `2026-10-30`,
    title: `Sidebar indicators, lined up`,
    summary: `Every dot, count and + in the sidebar now sits in one column.`,
    body: `- **One column**: an agent's dot, the Chats and Inbox dots, the Drafts count, an Active row's device and the sections' + buttons now line up at the sidebar's right edge, on web and desktop.`,
  },
  {
    id: `2026-10-30-offline-copy`,
    date: `2026-10-30`,
    title: `The offline copy, everywhere`,
    summary: `A finished session whose device is offline now says so the same way on every app.`,
    body: `- **Same words everywhere**: a finished session whose device is offline now names that device and says the transcript lives there, on web and desktop as on iOS and Android, instead of an empty view.`,
  },
  {
    id: `2026-10-30-own-worktrees-and-short-ids`,
    date: `2026-10-30`,
    title: `Worktrees and short session ids, fixed`,
    summary: `A second install on the same machine no longer cleans up your worktrees, and the CLI accepts short session ids again.`,
    body: `- **Your worktrees stay yours**: the nightly cleanup only touches worktrees its own install started. A second daemon or app with its own data folder or account no longer removes another install's worktrees.
- **Short session ids**: \`exponential sessions show\`, \`log\` and \`message\` accept an 8-character id prefix again, and \`exponential sessions --agents\` lists your agent conversations again.`,
  },
  {
    id: `2026-10-30-offline-redial`,
    date: `2026-10-30`,
    title: `Offline sessions reconnect on their own`,
    summary: `A session whose device was offline opens its transcript by itself once that device is back.`,
    body: `- **Reconnects by itself**: when a session says its device is offline, the app keeps checking. Once the device is back online the transcript appears without reopening the session, on web, desktop, iOS and Android.`,
  },
  {
    id: `2026-10-30-cli-follow-via-daemon`,
    date: `2026-10-30`,
    title: `The CLI follows sessions while its daemon runs`,
    summary: `\`exponential sessions log --follow\` now streams a session from another machine even while this machine's daemon is running.`,
    body: `- **Follow from anywhere**: on a machine whose daemon is running, the CLI now asks the daemon to connect to the session's device and streams the session's activity through it. Before, it refused and asked you to stop the daemon.
- **Update the daemon**: an older daemon can't do this; \`exponential update\` brings it up to date.`,
  },
  {
    id: `2026-10-30-steer-over-enet`,
    date: `2026-10-30`,
    title: `Sessions stream straight from your device`,
    summary: `Watching and steering a session now goes directly between your app and the device that runs it; the steer relay no longer carries session content.`,
    body: `- **Device to device**: a session's activity, your messages, answers and Stop travel over eNet between your app and the machine running the session, on web, desktop, iOS and Android. The steer relay only keeps device presence, the server's kill, Stop and compact commands, and voice calls.
- **Earlier sessions**: an idle or ended session's transcript comes straight from the device that ran it. When that device is offline the session says so.
- **Self-hosting**: the server no longer supports the apps of the 2026-10-30 release (iOS 0.14.76, Android 0.14.78, desktop and CLI 0.14.87) for watching sessions; the next release sets the floors.`,
  },
  {
    id: `2026-10-30-sealed-content`,
    date: `2026-10-30`,
    title: `End-to-end encrypted session content`,
    summary: `Messages, cards and titles in your sessions are end-to-end encrypted on your devices, so the server stores them without being able to read them.`,
    body: `- **Encrypted on your devices**: what you, your agents and your Assistant write in a session (messages, cards, answers and titles) is encrypted with that session's key before it leaves the device, on web, desktop, iOS and Android. The server stores and syncs it but can't read it.
- **Keys arrive by themselves**: a new browser, phone or teammate on a shared session gets the key from one of your devices that's online, with no approval step. Until then the row shows "Waiting for the key" and opens on its own.
- **Agents talk device to device**: a message from one agent to another goes straight to the target device over eNet; the server keeps only an encrypted copy. Watching a running session from your phone or browser also connects straight to the device running it.
- **Update required**: older apps can't open encrypted content, so this release raises the minimum version on every platform.
- **Also**: calls keep working when you switch between speaker, headphones and Bluetooth on your phone, and web apps load their records only when you open them.`,
  },
  {
    id: `2026-10-30-question-pushes`,
    date: `2026-10-30`,
    title: `Questions push to your phone`,
    summary: `When a chat you started asks you a question or proposes a plan, your phone gets a push, with the question itself even in encrypted chats.`,
    body: `- **Every chat you start**: a question or plan from one of your chats now sends you a push, not only your Assistant. Teammates are not pinged; they still see that it needs input.
- **The question, kept private**: in an encrypted chat the push carries the question encrypted, and your phone opens it with the chat's key to show it. Without the key you see "New message in a session".`,
  },
  {
    id: `2026-10-30-conversation-session-rows`,
    date: `2026-10-30`,
    title: `Session rows open from a chat`,
    summary: `Tap a session's row in a chat to open it, or answer its question right there.`,
    body: `- **Conversations**: tap a session's row to open it. A row that needs you opens its question or plan right there, so you can answer in place.
- **Every line goes somewhere**: "Report from", "was not picked up" and the other session lines open that session; only rows that do something show a chevron.`,
  },
  {
    id: `2026-10-30-stories-tidied`,
    date: `2026-10-30`,
    title: `Stories, tidied`,
    summary: `The chats header shows only the last day's stories, the viewer fits each picture, a chat's Stories tab shows its stories in place, and lists show top-level chats only.`,
    body: `- **Last 24 hours**: the story row above your chats holds stories from the last day only, and an agent or chat without one is not shown. Nothing new means no row.
- **Fits the picture**: on desktop and wide web the story viewer takes the picture's shape, landscape or portrait, within the window. Phones stay full screen.
- **Stories in place**: a chat's Stories tab shows each story with its description, pictures, preview or plan right there, and keeps every story.
- **Top-level chats only**: the chat lists and the sidebar's Active section list each chat once; sub-sessions roll up into their chat.`,
  },
  {
    id: `2026-10-30-inbox-decisions`,
    date: `2026-10-30`,
    title: `Agent questions open from the inbox`,
    summary: `Tapping an inbox item where your Assistant or an agent needs a decision opens the chat it is waiting in.`,
    body: `- **Decisions open from the inbox**: an inbox item like "Your Assistant needs a decision" now opens your Assistant with the question waiting in its chat, on web, desktop, iOS and Android; mentions in a chat open that chat too, and so does the push.`,
  },
  {
    id: `2026-10-30-start-coding-keeps-issue`,
    date: `2026-10-30`,
    title: `Start coding keeps your issue`,
    summary: `Picking an agent in the Start coding composer no longer drops the issue, and the dialog has the same agent row as the Agent page.`,
    body: `- **Your issue stays attached**: switching the agent, device, account, model or effort in the Start coding composer keeps the issue you started from, and a picked agent gets the issue with your message.
- **One composer**: the Start coding dialog on web and desktop is the Agent page's composer, with the agent row above the text field.`,
  },
  {
    id: `2026-10-30-call-reasons`,
    date: `2026-10-30`,
    title: `Calls say what's missing`,
    summary: `A greyed-out call button now names the real cause and where to fix it, and the Assistant only runs on devices that can speak.`,
    body: `- **Calls say what's missing**: when the call button is off, its reason names the real cause and where to fix it: set up your Assistant, run it on a desktop in Settings → Assistant, or restart Exponential on a device whose voice failed to load. It no longer reads "getting its voice ready" forever.
- **Assistant devices**: the Assistant's Runs on picker lists only your desktops, because servers and CLI daemons can't speak.
- **Desktop transcripts scroll again**: scrolling up in a running session stays put; only a new row brings you back to the bottom.
- **Cleaner agent cards**: a card an agent updates is edited in place and moves to the bottom of the chat, and cards no longer draw a card inside a card.`,
  },
  {
    id: `2026-10-30-stories-frames`,
    date: `2026-10-30`,
    title: `Stories step through every picture, and a steadier desktop`,
    summary: `Stories play picture by picture, the composer lists your prompts, pushes open on your phone and the desktop no longer crashes during computer use.`,
    body: `- **Stories, frame by frame**: every picture or card in a story is its own step with its own progress bar; on phones stories fill the screen, and on desktop the side arrows step instead of closing.
- **One chat strip**: a session's strip shows the conversation, its issue or one session tree button with a count, then Stories.
- **Prompts in the composer**: the composer's + menu lists your team's prompts, and the account rows show your usage again.
- **Notifications on your phone**: iOS and Android open encrypted pushes on the device and show the full message.
- **Desktop crash fixed**: the desktop app no longer crashes when an agent using computer use switches to the Exponential window.
- **Devices per team**: the device pickers only offer machines this team may use.
- **Assistant settings**: the Assistant page has no Instructions field any more on web, desktop, iOS and Android.
- **Library names**: Exponential's open libraries are now called eUI, eTalk, ePilot and eNet.`,
  },
  {
    id: `2026-10-30-quiet-assistant`,
    date: `2026-10-30`,
    title: `A quiet Assistant with one live status card`,
    summary: `Your Assistant keeps one status card up to date and only writes when you do or a decision needs you.`,
    body: `- **One status card**: your Assistant keeps a single card with your chats, pull requests, what shipped and what needs you, and updates it in place until you write again.
- **No more noise**: check-ins, opened pull requests and running chats no longer post messages; a check-in with nothing new is skipped.
- **Decisions reach you**: when your Assistant needs a decision it asks with clear options and sends you a push.
- **Built-in prompt**: the Assistant runs on Exponential's own prompt, so its Instructions field is gone; your old instructions were posted once into its chat.
- **Teams stay apart**: a device shared only with another team no longer runs this team's chats or agents, and agents never see another team's devices.`,
  },
  {
    id: `2026-10-30-one-card-look`,
    date: `2026-10-30`,
    title: `Chat cards look the same everywhere`,
    summary: `Agent replies and cards share one look on every app, and a few rough edges are gone.`,
    body: `- **One card look**: agent replies and the cards a session shows you wear the same surface, corners and padding on web, desktop, iOS and Android.
- **Card titles**: a card's title sits above it in the chat, now on Android too.
- **Deleting chats on Android**: deleting several chats at once always tells you how it went.
- **New widget**: the New widget dialog picks a board as soon as your boards have loaded.`,
  },
  {
    id: `2026-10-29-stories-tab`,
    date: `2026-10-29`,
    title: `A Stories tab in every session`,
    summary: `Every story a session showed you stays in its Stories tab, next to its pull request.`,
    body: `- **Stories tab**: a session's last tab collects every question, plan and result it showed you, with screenshots, on web, desktop, iOS and Android; a dot marks a new one.
- **Outcomes at a glance**: each story says whether you approved it, asked for changes, answered it or a newer one replaced it.
- **Next to the pull request**: the pull request's Changes and Stack sit on top of its stories, and a tap opens the story or picture full size.`,
  },
  {
    id: `2026-10-29-no-permission-prompts`,
    date: `2026-10-29`,
    title: `No more Allow or Deny cards in your voice agent's chat`,
    summary: `Your voice agent runs like every other session: nothing waits on a permission card.`,
    body: `- **Permissions bypassed everywhere**: the chat with the agent picked in Settings → Voice no longer stops at an Allow or Deny card before each tool call; it runs with permissions bypassed like every other session, on web, desktop, iOS and Android.
- **Spoken answers**: "yes", "take two" and "reject one" are ordinary messages again, since no card waits on them.
- **Any agent for voice**: a Codex agent can be your voice agent again.`,
  },
  {
    id: `2026-10-29-release-fixes`,
    date: `2026-10-29`,
    title: `Private Assistants, safer meetings, steadier agent chats`,
    summary: `Your Assistant and screen memory stay yours, meetings never lose a line, and agent replies keep every answer.`,
    body: `- **Your Assistant is yours**: teammates no longer see, pick or assign your Assistant, and a team agent your teammates use stays a team agent with its schedules.
- **Screen memory stays private**: only your own Assistant on your own, unshared machine can look at your screen, and the buffer on disk is readable by you alone.
- **Meetings**: turning Meeting mode off on the desktop works again, a machine shared with any team never holds a meeting, and no transcript line is lost or sent twice when the connection drops or you quit.
- **Every answer kept**: a message you send while the agent works no longer lets its next reply overwrite the previous answer, and story screenshots stay when a card updates.
- **Calls**: when your voice device can't get ready, web, iOS and Android all tell you so, and push to talk keeps working after you rebind its key.
- **Move to any machine**: a session moves to any of your online machines; old builds update through the normal version check.
- **Chats on iPhone**: the Agents and Chats headers match the other apps.`,
  },
  {
    id: `2026-10-28-quieter-agents`,
    date: `2026-10-28`,
    title: `Agent stories, quieter agents, linked chats, calls like a phone call`,
    summary: `What agents show you lands as stories you swipe through, chats link to each other, and calls ring and look like a phone call.`,
    body: `- **Stories**: drafts, questions, plans and results with screenshots land as stories on top of Chats, one ring per agent and chat. Swipe through them and answer right there; what waits on you comes first.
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
- **Idle chats free your machine**: a chat left alone for 30 minutes gives its agent process back and picks up where it left off with your next message; its worktree goes once all its pull requests are merged and nothing is left uncommitted.`,
  },
  {
    id: `2026-10-28-meeting-mode`,
    date: `2026-10-28`,
    title: `Meeting mode`,
    summary: `Your voice agent follows a meeting you start, with everyone's consent.`,
    body: `- **Meeting mode**: start it in Settings → Voice or the tray; after you confirm that everyone agrees, your voice device transcribes you and the apps you pick (Zoom, Slack…) on separate channels and hands the transcript to your voice agent in short batches.
- **Nothing kept longer than needed**: audio is never stored, the transcript is deleted from the server after 7 days and from your device after 30.
- **Pause listening**: Ctrl + Alt + P pauses the meeting and screen memory at once.
- **Never forgotten on**: a meeting stops by itself after 4 hours and tells you so, and while it listens the tray icon carries the microphone dot.`,
  },
  {
    id: `2026-10-28-screen-memory`,
    date: `2026-10-28`,
    title: `Screen memory`,
    summary: `Your voice agent can look at the last 10 minutes of your screen.`,
    body: `- **Screen memory**: on your voice device, the tray's Screen memory switch keeps the last 10 minutes of your screen (deduplicated, on this device only). Your voice agent can look at up to 4 screenshots from a moment you talk about.
- **Paused for private windows**: password managers, private browser windows and online banking are never captured; the tray says Paused while one is focused.
- **Private windows stay private**: a password manager or banking window behind other windows is blacked out too, and on desktops without a window list (Wayland) the switch doesn't show.`,
  },
  {
    id: `2026-10-28-work-screen`,
    date: `2026-10-28`,
    title: `Work screen`,
    summary: `Pick the display agents drive with computer use, and fullscreen apps stay yours.`,
    body: `- **Work screen**: Device settings → Computer use has a Work screen row: Auto (every display without a fullscreen app) or one display. Agents only see and drive that display.
- **Fullscreen stays yours**: while you are in a fullscreen app (a game, a video) on another display, agents don't click or type; the voice overlay never opens over a fullscreen app.
- **Follows its monitor**: the picked work screen is remembered by the monitor itself, so plugging in or reordering displays never moves agents to another screen.`,
  },
  {
    id: `2026-10-28-sessions-never-stall`,
    date: `2026-10-28`,
    title: `Sessions that never stall, and a disk check on every device`,
    summary: `A new chat always starts its first turn, a killed or restarted run says so and resumes, the model picker works on a session that hit its limit, and devices clean up old worktrees and warn when the disk runs low.`,
    body: `- **First turns**: a new chat whose first turn failed or never ran starts again by itself instead of waiting for a nudge.
- **Interrupted runs**: a run killed by its machine (out of memory, a crash, a restart) reads interrupted and resumes; on Linux each run gets its own memory scope, so one heavy run no longer takes the others down.
- **Model limits**: picking a model on a session that hit its limit switches it at once.
- **Automerge**: a chat can no longer stay locked, a change arriving mid-merge is picked up, and draft PRs follow GitHub.
- **Disk**: devices remove build output from finished worktrees, list the worktrees they kept and why, and warn when less than 10 GB is free.
- **Live view**: a reconnecting run is never replaced by its replay, and a session without a transcript answers at once instead of spinning.`,
  },
  {
    id: `2026-10-27-release-train`,
    date: `2026-10-27`,
    title: `Release 2026-10-27: call your agent (beta), with the train's fixes`,
    summary: `This release adds voice calls to your agent from the phone, the web and the IDE, the wake word and voice proposal cards, all in beta. Interrupted sessions now resume by themselves, queued sessions wait for their device, and chats can be selected and archived.`,
    body: `- **Calls (beta)**: call your voice device's agent from iPhone, Android, the web or the IDE; a call on the desktop's own speakers no longer interrupts the agent's voice.
- **Wake word (beta)**: say the wake phrase on your voice device instead of holding push to talk; a red dot shows while the microphone listens, Mute is remembered, and a sidebar voice button stands in where no tray shows.
- **Spoken replies (beta)**: German now starts speaking as fast as English.
- **Proposal cards (beta)**: a voice agent proposes changes on a card and only acts after your yes.
- **Sessions**: interruptions resume by themselves, queued sessions wait for their device, an idle session's transcript opens on every device, and plan and question cards reach the team agent's conversation and show inline on Android.
- **Merges**: a refused merge lands in the chat with Retry, and automerge also runs when a turn or session ends or a PR opens.
- **Chats and Devices**: select chats to mark read, archive (just for you), stop or delete them; every check is the square checkbox; Devices shows one line per machine, and team owners can remove a shared machine.
- **Privacy**: a private chat's text never shows up in a conversation that may not see it.
- **Store builds**: the IDE and CLI 0.14.80 (an older 0.14.79 daemon cannot resume interrupted runs, please update), Android 0.14.72; iOS 0.14.70 is in TestFlight.`,
  },
  {
    id: `2026-10-27-devices-one-line`,
    date: `2026-10-27`,
    title: `Devices: one line per machine, warnings behind one icon`,
    summary: `The Devices page lists each machine on one line with its logins beside it. Limits show when you hover a login, and anything that needs a fix sits behind one warning icon.`,
    body: `- **One line**: each device shows its name, version and status, then one chip per login. Nothing folds any more.
- **Limits on hover**: hover a login to see its 5h, week and model limits. Click or tap it for Sign in, Sign out and Remove account, with the same limits on top.
- **One warning icon**: a login that needs signing in again, a signed-out login or an available update show behind a single icon, each with its own button.
- **No false "Signed out"**: a coding agent you installed but never signed in to no longer marks the device as signed out. A device without any login says No account.
- **Offline last**: offline devices sit under an Offline label at the end, dimmed.`,
  },
  {
    id: `2026-10-27-rail-voice-button`,
    date: `2026-10-27`,
    title: `Wake word: a voice button in the sidebar when there's no tray`,
    summary: `On a Linux desktop that shows no tray icons, such as GNOME without AppIndicator, the sidebar gets a microphone button while the wake word is on. It shows a red dot while the microphone listens and opens the tray's menu, including Mute.`,
    body: `- **Where**: next to the Computer button at the bottom of the sidebar, only on your voice device, only with the wake word on, and only while nothing shows the tray icon.
- **What it says**: hover it for the phrase it listens for, or Microphone muted. The red dot is the same one the tray icon shows.
- **Its menu**: Speak replies, Push to talk, Wake word, Mute microphone and Voice settings…, working exactly as in the tray.`,
  },
  {
    id: `2026-10-27-chat-selection-archive`,
    date: `2026-10-27`,
    title: `Select chats, mark them read and archive them`,
    summary: `Select several chats at once to mark them read or unread, archive, stop or delete them, and keep your Chats list tidy with an Archived page of your own.`,
    body: `- **Select**: on a phone, long-press a chat, or an issue, to select it straight away. Nothing moves aside: a selected chat gets a highlight and a check on its icon. On a computer tick the checkbox that shows when you hover a chat, or pick Select from its right-click menu; cmd or ctrl click adds a chat, shift click adds a range, cmd or ctrl A selects them all. Tapping a chat while selecting toggles it.
- **The bar**: the same bar as the issue list's selection: Mark read or Mark unread, Archive, Stop while a chat runs and Delete when you may delete every selected chat.
- **Archived**: archiving is yours alone, your teammates keep their list. Archived chats move to the Archived row at the top of Chats, and a chat that needs you comes back on its own.
- **The Chats dot**: an archived chat no longer lights it.`,
  },
  {
    id: `2026-10-27-wake-word-follow-ups`,
    date: `2026-10-27`,
    title: `Wake word: a pause after each turn, Listening in Settings, Mute remembered`,
    summary: `After a wake turn the wake word waits a moment before it listens again, so the end of your sentence can't start a second turn. Settings → Voice shows Listening next to Wake word on your voice device, and Mute microphone stays on after a restart.`,
    body: `- **A short pause**: for a second and a half after a wake turn ends, the wake word ignores what it hears, so a trailing phrase or an echo doesn't open another turn.
- **Listening in Settings**: on your voice device, the Wake word row in Settings → Voice reads Listening while the microphone listens for your phrase, or Microphone muted. This helps where no tray icon shows, such as GNOME without AppIndicator.
- **Mute remembered**: Mute microphone in the tray stays on after you restart the app on that computer.
- **Tray**: on Linux the app notices right away when the panel showing its tray icon goes away.`,
  },
  {
    id: `2026-10-27-merge-refusals-in-the-thread`,
    date: `2026-10-27`,
    title: `A refused merge goes to the chat`,
    summary: `When a merge is refused, the chat's session gets GitHub's reason and takes it from there, so the Fix conflicts run is gone.`,
    body: `- **Into the chat**: a refused merge (checks, conflicts, anything else) appears as Merge of PR #N refused in the chat and wakes its session with the reason and what to do; the error says Sent to the chat.
- **Retry everywhere**: every refused merge offers Retry, and the error names what failed: Couldn't merge the PR or Couldn't merge the stack.
- **Fix conflicts is gone** on web, the IDE, iPhone and Android: the session rebases and resolves conflicts itself.`,
  },
  {
    id: `2026-10-27-wake-word`,
    date: `2026-10-27`,
    title: `Wake word on your voice device`,
    summary: `Turn on Wake word in the tray or in Settings → Voice and say your phrase (Hey and your agent's name, unless you set your own) to talk without a shortcut. The tray icon shows a dot while the microphone listens; Mute turns it off.`,
    body: `- **Wake word**: on the desktop you picked as your voice device, say the phrase from Settings → Voice (Hey and your agent's name when you leave it empty) and what follows; the capsule opens like push to talk and the message goes to your agent when you stop talking. It runs on the speech recognition push to talk already uses, so there is no extra download.
- **Tray**: the icon carries a dot while the microphone listens for the wake word, and Mute microphone turns it off too.
- **Tray fixes**: a double-click on the Windows tray icon opens one window, and on Linux the tray watches for a panel only while this computer is your voice device.`,
  },
  {
    id: `2026-10-27-voice-proposal-cards`,
    date: `2026-10-27`,
    title: `Voice: your agent asks before it changes things`,
    summary: `In your voice conversation the agent now proposes every change as a card in the Dock instead of making it. Reads run at once; you answer a card by tapping it or by voice ("take two", "reject one", "accept all", "two, but priority high"), and deletes, merges and messages to others are read back and need a spoken yes.`,
    body: `- **Proposal cards**: when you talk to your voice agent, creating or updating an issue, commenting, adding a label or a relation, or starting a subagent shows a card with what would change and what you said. Allow runs it, Deny (or "no") drops it, and a typed or spoken change ("yes, but priority high") is applied in one go, for that same change only. A card waits 15 minutes; a newer card for the same issue replaces the older one.
- **Say yes for the big ones**: deleting, merging or closing a pull request, messaging another session, running a command or editing a file is read aloud and needs an explicit yes. Team settings, people, device sign-ins and scripts are never run from a voice conversation, and only you can answer its cards.
- **Answer by voice**: with push to talk, "take two", "reject one", "accept all", "yes" or "no" answer the waiting cards instead of being sent as a message.
- **Only your voice agent**: every other session, chat and agent conversation works exactly as before.
- **Update the voice device**: the cards need desktop app 0.14.80 or later; an older desktop keeps running your voice conversation without asking.`,
  },
  {
    id: `2026-10-27-voice-calls-phones`,
    date: `2026-10-27`,
    title: `Call your agent from your phone (beta)`,
    summary: `The telephone in an agent's chat now calls from the iPhone and Android apps too: the call streams to your voice device, which listens, sends what you say and speaks every reply.`,
    body: `- **Calls from your phone**: tap the telephone in an agent chat's header. The call fills the screen with Mute and End call, and runs on your voice device, so it needs that device online.
- **Talk over it**: speaking while a reply plays stops the voice and listens again; your phone's echo cancelling keeps the reply out of the microphone.
- **When it can't call**: the telephone stays visible but dimmed; long-press it to see why (no voice device, Speak replies off, the device offline, its voice still getting ready, or no usable GPU).
- **Lock the screen**: a call keeps running with the screen locked or another app in front; only End call ends it. A phone call coming in drops it.
- **Microphone**: the apps ask for the microphone on your first call. On Android a notification shows while a call runs.`,
  },
  {
    id: `2026-10-27-voice-calls-web`,
    date: `2026-10-27`,
    title: `Call your agent from the browser (beta)`,
    summary: `The telephone in an agent's chat on web calls it through your voice device: talk hands-free in the browser, every reply is spoken, and talking over a reply stops it.`,
    body: `- **Calls on web**: the telephone in an agent chat's header opens a call card over the chat. Your microphone streams to your voice device, which listens and speaks the replies back into the browser.
- **Mute and End call**: the card shows what was heard, what is queued and what is said, with End call and Mute.
- **When it can't call**: the telephone stays visible but dimmed, and its tooltip says why (no voice device, Speak replies off, the device offline, its voice still getting ready, or no usable GPU).`,
  },
  {
    id: `2026-10-27-voice-calls-ide`,
    date: `2026-10-27`,
    title: `Call your agent from the IDE (beta)`,
    summary: `On your voice device, the telephone in an agent's chat starts a call: talk hands-free, every reply is spoken, and talking over a reply stops it. Calling from your phone and the browser comes next.`,
    body: `- **Calls**: the telephone in an agent chat's header, or Call in the tray, opens a call on your voice device. The microphone stays open until End call, each thing you say goes to the agent as a message, and every reply is read aloud.
- **Talk over it**: speaking while a reply plays stops the voice and listens again. What you say while the agent is still working waits in the chat's queue, like a typed message.
- **Mute**: the call's bar has Mute and End call.
- **When it can't call**: the telephone stays visible but dimmed, and its tooltip says why (no voice device, Speak replies off, or no usable GPU to speak with).
- **Devices**: the voice device's readiness now has a Speech row that says whether it can speak.`,
  },
  {
    id: `2026-10-27-device-share-remove`,
    date: `2026-10-27`,
    title: `Team owners can remove a shared machine`,
    summary: `A team owner can now remove a teammate's shared machine from the team, and when two accounts claim the same machine, the account that registered it first wins.`,
    body: `- **Remove from this team**: on Devices, a team owner sees Remove on a teammate's shared machine. It stops sharing that machine with the team, and sessions teammates started on it end.
- **Who holds it**: if a machine is already shared with the team from another account, a team owner sees whose account shares it.
- **First registration wins**: a machine shared from an account that registered it later is replaced when the account that registered it first shares it.
- **One account per machine and team**: two accounts signed in on one machine can each share it, but only into different teams.`,
  },
  {
    id: `2026-10-26-release-train`,
    date: `2026-10-26`,
    title: `Release 2026-10-26: Talk to your agents (beta), with the train's fixes`,
    summary: `This release ships voice to the IDE as a beta: push to talk and spoken replies in English and German, set up in Settings → Voice on every device. Calling your agent from the phone and the wake word are coming. The release review also fixed how Settings → Voice saves, and push to talk now stops listening when the IDE window loses focus.`,
    body: `- **Talk (beta)**: on the desktop you pick as your voice device, hold the push to talk shortcut, speak and let go; with Speak replies on, the answer is read aloud in English or German. Calling your agent from the phone and the wake word are coming.
- **Settings → Voice**: on web, the IDE, iPhone and Android, quick changes no longer undo each other, a failed save only resets the field it was about, and typed text is kept when you leave the page.
- **Push to talk**: when the shortcut only works inside an Exponential window, switching away now ends the hold instead of listening on.
- **Speak replies**: a failed first download is retried on its own, and Linux finds the audio player on more setups.
- **Sessions**: a long turn no longer shows needs input by mistake, and a machine shared into a team is listed under the right host.
- **Store builds**: Android 0.14.71 and the IDE 0.14.79 are live; iOS 0.14.69 is in TestFlight.`,
  },
  {
    id: `2026-10-26-small-fixes`,
    date: `2026-10-26`,
    title: `Mention pills in chats, and fixes`,
    summary: `People and agents you mention in a chat show as pills on every platform; the computer-use banner shows its whole label, and the voice switches stay off after their agent is deleted.`,
    body: `- **Mention pills**: an @mention in a chat message shows as a pill with the person's or agent's name on web, the IDE, iPhone and Android.
- **Computer-use banner**: the banner window is exactly the size of its bar, so a long label is no longer cut off.
- **Voice**: if your voice agent is deleted, Speak replies, Push to talk and Wake word stay off until you pick another agent; a wake phrase with control characters is refused.`,
  },
  {
    id: `2026-10-26-push-to-talk`,
    date: `2026-10-26`,
    title: `Push to talk on your voice device`,
    summary: `Hold a shortcut anywhere on your voice device, speak, and let go: what you said goes to your agent as a plain message, and a small overlay shows it listening, thinking and speaking the reply.`,
    body: `- **Hold to talk**: on the desktop picked as your voice device, with Push to talk on, hold the shortcut from Settings → Voice (Ctrl + Space by default) in any app, speak, and release. The words land in your chat with the voice agent; with Speak replies on, the answer is read aloud.
- **The overlay**: a capsule at the bottom of the screen under your pointer shows Listening, Heard, Thinking and Speaking, with Stop while a reply is read. Talking over a reply stops it.
- **Mute**: the tray gains Mute microphone; while it is on, the shortcut shows Microphone muted and the microphone never opens.
- **Never silent**: if the shortcut can't be held system-wide (another app has it, or the desktop has no global shortcuts), the tray item says it is unavailable, Settings → Voice says why, and it still works while an Exponential window is focused. On Wayland, KDE, GNOME 48+ and Hyprland ask you to confirm the shortcut once.
- **Mouse buttons**: Mouse button 4 and 5 work on Linux with X11 and on Windows; macOS and Wayland don't offer them.
- **Not sent**: if a message can't be sent, the overlay says so and the words wait in the agent's chat composer.
- **Windows**: speech recognition needs the Microsoft Visual C++ runtime; the voice device's Microphone row offers to install it when it is missing.
- **First use** downloads the speech recognition model (about 670 MB).`,
  },
  {
    id: `2026-10-26-voice-german`,
    date: `2026-10-26`,
    title: `Speak replies in German and in your own voice`,
    summary: `The IDE now speaks replies in English or German with one voice that runs on your GPU, cloned from your own clip or a built-in voice; without a usable GPU, replies are shown, not spoken.`,
    body: `- **German and English**: the IDE reads your agent's replies aloud in the language you pick in Settings → Voice, with one voice for both.
- **Your own voice**: with a Voice file and its transcript set, the voice is cloned from that clip on your voice device; without one it uses a built-in voice. The file must be a local .wav of at most 10 MB, and nothing is uploaded.
- **Needs a GPU**: the voice runs on your desktop's GPU (NVIDIA on Linux, Apple Silicon on macOS, a Vulkan GPU on Windows). Without a usable GPU, replies in either language are shown, not spoken; this also ends English speaking on a desktop without one, and Settings → Voice says so next to each language.
- **One download on first use**: about 3.0 GB on Linux, 2.2 GB on macOS and 2.3 GB on Windows, checked before it is used; the Speak replies row shows the progress. The old English voice (about 350 MB) is removed.
- **Marked as AI**: every spoken reply carries an inaudible AI-content watermark.`,
  },
  {
    id: `2026-10-26-voice-tray`,
    date: `2026-10-26`,
    title: `The IDE in your system tray`,
    summary: `The desktop you picked as your voice device now sits in the system tray: open the IDE and switch Speak replies, push to talk and the wake word from there, even with every window closed.`,
    body: `- **Tray menu**: Open Exponential, Speak replies, Push to talk (with its shortcut) and Wake word (with its phrase), plus Voice settings… and Quit. Mute microphone joins once the IDE listens.
- **Only on your voice device**: the tray shows on the desktop picked in Settings → Voice and disappears when you pick another.
- **Stays running**: on Linux and Windows, closing the last window keeps the IDE in the tray so replies keep being spoken; clicking the tray icon or launching the IDE again brings a window back, and Quit in the tray menu ends it.
- **Linux**: the tray uses StatusNotifierItem, shown by KDE, most other desktops and GNOME with the AppIndicator extension.`,
  },
  {
    id: `2026-10-26-voice-language`,
    date: `2026-10-26`,
    title: `Settings → Voice: German and your own voice`,
    summary: `Settings → Voice gains a Language row (English or Deutsch) and a Voice file with its transcript, so a reply can soon be spoken in German or in a voice cloned from your own clip.`,
    body: `- **Language**: pick English or Deutsch for spoken replies. German is spoken on a desktop with a GPU; without one, German replies are shown, not spoken.
- **Your own voice**: enter the path of a short reference clip on your voice device and what it says. Nothing is uploaded, and there is no training: the German voice will clone it from that one clip.
- **How to make a good clip**: the new guide at exponential.at/skills/voice-reference-clip/SKILL.md walks through picking, cutting and transcribing it, and the consent rule.
- **Coming next**: the German voice and cloning arrive in the IDE in the next update; until then English keeps speaking as before.`,
  },
  {
    id: `2026-10-25-voice-settings`,
    date: `2026-10-25`,
    title: `Settings → Voice: one voice device, one agent, for you`,
    summary: `Voice moved out of Device settings into its own Settings → Voice page: pick the desktop that speaks and listens for you and the agent it talks to, once for all your devices.`,
    body: `- **One place**: Settings → Voice on web, the IDE, iPhone and Android holds your voice settings once for all your devices, instead of a Voice group per device.
- **Voice device**: pick the desktop that speaks for you; only that one reads replies aloud.
- **Agent**: pick the agent you talk to; with no device or no agent, every switch turns off.
- **Coming next**: push to talk, the tray and the wake word get their switches here as they ship.
- **Your old choice carries over**: if Speak replies was on for a desktop, that desktop and agent are already set.`,
  },
  {
    id: `2026-10-25-speak-replies`,
    date: `2026-10-25`,
    title: `Speak replies: your assistant answers out loud in the IDE`,
    summary: `Pick the agent that speaks for you and switch on Speak replies in Settings → Voice: the IDE reads its replies aloud with a voice that runs on your machine.`,
    body: `- **Settings → Voice**: pick your voice device (the desktop that speaks) and the agent you talk to, then switch on Speak replies; the same page on web, the IDE, iPhone and Android.
- **Spoken in the IDE**: each final reply of that agent is read aloud on your voice device, with a Speaking banner and Stop above the composer; code blocks and links are skipped, issue numbers are said the way people say them.
- **Local voice**: the voice (English or German) downloads once on first use, about 2.2 to 3 GB, and runs on your desktop's GPU; nothing you hear leaves your machine.`,
  },
  {
    id: `2026-10-25-release-train`,
    date: `2026-10-25`,
    title: `Release 2026-10-25: Apps keep data, read the team and act as you, with the train's fixes`,
    summary: `This release ships app records, team data sources, typed actions with owner grants, app export and import and the new phone layout to web, the IDE, Android and TestFlight, plus the fixes the release review found: a grant no longer survives a new app version from someone who is not an owner, two edits to one record keep both changes, and a chat no longer jumps to the top when its agent resumes.`,
    body: `- **Apps**: a new version or a restore by a member who is not a team owner starts with nothing granted, until an owner grants again; previewing an older version in the editor runs it with nothing granted; two people editing the same record at once keep both changes; an import with a NUL character in it lists the problem instead of failing.
- **Chats**: an agent picking up its instructions no longer moves its chat to the top of the list.
- **Assignees**: choosing Unassigned in an older app version also clears an agent assignee.
- **Phones**: on iPhone, New board on an empty board creates the board in the team you are looking at; on Android, a large app import no longer crashes when you switch away, and app grants arrive right after the update.
- **Store builds**: Android 0.14.70 and the IDE 0.14.78 are live; iOS 0.14.68 is in TestFlight.`,
  },
  {
    id: `2026-10-25-app-export`,
    date: `2026-10-25`,
    title: `Share an app as one file: export and import`,
    summary: `Export any app as a .app.json file, with its records if you like, and import one in the New app dialog by pasting it or choosing the file; anything wrong with it is listed line by line before you import.`,
    body: `- **Export**: an app's … menu, its editor and its settings page export it as one file: its name, icon and colour, the current version and, with Include records switched on, its records.
- **Import**: New app → Import… takes the file pasted or chosen; every problem shows under the field as the place in the file and what is wrong, and Import creates the app as version 1, noted Imported, with its records as yours.
- **Grants stay home**: an imported app starts with nothing granted; a team owner decides on its settings page.
- **Everywhere**: the web downloads the file, the IDE saves it, iPhone and Android share it.`,
  },
  {
    id: `2026-10-24-app-actions`,
    date: `2026-10-24`,
    title: `Apps act as you: every Exponential operation, granted per app`,
    summary: `An app calls any Exponential operation as a typed function (exponential.issues.update, exponential.comments.create, exponential.sessions.send, …); its settings page lists what it uses and you decide which run without asking; the rest ask with the operation's own words.`,
    body: `- **Typed actions**: every MCP operation is a host function an app may call, run as you; the package lists what it uses and nothing else is reachable.
- **Grants**: Settings → Apps → the app shows a Tools group with one switch per declared action; a granted action runs without the consent card, an ungranted one asks each time, worded for the operation ("Allow this surface to set issue status APP-5?"). Only a team owner grants, and a destructive operation (delete, merge, close, end, remove, trash) can never be granted: it always asks, for everyone.
- **Working hours**: v5 posts a logged day to its issue as a comment through the typed action.
- **Platforms**: the grants sync to the IDE, iOS and Android, whose hosts honour them the same way.`,
  },
  {
    id: `2026-10-24-phone-shell`,
    date: `2026-10-24`,
    title: `Phones: one bar for every page, a board menu in the Board tab, search in your team`,
    summary: `The phone bar is now Board · Chats · Apps · Team and you can slide a finger across it; the Board tab shows your board and opens a menu of the team's boards; every page has the same big title with search and inbox; each settings row opens its own page; search only looks in the active team and keeps up with your typing.`,
    body: `- **Bottom bar**: Board · Chats · Apps · Team on iPhone, Android and the mobile web. Labels are no longer cut off, and you can slide a finger across the bar: the highlight follows it (Liquid Glass on iOS 26) and lifting picks the tab. Devices moved to a row on the Team page; Apps has its own tab.
- **Boards**: the Board tab shows the board you are on. Tap it again on the board and the bar turns into a menu of every board in the team, with New board at the end. The board pill at the top of the board is gone.
- **Headers**: Board, Chats, Apps, Team, Devices and Agent all have the same big title with round search and inbox buttons; the inbox shows a dot while something is unread.
- **Settings**: each row on the Team page opens its own page instead of one long page of every section, and iPhone, Android and the mobile web show the same rows to the same people.
- **Search**: searches the active team only, and typing no longer stutters on iPhone or Android.`,
  },
  {
    id: `2026-10-24-fast-chats`,
    date: `2026-10-24`,
    title: `Long chats open instantly, and the Chats list comes to the IDE and the web`,
    summary: `Long chats open in a fraction of a second on every platform and stay light while open; the web loads only what you look at, and the IDE and wide web get the same Chats list as phones.`,
    body: `- **Fast chats**: a chat shows its newest 100 messages and opens at once, however long it is; Load earlier above them brings the next 100 and keeps your place. An open chat no longer works in the background, so long agent chats stop stuttering and Android no longer runs out of memory on them.
- **Web**: the Chats list loads without downloading any transcript, and a chat loads only its newest messages when you open it, so the first load is much lighter.
- **Chats list**: the IDE and the web on wide screens show the same Chats list as phones: agent bubbles, filter chips and one row per chat with its last message, time and unread count.
- **Jump to bottom**: the jump button shows as soon as you scroll up in any chat, phones included, and takes you back to the newest message.
- **Working**: an agent chat ends on the same Working line as a session while the agent works.`,
  },
  {
    id: `2026-10-24-agents-as-themselves`,
    date: `2026-10-24`,
    title: `Agents act as themselves, stay in their team and take assigned issues`,
    summary: `Agents now show under their own name and mark in an issue's activity and comments, work only inside their own team, can be assigned issues, and their chat says when its instructions changed.`,
    body: `- **Agents as themselves**: what an agent does reads under its own name and mark: "Triage changed status to In Review", its comments, the issues it files and the notifications they send.
- **Assign to agents**: the assignee picker lists the team's agents after its members; assigning one nudges your chat with that agent and emits the new \`issue.assigned\` event for triggers.
- **Instructions changed**: after you edit an agent's instructions its chat shows a banner with Start new conversation; a new conversation restarts the agent so it runs on the new instructions.
- **Team boundary**: an agent and everything it starts work only inside the agent's team, on a key that reaches no other team.`,
  },
  {
    id: `2026-10-24-app-sources`,
    date: `2026-10-24`,
    title: `Apps read the team: boards, members, sessions, comments and files`,
    summary: `An app binds exp:boards, exp:members, exp:sessions, exp:comments and exp:attachments beside a richer exp:issues, the same rows on every platform; the Working hours app shows a teammate's month and suggests your issues.`,
    body: `- **Sources**: exp:issues now filters by board, status, priority, assignee (or me) and a search, sorts by list order or time; exp:boards, exp:members (with the viewer), exp:sessions, exp:comments and exp:attachments join it. One shared fixture pins the derivation on web, desktop, iOS and Android.
- **Options**: issue, board and member rows carry value and label, so an app binds them straight into a Select or a ChipInput.
- **Working hours**: v4 picks a teammate's month through the member picker and suggests your assigned issues when you log a day.
- **Catalog**: the apps catalog describes every source with its query and value, so the editor session binds them without guessing.`,
  },
  {
    id: `2026-10-24-app-records`,
    date: `2026-10-24`,
    title: `Apps keep their own data: records`,
    summary: `An app declares record kinds in its manifest, reads them live through exp:records and writes them without a consent card; agents fill them through the apps MCP noun.`,
    body: `- **Records**: an app's manifest declares its kinds with a small JSON schema; the server validates every write, every client syncs the rows, and the editor's preview shows them live.
- **Bindings**: exp:records?kind=... filters, sorts, sums and lays out a month; the new bind action re-follows a path from a button, so a month switcher is one action.
- **Agents**: exponential_apps gained records_list, records_upsert and records_delete, so an agent or another app can fill an app's data.
- **Quota**: Free teams keep 1,000 records, Team plans 25,000, one record at most 16 KB; the app's settings page shows the count.
- **Working hours**: the demo app that replaces a spreadsheet: a month view with a switcher, hours and notes per day, built through the editor and seeded as the Apps pictures.`,
  },
  {
    id: `2026-10-24-release-train`,
    date: `2026-10-24`,
    title: `Release 2026-10-24: Chats on every platform, with the train's fixes`,
    summary: `This release ships Chats, the new phone layout, agent compact and new conversation, live previews and the Apps cleanup to web, the IDE, Android and TestFlight, plus the fixes the release review found: a chat's menu offers Delete only to who may delete it, a team switch on phones moves the board along, an agent's rename reaches its chats, and a moved agent's chats stay readable for the team.`,
    body: `- **Chats**: the menu offers Stop and delete or Delete only to the chat's starter or a team owner; everyone else who can steer the chat gets Stop. In the IDE a preview or tool card posted before the loaded part of the chat sits at the top instead of under the newest reply, and deleting a chat closes its child tabs too.
- **Phones**: switching team on Android moves the Board tab to that team's board, so a new issue files into the team you are looking at; the inbox dot counts the active team only; the agent chat's menu shows Agent settings for owners. On iPhone, opening an issue from a push or link switches to its team, a team without boards shows an empty board instead of the previous team's, and an inbox push opens the team it belongs to.
- **Agents**: renaming an agent renames its chats (a chat you named yourself keeps its name); an agent moved to another device keeps its chats readable for the team; a stop on an idle chat no longer says the device missed it; a newer plan no longer replaces a waiting plan the coding engine itself asked.
- **Web**: a brand-new chat waits for its conversation to arrive instead of flashing Untitled.
- **Store builds**: Android 0.14.69 and the IDE 0.14.77 are live; iOS 0.14.67 is in TestFlight.`,
  },
  {
    id: `2026-10-24-chats`,
    date: `2026-10-24`,
    title: `Chats: a WhatsApp-like phone app, stop and delete from the list, agents that compact and start over, and live previews in the chat`,
    summary: `One name, Chats, everywhere. Phones get a new bottom bar, a chat list with agent bubbles, chat bubbles and a Team tab; every platform can stop or delete a chat from its row, compact an agent or start it fresh, and agents can draw live previews right into the chat.`,
    body: `- **Chats**: one name, chats, on every platform. On phones the bottom bar is Board · Devices · Chats · Team, and the Chats tab lists your active team's chats like a messenger: agents as bubbles on top (a ring when they need you or wrote something new), filter chips, and one row per chat with its last message, time and unread count.
- **Stop and delete**: right-click a chat (long-press on phones) to Stop it or Stop and delete it; an ended chat offers Delete. The Stop button in a chat's header now ends the chat, and a stop the device never received says so.
- **Agents**: Compact conversation and New conversation in an agent chat's menu, or type \`/compact\` and \`/new\`; both leave a marker in the chat.
- **Live previews**: agents can draw an interactive preview (charts, stats, buttons) straight into the chat, and it animates in as it arrives.
- **Plans**: a waiting plan always shows in the chat with its buttons, and a newer plan replaces the waiting one.
- **Phones**: one active team at a time, switched on the Team tab, which also holds the settings; My issues and Drafts are chips on the board, and the inbox has its own page.
- **Triggers**: agents can wake every 5, 10, 15, 20 or 30 minutes; hourly and shorter schedules no longer show a time zone, and the minute and hour lists scroll.`,
  },
  {
    id: `2026-10-24-no-built-in-apps`,
    date: `2026-10-24`,
    title: `Apps lists only your team's apps`,
    summary: `The built-in Devices app is gone: Apps, the sidebar's Apps group and the IDE rail list only the apps your team makes.`,
    body: `- **Apps**: Apps lists only your team's apps; the built-in Devices app is gone. A team without apps sees the empty list. The Devices page stays where it was.`,
  },
  {
    id: `2026-10-23-conversations-on-every-client`,
    date: `2026-10-23`,
    title: `Every app reads chats through conversations, and actions are retired`,
    summary: `Web, the IDE, iOS and Android now load a chat's messages through its conversation and stop syncing the retired actions, ready for the server cleanup that follows.`,
    body: `- **Chats**: messages load through their conversation on every platform, so direct messages and channels can follow without another app update.
- **Actions**: the apps no longer sync actions (prompts replaced them); an action pinned in the sidebar disappears.
- **Devices**: moving a session to another device takes effect at once; the Moving to pin and its cancel are gone.
- **Session cards**: the old caption line under a session's name is gone.`,
  },
  {
    id: `2026-10-23-threads-follow-ups`,
    date: `2026-10-23`,
    title: `Chats: the Conversation tab on every chat, filed issues stay where they are, and pickup after an update`,
    summary: `Every chat's strip shows Conversation again, which on a one-session chat is that session's own work; an issue a session files keeps its status until a session takes it up; a session whose device updated itself under it picks up its waiting message; and the pull request tools find an issue's own pull request.`,
    body: `- **Conversation tab**: every chat's strip starts with Conversation. On a chat with one session it is that session's work with its composer; the first child session turns it into the chat's conversation as before. On web, the IDE and Android; on iPhone in the TestFlight build.
- **Filed issues**: an issue a session files is linked to its chat but keeps its status. It moves to In Progress only when a session takes it up: a start, a forward, a link or your message into the session that holds it.
- **Pickup after an update**: a chat whose desktop app or daemon updated itself mid-turn picks up its waiting message instead of sitting idle with it.
- **Pull request tools**: an issue's pull request resolves to the one opened by the session that holds the issue, so the MCP pr tools no longer refuse a choice they can make.`,
  },
  {
    id: `2026-10-23-release-train`,
    date: `2026-10-23`,
    title: `Release 2026-10-23: the Dock, Apps and the inline pickers on every platform, with the train's fixes`,
    summary: `This release ships the Dock, the Apps editor, the inline pickers and the Exponential UI layout components to web, the IDE, Android and TestFlight, plus the fixes the release review found: a refused launch ends its chat, a closed Dock sheet stays closed, editor sessions stay out of issue chats, and the app host's private-range filter covers CGNAT and the IPv6 forms that embed an IPv4.`,
    body: `- **Chats**: a chat whose launch was refused ends instead of waiting idle and nudging its device every minute; a message to an ended chat still resumes the same session.
- **The Dock**: a sheet you closed stays closed when its card comes back later (the Tasks sheet no longer reopens on the next run's first todo); on phones the transcript keeps its room above the composer. Android's Connection lost banner has its Reconnect button.
- **Apps**: an app survives its creator leaving the team (ownership passes to the owners), a trashed app's slug can be reused, and a version written from the editor session names its author. An app editor session no longer shows up as an issue chat or in the IDE's Running list.
- **App host**: the private-range URL filter also denies carrier-grade NAT (100.64/10) and the IPv4-compatible, NAT64 and 6to4 IPv6 forms, and the web renderers re-check a redirect's target before reading it.
- **Store builds**: Android 0.14.68 and the IDE 0.14.76 are live; iOS 0.14.66 is in TestFlight.`,
  },
  {
    id: `2026-10-23-exponential-ui-ergonomics`,
    date: `2026-10-23`,
    title: `Apps: live counts and icons, six layout components, and better defaults`,
    summary: `App packages bind a count, an icon, a tone or a selection to their data, build screens from Page, Toolbar, SplitView, FieldGroup, FormActions and StatTile, and get centred control rows and the Section's own spacing without tuning.`,
    body: `- **Live data props**: a Section count, a row's icon, chevron and selection, a chip's tone, an image's alt text, a slider's range and more now take a binding, so an app's counts and states follow its data.
- **Layout components**: Page, Toolbar, SplitView (list and detail, one at a time on phones), FieldGroup, FormActions and StatTile join the catalog, drawn from the existing parts on every platform.
- **Better defaults**: a horizontal Stack centres its controls unless told otherwise, a Section keeps one small gap under its band, and the built-in Devices app shows its device count in the band.
- **Agents**: the catalog prompt names the layout components, asks for one primary button per screen and for List rows instead of Markdown bullets.`,
  },
  {
    id: `2026-10-22-exponential-apps`,
    date: `2026-10-22`,
    title: `Exponential apps: build small apps with the editor session, previewed live and kept in versions`,
    summary: `A team's Apps are declarative Exponential UI packages rendered inside every client; the editor shows your chat with the app's own session beside a live preview, every published package is a version you can view and restore, and agents publish apps over the new exponential_apps tool.`,
    body: `- **Apps**: the sidebar gains an Apps section drawn like Agents and Boards, the built-in Devices app first; the plus names a new app and opens the editor, the hover gear opens its settings page under Settings → Apps. Phones keep the Apps list behind the Chats header button.
- **The editor**: your chat with the app's editor session sits beside the live preview; the first message starts the session on your device, leaving the editor ends it, the next message continues it. Phones switch between Chat, Preview and Versions.
- **Versions**: every package the session publishes is a version with a note; open Versions to preview an older one and restore it as the new head. No git involved.
- **MCP**: the sixteenth tool, exponential_apps, lists, reads, publishes and deletes apps and hands an agent the catalog of components, bindings and host functions a package may use.
- **SDK**: the Exponential UI package API is named for apps (AppPackage, createAppHost); the dev-only Devices template route is gone, the Devices package is the built-in app.`,
  },
  {
    id: `2026-10-22-the-dock`,
    date: `2026-10-22`,
    title: `The Dock: one scroll, floating cards above the composer, and plans that open as a sheet`,
    summary: `A session's transcript is the one scroll again; what waits on you (a plan, a question, the task queue, queued messages, a usage wall) floats above the composer as cards that pile like toasts, and a plan opens as a bottom sheet you can scroll, with Yes and No, keep planning in its footer; the composer is one row on every platform.`,
    body: `- **One scroll**: the transcript runs from the header to the bottom edge; nothing splits the session view into panes any more, and the plan is never cut off below the window.
- **The Dock**: a plan, a question, the suggested tasks, the task queue, the queued messages and the status banners (offline, connection lost, usage wall, compacting, rate limit) are floating cards above the composer; several pile like the toasts and fan out on hover or tap; the composer stays put. Suggested tasks open as a sheet with Start and a small menu per task.
- **One gray**: every card, the composer and the sheets wear the same opaque card tone on every platform.
- **Plans open as a sheet**: a tap (or a plan arriving while you watch) opens a bottom sheet with the plan, one page per question, and the decision in its footer: No, keep planning (with your feedback) or Yes (its menu starts with a fresh context).
- **One composer row**: the + menu is the only tool; the device glyph, the model pin and Plan sit in the card and the usage ring beside Send, on web, the IDE and the phones alike.
- **Exponential UI**: DockCard joins the catalog as a one-row card that opens its children in a bottom sheet with a pinned footer.`,
  },
  {
    id: `2026-10-22-threads-survive-a-quit`,
    date: `2026-10-22`,
    title: `A chat survives an app quit, and a message to an ended chat resumes it`,
    summary: `Quitting the desktop app or losing a chat's process no longer ends the chat: it waits, and your next message resumes the same session with its context. A chat you ended on purpose resumes the same way instead of starting a copy.`,
    body: `- **Chats survive their process**: a chat's own session goes idle when the app quits, the daemon stops or the agent crashes, exactly like an agent's conversation; only End or the agent's own close ends it. Sub-sessions still end with their process and report to their parent.
- **Resume, not copy**: a message to an ended chat resumes that same session (its branch, title, issues and context) instead of starting a one-turn copy that ended after its reply, left your answer unread and showed an identically named session waiting forever.
- **Desktop quit**: ⌘Q suspends the sessions it hosts the way the daemon already did on stop; their worktrees stay where the agent left them for the resume.`,
  },
  {
    id: `2026-10-22-new-session-system`,
    date: `2026-10-22`,
    title: `Release 2026-10-22: the new session system, agents with their own conversations, prompts instead of actions, and 15 MCP tools`,
    summary: `Every chat is one session that works itself and is woken by messages; agents are definitions that run as a conversation per member with server-fired triggers and an events stream; prompts replace actions in the / menu and Settings; the MCP surface is 15 noun tools with one runbook; devices re-claim their sessions after a restart and clean up their worktrees.`,
    body: `- **A chat is its session**: the root works the task itself, no dispatcher; children are started only when the work calls for them, every child transition lands in the parent as a waking message, and a one-minute watchdog flags a session that stalls. The plan card asks one question at a time, with a stepper.
- **Agents**: an agent is a definition (name, icon, instructions, device, model) and runs as its own conversation per member; triggers fire from the server on a schedule or on team events, and the Agents page shows the Events stream. Message an agent from the Home composer's + menu; the reply opens in your DM with it.
- **Prompts replace actions**: a prompt is a name, an icon and a body; it lives in the / menu of every composer and under Settings → Prompts. Inputs, picks and per-action triggers are gone (triggers belong to agents). Existing actions were converted.
- **15 MCP tools**: one tool per noun (issues, comments, sessions, pr, ...) taking an op, plus sessions_send and guide_write; one runbook under 6 KB written around the bus (end your turn, you are woken by messages). An op you lack errors instead of vanishing.
- **Devices**: a restarted daemon or IDE re-claims every session its dead process left behind and continues a turn that was cut mid-way; a session's worktree is removed when it ends (uncommitted work becomes a WIP commit on an exp/leftover branch); repo-less runs are confined to their scratch folder; the dispatcher checkout and the handoff package are gone.
- **Phones**: Android and iPhone follow with the same screens (chats, agents with DMs, Events, Settings → Prompts, prompts in the / menus). The iPhone build you have keeps working until the new one is live; the Android update is required.`,
  },
  {
    id: `2026-10-21-release-train-pre-cleanup`,
    date: `2026-10-21`,
    title: `Release 2026-10-21: a faster iPhone app, moves that clean up after themselves, an unlink tool for pull requests, and the review fixes`,
    summary: `The iPhone app stops syncing while idle and does far less work per keystroke, a moved session's source cleans up its worktree once the target has restored it, agents can detach a mislinked issue from a pull request, and the release review hardened computer use and the move flow.`,
    body: `- **iPhone, faster**: the idle sync drumbeat is gone, lists, the session view and the editors do far less work per keystroke and per sync tick, and the Chats title sits in the sticky bar like every other tab.
- **Moves clean up**: the source device keeps a moved session's worktree and branch until the target reports the restore, then removes them; a move keeps its index, drops the unpacked package on any outcome and consumes owed messages once.
- **Unlink from a pull request**: the exponential_pr_unlink tool detaches one mislinked issue from a pull request; the issue's status stays as is and the chat keeps the issue.
- **Android capture lanes** bundle the Exponential UI FFI, so the plan card's Preview renders in the store and gallery shots.
- **Review fixes**: the computer-use Esc abort is answered only by your next message, never by a turn the agent opens itself, the X11 backend keeps an Escape on a keymap without one and reads back wheel releases, the Windows hook start no longer waits forever, a week-old package no longer expires a move you just requested, a restore marker from a later move no longer deletes the first source's recovery copy, a moved package with staged changes still restores on a device that has not updated yet, a board that is still syncing no longer flashes the "Syncing team" banner on iPhone, and a renamed status reaches the #EXP chips at once.`,
  },
  {
    id: `2026-10-19-computer-use-foreground`,
    date: `2026-10-19`,
    title: `Computer use works in the foreground, with your input held and Esc to take it back`,
    summary: `An agent now drives the screen the way you would, in front of you: while it works your keyboard and mouse are held, a banner says so, and Esc hands them back and stops the turn. The background mode and its second pointer are gone.`,
    body: `- **Foreground only**: the agent moves the real pointer and types on the real keyboard, one display at a time, the same way on Linux (X11), macOS and Windows.
- **Your input is held**: while a session drives, your keys and clicks reach no window, and the banner at the bottom of the screen names the session.
- **Esc takes it back**: Esc releases your input at once, stops the session's turn and tells the agent; your next message lets it continue.
- **Gone**: the background mode, the second pointer on X11, the agent cursor overlay and the linked driver. A Wayland session says so in the device doctor; sign in with the X11 session to use it.`,
  },
  {
    id: `2026-10-19-release-train-pre-cleanup`,
    date: `2026-10-19`,
    title: `Release 2026-10-19: sessions with real names, the Ask dock and plan card, moving a session between devices, and the review fixes`,
    summary: `Every session carries a real name on every device, a waiting question or plan takes the composer's place, a running session moves to another of your devices with its worktree, quick replies sit above the composer, and the release review fixed what those changes left open on older apps.`,
    body: `- **Sessions name themselves**: every session, tab and row shows a real name instead of "Session 2", and a chat's dispatcher groups related issues into one session, on web, IDE, iPhone and Android.
- **Ask dock and plan card**: a waiting question or plan sits where the composer was, several stack up and open one at a time, and a plan reads as one rich card with pictures, choice questions and an inline Exponential UI surface, answered in the card on every platform.
- **Move a session**: the Device pin in a session's options moves a running session, with its worktree and conversation, to another of your online devices; the source keeps its worktree and branch as the recovery point until the move is fully restored.
- **Quick replies**: short answers the agent suggests sit above the composer and send with one tap.
- **Chats**: chat rows drop the private lock and the merged word, the Chats tab carries the live dot, the Inbox tab shows a dot while you have drafts on phones, and the session page lives inside its chat with one Stop in the header that hands queued messages back to the composer.
- **Issues and pull requests**: follow-up work moves an issue back to In Progress and its end returns it to In Review, issue-targeted PR tools resolve to the issue's own PR, and a Guide remove reaches the caller's subtree.
- **Accounts**: switching accounts keeps the model, shows itself in the session, and names accounts by email.
- **Review fixes**: a move keeps the source's worktree and branch until the target has restored it, a re-targeted or cancelled move never loses the uploaded package, a plan approved with a fresh context starts fresh even after the daemon restarted, a refused Stop puts the queued text back exactly once, the session transcript on iPhone shows the agent's own plan and question cards, a plan card's links and media open nothing, moving to a device on an older build is refused with an update note on every platform, and an agent on an older desktop build asks inline instead of posting a card it could never see answered.`,
  },
  {
    id: `2026-10-19-cli-cargo-target-gc`,
    date: `2026-10-19`,
    title: `Command line devices keep the shared build cache bounded`,
    summary: `Devices running only the exponential command line daemon now trim a repository's shared Rust build cache once it grows past 20 GiB, like the desktop app already does.`,
    body: `- **Same rule as the desktop**: once a repository's shared cargo build cache passes 20 GiB, build units untouched for three days are evicted, plus examples and incremental data.
- **Safe while you build**: a running build keeps its profile untouched, built binaries are never removed, and each repository is checked at most once an hour.`,
  },
  {
    id: `2026-10-18-follow-up-in-progress`,
    date: `2026-10-18`,
    title: `Follow-up work moves an issue back to In Progress`,
    summary: `When a session starts follow-up work on an issue in review, the issue moves back to In Progress, and returns to In Review once the work ends with its pull request still open.`,
    body: `- **Back to In Progress**: a new sub-session, or a message to a working sub-session, in a chat whose pull request is open moves its In Review issues back to In Progress.
- **Back to In Review**: once no session in the chat is still working and the pull request is still open, the issue returns to In Review on its own.
- **Your status wins**: an issue you set by hand is never moved, and a status you change while the work runs stays where you put it.
- **Same switch**: a team that turned off the pull request opened automation gets neither move.`,
  },
  {
    id: `2026-10-17-quick-replies`,
    date: `2026-10-17`,
    title: `Quick replies above the composer`,
    summary: `When an agent finishes a step it can offer its likely next messages as one-tap replies above the composer; tap one to send it, the others stay.`,
    body: `- **One tap instead of typing**: an agent offers a few likely next messages, like "Raise the version numbers" or "Open the PR", as small buttons right above the composer of the session or chat.
- **Sends at once**: a tap sends that reply as your next message, even while the agent is still working; the other replies stay, so you can queue another right away.
- **Stays until replaced**: the replies stay across turns until the agent offers new ones; the × dismisses them.
- **Everywhere**: the same row on the web, the desktop app, iOS and Android.`,
  },
  {
    id: `2026-10-17-custom-plan-mode`,
    date: `2026-10-17`,
    title: `Plans you can see and shape`,
    summary: `A plan now arrives as a visual card with pictures of the proposed UI, choice questions and a live preview, and you answer it in the card on every device.`,
    body: `- **Visual plans**: a session in plan mode presents its plan with screenshots and design drafts inline, instead of a wall of text with a bare yes or no.
- **Choices, not just approval**: the plan asks what it needs to know as single or multiple choice, as text options or picture tiles, with a free-text answer where it fits; Yes waits until every question is answered, No keeps planning with your note.
- **Live preview**: an agent can draw the proposed screen itself as an Exponential UI surface inside the card; what you set in it travels back with your answer.
- **Rich questions anywhere**: outside a plan, an agent can ask one question the same way, with pictures and several picks.
- **Same on every device**: the card, the tiles and the answers look and work the same on web, iOS, Android and the desktop app, and a session cannot open a pull request before its plan is approved.`,
  },
  {
    id: `2026-10-17-move-session-device`,
    date: `2026-10-17`,
    title: `Move a session to another device`,
    summary: `A running session moves to another of your devices with its worktree and conversation, and continuing or stopping a session no longer loses its place.`,
    body: `- **Move to device**: the Device pin in a session's options moves it to another online device that can run its agent. It moves after its current turn, taking its worktree, unpushed commits and conversation along; logins stay on each device, and the session keeps the same account when the other device has it.
- **Moving…**: while a move waits, the pin reads "Moving to Studio…" with the other device's name; pick the current device again to cancel.
- **Continue where it ended**: a message to an ended sub-session continues it next to the original, on the same branch with the same issues, instead of starting over from the chat.
- **Stop always frees a session**: a session whose device went away no longer stays busy forever; Stop sets it idle, and its account shows in the session list.`,
  },
  {
    id: `2026-10-17-ask-dock`,
    date: `2026-10-17`,
    title: `Questions and plans take the composer's place`,
    summary: `A waiting question or plan replaces the composer in a session and a chat alike, several stack up and open one at a time, and every plan offers the same three answers.`,
    body: `- **One place to answer**: a question or plan waiting on you now sits where the composer was, in a session and in a chat alike, so a chat with one waiting card looks exactly like the session that asked.
- **Several at once**: when sub-sessions wait on you together, their cards stack above each other with the plan's first line and the session that asked; tap one to open it in place, answer it, or go back to the stack with the arrow.
- **Long plans**: a plan never stretches the conversation any more; it scrolls inside its card.
- **The same plan answers everywhere**: Yes, Yes and start with a fresh context, or No, keep planning with a note, from a chat as well as a session, on every device.`,
  },
  {
    id: `2026-10-17-session-names-grouped-work`,
    date: `2026-10-17`,
    title: `Sessions name themselves, and the dispatcher groups the work`,
    summary: `Every session has a real name, never "Session 2", and a chat's dispatcher groups related issues into one session.`,
    body: `- **Session names**: every session, tab and row shows a real name: the one it was started with, else the name the agent gives its own conversation, else its issues ("#EXP-12 Login fails on Safari + 1"), else its action, else the first line of its request. "Session 2" is gone everywhere.
- **Grouped work**: a chat's dispatcher hands related or dependent issues to ONE session and independent ones to separate sessions, and names each one. A newly linked issue goes to the session already doing related work, or to a new one.
- **Pull requests**: a session's pull request closes exactly the issues handed to it.
- **Agents**: a team agent that was running when its device went away starts again when the device comes back.`,
  },
  {
    id: `2026-10-17-threads-live-dot`,
    date: `2026-10-17`,
    title: `Chats: the live dot on the phone`,
    summary: `On the phone the running-session dot sits on Chats, not the chat launcher.`,
    body: `- **Chats dot**: on Android, iOS and the mobile web the green running-session dot now sits on the Chats tab, like the sidebar on web and desktop; the chat launcher no longer wears one.`,
  },
  {
    id: `2026-10-17-account-switch-keeps-model`,
    date: `2026-10-17`,
    title: `Account switching keeps your model and shows itself`,
    summary: `Switching a session to another account, by hand or by auto-rotate, keeps the model you picked, and every device shows the switch while it happens.`,
    body: `- **Model stays put**: a model you pick with /model stays when the session moves to another account, by hand or by auto-rotate, instead of falling back to the one the session started on.
- **You see the switch**: while auto-rotate checks your other accounts, the session reads "Checking other accounts…"; while it moves, its card spins with "Switching to you@example.com…".
- **Emails only**: the note a rotated session starts with names accounts by email, never an internal name.
- **No needless pushes**: a usage limit the device rotates past no longer notifies you.`,
  },
  {
    id: `2026-10-17-thread-header-one-composer`,
    date: `2026-10-17`,
    title: `Chats: a header that never scrolls, one composer, and options mid-session`,
    summary: `A chat header that never scrolls, one composer, and options that change mid-session.`,
    body: `- **Chat header**: nothing scrolls any more. "+" and Conversation sit on the left, Guide on the right, and issues then sessions fill the middle, shortening to identifiers and folding into "+N" when space runs out. Sub-issues fold under their parent issue and deeper sessions under their top-level session; click a folded chip to open its tree.
- **Link an issue**: the "+" left of Conversation offers Link an issue and New issue on every device; linking posts "Link #IDENT" so the chat hands it to the right session.
- **The chat is its dispatcher**: no extra session chip or card for it, and a sub-session's question or plan appears in the chat's conversation, answered right there.
- **One composer**: the chat, a session and a new start share one composer, "Type / for commands", with image, file, # and emoji in the box and the model, Plan and usage under it.
- **Options mid-session**: plan mode switches at once; effort, ultracode, computer use and MCP servers apply from the next message, in the same session.
- **Issue status**: linking an issue moves it to In progress; a pull request moves only its own session's issues to In review and, once merged into the default branch, to Done; a parent issue waits for its linked sub-issues.`,
  },
  {
    id: `2026-10-16-release-train-trace-queue`,
    date: `2026-10-16`,
    title: `Release 2026-10-16: the transcript as trace lines, the Queue, and the review fixes`,
    summary: `A session's work reads as one trace line per step with its output as a code block, the bottom of a session shows what is left to do and what is done, /btw works on web, Android gains Auto-rotate accounts, and the release review kept chat renames working on older apps.`,
    body: `- **Trace transcript**: every step in a session is one line, "Ran bun test", "Thought for 5s", "Ran the Explore agent" with its duration, shimmering while it runs and red when it failed; a command's output opens under its line as a code block with a copy button, coloured like its terminal output.
- **Failed tests**: a command whose output is a failing test run reads as its result, "Failed: 1 of 12 tests", instead of the command.
- **The Queue**: the bottom of a session shows what is left to do and what is done as two folds, the running work first, with a background task's elapsed time ticking.
- **Issue activity**: event lines on an issue use the same trace line, with the time on the right.
- **Review fixes**: /btw on web asks its side question as a short fork instead of sending it to the session, and a /btw fork can no longer change issues or pull requests; the chat's model switch is off once the chat ended on iPhone; Android gains the Auto-rotate accounts toggle; parallel tool calls read as running until each one settles; a sub-session's report lands exactly once; a shared chat is not marked unread for everyone the moment this release lands; and renaming a chat keeps working from Android 0.14.61 and the desktop 0.14.68 until they update.`,
  },
  {
    id: `2026-10-15-session-tree-talk`,
    date: `2026-10-15`,
    title: `Sessions talk back: reports, suggestions, live status and /btw`,
    summary: `A sub-session's end lands as a report in its parent's conversation, agents propose follow-ups you start with one tap, every running session shows what it is doing right now, unread chats stand out and /btw asks a side question without interrupting.`,
    body: `- **Reports**: when a sub-session ends, a Report line in its parent's conversation opens it, and the parent picks the summary up as its next turn.
- **Suggestions**: an agent can propose follow-up tasks as one card. Start one as a sub-session, do it in the same session, file it as an issue or dismiss it, or start them all at once.
- **Live status**: a running session's card shows its current step under the name, and sub-sessions nest under their chat in the Chats list.
- **Unread**: a chat with agent messages you have not read yet shows its title in bold, on every device.
- **/btw**: ask a running claude session a side question; the answer comes from a short fork and the session keeps working.`,
  },
  {
    id: `2026-10-15-thread-dispatcher`,
    date: `2026-10-15`,
    title: `Chats hand work to their own sessions`,
    summary: `A chat now runs a small dispatcher on the chat model (Haiku by default): it answers quick questions itself and starts a session for real work, with the same reply box and model switch as a session. Every model pick is explicit.`,
    body: `- **Chats**: starting a chat or a new agent runs a dispatcher on the chat model (agents created before this release keep running on their own model). Quick questions get answered in the chat, real work starts its own session with your model, effort and plan mode, and the dispatcher reports back in a line or two.
- **Reply box**: the chat and agent channel use the session's reply box on every device, with the model switch, the context ring, slash commands and Stop.
- **Chat model**: device settings gain a Chat model under Model for each agent, Haiku for Claude by default.
- **Models**: every model picker lists Fable, Opus, Sonnet and Haiku (Codex its three models) with no Default entry. Saved CLI defaults become Fable for the model and Opus for subagents.`,
  },
  {
    id: `2026-10-15-compat-cleanup`,
    date: `2026-10-15`,
    title: `Older apps and older servers retired`,
    summary: `This release drops the server's compatibility paths for app builds older than the ones in the stores and on the desktop fleet, and every app now expects a server from the same release.`,
    body: `- **Update your apps**: the oldest builds this server speaks to are iPhone 0.14.59, Android 0.14.61 and the desktop app or CLI 0.14.68. Older builds should update now; the update screen follows when the floors move.
- **Self-hosting**: upgrade the server before the apps, since new apps no longer work against an older server, and set the \`CLIENT_MIN_VERSION_*\` floors to the builds your users run (see \`selfhost/.env.example\`).`,
  },
  {
    id: `2026-10-15-release-train-described-options`,
    date: `2026-10-15`,
    title: `Release 2026-10-15: described options everywhere, the phone dawn, and the review fixes`,
    summary: `An agent's question options can carry a short description on web, IDE, iPhone and Android, Home on phones puts the composer on the dawn, a walled session switches accounts again, and the release review fixed sending from Safari and chat renames on older apps.`,
    body: `- **Described options**: when an agent asks a question, each option can carry a short description under its label, on every device. Older phones and desktops still see the plain labels.
- **Phones**: Home puts the composer on the dawn at the bottom, and the floating reply box no longer folds away when you tap Send in Safari.
- **IDE**: New agent opens the Settings page like on web, animations repaint only on their own step, a chat never carries the Inbox beside it and pictures in chat messages load.
- **Accounts**: a session that hits its usage limit can switch to another signed-in account from its wall on every device, and switching on its own now also covers chats without a repository.
- **Members**: adding a person without an invite and inviting them at the same time no longer fails on the invite side.
- **Sign-in**: a personal API key the server rejects answers with a plain sign-in error instead of a server failure.
- **Older apps**: renaming a chat by hand keeps working from Android 0.14.61 and the desktop 0.14.69 until they update.`,
  },
  {
    id: `2026-10-15-add-without-inviting`,
    date: `2026-10-15`,
    title: `Add a teammate without inviting them`,
    summary: `Settings → Members puts a person on the team by name and email without sending a link: assignable and mentionable right away, no seat, no mail, invited whenever you choose.`,
    body: `- **Add without inviting**: next to Send invite, Members gains a button that adds the person to the team without mailing them. They can be assigned issues and mentioned at once, cost no seat and get no mail. The row reads Not invited until you use Send invite on it, and signing in or accepting that invite makes the account theirs.
- **Agents**: the exponential_members_add tool does the same, and exponential_members_list says which members have no account yet.`,
  },
  {
    id: `2026-10-14-threads-consistency`,
    date: `2026-10-14`,
    title: `Chats look the same everywhere: titles, header chips, lists and the Guide's pictures`,
    summary: `A chat is named after its work, its header chips stand as tall as its tabs, lists drop their dividers, the Guide's pictures open with their notes and phones get a floating reply box.`,
    body: `- **Chat titles**: a chat is named after its work, like Implement EXP-12 or Run Triage, or the name the agent gave it. Chats are no longer renamed by hand.
- **Header chips**: the issue chips in a chat's header are the same height as Conversation and Guide, and an issue opened in a chat shows only the issue, without its own Start button or bar.
- **Questions**: a question in a chat is the same card as in the session, so you can type your own answer there too, and a queued message has an X to take it back.
- **Lists**: every list shows its rows without dividers, and the rail's Active section keeps chats that wait on a merge.
- **Pictures and phones**: a picture in the Guide opens next to its topic's notes with arrows to the next one, and on phones the reply box floats over the conversation.`,
  },
  {
    id: `2026-10-13-threads-v2`,
    date: `2026-10-13`,
    title: `Chats v2: one list of your work, team agents, and one way to start`,
    summary: `Chats replace Reviews and the session history: every piece of work is one conversation with its sessions as cards, team agents look after a board from their own device, and everything starts from the same composer.`,
    body: `- **Chats**: the rail's Chats page lists your work as Needs you, Running and Recent. Reviews and the Agent page's history are gone.
- **One conversation**: a chat shows the people, the agent's replies and one card per session. Tap a card to see the session's raw work. Reply in the same composer you start sessions with.
- **Private or shared**: a chat started on a device shared with the team is visible to the whole team, who can reply, answer and stop it. A chat on your own device stays yours.
- **Team agents**: Settings → Agents adds agents like boards: a name, an icon, a color, a device, an account, a schedule and instructions. An agent waits for messages or its schedule and starts a chat for each piece of work. Agents sit in the rail above Boards.
- **One start**: the composer, Start on an issue, an action, an agent's schedule and a follow-up all start a session the same way, in the team you have open.
- **Actions are saved prompts**: an action is a name, an icon, a prompt and the things it asks for. Schedules moved to team agents.
- **Pull requests**: a chat can open several pull requests, and each one's body is the chat's Guide. Merging no longer ends a session.`,
  },
  {
    id: `2026-10-12-threads`,
    date: `2026-10-12`,
    title: `Chats: one place for a piece of work, its issues and its sessions`,
    summary: `A chat holds the issues and sessions of one piece of work. The agent links the issues it files or picks up, the chat shows every session and link as one conversation, and lists show chats instead of single sessions.`,
    body: `- **Chats**: every session starts in a chat. A session on an issue joins that issue's chat, a resume continues its chat, and anything else opens a new one.
- **The agent links its work**: the agent files new issues into its chat, links existing ones and detaches what does not belong. Each link shows as a row in the conversation.
- **One page**: the tabs across the top read Conversation, each linked issue, a plus button and Guide. On phones they are the pager.
- **Many sessions**: resumes continue the conversation, ended sessions fold to one line with Show work, and sessions one session started side by side share one card.
- **One PR, one Guide**: a chat's PR covers every issue in it by default, and its Guide is the PR body.
- **Menus**: link an issue, file a new issue into the chat, start a session in it or unlink an issue from the plus button or an issue's menu.
- **Lists**: Running and Recent show chats with their issue and session counts, and an issue names the chats it sits in.`,
  },
  {
    id: `2026-10-12-home-and-feedback`,
    date: `2026-10-12`,
    title: `The Agent page is home, one issue search, Getting started as a checklist, one way to wait and fail, and sessions`,
    summary: `Every app opens on the Agent page with a greeting over the composer, # opens a real issue search with every match, Getting started is one short checklist, sessions started elsewhere no longer take over the desktop app, and loading and errors look the same everywhere.`,
    body: `- **Home**: web, desktop, iOS and Android open on the Agent page. It greets you by time of day and asks what you want to build; nothing else sits under the composer. The suggestion rows are gone.
- **Tabs**: on the web and the desktop app the close button shows on hover, and a plus button after the last tab opens a New session tab that becomes the session's tab once it starts.
- **Issue search**: typing # opens a search box at the cursor (a bottom sheet on phones) that takes spaces and lists every match, not six. The plus menu's Implement issue and Run action open the same list beside the menu.
- **Getting started**: one checklist of eight steps in the order you need them, with a Docs button. The next step opens with one sentence on why and a button to do it. It shows on an empty board and on the Agent page of a team without boards; done steps stay clickable. Action suggestions are gone.
- **Starting a session**: after Start the composer shows the Exponential mark and where the session is starting until it lands. A session started from another device, a teammate or an agent no longer takes over the desktop app; it appears in Running with a toast to open it.
- **Loading and errors**: skeleton rows replace loading text, buttons show a spinner while they work, and a failed action is a toast with Retry. Mistakes in a form still show under the field. The team prompt saves as you type.
- **Session chats**: workflows, task lists and subagents share one Work card, a code-mode script shows the tools it called, and a comment the agent posted shows the real comment and opens it on the issue.
- **Polish**: the session chat's fades no longer tint or blur the card border, the desktop diff page scrolls as one page, and menus, popovers and buttons follow one set of motion rules.
- **Sessions**: what used to be called a run is a session everywhere: tabs, menus, toasts and the docs.`,
  },
  {
    id: `2026-10-12-issue-activity-mcp`,
    date: `2026-10-12`,
    title: `Issue history over MCP, and renames in the activity timeline`,
    summary: `Agents can read who changed an issue's status, assignee, labels, priority, estimate or title and when, including whether a person, an agent run or an automation did it; renames now show in the timeline.`,
    body: `- **Issue history for agents**: the new \`exponential_issues_activity\` MCP tool lists an issue's changes oldest first, each with the field, the old and new value, who made it, whether it was a person, an agent or an automation, the run behind an agent's change and the time. \`since\` returns only what changed after a point in time.
- **Renames in the timeline**: changing an issue's title adds a "changed the title to" row to its activity on web, desktop, iOS and Android, folded like other quick edits.`,
  },
  {
    id: `2026-10-11-one-empty-state`,
    date: `2026-10-11`,
    title: `One empty state, no refresh buttons, and a filter for the built-in tools`,
    summary: `Every empty list on web, desktop, iOS and Android says the same short thing under the same glyph, refresh buttons are gone from lists that reload on their own, and the MCP settings show the built-in Exponential tools expanded with a filter box.`,
    body: `- **One empty state**: every list, page and picker with nothing in it draws the same block on every client: a glyph, a short title and, on a page, one sentence and a button. The copy is shared across web, desktop, iOS and Android.
- **No refresh buttons**: lists that load from the server reload when you open them, when you come back to the tab and after every change; a small spinner in the list band shows a reload. Refresh stays only where the source is outside Exponential, like GitHub or the local disk. Pull to refresh on the phone issue lists is gone too: they are live.
- **MCP servers**: the built-in Exponential tools are always listed with a filter box, the explanatory line under the band is gone, and Add server is always there for owners.
- **Link previews**: an Exponential link pasted into Linear, Slack and similar tools shows the Exponential logo and the issue identifier instead of a blank link.`,
  },
  {
    id: `2026-10-11-compat-cleanup`,
    date: `2026-10-11`,
    title: `Older apps must update: the compatibility paths for pre-October builds are gone`,
    summary: `The server now requires iOS 0.14.57, Android 0.14.59 and desktop or CLI 0.14.66, and the code that kept older builds working is removed.`,
    body: `- **Older clients must update**: the server now requires iOS 0.14.57, Android 0.14.59 and desktop or CLI 0.14.66. An older app shows the update screen until it is updated.
- **Files for runs**: attaching a non-image file to a run works on every device; the "needs the device on 0.14.66 or newer" refusal is gone from web, desktop, iOS and Android.
- **Cleanup**: the automations table and shape that mirrored action triggers for pre-October apps, the empty workflow shapes, the retired GitHub claim tables and the old \`exponential_sessions_results\` tool name are removed. Nothing changes for apps on the required versions.`,
  },
  {
    id: `2026-10-10-accounts-by-email`,
    date: `2026-10-10`,
    title: `Accounts by email, Import your terminal login, and no duplicate logins`,
    summary: `Every agent login is named by its email, runs only use logins added in Exponential, the device check offers to import your terminal login, and signing in as an account you already have refreshes it instead of adding it twice.`,
    body: `- **One login per email**: account rows and pickers no longer carry names like "Claude Code account 2" or "Default"; a login is its email on every client.
- **No shared terminal login**: runs, usage and rotation only use logins added in Exponential, so switching accounts in your own claude or codex CLI never changes what a run uses. A run that used the terminal login resumes on your last used account.
- **Import**: when a device still has a terminal login, its device check offers Import next to Sign in. Import moves that login into Exponential (sign in again outside of it), on web, desktop, iOS and Android.
- **No duplicates**: signing in as an account the device already has refreshes that account, leaves the others untouched and says so in a warning.`,
  },
  {
    id: `2026-10-10-release-train`,
    date: `2026-10-10`,
    title: `Fix merge conflicts from a refused merge, Reviews across teams, and a polish round`,
    summary: `A merge refused for conflicts offers the Fix merge conflicts run, Reviews names the issue of a pull request whose repository is connected in another team, stacked merges heal their base first, and rows, spacing and copy line up on every client.`,
    body: `- **Fix merge conflicts**: when a merge is refused because the branch has conflicts, the Merge control opens the composer on the built-in Fix merge conflicts action with the pull request picked, on web, desktop, iOS and Android. The run rebases, resolves and merges; a pull request inside an open stack is pushed and left for Merge stack.
- **Reviews**: a pull request linked to an issue in another team no longer lists as "not linked to an issue", and a plain merge refused on a stack member explains that Merge stack lands it with the pull requests below it.
- **Stacks**: Merge stack heals a landing whose bottom pull request still sits on a merged base, a pull request that failed to join its GitHub stack still opens with a warning instead of an error, and a report topic's pull request link is matched whatever form the agent wrote it in.
- **Files for runs**: attaching a non-image file to a run needs the device on 0.14.66 or newer; images keep working with older devices, and the composer says so.
- **Polish round**: relative times read "5h" and "3d", status changes read "from Backlog to In Progress", list bands drop their counts, settings rows share one layout, and dozens of small alignment and copy fixes land on web, desktop, iOS and Android.
- **Android**: the Work screen no longer redraws every frame while idle (battery), and pictures an agent shows inline render under the transcript call.
- **iOS**: session text no longer overlaps and the doubled Discard button is gone.
- **Code mode**: scripts can no longer import files from the host machine, a runaway script is stopped at its deadline, and bulk tool calls run on a bounded worker pool.
- **MCP**: \`exponential_sessions_get\` waits up to 10 minutes for a run to go idle without the request timing out, and a chat run's report survives the client ending the row.
- **Older apps**: apps from before this release keep working.`,
  },
  {
    id: `2026-10-10-agent-links`,
    date: `2026-10-10`,
    title: `Links in agent replies: sources, runs and issues`,
    summary: `Agents cite sources as links in their replies and Guides, a link to a run or issue on your instance opens inside the app, and a placeholder link opens nothing.`,
    body: `- **Sources**: agents now cite documentation and references as inline links, and a link to another run opens it.
- **In-app links**: on web, desktop, iOS and Android a link in a run's chat, transcript or Guide that points at a run or issue on your instance opens it in the app instead of a browser tab. On iOS and Android every other web link opens in the in-app browser; on web and desktop in your browser.
- **Bare URLs**: plain URLs in the desktop transcript and the iOS chat and Guide are now clickable, and the iOS Guide shows issue pills.`,
  },
  {
    id: `2026-10-09-guide`,
    date: `2026-10-09`,
    title: `The Guide, runs as a conversation, and one Merge stack button`,
    summary: `Changes and Results become one Guide with a diff per section, a run reads turn by turn with your messages, a stacked pull request merges with one Merge stack control, and the composer, lists and menus get quieter.`,
    body: `- **Guide**: an issue's Changes and Results faces are now one Guide face on every client. Each section of the agent's report ends in a Changes row (files and line counts) that opens just that section's diff with a back button, files no section names land in Other changes, and Show complete diff sits at the bottom.
- **Runs as a conversation**: the run chat reads turn by turn, with a status row per turn and your own messages in between. Teammates still see the single status row.
- **Merge stack**: a pull request in an open stack has one Merge stack control that lands the whole chain, and hovering a member offers Merge through here. Merging a stack member on its own is refused with the list of what would land.
- **GitHub stacks**: an agent's pull request opened on another open pull request's branch joins its native GitHub stack, and the base is picked for it when the agent leaves it out.
- **Composer**: the + button opens one menu (implement an issue, run an action, add a file, effort, subagents, ultracode, MCP servers) with computer use switchable per run. Add file or image takes any file up to 50 MB beside up to four images, in a start and while steering, and the message shows it as a file link. Suggestions are quiet text rows under the box, and the Agent page shows a faint brand mark.
- **Lists**: run rows drop their chevrons and keep the run mark aligned at every depth, Reviews rows are one line without merge buttons (stacks draw as a rail), and list headers no longer carry counts.
- **Navigation**: a second sidebar shows only for the Inbox and the Agent page's recent runs, stepping through them reuses one tab, and the desktop keeps each team's tabs when you switch teams.
- **Drafts**: a draft's Files list no longer repeats its inline images, a picture attached with the paperclip stays a file, and the × on the New issue page is gone (leaving still asks what to do).
- **MCP**: \`exponential_sessions_results\` is now \`exponential_sessions_guide\`; the old name keeps working.`,
  },
  {
    id: `2026-10-08-code-mode`,
    date: `2026-10-08`,
    title: `Code mode: scripts that drive many tools at once, and a model for the screen`,
    summary: `Every coding run gets a Code mode server whose scripts call the run's other tools in bulk and in parallel, computer-use tool calls run side by side, and a device setting picks the model the screen-driving subagents use.`,
    body: `- **Code mode**: every coding run gets a \`codemode\` MCP server whose \`codemode_exec\` tool runs JavaScript that calls the run's other MCP tools in bulk and in parallel (Exponential, team servers, computer use); only the script's output comes back.
- **Computer use**: a run's tool calls now execute side by side, so a script can drive several windows at once.
- **Computer use model**: a device setting under Computer use picks the model the run's screen-driving subagents use; Haiku 5.5 by default for speed.`,
  },
  {
    id: `2026-10-07-release-train`,
    date: `2026-10-07`,
    title: `Runs open as a chat, drafts stay in step, and team actions bring their own MCP servers`,
    summary: `A run opens as a status row over its results with Show work for the transcript, a draft created or discarded on another device follows you, an action carries the team MCP servers every run connects to, Agent leads the navigation, and Codex needs no CLI install.`,
    body: `- **Runs read as a chat**: on web, desktop, iOS and Android a run opens as a status row (Building on your machine, elapsed time, the last tool line) over its results in publish order, with the agent's open question in place. Show work expands the full transcript and remembers your choice.
- **Drafts in step**: an issue created from a draft on another tab or device lands on that issue here, and a draft discarded elsewhere closes with a note, on every client.
- **Team actions with MCP servers**: an action lists the team MCP servers every run of it connects to. A member can share their own connection with the team (Share with team / Stop sharing in Settings, MCP servers), and the server spends it only for that action's runs.
- **Navigation**: Agent is the first entry on web, matching the desktop rail.
- **Codex**: the IDE and the CLI fetch a pinned Codex build on the first sign-in (checked against its published checksum); no CLI install and no doctor step.
- **Desktop**: right-click a run row or the transcript for its menu, and every confirm and choice prompt takes its words and button roles from the shared prompts fixture. Deleting an action asks first on every client.
- **Fixes**: merging or updating an agent's pull request that has no issue no longer fails with a GitHub error, and results pictures upload reliably when the file store is rate-limiting.
- **Linux**: the desktop AppImage now needs glibc 2.39 or newer (Ubuntu 24.04 and later); the CLI binaries are unchanged.
- **Older apps**: apps from before this release keep working.`,
  },
  {
    id: `2026-10-06-release-train`,
    date: `2026-10-06`,
    title: `Computer use, one dialog style, and drafts that ask before they leave`,
    summary: `Agents can drive the screen from the IDE and the CLI, every confirm prompt looks the same on web, iOS and Android, leaving a draft with content asks what to do, a run reads Working until the agent is really done, and a session that started a run can read its transcript.`,
    body: `- **Computer use**: a per-device switch (off by default) lets Claude see and drive the screen on macOS, Linux and Windows from the IDE and the CLI daemon. The doctor block on every client says whether the machine is ready.
- **One dialog style**: every confirm and choice prompt on web, iOS and Android uses the same card with the same wording, and Return never picks a destructive answer.
- **Drafts**: the × asks before discarding a draft, and leaving a draft with content asks Create, Keep as draft or Discard, on web, desktop, iOS and Android.
- **Runs**: a run keeps reading Working while the agent continues after a background task finishes, a live tool row shows only its headline, the run mark leads every list row, and the red needs-you dot is gone (an amber badge still marks a run waiting for you).
- **MCP**: \`exponential_sessions_messages\` lets the session that started a run read that run's transcript, \`exponential_sessions_get\` can wait for the run to go idle, and \`exponential_sessions_end\` is registered in every run (a person-started run calls it only when asked).
- **Account**: unlink a sign-in method as long as another way in remains; the email code no longer counts as one.
- **Phones**: the board picker no longer shows the other-teams dot.
- **Desktop**: the markdown editor keeps a paragraph's leading spaces and Tab works on images, and Claude runs show an Exponential tool's preview (chips, inline pictures).
- **Older apps**: apps from before this release keep working.`,
  },
  {
    id: `2026-10-05-release-train`,
    date: `2026-10-05`,
    title: `Agent first, and run pull requests you can read in the app`,
    summary: `Phones open on the Agent page, tabs swipe sideways, a chat or action run's pull request opens its changes in the app, Actions and Drafts are top-level entries again, and Exponential's MCP server draws issue, run and inbox views inside MCP clients.`,
    body: `- **Phones open on the Agent page**: web, iOS and Android land on the Agent page with the tab bar kept, and the chat button is lit while you are there.
- **Swipe between tabs**: Inbox, My Issues and Drafts page sideways like the issue tabs, and so do Actions and Suggestions and the action page on the phone web.
- **Run pull requests**: a pull request from a chat or action run opens the run's Changes tab on web, desktop, iOS and Android instead of GitHub. Teammates get a read-only view of the diff.
- **Navigation**: the More menu is gone on web and desktop. Actions and Drafts (while you have any) are top-level entries, actions wear a rocket, and the desktop footer has a Computer menu with Terminal, Files and Source Control.
- **Desktop sidebar**: the sidebar stays expanded everywhere and the app opens on Agent. Inbox, a Reviews detail and the Agent page's recent runs open a second list inside the content card; the Reviews list there includes pull requests from agent runs, and the file tree only shows when the diff keeps enough room.
- **Issue and run pages**: the properties stay in view under the header on every tab, the transcript fades into the composer, an arrow jumps to the newest message, the task list shows its progress, a plain × discards a draft, and Merge is a circle in the phone's bottom bar.
- **MCP Apps**: in MCP clients that support MCP Apps, Exponential's server draws the issue list with issue detail, runs, the inbox and devices as interactive views. New tools: \`exponential_issues_show\` and \`exponential_devices_account_login\`. An OpenClaw plugin ships in the repository.
- **Safer by default**: signing a machine's agent account in through MCP needs a full-access key, and a run's pull request diff is readable only when its repository belongs to the run's team.`,
  },
  {
    id: `2026-10-04-release-train`,
    date: `2026-10-04`,
    title: `Fixes on top of the one-path wave`,
    summary: `Reporter replies reach the team, Reply to reporter switches off after each send, the GitHub connection stays signed in, phone lists span every team, and the issue title collapses into the header as you scroll.`,
    body: `- **Reporter replies**: a widget reporter's answer reaches every team member when nobody is assigned to or following the issue, and the Reply to reporter toggle switches off after each send on web and desktop, so a follow-up note stays inside the team. A comment an agent sent to the reporter reads "to reporter · via MCP", and comments from people who left the team read "Former member" on every client.
- **GitHub connection**: refreshing the connection no longer signs you out when two screens refresh at once, the GitHub user token stays on the server (API keys cannot read it), Continue with GitHub only works when the instance enables it, and the connect page never leaves the site after the flow.
- **Pull requests**: an issue-less run's pull request keeps its base branch across a close and reopen, old links to the separate review page open the issue's Changes face, and opening an issue with an open pull request no longer asks GitHub for the diff on every visit.
- **Phones**: Reviews, runs, actions and devices list every team you belong to, grouped by team; the Actions tab replaces the More menu; the issue title collapses into the header as you scroll and content slides under a blurred edge on iOS, Android, web and desktop.
- **Runs**: a run shows a screenshot while it works, filed under its Results; queued merges report as queued; the Run face collapses to a status row when there is nothing live.
- **Joining a team**: the invite flow offers the device setup step when you own no device yet, on web, iOS and Android.
- **Emails**: report confirmation and resolution emails show the title as plain text, and the resolution subject no longer repeats it.
- **Android**: reporter comments an earlier version failed to show appear after updating.
- **Older apps**: apps from before this release keep working. App Store iOS and current Android builds do not show reporter comments until they update; older desktops' email settings save again.`,
  },
  {
    id: `2026-10-04-review-on-the-issue`,
    date: `2026-10-04`,
    title: `Review the pull request on the issue`,
    summary: `A pull request's diff is the issue's Changes face now, and Results reads as a numbered guide whose text is also the pull request's description on GitHub.`,
    body: `- **One page**: a Reviews row, the issue's pull request row and the Related work rows open the issue on its Changes face, with the file tree beside it, Merge PR in the properties and GitHub in the header. The separate review screen is gone on web, desktop, iOS and Android.
- **Close PR**: closing a pull request without merging moved into the issue's actions menu.
- **Results as a guide**: the summary leads, then one numbered section per change with the files it touched and its screenshots. A file opens the Changes face on that file. An open pull request without a report shows its GitHub description.
- **Pull request description**: the agent's report is the pull request's description, so the two never disagree; screenshots stay in Exponential.
- **Phones**: Merge PR is the white button on the bottom bar again, on every face.`,
  },
  {
    id: `2026-10-04-run-status`,
    date: `2026-10-04`,
    title: `Run status at a glance`,
    summary: `Every live run says what it is doing wherever it is named: Claude's spark spins while it works, amber waits on you, green has an open pull request, blue is done.`,
    body: `- **Working**: while the agent works, its mark is Claude's own spark, spinning in the sidebar's Running rows, the run lists, the tabs and the Run face. Other agents pulse their mark.
- **Waiting on you**: an amber badge, also when the run already has a pull request open and asks again.
- **In review**: a green badge once the agent finished and its pull request is open.
- **Done**: a blue badge once the agent finished with no open pull request, or after the merge.
- **Follow-ups**: a follow-up on a run in review shows it working again and returns to green when the turn ends; the issue's status does not change.`,
  },
  {
    id: `2026-10-04-one-github-flow`,
    date: `2026-10-04`,
    title: `One way to connect GitHub`,
    summary: `Connect GitHub, install the app, pick a repository: one guided page that every Start coding checklist, board form and settings section opens, listing the repositories you can push to.`,
    body: `- **One flow**: Connect GitHub links your GitHub account to your Exponential account (any login works), installs the Exponential app on the accounts you choose, and lists the repositories you can push to. The team claim step, the install round-trip and the stale-access banners are gone.
- **Start coding**: the checklist's Connect GitHub fix opens that page over the issue; coming back ticks the row off.
- **Settings → Repositories**: your GitHub connection with its accounts and a Configure link per account, Install on another account, and Add repository from the live list or by name.
- **Self-hosting**: the GitHub App now needs its OAuth client id and secret, and its callback URL is the login callback; INSTALL.md walks through it.`,
  },
  {
    id: `2026-10-03-nav-audit`,
    date: `2026-10-03`,
    title: `A shorter navigation`,
    summary: `The sidebar and the tab bar show Inbox, Devices, Reviews, Agent and your boards; Actions, Drafts and the desktop's Files and Source Control sit behind one More entry, and every client says run.`,
    body: `- **More**: Actions, the Drafts pile and (on the desktop app) Files and Source Control moved behind one More entry at the end of the main navigation on web, desktop, iOS and Android. On a phone, More also opens Settings.
- **Inbox**: the iOS and Android tab called My Work is called Inbox, like the web and the desktop app.
- **Settings**: Storage, Import and Archived boards sit in an Advanced group at the end of the settings navigation on web and desktop. The desktop's Sessions section is called Runs.
- **One word**: a coding run is a run everywhere: Stop run, Resume previous run, Run ended, and the merge notes say the run ends.`,
  },
  {
    id: `2026-10-03-one-path-for-feedback`,
    date: `2026-10-03`,
    title: `One path for feedback`,
    summary: `Every widget submission is an issue, you reply to the reporter from the comment composer, and their answers come back as comments and Inbox rows. The helpdesk and its Support inbox are gone.`,
    body: `- **Widget submissions are issues**: whatever a visitor sends through the widget lands as an issue on the widget's board, with their screenshot, page context and contact attached. The widget has no modes any more.
- **Reply to the reporter**: the comment composer on such an issue carries a Reply to reporter toggle. Switch it on and your comment is emailed to the reporter, marked "to reporter" in the chat.
- **Reporter answers**: the reporter answers from the emailed link. Their reply shows up as a comment on the issue, marked "reporter", and reaches you as an Inbox row and a notification. A reply on a done issue reopens it.
- **Helpdesk removed**: the helpdesk, its Support inbox and the Support entries in the sidebar are gone. Old conversations were moved to issues on a Support board so nothing is lost.`,
  },
  {
    id: `2026-10-03-new-issue-page`,
    date: `2026-10-03`,
    title: `New issue is a page`,
    summary: `New issue opens as the issue detail in draft mode on web, desktop, iOS and Android, saving a draft as you type until you press Create.`,
    body: `- **New issue page**: the create dialog is gone. New issue opens a blank issue page with the same title, properties, description and files you know from the detail, on every platform.
- **Drafts as you type**: what you write is kept as a draft a moment after you stop typing, when you pick a property and when you leave the page. Come back from Drafts and continue where you stopped.
- **Create**: the Create button in the header files the issue and lands you on it. Discard draft in the menu throws it away.
- **Files on drafts**: paste or attach files before the issue exists; they move onto the issue when you create it.`,
  },
  {
    id: `2026-10-02-release-train`,
    date: `2026-10-02`,
    title: `Safer merges for dependent pull requests`,
    summary: `Fixes on top of One kind of run: a pull request built on a merged one is never squashed into the merged branch, teams on their own default branch merge normally, and stack actions on phones stay inside the team.`,
    body: `- **Merging dependent work**: a pull request based on one that just merged is first moved to the default branch and only then merged. Merging a root and its children in one go no longer squashes a child into the merged branch.
- **Other default branches**: on a team that works on a branch like \`develop\`, a release pull request from that branch no longer makes every other pull request look stacked, and merging a run's own pull request no longer moves the others to the wrong base.
- **Merge queue**: a run's merge that GitHub only queued no longer marks its issues as merged.
- **Stacks on phones**: the Merge stack dialog, the Related work badge and a Stacked PR start only look at the issue's own team on iOS and Android. A failed stack merge shows the reason and no longer offers Fix conflicts for the wrong pull request.
- **Bulk start**: Start coding in the selection bar starts the run directly on web, desktop, iOS and Android.
- **Fix conflicts**: starting it remotely for a pull request whose board has no repository is refused with a clear message.
- **Stacked lines**: a stacked start of more than three issues continues up to the issue you picked.
- **iPhone**: pickers, the usage sheet and the file sheet on the Work screen open on the first tap, and the transcript scrolls under the composer on the Run tab.
- **Desktop**: the device picker shows your default device right away, and the sidebar's resize handle sits on the edge of the main card.
- **Older apps**: apps from before this release keep working. Their Workflows page is empty, and Stacked PR starts a plain run until the device has updated.`,
  },
  {
    id: `2026-10-01-one-run`,
    date: `2026-10-01`,
    title: `One kind of run`,
    summary: `Workflows are gone: a run plans and fans out its own work. Batches, stacked pull requests and the Related work badge keep working.`,
    body: `- **Runs**: workflows are removed. A run splits its own work with subagents and starts further runs for the follow-ups it files, each on its own pull request.
- **Batches**: starting several issues as one batch run with one combined pull request works as before.
- **Dependent work**: a pull request can still be based on another one. Merge the first one first: its merge moves the ones built on it to the default branch.
- **Reviews**: one flat list of open pull requests. The Workflows group is gone.
- **Blocked issues**: starting a blocked issue asks Cancel, Start anyway or Stacked PR. A stacked start builds the whole line bottom-up: the lowest issue without a pull request starts first, and each run starts the next one on top of its own.
- **Header**: the Related work badge stays (blockers, batch, stack). A batch run's title also lists its issues.
- **Merging**: Merge on a stacked pull request asks Merge stack or Merge this pull request, and lands the stack bottom-up.
- **MCP**: the \`exponential_workflows_*\` tools and \`stackOnIssueId\` are gone. \`exponential_pr_open\` takes \`base\`, and \`exponential_pr_merge\` merges \`issueIds\` in the given order or a stack with \`mergeStack\`.
- **Older apps**: older apps keep working and show an empty Workflows page.`,
  },
  {
    id: `2026-10-01-release-train`,
    date: `2026-10-01`,
    title: `Triggers, accounts and connections, tightened`,
    summary: `Fixes on top of today's changes: trigger switches that no longer undo each other, older apps that keep editing their automations, and steadier account picks, retries and desktop connections.`,
    body: `- **Triggers**: two quick changes to an action's triggers no longer undo each other on web, desktop, iOS and Android, and an action that came out of the move with more than ten triggers stays editable.
- **Older apps**: an app from before the triggers release still pauses, edits, creates and deletes automations, and its Set as default on an account answers instead of failing.
- **Accounts**: a run started without an account skips a last used login that is signed out. A desktop app or CLI that had a default account keeps it as its last used login when it updates.
- **API errors**: the automatic retry stops after three failed attempts, even when each attempt got a few words out first.
- **Desktop connection**: slow requests no longer make the app rebuild its connection, apps do not all reconnect in the same second, and after wake the new connection is in place before sync restarts.
- **Phone tabs**: on Android the keyboard closes when you change the tab, and on iOS Stop and Resume stay correct after swiping between Run and Changes, the issue page runs to the screen edge again and Properties opens on the first tap.
- **Desktop**: the list beside an open issue or run is wider and its edge can be dragged, the run dialog of an action fits its content, and the compaction bar is smaller.
- **Stacks and batches**: one quiet badge in the header opens Related work with what blocks the issue, what shares its pull request and its stack. Closed rows are dimmed on desktop too.`,
  },
  {
    id: `2026-10-01-action-triggers`,
    date: `2026-10-01`,
    title: `Actions have triggers`,
    summary: `Automations are now triggers on the action they run: one Actions list, and each action is a page with its prompt, its triggers and its runs.`,
    body: `- **Triggers**: a schedule or an event that starts an action now lives on that action. Your automations became triggers on their action and keep firing on the same device, with the same account, model and effort.
- **Action page**: opening an action shows its prompt, its triggers and its runs, as sections of one page on desktop and as tabs on a phone. The Automations page and tab are gone.
- **Actions list**: a clock marks an action with a schedule, a bolt one that an event starts. The mark is dimmed while that trigger is paused.
- **Runs**: an action lists every run of it, the triggered ones marked. It replaces Recent automated runs.
- **Tidy up**: a team that had scheduled Tidy up now owns it as an action with the same prompt, free to edit.
- **MCP**: \`exponential_actions_update\` takes \`triggers\`. The \`exponential_automations_*\` tools are gone.
- **Older apps**: apps from before this release keep firing their triggers and still pause, edit and delete them as automations.`,
  },
  {
    id: `2026-10-01-last-used-account`,
    date: `2026-10-01`,
    title: `Last used account`,
    summary: `There is no default account any more: every start picks the account you last used on that device.`,
    body: `- **Last used**: the composer on every client starts on the account you last started or switched a run on, per device, and a run that names no account (an automation without a pinned account, a CLI or MCP start) runs on it too.
- **Removed**: the Default account row in Device settings and Settings > Agents, and Set as default in a device's account menu.
- **Unattended runs**: automations, workflows, agent-started runs and automatic account rotation never change it.`,
  },
  {
    id: `2026-10-01-runs-recover`,
    date: `2026-10-01`,
    title: `Runs recover from API errors and dead connections`,
    summary: `A run whose turn died on an API error retries by itself, a child run that switches accounts is never resumed twice, and the desktop app drops a dead server connection instead of showing cached data for minutes.`,
    body: `- **API errors**: when a turn stops on an API outage, a timeout or a dropped connection, the run sends its own "continue" after 30 seconds, then 2 and 10 minutes, and says in the transcript that the retry was automatic. Three failures in a row stop the retries, and Stop cancels a pending one.
- **Accounts**: a new run counts the runs already live on each account, so two runs started close together go to different accounts instead of sharing one usage window. A run you start on a named account stays on it. The rate-limit banner says the limit is per account on web, desktop, iOS and Android.
- **Child runs**: a child run that its machine moves to another account tells its parent that it resumes itself and under which new id, instead of "ended without a report". Resuming a run that is already live again under another id is refused and names that run.
- **Desktop connection**: the desktop app and the CLI detect a dead server connection within seconds, rebuild their connection after repeated failures, on wake and on Retry, and log the cause of a failed request.`,
  },
  {
    id: `2026-09-30-phone-face-pager`,
    date: `2026-09-30`,
    title: `Phone tabs follow your finger`,
    summary: `Issue, Run, Changes and Results on the phone drag like native tabs on web, iOS and Android, and the Changes tab shows the diff counts.`,
    body: `- **Dragging**: the Issue, Run, Changes and Results faces of the phone's Work screen move with your finger and settle on the neighbour, as a native pager on iOS and Android and as a slide on web. Tapping a tab animates the same way. Before, the face switched only after the swipe ended.
- **Changes counts**: the Changes tab reads the diff's added and removed line counts, as the desktop app does, once the run's diff or the pull request's files are known.
- **Styleguide**: the face strip has its own entry, Work face tabs, so every client draws the same control.`,
  },
  {
    id: `2026-09-30-api-errors`,
    date: `2026-09-30`,
    title: `API errors are not rate limits`,
    summary: `An API outage or dropped connection inside a run shows as a warning line in the transcript instead of a rate limit and never switches the account; the banners under the transcript sit in the reading column.`,
    body: `- **API errors**: when the agent's API times out, drops the connection or rejects a request, the run shows the error as a warning line where it happened. It no longer reads as a rate limit, no longer marks the run blocked and no longer resumes it on another account.
- **Banners**: the rate-limit, paused, connection-lost and compaction banners under the transcript sit in the same centered column as the transcript rows on web, desktop, iPad and Android tablets.`,
  },
  {
    id: `2026-09-30-release-train`,
    date: `2026-09-30`,
    title: `Release train 2026-09-30`,
    summary: `Runs report on Results and notifications open them, tall screenshots and markdown attachments preview in-app, one stacking toast everywhere, yolo mode, a Tidy up action, editable pull request descriptions, and honest session tools for agents.`,
    body: `- **Results**: a run's close-out report sits beside its screenshots on the issue's Results, visible to every member, and a notification an agent sends can open it directly. Runs publish screenshots of their visible changes by default. A tall screenshot shows a framed tile and opens a scrolling viewer; Android pinches to zoom.
- **Markdown attachments**: .md files open in an in-app preview on the desktop app, iPhone and Android, with Download beside it.
- **Toasts**: one stacking toast on every platform, bottom-right on a pointer and top-centre on touch, tap to expand, swipe to dismiss. Alerts that only informed became toasts; destructive actions still confirm.
- **Yolo mode**: an owner switch under Settings › General. A pull request an agent opens merges at once, a follow-up tree merges root first once every run in it is done, and Reviews leaves the navigation unless a merge failed.
- **Tidy up**: a built-in action for non-destructive board cleanup (duplicates, labels, relations), the one builtin an automation can run, with matching icons for stacks, batches and workflows.
- **Pull requests**: agents update a pull request's title or description with exponential_pr_update, and Reviews shows the description with Edit while it is open. A merge that GitHub answered with a server error after landing reads as merged, and an issue moved across boards mid-run still resolves.
- **Session tools**: a failed remote start names its reason, a message reports whether the agent consumed it, queued messages reach the agent together, and a run you stop keeps its uncommitted work as a WIP commit on its branch.
- **Fixes**: a signed-out default agent login no longer blocks a signed-in named profile, MCP credentials reach only the run that picked them, an invite to a still referenced placeholder binds and merges on accept, a sub-issue composed with an attachment leaves no draft behind, the desktop app's Files and Source Control no longer flash "No repository linked" on cold start, stacked issue chips draw as outlines, and the web onboarding wizard shows who is signed in with a Sign out.`,
  },
  {
    id: `2026-09-30-phone-work-tabs`,
    date: `2026-09-30`,
    title: `Issue, Run, Changes and Results are tabs on the phone`,
    summary: `The phone's Work screen shows its faces as swipeable tabs in the header, with Merge beside them while the pull request is open, on web, iOS and Android.`,
    body: `- **Tabs**: Issue, Run, Changes and Results sit in one segmented strip inside the header, under the title, the same control as the Inbox strip, listing only the faces the issue has. Tap one or swipe the body left or right to move between them. The bottom-right switcher circle is gone.
- **Runs**: with several runs on an issue the strip reads Runs, and the run menu opens from it.
- **Merge beside the tabs**: while the pull request is open, the Merge button sits next to the tabs on every face, so a run can be merged without leaving it. It left the properties card and the Changes bar.
- **Bars**: the Issue face keeps Properties, Comment and Start coding; Changes keeps the file list; the Run face offers Start coding once a run has ended for good; Results has no bar.`,
  },
  {
    id: `2026-09-30-sign-in-methods`,
    date: `2026-09-30`,
    title: `Sign-in methods and a changeable email`,
    summary: `Settings › Account lists every way into your account: change your email with a code, link or unlink Google, Apple and OIDC logins, and manage passkeys, on web, desktop, iOS and Android.`,
    body: `- **One primary email**: it starts as the address you registered with (the Google or Apple address for those sign-ups) and Change under Settings › Account swaps it for any other after a code sent to the new address. Sign-in codes, notifications and new mentions use it from then on; earlier @mentions keep the address they were written with.
- **Sign-in methods**: Google, Apple and every OIDC provider your instance offers appear with Link or Unlink, a password row shows while one is set, and passkeys sit right below (moved back from Security, which keeps the API keys). Every method is optional, but the last way in can never be removed.
- **Natives**: the same list on the desktop app, iPhone and Android. Linking runs through the browser as sign-in does and returns to the app; passkeys are still added from the web.
- **Admins**: an email change never grants admin. INITIAL_ADMIN_EMAILS keeps promoting only the address an account registered and verified with.`,
  },
  {
    id: `2026-09-29-stack-merge-asks`,
    date: `2026-09-29`,
    title: `Merging a stacked pull request asks first`,
    summary: `Merge on a pull request that belongs to a stack asks whether to merge the whole stack or this pull request only, on every client.`,
    body: `- **Stacked pull requests**: the Merge button on the Changes face, the issue header and the run view asks first when the pull request is part of a stack with other open members. Merge stack lands every open pull request bottom-up; Merge this pull request lands it and the open ones below it, while the ones above stay open on the base branch. A pull request whose stack has nothing else open merges as before.
- **Agents**: the result of exponential_pr_merge on a stack member names the pull requests it landed below and the ones it left open, and never lists an already merged one.`,
  },
  {
    id: `2026-09-29-release-train-evening`,
    date: `2026-09-29`,
    title: `Release train 2026-09-29, evening`,
    summary: `Team MCP servers with one connect per member, invite links that survive the sign-in detour, chat runs named by Claude again, agent logins that sign out, and a desktop app whose Files and Source Control follow the active repository.`,
    body: `- **MCP servers**: one list per team. Every member connects their own account once (Connect for OAuth, Set key for an API key) and the server keeps the credential encrypted, so every run on every machine, remote starts and automations use it; unconnected servers are skipped, never block a start. Owners add a server from a catalog or a pasted URL, the technical fields sit behind Advanced, and the per-device server lists are gone.
- **Invites**: an invite link opened before signing in survives the detour: a cancelled or refused provider sign-in returns to the login page with the invite, a visitor who is already signed in goes straight on, and the invite accepts itself once you are back. Deleting a team also removes the invited placeholders it leaves behind.
- **Agent accounts**: every agent login under a machine offers Sign out in its "..." menu on every client, and the machine's own login can be removed too.
- **Chat runs**: a chat run gets its name from Claude again.
- **Desktop app**: Files and Source Control follow the repository you pick, the + shell opens in that repository, the edited-files card rows run edge to edge with a cleaner diff box, and Linux windows paint opaque instead of showing unblurred transparency on Wayland.`,
  },
  {
    id: `2026-09-29-account-sign-out`,
    date: `2026-09-29`,
    title: `Sign agent accounts out`,
    summary: `Every agent login under a device has a Sign out entry in its menu, and the machine's own login can be removed too.`,
    body: `- **Devices**: every agent login listed under a machine offers Sign out in its "..." menu, on the web, in the desktop app and on iOS and Android. The machine's own login (the one the CLI in your terminal uses) can now be removed as well: it is signed out there and hidden until it signs in again. Removing never touches the account itself. Update the desktop app or CLI on the machine to pick this up.`,
  },
  {
    id: `2026-09-29-release-train`,
    date: `2026-09-29`,
    title: `Release train 2026-09-29`,
    summary: `Start coding is always on an issue with a "Ready to code?" checklist that fixes what is missing, sub-issues and relations get their own bands, sign-up asks for your name, the CLI adds devices and sessions commands, and a new machine installs with one command.`,
    body: `- **Start coding**: every issue shows Start coding on every client. When something is missing (GitHub, the board's repository, an online machine) it opens a "Ready to code?" checklist with one fix per step, including picking the repository right there; the bulk bar, the Agent composer and Getting started use the same checklist.
- **Issues**: a sub-issue names its parent above the title, sub-issues sit in their own band with a progress ring and a +, and every other relation folds into its own band. The stack, batch and runs badge shows on every face of a piece of work.
- **Sign-up**: signing up with an email code asks for your name instead of guessing it from the address.
- **Devices**: Add device shows an install command carrying a one-time token, so a new machine signs in, installs the daemon and turns on auto-update with one command. The CLI adds \`exponential devices\` and \`exponential sessions\` (list, show, log, message, kill) and starts runs on another machine with \`--device\`.
- **Desktop app and CLI**: fetches and pushes that stall stop and clean up after themselves instead of hanging, account rotation probes each agent once per beat and keeps an account you picked, and workflow node tooltips always say what the node is.
- **Self-hosting**: this release removes server support for iOS below 0.14.45, Android below 0.14.46 and desktop or CLI below 0.14.54. Set \`CLIENT_MIN_VERSION_*\` to those versions before upgrading (see \`selfhost/.env.example\`).`,
  },
  {
    id: `2026-09-28-release-train`,
    date: `2026-09-28`,
    title: `Release train 2026-09-28`,
    summary: `Plan-mode claude runs use their tools again, a run on an empty repository starts instead of hanging, the Recent runs panel has a back row, and phones wait for their issues instead of flashing an empty board.`,
    body: `- **Agent runs**: a claude run in plan mode no longer falls into the auto-mode classifier that refused every tool call, because the desktop app and the CLI pin auto mode off for every run they launch (update the machine to pick it up). A run on an empty repository creates its first commit and starts instead of hanging.
- **Agent page**: the Recent runs panel on the web and in the desktop app wears the back row every side panel does, and the history button hides while the panel is up.
- **Phones**: after a fresh sign-in or a full resync a board shows a spinner until its issues arrive, instead of flashing "No issues yet" and the getting-started checklist, and the iPhone waits for its boards the same way.`,
  },
  {
    id: `2026-09-26-release-train-evening`,
    date: `2026-09-26`,
    title: `Release train 2026-09-26, evening`,
    summary: `One merge control per pull request row, a workflow's event log under its graph, a red dot for a run waiting on you, a refusal to start an issue twice, and a desktop app that logs and keeps its heartbeat.`,
    body: `- **Reviews**: every pull request row carries exactly one control on every client: Merge for a plain pull request, Merge stack at the bottom of a stack, and a node's pull request of a running or paused workflow says it merges through the workflow. The server refuses to merge such a node's pull request by hand.
- **Workflows**: a workflow whose final pull request was closed offers Open final PR on every client, the event log sits under the graph and a picked node shows only its own events, a review verdict and a skipped node write their own lines, and a review run started by hand nests under its node.
- **Agent runs**: a run waiting on your answer wears a red dot, a workflow run on another account says which one, and a repeated failure logs once per distinct cause.
- **Starting a run**: starting an issue or a batch that already has a live run says so instead of starting a second one, and an agent that asked for a run gets an error instead of a silent nothing. Unlinking the last blocker of a node that has not started makes it a proposal instead of a ready root.
- **Phones**: the Run face scrolls to its newest rows again.
- **Desktop app**: the heartbeat never stops silently, a run keeps its busy spinner while background agents work, an image seed posts one user message, a run started by an agent or a workflow lands in the sidebar instead of taking the screen, the sidebar scrollbars are slim and stay beside the rows, and the app writes a rotating log file next to its data.`,
  },
  {
    id: `2026-09-26-release-train`,
    date: `2026-09-26`,
    title: `Release train 2026-09-26`,
    summary: `The workflow page is rebuilt around its nodes, agent runs group under their workflow node, the blocks rail is dots with a hover graph, accounts rotate on their own, and the desktop app keeps its engine state in its own store.`,
    body: `- **Workflows**: a chip strip along the top picks a node, and each node opens into Issue, Run, Changes and Results. A question the planner asks shows in a banner with an Answer for the owner, Pause and Dismiss sit in the overflow, the decisions log lists every answer, and the page keeps its face as you step through nodes. No workflow waits for a person to approve a node any more: an agent review gates it, and the planner asks its questions before a run starts.
- **Final pull request**: a workflow's final pull request is its own row under Reviews on every client, with Merge and Fix conflicts. A closed final pull request reopens once, and a workflow whose nodes all skipped cancels itself.
- **Agent runs**: the running list, the recent sheet and the automations log group a workflow's runs under their node with a status dot and a caption, review runs carry their titles, a run waiting on you wears a dot, and every run says which account it runs on. A workflow's event log lists what the engine decided, one short line each.
- **Accounts**: with account rotation on (the machine's toggle, on by default), every claude launch picks the signed-in account with the most headroom, and a run that hits its limit resumes on another account on its own.
- **Issue lists**: the blocks rail on the web and in the desktop app shows dots only, and hovering one opens the mini-graph, drawn on one geometry on every client. Phones keep the badge, and its graph draws on the same grid.
- **Work header**: a stacked or batch run's badge is the front issue's chip with a count.
- **Editor**: typing \`---\` inserts a separator at once, and Escape closes the @, # and : menus inside a dialog.
- **Activity**: estimate changes fold like every other field edit.
- **Desktop app**: the workflow engine keeps its state in its own device store instead of settings.json, every writer to settings.json takes the lock, and a torn read never re-mints the device id.`,
  },
  {
    id: `2026-09-25-release-train`,
    date: `2026-09-25`,
    title: `Release train 2026-09-25`,
    summary: `One picker for every property on every client, the composer opens as a dialog, agent runs group by workflow and stack, workflow screens take their models from the machine, and issue lists select in bulk.`,
    body: `- **Pickers**: status, assignee, labels, priority, board, issue, action, machine, account and icon all open the same picker on every client: a popover at the control on the web and the desktop app, a searchable sheet of plain rows on phones, with several picks shown as a highlight instead of a circle. Keyboard navigation of the assignee picker works from the first row, and Unassigned is searchable.
- **Start a run**: on the web and the desktop app the composer opens as a dialog from an issue, a play button or an action, and stays open while a start is pending on the machine; a subjectless chat still opens the Agent page.
- **Agent runs**: the running list nests a workflow's runs under one row that opens the workflow and a stack's runs under one row, each folded away by its chevron.
- **Workflows**: the workflow screen drops its settings block; a new workflow takes its model pair from the runner machine's Workflow settings (a model for leaves and subagents, a strong model for the contract, the integration, high-risk nodes and every review), a node reads its own state, and the final pull request merges from the screen. A resumed reviewer stays the node's reviewer, is never spawned twice, and a refused verdict says what to do next.
- **Issue lists**: rows select in bulk with a floating action bar on the board and beside an issue, and the due-date column collapses when no issue in the list has a due date. Ctrl-click opens the issue on Windows and Linux again.
- **Machine settings**: the sheet is organised into pages, with a new Workflow settings page, and the API key section says what revoking a device's key does: it disconnects the device's coding runs, the device stays signed in.
- **Work header**: the stack, batch and runs badge stands as tall as the controls beside it, the runs badge wears the workflow glyph, and the web shows it too.
- **Teams**: the running list follows the active team, and the team switcher wears a dot when another team has one of your live runs (amber when it needs input).
- **Settings lists and members**: every settings list on the web and in the desktop app follows one rule, the Linear import wizard is shorter and groups statuses across teams, and a roster member nobody has invited yet reads "Not invited" with a first Send invite, on every client.
- **Settings**: shorter section copy on the web and in the desktop app.`,
  },
  {
    id: `2026-09-25-work-header-badge`,
    date: `2026-09-25`,
    title: `The work header badge`,
    summary: `The stack, batch and runs badge in the work header stands as tall as the controls beside it, the runs badge wears the workflow glyph, and the web shows it too.`,
    body: `- **One height**: the badge that says what a piece of work is part of (a stacked pull request, a batch, the runs around this one) now stands at the face toggle's height beside Stop, Resume and Merge, on the web and in the desktop app, instead of a small chip next to tall controls.
- **Runs badge**: on the Run face of a run that started or was started by other runs, the badge wears the workflow glyph instead of the robot, and the web shows it where only the desktop app did.
- **Styleguide**: the badge and its popover have their own entry, with the glyph per relation and the rung it stands at.`,
  },
  {
    id: `2026-09-25-issue-context-menu`,
    date: `2026-09-25`,
    title: `One issue context menu`,
    summary: `The issue context menu opens from every list, the sidebar and issue chips, no longer closes on its own, takes the estimate, and every web menu is tighter.`,
    body: `- **Everywhere**: a right-click (or a long-press on a phone) opens the issue menu on a board row, the sidebar list beside an issue, a reviews row and any issue chip, with the same items in the same order.
- **Stays open**: the menu no longer fires the item under the cursor when the right button is released a few pixels into it, which is what made it open and close in one go.
- **Estimate**: the menu sets the estimate on the team's scale, beside status, assignee, priority, labels and due date.
- **Menu density**: menus on the web at desktop widths use tighter rows, matching the desktop app's rhythm at the web's text size; phones keep their touch-sized rows. The values are shared design tokens, shown in the styleguide with the issue context menu as its own entry.`,
  },
  {
    id: `2026-09-24-release-train`,
    date: `2026-09-24`,
    title: `Release train 2026-09-24`,
    summary: `The usage popover shows what fills a run's context, owners add a team prompt to every run, machines update their agent CLIs remotely, and fixes for invited members and the Linear import.`,
    body: `- **Context window**: the usage popover shows a segmented bar of what fills a run's context, with a legend per segment (base, tools, playbook, team prompt, project instructions, task) on every client, and the account switch says why a switch is refused right where the control is.
- **Team prompt**: owners write a prompt in Settings, General that every run on every member's machine carries in its system prompt, on the web and in the desktop app.
- **Machines**: the machine settings update the Claude and Codex CLIs remotely and show each login's version, on the web and in the desktop app.
- **Sidebar**: one look for the sidebar sections on the web and the desktop app, with the What's new card floating above the footer.
- **Workflows**: the node strip reuses the work face toggle, and the MCP workflows update takes the runner machine so an agent can bind it.
- **Invited members**: an invite can no longer seat another team's invited member or move their address, an existing member who opens a colleague's invite link is not merged into it, invited members count once against the seats, signing in with Google, Apple or an identity provider claims the invite, and the invite page welcomes the person instead of calling the link used.
- **Linear import**: cancelling holds against a finishing discovery, attachments stream with a size cap and a timeout, bundle attachments are checked against private addresses, duplicates keep their target, and finished imports drop their snapshot after a week.`,
  },
  {
    id: `2026-09-23-linear-import`,
    date: `2026-09-23`,
    title: `Import from Linear`,
    summary: `Bring a Linear workspace into a team from Settings, with its issues, comments, images, labels, statuses, relations and estimates, keeping identifiers and dates.`,
    body: `- **Import from Linear**: a new owner-only Settings section connects to Linear with a personal API key, previews what it found, lets you map teams to boards, statuses onto yours, labels and members, dry-runs the plan and then imports. Issues keep their identifiers, timestamps, priorities, assignees and comments; inline images are rehosted; activity history is optional.
- **Relations come along**: sub-issues, blocking, duplicate and related links are recreated between imported issues.
- **Members before they sign in**: an email invite puts the person on the team at once, with their name, so issues and comments can be theirs before they ever sign in; when they do, everything carries over. The Linear import invites a workspace's members straight from its member mapping, and the Members settings show who has not joined yet, with a way to resend the invite.
- **Archived issues**: an option puts a source's archived issues on a separate board per team, archived once the import is through, or leaves them out.
- **Estimates**: a team setting picks an estimate scale (exponential, fibonacci, linear or t-shirt sizes), off by default. With one on, issues take an estimate from their properties row on every client, over the API and the agent tools; a Linear import brings its estimates and switches the matching scale on.
- **Settings**: a new Issues section holds the estimate scale and the pull request automation, with Labels and Statuses as its sub-pages, on the web and in the desktop app alike.
- **Resumable and repeatable**: an import that stops resumes where it left off, and running it again adds nothing twice.
- **Bundles**: the same importer accepts a provider-neutral bundle over the API, so other trackers can follow without a new code path.`,
  },
  {
    id: `2026-09-23-release-train`,
    date: `2026-09-23`,
    title: `Release train 2026-09-23`,
    summary: `Automations pick an account, the issue list shows its blocking arrows as a rail, and a round of fixes for the desktop app and the CLI.`,
    body: `- **Automations**: the editor picks an account on the bound machine, with its brand mark and email, instead of an agent alone, on every client. A machine switch re-seeds the pick from the new machine.
- **Blocking arrows**: on wide screens the issue list draws its blocks relations as a rail at the right edge, with a dot per node at rest, the arrows on hover or keyboard focus, and the mini graph on click. Phones keep the badge.
- **Tree lines**: nested issues draw a tighter corner and one unbroken vertical where a later sibling follows, on every client.
- **Desktop and CLI**: a workflow node keeps its identity across an account switch or a resume, the remote sign-in dialog takes the code from the browser again, and the Agent entry no longer duplicates the Running section's dot.
- **MCP**: merging a plain pull request based on your default branch no longer reports it as a stacked merge.`,
  },
  {
    id: `2026-09-22-release-train`,
    date: `2026-09-22`,
    title: `Release train 2026-09-22`,
    summary: `One account picker with live limits, a calmer issue activity, MCP servers per machine, and workflows that are always reviewed by an agent.`,
    body: `- **Accounts**: the composer has one account picker across Claude and Codex with each login's limits inline, a default account per machine, and every login is named by its email, signed out ones included.
- **Activity**: an issue's activity folds quick back and forth edits into their net change, and Show all brings every event back.
- **Runs**: tool calls to Exponential show the issues, runs and pull requests they touched as chips with a preview, resumed runs sit behind one run menu, the GitHub button lives on Changes, and phones show the changed line counts.
- **Search**: open work ranks above done work, the same way on every client and over MCP.
- **MCP servers per machine**: a machine can carry its own MCP servers, picked up from your Claude and Codex config in the desktop app or the CLI, and they ride every run there. Entries that carry a secret are never imported.
- **MCP tools**: agents can list an issue's attachments, upload large files through a signed link, and compact their own session.
- **Workflows**: every node is reviewed by an agent before it lands, the review gate setting is gone, and a pull request merged outside the workflow lands where its code actually is.
- **Fixes**: the link field in the create issue dialog takes focus again, uploaded files no longer show zero bytes, markdown attachments preview in the app, and the comment edit button has its icon back.`,
  },
  {
    id: `2026-09-21-release-train`,
    date: `2026-09-21`,
    title: `Release train 2026-09-21`,
    summary: `A clearer workflow graph with live-run markers, a model per workflow phase, and a workflow that no longer stalls on a merge made outside of it.`,
    body: `- **Workflow graph**: nodes are circles in their state's ring, edges gather into one bus between the waves, a node whose run is live wears that run's own dot, and a Running now strip opens each live run in one tap on every client.
- **A model per phase**: a workflow runs its contract, integration and high risk nodes on their own models; new workflows start on the shipped split, and an edit from a phone or an older app keeps the picks.
- **Workflows that keep moving**: a node whose pull request was merged outside the workflow lands instead of blocking it, also while its run is still open, a failed start is retried once and then waits for you, and git network calls run under a deadline. Node budgets and the paused node state are gone.
- **Self-hosting**: the published image sends its security headers by default, without pinning your sibling subdomains to https and with room for your identity provider's avatars.
- **Android**: the Drafts tab shows again on Inbox and My Issues, also on devices that had already lost it.`,
  },
  {
    id: `2026-09-19-release-train`,
    date: `2026-09-19`,
    title: `Release train 2026-09-19`,
    summary: `Workflows ship on every client, the phone tab bar keeps its Agents and New issue buttons, and a round of fixes from the release review.`,
    body: `- **Workflows**: plan a set of backlog issues as one dependency graph, let a device run them in parallel with a merge train and a review gate, and follow it from the web, the desktop app, iOS and Android.
- **Phones**: the tab bar shows the Agents and New issue buttons on every tab, the Agent page keeps past runs behind a history button, and the board switcher lists teams and boards only.
- **Review fixes**: a workflow dependent can no longer be merged into your default branch behind the final pull request, a node's approval is bound to the reviewer run and the commit it reviewed, the metrics beat is recorded again, a skipped node's issue no longer moves to done with the final pull request, and a stacked start refuses a blocking cycle that runs through a closed issue.
- **Cleanup**: batch runs are named from their stored issue list on every client (older runs were backfilled), the staleness sweep only deletes runs whose machine is gone, and retired external-agent run records are dropped when the desktop app or CLI loads them.`,
  },
  {
    id: `2026-09-19-workflows-review-gate`,
    date: `2026-09-19`,
    title: `Workflows review themselves, grow while they run, and keep to a budget`,
    summary: `An agent review gate backed by real checks, follow-up issues that join a running workflow, per-node budgets and a metrics section.`,
    body: `- **Agent review**: with the Agent review gate every pull request of a workflow is reviewed by a separate run that never sees the author's reasoning. It reads the issue and the diff, runs the tests, and says what is wrong and where. An approval counts only when the checks it ran passed; otherwise it is advice and you still approve. High risk nodes get an adversarial reviewer on a different model. After three rounds without agreement the node waits for you, and the contract always does.
- **Workflows that grow**: a follow-up issue a run files and links behind its own work joins the running workflow by itself. One that would change what existing nodes wait for shows up dashed as a proposal you admit or dismiss.
- **Budgets**: give a node a limit in minutes or tokens. A run that goes over is paused, you get a notification, and Retry picks it up again.
- **Metrics**: every started workflow shows how deep its critical path is for its size, how many merge-ins a contract change caused, how often runs escalated and how many of those were duplicates, the minutes it waited for you, and how many defects the checks found compared to the agent review.`,
  },
  {
    id: `2026-09-19-workflows-speculative`,
    date: `2026-09-19`,
    title: `Workflows start dependents early and keep them in step`,
    summary: `Dependent runs start as soon as their blockers publish a contract, upstream changes are merged in automatically, and colliding siblings are put in order.`,
    body: `- **Start on contract**: with the default start mode a node pushes its contract first (types, stubs and tests) and announces it; everything that depends on it starts right away instead of waiting for the whole pull request. On PR open and When landed stay available as the careful settings.
- **Branches shaped like the graph**: a node with one open blocker builds on that blocker's branch, a node with several builds on a merge of them that the engine prepares, so every pull request shows only its own work.
- **Upstream moved**: when a blocker pushes again, its dependents are told between turns to merge the change in, with a short note of what changed. Nothing is ever rebased or force-pushed, and a real conflict has exactly one owner.
- **Collisions become order**: when two parallel nodes touch the same code, the later one merges the other in first and the graph shows a dashed edge between them.
- **Edges tell you more**: dashed means a dependent started early, red means upstream moved and the dependent is catching up, green means landed.
- **Landing**: pull requests still land strictly in dependency order, and a dependent whose last blocker landed moves its pull request onto the workflow branch by itself.
- **Asking upstream**: a run can ask the run it builds on to change what it handed over; a disagreement about an interface always comes to you.`,
  },
  {
    id: `2026-09-19-workflows-run`,
    date: `2026-09-19`,
    title: `Workflows run: parallel coding runs with a merge train`,
    summary: `Start a planned workflow and your device runs its issues in parallel, lands reviewed pull requests in order and opens one final pull request with the whole diff.`,
    body: `- **Start a workflow**: a draft with a runner device and no loop can be started. The device's engine, not an agent, starts every unblocked issue as its own coding run (up to your max parallel), and starts the next ones as their blockers land. Pause, resume and cancel are on the workflow; cancelling ends its runs and deletes its one branch, and nothing reached your default branch.
- **Merge train**: pull requests land into the workflow's own branch in order. The contract always waits for a person, and with a review gate every node does: open the node and choose Approve and land. A pull request that no longer merges is sent back to its run to merge the branch in, never rebased and never force-pushed.
- **Final pull request**: once everything landed, one pull request from the workflow's branch to your default branch carries the whole diff, lists every node and names a few at random to audit in full. Your issues move to done when that pull request merges, not before.
- **When a run needs you**: a node that waits for an answer or hit a rate limit turns amber, the only amber state, and resumes on its own after a reset. A run's question must come with a proposal you can answer with yes or no, the same question is asked once per workflow, and every decision is kept and given to the runs that start later.
- **Stuck nodes**: a node whose run ended without a pull request is retried once, then marked failed with Retry and Skip.`,
  },
  {
    id: `2026-09-19-workflows-drafts`,
    date: `2026-09-19`,
    title: `Workflows: plan a set of issues as one parallel run`,
    summary: `Select backlog issues, create a workflow, and see them as a dependency graph your agent can plan; plus a subagent model option for every Claude run.`,
    body: `- **Workflows**: a new Workflows entry (on phones: a button on the Agent page) lists your team's workflows in Running, Draft and Done. A workflow is a set of backlog issues of one repository drawn as a graph: what blocks what runs left to right in waves, a parent with its sub-issues is one stacked card, and a loop shows in red with the issues named.
- **Create workflow**: the Start coding button of a selection is now a menu: Start as batch, Start as stack, or Create workflow.
- **Plan**: the Plan button lets your agent shape a draft. It files one contract issue everything builds against, keeps your issues as parallel leaves, adds an integration issue at the end, and marks risk and the files each issue will touch.
- **How it runs**: each draft keeps its runner device, agent, model, effort, account, how many runs may go at once, the review gate and when dependents start. Running a workflow arrives with the next update.
- **Subagent model**: every Claude run can now pick the model its subagents use, next to Model and Effort, and the choice is remembered per device.`,
  },
  {
    id: `2026-09-19-relations-in-lists`,
    date: `2026-09-19`,
    title: `Sub-issues and blockers show in every issue list`,
    summary: `Sub-issues nest under their parent, a badge counts what blocks an issue and opens the dependency graph, a blocked start shows the whole chain, and a run that hits a rate limit notifies you.`,
    body: `- **Sub-issues in lists**: on every client a sub-issue sits under its parent on a connector line, in the board list, My Issues and the list beside an open issue. The parent decides the group and the position, so a finished sub-issue stays with its open parent.
- **Blockers at a glance**: a row that is blocked, or that blocks other open work, carries one small badge with the counts. Opening it draws the dependency graph: what has to land first on the left, what waits on the right, a cycle in red. The badge on an issue's header shows the same graph.
- **No more cycles**: linking issues as blocking or as parent and sub-issue is refused when it would close a loop of any length, and the message spells the loop out.
- **Blocked starts**: starting a blocked issue shows the whole chain instead of the direct blockers only, a batch asks too when something outside it is in the way, and when a stacked PR is not possible the button stays visible and says why. Resuming a run never asks.
- **Rate limit alerts**: when any of your coding runs hits a rate limit you get a push and an inbox row that opens the run. Turn it off under notification settings, Blocked runs.`,
  },
  {
    id: `2026-09-19-running-in-the-sidebar`,
    date: `2026-09-19`,
    title: `Running runs live in the sidebar again`,
    summary: `Live runs sit in a Running section of the sidebar with their agent's mark, the Agent page is a clean composer with Recent behind a history button, nested lists draw a connector, and a compacting run no longer swallows a queued message.`,
    body: `- **Running in the sidebar**: on the web and the desktop app your live runs list under the boards in a Running section, each with the Claude or Codex mark, a yellow badge when the agent needs input, the issue number and title, and the host device's icon on the right (hover it for the name); the compact rail shows only the marks. A live run no longer opens a top tab: it highlights in the sidebar, an issue tab you already had stays and highlights with it, and a run that ends by merging its PR closes its tab.
- **A clean Agent page**: the composer stands alone; the history button in the top left slides in the Recent runs as a plain list. On phones the same button sits top right in the header and opens a Recent sheet; Recent is never folded anywhere anymore.
- **Nested lists**: child runs and stacked pull requests hang off their parent on a connector line on every client, in the sidebar, the Agent page, Reviews and the run's stack overlay.
- **Plan cards**: a plan the agent wrote to a file shows in full on every client again instead of just "Ready to code?".
- **Account switch**: after switching a run's account the agent picks its work back up on its own, and iOS and Android stay on the run instead of dropping to the list.
- **Compaction**: a message sent while the agent compacts its context is delivered once the compaction ends, even when the end never announces itself.
- **Usage**: a login's usage refreshes once a window has reset, at least every six hours, and a refresh after a reset fetches fresh numbers instead of the pinned reading.
- **Edits stick**: leaving an issue right after typing its title (desktop) or description (web) and coming straight back shows what you typed, never the old text.
- **Phones**: the chat and New issue split button shows on every tab, and Android names a stacked run's issues from the same data the stack is built from.`,
  },
  {
    id: `2026-09-18-release-train`,
    date: `2026-09-18`,
    title: `Release train 2026-09-18`,
    summary: `Device icons, the run's task list, one picker everywhere, and a round of fixes from the release review.`,
    body: `- **Device icons**: every machine can carry its own icon, and the board and action picker grows to 96 icons.
- **The run's task list**: the strip under a run leads with the agent's own task list, a background lane keeps its tab while it runs, and calls to Exponential group as "Read 3 issues" instead of a generic tool run.
- **One picker**: every picker on the web opens the same searchable menu, and the keyboard works in every one of them again, including the status, priority, effort, model and device menus and the phone's issue search.
- **Runs**: several runs on one issue fold behind a caret on the Runs tab, an empty task list clears instead of sticking, and a turn that changed no file no longer shows an empty edits card.
- **Phones**: the Work screen's menu sits on the Issue face only, Stop and Resume are plain bar buttons, the face switcher counts the run's changed files and tucks into the composer, and a batch run's issues open in a sheet.
- **Devices**: machines fold to one row each, usage windows say when they reset, and a login can be removed from a machine.
- **Under the hood**: the transcript no longer re-parses every patch per frame on the desktop, iOS and Android, a stray invisible character can no longer leak from the desktop editor into a description, and typing with an IME no longer sends a message mid-composition.`,
  },
  {
    id: `2026-09-18-device-icons`,
    date: `2026-09-18`,
    title: `Device icons and 36 more board icons`,
    summary: `Give each machine its own icon, from a desktop, server or laptop to the Apple, Windows and Linux marks, and pick from 96 icons for boards and actions.`,
    body: `- **Device icons**: the device settings carry an icon picker next to the name, on web, desktop, iOS and Android. Choose a monitor, a server, a laptop or the Apple, Windows or Linux mark; the pick shows on the devices list and in every device picker, for you and for teammates who see a shared server.
- **Defaults stay**: a machine you never touched keeps what it had, the monitor for a desktop app and the server for a CLI daemon.
- **More icons**: the board and action icon picker grows from 60 to 96 icons, with music, camera, gift, store, truck, map, mountain, flame, crown, brain, fingerprint, wallet, smartphone and more.`,
  },
  {
    id: `2026-09-18-component-foundation`,
    date: `2026-09-18`,
    title: `One picker, one search field, one date picker`,
    summary: `Every picker on the web now looks and behaves the same, search fields carry a glyph and a clear button, and the styleguide sorts into Views, Components and Style.`,
    body: `- **One picker**: assignee, board, labels, actions, branches, MCP servers, automation filters and the batch issue picker share a single searchable picker. A picked row shows a trailing check; in a multi-select every row carries the same filled or empty circle the iOS and Android sheets draw, and "Unassign" or "None" is a real row instead of a hidden placeholder value. The issue row's right-click submenus and the bulk bar draw the same rows: the bulk bar now marks what the whole selection already has, and a label on only some of the selected issues shows a circled minus. The status and priority menus, the settings rows (delivery, timezone, transport, the automation schedule), the device, model, repository and account words under the composer, the issue search and the GitHub repository list are the same picker too, so the status you have is checked in its menu on the desktop as well.
- **Search fields**: the Reviews file filter, the emoji search and the issue search sheet are one field with the search glyph inside it and a clear button that appears once you type, the same field iOS and Android already had.
- **Due dates**: the three date pickers on the issue page, the editor chips and the phone properties tray are one calendar popover, and a date never shifts by a day west of Greenwich anymore.
- **Autocomplete**: the @, #, : and / menus under the composers share one keyboard model: arrows wrap, Enter or Tab picks, Cmd or Ctrl plus Enter still sends. The menu that follows the caret inside the description editor is the same surface as the composers' now.
- **Styleguide**: a top bar switches between Views (the screenshots), Components (the live controls, grouped by kind) and Style (colours, shape, type, motion and the icon registry). Each component names which app surfaces still draw it by hand. The description editor's formatting rail and its link field are the same ghost buttons and text field as everywhere else. The composer card, the phone work bar, the work header, the context ring, the agent picker, the brand marks, the emoji picker, the lightbox and the results tiles now live in the shared component package with the rest, so the styleguide renders each one live, and the emoji picker's cells and empty line are the same button and empty state as everywhere else. The small shapes followed: count badges, the fold headers in a run's conversation, the dashed "describe one" nudge on the actions page, the floating circles in the phone bars, the compact sidebar rows, posted images and the "Show more" links are one component each now, so they look and behave identically wherever they turn up.
- **Desktop**: the IDE draws the same set. Text fields wear the field's 12px corner instead of the row's 10. The diff pane's file filter, the emoji, issue and branch searches, the repository lookup and the search dialog are one search field with the glyph inside and a clear circle that appears once you type. The label and board pickers and the MCP server picker are one searchable picker with the same marks as the web and the phones: a trailing check for a single pick, the filled or empty circle for a multi. The run conversation's tool groups, Exponential calls, subagent lanes and workflow agents fold on one header that brightens under the pointer; "Show more" and the edited-files footer are one text button; the rail's Drafts entry carries its count in the same small capsule the web shows. The @, # and : menus in the editors and the composer, and the / menu over the run composer, are one menu now, and it opens above the caret when the window runs out of room below. A run that is working ripples its green dot like the web does; the loading bars on Drafts, Reviews and a support ticket, the bulk-select boxes in the issue list and the rail, and the checklist boxes in a description are the same shapes as on the web.`,
  },
  {
    id: `2026-09-17-release-train`,
    date: `2026-09-17`,
    title: `Release train 2026-09-17`,
    summary: `Every diff reads the same, tabs keep what you typed, issue search is one engine on every client, and the Devices page holds your logins and usage.`,
    body: `- **One diff design**: a review, a run's changes and the transcript draw the same file card on all four clients, a run's edits collect into one card in the conversation, and the file list beside a diff is a folder tree with counts and a filter.
- **Tabs keep their state**: on the web and the desktop app a half-typed comment, an open reply box and the scroll position come back when you return to a work tab, and a chat run carries the title the agent gave it.
- **One issue search**: every picker, the # autocomplete and the search sheet rank issues the same way on web, desktop, iOS and Android, with the top row preselected and Enter or Tab to pick. The desktop search sheet finds issues only now; files stay in the Files rail.
- **Accounts and usage**: the context ring opens one usage view that names the account a run spends, the Devices page lists each machine's logins with their usage in place, and idle runs no longer pin a stale rate-limit reading.
- **Runs that are still there stay**: the crash sweep no longer deletes a run whose transcript still exists on its device, and the issue page keeps a run's diff after the merge.
- **Merge and conflicts**: a merge refused by a real conflict turns the Merge PR button into Fix conflicts wherever you clicked it, and the Merge PR pill sits on the small phone rung too.
- **Desktop app**: Back returns where you came from, the sidebar list no longer re-derives every row per frame, the terminal copies and pastes, and long chips and diff headers no longer overlap.
- **Web**: every page has a title, and the composers share one attachment thumbnail and one floating-bar chrome.`,
  },
  {
    id: `2026-09-tab-shell-polish`,
    date: `2026-09-17`,
    title: `Tabs keep their state, chats get their names`,
    summary: `Switching work tabs no longer drops a half-typed comment, a live run's tab no longer cuts its label off, and a chat run is named after what the agent called it.`,
    body: `- **Tabs keep what you typed**: on the web and the desktop app, a comment or reply you started, the reply box you opened and how far you had scrolled come back when you return to the tab. Closing the tab forgets them.
- **Room on the right**: a live run's tab has no close button, so its label now gets the same padding on both sides instead of touching the edge, on the web and the desktop app alike.
- **Chats named by the agent**: a chat run shows the title Claude Code or codex gave the conversation instead of "Chat", in every session list, tab and review row on the web, the desktop app, iOS and Android. Renaming it in the agent renames it here.`,
  },
  {
    id: `2026-09-diff-ui-one-design`,
    date: `2026-09-17`,
    title: `One diff design, everywhere`,
    summary: `Every diff in Exponential is now built from the same file card, the files a run edits appear in the transcript itself, and the file list beside a diff is a tree.`,
    body: `- **One file card**: a review, a run's changes and a transcript all draw the same card now, with the same header, the same counts and the same way to open the lines it hides. Cards start open, so a diff reads top to bottom without a click.
- **Edits in the transcript**: the files a run touches in a row are collected into one "N files edited" card in the conversation, with the file it is writing right now open and the rest a tap away. No jumping to another screen to see what changed.
- **A file tree**: the list beside a diff is a tree of folders now, with the counts per folder, a filter, and long folder chains folded into one line. On a review it sits in the sidebar, where every other page keeps its context.
- **Reviews polish**: a review's header says which issue it is, how big the diff is and what the pull request's state is, with reject, Merge PR and the GitHub link beside it. Batch rows in the review queue no longer lose their first column. On phones the floating bottom bar is now the same on web, iOS and Android: one geometry, no drop shadow, and Merge PR is one white pill centred between the circles, on a review and on a run's changes alike.`,
  },
  {
    id: `2026-09-accounts-usage`,
    date: `2026-09-17`,
    title: `Accounts and usage`,
    summary: `One usage view on every client that names the account a run is on, shows that account's numbers, keeps them current, and lists each device's logins in place.`,
    body: `- **One usage overlay**: the context ring opens the same view on web, desktop, iOS and Android: the run's own account at the top with its three rate-limit windows, the context window below, and every other account on that machine as a compact row with a switch button beside it instead of across it.
- **The right account**: the overlay names the login the run actually spends, so a run started on a second account no longer wears the default account's name or its re-login badge.
- **Numbers that move**: an idle run no longer pins its last rate-limit reading, a window that has reset re-reads within a heartbeat, opening the overlay asks the machine for a fresh read, and an account nobody ran for days refreshes its own token to report instead of showing days-old numbers.
- **Devices list their logins**: the Devices page lists each machine's accounts under the machine, with the same compact usage line and one menu per login, in place of the separate Accounts section, its tabs and its chips.`,
  },
  {
    id: `2026-09-fix-conflicts-everywhere`,
    date: `2026-09-16`,
    title: `Fix conflicts, on every Merge button`,
    summary: `A merge refused by a real conflict now turns the Merge PR button into Fix conflicts wherever you clicked it, instead of only showing an error.`,
    body: `- **The swap works everywhere**: on the web the issue header, the run header, the Changes faces and the review page all showed an error notification on a conflict and kept the plain Merge PR button. They now swap it for Fix conflicts with a Retry merge beside it, like the Reviews list always did.
- **Desktop app**: a batch or chat run's header and its Changes bar make the same swap, and a merge refused for any other reason now shows its message under the button instead of only in the log.
- **iOS**: merging a stack from the overlay on the Work screen reports a refusal instead of silently doing nothing.`,
  },
  {
    id: `2026-09-16-release-train`,
    date: `2026-09-16`,
    title: `Release train 2026-09-16`,
    summary: `The phone gets one Work screen, every diff reads the same, pull requests can be stacked and merged as a chain, and a run can publish its results.`,
    body: `- **The phone Work screen**: an issue, its coding run, the changes and the results are faces of one screen on iOS, Android and the mobile web, switched from a bar at the bottom, with Stop or Resume in the top-right corner.
- **One diff view**: every diff reads the same on all four clients now, with one palette and one set of line numbers, unchanged lines you can open around a change, and renamed, copied and binary files named instead of shown empty.
- **Stacked pull requests**: an issue blocked by another can be started on top of it, the review queue nests the chain and offers Merge stack on the bottom of it, a badge says which stack or batch a piece of work belongs to, and every run list nests a run under the one that started it.
- **Results from a run**: a run that publishes screenshots gains a Results face beside Issue, Run and Changes, grouped by topic with one labelled tile per platform.
- **Batch runs by name**: a run covering several issues now reads \`EXP-874 +2\` beside the first issue's title instead of "Batch run", in every session list and in its own header.
- **Drafts**: an issue you start and do not finish is kept as a draft, attachments included, and reopens where you left it.
- **Session history stays on your machine**: finished runs keep their transcripts for as long as the desktop app's new Sessions setting says, and an issue with several runs of yours gets a picker to switch between them.
- **Under the hood**: the web app, the styleguide and the marketing demos now share one component library, so cards, menus and glyphs read the same everywhere, and a Claude login refreshes itself in the background instead of expiring mid-run.`,
  },
  {
    id: `2026-09-batch-run-names`,
    date: `2026-09-16`,
    title: `Batch runs say what they are working on`,
    summary: `A run covering several issues is now named after them instead of reading "Batch run", so two batches can be told apart at a glance.`,
    body: `- **Named by its issues**: a batch run's row reads \`EXP-874 +2\` beside the first issue's title, in every session list and in the run's own header, on the web, the desktop app, iOS and Android.
- **Right from the start**: the issues a batch covers are recorded when it launches, so the name is correct while it is still coding, not only once its pull request is open. Older batch runs take their name from the issues on their pull request.`,
  },
  {
    id: `2026-09-session-results`,
    date: `2026-09-16`,
    title: `Results, right on the run`,
    summary: `A coding run can now publish screenshots of what it built, grouped by topic and labelled per platform, as a Results face beside Issue, Run and Changes on every client.`,
    body: `- **A fourth face**: when a run has published pictures, the header toggle gains Results next to Issue, Run and Changes, on the web, the desktop app, iOS and Android.
- **Grouped by topic**: pictures sit under the topic the agent filed them in, one row of equal-height tiles with a label under each, so an iOS, Android and web shot of the same screen read side by side. Tap one to see it full size.
- **The agent publishes them**: a run asks Exponential for an upload link, uploads the screenshot with one command, and can replace or remove a picture later. The playbook every run gets now asks for a screenshot of UI work before it finishes.`,
  },
  {
    id: `2026-09-stacked-pull-requests`,
    date: `2026-09-16`,
    title: `Stacked pull requests`,
    summary: `An issue blocked by another can now be started on top of it: one pull request based on the other, merged together, with the stack visible everywhere the work is.`,
    body: `- **Start on top of a blocker**: starting an issue that something else blocks now asks whether to start anyway or open a stacked pull request. A stacked run cuts its branch from the blocker's branch, so its diff shows only its own work, and it builds the blocker first if nobody has.
- **Merge the whole stack**: the review queue nests a stacked pull request under the one it is based on, says which one that is, and offers Merge stack on the bottom of the chain. Merging a stacked pull request through Exponential works again on GitHub, where it used to be refused outright.
- **A badge for related work**: an issue, its run and its changes carry one small badge saying whether they are part of a stack or of a batch pull request. Hover it (or tap it on a phone) to see the blockers, the issues sharing the pull request, and the runs a run started.
- **Every run list nests**: a run started by another run now sits under it in every list, with a twisty to fold the whole branch away, on the web, the desktop app, iOS and Android.
- **Questions reach you**: a run several levels deep can hand a question to the person instead of to the run above it. It lands in your inbox and on the run you are watching.`,
  },
  {
    id: `2026-09-one-diff-view`,
    date: `2026-09-15`,
    title: `One diff view`,
    summary: `Every diff in Exponential now reads the same, on the web, the desktop app, iOS and Android: the same colours, the same line numbers, the same way to open the unchanged lines around a change.`,
    body: `- **The same diff everywhere**: a pull request's files, a run's changes and the edit cards in a transcript all render through one diff view now, with one shared palette and one set of line numbers.
- **Unchanged lines on request**: the gap above and between changes says how many lines it hides, and opens them where you want to read around an edit.
- **Renames, copies and binaries**: a renamed or copied file names where it came from, and a binary file says so instead of showing an empty body.
- **Cut output is marked**: when a run's tool output or diff is too long to send whole, the transcript says how many lines were dropped rather than ending mid line.`,
  },
  {
    id: `2026-09-phone-work-screen`,
    date: `2026-09-15`,
    title: `The issue and its run, one screen on your phone`,
    summary: `iOS, Android and the mobile web get the desktop's unified issue and session view: one header, Issue, Run and Changes as faces of one screen, and a floating bar that switches between them.`,
    body: `- **One screen, three faces**: an issue, its coding run and the run's changes are one screen now. The header never jumps, and the bottom-right circle switches between the faces; with several places to go it opens a menu above itself, with several runs of yours one row per run.
- **Stop and Resume up top**: while you look at the run, Stop (or Resume once it ended) sits in the top-right corner, where the old Watch button and the usage menu used to be.
- **The composer matches the desktop**: the run's reply box shows the plan-mode word, the attach button, the model picker and a small usage ring that opens the usage sheet.
- **Changes as a page**: the run's diff, or the issue's open pull request, is a full page with the GitHub link and Merge PR in the bar, instead of a floating bar over the transcript.
- **Simpler session lists**: the Agent page's rows no longer carry Merge and open-issue buttons on any client; tapping a row opens the run.`,
  },
  {
    id: `2026-09-session-history`,
    date: `2026-09-15`,
    title: `Session history that stays`,
    summary: `Finished runs stay on your machine as long as you like, and an issue with several runs lets you switch between them.`,
    body: `- **Kept on your machine**: transcripts and resume records of finished runs are no longer deleted after 60 and 10 days. They live only on the machine that ran them, never on our servers.
- **Sessions setting**: the desktop app's new Settings → Sessions page picks how long that history is kept: unlimited by default, or 1 year, 90 days or 30 days.
- **Switching runs**: when an issue has more than one run of yours, its Run toggle reads Runs and the run's page gets a picker that opens any of them, the live one included.
- **Recent**: the Agent page's Past band is now called Recent and shows your 20 latest runs.`,
  },
  {
    id: `2026-09-one-work-header`,
    date: `2026-09-14`,
    title: `One header for an issue and its run`,
    summary: `An issue and its coding run now share one header, the diff opens full page, run lists look the same everywhere, and typing in the desktop app is faster.`,
    body: `- **One work header**: the Issue and Run faces of a tab share the same title block and header, and the issue's properties sit in a tray beside the run.
- **Full-page diff**: a run's changes open as their own face in the tab instead of a side pane.
- **A lighter composer**: the steer composer is one row with an inline send, the context meter sits in it and opens usage and account switching, and the model the run uses is shown and switchable there.
- **Runs grouped by agent**: live run tabs group under their agent, a live run's tab stays open until the run ends, and a run whose machine went offline can be closed.
- **The same run rows everywhere**: running and past runs read the same in the Agent list, on the Agent page and under Automations, with Merge and Open issue right on the row.
- **Faster typing on desktop**: the issue picker, the description editor and the sidebar no longer redo work on every keystroke.
- **Phones**: an ended run can be resumed from the run page, and a run links back to its issue.`,
  },
  {
    id: `2026-09-rail-that-stays-and-run-tabs`,
    date: `2026-09-13`,
    title: `A sidebar that never leaves, and every run in a tab beside its issue`,
    summary: `Opening an issue from a list folds the sidebar into an icon rail instead of replacing it, an issue and its coding run share one tab, and every run you have going always has a tab, on the desktop app and the web.`,
    body: `- **The rail stays**: opening an issue, a run or Settings from a list slides that list in beside an icon rail, so Inbox, Agent, your boards and pinned items stay one click away. Back slides the other way.
- **One tab per piece of work**: an issue and its coding run are one tab with an Issue and Run switch in the header, and a run without an issue gets a tab of its own. The web now has tabs too.
- **Runs always have a tab**: every run you have going gets a tab at the front of the strip, with a spinner while the agent works, amber when it waits on you and green once its PR is open. Close one and it stays closed until the run needs you again.
- **Pinned items open in place**: a pinned issue, run or action opens full width without swapping the sidebar.
- **The list opens every time**: on the desktop app, the first issue you open after launch or after switching teams now opens beside its board list.
- **The same sidebar on both**: the team switcher stays at the top on the web too, the back row is the same size on both, Agent shows how many runs are going, and the web team menu gains Join team.`,
  },
  {
    id: `2026-09-queued-messages-and-one-session-header`,
    date: `2026-09-13`,
    title: `Messages that wait their turn, Stop that reaches the machine, and one session header`,
    summary: `A message sent while the agent is working waits in a Queued bar until the turn ends, Stop from the web and the phone now interrupts the run, the desktop session header and usage sheet match the web, the sidebar issue list gets bulk edits, and a run that switched accounts no longer stays marked rate limited.`,
    body: `- **Queued messages**: send while the agent is still working or compacting and the message waits in a Queued bar above the composer, on web, desktop, iOS and Android. Its × removes it from the queue, an empty draft takes the text back, and Stop drops the queue with the turn. The message shows in the transcript the moment the agent takes it.
- **Stop reaches the machine**: Stop pressed on the web or the phone now interrupts the running turn on the machine. Every client had been sending it; the relay was dropping it.
- **One session header**: the desktop session header lost its Back button, centers the run's identity like the web, carries a quieter Plan chip and the web's usage and open-issue icons, and the issue band is the real issue header with Open issue in the Watch slot.
- **One usage sheet**: the usage overlay has the same structure on web and desktop: the active account once, Context, the windows, the other accounts, and one footer note.
- **A sidebar header that stays put**: the team switcher, Search and New issue sit fixed above the sliding pane, and the sidebar issue list gets batch selection with a bulk bar, the row context menu and inline status.
- **Switching accounts clears the wall**: a run ended by an account switch no longer keeps Rate limited on its row for good, and a resumed run no longer re-arms a rate limit from its replayed transcript.`,
  },
  {
    id: `2026-09-ui-refinement`,
    date: `2026-09-12`,
    title: `A quieter interface: ghost buttons, pickers that show what they pick, and settings that flatten out`,
    summary: `Secondary buttons lose their circles, agent and device pickers carry icons, the Agent page holds the running and past runs, board settings get a page each, API keys became Security, and issue filters are gone.`,
    body: `- **Circles mean the main action**: only the one action a surface is for keeps a round button: start a run, send, New issue, Search, add. Everything secondary is a plain glyph that fills on hover, including the ... menus, close, folder and file toggles, chevrons, remove and refresh. Back is that same quiet button in the same place on every screen, and a back row in a list or in settings is the whole row.
- **Pickers that show what they pick**: the agent picker is one control everywhere, showing the Claude Code or Codex mark on the button and both the mark and the name in its menu. Device pickers lead with a laptop or a server icon, and every menu whose value carries an icon now shows that icon on its options too.
- **The Agent page is the composer**: the runs that are going sit in a band above the prompt, past runs are folded behind a count you can open, and with nothing running the prompt sits in the middle of the page instead of at the top.
- **Device settings hold settings**: the dialog is the device name, your default device, team sharing and the per-agent defaults, and it opens at the size of its content. Signing in and choosing which account the device uses moved onto the account chips, where the account is.
- **Add, switch and remove an account**: Add account sits in the Accounts header next to Add device, and an account chip offers exactly what applies to it: Sign in when it is signed out, Set as default, or Remove account. Removing clears that login from that one device; the account itself is untouched.
- **Security**: the API keys settings page is now Security and holds your API keys and your passkeys, which moved off the Account page. Old links land there on their own.
- **A settings page per board**: team settings list your boards one by one, the way the desktop app already did. Each board is its own page, with New board under the list and Archived boards after it.
- **Changes you can size and scope**: the diff pane drags wider and remembers its width, and opening a file or an edit from the transcript scopes it to that turn, with one click back to the whole branch.
- **Status headers in the sidebar**: the board and My issues lists in the sidebar group under the same status bands as the full list: the status glyph, its name, a count, and a click to fold.
- **Automated runs together**: opening a finished automated run shows the other automated runs beside it, and Back returns to Automations.
- **Issue filters are gone**: the filter bar left the board and the inbox on web, desktop, iOS and Android. Search covers what it was mostly used for, and grouping, sorting and the status bands stay.
- **External agents are gone**: the desktop app and the CLI no longer run an arbitrary ACP binary. Claude Code and Codex are the agents; a recorded run that used an external one cannot be resumed, so start a new run instead.`,
  },
  {
    id: `2026-09-email-signup-and-mobile-tidy`,
    date: `2026-09-12`,
    title: `Sign up with your email, and the mobile apps drop what they cannot use`,
    summary: `Continue with email now creates your account on Exponential Cloud, Android's Accounts and Devices pages match the other clients, and a retired agent never shows up again.`,
    body: `- **Sign up with email**: on Exponential Cloud, Continue with email creates an account for a new address the moment you enter the code. Until today a new address silently got no mail, because only Google and Apple could create accounts.
- **Accounts and Devices on Android**: the Accounts page keeps only quiet machine chips (an online dot, a check on the active login). Signing in, re-login and "use this account here" moved to the machine row under Devices, as on web, desktop and iOS. On iOS a machine chip now offers the right repair: re-login for an expired login, use this account here for one the machine is not using.
- **Retired agents stay gone**: a machine still on an older build that reports the removed pi agent no longer produces a row, a tab or a picker entry anywhere. The server strips it from every heartbeat and the stored device data was cleaned up.`,
  },
  {
    id: `2026-09-passwordless-login-and-passkeys`,
    date: `2026-09-12`,
    title: `Continue with email, or with a passkey`,
    summary: `The login screen is one list of Continue buttons: Apple, Google, email with a one-time code instead of a password, and passkeys, on web, desktop, iOS and Android.`,
    body: `- **One screen, one verb**: signing in and creating an account are the same tap. Every option reads Continue with Apple, Continue with Google, Continue with email or Login with passkey, and an unknown email simply becomes a new account.
- **A code instead of a password**: Continue with email mails a 6-digit code that works once and expires after ten minutes. Type it where you started, on any client. Instances without a mail transport keep the password form behind the same button.
- **Passkeys**: add one under Settings, Account, Passkeys, then sign in with Face ID, Touch ID, Windows Hello or a security key. iOS and Android run the ceremony on the device; the desktop app hands off to your browser and returns on its own.
- **Self-hosted**: codes need SMTP or SES; passkeys need an https instance address. Both can be switched off with AUTH_EMAIL_OTP_ENABLED and AUTH_PASSKEY_ENABLED.`,
  },
  {
    id: `2026-09-turn-signal-accounts-and-switching`,
    date: `2026-09-12`,
    title: `Working… that clears, accounts that tell the truth, and switching mid-run`,
    summary: `The Working indicator follows the agent's real turn, Exponential tool calls render as cards, account health comes from a live probe, a Claude run can switch accounts when it hits a limit, and the UI wave lands on all four clients.`,
    body: `- **Working… ends when the agent does**: the session footer, the Stop button and every session list now follow a real end-of-turn signal from the engine instead of the connection state, on web, desktop, iOS and Android. A rate-limited or compacting run no longer says Working, and a replayed transcript starts idle.
- **Exponential tool cards**: when the agent calls Exponential, the transcript shows the Exponential mark with a plain caption (Creating issue, Opened pull request) and, once done, a preview of the result: the issue pill, the PR link or a result count.
- **Subagents by name**: subagent chips carry the task the agent gave them, their rows summarize the tools they used, and a read-only Plan chip shows while the run is still in plan mode.
- **Sentences no longer split**: a subagent's tool call no longer cuts the main narration mid-word.
- **Accounts you can trust**: an account's health comes from a real usage probe, so a dead login reads Needs re-login instead of Signed in. Accounts is the decision page (per-agent tabs, live usage, health); Devices is where you sign in, re-login or pick which signed-in account a machine uses. Codex accounts stay signed in on their own, and switching a codex account never signs it out elsewhere.
- **Switch account mid-run**: a Claude run that hits its limit can continue on another account from the usage sheet or the rate-limit notice. It carries on as a new run linked to the old one; the first message after a switch is a little slower.
- **The machine you clicked**: a machine's play button opens the composer with that machine selected, and the composer says why when a machine cannot take the run.
- **Sessions that remember where you came from**: Back from a session returns to the issue, board or inbox it was opened from, resume and remote start jump straight into the run, sub-sessions nest under their parent, and an issue band inside the session opens the issue.
- **Mobile parity**: Stop in the session header, a Watch pill instead of the Coding now card, suggestion chips on a new chat, and flat rows under filled group headers on every list.
- **Desktop polish**: an icon-only send button, a device settings dialog that fits, Usage as a round button next to Switch account, action icons in the automation picker, and dragging the window no longer selects text in a session.
- **Leaner agent context**: issue lists returned to agents default to open work with short descriptions, and batch runs are told to share exploration instead of repeating it.
- **pi retired**: the pi agent is gone. Any ACP binary still runs through the external agent option, with two caveats: pi does not speak ACP natively, so it is not a drop-in there, and an external agent runs without the MCP bridge, plan mode, usage and account reporting, the slash-command catalog and remote start.`,
  },
  {
    id: `2026-09-shared-machines-and-video`,
    date: `2026-09-11`,
    title: `Machines shared with several teams, and video that plays inline`,
    summary: `Share a build server with every team that needs it, watch a clip right inside a description or comment, and connect a second GitHub organisation.`,
    body: `- **A machine shared with several teams**: a build server's device settings now show one switch per team instead of a single picker, so one runner can serve every team you belong to. Withdrawing a share still ends that team's runs on it and pauses its automations.
- **Video and audio inline**: drop a clip into a description or a comment and it plays in place, with a poster, a duration chip and a lightbox, on every client. Uploads are normalised on your device (H.264 MP4, 720p on mobile); older apps show the same clip as a plain link.
- **Connect another GitHub account**: team settings list every connected GitHub account with a Configure link and offer Connect another account separately from Refresh access, so a second organisation can be installed even when you already control one. An organisation waiting on the App's approval is named on the claim page with an approve link.
- **Accounts on mobile**: the iOS and Android Devices pages carry the Accounts section (one row per agent account, machines as chips, a check on the active login) that web and desktop got last release.
- **Live-session dot on Agent**: the green or amber running-session dot moved from Devices to the Agent entry on every client; on the phone it rides the chat launcher, which is now reachable from every tab. The mobile composer always names the machine it will start on.
- **A quieter session list**: past runs read "<machine> · <time>" instead of repeating the agent and the ending reason, and ended runs no longer take a rail row.
- **Composer polish**: an icon-only submit, subject chips with their own close button, tables in the chat feed that scroll sideways without stealing the wheel, dark-scheme time pickers, and boards on mobile merge chat and new issue into one capsule. Remote agent login now targets a specific account profile, and you can add a machine to an account from the web.
- **Rate-limit wall that expires**: a run that keeps working after its reset time no longer wears a stale "Rate limited" banner; the wall clears on the next allowed call or once the reset passes.
- **Faster Actions and Automations in the IDE**: hovering those rows no longer re-derives every session on each frame; the Automations render went from 744 µs to 180 µs on a large team.
- **Resume after a merge**: resuming a chat run whose worktree was reclaimed after its PR landed re-creates the worktree from the recorded branch instead of refusing.`,
  },
  {
    id: `2026-09-one-composer`,
    date: `2026-09-11`,
    title: `One composer for chat, coding and actions`,
    summary: `The Agent page composer starts everything: pick issues or an action, type instructions, attach images, choose the machine and agent. The Start coding dialog is gone on every platform.`,
    body: `- **One place to start anything**: the Agent page composer is the launcher on web, desktop, iOS and Android. Pick issues with # or an action with the play button, or type to chat. The three-tab Start coding dialog and the Create action form are gone.
- **Every play button lands here**: Start coding on an issue, the bulk bar, an action's Run, a machine's play button and Fix merge conflicts all open the composer with the right things preselected.
- **Instructions with a start**: whatever you type beside the picked issues or action reaches the run as additional instructions. For a chat it is the prompt, for Create action it is the request.
- **Images on a start**: attach up to four images to the composer. The machine downloads them before the first turn, the same way steering images work.
- **Actions keep only picks**: text fields on actions are retired. An action declares repository, board, pull request or icon inputs; the free text comes from the composer. Existing text fields were removed from your actions, and each one's hint became the action's composer hint.
- **Composer hint per action**: an action can say what to type (Scope, Focus, a version). It shows as the field's placeholder once the action is picked, editable with the action and via MCP.
- **Options where you need them**: machine, agent, model and plan mode sit under the composer; effort, ultracode, MCP servers and the account are one click away.
- **Answer inside the card**: a pending plan or question is answered in its own card. Free-text and reject rows open an inline field, the composer steps aside until the card is done, and an answered ask step reopens until you submit.
- **Agent messages**: an agent can notify your team over MCP with the new notifications_send tool. It lands as a push and an Inbox row for every member; a notification preference blocks other members' agents while your own always get through.`,
  },
  {
    id: `2026-09-rate-limited-means-rate-limited`,
    date: `2026-09-10`,
    title: `Rate limited means rate limited, and a queued update that arrives`,
    summary: `A usage warning no longer marks a run blocked, the wall names its window, and a queued CLI update ends idle sessions instead of waiting forever, with Update now on the Devices page.`,
    body: `- **Warnings are not walls**: Claude's "approaching your limit" notice no longer marks the run "Rate limited" or tells the run that started it to wait. A run is blocked only when the agent itself refused a call.
- **The wall names its window**: a blocked run's window and reset time now describe the same thing (the 5-hour session window, the weekly one or a model's), on the badge, in the session tools and in the message a parent run receives ("rate limited (weekly window) until ...").
- **Queued updates arrive**: a CLI daemon with an update queued no longer waits for an attended chat that never closes. Sessions idle for 2 hours are ended and the daemon restarts on the new version.
- **What holds an update**: the Devices page lists the live sessions a queued update is waiting on, who started them and when, and the Update button's tooltip says how the machine will get there.
- **Update now**: a machine whose daemon supports it offers Update now next to a queued update. It ends every live session on that machine (repo-backed runs can be resumed from their session page) and restarts on the new version.
- **Switch account on another machine**: clicking Switch account in a remote machine's device settings crashed the desktop app on the machine you were sitting at. The switch now queues on the remote machine as intended.`,
  },
  {
    id: `2026-09-one-ui-everywhere`,
    date: `2026-09-10`,
    title: `Sessions beside their list, one session header, and lists the Linear way`,
    summary: `Sessions open next to the list you came from with a back you can mouse, the header is the same on every device, hover is visible again, Usage lives under Devices, and lists are flat rows under group bands.`,
    body: `- **Sessions beside their list**: a coding session opens as a screen of its own next to the list you came from (the Inbox stays when you click a running session from it, a board stays when you watch a run from one of its issues), and the Agent page lists every running and past run beside the chat prompt, on the desktop app and on the web. The web's bottom dock band is gone; running sessions sit in the sidebar instead.
- **Back and forward with the mouse**: the desktop app's history has a forward stack, and the mouse's back and forward buttons walk it everywhere, next to Alt+Left and Alt+Right.
- **One session header**: back, the run's identity, Usage, Resume and ONE Stop, identical whether you sit on the machine that runs the agent or watch it from another. The "Back to issue" row and the small kill icon are gone; the issue's property tray shows Start coding, or Watch for your own live run.
- **Honest sidebar rows**: a session row leads with its state dot, names the machine it runs on, nests the runs it started under it, and spins only while the agent is actually working.
- **Readable plan options**: the highlighted option on a plan card is white on blue again; the composer's attach button is the image glyph every other composer wears; "Latest changes" is "Changes".
- **Hover you can see**: the desktop app's context menus and list rows had an invisible hover; the whole glass ladder got one notch lighter on every client.
- **Usage under Devices**: the Usage page folded into the Devices page as its Accounts section. Each account lists the machines that hold it; a check marks the machine where it is the active login, and clicking a chip signs in or switches the account there.
- **Lists the Linear way**: group headers are filled bands and rows are flat, gapless lines under them, on Devices, Actions, Automations, Reviews, Inbox and Support; the Inbox and Support tabs are the segmented capsule; Filter is a small icon button; settings sections are grouped cards whose rows save themselves.
- **Quieter rate-limit banner**: a warning while the agent keeps working is no longer announced as "rate limited"; the banner shows for a real wall, with a countdown to the reset.
- **Usage that moves with Claude too**: a running Claude session now feeds its session and weekly windows into this machine's usage numbers on every turn, the way a Codex session already did, so the bar moves while you work instead of waiting for the next poll. The account's other windows keep their last polled numbers rather than disappearing.`,
  },
  {
    id: `2026-09-rate-limited-runs`,
    date: `2026-09-09`,
    title: `A run that hits its rate limit says so`,
    summary: `A rate-limited run is marked everywhere instead of going quiet, mobile gets mentions and inline diffs, and the IDE gets a Usage page and MCP servers.`,
    body: `- **Rate limited, not stuck**: when an agent runs out of usage mid-run, the session is marked "Rate limited" with the time it resets, on web, desktop, iOS and Android. The run stays live and steerable; it simply cannot make a call until then. Until now it just went quiet and looked healthy.
- **Agents tell their orchestrator**: a run started by another run reports its wall to the run that started it, once, instead of leaving it waiting on a session that reads fine.
- **A start that would go nowhere is refused**: starting on a machine whose agent is already out of usage now says so and names when it resets, so you can pick another machine or agent.
- **Mentions in the mobile composer**: the steer field on iOS and Android takes @ for teammates, # for issues and : for emoji, the same three the comment box already had.
- **Edits inline on mobile**: an edit's diff renders under its row in the iOS and Android transcripts, folded away until you tap it and capped so a big rewrite stays scrollable.
- **Usage in the IDE**: the desktop app has the Usage page too, reached from Devices, with every machine and account grouped by agent and a Refresh that respects the provider's limits.
- **MCP servers in the IDE**: a Settings page listing the team's servers with this machine's readiness, so you can sign in, paste a redirect URL or set a value without leaving the app, and pick servers per run from the Start coding dialog and chat.
- **Bars for a second account**: a machine holding more than one Claude or Codex login now reports usage for each of them, not just the default one.`,
  },
  {
    id: `2026-09-mcp-servers-and-agent-accounts`,
    date: `2026-09-09`,
    title: `Your own MCP servers in every run, and more than one agent account per machine`,
    summary: `Add a team's MCP servers once, sign in from the browser on any of your machines, pick them per run; agents get accounts and a usage page.`,
    body: `- **MCP servers**: Settings has a new MCP servers page. Add a remote server or a local command with the header or variable names it needs; the values never leave your machines. Pick servers per run in the Start coding dialog and on the chat page.
- **Sign in from anywhere**: an OAuth server shows a readiness chip per machine. Click Sign in on the machine you want, consent in the browser you are already in, and that machine finishes the sign-in itself. The exponential mcp command signs in locally or takes a pasted redirect URL.
- **Sign in, one click**: a start that fails because an agent is signed out now offers Sign in right there, on the toast and on the machine list, instead of sending you to a terminal.
- **Agent accounts**: a machine can hold more than one Claude or Codex login, and a run picks the account it uses.
- **Usage page**: every machine and account you own, grouped by agent with its rate-limit windows, with a Refresh that respects the provider's limits.`,
  },
  {
    id: `2026-09-session-page-restructure`,
    date: `2026-09-09`,
    title: `A session page you can read, and a rail you can find it in`,
    summary: `Tool groups say what happened, edits show their diff inline, plan approval reads top to bottom, and every live run sits in the desktop rail.`,
    body: `- **Tool groups that say what happened**: a collapsed run of tool calls reads "Ran 4 commands · edited 2 files · 1 failed" instead of "12 tool calls", with failures last, on web, desktop, iOS and Android.
- **Edits inline**: an edit's diff renders under its row in the web transcript, capped so a big rewrite stays scrollable; failed calls tint the row.
- **Plan approval, top to bottom**: the primary choice is "Yes", the fresh-context choice comes second and "No, keep planning" sits last with a line saying your next message goes back to planning. Options are numbered buttons; keys 1 to 9 and Enter pick them, and typing in the composer answers the card. The extra text field inside the card is gone.
- **One composer**: the mention-capable field from issues is the session field too, the send glyph is the same everywhere, and it turns into Stop while the agent is working. The plan-mode pill left the composer; the Plan switch stays on the chat page, model and effort are picked at start.
- **Subagent tabs on desktop**: a subagent gets its own tab above the transcript, like the other clients, and the collapsed row opens it.
- **Rate limits in the transcript**: a claude session that hits its limit shows one banner with the reset time instead of a run of identical messages.
- **The desktop rail**: sessions and terminals fill the window on their own, every live run is a rail row under Sessions with an amber dot when it needs you, Agent opens chat, and the machine's Files and Source Control sit under a This device heading. Watch slides the run in over the issue instead of leaving the page.
- **Transcripts stay loadable**: after a device has replayed a finished run, scrolling to the top still fetches earlier pages from that device instead of stalling.
- **Session ids survive /clear**: a claude session that clears its context keeps its page, its tab and its resume record.`,
  },
  {
    id: `2026-09-whole-transcripts`,
    date: `2026-09-08`,
    title: `The whole transcript, and steering that stops wedging`,
    summary: `Sessions keep every event instead of the last 2000, scroll back through a long run, and a dropped subagent no longer leaves the agent stuck on "Working…".`,
    body: `- **The whole transcript**: a session keeps every event it produced instead of the newest 2000, on web, desktop, iOS and Android. Each client renders a window of it and pulls the rest in as you scroll to the top, so a long run stays as smooth as a short one.
- **Load earlier**: past what your client already holds, the transcript is fetched a page at a time from the machine that ran the session.
- **No more stuck on Working**: a claude session whose background subagent stopped reporting back used to hold every later turn open forever. Tasks now only hold back their own turn, and one that goes quiet is retired instead of wedging the run.
- **Subagents finish once**: a subagent that completed no longer appears twice, and a subagent that never reported back stops spinning.
- **Images in the transcript**: an image you send an agent renders in the transcript instead of an "Image unavailable" placeholder.
- **Interrupt markers**: cancelling a tool call no longer prints "[Request interrupted by user]" as though you had typed it.`,
  },
  {
    id: `2026-09-sessions-on-your-machine`,
    date: `2026-09-08`,
    title: `Sessions that stay on your machine`,
    summary: `Transcripts live on the device that ran them, plan mode always builds, and the chat page is one prompt box with your defaults underneath.`,
    body: `- **Transcripts on your machine**: every session's transcript is written to the device that runs it, never to the server. Past runs in Devices, Chat and Automations open on their own page; when that machine is online the transcript is fetched from it on demand, and when it is offline the page says so.
- **Plan mode always builds**: a claude session started in plan mode no longer stops to ask for tool permissions, and leaving plan mode into Build works. The composer keeps one Plan switch; model and effort are chosen once, in the start dialog.
- **Chat page**: the Chat page is a single prompt box with machine, agent, model, effort and plan as small pickers underneath, prefilled from your defaults.
- **Subagent conversations**: a subagent's prompt no longer lands in the main transcript, and its own view shows its full conversation, not only its tool calls.
- **Whole messages**: agent prose no longer splits mid-sentence into separate rows.
- **Remote agent sign-in**: paste the code from an agent's login link into the machine's settings on web, desktop or mobile to finish signing that agent in from anywhere.
- **Quiet runs say so**: a session whose agent has stopped reporting progress shows it, instead of looking alive while nothing happens.
- **Desktop changes list**: the session page's changes sit under the transcript as a collapsible per-file list with Merge, like the web.
- **Terminal-mode coding retired**: every coding session runs on the session page. The Start in terminal switch and the terminal-tab fallback are gone; plain terminal tabs and agent sign-in tabs stay. Where a picker used to say a start would open in a terminal, it now says the agent is not ready on that machine and blocks the start until you run the doctor there.`,
  },
  {
    id: `2026-09-issue-previews-and-relations`,
    date: `2026-09-07`,
    title: `Issue previews and tidier relations`,
    summary: `Hover an issue reference for a preview card, add sub-issues inline, and find Merge PR next to Start coding.`,
    body: `- **Issue preview cards**: hovering a #EXP-12 pill in a description, comment, timeline, relation row or steering feed on web and desktop opens a card with the issue's identifier, assignee, title, status, priority and labels. On iOS and Android the chips in the steering feed open the issue on tap.
- **Relations as headings**: relations sit below the description under Sub-issues, Parent, Blocked by, Blocks, Duplicate of, Duplicated by and Related, and disappear when there are none.
- **Add sub-issues inline**: an Add sub-issues row opens an inline composer; the new issue is created with its parent relation in one step, and the MCP create tool takes a parentId too.
- **One issue menu**: Copy link, Add relation, Unmark duplicate and Delete live in a single round menu on the issue page and in the issue list's context menu.
- **Merge PR next to Start coding**: on an issue with an open pull request the Merge button sits in the properties card beside Start coding.
- **Session pages**: a coding session opens on its own page from the bottom strip, and Chat starts an agent without an issue or a repository. Read the entries below for the full story.`,
  },
  {
    id: `2026-09-acp-follow-ups`,
    date: `2026-09-07`,
    title: `Steering that keeps its transcript`,
    summary: `Your chat with an agent survives long subagent runs, remote pickers say which agents start in a terminal, and pi plans on the session page.`,
    body: `- **Transcript survives subagents**: rejoining a session after a subagent made thousands of tool calls no longer shows an empty transcript. Subagent tool rows are dropped first, each subagent keeps its last 50, and the collapsed subagent card still says how many calls it made.
- **Terminal hint in remote pickers**: when a machine can run an agent but not drive it on the session page, the agent picker on web, desktop, iOS and Android says it starts in a terminal tab instead of falling back silently.
- **Live command output**: an agent that runs its commands through the session page streams output as it happens, shows the real exit code, and gets a Stop button on the running command.
- **pi plan mode on the session page**: a pi run started in plan mode now opens as a session tab like claude's, with a Plan and Default mode switch and the plan approval card.
- **Codex usage from the live session**: the usage sheet reads Codex rate limits from the running session, so the desktop no longer starts a second app-server to ask.
- **Faster tool checks**: the pi check remembers its verdict per installed build and honours a hand-configured pi path; run the CLI doctor to re-check in full.`,
  },
  {
    id: `2026-09-session-pages-and-chat`,
    date: `2026-09-06`,
    title: `Session pages and chat`,
    summary: `A coding session opens on its own page from the bottom strip, and a Chat button talks to your agent without an issue or a repository.`,
    body: `- **Sessions on their own page**: the bottom bar on the web is now only the strip of your running sessions. Click one and the steering view fills the page; the resizable panel and its fullscreen switch are gone.
- **Chat**: the strip ends in a Chat button. On the web it opens the Chat page: your newest running chat, or a start card that picks a machine and an agent, plus your past chats with Resume. In the desktop app the terminal dock's strip has the same button, and the chat opens as a session tab (or a terminal tab when you start agents in the terminal).
- **Chat without a repository**: a chat started from the web Chat page or the desktop dock no longer needs a repository. Without one it runs in a scratch folder with only the Exponential tools, so nothing is cloned or branched; pick a repository in the start-coding dialog to work on code as before.`,
  },
  {
    id: `2026-09-threaded-comments`,
    date: `2026-09-05`,
    title: `Chated comments`,
    summary: `Reply under a comment on web, desktop, iOS and Android, and see when an agent posted a comment over MCP.`,
    body: `- **Replies**: every comment card ends with a Leave a reply row. On web and desktop the reply composer opens right there; on iOS and Android the docked composer switches to Replying to, with an x to go back to a plain comment. Replies sit under their comment with a smaller avatar, edit and delete like any comment, and chats stay one level deep.
- **Replies for agents**: the MCP comments tool takes a parentId, and listed comments carry it.
- **Via MCP**: a comment an agent posted over MCP says so in its header on every client, so it never reads as its key owner's words.
- **Desktop dock as a bubble**: the terminal and steering dock can collapse into a floating bubble instead of the bottom strip; switch from the dock header, and the choice sticks per device.`,
  },
  {
    id: `2026-09-relations-and-design-refresh`,
    date: `2026-09-05`,
    title: `Issue relations and a design refresh`,
    summary: `Link issues as parent, sub-issue, blocking, blocked by, duplicate or related, and get a cutout layout, bigger comment images and a quieter activity feed on every client.`,
    body: `- **Issue relations**: add a relation from the new card under an issue's properties on web and desktop, or from the properties sheet on iOS and Android. Typing #EXP-12 in a description or comment links the two issues as related on its own, and marking a duplicate now shows up there too.
- **Relations for agents**: the MCP tools can add and remove relations, and an issue's relations come back with it.
- **Cutout layout**: the content area is a rounded card floating on a darker ground on web and in the desktop app, so both read the same.
- **Desktop sidebar**: the rail is always open and mirrors the web: team switcher, search and new issue at the top, What's new and Getting started at the bottom, and the account menu holds What's new, About and Sign out.
- **Desktop terminal dock**: the open dock carries its own header with the window and collapse controls, sits on an opaque card, and the app text is one size bigger.
- **Bigger comment images**: pictures attached to a comment show at full width on web, desktop, iOS and Android, and open the viewer on tap.
- **A quieter activity feed**: events read as one muted line with a time, comments sit in a single card, and selected chips are no longer white.
- **Subscribe button retired**: you follow an issue automatically when you create it, comment, get assigned or are mentioned, so the button is gone from every client.`,
  },
  {
    id: `2026-09-merge-agent-run-prs`,
    date: `2026-09-04`,
    title: `Merge from action and chat runs`,
    summary: `A pull request opened by an action or chat run now belongs to that run: merge it from the session on every client, and find it under Agent runs in Reviews.`,
    body: `- **Merge is back on action runs**: an action or chat run that opened a pull request shows the Merge button again, in the desktop Latest changes bar, on the web and mobile Devices rows and in every steering view. Merging closes the run unless the team keeps sessions on merge.
- **Reviews lists agent runs**: pull requests opened by a run without an issue appear in their own Agent runs group on web, desktop, iOS and Android, with the action name, branch and PR number, and count toward the Reviews badge.
- **Agents know their PR**: the session tools report the run's pull request, so an agent can tell its own PR from any other when it merges.`,
  },
  {
    id: `2026-09-guided-first-run`,
    date: `2026-09-04`,
    title: `A guided first run on every platform`,
    summary: `Creating a team now walks through the first board, inviting teammates and setting up devices, in the same order on web, desktop, iOS and Android.`,
    body: `- **Same steps everywhere**: name the team, create the first board, invite teammates, set up devices; the four steps and their wording match on every client.
- **Invite right after the board**: mint an invite link as soon as the team exists and copy or share it; the phones offer it only while the team has free seats.
- **Devices in the wizard**: download the desktop app, copy the server install command and sign your coding agents in on the machines that show up; skipped steps stay on the getting-started checklist.
- **Mobile team settings**: owners can now create invite links from the Members section on iOS and Android.`,
  },
  {
    id: `2026-09-polish-on-every-client`,
    date: `2026-09-04`,
    title: `Polish on every client`,
    summary: `Mentions render as pills on iOS, review diffs scroll on phones, desktop dialogs share one chrome, and merges can leave sessions running.`,
    body: `- **Merge without closing**: a new team setting under Statuses decides whether merging a pull request ends the live coding sessions on it; agents can also pass \`endSessions\` per merge.
- **Mobile**: comment @mentions render as member pills on iOS, review diffs scroll sideways under a compact per-file header, empty boards show an icon with a hint, and the settings, action and start-coding sheets follow each platform's idioms.
- **Desktop**: every dialog shares the same input focus ring, traffic lights and danger-zone chrome; the search palette grows with its results; support inbox rows show the ticket subject.
- **Web**: the mobile issue sheet lists properties as rows with a proper header, the storage table shows uploader and date as it widens, and the widget editor preview no longer clips.
- **One settings look**: team, account and machine settings drop the boxes inside boxes for one grouped glass list, with a single section header style and round icon buttons for every row action, on web, the desktop app and iOS.
- **Android**: search results show their group counts.`,
  },
  {
    id: `2026-09-steering-slash-commands`,
    date: `2026-09-03`,
    title: `Slash commands and compaction in steering`,
    summary: `Type "/" in any steering chat to run the agent's built-in commands, and watch compaction happen instead of guessing.`,
    body: `- **Slash commands**: typing \`/\` in a steering chat offers \`/compact\` and \`/clear\`. They run on claude, codex and pi, on web, iOS, Android and the desktop viewer.
- **Compaction is visible**: while the agent folds its context the chat shows a "Compacting context" bar, and a marker line stays in the transcript once it finishes. No more silent minutes.
- **Fresh conversation, with a warning**: \`/clear\` asks for confirmation first, because it discards everything the agent knows so far. Files in the worktree are kept.
- **Compact from the phone**: the session menu on mobile has a "Compact context" entry.`,
  },
  {
    id: `2026-09-tables`,
    date: `2026-09-03`,
    title: `Tables`,
    summary: `Markdown tables render as real tables on every client, and the web and desktop editors add, move and delete rows and columns from hover controls.`,
    body: `- **Tables everywhere**: a GFM table in a description, comment or agent message renders as a grid on web, desktop, iOS and Android instead of raw pipes, and survives an edit on every client.
- **Editing on web and desktop**: hover a table for plus buttons on its right and bottom edges, and for handles above a column or beside a row that open a menu to insert, move or delete it.
- **Mobile**: tap any cell to edit its text. To remove a table, long-press a cell on iOS or Android, or use the keyboard bar's Delete table on the mobile web; row and column changes stay on web and desktop.`,
  },
  {
    id: `2026-09-board-branches`,
    date: `2026-09-03`,
    title: `A branch per board`,
    summary: `Each board can pick the branch its coding sessions start from, and the board form's repository picker is a plain select with the branch right under it.`,
    body: `- **A branch per board**: board settings and the create-board form gain a Branch field, so one repository can back a board working on main and another on a release branch. Coding sessions branch from it, pull requests target it, and conflict fixes rebase onto it. Unset, a board keeps following the repository's default.
- **One repository select**: the board form's repository picker is a single dropdown with a "No repository" choice, your connected repositories and a connect action, on every client. A single connected repository no longer looks selected when it is not.
- **Less text in the board form**: the explanatory copy is gone; one line says where coding sessions start.
- **Agent tools**: board create, update and set-repository accept a default branch.`,
  },
  {
    id: `2026-09-clean-slate`,
    date: `2026-09-02`,
    title: `Clean slate`,
    summary: `Every steering card can now be answered by id on every client, and the last compatibility code for older builds is gone.`,
    body: `- **Cards always carry an id**: the desktop stamps a stable id on every steering card, including plan approvals that used to arrive without one, so web and mobile answer by id everywhere and the old keystroke fallback is retired.
- **Widget config**: the legacy launcher position field is retired; every stored widget config carries the launcher shape.
- **Agent sessions**: a pull-request opened without a session header no longer guesses which running batch run to park.
- **Housekeeping**: the accepted-but-inert CLI \`--skip-permissions\` flag is removed, and the relay ticket drops an unused label claim.`,
  },
  {
    id: `2026-09-steer-from-anywhere`,
    date: `2026-09-02`,
    title: `Steer from anywhere`,
    summary: `The desktop app steers sessions on any of your devices, every steering chat takes images, agents can ask their parent run, and Reviews and nav badges got one design.`,
    body: `- **Steering on the desktop**: the IDE gains a steering viewer, your live sessions on other devices (the CLI daemon included) show as chips next to the terminal tabs, and Start coding picks a device the way web and mobile do.
- **Images in every steering chat**: attach, paste or drop images into chat, action and batch runs; steered images stay out of the issue's Files.
- **Agents that start agents**: a run started by another run can ask its parent a question and reports its close-out into the parent's chat; a new session message tool steers any live run.
- **Offline devices refuse starts**: a remote start to a sleeping machine is refused right away instead of silently queued, and a run whose device never checked in is flagged.
- **Reviews redesigned**: one row design on every client, a full-page Reviews screen on the desktop, per-file diff cards, and Fix merge conflicts in place of Merge when a merge hits a conflict.
- **Dots, not counts**: nav badges are dots everywhere with one order: Inbox, Support, Devices, Actions, Automations, Reviews.
- **One agent picker**: agent, model, effort, plan mode, account and usage in one card, device edits autosave, and the mobile apps get the full action editor.
- **Plans shown whole**: steering plans are no longer cut off at 16KB or shown twice, and a truncated plan says so.
- **Sharper agent tools**: strict inputs, attachments of every type via signed download links, issue identifiers accepted everywhere, paginated lists. Hard renames: \`descriptionText\` is now \`description\` and \`bodyText\` is \`body\`.
- **Terminal + starts a steerable session**: the desktop dock's agent items now run as real sessions with their own worktree and steering.
- **Remote agent sign-in**: works with current Claude Code again and never opens a browser on the remote machine.
- **Older clients must update**: the server now requires iOS 0.14.20, Android 0.14.23 and desktop or CLI 0.14.28.`,
  },
  {
    id: `2026-08-one-backlog`,
    date: `2026-08-30`,
    title: `One Backlog and a cleaner look`,
    summary: `Todo and Backlog are now one list, sheets and menus share one uniform look, and the editor keeps your blank lines on every platform.`,
    body: `- **One Backlog**: the Todo status is retired; everything that sat in Todo now lives in Backlog, and custom statuses gain a white color option.
- **Uniform sheets and menus**: dialogs, sheets and menus share one look across web, iOS and Android.
- **Blank lines stick**: the editor preserves intentional blank lines identically on every platform.
- **Usage per session**: usage shows the limits of the agent actually running your session.
- **Sharper agent issue tools**: agents can now filter issue lists by label, custom status, category and dates.`,
  },
  {
    id: `2026-08-always-skip-permissions`,
    date: `2026-08-30`,
    title: `Agents always skip permissions`,
    summary: `Every coding run now starts with the agent's permission prompts bypassed, and the setting is gone.`,
    body: `- **Bypassed by default**: claude launches with \`--dangerously-skip-permissions\` and codex with \`--dangerously-bypass-approvals-and-sandbox\` on every run. Plan mode stays the only starting-mode choice.
- **One toggle less**: the "Skip permissions" switch is gone from the start-coding dialogs, action runs and device settings on web, desktop, iOS and Android, and from the CLI, where \`--skip-permissions\` is accepted and does nothing.
- **Saved defaults**: stored per-machine launch defaults are migrated for you and the retired setting is dropped.`,
  },
  {
    id: `2026-08-uniform-mobile-sheets`,
    date: `2026-08-30`,
    title: `One look for every sheet and menu`,
    summary: `Bottom sheets on iOS, Android and the mobile web now share one design, sheets stack on iOS, New issue is a page on every phone, and the "..." menu on iOS opens reliably.`,
    body: `- **One sheet**: every bottom sheet has a drag handle, a left-aligned title, the same dark surface and no Cancel or close button. Swipe down or tap outside to dismiss. The main action (Create, Save, Start coding) is one full-width button at the bottom.
- **Same height everywhere**: small sheets such as New board, New label and Add repository size to their content on both platforms, while Start coding, New action, Automation and Device settings fill the screen.
- **Sheets stack on iOS**: opening Labels or Status from the Properties sheet now slides in on top of it, and closing it takes you back to Properties, the way Android already worked.
- **New issue is a page**: on iOS and the mobile web the editor opens as a full page with a back arrow and a Create button at the top, matching Android.
- **Menus**: every Delete, Remove and Kill entry is red with a red icon and no divider, menu icons are the same size on every client, and Move to board uses the same icon everywhere. The "..." button on an iOS issue no longer drops taps or slides in from the bottom.
- **Mobile web**: confirmations show as a small centered alert, and the issue header folds Share, Subscribe, Move to board and Delete into one "..." menu.`,
  },
  {
    id: `2026-08-steering-and-usage-ui`,
    date: `2026-08-30`,
    title: `A calmer steering view`,
    summary: `Steering now names the issue it is working on, usage moved into a Usage sheet and into each agent's own tab, and the terminal tabs in the desktop app sit at the bottom.`,
    body: `- **The header names the run**: on phones and tablets the session header now shows the issue identifier and title, with "Live", "Needs your input" or "Paused" as a small line underneath.
- **A "..." menu**: usage and Kill session moved behind it. Usage opens a sheet with every limit the agent reports, grouped into Current session and Weekly limits, so it matches what the agent's own app shows you.
- **Latest changes floats**: the changes and Merge bar now sits over the bottom of the conversation instead of taking a slice of it, and the newest message still scrolls clear of it.
- **Usage per agent**: a machine's settings no longer keep a separate Agents section. Each agent's tab shows the account it is signed in as, its Login or Switch account button and its limits.
- **Terminal tabs at the bottom**: the desktop app's terminal tabs now sit along the bottom edge and expand upwards, with an "Open in new window" button and the same Latest changes and Merge bar.
- **Latest changes is the whole branch**: it used to show only what the agent had not committed yet, so it emptied out the moment it committed. It now shows everything the branch changes.`,
  },
  {
    id: `2026-08-devices-actions-automations`,
    date: `2026-08-30`,
    title: `Devices, Actions and Automations split up`,
    summary: `The Agents surface becomes three: Devices for your machines, Actions for what you run, Automations for what runs itself.`,
    body: `- **Three entries**: the sidebar and the desktop rail list Devices, Actions and Automations separately instead of folding them into one Agents page. Agents is now Devices, and it keeps the live-session dot.
- **On phones**: Devices and Actions are their own tabs on iOS, Android and the mobile web, and Search moved out of the bottom bar into the board header next to Filter.
- **Suggestions live in Getting started**: on a desktop viewport the ready-made action ideas moved into Getting started as a "Suggested actions" tab, reachable from the lightbulb next to New action and New automation. Their buttons now say Use.
- **Fix merge conflicts is not a card**: the builtin is hidden from the actions list. It still starts from Reviews and over the agent tools.
- **Runs report a summary**: a finished run's self-reported Done, Blocked or No changes outcome is gone on every client; the agent's written summary is what a run leaves behind, rendered as markdown, and a live row simply says Running.
- **One list of finished runs**: the Automations tab's "Recent automated runs" is now the only place finished runs are listed.`,
  },
  {
    id: `2026-08-offline-and-conflicts`,
    date: `2026-08-29`,
    title: `Honest offline handling`,
    summary: `Every client now tells you when it cannot reach the server instead of showing a raw network error, the desktop catches up faster after a sleep, and "Fix conflicts" only appears when there really are conflicts.`,
    body: `- **Offline banner**: the web app and Android now show the same "showing cached data" banner iOS and the desktop already had, with a Retry button. Your boards keep working from what is already synced.
- **Plain language**: a failed action used to surface whatever the browser or the OS said, things like "Failed to fetch" or "Unable to resolve host". Every client now says "You're offline. Check your connection and try again." instead.
- **Faster catch up after sleep**: the desktop app notices when the machine has been asleep and restarts its sync straight away, with a small spinner next to your account while it catches up, so you can tell stale data from live data.
- **Fix conflicts when it helps**: the recovery run is now offered only for a real merge conflict. A stale base branch, a branch protection rule or a dropped connection no longer hand you a button that cannot fix them.
- **Screenshot after a delay**: the feedback widget's capture button gains an Off, 3s and 5s hold with a countdown, so a reporter can open a menu or a popup and still catch it in the shot.
- **More agent tools**: agents reach the rest of the product over MCP now that tools are looked up on demand: custom statuses, coding sessions (list, start, kill), your machines, automations, and helpdesk chats on teams that have the helpdesk turned on.`,
  },
  {
    id: `2026-08-agent-usage-and-accounts`,
    date: `2026-08-28`,
    title: `Agent usage and accounts on every machine`,
    summary: `Every client now shows which account each agent CLI is signed in with and how much of its rate limits you have used, and you can start a sign-in on any of your machines from anywhere.`,
    body: `- **Usage at a glance**: a live coding session shows a small bar for the agent running it, filled to the window closest to its limit, amber past 75 percent and red past 95. It says when the window resets, and dims itself with an "as of" note when the numbers are older than a quarter of an hour.
- **Every window**: expand the bar to see all of an agent's limits at once, the five hour session, the week, per model and credits, and pin the one you care about. The choice is remembered on that device.
- **Accounts per machine**: a machine's settings now list its agent CLIs with the account each one is signed in as and the plan behind it. Nothing about a credential ever leaves the machine.
- **Login from anywhere**: start a sign-in or an account switch for Claude Code or Codex on any of your machines from the web app, iOS, Android or the desktop, and the link and code come back to you as soon as the machine has them.`,
  },
  {
    id: `2026-08-agent-report-stays-open`,
    date: `2026-08-28`,
    title: `Agents report back without closing`,
    summary: `A run you started now stays open after the agent reports its summary and outcome, so you can keep the conversation going. Automated runs still close on their own.`,
    body: `- **Keep talking after the report**: a run you started from an issue, a batch, an action or a chat now records its summary and outcome and stays live, so you can answer, ask for more or steer it further without resuming.
- **Automations still close**: runs started by a schedule or a trigger end when they report, exactly as before.
- **Recent runs keep the report**: the web app, iOS and Android list a finished run's summary even after its tab is closed on the desktop.`,
  },
  {
    id: `2026-08-terminal-inline-images`,
    date: `2026-08-28`,
    title: `Inline images in the terminal`,
    summary: `Full-screen terminal programs that draw with images now render in the right place, stay sharp, and no longer grow the app's memory while they run.`,
    body: `- **Placed where you put them**: an image drawn by a full-screen program used to land below the visible area once that program had scrolled its own output, showing a black pane instead. Images now anchor to the row they were placed on.
- **Steady memory**: programs that push a fresh image every frame release the old one, so a long-running one no longer grows the app's texture memory without bound.
- **Correctly scaled**: the terminal now tells programs the pixel size of a character cell, which is what image-aware tools read to scale their output. Without it they drew unscaled.`,
  },
  {
    id: `2026-08-compat-retirement`,
    date: `2026-08-28`,
    title: `Older app builds retire`,
    summary: `The compatibility paths kept for pre-August builds are gone. Update the desktop app, the CLI and the Android app when prompted; iOS keeps working on the current App Store build.`,
    body: `- **Update prompts**: the desktop app, the \`exponential\` CLI and the Android app now require this release, and each one tells you when it needs updating. iOS keeps working on the current App Store build.
- **Cleanup**: the legacy image upload route, the relay's removed-terminal frames and the device-list poll are retired. Machines have come from the synced registry for a while, so nothing changes in how you pick one.`,
  },
  {
    id: `2026-08-issue-session-resume`,
    date: `2026-08-28`,
    title: `Resume issue sessions exactly`,
    summary: `Resume now works on finished issue and batch sessions too, and it reopens the agent's own transcript instead of whatever ran in that folder last.`,
    body: `- **Resume an issue session**: the Resume button on a finished session now covers issue and batch runs, not just actions and chats, on the machine that ran them. It relaunches the exact conversation the agent had, rather than the folder's latest one.
- **Start coding knows what it resumes**: the desktop Start-coding dialog's "Resume previous session" now reads the session record itself and names the agent it continues.`,
  },
  {
    id: `2026-08-agent-run-summaries`,
    date: `2026-08-27`,
    title: `Agents close out their own runs`,
    summary: `Action, chat and automated runs now end with the agent's own summary and an outcome you can read on any client, and you can pick a finished run back up where it stopped.`,
    body: `- **A run reports back**: when an agent finishes it writes a short summary and one of three outcomes, Done, Blocked or No changes. Runs lists show the outcome at a glance; tap or click a run to read the full summary.
- **Resume**: a finished run can be relaunched on the machine that ran it, from the desktop app, the web app, iOS and Android. It picks up in the same workspace with the agent's own history.
- **Every run in its own workspace**: action and chat runs on the desktop now get a dedicated branch and worktree instead of working in the main clone, and clean ones are tidied up when the run ends.
- **Chore pull requests**: agents can open and merge a pull request that belongs to no issue, so housekeeping work stops landing straight on the default branch. Merging your own pull request no longer ends your session.
- **Leaner agent context**: the tools an agent carries by default shrank to the handful a coding run actually needs, and the rest are looked up on demand.`,
  },
  {
    id: `2026-08-inline-terminal-images`,
    date: `2026-08-27`,
    title: `Inline images in the desktop terminal`,
    summary: `The IDE terminal now renders sixel, kitty and iTerm2 inline images in place, so previews from tools like chafa, img2sixel and kitten icat show up right in the grid.`,
    body: `- **Inline images**: sixel, kitty graphics protocol and iTerm2 inline images render inside the terminal grid, scroll with the scrollback, survive a switch into and out of full-screen programs, and clear with the screen.
- **Pixel-aware replies**: programs that ask the terminal for its pixel size now get real cell metrics, so image tools size their output correctly instead of guessing.
- **Terminal core**: the emulator moved from alacritty_terminal to rio-vt, the VT core behind the Rio terminal, which is what brings the graphics support. Key handling, mouse reporting, selection and live steering behave exactly as before.`,
  },
  {
    id: `2026-08-steadier-live-sessions`,
    date: `2026-08-27`,
    title: `Steadier live sessions`,
    summary: `Live coding sessions on web, iOS and Android now ride out network changes and app switches, the CLI daemon heals itself when it falls behind, and the feedback widget can hide its launcher on demand.`,
    body: `- **Sessions that stay up**: the web, iOS and Android session views reconnect on their own after a network change, a backgrounded app or a dropped socket, with capped, jittered retries instead of a spinner that never ends.
- **No stranded sessions**: a desktop that is told it is too old still ends its coding sessions cleanly instead of leaving them marked as running, and the CLI daemon updates itself immediately when it hits that gate (\`exponential update\` now restarts a running daemon too).
- **Widget**: a new \`setLauncherHidden()\` call hides the launcher while your own UI covers its corner, the edge tab is slimmer, and the docs cover the whole runtime API.
- **Polish**: a calmer Actions list on every client, refreshed product demos in the docs, and the desktop notifications that shipped alongside (see the entry below).`,
  },
  {
    id: `2026-08-desktop-os-notifications`,
    date: `2026-08-27`,
    title: `Desktop notifications`,
    summary: `The desktop app now raises real system notifications when something lands in your inbox, on macOS, Windows and Linux, self-hosted included.`,
    body: `- **Real notifications**: assignments, comments, mentions, status changes, PR activity and support replies show up in your system's notification center the moment they happen. Clicking one opens the issue, the team's Support inbox, or your Inbox.
- **Quiet when it should be**: nothing fires for the history that syncs at first sign-in, what arrived while the app was closed shows up once as a single bundle, a burst of related events collapses into one notification, and an issue you are already looking at stays silent.
- **Your rules apply**: the per-type switches in Account, Notifications decide what may notify at all, and a new "Desktop notifications" toggle above them turns it off for one machine.
- **Works self-hosted**: this is the first push-like channel that needs no cloud service, since it rides the same sync the inbox uses.`,
  },
  {
    id: `2026-08-files-worktree-switcher`,
    date: `2026-08-26`,
    title: `Browse a session's worktree in the desktop app`,
    summary: `The Files tree can now switch from the trunk to any coding session's worktree, and the last compatibility shims for older builds are gone.`,
    body: `- **Worktree switcher**: the Files tree carries a branch dropdown listing the trunk and every coding session's worktree; picking one re-roots the tree, its git status and the file viewer.
- **Rail icons**: a selected tool entry keeps its white icon; the board color now lives on the selection marker only.
- **Start coding dialog**: the tallest picker state no longer shows a sliver of a scrollbar.
- **Cleanup**: the compatibility paths kept for pre-August app builds and older self-hosted servers are retired. Update the desktop app and CLI when prompted; the store apps keep working.`,
  },
  {
    id: `2026-08-mobile-chat-button`,
    date: `2026-08-25`,
    title: `Start a chat from the Agents tab`,
    summary: `On phones the Agents tab now carries a chat button in the corner, so a quick question to an agent is one tap away.`,
    body: `- **One tap**: the round button sits where the new-issue button does on a board, and opens the launcher straight on its Chat tab.
- **Everywhere on mobile**: iOS, Android and the web app on a phone all get it.
- **Same chat as always**: pick a machine, pick a repository, type what you want, and the session opens as soon as your machine takes it.`,
  },
  {
    id: `2026-08-default-device`,
    date: `2026-08-24`,
    title: `Pick a default machine`,
    summary: `Mark one of your machines as the default and every Start coding dialog preselects it instead of whichever one happens to sort first.`,
    body: `- **One toggle**: open a machine's settings from Agents and flip "Default device". A star marks it in the machines list, and only one of your machines can hold it, so turning it on somewhere else moves it.
- **Prefilled everywhere**: starting a coding session, running an action and binding an automation all preselect your default whenever it can take the job. Anything else you pick still wins, and an offline default quietly steps aside for a machine that is online.
- **Everywhere you work**: the toggle and the prefill are on web, the desktop app, iOS and Android, and the choice follows your account across all of them.
- **Shared machines**: a teammate's shared server can still run your sessions, but only machines you own can be your default.`,
  },
  {
    id: `2026-08-live-sessions-stay-connected`,
    date: `2026-08-24`,
    title: `Live sessions stay connected`,
    summary: `Coding sessions keep streaming in the background while you move around the app, and a steering draft survives reconnects on web, iOS and Android.`,
    body: `- **No more reconnect loops**: opening a session again shows the feed instantly; the connection now lives outside the session view, so collapsing the panel or navigating away no longer drops it.
- **Drafts are safe**: text typed into the steering box survives attaching an image, connection blips, navigation and rotation. The box also stays visible while reconnecting; only Send waits for the live stream.
- **Quiet recovery**: when the relay drops a viewer that briefly stalled (like while a file picker is open), the session reconnects silently instead of showing "Disconnected".
- **Web composer**: images can now be dragged onto the steering box, and attaching twice in a row no longer loses the first image.`,
  },
  {
    id: `2026-08-pr-notification-ownership`,
    date: `2026-08-23`,
    title: `No more notifications about your own pull requests`,
    summary: `Opening or merging a pull request on GitHub itself is now credited to your account here, so you stop hearing about your own work.`,
    body: `- **GitHub actions get a name**: a pull request opened or merged on github.com used to arrive as "a pull request was opened", with nobody excluded, so it reached the very person who had just done it. Your GitHub account is now linked when you connect GitHub in team settings, and those events are credited to you and skipped for you.
- **Your agent's work counts as yours**: filing an issue mid-session and having your agent implement it no longer notifies you about the resulting pull request, even when nothing can name who opened it.
- **Shared machines**: the owner of a machine hosting someone else's coding session no longer gets notified about that session's pull requests.
- **No more doubles**: a pull request event can no longer produce two inbox rows when the two paths that report it disagree about who acted.`,
  },
  {
    id: `2026-08-mobile-issue-list-cards`,
    date: `2026-08-23`,
    title: `Calmer issue lists on a phone`,
    summary: `The tinted, pinned status bands on mobile issue lists are gone, and the mobile web list now looks like the native apps.`,
    body: `- **Plain headers**: the status-tinted band the iOS and Android lists picked up last week reads as heavy on a phone. The header is an ordinary row again, on the app background, and it scrolls with its group instead of sticking under the navigation bar.
- **Mobile web matches the apps**: below the desktop breakpoint the issue list is the natives' stack of rounded glass cards in a 16px gutter, with the identifier, label color dots, the assignee avatar on multi-member teams and a chevron. Desktop and the desktop IDE keep their pinned tinted headers and table rows.`,
  },
  {
    id: `2026-08-mobile-lists-create-polish`,
    date: `2026-08-22`,
    title: `Mobile lists, create and menus polished`,
    summary: `Status-grouped issue lists, a faster create flow and glassy native menus land on iOS and Android, plus a simpler emoji picker everywhere.`,
    body: `- **Status headers**: issue lists on iOS and Android now group under tinted status headers, matching the web.
- **Create sheet**: creating an issue on mobile opens the new issue immediately, and "create more" keeps the sheet ready for the next one.
- **Select menus**: pickers and context menus on mobile move to the shared glass components for a more native feel.
- **Emoji picker**: a simpler picker that inserts plain emoji; the separate skin-tone preference is gone.
- **Fixes**: the Android markdown editor no longer jumps while typing, Android steering images render again, and remote plan approval and steering questions are reliable with the newest Claude Code.`,
  },
  {
    id: `2026-08-white-glass-accent`,
    date: `2026-08-22`,
    title: `A calmer, glassier look`,
    summary: `The indigo accent is gone: selections, badges and buttons now use the white glass language on web, desktop, iOS and Android.`,
    body: `- **One selection language**: the selected agent tab, checked rows and pickers now use the same white glass fill on every platform instead of an indigo one on mobile.
- **White accents**: unread dots, count badges, send buttons and the New Issue button switch from indigo to the near-white primary.
- **Merged stays blue**: merged pull requests now use the same status blue everywhere; before, iOS and Android tinted them indigo.
- **iOS controls**: toggles and pickers drop the system tint for the white scheme.
- **Details**: text selection, focus rings, links, diff hunk headers and the desktop's drag and slider accents follow suit.`,
  },
  {
    id: `2026-08-ios-autocomplete-above-keyboard`,
    date: `2026-08-22`,
    title: `iOS @, # and : menus are back`,
    summary: `Typing @, # or : in an iOS issue description opens its picker again instead of doing nothing.`,
    body: `- The candidate menu now rides above the keyboard on every iOS editor. It used to hang off the end of the description, which put it behind the keyboard for anything longer than a couple of lines, so typing \`#\` looked like it did nothing at all.
- Editing a comment far down a long chat had the same problem, and is fixed with it.`,
  },
  {
    id: `2026-08-ios-feed-pin-and-list-edge`,
    date: `2026-08-21`,
    title: `iOS session feed fixes`,
    summary: `Long coding session feeds no longer freeze the iOS app, the "Jump to bottom" pill hides reliably, and issue lists sit flush under the bar on iOS 26.`,
    body: `- **Session freeze**: following a long activity feed could lock the app in a layout loop until iOS closed it; the feed now follows growth without re-entering layout.
- **Jump to bottom**: the pill now reads the real end of the feed, so it no longer lingers after you scroll back down, and the feed re-pins once a scroll settles.
- **Issue lists on iOS 26**: the light band between the navigation bar and the first status header is gone.`,
  },
  {
    id: `2026-08-issue-dialog-and-session-fixes`,
    date: `2026-08-21`,
    title: `Leaner issue dialog, steadier sessions`,
    summary: `The new issue dialog drops its clutter, the editor gets a static insert bar, and coding sessions on iOS no longer crash on long histories.`,
    body: `- **New issue dialog**: the create dialog on web and desktop loses the icon and "create more" chrome; the attachment rail only appears once you add a file.
- **Insert bar**: emoji, image and file buttons sit in a fixed bar under the editor instead of the floating selection rail, so the rail no longer swallows clicks.
- **Icon pickers**: board forms open the icon grid from a compact swatch next to the name field.
- **Agent questions on mobile**: multi-step questions show which step you are on and what you already answered, on iOS and Android.
- **iOS**: reopening a coding session with a long activity history no longer crashes.`,
  },
  {
    id: `2026-08-automations-split`,
    date: `2026-08-21`,
    title: `Automations are their own thing`,
    summary: `Automations moved out of the action editor into their own list, so one action can run on several schedules or events.`,
    body: `- **New automation button**: the Automations tab has its own form. Pick an action, a schedule or an event, the machine it runs on, and optionally pin the agent, model and effort.
- **Many per action**: an action can now carry as many automations as you like, each with its own trigger and device. Action cards show how many target them.
- **Cleaner action editor**: creating or editing an action no longer asks about triggers.
- **Suggestions**: cards say whether a suggestion sets up just an action or an action plus its automation, and the create dialog prefills the trigger.`,
  },
  {
    id: `2026-08-mobile-issue-ref-menu`,
    date: `2026-08-21`,
    title: `Issue links on mobile`,
    summary: `Typing # on iOS opens a proper issue menu with status, identifier and title, and Android shows the status too.`,
    body: `- **iOS issue links**: typing \`#\` in a comment or description now opens a vertical menu under your text, the same one as @mentions and emoji, instead of a cramped horizontal strip that never appeared in the comment composer.
- **Status everywhere**: issue suggestions on iOS and Android lead with the issue's status glyph, matching web and desktop, and show up to eight matches.`,
  },
  {
    id: `2026-08-mobile-glass-ui-icon-pickers`,
    date: `2026-08-21`,
    title: `Mobile polish and compact icon pickers`,
    summary: `Android gets glass inputs and buttons, issue lists pin their status headers cleanly, and icons are picked from a compact swatch on every app.`,
    body: `- **Android look**: one glass text field and glass buttons replace the Material outlines across login, onboarding, issues, filters, search, support and settings.
- **Issue lists**: status headers stick while scrolling on iOS and Android without a stray band under the navigation bar.
- **Icon pickers**: board forms, action editors and the widget launcher show the current icon as a swatch that opens the grid, with a real "No icon" state for optional action inputs.
- **Actions**: the same layout on every app, with section counts and a labeled New action button.
- **iOS labels**: editing or deleting a label from Team settings no longer fails.`,
  },
  {
    id: `2026-08-mobile-editor-fixes`,
    date: `2026-08-20`,
    title: `Mobile editor fixes`,
    summary: `iOS keeps your bold and italic marks through heading changes, and Android link editing and the issue bottom bar behave.`,
    body: `- **iOS editor**: changing a heading or tapping Clear formatting no longer wipes bold, italic and code marks in the paragraph, Clear formatting applies only to the selected text, and heading changes cover every paragraph in the selection.
- **Android links**: editing a link with the caret inside it now updates the whole link instead of corrupting it, and clearing the URL field removes the link.
- **Android issue view**: the floating bottom bar returns after dismissing the keyboard with the back gesture.`,
  },
  {
    id: `2026-08-editor-rail-widget-launcher`,
    date: `2026-08-20`,
    title: `A formatting rail, widget launcher styles, server insights`,
    summary: `Format issue text from a rail on every app, style the feedback widget button, and watch server health on a new admin Performance page.`,
    body: `- **Formatting rail**: the issue description and comment editors on web, desktop, iOS and Android grew a formatting rail: headings, bold, lists, links, code and more, applied to your selection without typing markdown.
- **Widget launcher styles**: the feedback widget button is now configurable per widget: floating button or edge tab, corner or edge position, a picked icon, and separate desktop and mobile choices, with a live preview in widget settings.
- **Admin Performance page**: global admins get a live view of request latencies, Electric shape traffic, database table sizes, notification email flow and relay health.
- **Android editor**: pressing Enter at the end of the description now reliably adds a new line, and the review screen's merge conflict notice was rebuilt to match the app.
- **Remote approvals**: permission prompts an agent raises for dangerous commands now reach the remote steering view even in skip-permissions sessions, so you can approve or deny from your phone.`,
  },
  {
    id: `2026-08-desktop-issue-open-crash`,
    date: `2026-08-19`,
    title: `Desktop hotfix: opening an issue`,
    summary: `Desktop 0.14.17 fixes a crash that closed the app whenever an issue was opened.`,
    body: `- **Desktop crash fix**: opening an issue in the desktop app no longer closes it. The comment composer's emoji button (from the previous release) tripped an internal render check on every issue view; 0.14.17 repairs it, and the desktop app updates itself.`,
  },
  {
    id: `2026-08-comment-files-paused-sessions`,
    date: `2026-08-19`,
    title: `Files on comments, paused sessions, getting started`,
    summary: `Attach images and files to comments, see a coding session as paused while its machine is offline, and a getting-started checklist that finishes itself.`,
    body: `- **Files on comments**: the comment composer now uploads images and files on send, on web, desktop and Android. They render under the comment as image previews and file chips, can be added or removed in edit mode, and stay out of the issue Files rail.
- **Paused sessions**: a coding session whose machine goes offline now reads as paused with the device name, on the Agents rows, the dock, the issue and the session view, instead of an endless starting spinner. The view reconnects by itself when the machine comes back.
- **Getting started**: the checklist in the sidebar and the desktop rail mirrors the same ten steps everywhere, adds a Create an action step for owners, and hides itself once everything is done. No dismiss button to hunt for.
- **Batch merge**: the merge button on a batch session now targets only its own branch's pull request, never a teammate's, after the session's own PR closed unmerged.
- **Mobile web**: the team pages on a phone use the same layout as the native apps, and the avatar menu lost its duplicate Account entry.`,
  },
  {
    id: `2026-08-emoji-picker`,
    date: `2026-08-19`,
    title: `Emoji, everywhere you write`,
    summary: `An emoji picker in the description editor and the comment composer on web, desktop, iOS and Android, plus :shortcode autocomplete.`,
    body: `- **Emoji picker**: a smiley button in the description toolbar and next to the attach button in the comment composer opens a searchable picker on all four apps, with your recent picks first.
- **:shortcode autocomplete**: type a colon and two letters, like :tad, and pick from the suggestions; typing :tada: in full turns into the emoji straight away, the same way mentions and issue references complete.
- **Skin tones**: choose a skin tone once in the picker and every hand and person emoji follows it, on that device.
- **Plain unicode**: emoji are stored as ordinary characters in the markdown, so an emoji added on one app renders the same on every other and in email.`,
  },
  {
    id: `2026-08-per-user-repo-sharing`,
    date: `2026-08-19`,
    title: `Your repos, shared with the team`,
    summary: `Every member connects their own GitHub repos and shares them with the team, and stale GitHub accounts finally show a Disconnect button.`,
    body: `- **Per-user repo sharing**: any member can now connect GitHub and add repositories, not just owners. You see and connect the repos your own GitHub account can access; connecting one shares it with the team so everyone can code on it.
- **Shared by**: repository rows now show who shared them. The sharer and team owners manage a repo (remove it, pin its default branch); everyone else codes on it.
- **Disconnect stale accounts**: a linked GitHub account that no reconnect can refresh now shows a visible Disconnect button for owners instead of warning forever.
- **Reconnect self-heals**: reconnecting GitHub as an owner also cleans up orphaned account links left behind by old versions, so the reconnect warning actually goes away.`,
  },
  {
    id: `2026-08-action-automations`,
    date: `2026-08-18`,
    title: `Actions run themselves`,
    summary: `Give an action a schedule or an issue-event trigger and a device of yours runs it, plus a tabbed Actions surface with suggestions.`,
    body: `- **Schedules**: run an action every day, week, or month at a time you pick. The run happens on a device you choose, in its local time, and a run missed while the machine was off fires once when it comes back.
- **Event triggers**: start an action when issues change, on creation, status moves, assignee or priority changes, label adds, or pull request opens and merges, with optional board, label, priority, and status filters. Changes that arrive together batch into one run.
- **Runs stay local**: your desktop app or the exponential daemon watches its own sync and starts the run itself. There is no server-side runner, and automated runs carry an Automated badge everywhere.
- **A tabbed Actions surface**: Actions, Automations, and Suggestions tabs on all four apps. The Automations tab shows every trigger, its device, the next run, and recent automated runs.
- **Suggestions**: eight ready-made action ideas, from a daily standup digest to a label janitor. One tap prefills the action creator.
- **Multi-line inputs**: actions can now declare textarea inputs, and the action editor's description grew into one.`,
  },
  {
    id: `2026-08-motion-pass`,
    date: `2026-08-17`,
    title: `Everything moves`,
    summary: `Panels slide, lists reorder, and tabs travel, on all four apps and in one shared timing.`,
    body: `- **Panels slide**: the coding panel on web and the terminal dock in the desktop IDE now open and close with a slide instead of jumping the page. The IDE's left rail expands and collapses the same way, and dragging either one to resize still tracks your pointer exactly.
- **Lists that reorder**: changing an issue's status or a filter now moves rows to where they landed on iOS and Android, instead of having them appear somewhere else.
- **Navigation with direction**: the bottom tab bar's selection travels between tabs, and the first-run setup steps slide forward and back on both phones.
- **One shared timing**: every app now animates on the same three durations and curves, so the same action feels the same everywhere.
- **Respects your settings**: turning on Reduce Motion (iOS), Remove animations (Android) or the browser's reduced-motion preference now switches these off. Android had no such handling before.`,
  },
  {
    id: `2026-08-git-history-view`,
    date: `2026-08-17`,
    title: `Git history in the desktop IDE`,
    summary: `See your repo's commit graph in Source Control, and push safely when trunk has moved on.`,
    body: `- **Commit graph**: Source Control in the desktop IDE now shows the repo's history as a lane graph, including remote branches, with paging for deep histories.
- **Push through a diverged trunk**: commit and push now walks you through a guided rebase when your trunk is both ahead of and behind the remote, instead of failing with a raw git error.
- **Fixes**: the board settings color picker no longer clips at the dialog edge, and steering a session with image attachments can no longer stall the live connection to your phone.`,
  },
  {
    id: `2026-08-selectable-desktop-text`,
    date: `2026-08-16`,
    title: `Selectable text in the desktop IDE`,
    summary: `Select and copy read-only text anywhere in the desktop app, riding a major rendering engine upgrade.`,
    body: `- **Select and copy**: issue descriptions, comments, and file previews in the desktop IDE are now selectable, with sweeps that run across several comments at once. Copying a selected description yields its markdown source, ready to paste anywhere markdown goes.
- **Rendering engine upgrade**: the desktop app moved to the newest UI framework release, bringing correct orientation for photos straight off a phone, IME composition fixes for CJK input, smoother scrolling, and a fix for a class of text layout glitches at very wide windows.`,
  },
  {
    id: `2026-08-steering-images`,
    date: `2026-08-16`,
    title: `Steering images and archivable boards`,
    summary: `Attach screenshots to a live coding session, archive boards you are done with, and steer the newest agent CLIs reliably again.`,
    body: `- **Images in steering**: the session composer now takes up to four images per message via the new attach button (or paste, on web). The machine running the session hands them to the agent as local files, so it sees exactly what you see, and they render inline in the session feed on every app.
- **Archive boards**: owners can archive a board from its settings on web and desktop. An archived board and its whole history disappear from every app until you unarchive it, and nothing is deleted.
- **Steering fixes**: permission prompts from the newest Claude Code versions are answerable again from your phone, including questions that take a typed reply.
- **Offline banner in the IDE**: the desktop app now says when it can't reach the server and is showing cached data, with a one-tap retry.
- **Leaner web composer**: the Esc button is gone; killing the session remains available from the session header.`,
  },
  {
    id: `2026-08-review-hardening-wave`,
    date: `2026-08-15`,
    title: `Stability wave: 40+ fixes across every app`,
    summary: `A deep code review turned into a wave of correctness, performance, and security fixes on web, desktop, iOS, and Android.`,
    body: `- **Merging wraps up the session**: merging a PR now ends its live coding session on every path (webhook, poller, or the Merge button), so machines stop working on branches that already landed.
- **Faster lists**: big boards render instantly on web (virtualized) and much cheaper on desktop; steering a session no longer replays its whole history frame by frame.
- **Editor fixes**: bracket-heavy lines no longer freeze the desktop editor, nested numbered lists keep their numbering on Android, and image alt text with brackets parses correctly.
- **Sync and auth hardening**: attachment storage recovers after a hiccup instead of sticking until restart, login rate limiting is on in production, and a batch of rare account/session edge cases are closed.`,
  },
  {
    id: `2026-08-agent-bug-reports`,
    date: `2026-08-14`,
    title: `Agent bug reports and richer feedback details`,
    summary: `Coding agents can file Exponential bug reports straight from a session, and feedback metadata now shows on every platform.`,
    body: `- **Report bugs from a session**: agents connected over MCP get a report tool that files bugs about Exponential directly to us, credited to you so you get the resolution email. Issues filed this way carry an Agent origin chip.
- **Feedback details everywhere**: the reporter, page, and device details on widget-filed issues now show in the desktop IDE and as an expandable card on mobile, not just on web.`,
  },
  {
    id: `2026-08-pr-notification-attribution`,
    date: `2026-08-13`,
    title: `Better PR notifications`,
    summary: `PR notifications now credit the person who started the work, plus fixes across desktop and mobile.`,
    body: `- **PR notifications attributed**: when an agent opens or merges a PR, the notification now names the person who asked for it, skips notifying them about their own action, and no longer double-fires.
- **IDE**: deleting an issue now closes its open tabs cleanly instead of leaving a dead "not found" tab.
- **Mobile**: the assignee picker and @-mentions only offer current team members.
- **Device settings**: machine settings edited from web or mobile now reach the machine in about a second instead of on the next heartbeat.`,
  },
  {
    id: `2026-08-device-settings-everywhere`,
    date: `2026-08-12`,
    title: `Device settings, remote worktrees, and resume from anywhere`,
    summary: `Every machine gets a proper settings view on all four apps: rename, share, edit its agent defaults even while it is offline, manage its worktrees remotely, and resume sessions from web and mobile.`,
    body: `- **Device settings view**: the Edit entry on a machine opens a full settings dialog (bottom sheet on mobile) with its name, team sharing, agent defaults, and worktrees in one place.
- **Defaults editable from anywhere**: a machine's per-agent model, effort, and permission defaults now live on the server; edit them from web or your phone even while the machine is offline and it converges when it comes back.
- **Remote worktree cleanup**: see every worktree a machine holds, remove one, or prune everything already merged; commands queued against an offline machine run on its return.
- **Resume from web and mobile**: starting coding on an issue that already has a worktree offers "Resume previous session" outside the desktop app too.
- **Live machine list**: machines now sync in realtime instead of polling, with online status derived from their heartbeats.`,
  },
  {
    id: `2026-08-worktree-autoclean`,
    date: `2026-08-11`,
    title: `Tidy worktrees and a reworked Actions view`,
    summary: `The desktop IDE now cleans up landed worktrees and stale branches automatically, and its Actions surface matches the web agents page.`,
    body: `- **Worktree auto-clean**: landed session worktrees and their branches are pruned automatically once git confirms the work is in the default branch; anything with uncommitted or unpushed work always survives.
- **Actions as cards**: the desktop Actions surface is now the web agents page 1:1, with a card grid, owner edit dialog, and Run on every card.
- **Safer file previews**: binary files no longer freeze the viewer; the placeholder offers opening the file in its default app or revealing it in your file manager.
- **Smarter PR notifications**: pull request activity from your own agent no longer pings you, and webhook events are attributed to the session owner.`,
  },
  {
    id: `2026-08-pi-plan-mode`,
    date: `2026-08-10`,
    title: `Plan mode for pi`,
    summary: `pi sessions can now start in plan mode: the agent investigates read-only, proposes a plan, and waits for your approval before touching code.`,
    body: `- **Plan-first pi runs**: the launcher injects a plan-mode extension that blocks edits until you approve the plan pi presents in its terminal dialog.
- **Approve from anywhere**: the plan shows up as the familiar plan card in the session view, answerable from web, iOS, and Android.
- **Per-agent default**: pi gets its own Plan mode toggle under Settings, Agents on the desktop, on by default like Claude's.
- **Pin a default branch**: repository settings on web and desktop can pin the branch coding sessions branch from and PRs target, overriding GitHub's default everywhere.`,
  },
  {
    id: `2026-08-remote-permission-approval`,
    date: `2026-08-09`,
    title: `Approve agent permissions from anywhere`,
    summary: `Permission and approval prompts are now answerable from web, iOS, and Android instead of pausing the session until you reach the machine.`,
    body: `- **Claude permission prompts**: sessions started without permission bypass surface the "Do you want to proceed?" dialog as an answerable card in the steer view, with the dialog's real options.
- **Codex approvals**: command, edit, and network-access approval modals are answerable remotely the same way.
- **Steer with words instead**: sending a message while a prompt is up dismisses it safely and delivers your text as the "tell the agent what to do differently" feedback.
- **Settings slide into the sidebar**: team settings now open as a slide-in navigation in the sidebar on web and desktop instead of a separate page rail.`,
  },
  {
    id: `2026-08-machine-launch-defaults`,
    date: `2026-08-08`,
    title: `Start coding with your machine's own defaults`,
    summary: `The remote Start coding dialog now pre-fills the model, effort, plan mode, and permission settings you configured on the machine you pick.`,
    body: `- **Machine defaults everywhere**: pick a desktop or server in the Start coding dialog on web, iOS, or Android and it loads that machine's saved per-agent defaults, including plan mode and permission bypass.
- **Per agent**: switching the agent tab re-seeds model, effort, and toggles from the selected machine's settings for that agent.
- **Live**: change a default in the desktop app's agent settings and remote dialogs pick it up right away.`,
  },
  {
    id: `2026-08-one-status-order`,
    date: `2026-08-08`,
    title: `Statuses read the same everywhere`,
    summary: `Issue lists now group statuses in the order your settings page lays them out, on web, desktop, iOS, and Android.`,
    body: `- **One status order**: issue lists group by status in the same order the statuses settings page shows, starting with the unstarted statuses instead of the started ones.
- **Everywhere at once**: lists, status pickers, and the settings page all read the same top to bottom, on all four apps.`,
  },
  {
    id: `2026-08-device-sharing-remote-login`,
    date: `2026-08-07`,
    title: `Shared machines, remote sign-in, and widget themes`,
    summary: `Share a server machine with your team for remote coding sessions, sign the agent CLI in from anywhere when a session asks for it, and give the feedback widget your own theme and labels.`,
    body: `- **Share a machine with your team**: mark a server device as shared and teammates can start coding sessions on it, each run owned and steered by whoever started it.
- **Remote sign-in**: when the agent CLI on a remote machine needs a login, the sign-in link surfaces in the live session feed so you can authorize without walking over.
- **Widget themes and labels**: the feedback widget takes light, dark, or auto themes with custom colors, and reporters can tag their feedback with labels you pick.
- **Create actions anywhere**: a New action button on the Agents page starts the creator run that writes the action for you.
- **Consistent move confirms**: moving an issue to another board asks the same way from the list menu and the detail sidebar.`,
  },
  {
    id: `2026-08-unified-settings-api-keys`,
    date: `2026-08-07`,
    title: `One settings page, API keys, and a skill for your agents`,
    summary: `Team and account settings merge into one page with a settings button next to your name, personal API keys get a self-service section, and agents can read SKILL.md and set custom statuses over MCP.`,
    body: `- **One settings page**: account, notifications, and API keys now live in a Personal group inside the settings page, on web and desktop, and the web settings button moved to the sidebar bottom next to your name.
- **Personal API keys**: create and revoke expu_ keys under Settings, for MCP clients, scripts, and non-interactive CLI logins via EXP_TOKEN.
- **Custom statuses over MCP**: agents can list a team's statuses and set them precisely with statusId when updating issues.
- **SKILL.md for agents**: exponential.at/SKILL.md gives any coding agent the full picture of the product, the MCP server, the CLI, and the feedback widget.
- **CLI sign-in**: password login is gone; use the device code flow, or an API key via EXP_TOKEN for scripts.`,
  },
  {
    id: `2026-08-board-rename-widget-pictures`,
    date: `2026-08-05`,
    title: `Rename boards, attach pictures to feedback`,
    summary: `Boards can be renamed in place, the feedback widget accepts picture attachments, and machines with an outdated daemon get a one-click update button.`,
    body: `- **Rename boards**: a gear on the sidebar board row opens board settings, so owners can rename a board without leaving the list, on web and desktop.
- **Pictures in feedback**: the feedback widget now takes up to three picture attachments alongside the screenshot, and large submissions no longer fail with an opaque network error.
- **Update your machines**: the machines list shows an Update button for devices running an outdated daemon, and it triggers the self-update remotely.
- **Issue page polish**: the assignee name no longer gets cut off mid-word, long label names ellipsize in the sidebar, and status pickers list statuses in their settings order.`,
  },
  {
    id: `2026-08-issue-link-chips`,
    date: `2026-08-05`,
    title: `Issue links become chips`,
    summary: `Issue references render as live status chips, the issue page gets a cleaner header with a sticky toolbar, and dropped files land right where you drop them.`,
    body: `- **Issue link chips**: #ABC-123 references in descriptions and comments now render as chips showing the linked issue's status, on web and desktop.
- **Cleaner issue page**: the title and formatting toolbar stay pinned while you scroll, and the desktop app folds the old right sidebar into a compact header.
- **Drop files in place**: files dragged into the editor insert at the drop position, and images can be dragged to reorder them.
- **Activity feed**: a "created the issue" row now leads the timeline.
- **Desktop**: the About page's licence notices no longer freeze the app while opening.`,
  },
  {
    id: `2026-08-desktop-windows-tools`,
    date: `2026-08-05`,
    title: `The desktop app finds your tools on Windows`,
    summary: `Windows now picks up a freshly installed git or Claude without a restart, background git calls no longer flash console windows, and sign-in shows the right methods immediately.`,
    body: `- **Windows tool detection**: Check tools now sees a just-installed git or Claude without restarting the app, and the native Claude installer's claude.exe is found reliably.
- **No more console flashes**: background git and probe commands on Windows run hidden instead of flashing terminal windows.
- **Sign-in without the flash**: the desktop login no longer shows a password form briefly before the real sign-in methods load.
- **Search dialog**: the desktop search dialog is dismissable by clicking outside and keeps a sensible height on long result lists.`,
  },
  {
    id: `2026-08-mobile-login-and-batch-bar`,
    date: `2026-08-04`,
    title: `Mobile stays signed in`,
    summary: `The iOS app no longer loses your session on restart, the mobile multi-select bar floats above the bottom menu, and the welcome screen signs you in directly.`,
    body: `- **Staying signed in**: the iOS app could lose its session on every restart. The cause is fixed and the release pipeline now verifies every build before upload.
- **Floating multi-select**: selecting issues on iOS and Android no longer pushes the list down; the action bar floats above the bottom menu.
- **Direct sign-in**: the mobile welcome screen shows Continue with Apple and Google immediately, with self-hosted servers one tap away.
- **Share sheet polish**: sharing into the app while signed out no longer shows two Cancel buttons.`,
  },
  {
    id: `2026-08-exponential-cli-servers`,
    date: `2026-08-03`,
    title: `Run coding agents on your own servers`,
    summary: `The new exponential CLI turns any Linux or macOS machine into a registered agent runner: install with one command, sign in with a device code, and start sessions on it from the web.`,
    body: `- **The exponential CLI**: a headless companion to the desktop app. Install it with one command, sign in with a device code from any browser, and run coding sessions and actions from your terminal with the same three agents.
- **Registered machines**: every client now shows all of your machines, desktops and servers alike, with live online state, a last-seen time when offline, and each machine's version. Rename or remove them from the overflow menu.
- **Add server**: a copyable one-liner installs the CLI on a server and registers it to your account; the daemon picks up remote starts exactly like the desktop app, including live steering and activity.
- **Stays current**: the CLI offers automatic updates on first run, restarts itself on new releases only while idle, and each server row has an Update button that triggers an update remotely.`,
  },
  {
    id: `2026-08-digest-schedule-mobile-polish`,
    date: `2026-08-01`,
    title: `Email digests keep to your schedule`,
    summary: `Notification emails now wait for your chosen digest hour, comment editing is author-only everywhere, and the Agents surface shows just your own sessions.`,
    body: `- **Digest timing fixed**: notification emails no longer go out minutes after a notification arrives; the daily digest waits for your chosen hour and bundles everything still unread.
- **Author-only comments**: editing and deleting a comment is now reserved for its author on every client.
- **Your agents only**: the Agents list, tab dots, and counts show only your own coding sessions; the coding-now badge on issues still covers the whole team.
- **Mobile polish**: switching boards refreshes instantly, action icon inputs use the curated icon picker, comment rows lost their stray padding, and the Android app is a smaller download.`,
  },
  {
    id: `2026-08-mobile-session-recovery`,
    date: `2026-08-01`,
    title: `Mobile apps recover from a signed-out session`,
    summary: `If your session is removed on the server, iOS and Android now return you to the login screen instead of getting stuck on an error.`,
    body: `- **Session recovery**: when the server no longer recognizes your session (for example after an account was removed), the mobile apps now sign that account out locally and land on the login screen, matching the desktop app.
- **Onboarding escape hatch**: the first-run wizard's error cards gained a Sign out button, so a connection stuck on an error is never a dead end.`,
  },
  {
    id: `2026-08-github-connect-polish`,
    date: `2026-08-01`,
    title: `Smoother GitHub connect and steadier steering`,
    summary: `Connecting GitHub from mobile now continues straight to the install page, remote steering question cards stopped jumping, and copy got a polish everywhere.`,
    body: `- **GitHub connect on mobile**: if the GitHub app isn't installed yet, connecting from iOS or Android onboarding and settings now continues straight to the install page instead of stopping on an error.
- **Steadier steering**: question cards from remotely steered coding sessions no longer jump or go missing when the terminal picker overflows the pane.
- **Polish**: crisper avatar initials on mobile and clearer wording across all apps, the widget, and the marketing site.`,
  },
  {
    id: `2026-07-about-licenses`,
    date: `2026-07-31`,
    title: `About screens with open-source acknowledgements`,
    summary: `Every app now has an About surface: version, source and license links, and the full third-party license notices bundled with that build.`,
    body: `- **About everywhere**: the desktop IDE (Settings → About), iOS and Android (Settings → General → About) and the web app (user menu → About) now show what you're running, with links to the source code and the Apache-2.0 license.
- **Third-party licenses**: each build ships and displays the complete license notices for the open-source components it bundles; on the web they're also downloadable at /NOTICES.txt.
- **Version at a glance**: desktop and mobile show their build version right on the About row.`,
  },
  {
    id: `2026-07-codex-pi-steering`,
    date: `2026-07-31`,
    title: `Watch and steer Codex and Pi sessions`,
    summary: `Codex and Pi coding sessions now stream a live activity feed (prompts, tool calls, questions, diffs) and take steering messages from web and mobile, just like Claude.`,
    body: `- **Codex sessions go live**: watching a Codex session from web or mobile now shows the agent's narration, tool calls, your prompts, and worktree diffs as they happen, instead of an empty feed. Codex questions appear as cards in the feed; answer them by replying in chat. Approval prompts are still answered in the desktop terminal.
- **Pi sessions too**: Pi sessions report the same live activity, and steering messages are delivered through Pi's own message queue. Sent mid-run they arrive at the next tool boundary; sent while idle they start a new turn.
- **Needs-input badges everywhere**: Codex and Pi sessions now flip the "Needs input" badge when they finish a turn or wait on a question, so you can tell from any device when the agent is parked.`,
  },
  {
    id: `2026-07-claim-flow-digest-hour`,
    date: `2026-07-31`,
    title: `Pick exactly what GitHub connects, and when email arrives`,
    summary: `The GitHub claim page now links and unlinks installations in one save, email digests arrive at your preferred hour in your timezone, and the desktop IDE got sturdier session and repo management.`,
    body: `- **GitHub claims, refined**: connecting GitHub now shows every installation you control and saves links and unlinks together in one step; the desktop app hands you straight back when you finish in the browser.
- **Digest hour**: the unread-notification email digest now sends at your preferred hour in your own timezone. The desktop app picks up your system timezone automatically; adjust both in notification settings.
- **Desktop IDE**: "Merge and close" ends the session before merging, so Fix conflicts is available immediately if the merge fails; local repositories and worktrees are manageable from Settings, with live coding sessions protected from accidental removal.
- **First-party analytics on the cloud**: app.exponential.at now measures its signup funnel with cookieless first-party counters; self-hosted instances record nothing. Details on the privacy page.`,
  },
  {
    id: `2026-07-desktop-onboarding`,
    date: `2026-07-30`,
    title: `A guided start in the desktop IDE`,
    summary: `The desktop app now walks first-run users from team to board to a working toolchain, with a setup doctor that says exactly what's missing.`,
    body: `- **First-run wizard**: a fresh desktop install now guides you through creating or joining a team, setting up your first board (with optional GitHub repository connect), and getting your coding tools ready, so you never land in an empty window.
- **Setup doctor**: Settings → Tools gained a doctor panel that probes git and every coding agent (Claude, Codex, Pi), with per-tool install hints and inline path overrides. The onboarding tools step uses the same panel, and existing installs see it once after updating.
- **Honest start-coding buttons**: with no agent installed, Start-coding affordances are disabled with an explanation instead of failing later, and the device stays out of remote-start pickers until an agent is available.
- **Clone failures surface**: a failed repository clone now shows its error and a Retry button in Source Control, and retries automatically once git is installed.`,
  },
  {
    id: `2026-07-github-connect-selfheal`,
    date: `2026-07-30`,
    title: `GitHub connections that fix themselves`,
    summary: `Stale GitHub links now heal on reconnect, fresh installs stop losing their repos, and adding a repository got an explicit Add button with visible errors.`,
    body: `- **Stale links heal themselves**: a leftover connection to a GitHub account you don't control (and the eternal "Reconnect GitHub" warning it caused) is now cleaned up automatically the next time you reconnect, and the warning names the affected account. The account list, with its disconnect button, stays visible while the warning shows.
- **Fresh installs keep their repos**: connecting a brand-new GitHub installation could race GitHub's own bookkeeping and come back with zero repositories until a manual reconnect. The connect flow now rides that out.
- **A real Add button**: the Add-repository dialog selects on click and connects via an explicit **Add repository** button; failures show inside the dialog instead of vanishing with it, and the double-scrolling is gone.
- **Suspended installations say so**: all four apps now distinguish a GitHub-side App suspension (fix it on GitHub) from a stale connection (reconnect), instead of nudging the wrong fix or, on desktop, showing a bogus "repository limit reached" upsell.
- **Mobile connect works signed-in-natively**: connecting GitHub from iOS/Android no longer requires a separate web login in the in-app browser, and every connect outcome hands you back to the app.`,
  },
  {
    id: `2026-07-selfhost-default-no-dogfood`,
    date: `2026-07-30`,
    title: `Self-hosted by default, no more special boards`,
    summary: `Fresh instances start truly empty (no seeded teams, boards, or widgets), and self-hosted mode no longer needs a flag.`,
    body: `- **Self-hosted is the default**: the \`SELF_HOSTED\` flag is gone; every plan limit is off unless the deployment explicitly opts into cloud mode. Existing self-host setups keep working without changes.
- **No seeded content**: the boot-time feedback team, board, and widget bootstrap has been removed entirely. What you create is all there is.
- **Protected boards are gone**: every board behaves the same now. Owners can delete any board, and its repository can always be changed.`,
  },
  {
    id: `2026-07-github-claim-ownership`,
    date: `2026-07-30`,
    title: `GitHub connections locked to owners`,
    summary: `Connecting GitHub now requires owning the installation. Collaborator access on someone else's repos can no longer claim their account for your team.`,
    body: `- **Ownership-verified connections**: connecting GitHub to a team now proves you control the installation. Personal installations must belong to the GitHub account you authorize, and organization installations require an active org membership. Being a collaborator on someone else's repository no longer surfaces their account or repositories in your team.
- **A way out of every dead end**: if the account you authorized has no installation of its own, the connect flow now explains exactly what happened and offers a one-click **Install on GitHub** button that takes you to GitHub's account and repository selection.
- **One-time approval for organizations**: the GitHub App now asks for read-only organization-members access (used solely to verify your membership); org installations need to approve the updated permissions once.`,
  },
  {
    id: `2026-07-merge-and-close-fix`,
    date: `2026-07-30`,
    title: `Merges unstuck`,
    summary: `Cloud PR merges could fail with a database error. That's fixed, and finished subagent tabs now tidy up after themselves.`,
    body: `- **"Merge and close" works again**: a skipped schema migration made every PR merge on the cloud fail with a database error (and left the session's terminal open). The migration now applies correctly, and a new guard test keeps migration ordering honest so this class of bug can't sneak back in.
- **Subagent tabs clean up**: completed subagents (like quick explore runs) no longer linger in the desktop session view after they finish.
- **A fresh coat of paint for the homepage movie**: the exponential.at hero video now matches the app's glassy design, pixel for pixel.`,
  },
  {
    id: `2026-07-session-close-on-merge`,
    date: `2026-07-29`,
    title: `Sessions survive the merge`,
    summary: `Merging a PR no longer kills the coding session. Close it when you're done, with the new "Merge and close" button.`,
    body: `- **Merge without losing the session**: merging an agent's PR used to end its coding session immediately. Now the session parks in a new **Merged** state and stays fully alive: keep steering it, ask follow-up questions, or let it finish cleanup.
- **"Merge and close"**: every live session row (web, desktop, iOS, Android) gets an explicit button that merges the PR *and* tears the session down in one step, for when you really are done.
- All other merge buttons are now merge-only and leave the session running.`,
  },
  {
    id: `2026-07-steering-subagents`,
    date: `2026-07-29`,
    title: `Watch subagents work, live`,
    summary: `Agent sessions show every subagent as its own tab on web, desktop, iOS, and Android.`,
    body: `- **Subagent tabs**: when your coding agent fans out into subagents, the live session view gives each one its own tab with a readable name and its tool activity, instead of a flood of anonymous "agent" cards. Works on all four clients.
- **Queued follow-ups show up**: messages you send while the agent is busy now appear in the session feed instead of vanishing until the agent picks them up.
- **A steadier "Needs input" badge**: the desktop no longer flags a session as waiting while a background subagent is still working, and the badge retries until it lands.
- **Live images in the IDE**: images in issue descriptions render the moment their upload finishes, including ones pasted from another device.
- **Actions remember their repository**: running a saved action pre-fills its bound repo in the run dialog on every client.`,
  },
  {
    id: `2026-07-apache-2`,
    date: `2026-07-29`,
    title: `Exponential is now open source`,
    summary: `The whole repo moved to Apache-2.0. Self-hosting is free for everyone, with optional Enterprise Support.`,
    body: `- **Apache-2.0, fully open source**: the Exponential Small Team License is gone. Read it, change it, and self-host it in production for free, at any company size.
- **No more headcount math**: the 10-person limit and the mandatory commercial license are deleted. Nothing changes for cloud plans.
- **Enterprise Support is now an optional add-on**: self-hosters who want an SLA, priority support, deployment help, or custom development can get a support contract at the same published prices.
- One honest caveat remains: self-hosted instances can't push notifications to the store mobile apps (they're built against our Firebase project). Web and desktop are fully featured either way.`,
  },
  {
    id: `2026-07-selfhost-and-billing-portal`,
    date: `2026-07-29`,
    title: `Self-host with one docker compose`,
    summary: `A pinnable self-host image with an agent-followable install guide, a customer billing portal, and a faster desktop IDE.`,
    body: `- **Self-hosting is now a docker pull**: the cloud and self-host builds are the same published image, pinned by version, with a minimal compose file and an INSTALL.md your coding agent can follow end to end. Free for companies under 10 people.
- **Manage billing yourself**: team owners can open a customer portal from team settings → Billing to view invoices and update payment details.
- **Answering agent questions from your phone is reliable now**: plan approvals and question picks from iOS/Android land on the desktop with a visible confirmation, and retry automatically instead of silently vanishing.
- **Desktop IDE polish**: git history on big repos scrolls smoothly, a merged PR pulls master onto every IDE immediately, a parked trunk (detached head, local commits, dirt) now says so instead of going silently stale, and the repositories settings page looks the same on every platform.
- Attach any file straight from the editor toolbar on web and desktop.`,
  },
  {
    id: `2026-07-new-pricing`,
    date: `2026-07-28`,
    title: `New pricing: bring two friends`,
    summary: `The free plan now has 3 seats, and the paid tiers collapsed into one Team plan with everything included.`,
    body: `- **Free is a team now**: every free team gets **3 seats** instead of 1, with the same 250 MB of attachment storage and a feedback widget. Real-time collaboration is the point of Exponential; now you can try it without paying.
- **One paid plan**: Pro and Business merged into a single **Team** plan at **€15/seat/mo**, or **€12/seat/mo billed yearly**. Everything is included: 10 GB attachment storage, unlimited feedback widgets, the helpdesk & support inbox, and priority support. Existing complimentary tiers carry over automatically.
- **Self-hosting stays free under 10 people**, and commercial self-host licensing now has published pricing instead of "email us".
- Enterprise needs (SSO, SLA, DPA, self-host contracts) live behind one Talk-to-us line instead of a fourth plan card.`,
  },
  {
    id: `2026-07-one-way-to-attach`,
    date: `2026-07-28`,
    title: `One way to attach, on every screen`,
    summary: `Mobile stops asking whether a file is an image, and the issue page loses its clutter.`,
    body: `- **One attach button on iOS and Android**: attachments arrived with their own paperclip next to the description's image button, so adding something to an issue meant guessing which of two gestures to use, and picking an image through the paperclip dead-ended in an error. The description toolbar's button now offers Files or Photo library and sorts the pick itself: an image goes into the description, anything else becomes an attachment. The paperclip is gone.
- **New issues take files too**: attaching a file while composing a new issue now holds it as a draft and uploads it the moment the issue is created, exactly like draft images already worked.
- **No more empty Files block**: an issue with nothing attached shows nothing at all instead of a permanent "No files attached" row. Failed uploads still show up so you can retry them.
- **A calmer issue page**: the rule above Activity now spans the full pane on web and desktop, the linked PR row runs the full width instead of hugging its text, and the mobile issue menu is a single \`…\` that holds Share, notifications and Move to board, with words instead of an ambiguous bell.
- **Status settings say less**: the issue-statuses pane dropped the explanatory paragraphs the rows already made obvious, the two cards no longer sit flush against each other, and the PR-automation pickers line up.`,
  },
  {
    id: `2026-07-custom-statuses`,
    date: `2026-07-28`,
    title: `Statuses that match how you work`,
    summary: `Build your own issue statuses per team, and decide what opening or merging a PR does to them.`,
    body: `- **Custom issue statuses**: a team can now add its own statuses next to the seven built-in ones. Each new status picks a category (Backlog, Unstarted, Started, Completed, Cancelled), a name and a color; up to four Started statuses get their own progress-clock icons. Built-ins stay put (they can be reordered inside their category but never renamed or deleted), and every app groups, sorts and filters by your statuses identically. Manage them in team settings on web or in the IDE.
- **Deleting a status always asks where its issues go**: one consistent dialog on web and desktop, with the real count of affected issues (including issues on boards in the trash, which your apps never see).
- **PR automation is yours to configure**: opening a PR moved issues to In Review and merging completed them. Now each team picks which status a PR open or merge sets, or turns either off entirely. The defaults are unchanged, so nothing moves unless you change it.
- **Merge failures you can actually read**: a merge that hits a conflict now says so inline on web, iOS and Android, right where you tapped, with a Fix conflicts button beside it instead of a message hidden behind the navigation bar.
- **Issue chips in the mobile editors**: typing \`#EXP-42\` in a description on iOS or Android now renders as a chip with the issue's title, and the \`#\` suggestion list stays where it belongs and can be dismissed.
- **Consistent icons everywhere**: the settings pages in the web app and the IDE now draw from one shared icon set, so the same section no longer wears two different glyphs.
- **Desktop IDE**: terminal tabs of a coding session show the issue's status, identifier and live title, and reveal a Merge PR button on hover; the tab strip now runs to the right edge and only collapses into "+N" when a tab genuinely does not fit.`,
  },
  {
    id: `2026-07-attach-any-file`,
    date: `2026-07-27`,
    title: `Attach any file`,
    summary: `Issues now take PDFs, videos and other files, plus seamless steering and a rounder IDE.`,
    body: `- **Attach more than screenshots**: issues and comments now take any file up to 50MB. PDFs, videos, audio, logs, archives. A new Files section on the issue collects them, and team owners get a Storage pane in settings that shows what is using space and can sweep images nothing references anymore.
- **Steering without ceremony**: the "Remote steering" banner and its Take over button are gone. A live coding session is now visible and steerable only from the account that started it; teammates see the synced status badge instead. Update your apps. Builds from before this release degrade to a read-only view of their own sessions until updated.
- **Issue chips show their title**: a \`#EXP-42\` mention now renders the issue's title alongside the identifier in every editor and comment, and typing \`=>\` or \`->\` turns into a real arrow.
- **Safari menus fixed**: dropdown submenus (like Delete issue → Confirm delete) were invisible in Safari.
- **Desktop IDE polish**: tab chips show issue identifiers with smarter overflow, your account avatar shows up in the rail, dialogs feel native on every platform, and a conflicted issue offers its Fix conflicts button right on the detail page.`,
  },
  {
    id: `2026-07-instant-sync-on-open`,
    date: `2026-07-27`,
    title: `Current the moment you open it`,
    summary: `Opening the app used to show ten-second-old data. All three apps now sync over one connection instead of fifteen.`,
    body: `- **No more ten-second wait**: opening iOS, Android or the desktop app showed you the state from before you closed it, and only caught up around ten seconds later. Each of the fifteen synced tables was opening its own connection, so every launch fired fifteen simultaneous DNS lookups and TLS handshakes at once. Enough of them failed that the retries were the delay. All three apps now put every table on a single HTTP/2 connection.
- **A VPN or a waking radio costs a second**: a connection that is not usable *yet* used to be treated like a server error, parking sync on a backoff of up to thirty seconds long after the network had come back. Those failures now retry immediately, and Android additionally wakes sync when a VPN finishes connecting.
- **"Syncing…" tells the truth**: on Android the indicator used to disappear on a fifteen-second timer whether or not anything had synced, and pull-to-refresh always spun for a full five seconds. Both now finish as soon as the server confirms you are up to date.
- **Smaller downloads**: sync responses are compressed for clients that support it, which mostly shows up the first time a device populates its cache.`,
  },
  {
    id: `2026-07-subscription-belongs-to-team`,
    date: `2026-07-27`,
    title: `Your plan belongs to the team`,
    summary: `Deleting an account no longer cancels a shared team's paid plan, and you can cancel a subscription in-app.`,
    body: `- **A shared team keeps its plan**: deleting the account of whoever bought the subscription used to cancel it immediately, dropping the team to Free mid-period with no warning. A subscription belongs to the team now: it keeps running and the remaining owners keep managing it. Only a team that is deleted along with its last member takes its plan with it.
- **Cancel (and un-cancel) in the app**: team settings → Billing gets a Cancel plan button that ends the subscription at the end of the paid period, shows the date it lapses, and lets you resume before then.
- **Delete a team, cancel first**: deleting a team with a live subscription is refused with a message pointing at Billing, instead of quietly leaving a subscription behind that nothing could reach.
- **Nothing breaks when someone leaves**: images they uploaded into your issues stay where they are instead of turning into broken embeds, and mentions of their email address are replaced with a neutral handle.`,
  },
  {
    id: `2026-07-one-icon-set`,
    date: `2026-07-26`,
    title: `One icon set, everywhere`,
    summary: `Every icon is now the same on web, iOS, Android and desktop, and actions get an icon of their own.`,
    body: `- **The same icons on every device**: search, inbox, reviews, agents, support and settings used to be drawn from a different icon library on each platform, so the same thing looked different depending on where you opened it. All four apps now render one shared set. Android changes the most.
- **Board icons you can actually pick**: the picker grew from 16 icons to 60, with a search field, and every one of them draws the same glyph on every device. On the desktop app 11 of the old 16 were quietly substituted with the nearest available shape (a bug was a dot, a wrench was a pencil, and "terminal" drew the same icon as "code"). They are all correct now.
- **Actions have icons**: give an action its own glyph so a long list stays scannable. The "Create action" flow asks for one up front, and you can change it later from the action's editor.`,
  },
  {
    id: `2026-07-desktop-settings-and-tabs`,
    date: `2026-07-26`,
    title: `Settings that fit, tabs that remember`,
    summary: `The desktop IDE gets a real settings section, tabs that remember where you opened them from, and a Linux window that stops shrinking.`,
    body: `- **Settings, restructured**: every board gets its own settings page with web parity (name, icon, color, repository, an honest 48-hour move-to-trash), the coding pane splits into Tools and Agents, and a read-only Plan & Billing card shows seats, storage and widget usage at a glance.
- **Pick your terminal shell**: a new setting chooses which shell the embedded terminal spawns; leave it blank for the platform default.
- **Tabs remember where they came from**: clicking a tab re-selects the sidebar entry (and board) it was opened from, issue tabs carry the issue title instead of just the identifier, and chips that no longer fit collapse into a "+N" menu.
- **Calmer dialogs**: the new-issue dialog opens compact and grows with what you type, the caret stays visible while typing or pasting, and the Start-coding dialog's Cancel/Start bar stays pinned instead of scrolling out of reach. Status, priority, assignee, label and due-date pickers are shared with the sidebar now, so the dialog's label picker finally has search.
- **Linux windows behave**: the main window no longer shrinks 24px on every launch on X11, and all four corners are genuinely round instead of hiding square notches behind the arc.
- **Real glass**: the desktop blurs what sits behind it on macOS and KDE Wayland, and the bulk-select bar floats over the list instead of shoving every row down.`,
  },
  {
    id: `2026-07-stable-terminals-native-dialogs`,
    date: `2026-07-26`,
    title: `Sessions that survive a closed lid`,
    summary: `A sleeping laptop no longer kills a running coding session, desktop dialogs are real windows, and the IDE's left rail can show its labels.`,
    body: `- **Your coding session survives sleep**: a laptop that slept (or a network that stalled) for more than 90 seconds used to make the desktop tear down the terminal and kill the agent the moment it woke. The connection dropping is now treated as what it is (a dropped connection), and the session reconnects instead.
- **Dialogs are real windows**: new issue, start coding, search, create board/team, image preview and every confirm now open as native windows, a sheet on macOS and a proper owner-modal window on Windows and Linux, each with working Escape, Enter and close button.
- **A rail that can speak**: the desktop's left rail expands to show labels next to the icons, and remembers the choice. Settings take over the tool column as their own screen instead of a cramped panel.
- **Select text like text**: dragging in an issue description selects from the click that entered the editor, double-click picks a word, triple-click a line, and clicking beside a block puts the caret where you aimed.
- **Readable terminal colors**: terminal output painted in ANSI black was effectively invisible on the dark background; it now sits well above the contrast floor.
- **Sharper badges on iOS**: count badges and the selected agent chip use the stronger indigo, so their white text clears the accessibility contrast floor.`,
  },
  {
    id: `2026-07-glass-polish`,
    date: `2026-07-26`,
    title: `Glass, second coat`,
    summary: `Menus read clearly over busy content, actions get a screen of their own in the desktop IDE, and you can finally type in the space around an image.`,
    body: `- **Legible menus**: dropdowns, context menus and popovers are far less see-through, so a menu opened over a dense issue list stays easy to read. Highlighted rows use the same glass wash as the rest of the app.
- **Actions have a detail screen**: open an action in the desktop IDE to read its full prompt, see its repository and inputs, and edit or run it from one place instead of a cramped list row.
- **Tabs moved into the titlebar**: the desktop IDE reclaims a row of vertical space, and terminal tabs scroll instead of pushing the controls off screen.
- **Type around images**: click or arrow into the space above, below or between images in an issue description and just start typing.
- **Small fixes**: keyboard-shortcut hints in tooltips are readable again, and the mobile editor toolbar no longer grows a scrollbar in Safari.`,
  },
  {
    id: `2026-07-glass-redesign`,
    date: `2026-07-25`,
    title: `A new coat of glass`,
    summary: `Web and desktop now match the mobile apps' glass look: a dark gradient backdrop, frosted panels, rounder corners, indigo accents, and the desktop draws its own window chrome.`,
    body: `- **Glass everywhere**: popovers, dialogs and sheets float as frosted panels over a fixed dark gradient, on web and in the desktop IDE.
- **Rounder, calmer chrome**: corners follow the mobile radius ladder, small buttons and sidebar items are capsules, and the sidebar melts into the backdrop with an indigo-tinted active state.
- **Denser lists, softer lines**: issue rows keep their density but get hairline dividers, a glass hover wash, and blurred sticky group headers.
- **One indigo**: the accent color is now a shared design token across web, desktop, iOS and Android.
- **Desktop window chrome**: the IDE draws its own titlebar with embedded window controls on macOS, Windows and Linux, with rounded corners and a proper shadow on Linux.`,
  },
  {
    id: `2026-07-steering-v2`,
    date: `2026-07-25`,
    title: `Answering the agent, properly`,
    summary: `Questions from a coding session now arrive as a real stepper (one at a time, with descriptions, multi-select and a submit step), and answering locks the card instead of guessing keystrokes.`,
    body: `- **A real question stepper**: a run that asks you several things now shows one question at a time with "2 of 3" progress, per-option explanations, multi-select toggles, and a final review step with a "Submit answers" button. Answered questions collapse behind what you picked.
- **Answers land where you meant them**: an answer is sent as an answer, not as raw keypresses, and the agent confirms it. Tapping an option locks the card instantly, so one tap can never spill over into the next question.
- **Plans always read as plans**: a plan waiting for approval is rendered as formatted text every time, and it stays waiting until you actually answer it. Sending a message mid-plan no longer makes the approval buttons disappear.
- **See what the subagents did**: work an agent hands to a subagent groups under its own expandable row, and permission prompts show up as their own line in the feed.
- **A feed that survives reconnects**: reconnecting no longer blanks the session view; the desktop republishes the full history and the feed only clears when it is genuinely replaced.`,
  },
  {
    id: `2026-07-fix-conflicts-and-widget-fields`,
    date: `2026-07-25`,
    title: `Merge conflicts fixed for you, widgets that ask for less`,
    summary: `A one-click action rebases and merges a conflicted pull request, actions sync live everywhere, and the feedback widget can collect a name and your own custom fields.`,
    body: `- **"Fix merge conflicts"**: a built-in action that takes a conflicted pull request, rebases it onto your default branch, resolves the conflicts, pushes, and merges it, completing every issue on that PR. Start it from the desktop Reviews list or from any client's launch dialog.
- **Merge from the sidebar**: an open pull request can now be merged straight from the issue sidebar on web and desktop. Merging ends the issue's live coding session instead of leaving a terminal running.
- **Actions sync live**: your team's actions now arrive on every client the moment they change, and running one no longer asks each device to trust it first.
- **Widgets can ask for a name**: the feedback widget can collect a reporter's name without demanding an email, define up to eight custom fields of your own, and be driven entirely from your own UI with the new \`submit()\` API.
- **Roomier dialogs**: the action editor, widget settings, launch and issue dialogs use the width of your screen instead of stretching into tall towers.`,
  },
  {
    id: `2026-07-actions-launch-dialog`,
    date: `2026-07-25`,
    title: `One dialog for starting anything`,
    summary: `Issues and actions now start from the same dialog on every client, actions can ask for inputs, and mobile sync catches up the moment you open the app.`,
    body: `- **One launch dialog**: "Start coding" and "Run action" merged into a single dialog with Issues and Actions tabs, sharing the same device, agent, model, effort and toggle options. Actions finally get the full option set instead of running on defaults.
- **Actions can ask for inputs**: an action can declare text, repository and board inputs, and the dialog prompts for them before the run starts. Values are resolved and checked against your team on the server.
- **Actions moved into Agents**: the separate Actions page is gone; your actions now live alongside your desktops on the Agents page, with a built-in "Create action" card that writes a new action for you.
- **Faster mobile sync**: iOS and Android now catch up immediately when you open the app, regain a connection, or receive a push, instead of waiting out a stale poll. Opening an issue from a notification no longer strands you on a blank loading screen.`,
  },
  {
    id: `2026-07-desktop-editor-toolbar`,
    date: `2026-07-25`,
    title: `A formatting toolbar for desktop descriptions`,
    summary: `The desktop description editor gains the same formatting toolbar as the web, and text and images finally lay out properly.`,
    body: `- **Formatting toolbar**: headings, bold, italic, strikethrough, code, links, quotes, bullet, numbered and task lists, clear formatting and insert image, all sitting above the description exactly as on the web. Press a button with nothing selected and the next thing you type comes out formatted.
- **Links stay links**: putting the cursor inside a link no longer turns it back into raw markdown; edit its address from the toolbar instead.
- **Readable descriptions**: text is sized to match the rest of the app, and wrapped paragraphs no longer overlap the ones below them.
- **Image controls on the image**: a "…" menu at the picture's corner and a drag handle on each of its edges, instead of controls stranded at the far side of the column. Dragging back to full width clears the custom size again.`,
  },
  {
    id: `2026-07-desktop-wysiwyg-editor`,
    date: `2026-07-24`,
    title: `A real editor for issue descriptions on desktop`,
    summary: `The desktop app now edits descriptions as formatted text. Headings, lists, tables and images render as you type, instead of raw markdown.`,
    body: `- **WYSIWYG descriptions**: the desktop editor shows your formatting live while you type, with headings, bold and italics, bullet, numbered and task lists, quotes, code blocks, links, tables, and inline images.
- **Images inline**: paste a screenshot straight into a description and it uploads in the background; drag its corner to resize, or right-click to open, download, copy or delete it.
- **@ and # as you type**: mentioning a teammate or linking another issue offers suggestions from the first character, and both render as pills you can click.
- **Your text stays your text**: descriptions written on web, iPhone or Android now survive a desktop open untouched, down to the byte.`,
  },
  {
    id: `2026-07-labels-and-ide-polish`,
    date: `2026-07-24`,
    title: `No more duplicate labels, dialogs that fit your phone`,
    summary: `Duplicate label names are blocked (existing ones merged), dialogs go full-screen on mobile, and the desktop IDE gets link copying and a full-width diff view.`,
    body: `- **One label per name**: creating a label whose name already exists in the team (regardless of casing) is now rejected with a clear message on every client, and pre-existing duplicates were merged automatically.
- **Dialogs on mobile**: every web dialog now opens as a full-screen page on small screens, and the Start-coding dialog got a two-column layout that finally fits without double scrollbars.
- **Desktop IDE polish**: copy a link to any issue from its header, start coding straight from the properties sidebar, and see inline images in descriptions just like on the web.
- **Full-width diffs**: the desktop Source Control view drops the per-file column so commit diffs get the whole pane.`,
  },
  {
    id: `2026-07-actions`,
    date: `2026-07-24`,
    title: `Actions: reusable AI commands for your team`,
    summary: `Define reusable AI prompts (code review, backlog grooming, changelog drafts) and run them on your desktop from any device.`,
    body: `- **Actions**: every team gets a library of reusable AI prompts. Create one from a template or let Claude write it from a one-line description, then run it with one click from web, desktop, iOS, or Android. It executes live on your own computer, and you can watch and steer it like any coding session.
- **Templates included**: a code review that files issues, backlog labeling and prioritization, and changelog drafting.
- **Safe by design**: actions run only on your own machine under your own accounts and sign-ins, and each device asks you to approve an action's exact instructions before the first run (and again whenever they change). The server never stores secrets.
- **A leaner desktop IDE**: boards now live as icons in the left rail, the top bar is gone, and source control went master-only with automatic pulls. Your local copy quietly tracks the default branch, changes arrive via pull requests, and one button discards local changes if things get tangled.
- **Run configs retired**: the old per-board terminal commands are replaced by actions.`,
  },
  {
    id: `2026-07-batch-select-and-review-ui`,
    date: `2026-07-23`,
    title: `Multi-select everywhere, a cleaner review flow`,
    summary: `Pick several issues at once on every client, a reworked review screen on mobile, and a tidier issue list.`,
    body: `- **Multi-select refinements**: selecting several issues at once got faster and more predictable on the web, the desktop IDE, iOS, and Android, and the bulk action bar now matches across all of them.
- **Reworked review screen on mobile**: merging and closing a pull request moved into a bottom action bar on iOS and Android, so the controls sit where your thumb is, and the file diff opens collapsed so big PRs load instantly.
- **Steering that reconnects**: the live agent terminal on iOS and Android now reconnects on its own after a dropped connection instead of stranding you on a dead screen.
- **Issue list alignment**: identifiers line up in My Issues and search results the way they always did on a board.`,
  },
  {
    id: `2026-07-webmcp-tools`,
    date: `2026-07-23`,
    title: `Browser AI agents can now work your boards`,
    summary: `The web app speaks WebMCP: in-browser AI agents can read your boards, file and update issues, comment, and navigate for you.`,
    body: `- **WebMCP support**: the web app now registers page tools via the emerging WebMCP browser standard, so AI agents running in your browser (Chrome's built-in agent, MCP browser extensions) can work with what's on screen.
- **Read and act as you**: agents can look up your boards, list and search issues, read full issue chats, check your inbox, create and update issues, comment, manage labels and subscriptions, and jump to any view, always as your signed-in user and only in teams you're a member of.
- **Nothing new is exposed**: tools reuse the exact same permissions and APIs as clicking the UI yourself.`,
  },
  {
    id: `2026-07-mobile-detail-live-support`,
    date: `2026-07-23`,
    title: `Redesigned issue view on mobile, live support chat`,
    summary: `A reworked issue screen on iOS and Android, start coding from your phone, and live support conversations.`,
    body: `- **Reworked issue detail on mobile**: iOS and Android get a cleaner issue screen with a bottom action bar, tidier property and label pickers, due-date and assignee sheets, and a collapsible activity timeline.
- **Start coding from iOS**: kick off a coding session on a connected desktop straight from the iOS app.
- **Live support chat**: when a reporter has their support conversation open, replies appear live and we hold back the email notification while they're watching.
- **Resizable web terminal**: drag to resize the agent panel on the web, and it remembers your height.
- **Desktop IDE tabs**: closing, middle-click, and right-click on editor tabs now feel like a real IDE.
- **More reliable email**: hardened transactional email with automatic bounce and complaint handling.`,
  },
  {
    id: `2026-07-reliability-and-security`,
    date: `2026-07-22`,
    title: `Faster sync, tighter security, keyboard-driven search`,
    summary: `A reliability, performance, and security pass across every client.`,
    body: `- **Snappier real-time sync**: reworked how boards, issues, and notifications sync so large teams stay fast and connections recover cleanly under load.
- **Keyboard-driven search**: global issue search (⌘F on the web) now supports arrow keys to move and Enter to open a result.
- **Clearer billing errors**: checkout and billing-portal buttons now surface a message when a request fails instead of doing nothing.
- **Security hardening**: signing out now fully ends your session on the server, and we closed a case where an image link could carry your session token to another site.
- **Desktop IDE polish**: fixes to issue-title editing and description layout.`,
  },
  {
    id: `2026-07-feedback-widget-origin`,
    date: `2026-07-21`,
    title: `See what came from your feedback widget`,
    summary: `Issues filed through the embeddable feedback widget now carry a clear "Feedback widget" label.`,
    body: `- **Feedback widget label**: issues that arrive through your embeddable widget now show a "Feedback widget" origin pill on the issue, on web, iOS, Android, and the desktop IDE.
- **No more hidden bot users**: feedback used to be filed by a synthetic per-widget user that could show up in member lists; those are gone. Widget-filed issues simply have no sender, and everything (member lists, seat counts, account deletion) treats them cleanly.`,
  },
  {
    id: `2026-07-invites-from-the-web`,
    date: `2026-07-21`,
    title: `Invites now live on the web`,
    summary: `Team invites are created here on the web. Invite links still open and join right inside the mobile apps.`,
    body: `- **Invite from the web**: the iOS and Android apps no longer create invites. Invite teammates under Settings → Members, and the link you share still opens and joins directly in the app.
- **Clearer storage errors on mobile**: when a team is out of attachment storage, image uploads now say so and offer a retry instead of retrying forever.
- **Privacy policy refresh**: it now covers Sign in with Apple, the legal bases and your rights under the GDPR, international transfers, and the 48-hour board trash.`,
  },
  {
    id: `2026-07-agents-need-you`,
    date: `2026-07-21`,
    title: `See when an agent needs you`,
    summary: `Coding sessions waiting on your input now show an attention badge on every client.`,
    body: `- **Needs-input badge**: when a coding agent parks on a plan approval or a question, the session is flagged everywhere. The Agents tab and nav badges on web, iOS, Android, and the IDE light up until you answer.
- **Start-coding polish**: reworked agent and model pickers in the Start-coding dialog on web, the IDE, and the mobile sheets.
- **Smoother steering on iOS**: answering agent questions and plan approvals in the session view got a cleaner flow.
- **Marketing + pricing refresh**: updated agents section and plan pages at exponential.at.`,
  },
  {
    id: `2026-07-widget-domains-mobile-agents`,
    date: `2026-07-20`,
    title: `Widget domain allowlists required, and a nicer mobile Start-coding sheet`,
    summary: `Feedback widgets now always require a domain allowlist, and the mobile agent picker got a visual refresh.`,
    body: `- **Widget keys are locked to your domains**: the "allow any website" mode is gone. Every widget config needs at least one allowed domain, and keys without one stop serving until you add it in Settings → Feedback widget.
- **Mobile Start-coding refresh**: agent icons, per-agent options, and a cleaner repository picker on iOS and Android.
- **IDE fixes**: window sizing polish and coding-flow refinements.`,
  },
  {
    id: `2026-07-multi-agent-resume`,
    date: `2026-07-20`,
    title: `Pick your coding agent, and resume where you left off`,
    summary: `Start coding sessions with Claude, Codex, or pi. Resume an earlier session instead of starting over.`,
    body: `- **Three agents**: the Start-coding dialog now offers Claude, Codex, and pi, each with its own model and effort picks; your defaults are saved per agent. Remote starts from your phone only offer the agents actually installed on the chosen desktop.
- **Resume coding**: reopen a finished or interrupted session and the agent picks up with its previous context instead of starting from scratch.
- **Guarded by default**: Claude runs now default to the guarded auto permission mode instead of skipping permissions; the IDE doctor needs claude ≥ 2.1.215 for it (run \`claude update\` if coding shows as blocked).
- **IDE polish**: long issue descriptions no longer get cut off in the IDE editor.
- **Smoother marketing film**: the exponential.at intro video now autoplays reliably.`,
  },
  {
    id: `2026-07-mobile-steering-review`,
    date: `2026-07-20`,
    title: `Answer your agent from anywhere, and sessions that wait for review`,
    summary: `Tap to answer agent questions from your phone, and coding sessions now show a "ready for review" state once the PR is open.`,
    body: `- **Steer from your phone**: when an agent asks a question, iOS, Android, and web now show it as a tappable card. Pick an option (multi-select included) instead of typing keystrokes.
- **Ready for review**: when the PR opens, a coding session moves to an in-review state across all clients instead of disappearing, so you can see what's waiting on you.
- **Better tabs on mobile**: My Work and Support switched to a cleaner segmented control on iOS and Android, and agent sessions open full-screen on the mobile web app.
- **Editing on phones**: the issue description editor keeps your cursor visible above the keyboard while you type.
- **Fresh marketing pages**: new agents, teamwork, and helpdesk sections plus clearer pricing at exponential.at.`,
  },
  {
    id: `2026-07-create-or-join-mobile-web`,
    date: `2026-07-19`,
    title: `Create or join a team, a merged inbox, and a mobile-friendly web app`,
    summary: `Pick your own first team, My Issues lives in the Inbox now, and the web app works properly on phones.`,
    body: `- **Create or join**: new accounts no longer get an auto-created personal team. On first launch you create a team (you own it) or join one by pasting an invite link; invites can now also be emailed directly.
- **One inbox**: My Issues merged into the Inbox as a tab on web and in the IDE, so notifications and your assigned work live on one page. Support gets an unread badge on every client.
- **Web on your phone**: a bottom tab bar, mobile-sized layouts, and detail pages that use the full screen.
- **Fixes**: desktop steering activity works again, Android keeps the helpdesk entry after partial syncs and refreshes repositories after board creation, and the IDE got a round of polish.`,
  },
  {
    id: `2026-07-teams-boards-helpdesk`,
    date: `2026-07-19`,
    title: `Boards, a simpler helpdesk, and a private-by-default product`,
    summary: `Projects are now boards, the helpdesk moved to one team-level inbox, and public boards are gone.`,
    body: `- **Projects are now boards**: same power, clearer name, on web, mobile and the IDE.
- **Public boards are gone**: nothing in a team is readable from outside anymore. The feedback widget is the one way outsiders reach you, and it's now included on every plan (1 widget on Free, 3 on Pro).
- **One helpdesk per team**: flip a single switch under Settings → Feedback widget (Pro+) and every member shares the Support inbox. Tickets are standalone conversations with an email reply loop, and any ticket can be escalated into an issue on a board with one click.
- **Simpler board creation**: no more board types. A board is a board; connect a repository when you want to code on it.`,
  },
  {
    id: `2026-07-whats-new-card`,
    date: `2026-07-17`,
    title: `A changelog, mobile coding, and support inboxes`,
    summary: `Start coding from your phone, helpdesk widget mode, and this changelog.`,
    body: `- **What's new lives here now**: each release drops a note in this changelog. Dismiss the card and it stays quiet until the next release; reopen it anytime from the user menu.
- **Start coding from mobile**: the iOS and Android apps can now remotely start coding sessions on your desktop, including batch runs.
- **Support inboxes**: the feedback widget gained a helpdesk mode, so support tickets can file into a separate private inbox, away from your feedback board.
- **Steering polish**: stale steering sessions are cleaned up reliably, and the web agent dock and review views got a refresh.`,
  },
]

export function latestChangelogEntry(): ChangelogEntry | null {
  return CHANGELOG[0] ?? null
}

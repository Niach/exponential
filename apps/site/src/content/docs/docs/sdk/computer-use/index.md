---
title: Computer Use
description: "Computer use for agents: the agent looks at the real screen, acts on it with the real pointer and keyboard, and looks again."
---

Computer Use is computer use for agents: the agent looks at the real screen, acts on it with the real pointer and keyboard through the OS input APIs, and looks again. Pixels only, so it drives any app the person can. Apache-2.0.

## Status

| Part | Where | State |
|---|---|---|
| **Computer use** | Coding sessions on the desktop app and the CLI daemon | in the app |
| **Screen memory** | The voice device, for your Assistant | in the app |
| **The module** | `epilot` and `epilot-screen`, a git dependency on `epilot-v0.1.0` | 0.1.0 |

On master the tools are served through [MCP Proxy](/docs/sdk/mcp-proxy/); the next tag carries that.

## Plan, act, observe

The agent's model plans; Computer Use is its eyes and hands. Each step is a screenshot, one action, and another screenshot.

1. **Observe**: `screenshot` fits the display to the model's frame (at most 1280 × 800). Every coordinate after that is in that image's pixels, and Computer Use maps it back to the screen.
2. **Plan**: the model reads the image and picks the next action.
3. **Act**: a click, a drag, typed text or a key combo, through the OS's own input APIs.
4. **Observe again**: `wait` lets the screen settle and returns the next screenshot.

The host serves it as one loopback MCP server, `computer`. A session gets its URL and a token only while the device's Computer use switch is on.

![Device settings with the Computer use switch](/shots/machine-settings/desktop.webp)

## The tools

| Tool | What |
|---|---|
| `screenshot` | The current display as a PNG fitted to at most 1280 × 800. Every other tool's coordinates are in this image's pixels. |
| `list_windows` | Every top-level window on the work screen, top first, plus the displays. |
| `activate_window` | Bring a window to the front and give it the keyboard. |
| `cursor_position` | Where the pointer is, in screenshot pixels. |
| `mouse_move` | Move the pointer (a hover). |
| `left_click` | Also `right_click`, `middle_click` and `double_click`: move there and click. |
| `drag` | Press at one point, move to another, release. |
| `scroll` | Move there and turn the wheel. |
| `type` | Type up to 4,000 characters into the focused control. |
| `paste_text` | Paste up to 100,000 characters in one step: the clipboard is saved, set, pasted once into the focused control and put back. `sensitive: true` keeps a secret out of clipboard managers and the OS history (X11: served only to the focused app + `x-kde-passwordManagerHint`; macOS `org.nspasteboard.ConcealedType`; Windows `ExcludeClipboardContentFromMonitorProcessing`, `CanIncludeInClipboardHistory` = 0); `file` reads the text from a local file. |
| `copy_selection` | Copy the focused window's selection and answer its text; the clipboard is put back. |
| `read_clipboard` | The clipboard's text, only right after the agent's own click or key copied something; never the person's clipboard. |
| `key` | One key or combo: Return, ctrl+s, alt+Tab, cmd+space. |
| `wait` | Let the screen settle (up to 10 s), then take a screenshot. |

## Foreground only

The agent drives the person's real pointer, so the person's own mouse and keyboard are held while it works. Esc takes them back and stops the agent. The desktop app shows a banner the whole time.

The work screen decides what the agent sees and drives: every display without a fullscreen app, or one display you pick.

## Screen memory

`epilot-screen` keeps the last 10 minutes of the screen as deduplicated frames, in the desktop app's memory only: no file holds them, so an agent session on the same computer cannot read them from disk. Its one tool, `get_screenshots`, returns up to 4 frames from a moment, each cut to the window the person was in, so a voice agent can see what you are talking about. Off by default; turning it off, quitting the app or restarting it forgets the buffer.

Limits:

- Older desktop versions kept the frames as files in Exponential's data folder, readable by any agent session on that computer. The update deletes those files when the desktop app or the background service first starts. Copies your system already made of them (backups, snapshots) are not touched.
- A picture your Assistant fetched stays in that conversation's transcript, which is a plain file on the computer. Window titles and app names of frames an assistant fetched are also in this computer's history index.
- A crash dump can contain the newest frame and the window titles of that moment, not the stored ten minutes.
- On Windows, on Linux with X11, and on macOS for a program with the Screen Recording permission, any program you run can capture the screen itself. Exponential Desktop is where capture needs the desktop's own grant.

## Platforms

| Platform | Input | Needs |
|---|---|---|
| macOS | CGEvent | Screen Recording and Accessibility |
| Windows | SendInput | nothing |
| Linux (X11) | XTest | an X11 session; Wayland is not supported |

Desktop only: there are no Swift, Kotlin or npm packages.

## The switch on macOS

A build that holds the switch turns Computer use on only after your Mac password, in a prompt macOS draws; turning it off never asks. The confirmation is a file only root can create (`/Library/Application Support/Exponential/ComputerUse/<uid>/on`), so a program on your Mac cannot switch it on by changing a setting. Without the app, `exponential computer-use on` prints the one `sudo` line that confirms it. A Mac that had Computer use on before this update asks for your password once.

Limits:

- Only builds made with `held-computer-switch` hold the switch.
- New releases are signed so that permissions granted from this version on are tied to it; the app checks at start whether an older copy would still be accepted and, if so, asks you to allow Screen Recording and Accessibility again. Once you allow them again, copies of Exponential made before this update are refused both (shown on the signed release build). A copy that is already running keeps them until it quits; log out or restart your Mac once to be sure. An older copy can still make macOS ask for Exponential again: if macOS asks and you didn't just update, say no. A program on your Mac that interferes at the exact moment Exponential checks can, with luck, hide an older grant; when it fails you are asked again.
- A program on your Mac can still make the password question appear, and it can reset the wait after a no by restarting the app. Any program can also show a password question that looks the same, or print a similar `sudo` line: answer only if you just asked for it.
- While Computer use is on, sessions with it see and control your Mac without a question per session.

## The switch on Exponential Desktop

On Exponential Desktop, switching Computer use off is free and takes effect at once; switching it on again needs an administrator's password. A program on your computer cannot switch it on once it is off. The off is a record only root can write (`/var/lib/exponential-desktop/screen/<uid>`); without one, Computer use stays as you set it, so an update never turns it off. `exponential computer-use on` raises the same password question. The switch does not replace the desktop's own question: each time the Exponential CLI starts, Exponential Desktop asks whether it may use your screen.

Limits:

- A program on your computer can make the password question appear: answer only if you just asked.
- An off cannot be recorded from inside an agent space: switch it off from your own session.
- While your session is switched away, nobody sees the password question: `exponential computer-use on` gives up after 60 seconds with "no answer".
- The wait after a no and an off that could not be recorded yet live in your own file (`~/.local/share/Exponential/computer-switch.json`); deleting it resets both.
- Anyone who can become root (a member of the `docker` group, for example) can remove the record.

Next: [Guides](/docs/sdk/computer-use/guides/) · [Reference](/docs/sdk/computer-use/reference/)

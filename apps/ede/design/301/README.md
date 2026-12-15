# eDE · Dark desktop study

Approval draft for #EDE-301. Copy theme.json and settings.express into a disposable factory only. Clipboard and Widgets each substitute for applet-sound.express in that factory to borrow its anchor. Display and both popups are static studies. The grid retains the factory navigation. Production integration must start from the latest factory, preserve the survey fixes and change the uicore fixtures before wiring behaviour.

## Display first · #EDE-313

Cinnamon's numbered rectangles communicate adjacency. Plasma keeps names and mode details on the diagram. Keep both advantages and eliminate the second device selector. The selected rectangle, numbered heading and inspector always agree. Identify shows matching numbers and connectors on the physical screens. Arrange by **logical** bounds after rotation and fractional scaling. A 3840 × 2160 screen at 150% and a 2560 × 1440 screen at 100% correctly appear equal.

Centre and fit the whole layout. Freeze the transform during drag, show alignment guides within 8 canvas pixels and preview the nearest valid edge. Snap edges and centres, never accept overlaps, isolated islands or corner-only joins. On invalid drop return to the last legal position. Tab selects a monitor, arrows nudge, Shift+arrow snaps and Escape cancels. Put disabled screens in a labelled strip. Prevent disabling the last one. Mirror compatible outputs as a stack with a count. Keep Identify and Apply visible when the inspector scrolls. Narrow windows collapse three fields per row to two, then one.

Stage enable, primary, mode, refresh, fractional scale, rotation and mirror together. Show dependent modes immediately. Apply opens Keep changes / Revert on every active screen, with Revert focused and 15 visible seconds. Timeout, Escape, disconnect or failed apply restores the last working set with a connected fallback. Save only confirmed layouts in compositor.toml keyed by monitor identity and restore on reconnect.

## Shell grammar

Keep the shared exponential base intact until desktop contrast and cross-renderer checks pass. Propose a shared keyboard-focus recipe with a 1 px neutral outline and 1 px offset, high-contrast fallback and a separate active marker. Autofocused search gets a caret and input edge. Tab always reveals the outline. Theme tokens set colour, not renderer stroke width.

| Inventory group | Treatment |
|---|---|
| Desktop, taskbar, Start, categories, results, previews | Zinc ground, 14 px labels, 12 px metadata, neutral hover, persistent selection fill plus check or thin active mark. One search field, no nested outlines. |
| Applets, menus, clipboard, calendar, notifications | 7 px controls, 9 px groups, 12 px floating corners. One 1 px perimeter and one external shadow (0 8 24 at 24% black). No shadows inside lists. Keep tray anchors and keyboard focus visible. |
| Switcher, scale, expo, space view, history, OSD | Dim once. Use a perimeter on the selected preview, a text label and a separate status mark. Preserve redaction. |
| Connect, first run, lock, confirmation, errors | 18 px heading, 14 px body, one light primary button. Keep danger red local to the action or failing row. Preserve system contrast modes. |
| Settings, open selects and dialogs | Quiet canvas with raised groups, 46 px rows, 16 px insets, 24 px section gaps. Use 12 px for secondary values only. Keep popovers inside the work area, return focus on close. |

## System Settings · 47 destinations

Keep Cinnamon's five categories and keyword search. Replace centred wrapping captions with left-aligned icon and name rows. Borrow Plasma's persistent orientation with a category jump list in wide windows. On narrow windows keep the back action, query, previous scroll and focused result. Search across categories and show matched setting names. Distinguish external tools and unavailable modules before entry. Use immediate feedback for reversible changes and an explicit transaction for risky changes.

The comparisons below use #EDE-41 and the Plasma sources in #EDE-301. For missing direct references borrow the closest interaction, without assuming feature parity. Plasma sound is an applet, default apps and full notifications are Plasma 5, Users is partially covered and Global Theme stands in for Colors.

| Destination | Layout and primary interaction |
|---|---|
| Display | Arrangement and single inspector above. |
| Backgrounds | Plasma preview above Cinnamon collection tiles. Pick screen, crop and slideshow interval beside the selected thumbnail. |
| Effects | Motion preview with replay, reduced motion first, then per-effect switches. |
| Font Selection | Live text specimen over role, family and size rows. Keep rendering options collapsed. |
| Themes | One live window and panel sample. Apply a complete preset or expand icons, controls and cursor with per-part resets. |
| Accessibility | Vision, hearing, typing and pointing jump links. Test magnification, contrast and key delays in place. |
| Account Details | Local avatar and name above password and login controls. Separate from team identity. |
| Applets | Three panel zones and installed instances above the shared Add widget picker. |
| Date and Time | Large local clock, automatic sync, searchable city list with current offsets, format preview. |
| Desklets | Desktop preview with placement grid, installed items and restore positions. |
| Desktop | Per-monitor icon preview, visibility checklist and alignment controls. |
| Extensions | Enabled first, source and permissions beside each item, isolate failures with disable and retry. |
| General | Group session behaviour and application defaults by task. Deep-link to dedicated pages. |
| Hot Corners | Four directly selectable corners on a monitor diagram with action, delay and test. |
| Input Method | Active engine and switch shortcut above ordered methods and test input. |
| Languages | Reorder preferred languages beside date, number and currency samples. Mark changes requiring sign-out. |
| Notifications | Cinnamon global pause plus Plasma per-app controls. Preview one toast, separate sound, banners and history. |
| Online Accounts | Provider list with sync state, service checks and scoped disconnect confirmation. |
| Panel | Plasma live edit with Cinnamon size controls. Choose monitor and edge visually, then height, hiding and zones. |
| Preferred Applications | Searchable role and current app rows, inline chooser, file-type exceptions in details. |
| Privacy | History switches with retention and item counts. Preview clear scope, link clipboard and recent access. |
| Screensaver | Lock preview beside idle delay and lock grace period. Separate manual lock from blanking. |
| Startup Applications | Enabled and disabled groups with delay, command disclosure and test launch. |
| Window Tiling | Select a zone in a miniature layout to assign a shortcut, preview gaps and edge behaviour. |
| Windows | Keep Titlebar, Behavior and Alt-Tab. Add draggable titlebar sample, focus test and live switcher strip respectively. |
| Workspaces | Named thumbnails with reorder, add and move-window targets. Show per-monitor policy below. |
| Bluetooth | Current connections first, paired devices next, nearby scan on demand. Inline pairing code and retry. |
| Color | Monitor selected as in Display. Active profile and comparison sample above install and calibrate. |
| Graphics Tablet | Map tablet area to the Display diagram. Separate stylus pressure test and button assignments. |
| Keyboard | Typing test and repeat controls, reorderable layout previews, searchable shortcuts with conflict resolution. |
| Mouse and Touchpad | Device tabs, live speed and scroll test, touchpad gesture diagrams with individual toggles. |
| Network | Cinnamon quick switches above Plasma connection detail. Active route, available networks, saved profiles and VPN. Keep credentials inline. |
| Power Management | Battery trend and estimate over AC and battery policies. Align dim, sleep and lid actions in comparable rows. |
| Printers | Default printer and pending count, queue and test page. Label the external tool until integrated. |
| Sound | Output, Input and Applications. Put selected device and live meter together, test speakers and route each app beside its volume. |
| System Info | OS and hardware summary with copy action. Expand storage, graphics and versions independently. |
| Account | Signed-in identity, team list and connection state. Sign out in a separate confirmed action. |
| This Device | Device name and reachability, paired devices, last contact and revoke action. |
| Agents | Running first with device and session links, then configured agents and availability. |
| Computer Use | Space thumbnails with owner and access scope. Show empty, connected and stopped states explicitly. |
| Voice | Device selectors, input test and level, push-to-talk shortcut and call status. |
| Share Desktop | Source thumbnails and audience before starting. Persistent Stop while live, named failure with retry and completed summary. |
| Driver Manager | Hardware grouped by device, current and recommended versions with restart impact before applying. |
| Firewall | Current profile and enabled state, searchable rules by direction, review pending changes before applying. |
| Login Window | Greeter preview, account visibility, automatic login and authentication gate. |
| Software Sources | Origin, trust and refresh health by source. Review changes and retry failed sources independently. |
| Users and Groups | Local user list and selected user's role and groups side by side. Protect the last administrator. |

## Clipboard · #EDE-315

Tray or Super+V opens at the active output, at most 500 × 600 logical pixels and always inside the work area. Pin search, space filter and footer. Only results scroll. Show pinned then recent, with text excerpts, file metadata, image thumbnails, colour swatches and a space label on every entry. Up/down moves selection, Enter pastes to the previous target or copies when paste is unavailable, Ctrl+C copies, Delete removes, Escape closes. Announce the result. Confirm Clear all with counts across spaces including pins and reset the backing histories. Set retention in Privacy. Skip secret hints before ingestion, indexing, logging or QR generation. Test this boundary. QR uses a local preview with explicit payload and an unavailable reason for oversized data. Never upload an image to generate a link. Suppress Diodon in eDE.

## Widgets · #EDE-314

Right-click panel → Add widget. Search with live-size samples and an insertion zone. Add in place, keep the picker open and show Added. Drag or use Move left/right and Move to zone, configure or remove with undo. Save order, instances and preferences to shell.json and import through the wizard.

Tabular figures prevent movement. CPU opens per-core lines, RAM opens used and available, temperature opens sensors, GPU opens load, VRAM and temperature by adapter. Omit unsupported readings. Pick a colour through the compositor, then copy hex or RGB. Weather uses an explicit city and keyless provider. Scripts exposes configured commands only. Share one visibility-gated sampler at most once per second, fetch weather separately and measure idle overhead before shipping. Check licences before reuse and record in packages/licenses.

Reuse Canvas pointer events, Box, SettingsRow, Segmented, ScrollArea, QrCode and Sparkline. Verify keyboard-accessible spatial manipulation and reorder support before proposing any catalogue addition. If absent, add focusable draggable Canvas regions with keyboard movement and accessible reorder handles. Snapping, display persistence, sensors, screen picking and clipboard privacy belong to eDE.

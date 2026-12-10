import ExpCore
import ExpUI
import SwiftUI

/// N-12 / S-3 (composer-menu.json): the expanded steer composer's ONE tool
/// row: the `+` — the composer's ONLY tool — then the context ring beside
/// Send ⇄ Stop. No options line, no inline device / model pins, no
/// image/file/#/emoji/mention buttons: the model is the "+" Model row
/// (surface session | agent); #EXP-2668 the team, device and login are the
/// context row under the card (`SessionComposerCard`). With `controls` the `+` opens THE "+" sheet
/// (`ChatComposerPlusMenu`, presented by `SessionComposerCard`); a bare
/// box (no controls) opens the Camera | Photos | File sub-choice directly. The ring
/// hides until context data lands and opens the Usage sheet (EXP-1150).
/// Rides `GlassComposer`'s `tools:` slot, so the send button stays the
/// card's own.
struct SessionComposerFooter: View {
    /// The session's own controls: what the "+" sheet's Model row reads and
    /// picks, and the usage ring.
    struct Controls {
        /// `AgentSessionModel.composerModelValue` (live, else the row, else
        /// the device/contract defaults) — nil = no Model row value.
        let modelValue: String?
        /// The run's agent (its models).
        let agent: String
        /// EXP-877: a pick is a plain `/model <alias>` message.
        let onPickModel: (String) -> Void
        let usageFraction: Double?
        let usageSeverity: AgentUsageSeverity
        let onUsage: () -> Void
        /// The session's row ENDED: no model switch (web disables the
        /// picker on `status === 'ended'`).
        var ended: Bool = false
        /// composer-menu.json `surface`: a session's composer or an agent
        /// chat's.
        var surface: ComposerMenu.Surface = .session
        /// The teams whose issues the "+" Issue page searches (#EXP-2079,
        /// agent-settings.json `assistant.chatTeams`: the chat's teams).
        var teamIds: [String] = []
        /// #EXP-1434: the team's prompts (the `/` menu's) for the "+"
        /// Prompts page, and its pick (the `/` pick's effect: the body
        /// inserted at the caret).
        var prompts: [SlashPrompt] = []
        var onPickPrompt: (SlashPrompt) -> Void = { _ in }
        /// #EXP-1535: the "+" Account page
        /// (`AgentSessionModel.composerAccountMenu`); nil = no Account row.
        var account: AccountMenu?
        /// #EXP-1715: the Teams pick of the viewer's Assistant chat; nil =
        /// any other session or agent (no Teams row, no `scopeTeamIds`).
        var teams: ComposerTeamsBinding?
        /// #FEED-204: an app editor's Device row; nil = every other composer.
        var device: DeviceMenu?
        /// #EXP-1793: an agent chat's MCP servers pick (`mcpPick`); nil =
        /// every other composer.
        var mcp: McpMenu?
        /// #FEED-316: an agent chat's Computer use toggle (`computerUsePick`);
        /// nil = every other composer.
        var computerUse: ComputerUseMenu?
        /// #EXP-1729: an app editor's composer: Account and Model always
        /// (an ended root's picks ride the next send).
        var editor = false
        /// #EXP-2668: the context row's session facts
        /// (`AgentSessionModel.composerContext`); nil = no root yet (an
        /// agent's first message): every value reads.
        var context: Context?

        /// composer-menu.json `model`: a session or an agent chat whose
        /// agent switches models (always for claude and codex), never ended;
        /// an app editor's composer always.
        var canPickModel: Bool { (editor || !ended) && (agent == "claude" || agent == "codex") }

        /// The "+" conditions of this composer (#EXP-2668: no Device,
        /// Account or Teams row: the context row holds them).
        var menuConditions: ComposerMenu.Conditions {
            ComposerMenu.Conditions(
                model: canPickModel,
                mcp: !(mcp?.servers.isEmpty ?? true), mcpPick: mcp != nil,
                computerUse: computerUse?.offered ?? false, computerUsePick: computerUse != nil,
                prompts: !prompts.isEmpty
            )
        }
    }

    /// #EXP-2668 (composer-context-row.json, surface session | agent): what
    /// the context row reads off the session: the `contextRow` inputs, the
    /// device it runs on (THE device move's rows) and the login it spends.
    struct Context {
        let live: Bool
        let canSteer: Bool
        let deviceOnline: Bool
        let deviceId: String?
        let deviceLabel: String?
        let deviceIcon: String?
        /// THE device move's rows (`SessionDeviceMove`), refused ones
        /// disabled; empty = no move.
        var moveRows: [DevicePickerDevice] = []
        var onMove: (String) -> Void = { _ in }
        var moving = false
        let accountLabel: String?
        /// The session's CLI (the login's brand, the placeholder's name).
        let agent: String?
    }

    /// #FEED-204 (apps.json EDITOR DEVICE): what an app editor's "+" Device
    /// row reads: THE device picker's rows, the value = the device's name.
    struct DeviceMenu {
        let devices: [DevicePickerDevice]
        let current: String?
        let onPick: (String) -> Void

        var value: String? { devices.first { $0.id == current }?.name }
    }

    /// #EXP-1793: what an agent chat's "+" MCP servers page reads: THE
    /// launch composer's MCP server picker rows over the team's servers, the
    /// conversation's pick checked (`AgentChatMcpPick`).
    struct McpMenu {
        let servers: [McpServerRow]
        /// #EXP-2079 (`McpServers.chatPick`): server id → its team's name
        /// while the chat reads more than one team; empty = one team.
        var teamNames: [String: String] = [:]
        let picked: [String]
        let onChange: ([String]) -> Void
    }

    /// #FEED-316: what an agent chat's "+" Computer use toggle reads: THE
    /// launch composer's toggle row, offered off the agent's own device, on =
    /// the conversation's pick (`AgentChatComputerUsePick`).
    struct ComputerUseMenu {
        let offered: Bool
        let on: Bool
        let onChange: (Bool) -> Void
    }

    /// #EXP-1535: what the "+" Account page reads — THE AccountPicker rows
    /// over the session's agent's logins (`SessionAccountSwitch.options`),
    /// the current one checked, the refused ones disabled; a pick = the
    /// usage wall's switch (`sessions.send {sessionId, account}`, no text).
    struct AccountMenu {
        let options: [AccountOption]
        /// The login the session is on (`sessions.account`), if listed.
        let current: AccountOption?
        let disabledKeys: Set<String>
        /// The picked row's `AccountOption.key`.
        let onPick: (String) -> Void
    }

    /// nil = the bare box (the `+` = Camera | Photos | File).
    let controls: Controls?
    let attachEnabled: Bool
    /// EXP-1635: the `+` opens the Camera | Photos | File sub-choice (see
    /// `SteerAttachChoiceMenu`): the camera, the photo picker or the Files
    /// importer.
    let onCamera: () -> Void
    let onPhoto: () -> Void
    let onFile: () -> Void
    /// Owned by the host so an open menu (its cover resigns the field's
    /// focus) never reads as an idle composer and folds it away.
    @Binding var attachMenuOpen: Bool
    /// S-3: the `+` opens THE "+" sheet (with controls).
    var onPlus: (() -> Void)?
    /// #EXP-1762: which half this row draws. The flat card puts the `+`
    /// LEFT of the field and the ring RIGHT, beside Send.
    var part: Part = .all

    enum Part { case all, plus, ring }

    @State private var attachAnchor: CGRect = .zero

    var body: some View {
        HStack(spacing: GlassComposerTokens.toolSpacing) {
            if part != .ring { plus }
            if part == .all { Spacer(minLength: 0) }
            if part != .plus { ring }
        }
        .layoutPriority(1)
    }

    private var plus: some View {
        // EXP-850 §13: the steer composers attach with the `ui-add` (plus)
        // concept ×4; `editor-image` stays the comment/description glyph.
        GlassComposerToolButton(
            AppIcons.uiAdd,
            accessibilityLabel: onPlus == nil ? "Add file or image" : ComposerMenu.plusLabel,
            enabled: onPlus != nil || attachEnabled
        ) {
            if let onPlus {
                onPlus()
                return
            }
            var transaction = Transaction()
            transaction.disablesAnimations = true
            withTransaction(transaction) { attachMenuOpen = true }
        }
        .onGeometryChange(for: CGRect.self, of: { $0.frame(in: .global) }) { frame in
            attachAnchor = frame
        }
        .steerAttachChoiceMenu(
            isPresented: $attachMenuOpen,
            anchor: attachAnchor,
            onCamera: onCamera,
            onPhoto: onPhoto,
            onFile: onFile
        )
    }

    @ViewBuilder private var ring: some View {
        // No context data yet = no ring (web/Android draw nothing then).
        if let controls, controls.usageFraction != nil {
            Button(action: controls.onUsage) {
                ContextRing(fraction: controls.usageFraction, severity: controls.usageSeverity)
                    .frame(
                        width: GlassComposerTokens.toolHitSize,
                        height: GlassComposerTokens.toolHitSize
                    )
                    .contentShape(Circle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel("Usage")
            .accessibilityIdentifier("session-context-ring")
        }
    }
}

/// EXP-1252: the session's Device pin — what it needs to draw and act.
struct SessionDevicePin {
    /// The current device's name.
    let label: String
    /// The current device's glyph (`DeviceIconDisplay`); nil = none known.
    let icon: String?
    /// The launch composer's devices for this team, refused ones disabled
    /// with their reason as the description.
    let rows: [DevicePickerDevice]
    let currentDeviceId: String
    /// The whole pin's refusal (`SessionDeviceMove.blockedReason`): a
    /// chevron-less label that says why when tapped.
    let blockedReason: String?
    /// A request is in flight.
    var sending: Bool = false
    /// Another device = move; the current one does nothing.
    let onPick: (String) -> Void
}

extension DevicePickerDevice {
    /// EXP-1252: a move target — the ONE device row bridge, a refused row
    /// disabled with its reason as the description. #EXP-2473: `stateLabel`
    /// = a cloud device's state badge label (`Suspended`), its line when
    /// not refused, never Offline.
    init(moveRow row: SessionDeviceMove.Row, stateLabel: String? = nil) {
        let base = DevicePickerDevice(row.device)
        self.init(
            id: base.id,
            name: base.name,
            icon: base.icon,
            description: row.blockedReason ?? stateLabel ?? base.description,
            disabled: row.blockedReason != nil,
            tag: base.tag
        )
    }
}

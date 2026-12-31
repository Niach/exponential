import Foundation

/// EXP-1215: the wording of every confirm/choice prompt, byte-identical on
/// web (`packages/ui` Prompt), iOS (`GlassAlert`) and Android, from the
/// contract fixture `domain-contract/fixtures/prompts.json`. #EXP-2514 (P5b
/// of #EXP-2408): rendered by the shared domain core (`prompts_render`, one
/// request per entry, ~3x faster than the Swift port's regex fill); an entry
/// without params renders once. ExpUI's `GlassAlert(prompt:handlers:)` turns
/// the filled value into the card's row.
///
/// Prompts locked elsewhere keep their own mirror (`IssueDraftPage`,
/// `ClosePrCopy`, `AgentAccountsRows`, `GithubCopy`,
/// `AgentSettings.Copy.deleteConfirm`).

/// An answer's role (fixture `roles`).
public enum PromptRole: String, CaseIterable, Sendable {
    /// The plain pill that only dismisses (the scrim takes the same path).
    case cancel
    /// A plain pill that does something.
    case `default`
    /// The accent pill: the safe or expected answer.
    case primary
    /// The plain pill with a destructive label and tinted border.
    case destructive
    /// Destructive text set apart on the leading edge, beside a primary.
    case quietDestructive
}

/// One answer, in display order (leading to trailing).
public struct PromptAction: Equatable, Sendable {
    public let id: String
    public let label: String
    public let role: PromptRole

    public init(id: String, label: String, role: PromptRole) {
        self.id = id
        self.label = label
        self.role = role
    }
}

/// A prompt with its placeholders filled: what a card shows.
public struct PromptCopy: Equatable, Sendable {
    public let title: String
    /// nil = no body line.
    public let body: String?
    public let actions: [PromptAction]
    /// The action id that takes initial focus and Return.
    public let focus: String
}

public enum Prompts {
    /// Replaces every `{name}` with its value in ONE pass over the template,
    /// so a value that itself contains a `{param}` is never re-filled and the
    /// dictionary's order never changes the output; an unnamed placeholder
    /// stays as typed.
    public static func fill(_ template: String, _ values: [String: String]) -> String {
        guard !values.isEmpty, template.contains("{") else { return template }
        // `{name}`: a word (letters, digits, underscore) in braces. Built per
        // call: `Regex` is not `Sendable`, so it cannot be a static.
        let placeholder = #/\{(\w+)\}/#
        var output = ""
        var cursor = template.startIndex
        for match in template.matches(of: placeholder) {
            output += template[cursor..<match.range.lowerBound]
            output += values[String(match.output.1)] ?? String(template[match.range])
            cursor = match.range.upperBound
        }
        output += template[cursor...]
        return output
    }

    /// One request through the core (`prompts_render`).
    static func render(_ request: DcPromptRequest) -> PromptCopy {
        dc(PromptCopy(title: "", body: nil, actions: [], focus: "cancel")) {
            PromptCopy(try promptsRender(request: request))
        }
    }

    // MARK: - Entries

    public enum DeleteIssue {
        public static let id = "delete-issue"
        public static func copy(identifier: String) -> PromptCopy {
            render(.deleteIssue(identifier: identifier))
        }
    }

    public enum DeleteIssues {
        public static let id = "delete-issues"
        public static func copy(count: Int) -> PromptCopy {
            render(.deleteIssues(count: Int64(count)))
        }
    }

    /// #EXP-1797: Delete forever, from the team's issue trash (owners only).
    public enum PurgeIssue {
        public static let id = "purge-issue"
        public static func copy(identifier: String) -> PromptCopy {
            render(.purgeIssue(identifier: identifier))
        }
    }

    public enum DeleteFile {
        public static let id = "delete-file"
        public static func copy(filename: String) -> PromptCopy {
            render(.deleteFile(filename: filename))
        }
    }

    public enum MoveIssue {
        public static let id = "move-issue"
        public static func copy(identifier: String, board: String) -> PromptCopy {
            render(.moveIssue(identifier: identifier, board: board))
        }
    }

    public enum MergeIssuePr {
        public static let id = "merge-issue-pr"
        public static func copy(number: Int?, issueCount: Int) -> PromptCopy {
            render(.mergeIssuePr(number: number.map(Int64.init), issueCount: Int64(issueCount)))
        }
    }

    public enum MergeRunPr {
        public static let id = "merge-run-pr"
        public static func copy(number: Int?) -> PromptCopy {
            render(.mergeRunPr(number: number.map(Int64.init)))
        }
    }

    /// #EXP-1707 (merge-train.json `mergeNowPrompt`): an owner's Merge now
    /// (the `…` menu, the Needs you stuck row); `titleStack` for an
    /// open-stack member (it lands the whole stack, bottom first).
    public enum MergeNowPr {
        public static let id = "merge-now-pr"
        public static func copy(number: Int?, stack: Bool) -> PromptCopy {
            render(.mergeNowPr(number: number.map(Int64.init), stack: stack))
        }
    }

    public enum StopRun {
        public static let id = "stop-run"
        private static let rendered = render(.stopRun)
        public static func copy() -> PromptCopy { rendered }
    }

    public enum ResumeRun {
        public static let id = "resume-run"
        public static func copy(device: String?) -> PromptCopy {
            render(.resumeRun(device: device))
        }
    }

    public enum DeleteTrigger {
        public static let id = "delete-trigger"
        private static let rendered = render(.deleteTrigger)
        public static func copy() -> PromptCopy { rendered }
    }

    public enum DeleteAction {
        public static let id = "delete-action"
        public static func copy(name: String) -> PromptCopy {
            render(.deleteAction(name: name))
        }
    }

    public enum RemoveDevice {
        public static let id = "remove-device"
        /// `devices` = the server's words for the others it signs out.
        public static func copy(name: String, devices: String? = nil) -> PromptCopy {
            render(.removeDevice(name: name, devices: devices))
        }
    }

    /// FEED-149: a team owner drops a teammate's share of a machine from
    /// the current team (`devices.dropShare`).
    public enum RemoveDeviceShare {
        public static let id = "remove-device-share"
        public static func copy(name: String) -> PromptCopy {
            render(.removeDeviceShare(name: name))
        }
    }

    /// #EXP-2305 (device-sharing.json): a device's owner takes teams off its
    /// Sessions picker ({team} = `DeviceSharing.label` of them).
    public enum UnshareDevice {
        public static let id = "unshare-device"
        public static func copy(team: String) -> PromptCopy {
            render(.unshareDevice(team: team))
        }
    }

    public enum DeleteTeam {
        public static let id = "delete-team"
        public static func copy(name: String) -> PromptCopy {
            render(.deleteTeam(name: name))
        }
    }

    public enum TrashBoard {
        public static let id = "trash-board"
        public static func copy(name: String) -> PromptCopy {
            render(.trashBoard(name: name))
        }
    }

    public enum DeleteLabel {
        public static let id = "delete-label"
        public static func copy(name: String) -> PromptCopy {
            render(.deleteLabel(name: name))
        }
    }

    public enum RemoveMember {
        public static let id = "remove-member"
        public static func copy(name: String) -> PromptCopy {
            render(.removeMember(name: name))
        }
    }

    public enum LeaveTeam {
        public static let id = "leave-team"
        public static func copy(name: String) -> PromptCopy {
            render(.leaveTeam(name: name))
        }
    }

    public enum MakeOwner {
        public static let id = "make-owner"
        public static func copy(name: String) -> PromptCopy {
            render(.makeOwner(name: name))
        }
    }

    public enum MakeMember {
        public static let id = "make-member"
        public static func copy(name: String) -> PromptCopy {
            render(.makeMember(name: name))
        }
    }

    public enum RemoveRepository {
        public static let id = "remove-repository"
        public static func copy(fullName: String) -> PromptCopy {
            render(.removeRepository(fullName: fullName))
        }
    }

    public enum UnlinkSignInMethod {
        public static let id = "unlink-sign-in-method"
        public static func copy(provider: String) -> PromptCopy {
            render(.unlinkSignInMethod(provider: provider))
        }
    }

    public enum RemovePassword {
        public static let id = "remove-password"
        private static let rendered = render(.removePassword)
        public static func copy() -> PromptCopy { rendered }
    }

    public enum RemovePasskey {
        public static let id = "remove-passkey"
        public static func copy(name: String) -> PromptCopy {
            render(.removePasskey(name: name))
        }
    }

    public enum DeleteAccount {
        public static let id = "delete-account"
        public static func copy(server: String?) -> PromptCopy {
            render(.deleteAccount(server: server))
        }
    }

    public enum RemoveServer {
        public static let id = "remove-server"
        public static func copy(server: String) -> PromptCopy {
            render(.removeServer(server: server))
        }
    }

    /// #VAPP-238: the app Settings tab's Webhooks › Rotate secret.
    public enum RotateWebhookSecret {
        public static let id = "rotate-webhook-secret"
        public static func copy(hook: String) -> PromptCopy {
            render(.rotateWebhookSecret(hook: hook))
        }
    }

    /// #VAPP-185: Settings › MCP › Clients' Revoke.
    public enum RevokeMcpClient {
        public static let id = "revoke-mcp-client"
        public static func copy(client: String) -> PromptCopy {
            render(.revokeMcpClient(client: client))
        }
    }

    /// VAPP-91: a host asking before a surface acts as the person. Deny
    /// takes focus and Return; Allow is the explicit `default` answer.
    public enum ExponentialUiConsent {
        public static let id = "exponential-ui-consent"
        public static func copy(tool: String) -> PromptCopy {
            render(.exponentialUiConsent(tool: tool, destructive: false))
        }
    }

    /// VAPP-107: the consent for a call that sounds destructive (the fixture
    /// entry's `variants`): Allow in the destructive role, Deny keeps Return.
    public enum ExponentialUiConsentDestructive {
        public static let id = "exponential-ui-consent-destructive"
        public static func copy(tool: String) -> PromptCopy {
            render(.exponentialUiConsent(tool: tool, destructive: true))
        }
    }

    /// VAPP-107 (the destructive entry's `variants`): a word of the tool name
    /// or of its `op` argument, split on anything but letters and
    /// lower-cased, is a destructive verb (`prompts_destructive_tool`).
    public static func destructiveTool(_ tool: String, op: String? = nil) -> Bool {
        dc(false) { try promptsDestructiveTool(tool: tool, op: op) }
    }

    /// The consent card's copy for a call: the destructive entry when it
    /// sounds destructive, else the plain one.
    public static func exponentialUiConsent(tool: String, destructive: Bool) -> PromptCopy {
        destructive ? ExponentialUiConsentDestructive.copy(tool: tool) : ExponentialUiConsent.copy(tool: tool)
    }
}

extension PromptCopy {
    init(_ prompt: DcPrompt) {
        self.init(
            title: prompt.title, body: prompt.body,
            actions: prompt.actions.map { PromptAction(id: $0.id, label: $0.label, role: PromptRole($0.role)) },
            focus: prompt.focus
        )
    }
}

extension PromptRole {
    init(_ role: DcPromptRole) {
        switch role {
        case .cancel: self = .cancel
        case .default: self = .default
        case .primary: self = .primary
        case .destructive: self = .destructive
        case .quietDestructive: self = .quietDestructive
        }
    }
}

import ExpCore
import ExpUI
import SwiftUI

/// EXP-1126: change the account's primary email — web `ChangeEmailDialog`
/// parity. Two steps against Better Auth's email-otp plugin: the NEW address
/// gets a code (`request-email-change`), the code swaps the address
/// (`change-email`). The signed-in session is the ownership proof of the old
/// mailbox. Every call carries the SCREEN's account credentials, never the
/// active account's (Settings can show a non-active server). An older sign-in
/// confirms it in place first (`StepUpSheet`), then the step goes on by itself.
@MainActor
@Observable
final class ChangeEmailModel {
    enum Step { case address, code }

    let accountId: String
    let currentEmail: String
    var step: Step = .address
    var newEmail = ""
    var code = ""
    var busy = false
    var error: String?

    init(accountId: String, currentEmail: String) {
        self.accountId = accountId
        self.currentEmail = currentEmail
    }

    /// Step 1 (and "Resend code"): the step flips on success. The gate's
    /// refusal keeps what was typed (the view runs it again after the proof).
    func sendCode(deps: AppDependencies) async -> StepUpModel.Gated {
        let target = newEmail.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        guard !target.isEmpty, !busy else { return .handled }
        if target == currentEmail.lowercased() {
            error = "That is already your email."
            return .handled
        }
        guard let account = deps.auth.accounts.first(where: { $0.id == accountId }),
              let token = account.token else { return .handled }
        busy = true
        error = nil
        defer { busy = false }
        switch await deps.authApi.requestEmailChange(
            instanceUrl: account.instanceUrl, token: token, newEmail: target
        ) {
        case .success:
            newEmail = target
            code = ""
            step = .code
        case .notFresh:
            return .notFresh
        case let .failure(message):
            error = message
        }
        return .handled
    }

    /// Step 2. On success re-reads the session and persists the new identity
    /// into the account store; `changed` runs once the change landed.
    func confirm(deps: AppDependencies, changed: () -> Void) async -> StepUpModel.Gated {
        let otp = code.trimmingCharacters(in: .whitespacesAndNewlines)
        guard otp.count >= 6, !busy else { return .handled }
        guard let account = deps.auth.accounts.first(where: { $0.id == accountId }),
              let token = account.token else { return .handled }
        busy = true
        error = nil
        defer { busy = false }
        switch await deps.authApi.changeEmail(
            instanceUrl: account.instanceUrl, token: token, newEmail: newEmail, otp: otp
        ) {
        case .success:
            // The server's view wins; the address we sent is the fallback when
            // the re-read is indeterminate (offline blip right after the swap).
            let user = await deps.authApi.fetchSession(accountId: accountId)
            deps.auth.updateIdentity(
                accountId: accountId,
                email: user?.email ?? newEmail,
                name: user?.name
            )
            changed()
        case .notFresh:
            return .notFresh
        case let .failure(message):
            error = message
        }
        return .handled
    }

    func useDifferentEmail() {
        error = nil
        code = ""
        step = .address
    }
}

struct ChangeEmailSheet: View {
    @State private var model: ChangeEmailModel
    @State private var stepUp = StepUpModel()
    let onChanged: (String) -> Void

    @Environment(AppDependencies.self) private var deps
    @Environment(\.dismiss) private var dismiss
    @FocusState private var focused: Bool

    init(accountId: String, currentEmail: String, onChanged: @escaping (String) -> Void) {
        _model = State(initialValue: ChangeEmailModel(accountId: accountId, currentEmail: currentEmail))
        self.onChanged = onChanged
    }

    var body: some View {
        GlassSheetChrome(title: "Change your email") {
            VStack(alignment: .leading, spacing: 12) {
                Text(description)
                    .font(.expFootnote)
                    .foregroundStyle(.white.opacity(TextOpacity.secondary))
                    .fixedSize(horizontal: false, vertical: true)

                if model.step == .address {
                    GlassTextField("New email", text: $model.newEmail, accessibilityIdentifier: "change-email-field")
                        .keyboardType(.emailAddress)
                        .textContentType(.emailAddress)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .focused($focused)
                        .onSubmit { Task { await sendCode() } }
                        .overlay { invalidBorder }
                } else {
                    Text(ChangeEmailCopy.ends)
                        .font(.expFootnote)
                        .foregroundStyle(.white)
                        .fixedSize(horizontal: false, vertical: true)
                        .accessibilityIdentifier("change-email-ends")
                    GlassTextField("Code", text: $model.code, accessibilityIdentifier: "change-email-code-field")
                        .textContentType(.oneTimeCode)
                        .keyboardType(.numberPad)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .focused($focused)
                        .onSubmit { Task { await confirm() } }
                        .overlay { invalidBorder }
                }

                // FEED-79: an auth form's error is INPUT, inline under its
                // field (13pt rose + a red field border), never a toast.
                if let error = model.error {
                    Text(error)
                        .font(.exp(size: CGFloat(FeedbackStates.Errors.inlineSize)))
                        .foregroundStyle(DesignTokens.Semantic.red)
                        .fixedSize(horizontal: false, vertical: true)
                }

                if model.step == .code {
                    HStack(spacing: 16) {
                        actionLink("Resend code") {
                            Task { await sendCode() }
                        }
                        actionLink("Use a different email") {
                            model.useDifferentEmail()
                            focused = true
                        }
                    }
                    .frame(maxWidth: .infinity, alignment: .center)
                    .disabled(busy)
                }
            }
            .padding(16)
        } primaryAction: {
            if model.step == .address {
                GlassSubmitButton(
                    busy ? "Sending…" : "Send code",
                    enabled: !model.newEmail.trimmingCharacters(in: .whitespaces).isEmpty,
                    loading: busy
                ) {
                    Task { await sendCode() }
                }
                .accessibilityIdentifier("change-email-send-button")
            } else {
                GlassSubmitButton(
                    busy ? "Checking…" : "Confirm",
                    enabled: model.code.trimmingCharacters(in: .whitespaces).count >= 6,
                    loading: busy
                ) {
                    Task { await confirm() }
                }
                .accessibilityIdentifier("change-email-confirm-button")
            }
        }
        .onAppear { focused = true }
        .onDisappear { stepUp.leave() }
        .stepUpSheet(stepUp)
    }

    /// Also while the ways to confirm it's you load.
    private var busy: Bool { model.busy || stepUp.checking }

    @ViewBuilder private var invalidBorder: some View {
        if model.error != nil {
            RoundedRectangle(cornerRadius: DesignTokens.Radius.md)
                .strokeBorder(DesignTokens.Semantic.red, lineWidth: 1)
        }
    }

    private var description: String {
        switch model.step {
        case .address:
            return "We'll send a code to the new address. Sign-in codes, notifications and @mentions use it once confirmed; your old address stops working for sign-in."
        case .code:
            return ChangeEmailCopy.sent(to: model.newEmail)
        }
    }

    private func confirm() async {
        await gated {
            await model.confirm(deps: deps) {
                onChanged(model.newEmail)
                dismiss()
            }
        }
    }

    private func sendCode() async {
        await gated { await model.sendCode(deps: deps) }
    }

    private func gated(_ action: @escaping () async -> StepUpModel.Gated) async {
        await stepUp.run(
            deps: deps, accountId: model.accountId, onFailed: { model.error = $0 }, action: action
        )
    }

    private func actionLink(_ label: String, action: @escaping () -> Void) -> some View {
        Button(label, action: action)
            .font(.expFootnote)
            .foregroundStyle(.white.opacity(TextOpacity.secondary))
    }
}

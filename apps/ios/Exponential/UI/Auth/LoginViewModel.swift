import ExpUI
import ExpCore
import AuthenticationServices
import Foundation
import UIKit
import os

private let logger = Logger(subsystem: "at.exponential", category: "LoginViewModel")

@MainActor @Observable
final class LoginViewModel: NSObject, ASWebAuthenticationPresentationContextProviding,
    ASAuthorizationControllerDelegate, ASAuthorizationControllerPresentationContextProviding {
    /// Where the "Continue with email" branch stands (EXP-857). Hidden until
    /// the user picks it; the code step only exists once a code was actually
    /// sent, so "Resend" and "Use a different email" always have an address.
    enum EmailStep: Equatable {
        case hidden
        case entry
        case code
        /// EXP-1026: the code was accepted for an address with no account —
        /// the account needs a name before the SAME code is resubmitted.
        case name
    }

    /// A branch picked on the cloud chooser (`InstanceView`) before this
    /// screen existed — consumed once the config lands.
    enum Intent: Equatable {
        case email
        case passkey
        case oidc(String)
    }

    static var pendingIntent: Intent?

    var email = ""
    var password = ""
    var code = ""
    /// EXP-1026: the sign-up name the code resubmits with.
    var name = ""
    var emailStep: EmailStep = .hidden
    /// The user opted out of the code flow on an instance that offers both.
    var usePasswordInstead = false
    /// The address the last code went to — what the confirmation line names.
    var codeSentTo: String?
    var sendingCode = false
    var verifyingCode = false
    var loading = false
    var error: String?
    var configLoading = true
    var config: AuthConfig?
    var configError: String?

    private let authApi: AuthApi
    private let auth: AuthRepository
    private var webAuthSession: ASWebAuthenticationSession?
    // The in-flight OAuth attempt's PKCE pair (REV-13). In-memory only —
    // never persisted; last-start-wins (a new attempt replaces the old).
    private var pendingPkce: Pkce?
    // Native Sign in with Apple (EXP-228): the in-flight request's nonce and a
    // strong ref to the controller (ASAuthorizationController does not retain
    // itself for the duration of the sheet). In-memory only.
    private var appleNonce: String?
    private var appleAuthController: ASAuthorizationController?
    // Passkey login (EXP-857): the challenge cookies to replay on verify, a
    // strong ref to the in-flight controller, and which ceremony the shared
    // ASAuthorizationController delegate is currently serving — a failure
    // falls back to the browser handoff rather than the Apple OAuth hop.
    private var passkeyCookieHeader = ""
    private var passkeyAuthController: ASAuthorizationController?
    private var passkeyInFlight = false

    init(authApi: AuthApi, auth: AuthRepository) {
        self.authApi = authApi
        self.auth = auth
        super.init()
    }

    // MARK: - ASWebAuthenticationPresentationContextProviding

    nonisolated func presentationAnchor(for session: ASWebAuthenticationSession) -> ASPresentationAnchor {
        keyWindowAnchor()
    }

    // MARK: - ASAuthorizationControllerPresentationContextProviding

    nonisolated func presentationAnchor(for controller: ASAuthorizationController) -> ASPresentationAnchor {
        keyWindowAnchor()
    }

    nonisolated private func keyWindowAnchor() -> ASPresentationAnchor {
        MainActor.assumeIsolated {
            UIApplication.shared.connectedScenes
                .compactMap { $0 as? UIWindowScene }
                .flatMap(\.windows)
                .first { $0.isKeyWindow } ?? ASPresentationAnchor()
        }
    }

    // MARK: - Auth Config

    func loadConfig() async {
        guard let instanceUrl = auth.instanceUrl else {
            configLoading = false
            configError = "No instance URL"
            return
        }
        configLoading = true
        configError = nil
        do {
            config = try await authApi.fetchAuthConfig(instanceUrl: instanceUrl)
            configLoading = false
        } catch {
            configLoading = false
            configError = error.userFacingMessage
        }
    }

    // MARK: - Password Sign In

    func signIn() async {
        guard !loading, let instanceUrl = auth.instanceUrl else { return }
        loading = true
        error = nil
        let result = await authApi.signInWithPassword(instanceUrl: instanceUrl, email: email, password: password)
        switch result {
        case let .success(token, user):
            await applyLogin(token: token, user: user)
            loading = false
        case let .failure(message):
            error = message
            loading = false
        }
    }

    // MARK: - Email step (EXP-857)

    /// Whether the code flow is what "Continue with email" opens. An instance
    /// with both offers the code first; the password form is one link away.
    var usesCodeFlow: Bool {
        (config?.emailOtpEnabled ?? false) && !usePasswordInstead
    }

    /// Run the branch the cloud chooser picked (once).
    func consumePendingIntent() {
        guard let intent = Self.pendingIntent else { return }
        Self.pendingIntent = nil
        guard config != nil else { return }
        switch intent {
        case .email: showEmailStep()
        case .passkey: startPasskeyLogin()
        case let .oidc(providerId): startOAuthFlow(providerId: providerId)
        }
    }

    func showEmailStep() {
        error = nil
        emailStep = .entry
    }

    /// Mail a fresh code and move to the code field. The server answers 200 for
    /// unknown addresses too, so a success here proves nothing about the
    /// account — by design.
    func sendCode() async {
        guard !sendingCode, let instanceUrl = auth.instanceUrl else { return }
        let address = email.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !address.isEmpty else { return }
        sendingCode = true
        error = nil
        let result = await authApi.sendSignInCode(instanceUrl: instanceUrl, email: address)
        sendingCode = false
        switch result {
        case .success:
            code = ""
            codeSentTo = address
            emailStep = .code
        case let .tooManyCodes(message):
            // The latest code still works: on to the field for it.
            error = message
            codeSentTo = address
            emailStep = .code
        case let .failure(message):
            error = message
        }
    }

    func resendCode() async {
        await sendCode()
    }

    func verifyCode() async {
        guard !verifyingCode, let instanceUrl = auth.instanceUrl else { return }
        let address = codeSentTo ?? email.trimmingCharacters(in: .whitespacesAndNewlines)
        let entered = code.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !entered.isEmpty else { return }
        verifyingCode = true
        error = nil
        let result = await authApi.signInWithEmailCode(
            instanceUrl: instanceUrl, email: address, code: entered
        )
        await applyCodeResult(result)
    }

    /// EXP-1026: the name step's submit — the SAME code, now with `name`.
    func submitName() async {
        guard !verifyingCode, let instanceUrl = auth.instanceUrl else { return }
        let address = codeSentTo ?? email.trimmingCharacters(in: .whitespacesAndNewlines)
        let entered = code.trimmingCharacters(in: .whitespacesAndNewlines)
        let given = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !given.isEmpty else {
            error = EmailCodeSignUpCopy.emptyNameError
            return
        }
        verifyingCode = true
        error = nil
        let result = await authApi.signInWithEmailCode(
            instanceUrl: instanceUrl, email: address, code: entered, name: given
        )
        await applyCodeResult(result)
    }

    private func applyCodeResult(_ result: EmailCodeSignInResult) async {
        switch result {
        case let .success(token, user):
            await applyLogin(token: token, user: user)
            verifyingCode = false
        case .nameRequired:
            // Keep the code: the server did not consume it.
            verifyingCode = false
            emailStep = .name
        case let .failure(message):
            error = message
            verifyingCode = false
        }
    }

    /// Back to the address field, keeping whatever was typed there.
    func changeEmail() {
        code = ""
        name = ""
        codeSentTo = nil
        error = nil
        emailStep = .entry
    }

    /// The one-way escape to the password form on an instance that has both.
    func usePassword() {
        code = ""
        codeSentTo = nil
        error = nil
        usePasswordInstead = true
        emailStep = .entry
    }

    // MARK: - Passkey (EXP-857)

    /// Run the on-device WebAuthn assertion against the instance's own relying
    /// party id. Cancel is silent; anything else (no associated domain on a
    /// self-hosted instance, no credential, a rejected assertion) falls back to
    /// the browser handoff, where the user can finish with any method.
    func startPasskeyLogin() {
        guard !loading, !passkeyInFlight else { return }
        loading = true
        error = nil
        passkeyInFlight = true
        Task { @MainActor in
            guard let instanceUrl = self.auth.instanceUrl else {
                self.passkeyInFlight = false
                self.startBrowserLoginFlow()
                return
            }
            let result = await self.authApi.passkeyAuthenticationOptions(instanceUrl: instanceUrl)
            guard case let .success(options) = result else {
                logger.info("No passkey options, falling back to the browser handoff")
                self.passkeyInFlight = false
                self.startBrowserLoginFlow()
                return
            }
            // EXP-857 (security): the rpId is the SERVER's claim, and iOS
            // scopes a passkey by rpId alone. A hostile instance asking for
            // app.exponential.at would get the authenticator to sign its
            // challenge with the user's cloud credential — refuse and hand off
            // to the browser, which enforces the origin itself.
            guard PasskeyWire.relyingPartyMatchesInstance(
                rpId: options.rpId, instanceUrl: instanceUrl
            ) else {
                logger.error("Passkey rpId does not match the instance host, refusing the ceremony")
                self.passkeyCookieHeader = ""
                self.passkeyInFlight = false
                self.startBrowserLoginFlow()
                return
            }
            self.passkeyCookieHeader = options.cookieHeader
            let provider = ASAuthorizationPlatformPublicKeyCredentialProvider(
                relyingPartyIdentifier: options.rpId
            )
            let request = provider.createCredentialAssertionRequest(challenge: options.challenge)
            if !options.allowedCredentialIds.isEmpty {
                request.allowedCredentials = options.allowedCredentialIds.map {
                    ASAuthorizationPlatformPublicKeyCredentialDescriptor(credentialID: $0)
                }
            }
            let controller = ASAuthorizationController(authorizationRequests: [request])
            controller.delegate = self
            controller.presentationContextProvider = self
            self.passkeyAuthController = controller
            controller.performRequests()
        }
    }

    /// The browser handoff (contract §4): the web login page finishes with ANY
    /// method and returns through the existing PKCE deep link.
    func startBrowserLoginFlow() {
        loading = false
        let pkce = Pkce.generate()
        guard let instanceUrl = auth.instanceUrl,
              let url = authApi.browserLoginStartUrl(instanceUrl: instanceUrl, codeChallenge: pkce.challenge) else {
            error = "Could not build the sign-in URL"
            return
        }
        pendingPkce = pkce
        launchWebAuth(url: url)
    }

    private func completePasskeySignIn(assertion: PasskeyAssertion) async {
        passkeyAuthController = nil
        passkeyInFlight = false
        let cookieHeader = passkeyCookieHeader
        passkeyCookieHeader = ""
        guard let instanceUrl = auth.instanceUrl else {
            startBrowserLoginFlow()
            return
        }
        let result = await authApi.verifyPasskeyAuthentication(
            instanceUrl: instanceUrl, cookieHeader: cookieHeader, assertion: assertion
        )
        switch result {
        case let .success(token, user):
            error = nil
            await applyLogin(token: token, user: user)
            loading = false
        case let .failure(message):
            logger.info("Passkey verification failed, falling back to the browser: \(message)")
            startBrowserLoginFlow()
        }
    }

    // Fetch the session (incl. onboardingCompletedAt) with the new token BEFORE
    // persisting it, so the onboarding flag lands together with the token and
    // the nav gate never sees a returning user as "not onboarded". Falls back
    // to the sign-in fields if the session fetch fails.
    private func applyLogin(token: String, user: AuthUser?) async {
        guard let instanceUrl = auth.instanceUrl else { return }
        let session = await authApi.fetchSessionRetrying(instanceUrl: instanceUrl, token: token)
        // A login must resolve a stable userId before its token is persisted —
        // per-user account identity (and the DB file) is keyed on it. If neither
        // the session read nor the sign-in body yields one, fail the login
        // rather than persist an unattributable token (the old userId==nil
        // read-only bug class).
        guard let userId = session?.id ?? user?.id, !userId.isEmpty else {
            error = "Couldn't verify your account. Please try signing in again."
            return
        }
        auth.setToken(
            token,
            email: session?.email ?? user?.email,
            name: session?.name ?? user?.name,
            userId: userId,
            isAdmin: session?.isAdmin ?? user?.isAdmin ?? false,
            onboardingCompletedAt: session?.onboardingCompletedAt,
            onboardingKnown: session != nil
        )
    }

    // MARK: - OAuth

    func startOAuthFlow(providerId: String) {
        let pkce = Pkce.generate()
        guard let instanceUrl = auth.instanceUrl,
              let url = authApi.oauthStartUrl(instanceUrl: instanceUrl, providerId: providerId, codeChallenge: pkce.challenge) else {
            error = "Could not build OAuth URL"
            return
        }
        pendingPkce = pkce
        launchWebAuth(url: url)
    }

    func startGoogleOAuthFlow() {
        let pkce = Pkce.generate()
        guard let instanceUrl = auth.instanceUrl,
              let url = authApi.googleStartUrl(instanceUrl: instanceUrl, codeChallenge: pkce.challenge) else {
            error = "Could not build Google OAuth URL"
            return
        }
        pendingPkce = pkce
        launchWebAuth(url: url)
    }

    // Native Sign in with Apple (EXP-228). Runs the on-device ASAuthorization
    // sheet first — the only path that yields the user's name, since Apple
    // delivers `fullName` solely in this credential and never in the idToken —
    // then exchanges the identityToken for a Better Auth session. Any failure
    // other than an explicit user cancel falls back automatically to the web
    // OAuth hop, so self-hosted / pre-SIWA servers keep working.
    func startAppleOAuthFlow() {
        guard !loading else { return }
        loading = true
        error = nil

        let nonce = Self.randomNonce()
        appleNonce = nonce

        let request = ASAuthorizationAppleIDProvider().createRequest()
        request.requestedScopes = [.fullName, .email]
        request.nonce = nonce

        let controller = ASAuthorizationController(authorizationRequests: [request])
        controller.delegate = self
        controller.presentationContextProvider = self
        appleAuthController = controller
        controller.performRequests()
    }

    // The original web OAuth hop, kept as the automatic fallback for native
    // SIWA failures (idToken exchange rejected, malformed credential, or any
    // non-cancel authorization error).
    private func startAppleWebOAuthFlow() {
        loading = false
        let pkce = Pkce.generate()
        guard let instanceUrl = auth.instanceUrl,
              let url = authApi.appleStartUrl(instanceUrl: instanceUrl, codeChallenge: pkce.challenge) else {
            error = "Could not build Apple OAuth URL"
            return
        }
        pendingPkce = pkce
        launchWebAuth(url: url)
    }

    // MARK: - ASAuthorizationControllerDelegate

    nonisolated func authorizationController(
        controller: ASAuthorizationController,
        didCompleteWithAuthorization authorization: ASAuthorization
    ) {
        // One delegate serves two ceremonies (SIWA and passkey) — the
        // credential type says which one came back.
        if let assertion = authorization.credential as? ASAuthorizationPlatformPublicKeyCredentialAssertion {
            // Reduce the non-Sendable credential to raw bytes before the hop.
            let userHandle = assertion.userID
            let passkey = PasskeyAssertion(
                credentialId: assertion.credentialID,
                clientDataJSON: assertion.rawClientDataJSON,
                authenticatorData: assertion.rawAuthenticatorData,
                signature: assertion.signature,
                userHandle: (userHandle?.isEmpty ?? true) ? nil : userHandle,
                attachment: "platform"
            )
            Task { @MainActor in
                await self.completePasskeySignIn(assertion: passkey)
            }
            return
        }

        // identityToken is Data? holding the raw JWT bytes — decode as UTF-8.
        guard let credential = authorization.credential as? ASAuthorizationAppleIDCredential,
              let tokenData = credential.identityToken,
              let identityToken = String(data: tokenData, encoding: .utf8) else {
            Task { @MainActor in self.startAppleWebOAuthFlow() }
            return
        }
        // Capture the name NOW — Apple sends `fullName` only on this credential
        // (blank on every subsequent sign-in for an existing pairing).
        var fullName: String?
        if let components = credential.fullName {
            let formatter = PersonNameComponentsFormatter()
            formatter.style = .default
            let formatted = formatter.string(from: components)
                .trimmingCharacters(in: .whitespacesAndNewlines)
            fullName = formatted.isEmpty ? nil : formatted
        }
        Task { @MainActor in
            await self.completeAppleSignIn(identityToken: identityToken, fullName: fullName)
        }
    }

    nonisolated func authorizationController(
        controller: ASAuthorizationController,
        didCompleteWithError error: Error
    ) {
        // Reduce the non-Sendable error to Sendable values before hopping to the
        // main actor.
        let cancelled = (error as? ASAuthorizationError)?.code == .canceled
        let description = error.localizedDescription
        Task { @MainActor in
            self.appleAuthController = nil
            self.passkeyAuthController = nil
            let wasPasskey = self.passkeyInFlight
            self.passkeyInFlight = false
            self.passkeyCookieHeader = ""
            if cancelled {
                // User cancelled the sheet — stay silent, no fallback.
                self.error = nil
                self.loading = false
                return
            }
            if wasPasskey {
                // No credential on this device, no associated domain on a
                // self-hosted instance, a rejected assertion: let the browser
                // finish the login with whatever method the user has.
                logger.info("Passkey ceremony failed, falling back to the browser: \(description)")
                self.startBrowserLoginFlow()
                return
            }
            // Any other authorization failure → fall back to the web OAuth hop.
            logger.info("Native SIWA failed, falling back to web: \(description)")
            self.startAppleWebOAuthFlow()
        }
    }

    // Exchange the Apple identityToken for a session and complete the login. On
    // exchange failure (e.g. a server without APPLE_APP_BUNDLE_IDENTIFIER) fall
    // back to the web hop instead of surfacing an error.
    private func completeAppleSignIn(identityToken: String, fullName: String?) async {
        appleAuthController = nil
        let nonce = appleNonce
        appleNonce = nil
        guard let instanceUrl = auth.instanceUrl else {
            startAppleWebOAuthFlow()
            return
        }
        // The nonce sent here is the SAME raw string set on the request: Apple
        // embeds the request nonce verbatim in the idToken's `nonce` claim and
        // Better Auth compares raw equality.
        let result = await authApi.signInWithApple(
            instanceUrl: instanceUrl, identityToken: identityToken, nonce: nonce
        )
        switch result {
        case let .success(token, user):
            error = nil
            // Push the captured Apple name BEFORE applyLogin so the session
            // fetch it performs already reflects the name. Only when the stored
            // name is still blank — never clobber an existing non-empty name.
            if let fullName, !fullName.isEmpty,
               (user.name ?? "").trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                _ = await authApi.updateUserName(instanceUrl: instanceUrl, token: token, name: fullName)
            }
            await applyLogin(token: token, user: user)
            loading = false
        case .failure:
            logger.info("Native SIWA exchange failed, falling back to web")
            startAppleWebOAuthFlow()
        }
    }

    // A random 32-hex-char nonce for the SIWA request.
    private static func randomNonce(length: Int = 32) -> String {
        let hex = "0123456789abcdef"
        var result = ""
        for _ in 0..<length {
            result.append(hex.randomElement()!)
        }
        return result
    }

    func handleOAuthToken(_ token: String) async {
        await applyLogin(token: token, user: nil)
    }

    func goBack() {
        auth.clearInstanceUrl()
    }

    // MARK: - Private

    /// Human copy for the `error` reason the server deep-links back on a failed
    /// OAuth hop (REV2-53 — `exponential://oauth-return?error=…`). Mirrors the
    /// web's `oauthErrorMessage`; unknown reasons get the generic line.
    static func oauthErrorMessage(_ reason: String) -> String {
        switch reason {
        case "access_denied":
            return "Sign-in was cancelled."
        case "state_missing", "state_invalid", "state_mismatch", "state_not_found",
             "please_restart_the_process":
            return "That sign-in link expired. Please try again."
        case "no_session", "session_cookie_missing":
            return "Sign-in didn't complete on the server. Please try again."
        case "account_not_linked":
            return SignInCopy.accountNotLinked
        default:
            return "Couldn't complete sign-in. Please try again."
        }
    }

    private func launchWebAuth(url: URL) {
        logger.info("Starting OAuth: \(url.absoluteString)")

        let session = ASWebAuthenticationSession(
            url: url,
            callbackURLScheme: "exponential"
        ) { [weak self] callbackURL, authError in
            guard let self else { return }

            Task { @MainActor in
                if let authError {
                    let nsError = authError as NSError
                    if nsError.domain == ASWebAuthenticationSessionErrorDomain,
                       nsError.code == ASWebAuthenticationSessionError.canceledLogin.rawValue {
                        self.error = nil
                    } else {
                        self.error = authError.userFacingMessage
                    }
                    self.webAuthSession = nil
                    return
                }

                guard let callbackURL else {
                    self.error = "No callback URL received"
                    self.webAuthSession = nil
                    return
                }

                logger.info("OAuth callback: \(callbackURL.absoluteString)")

                // One parser for every oauth-return shape (EXP-1126:
                // `OAuthReturn`, fragment over query, error > linked > code).
                let callback = OAuthReturn.parse(callbackURL)

                // Failure handoff (REV2-53): every failing branch of the web
                // hop deep-links back with `error=<reason>` so the auth sheet
                // completes here instead of stranding the user on an https
                // page they can only dismiss.
                if case let .error(reason) = callback {
                    logger.info("OAuth callback error: \(reason)")
                    self.pendingPkce = nil
                    self.error = Self.oauthErrorMessage(reason)
                    self.webAuthSession = nil
                    return
                }

                // PKCE code (REV-13): redeem via /api/mobile-oauth-exchange
                // with the in-memory verifier — never a raw token on the wire.
                if case let .code(code) = callback {
                    guard let pkce = self.pendingPkce else {
                        self.error = "Couldn't verify your sign-in. Please try again."
                        self.webAuthSession = nil
                        return
                    }
                    self.pendingPkce = nil
                    guard let instanceUrl = self.auth.instanceUrl,
                          let token = await self.authApi.exchangeOauthCode(
                              instanceUrl: instanceUrl, code: code, codeVerifier: pkce.verifier
                          ) else {
                        self.error = "Couldn't verify your sign-in. Please try again."
                        self.webAuthSession = nil
                        return
                    }
                    self.error = nil
                    await self.handleOAuthToken(token)
                    self.webAuthSession = nil
                    return
                }

                self.error = "No code in callback: \(callbackURL.absoluteString)"
                self.webAuthSession = nil
            }
        }
        session.presentationContextProvider = self
        session.prefersEphemeralWebBrowserSession = false
        webAuthSession = session

        let started = session.start()
        logger.info("OAuth session.start() returned: \(started)")
        if !started {
            error = "Failed to start authentication session"
            webAuthSession = nil
        }
    }
}

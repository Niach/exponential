import Foundation

// Digs a clean, user-facing message (and the tRPC error code) out of a failed
// tRPC call so surfaces can show the server's message instead of a raw
// response body and can tell a limit refusal apart — the native analogue of
// web's isPlanLimitError / err.message. Since EXP-219 the same extraction
// also backs `TrpcError.errorDescription`, so a raw body can never reach the
// screen through plain `localizedDescription` either.

/// Prefix of every limit throw in the server's lib/billing.ts, alongside the
/// `PRECONDITION_FAILED` tRPC code. Kept in sync with the web
/// `PLAN_LIMIT_MESSAGE_PREFIX`. Everything is free (EXP-2259): the only
/// limits left are a team's storage and the number of teams one person owns.
public let planLimitMessagePrefix = "Your plan allows"

/// Neutral copy for a limit refusal that is not about storage (the owned-teams
/// cap). Byte-identical with Android. The server's message may still carry upgrade wording.
public let planLimitNeutralMessage = "You've reached the limit."

/// The ONE sentence every client shows when a request never reached the
/// server (EXP-533). Byte-identical on web, iOS, Android and desktop: a
/// transport failure must read as "you are offline", never as Apple's
/// `URLError` text ("A server with the specified hostname could not be
/// found."), Chrome's "Failed to fetch" or reqwest's URL dump.
public let offlineErrorMessage = "You're offline. Check your connection and try again."

struct TrpcErrorBody {
    let message: String
    let code: String?

    /// Parse the tRPC error envelope, tolerating the non-batched
    /// `{ "error": {...} }` form, the batched `[ { "error": {...} } ]` form,
    /// and a nested `{ "error": { "json": {...} } }` payload.
    static func parse(_ body: String) -> TrpcErrorBody? {
        guard let data = body.data(using: .utf8),
              let root = try? JSONSerialization.jsonObject(with: data) else { return nil }
        let errorObj: [String: Any]?
        if let dict = root as? [String: Any] {
            errorObj = dict["error"] as? [String: Any]
        } else if let arr = root as? [Any], let first = arr.first as? [String: Any] {
            errorObj = first["error"] as? [String: Any]
        } else {
            errorObj = nil
        }
        guard let error = errorObj else { return nil }
        let payload = (error["json"] as? [String: Any]) ?? error
        let message = (payload["message"] as? String) ?? ""
        let code = (payload["data"] as? [String: Any])?["code"] as? String
        return TrpcErrorBody(message: message, code: code)
    }

    /// The server's user-presentable `message` (limit copy swapped for the
    /// native text), or nil when the body carries no extractable message —
    /// the structural sanitizer behind `TrpcError.errorDescription` (EXP-219).
    static func userMessage(fromBody body: String) -> String? {
        guard let parsed = parse(body), !parsed.message.isEmpty else { return nil }
        return parsed.presentableMessage
    }

    /// Limit detection (`PRECONDITION_FAILED` + the "Your plan allows"
    /// prefix — the code alone is shared with other preconditions).
    var isPlanLimit: Bool {
        code == "PRECONDITION_FAILED" && message.hasPrefix(planLimitMessagePrefix)
    }

    /// The storage limit, the one limit with its own sentence.
    var isStorageLimit: Bool {
        isPlanLimit && message.contains("storage")
    }

    /// The one place that decides which server messages render verbatim and
    /// which are replaced: everything passes through except the limit
    /// refusals, whose server wording is written for the web.
    var presentableMessage: String {
        if isStorageLimit { return storageFullNeutralMessage }
        if isPlanLimit { return planLimitNeutralMessage }
        // #FEED-250: an older server's `The tree is at epoch N` never reaches
        // a surface: the refusal's copy stands in (sealed-content.json `staleTree`).
        if isStaleTreeRefusal(message) { return staleTreeRefusal }
        return message
    }
}

public extension Error {
    /// True when the request never reached the server: DNS, connect, TLS-less
    /// connectivity and roaming/data failures from `URLSession`, which
    /// `HTTPClient.perform` rethrows unwrapped. A `TrpcError` is NEVER offline
    /// — it means the server answered.
    var isOfflineError: Bool {
        guard let urlError = self as? URLError else { return false }
        switch urlError.code {
        case .notConnectedToInternet,
             .dnsLookupFailed,
             .cannotFindHost,
             .cannotConnectToHost,
             .networkConnectionLost,
             .timedOut,
             .internationalRoamingOff,
             .dataNotAllowed:
            return true
        default:
            return false
        }
    }

    /// A clean, user-facing message (EXP-533). A transport failure reads as the
    /// shared offline sentence; for `TrpcError.httpError` the tRPC error
    /// `message` is extracted from the JSON body; otherwise the localized
    /// description. Limit refusals are replaced with native copy ("Team
    /// storage is full." for storage).
    var userFacingMessage: String {
        if isOfflineError { return offlineErrorMessage }
        guard let trpcError = self as? TrpcError,
              case let .httpError(_, body) = trpcError,
              let parsed = TrpcErrorBody.parse(body),
              !parsed.message.isEmpty
        else { return localizedDescription }
        return parsed.presentableMessage
    }

    /// Historical name for `userFacingMessage`, kept so the existing call sites
    /// pick the offline sentence up unchanged.
    var trpcUserMessage: String { userFacingMessage }

    /// The tRPC error `code` (`NOT_FOUND`, `FORBIDDEN`, `PRECONDITION_FAILED`,
    /// …) of a failed call, or nil for anything that isn't a tRPC error
    /// envelope (transport failures, non-tRPC errors). Lets a caller tell a
    /// permanent server "no" from a transient network failure without matching
    /// on message text.
    var trpcErrorCode: String? {
        guard let trpcError = self as? TrpcError,
              case let .httpError(_, body) = trpcError else { return nil }
        return TrpcErrorBody.parse(body)?.code
    }

    /// True when a tRPC failure is a limit refusal (`PRECONDITION_FAILED` +
    /// the "Your plan allows" message): storage full or the owned-teams cap.
    var isPlanLimitError: Bool {
        guard let trpcError = self as? TrpcError,
              case let .httpError(_, body) = trpcError,
              let parsed = TrpcErrorBody.parse(body) else { return false }
        return parsed.isPlanLimit
    }
}

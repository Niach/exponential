import Foundation

public enum ShapeMessage<T: Sendable>: Sendable {
    case insert(key: String, value: T)
    case update(key: String, value: T)
    case partialUpdate(key: String, columns: Data)
    case delete(key: String, value: T?)
    case upToDate
    case mustRefetch
}

extension ShapeMessage {
    /// The row's Electric key; nil for a control message.
    var key: String? {
        switch self {
        case let .insert(key, _), let .update(key, _), let .partialUpdate(key, _), let .delete(key, _): key
        case .upToDate, .mustRefetch: nil
        }
    }
}

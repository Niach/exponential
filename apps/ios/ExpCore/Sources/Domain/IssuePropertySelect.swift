import Foundation

// #EXP-2628 (`issue-property-select.json`, its `$comment` is the spec): an
// issue's Status, Priority and Estimate as THE genUI Select's props ×4 (TS
// reference `issue-property-select.ts`, Rust `domain::issue_property_select`,
// Kotlin `domain/IssuePropertySelect`). Every host mounts the node in a genUI
// surface and maps `change {value}` back: status and priority = the value as
// is, estimate through `estimateChange`.
public enum IssuePropertySelect {
    /// Fixture `copy`.
    public enum Copy {
        public static let status = "Status"
        public static let priority = "Priority"
        public static let estimate = "Estimate"
        public static let noEstimate = "No estimate"
        public static let doNothing = "Do nothing"
    }

    /// Fixture `colors.neutral`.
    public static let neutral = "#A1A1AA"

    /// Fixture `builtinColors.status`: THE semantic tokens a builtin row wears.
    public static let statusColors: [String: String] = [
        "backlog": "#A1A1AA", "in_progress": "#FACC15", "in_review": "#22C55E",
        "done": "#3B82F6", "cancelled": "#A1A1AA", "duplicate": "#A1A1AA",
    ]

    /// Fixture `builtinColors.priority`.
    public static let priorityColors: [String: String] = [
        "urgent": "#EF4444", "high": "#F97316", "medium": "#FACC15", "low": "#3B82F6", "none": "#A1A1AA",
    ]

    /// Fixture `priorities`, in the contract's display order.
    public static let priorities: [(value: String, label: String, icon: String)] = [
        ("urgent", "Urgent", "triangle-alert"),
        ("high", "High", "signal-high"),
        ("medium", "Medium", "signal-medium"),
        ("low", "Low", "signal-low"),
        ("none", "No priority", "minus"),
    ]

    /// A resolved team status row as a surface offers it.
    public struct Status: Equatable, Sendable {
        public let id: String
        public let name: String
        /// The resolved glyph (registry name).
        public let icon: String
        /// The row's hex (custom rows paint it).
        public let color: String?
        /// Nil = a custom row.
        public let builtinKey: String?

        public init(id: String, name: String, icon: String, color: String?, builtinKey: String?) {
            self.id = id
            self.name = name
            self.icon = icon
            self.color = color
            self.builtinKey = builtinKey
        }

        public init(_ status: ResolvedIssueStatus) {
            self.init(
                id: status.id, name: status.name, icon: status.iconName,
                color: status.colorHex, builtinKey: status.builtinKey?.rawValue
            )
        }
    }

    private static func base(_ name: String, _ label: String, title: String?) -> [String: CardJSON] {
        [
            "triggerVariant": .string("button"), "name": .string(name), "label": .string(label),
            "title": .string(title.flatMap { $0.isEmpty ? nil : $0 } ?? label), "placeholder": .string(label),
        ]
    }

    private static func option(_ label: String, _ value: String, icon: String? = nil, iconColor: String? = nil) -> CardJSON {
        var fields: [String: CardJSON] = ["label": .string(label), "value": .string(value)]
        if let icon { fields["icon"] = .string(icon) }
        if let iconColor { fields["iconColor"] = .string(iconColor) }
        return .object(fields)
    }

    /// `statusCases`: one option per row (a builtin's semantic tone, a custom
    /// row's hex, an empty one neutral); `none` appends Do nothing.
    public static func statusProps(statuses: [Status], value: String?, none: Bool = false, title: String? = nil) -> CardJSON {
        var options = statuses.map { status in
            let tone = status.builtinKey.flatMap { statusColors[$0] }
                ?? status.color.flatMap { $0.isEmpty ? nil : $0 } ?? neutral
            return option(status.name, status.id, icon: status.icon, iconColor: tone)
        }
        if none { options.append(option(Copy.doNothing, "none", icon: "ban", iconColor: neutral)) }
        var props = base("status", Copy.status, title: title)
        props["value"] = .string(value ?? "")
        props["options"] = .array(options)
        return .object(props)
    }

    /// `priorityCases`.
    public static func priorityProps(value: String?, title: String? = nil) -> CardJSON {
        var props = base("priority", Copy.priority, title: title)
        props["value"] = .string(value ?? "")
        props["options"] = .array(priorities.map { option($0.label, $0.value, icon: $0.icon, iconColor: priorityColors[$0.value]) })
        return .object(props)
    }

    /// `estimateCases`: No estimate, then the scale's ladder (plus an
    /// off-ladder current value) by issue-estimate.json's full label.
    public static func estimateProps(scale: String, value: Int?, title: String? = nil) -> CardJSON {
        var props = base("estimate", Copy.estimate, title: title)
        props["value"] = .string(value.map(String.init) ?? "none")
        props["options"] = .array(
            [option(Copy.noEstimate, "none")]
                + IssueEstimate.pickerValues(current: value, scale: scale).map {
                    option(IssueEstimate.label($0, scale: scale), String($0))
                }
        )
        return .object(props)
    }

    /// `estimateChangeCases`: the Select's value as the estimate (nil =
    /// cleared); only a whole number >= 0 counts.
    public static func estimateChange(_ value: String) -> Int? {
        guard value.range(of: #"^\d+$"#, options: .regularExpression) != nil else { return nil }
        return Int(value)
    }
}

import Foundation

/// #EXP-2583 (fixtures/board-flow.json, view `board-flow`): a board's Flow
/// page as ONE genUI tree (Segmented, Grid of StatTiles, line Chart), painted
/// by `ExponentialSurface`. A line-for-line port of web
/// `apps/web/src/lib/board-flow-view.ts`: the same node ids, props and child
/// order (`BoardFlowViewTests` replays `viewCases`).
public enum BoardFlowView {
    /// One week of `boards.flow` (weeks start Monday, oldest first).
    public struct Week: Decodable, Equatable, Sendable {
        public let weekStart: String
        public let created: Int
        public let closed: Int
        public let open: Int

        public init(weekStart: String, created: Int, closed: Int, open: Int) {
            self.weekStart = weekStart
            self.created = created
            self.closed = closed
            self.open = open
        }
    }

    /// `boards.flow {boardId, weeks}`'s result.
    public struct Result: Decodable, Equatable, Sendable {
        public let weeks: Int
        public let flow: [Week]
    }

    public enum Copy {
        public static let title = "Flow"
        public static let weeks = "{n} weeks"
        public static let created = "Created"
        public static let closed = "Closed"
        public static let open = "Open now"
    }

    public enum Events {
        /// The weeks Segmented's change; payload `value` = the weeks.
        public static let weeks = "flow-weeks"
    }

    public static let weekOptions = [4, 12, 26]
    public static let defaultWeeks = 12
    public static let chartHeight = 240
    public static let phoneLabelEvery = 3
    public static let months = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"]

    /// A week's Monday (`yyyy-mm-dd`) as `d MMM`.
    public static func weekLabel(_ weekStart: String) -> String {
        let parts = weekStart.split(separator: "-").map { Int($0) ?? 0 }
        let month = parts.count > 1 ? parts[1] : 1
        let day = parts.count > 2 ? parts[2] : 0
        return "\(day) \(months[min(max(month, 1), 12) - 1])"
    }

    /// The weeks a `flow-weeks` payload picks (nil = not an option).
    public static func weeks(from payload: [String: CardJSON]?) -> Int? {
        let raw: Int? = switch payload?["value"] {
        case let .string(value)?: Int(value)
        case let .number(value)?: Int(value)
        default: nil
        }
        return raw.flatMap { weekOptions.contains($0) ? $0 : nil }
    }

    private static func node(
        _ id: String, _ component: String, props: [String: CardJSON], children: [CardJSON]? = nil, change: String? = nil
    ) -> CardJSON {
        var out: [String: CardJSON] = ["id": .string(id), "component": .string(component), "props": .object(props)]
        if let children { out["children"] = .array(children) }
        if let change { out["on"] = .object(["change": .object(["event": .object(["name": .string(change)])])]) }
        return .object(out)
    }

    private static func tile(_ id: String, _ label: String, _ value: Int) -> CardJSON {
        node(id, "StatTile", props: ["label": .string(label), "value": .string(String(value))])
    }

    public static func tree(_ flow: [Week], weeks: Int, phone: Bool = false) -> CardJSON {
        let range = node("flow-range", "Segmented", props: [
            "items": .array(weekOptions.map { n in
                .object([
                    "label": .string(Copy.weeks.replacingOccurrences(of: "{n}", with: String(n))),
                    "value": .string(String(n)),
                ])
            }),
            "value": .string(String(weeks)),
        ], change: Events.weeks)
        let tiles = node("flow-tiles", "Grid", props: ["columns": .object(["base": .number(3)])], children: [
            tile("flow-created", Copy.created, flow.reduce(0) { $0 + $1.created }),
            tile("flow-closed", Copy.closed, flow.reduce(0) { $0 + $1.closed }),
            tile("flow-open", Copy.open, flow.last?.open ?? 0),
        ])
        // A phone keeps every `phoneLabelEvery`-th label, counted from the newest week.
        let categories = flow.enumerated().map { i, week in
            !phone || (flow.count - 1 - i) % phoneLabelEvery == 0 ? weekLabel(week.weekStart) : ""
        }
        let chart = node("flow-chart", "Chart", props: [
            "kind": .string("line"),
            "categories": .array(categories.map(CardJSON.string)),
            "series": .array([
                .object([
                    "name": .string(Copy.created), "values": .array(flow.map { .number(Double($0.created)) }),
                    "tone": .string("primary"),
                ]),
                .object([
                    "name": .string(Copy.closed), "values": .array(flow.map { .number(Double($0.closed)) }),
                    "tone": .string("success"),
                ]),
            ]),
            "showLegend": .bool(true),
            "height": .number(Double(chartHeight)),
        ])
        return node("flow", "Stack", props: ["gap": .string("md")], children: [range, tiles, chart])
    }
}

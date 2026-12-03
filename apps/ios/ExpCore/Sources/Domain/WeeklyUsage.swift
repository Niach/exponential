import Foundation

// #EXP-2370 (for #EXP-2288): THE weekly limit bar of the Exponential AI
// account, inside the composer's usage overlay (`AgentUsageSheet`), and the
// inline Alert over the composer once the week is used up. Pure and locked by
// `packages/domain-contract/fixtures/weekly-usage.json` (its `$comment` holds
// the rules; `WeeklyUsageTests` replays every case). The ×4 twins: web
// `@exp/domain-contract/weekly-usage` (the reference), desktop
// `domain::weekly_usage`, Android `domain/WeeklyUsage.kt`.

/// The `billing.weeklyUsage {sessionId}` feed (null = nothing to draw).
public struct WeeklyUsageFeed: Codable, Equatable, Sendable {
    public struct Model: Codable, Equatable, Sendable {
        public let id: String
        public let label: String
        public let used: Double

        public init(id: String, label: String, used: Double) {
            self.id = id
            self.label = label
            self.used = used
        }
    }

    public struct Usage: Codable, Equatable, Sendable {
        /// The start of the window these figures were counted in.
        public var windowStart: String
        /// The week's allowance, in the units of `used`.
        public let limit: Double
        public let models: [Model]

        public init(windowStart: String, limit: Double, models: [Model]) {
            self.windowStart = windowStart
            self.limit = limit
            self.models = models
        }
    }

    /// `s` | `m`; anything else reads as `m` (no upgrade offered).
    public let tier: String?
    /// This session's turns run on the Exponential AI account; false = an
    /// own Claude / Codex login, never walled by this.
    public let gateway: Bool
    /// The plan's anchor: the windows are the 7-day steps from it.
    public let periodStart: String
    public var usage: Usage?

    public init(tier: String?, gateway: Bool, periodStart: String, usage: Usage?) {
        self.tier = tier
        self.gateway = gateway
        self.periodStart = periodStart
        self.usage = usage
    }
}

/// One slice of the bar: percent of the WHOLE track, two decimals, clipped.
public struct WeeklyBarSlice: Codable, Equatable, Sendable, Identifiable {
    public let key: String
    public let tone: String
    public let percent: Double
    public var id: String { key }
}

/// One legend row: swatch, label, its share of what was used (`72%`).
public struct WeeklyModelRow: Codable, Equatable, Sendable, Identifiable {
    public let key: String
    public let label: String
    public let tone: String
    public let share: String
    public var id: String { key }
}

public struct WeeklyAlertAction: Codable, Equatable, Sendable, Identifiable {
    public enum Id: String, Codable, Sendable { case upgrade, ownAccount }
    public let id: Id
    public let label: String
}

public struct WeeklyAlert: Codable, Equatable, Sendable {
    public let title: String
    /// The reset line (M only), else nil.
    public let detail: String?
    public let actions: [WeeklyAlertAction]
}

public struct WeeklyUsageView: Codable, Equatable, Sendable {
    public let title: String
    public let percent: Int
    public let headline: String
    /// `normal` | `warning` | `danger`.
    public let severity: String
    public let bar: [WeeklyBarSlice]
    public let rows: [WeeklyModelRow]
    public let resetsAt: String
    public let resets: String
    public let blocked: Bool
    public let alert: WeeklyAlert?
    public let sendDisabled: Bool

    /// The bar as `SegmentedTrack` slices.
    public var slices: [ContextBarSlice] {
        bar.map { ContextBarSlice(key: $0.key, tone: $0.tone, percent: $0.percent) }
    }
}

public enum WeeklyUsage {
    public enum Copy {
        public static let title = "Weekly limit"
        public static let alertTitle = "Weekly limit reached"
        public static let upgrade = "Upgrade to M"
        public static let ownAccount = "Use own account"
        public static let resets = "Resets {day} {time}"
    }

    public enum TestIds {
        public static let section = "weekly-usage"
        public static let bar = "weekly-usage-bar"
        public static let row = "weekly-usage-row"
        public static let alert = "weekly-limit-alert"
    }

    public static let upgradeUrl = "https://exponential.at/pricing"
    /// The SegmentedBar tones by rank; `neutral` past the list.
    public static let tones = ["blue", "violet", "teal", "orange", "pink", "yellow", "green"]
    public static let warningAt = 75
    public static let dangerAt = 95
    /// How often the composer re-reads the feed while it is on screen.
    public static let refreshSeconds: Double = 60

    static let weekMs: Double = 7 * 24 * 60 * 60 * 1000
    static let weekdays = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"]

    /// The window holding `now`: the 7-day step from `periodStart` (floor,
    /// so a `now` before the anchor lands in the week before it). Ms.
    public static func window(periodStart: Double, now: Double) -> (start: Double, end: Double) {
        let k = ((now - periodStart) / weekMs).rounded(.down)
        let start = periodStart + k * weekMs
        return (start, start + weekMs)
    }

    /// `Resets Mon 09:00` in the viewer's local time.
    public static func resetsLine(_ resetsAtMs: Double, utcOffsetMinutes: Int) -> String {
        let local = Date(timeIntervalSince1970: (resetsAtMs + Double(utcOffsetMinutes) * 60_000) / 1000)
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = TimeZone(identifier: "UTC")!
        let parts = calendar.dateComponents([.weekday, .hour, .minute], from: local)
        let day = weekdays[(parts.weekday ?? 1) - 1]
        let time = String(format: "%02d:%02d", parts.hour ?? 0, parts.minute ?? 0)
        return Copy.resets.replacingOccurrences(of: "{day}", with: day).replacingOccurrences(of: "{time}", with: time)
    }

    public static func severity(_ percent: Int) -> String {
        if percent >= dangerAt { return "danger" }
        if percent >= warningAt { return "warning" }
        return "normal"
    }

    /// THE view: nil = nothing to draw (no feed, no figures, no limit).
    public static func view(feed: WeeklyUsageFeed?, now: Date, utcOffsetMinutes: Int) -> WeeklyUsageView? {
        guard let feed, let usage = feed.usage, usage.limit.isFinite, usage.limit > 0,
              let anchor = parseMs(feed.periodStart)
        else { return nil }
        let limit = usage.limit
        let window = window(periodStart: anchor, now: now.timeIntervalSince1970 * 1000)
        // Figures counted in an older window belong to a week that is over.
        let current = (parseMs(usage.windowStart) ?? -.infinity) >= window.start
        let models = (current ? usage.models : [])
            .filter { $0.used.isFinite && $0.used > 0 }
            .sorted { $0.used != $1.used ? $0.used > $1.used : $0.id < $1.id }
        let used = models.reduce(0) { $0 + $1.used }
        let blocked = used >= limit
        let percent: Int = if blocked {
            100
        } else if used <= 0 {
            0
        } else {
            min(99, max(1, Int((used * 100 / limit).rounded(.down))))
        }
        func tone(_ index: Int) -> String { index < tones.count ? tones[index] : "neutral" }
        var room: Double = 100
        let bar = models.enumerated().map { index, model in
            let width = min(room, round2(model.used * 100 / limit))
            room = round2(room - width)
            return WeeklyBarSlice(key: model.id, tone: tone(index), percent: width)
        }
        let shares = largestRemainder(models.map(\.used))
        let rows = models.enumerated().map { index, model in
            WeeklyModelRow(key: model.id, label: model.label, tone: tone(index), share: "\(shares[index])%")
        }
        let resets = resetsLine(window.end, utcOffsetMinutes: utcOffsetMinutes)
        let walled = blocked && feed.gateway
        let small = feed.tier == "s"
        let alert: WeeklyAlert? = walled
            ? WeeklyAlert(
                title: Copy.alertTitle,
                detail: small ? nil : resets,
                actions: (small ? [WeeklyAlertAction(id: .upgrade, label: Copy.upgrade)] : [])
                    + [WeeklyAlertAction(id: .ownAccount, label: Copy.ownAccount)]
            )
            : nil
        return WeeklyUsageView(
            title: Copy.title,
            percent: percent,
            headline: "\(percent)%",
            severity: severity(percent),
            bar: bar,
            rows: rows,
            resetsAt: isoMs(window.end),
            resets: resets,
            blocked: blocked,
            alert: alert,
            sendDisabled: walled
        )
    }

    /// Largest remainder: integer shares summing to exactly 100 (ties to
    /// the earlier entry).
    static func largestRemainder(_ values: [Double]) -> [Int] {
        let total = values.reduce(0, +)
        guard total > 0 else { return values.map { _ in 0 } }
        let raw = values.map { $0 * 100 / total }
        var floors = raw.map { Int($0.rounded(.down)) }
        var left = 100 - floors.reduce(0, +)
        let order = raw.enumerated()
            .map { (index: $0.offset, rest: $0.element - $0.element.rounded(.down)) }
            .sorted { $0.rest != $1.rest ? $0.rest > $1.rest : $0.index < $1.index }
        for entry in order where left > 0 {
            floors[entry.index] += 1
            left -= 1
        }
        return floors
    }

    /// JS `Math.round(v * 100) / 100` (half up).
    static func round2(_ value: Double) -> Double {
        (value * 100 + 0.5).rounded(.down) / 100
    }

    static func parseMs(_ iso: String) -> Double? {
        let plain = ISO8601DateFormatter()
        let fractional = ISO8601DateFormatter()
        fractional.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        guard let date = plain.date(from: iso) ?? fractional.date(from: iso) else { return nil }
        return (date.timeIntervalSince1970 * 1000).rounded()
    }

    static func isoMs(_ ms: Double) -> String {
        let formatter = ISO8601DateFormatter()
        formatter.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        formatter.timeZone = TimeZone(identifier: "UTC")
        return formatter.string(from: Date(timeIntervalSince1970: ms / 1000))
    }

    // MARK: - The Alert (a genUI tree)

    /// The press every Alert button fires; context `{id}` = the action id.
    public static let alertEvent = "weekly-limit-action"

    /// THE inline Alert over the composer as a genUI tree the core catalog
    /// paints ×4: the `Alert` macro's own anatomy and the theme's `warning`
    /// look (a `card` box, the hairline in `warning`, the `ui-warning` glyph,
    /// the title, the muted detail), with the actions in a row under the
    /// text: the first the filled `default`, the rest `outline`, all `sm`.
    public static func alertTree(_ alert: WeeklyAlert) -> CardJSON {
        func node(_ id: String, _ component: String, props: [String: CardJSON] = [:],
                  style: [String: CardJSON]? = nil, children: [CardJSON]? = nil) -> CardJSON {
            var out: [String: CardJSON] = ["id": .string(id), "component": .string(component), "props": .object(props)]
            if let style { out["style"] = .object(style) }
            if let children { out["children"] = .array(children) }
            return .object(out)
        }
        var body: [CardJSON] = [
            node("\(TestIds.alert)-title", "Text", props: ["text": .string(alert.title), "variant": .string("label")]),
        ]
        if let detail = alert.detail {
            body.append(node("\(TestIds.alert)-detail", "Text", props: ["text": .string(detail), "variant": .string("muted")]))
        }
        let buttons: [CardJSON] = alert.actions.enumerated().map { index, action in
            var button = node("\(TestIds.alert)-\(action.id.rawValue)", "Button", props: [
                "label": .string(action.label),
                "variant": .string(index == 0 ? "default" : "outline"),
                "size": .string("sm"),
            ])
            if case var .object(fields) = button {
                fields["on"] = .object(["press": .object(["event": .object([
                    "name": .string(alertEvent), "context": .object(["id": .string(action.id.rawValue)]),
                ])])])
                button = .object(fields)
            }
            return button
        }
        body.append(node("\(TestIds.alert)-actions", "Stack", props: [
            "direction": .string("horizontal"), "gap": .string("sm"), "align": .string("center"),
        ], style: ["marginTop": .string("$spacing.xs")], children: buttons))
        return node(TestIds.alert, "Box", style: [
            "display": .string("flex"),
            "flexDirection": .string("row"),
            "alignItems": .string("flex-start"),
            "gap": .string("$spacing.sm"),
            "padding": .string("$spacing.md"),
            "borderRadius": .string("$radius.lg"),
            "backgroundColor": .string("$color.card"),
            "borderWidth": .string("$border.hairline"),
            "borderColor": .string("$color.warning"),
        ], children: [
            node("\(TestIds.alert)-icon", "Icon", props: [
                "name": .string("ui-warning"), "size": .string("sm"), "tone": .string("warning"),
            ]),
            node("\(TestIds.alert)-body", "Box", style: [
                "display": .string("flex"),
                "flexDirection": .string("column"),
                "gap": .string("$spacing.xxs"),
                "flexGrow": .number(1),
                "minWidth": .number(0),
            ], children: body),
        ])
    }

    // MARK: - The stub (capture + DEBUG only)

    /// The fixture's `stubs`, verbatim (`WeeklyUsageTests` locks them): the
    /// DEBUG `-weeklyUsageStub <name>` launch argument and the capture
    /// specimens feed one of these, as the server's `USAGE_WEEKLY_STUB` does.
    static let stubsJSON = #"{"s-blocked":{"tier":"s","gateway":true,"periodStart":"2026-11-30T08:00:00Z","usage":{"windowStart":"2026-11-30T08:00:00Z","limit":1000,"models":[{"id":"glm-5.3-flash","label":"GLM-5.3-Flash","used":720},{"id":"deepseek-v4.1-flash","label":"DeepSeek V4.1 Flash","used":280}]}},"m-blocked":{"tier":"m","gateway":true,"periodStart":"2026-11-30T08:00:00Z","usage":{"windowStart":"2026-11-30T08:00:00Z","limit":1000,"models":[{"id":"glm-5.3-flash","label":"GLM-5.3-Flash","used":720},{"id":"deepseek-v4.1-flash","label":"DeepSeek V4.1 Flash","used":280}]}},"s-partial":{"tier":"s","gateway":true,"periodStart":"2026-11-30T08:00:00Z","usage":{"windowStart":"2026-11-30T08:00:00Z","limit":1000,"models":[{"id":"glm-5.3-flash","label":"GLM-5.3-Flash","used":410},{"id":"deepseek-v4.1-flash","label":"DeepSeek V4.1 Flash","used":150}]}}}"#

    public static let stubs: [String: WeeklyUsageFeed] = {
        (try? JSONDecoder().decode([String: WeeklyUsageFeed].self, from: Data(stubsJSON.utf8))) ?? [:]
    }()

    /// web `weeklyUsageStub`: the preset's feed with its figures stamped as
    /// counted in the CURRENT window; unknown = nil.
    public static func stub(_ preset: String?, now: Date) -> WeeklyUsageFeed? {
        guard let preset, var feed = stubs[preset], feed.usage != nil, let anchor = parseMs(feed.periodStart)
        else { return nil }
        let window = window(periodStart: anchor, now: now.timeIntervalSince1970 * 1000)
        feed.usage?.windowStart = isoMs(window.start)
        return feed
    }
}

import Foundation

/// #EDE-358 (packages/exponential-ui/docs/diff-graph-contract.md §2): the
/// Graph layout, the SDK's src/graph.ts (eui-core `graph.rs`, Kotlin
/// `GraphLayout.kt`); `DiffGraphTests` replays fixtures/graph.json through
/// it. The app's wave graph: every node arrives with its `wave` and `lane`,
/// so nothing here decides an order.
public enum GraphLayout {
    /// style.json `graph` (px).
    public struct Geometry: Equatable {
        public var nodeWidth: Double = 176
        public var compactNodeWidth: Double = 112
        public var nodeHeight: Double = 28
        public var waveGap: Double = 24
        public var laneGap: Double = 12
        public var inset: Double = 4
        public var edgeWidth: Double = 1.25
        public var ringWidth: Double = 1
        public init() {}
    }

    public static let geometry = Geometry()

    public static let tones = ["neutral", "primary", "success", "warning", "danger", "info"]

    public struct Node: Equatable {
        public let id: String
        public let title: String
        public let identifier: String?
        public let icon: String?
        public let iconColor: String?
        /// `primary` | `destructive` | nil.
        public let ring: String?
        public let wave: Int
        public let lane: Int
        public let x: Double
        public let y: Double
        public let width: Double
        public let height: Double
    }

    public struct Edge: Equatable {
        public let from: String
        public let to: String
        public let tone: String
        public let dashed: Bool
        public let start: CGPoint
        public let c1: CGPoint
        public let c2: CGPoint
        public let end: CGPoint
    }

    public struct Layout: Equatable {
        /// `vertical` | `horizontal`.
        public let orientation: String
        public let width: Double
        public let height: Double
        public let nodes: [Node]
        public let edges: [Edge]
    }

    public static func orientation(_ value: Any?) -> String {
        value as? String == "horizontal" ? "horizontal" : "vertical"
    }

    private static func isBool(_ v: Any?) -> Bool {
        if let n = v as? NSNumber { return CFGetTypeID(n) == CFBooleanGetTypeID() }
        return v is Bool
    }

    private static func str(_ v: Any?) -> String? {
        guard let s = v as? String, !s.isEmpty else { return nil }
        return s
    }

    /// A wave or lane: a finite number floored, below 0 = 0; anything else = 0.
    private static func slot(_ v: Any?) -> Int {
        guard !isBool(v), let n = v as? NSNumber else { return 0 }
        let d = n.doubleValue
        guard d.isFinite else { return 0 }
        return Int(min(max(0, d.rounded(.down)), Double(Int32.max)))
    }

    /// Exactly `true` (not a number, not a string).
    private static func isTrue(_ v: Any?) -> Bool { isBool(v) && (v as? Bool) == true }

    private struct Pair: Hashable {
        let from: String
        let to: String
    }

    /// Nodes and edges → boxes and cubics (contract §2: drops, defaults, the
    /// grid, the bends).
    public static func layout(_ nodes: Any?, _ edges: Any?, orientation value: Any? = nil, compact: Bool = false, geometry g: Geometry = geometry) -> Layout {
        let orientation = Self.orientation(value)
        let vertical = orientation == "vertical"
        let w = compact ? g.compactNodeWidth : g.nodeWidth
        let h = g.nodeHeight
        var out: [Node] = []
        var seen = Set<String>()
        for raw in nodes as? [Any] ?? [] {
            guard let n = raw as? [String: Any], let id = str(n["id"]), !seen.contains(id) else { continue }
            seen.insert(id)
            let wave = slot(n["wave"])
            let lane = slot(n["lane"])
            let col = Double(vertical ? lane : wave)
            let row = Double(vertical ? wave : lane)
            let colGap = vertical ? g.laneGap : g.waveGap
            let rowGap = vertical ? g.waveGap : g.laneGap
            let ring = n["ring"] as? String
            out.append(Node(
                id: id, title: str(n["title"]) ?? id, identifier: str(n["identifier"]), icon: str(n["icon"]), iconColor: str(n["iconColor"]),
                ring: ring == "primary" || ring == "destructive" ? ring : nil, wave: wave, lane: lane,
                x: g.inset + col * (w + colGap), y: g.inset + row * (h + rowGap), width: w, height: h
            ))
        }
        var width = 0.0
        var height = 0.0
        for n in out {
            width = max(width, n.x + n.width + g.inset)
            height = max(height, n.y + n.height + g.inset)
        }
        var byId: [String: Node] = [:]
        for n in out { byId[n.id] = n }
        var pairs = Set<Pair>()
        var outEdges: [Edge] = []
        for raw in edges as? [Any] ?? [] {
            guard let e = raw as? [String: Any], let from = str(e["from"]), let to = str(e["to"]), from != to, let a = byId[from], let b = byId[to] else { continue }
            guard pairs.insert(Pair(from: from, to: to)).inserted else { continue }
            let tone = (e["tone"] as? String).flatMap { tones.contains($0) ? $0 : nil } ?? "neutral"
            let start: CGPoint, end: CGPoint, c1: CGPoint, c2: CGPoint
            if vertical {
                start = CGPoint(x: a.x + a.width / 2, y: a.y + a.height)
                end = CGPoint(x: b.x + b.width / 2, y: b.y)
                let dy = Double(end.y - start.y)
                let bend = dy > 0 ? dy / 2 : max(g.waveGap / 2, abs(dy) / 2)
                c1 = CGPoint(x: start.x, y: start.y + bend)
                c2 = CGPoint(x: end.x, y: end.y - bend)
            } else {
                start = CGPoint(x: a.x + a.width, y: a.y + a.height / 2)
                end = CGPoint(x: b.x, y: b.y + b.height / 2)
                let dx = Double(end.x - start.x)
                let bend = dx > 0 ? dx / 2 : max(g.waveGap / 2, abs(dx) / 2)
                c1 = CGPoint(x: start.x + bend, y: start.y)
                c2 = CGPoint(x: end.x - bend, y: end.y)
            }
            outEdges.append(Edge(from: from, to: to, tone: tone, dashed: isTrue(e["dashed"]), start: start, c1: c1, c2: c2, end: end))
        }
        return Layout(orientation: orientation, width: width, height: height, nodes: out, edges: outEdges)
    }
}

import Foundation

/// #EXP-2772 (design-systems.json `composerPick`, TS `composerPick` in
/// packages/domain-contract/src/design-systems.ts): the New composer's Design
/// pick of a NEW session, locked by `DesignSystemPickTests` against every
/// `pickCases` entry. Phones show it as the "+" row `Design` · the label ›
/// that opens THE Select sheet titled `Copy.title`.
public enum DesignSystemPick {
    public static let noneValue = "none"

    public enum Copy {
        public static let title = "Design system"
        public static let none = "None"
    }

    /// A repository's `design_system_defaults` row (TS `RepositoryOverride`).
    public enum RepositoryOverride: Equatable, Sendable {
        case inherit
        /// `state: none`: the repository uses no design system.
        case noSystem
        case pinned(designSystemId: String, version: Int)
    }

    public struct System: Equatable, Sendable {
        public let id: String
        public let name: String
        public let publishedVersion: Int

        public init(id: String, name: String, publishedVersion: Int) {
            self.id = id
            self.name = name
            self.publishedVersion = publishedVersion
        }
    }

    public struct Option: Equatable, Sendable, Identifiable {
        public let value: String
        public let label: String
        public var id: String { value }

        public init(value: String, label: String) {
            self.value = value
            self.label = label
        }
    }

    public struct Pick: Equatable, Sendable {
        /// At least one published system (else no row).
        public let visible: Bool
        public let options: [Option]
        public let defaultValue: String
        public let value: String
        public let label: String
        /// The start's `designSystemPick`; nil = left out.
        public let send: String?
    }

    /// A team's pick inputs off the store (`DesignSystemQueries.pickInputs`).
    public struct Inputs: Equatable, Sendable {
        public var systems: [System]
        public var teamDefault: String?
        /// Repository id → its override (absent = none set).
        public var repositories: [String: RepositoryOverride]

        public init(systems: [System] = [], teamDefault: String? = nil, repositories: [String: RepositoryOverride] = [:]) {
            self.systems = systems
            self.teamDefault = teamDefault
            self.repositories = repositories
        }

        /// The pick for a start on `repositoryId` (nil = none).
        public func pick(repositoryId: String?, picked: String?) -> Pick {
            composerPick(
                systems: systems, teamDefault: teamDefault,
                repository: repositoryId.flatMap { repositories[$0] }, picked: picked
            )
        }
    }

    /// TS `resolveDesignSystem` (`pickup`): the repository's override → the
    /// team default → none; nil = none. `systems` = id → published version.
    public static func resolve(
        repository: RepositoryOverride?, teamDefault: String?, systems: [String: Int]
    ) -> String? {
        switch repository {
        case .noSystem?: return nil
        case let .pinned(id, version)?:
            guard let published = systems[id], version >= 1, version <= published else { return nil }
            return id
        case .inherit?, nil:
            guard let teamDefault, let published = systems[teamDefault], published >= 1 else { return nil }
            return teamDefault
        }
    }

    /// `pickCases`: the + menu's Design row (options, value, what a start
    /// sends). `picked` = the person's pick (a system id or `none`), nil =
    /// untouched.
    public static func composerPick(
        systems: [System], teamDefault: String?, repository: RepositoryOverride?, picked: String?
    ) -> Pick {
        let published = systems.filter { $0.publishedVersion >= 1 }.sorted { a, b in
            let (x, y) = (a.name.lowercased(), b.name.lowercased())
            return x != y ? x < y : a.id < b.id
        }
        let options = published.map { Option(value: $0.id, label: $0.name) } + [Option(value: noneValue, label: Copy.none)]
        let fallback = resolve(
            repository: repository, teamDefault: teamDefault,
            systems: Dictionary(systems.map { ($0.id, $0.publishedVersion) }, uniquingKeysWith: { a, _ in a })
        ) ?? noneValue
        let isOption = { (value: String) in options.contains { $0.value == value } }
        let defaultValue = isOption(fallback) ? fallback : noneValue
        let value = picked.flatMap { isOption($0) ? $0 : nil } ?? defaultValue
        return Pick(
            visible: !published.isEmpty,
            options: options,
            defaultValue: defaultValue,
            value: value,
            label: options.first { $0.value == value }?.label ?? Copy.none,
            send: value == defaultValue ? nil : value
        )
    }
}

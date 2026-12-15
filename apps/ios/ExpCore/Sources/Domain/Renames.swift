import Foundation

/// #EXP-2767 + FEED-390 (fixtures/renames.json): renaming a team's slug and a
/// board's slug and prefix; the old ones stay aliases. The pure rules ×4
/// (TS reference packages/domain-contract/src/renames.ts).
public enum Renames {
    /// The fixture's `copy`.
    public enum Copy {
        public static let slugLabel = "URL"
        public static let prefixLabel = "Prefix"
        public static let slugInvalid = "Use lowercase letters, digits and single dashes"
        public static let slugTaken = "This URL is taken"
        public static let prefixInvalid = "1–4 letters or digits, starting with a letter"
        public static let prefixTaken = "This prefix is taken"
    }

    public static let slugMax = 48
    public static let reservedSlugs: Set<String> = ["default"]

    private static func isSlugUnit(_ c: Unicode.Scalar) -> Bool {
        ("a"..."z").contains(c) || ("0"..."9").contains(c)
    }

    private static func trimDashes(_ s: Substring) -> Substring {
        var s = s
        while s.hasPrefix("-") { s = s.dropFirst() }
        while s.hasSuffix("-") { s = s.dropLast() }
        return s
    }

    /// The slug a name suggests (`suggestCases`); "" when it has none.
    public static func slugSuggestion(_ name: String) -> String {
        let decomposed = name.lowercased().decomposedStringWithCompatibilityMapping
        var out = ""
        var dash = false
        for c in decomposed.unicodeScalars where !(0x300...0x36F).contains(c.value) {
            if isSlugUnit(c) {
                out.unicodeScalars.append(c)
                dash = false
            } else if !dash {
                out.append("-")
                dash = true
            }
        }
        let trimmed = trimDashes(Substring(out))
        return String(trimDashes(trimmed.prefix(slugMax)))
    }

    /// The URL row's draft (`draftCases`).
    public static func slugDraft(savedName: String, savedSlug: String, name: String, slug: String, edited: Bool) -> String {
        if edited { return slug }
        let ws = CharacterSet.whitespacesAndNewlines
        if name.trimmingCharacters(in: ws) == savedName.trimmingCharacters(in: ws) { return savedSlug }
        let suggested = slugSuggestion(name)
        return suggested.isEmpty ? savedSlug : suggested
    }

    /// A slug teams and boards may take (`slugCases`).
    public static func validSlug(_ slug: String) -> Bool {
        guard !slug.isEmpty, slug.unicodeScalars.count <= slugMax, !reservedSlugs.contains(slug) else { return false }
        return slug.split(separator: "-", omittingEmptySubsequences: false).allSatisfy { run in
            !run.isEmpty && run.unicodeScalars.allSatisfy(isSlugUnit)
        }
    }

    private static func isUpperLetter(_ c: Unicode.Scalar) -> Bool { ("A"..."Z").contains(c) }
    private static func isDigit(_ c: Unicode.Scalar) -> Bool { ("0"..."9").contains(c) }

    /// The stored form of a typed prefix, nil = invalid (`prefixCases`).
    public static func normalizePrefix(_ input: String) -> String? {
        let prefix = input.trimmingCharacters(in: .whitespacesAndNewlines).uppercased()
        let scalars = Array(prefix.unicodeScalars)
        guard let first = scalars.first, isUpperLetter(first), scalars.count <= 4,
              scalars.dropFirst().allSatisfy({ isUpperLetter($0) || isDigit($0) }) else { return nil }
        return prefix
    }

    /// One board as `boardForSlug` reads it.
    public struct SlugHolder: Equatable, Sendable {
        public let id: String
        public let slug: String
        public let previousSlugs: [String]

        public init(id: String, slug: String, previousSlugs: [String] = []) {
            self.id = id
            self.slug = slug
            self.previousSlugs = previousSlugs
        }
    }

    /// The board a link's slug names: the one holding it now, else the one
    /// that held it before (`boardSlugCases`); exact match. Nil = none.
    public static func boardForSlug(_ slug: String, boards: [SlugHolder]) -> String? {
        if let current = boards.first(where: { $0.slug == slug }) { return current.id }
        return boards.first(where: { $0.previousSlugs.contains(slug) })?.id
    }

    /// One board as `currentIdentifier` reads it.
    public struct PrefixHolder: Equatable, Sendable {
        public let prefix: String
        public let previousPrefixes: [String]

        public init(prefix: String, previousPrefixes: [String] = []) {
            self.prefix = prefix
            self.previousPrefixes = previousPrefixes
        }
    }

    /// An identifier as the boards of ONE team read it today: a previous
    /// prefix becomes the board's current one (`identifierCases`).
    public static func currentIdentifier(_ identifier: String, boards: [PrefixHolder]) -> String {
        let upper = identifier.uppercased()
        guard let dash = upper.firstIndex(of: "-") else { return upper }
        let prefix = String(upper[..<dash])
        let number = upper[upper.index(after: dash)...]
        let ps = Array(prefix.unicodeScalars)
        guard let first = ps.first, isUpperLetter(first),
              ps.dropFirst().allSatisfy({ isUpperLetter($0) || isDigit($0) }),
              !number.isEmpty, number.unicodeScalars.allSatisfy(isDigit) else { return upper }
        if boards.contains(where: { $0.prefix == prefix }) { return upper }
        guard let board = boards.first(where: { $0.previousPrefixes.contains(prefix) }) else { return upper }
        return "\(board.prefix)-\(number)"
    }
}

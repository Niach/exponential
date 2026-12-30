import Foundation

/// #EXP-2329 (phase 2 of #EXP-2323): THE DESIGN SYSTEM SCREENS on a phone, a
/// 1:1 port of `packages/domain-contract/src/design-system-pages.ts`, locked
/// by `DesignSystemPagesTests` against `fixtures/design-system-pages.json`
/// (every `*Cases` list) and the model `fixtures/design-systems.json`.
public enum DesignSystems {
    // MARK: Copy (`copy`)

    public enum Copy {
        public static let title = "Design systems"
        public static let new = "New"
        public static let untitled = "Untitled design system"
        public static let empty = "No design systems yet"
        public static let defaultPill = "Default"
        public static let draft = "Draft"
        static let version = "v{n}"
        static let versionWithDraft = "v{n} · Draft"
        public static let edit = "Edit"
        public static let save = "Save draft"
        public static let savedToast = "Draft saved"
        public static let publish = "Publish"
        static let publishedToast = "Published v{n}"
        static let deleteTitle = "Delete {name}?"
        public static let deleteBody = "Its published versions go too. Sessions that use it continue without a design system."
        public static let deleteConfirm = "Delete"
        public static let reset = "Reset"
        public static let colorInvalid = "Use a hex colour like #ea580c"
        public static let unlink = "Unlink"
        public static let linked = "Linked"
        public static let chatEmpty = "Describe the look you want or attach a screenshot"
        public static let noDevice = "Start a device to chat about this design system"
        public static let importPaste = "Paste it here"
        public static let importName = "Name"
        public static let importApp = "App"
        public static let importSubmit = "Import"
        static let importedToast = "Imported with {n} warnings to review"
        public static let importedToastClean = "Imported"
        static let extensionIncompatible = "Written for catalogue {requires}, this one is {major}"
        static let extensionPlatforms = "Not on {platforms}"
        static let warningsOne = "1 warning"
        static let warningsOther = "{n} warnings"

        public static let newMenu: [String: String] = [
            "new": "New design system",
            "css": "Import CSS variables",
            "tailwind": "Import Tailwind config",
            "app": "Import from an app",
            "package": "Import App Express package",
            "screenshot": "Import a screenshot",
        ]
        public static let menu: [MenuItem: String] = [
            .publish: "Publish draft",
            .setDefault: "Make team default",
            .clearDefault: "Remove as team default",
            .delete: "Delete design system",
        ]
        public static let modes: [Mode: String] = [.light: "Light", .dark: "Dark"]
        public static let sections: [String: String] = [
            "components": "Components",
            "screens": "Screens",
            "sources": "Sources",
            "extensions": "Extensions",
        ]
        public static let tabs: [EditorTab: String] = [
            .chat: "Chat", .preview: "Preview", .tokens: "Tokens", .details: "Details",
        ]
        public static let tokenGroups: [String: String] = [
            "base": "Base",
            "color": "Colour",
            "type": "Type",
            "radius": "Radius",
            "spacing": "Spacing",
            "motion": "Motion",
            "icons": "Icons",
        ]
        public static let details: [String: String] = [
            "name": "Name",
            "description": "Description",
            "guidance": "Guidance",
        ]
        public static let sourceKinds: [String: String] = [
            "manual": "Manual",
            "app": "App",
            "css": "CSS variables",
            "tailwind": "Tailwind config",
            "screenshot": "Screenshot",
            "erechner": "erechner theme",
            "app-express-package": "App Express package",
        ]
        public static let importTitles: [String: String] = [
            "css": "Import CSS variables",
            "tailwind": "Import Tailwind config",
            "app": "Import from an app",
            "package": "Import App Express package",
            "screenshot": "Import a screenshot",
        ]

        public static func publishedToast(_ n: Int) -> String { fill(publishedToast, ["n": "\(n)"]) }
        public static func deleteTitle(_ name: String) -> String { fill(deleteTitle, ["name": name]) }
        /// `copy.importedToast` (`copy.importedToastClean` at 0).
        public static func importedToast(_ warnings: Int) -> String {
            warnings == 0 ? importedToastClean : fill(importedToast, ["n": "\(warnings)"])
        }
    }

    public enum TestIds {
        public static let list = "design-systems-list"
        public static let new = "design-systems-new"
        public static let row = "design-system-row"
        public static let page = "design-system-page"
        public static let edit = "design-system-edit"
        public static let version = "design-system-version"
        public static let mode = "design-system-mode"
        public static let specimen = "design-system-specimen"
        public static let editor = "design-system-editor"
        public static let tabs = "design-system-tabs"
        public static let save = "design-system-save"
        public static let publish = "design-system-publish"
        public static let importSheet = "design-system-import"
    }

    /// THE New menu in order (`newMenu`) and its icons (`newMenuIcons`).
    public static let newMenu = ["new", "separator", "css", "tailwind", "app", "package", "screenshot"]
    public static let newMenuIcons: [String: String] = [
        "new": "ui-add", "css": "ui-file", "tailwind": "ui-file", "app": "nav-apps", "package": "ui-file",
        "screenshot": "ui-photos",
    ]
    public static let menuIcons: [MenuItem: String] = [
        .publish: "ui-submit", .setDefault: "ui-favorite-off", .clearDefault: "ui-favorite-off", .delete: "ui-delete",
    ]

    public static let themeSchema = "https://ui.exponential.at/schemas/theme/v1.json"
    static let editorTitleTemplate = "{name} design system"
    static let briefTemplate = "## Design system editor\nThis chat edits the team design system **{name}** (id {id}); the person sees its live preview beside you. Read it with exponential_design_systems {op: \"get\", id: \"{id}\", version: \"draft\"} (no draft = the newest published) and change its DRAFT with exponential_design_systems_write {op: \"update\", id: \"{id}\", expectedRevision, patch} (a JSON merge patch; a conflict = read again). Keep `theme.extends`, use lowercase #rrggbb colours and eUI colour names, and record where values came from in `sources` (a guessed value = a warning on its source). Never publish or change a default unless the person asks."
    public static let fontFamilies = ["Geist", "Inter", "ui-sans-serif", "ui-serif"]
    public static let monoFamilies = ["Geist Mono", "JetBrains Mono", "ui-monospace"]

    // The model (design-systems.json).
    public static let catalogMajor = 1
    public static let builtinThemes = ["neutral", "exponential", "playful", "orange"]
    public static let defaultTheme = "exponential"
    public static let densities = ["compact", "default", "comfortable"]
    public static let iconStyles = ["outline", "filled"]
    public static let platforms = ["web", "desktop", "ios", "android"]
    public static let revisionConflict = "Someone else changed this design system; reload and try again"

    /// IMPORTS (`imports`).
    public enum Imports {
        public static let kinds = ["css", "tailwind", "app", "package", "screenshot"]
        public static let screenshotPrompt = "Extract the design tokens of the attached screenshot into this design system's draft: colours (light and, if visible, dark), type, radius, spacing and density. Every value is a guess: add a warning for each on the screenshot source."
    }

    static func fill(_ template: String, _ values: [String: String]) -> String {
        var out = template
        for (key, value) in values { out = out.replacingOccurrences(of: "{\(key)}", with: value) }
        return out
    }

    // MARK: The list

    public struct ListInput: Equatable, Sendable {
        public let id: String
        public let name: String
        public let description: String
        public let publishedVersion: Int
        public let hasDraft: Bool

        public init(id: String, name: String, description: String, publishedVersion: Int, hasDraft: Bool) {
            self.id = id
            self.name = name
            self.description = description
            self.publishedVersion = publishedVersion
            self.hasDraft = hasDraft
        }
    }

    public struct ListRow: Equatable, Sendable, Identifiable {
        public let id: String
        public let title: String
        public let caption: String?
        public let pill: String?
        public let meta: String
    }

    /// The meta label: `Draft` (never published), `v{n}`, `v{n} · Draft`.
    public static func versionLabel(publishedVersion: Int, hasDraft: Bool) -> String {
        if publishedVersion <= 0 { return Copy.draft }
        return fill(hasDraft ? Copy.versionWithDraft : Copy.version, ["n": "\(publishedVersion)"])
    }

    /// THE LIST's rows (`listCases`): by name case-insensitively, then id.
    public static func listRows(_ systems: [ListInput], teamDefaultId: String?) -> [ListRow] {
        systems.sorted { a, b in
            let x = a.name.lowercased()
            let y = b.name.lowercased()
            if x != y { return x.unicodeScalars.lexicographicallyPrecedes(y.unicodeScalars) }
            return a.id.unicodeScalars.lexicographicallyPrecedes(b.id.unicodeScalars)
        }.map { system in
            ListRow(
                id: system.id,
                title: system.name,
                caption: system.description.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? nil : system.description,
                pill: system.id == teamDefaultId ? Copy.defaultPill : nil,
                meta: versionLabel(publishedVersion: system.publishedVersion, hasDraft: system.hasDraft)
            )
        }
    }

    // MARK: The specimen page

    /// A version pick: the draft or a published number.
    public enum VersionPick: Hashable, Sendable {
        case draft
        case number(Int)

        /// The stamped theme id's suffix and a Select value.
        public var key: String {
            switch self {
            case .draft: "draft"
            case let .number(n): "v\(n)"
            }
        }
    }

    public struct VersionOption: Equatable, Sendable {
        public let value: VersionPick
        public let label: String
    }

    /// The version Select (`versionCases`): Draft first, then newest first.
    public static func versionOptions(publishedVersion: Int, hasDraft: Bool) -> [VersionOption] {
        var out: [VersionOption] = []
        if hasDraft { out.append(VersionOption(value: .draft, label: Copy.draft)) }
        var n = publishedVersion
        while n >= 1 {
            out.append(VersionOption(value: .number(n), label: fill(Copy.version, ["n": "\(n)"])))
            n -= 1
        }
        return out
    }

    public enum MenuItem: String, Sendable, CaseIterable {
        case publish, setDefault, clearDefault, separator, delete
    }

    /// The `…` menu (`menuCases`); the editor's has no publish (its header has).
    public static func detailMenu(hasDraft: Bool, isDefault: Bool, editor: Bool) -> [MenuItem] {
        var out: [MenuItem] = []
        if hasDraft, !editor { out.append(.publish) }
        out.append(isDefault ? .clearDefault : .setDefault)
        out.append(contentsOf: [.separator, .delete])
        return out
    }

    /// A source's warning count (`warningCountCases`); none at 0.
    public static func warningCount(_ n: Int) -> String? {
        if n <= 0 { return nil }
        return n == 1 ? Copy.warningsOne : fill(Copy.warningsOther, ["n": "\(n)"])
    }

    /// An extension's one warning line (`extensionCases`), or nil.
    public static func extensionWarning(requires: String, platforms: [String]?) -> String? {
        let major: Int? = {
            guard requires.hasPrefix("^") else { return nil }
            let digits = requires.dropFirst().prefix { $0.isASCII && $0.isNumber }
            return digits.isEmpty ? nil : Int(digits)
        }()
        if major != catalogMajor {
            return fill(Copy.extensionIncompatible, ["requires": requires, "major": "\(catalogMajor)"])
        }
        if let platforms {
            let missing = self.platforms.filter { !platforms.contains($0) }
            if !missing.isEmpty { return fill(Copy.extensionPlatforms, ["platforms": missing.joined(separator: ", ")]) }
        }
        return nil
    }

    // MARK: The editor

    public enum EditorTab: String, Sendable, CaseIterable, Hashable {
        case chat, preview, tokens, details
    }

    public static let wideTabs: [EditorTab] = [.preview, .tokens, .details]
    public static let phoneTabs: [EditorTab] = [.chat, .preview, .tokens, .details]

    /// The tab an editor opens (`tabCases`): a requested tab of this width, else the default.
    public static func editorTab(phone: Bool, requested: String?) -> EditorTab {
        let tabs = phone ? phoneTabs : wideTabs
        if let requested, let tab = EditorTab(rawValue: requested), tabs.contains(tab) { return tab }
        return phone ? .chat : .preview
    }

    /// The editor chat's title.
    public static func editorTitle(_ name: String) -> String {
        fill(editorTitleTemplate, ["name": name.isEmpty ? Copy.untitled : name])
    }

    public static func editorBrief(id: String, name: String) -> String {
        fill(briefTemplate, ["id": id, "name": name.isEmpty ? Copy.untitled : name])
    }

    // MARK: The themed render

    public enum Mode: String, Sendable, CaseIterable, Hashable {
        case light, dark
    }

    public static let modes: [Mode] = [.light, .dark]
    public static let defaultMode: Mode = .dark

    /// The eUI theme file a renderer paints a version with (`stampCases`).
    public static func stampTheme(document: CardJSON, systemId: String, name: String, version: VersionPick) -> CardJSON {
        var out: [String: CardJSON] = document.objectValue?["theme"]?.objectValue ?? [:]
        out["$schema"] = .string(themeSchema)
        out["id"] = .string("ds-\(String(systemId.prefix(8)).lowercased())-\(version.key)")
        out["name"] = .string(name.isEmpty ? Copy.untitled : name)
        // FONTS: every named family gets an entry (eUI refuses one without):
        // the declared one, else `fontSpecs`, else a system font by slot.
        var fonts = out["fonts"]?.objectValue ?? [:]
        let families = out["tokens"]?.objectValue?["type"]?.objectValue?["family"]?.objectValue ?? [:]
        for (slot, family) in families {
            guard case let .string(name) = family, fonts[name] == nil else { continue }
            fonts[name] = fontSpecs[name] ?? .object([
                "fallback": .string(fontFallbacks[slot == "mono" ? "mono" : "sans"] ?? ""),
                "source": .string("system"),
            ])
        }
        if !fonts.isEmpty { out["fonts"] = .object(fonts) }
        return .object(out)
    }

    /// The document's density (`default` when unset or unknown).
    public static func density(_ document: CardJSON?) -> String {
        guard case let .string(value)? = document?.objectValue?["density"], densities.contains(value) else {
            return "default"
        }
        return value
    }

    // MARK: The token editor

    public struct TokenField: Equatable, Sendable {
        public enum Kind: String, Sendable { case select, color, number }

        public let path: String
        public let label: String
        public let kind: Kind
        public let options: String?
        public let min: Double?
        public let max: Double?
        public let step: Double?
        public let unit: String?
        public let resettable: Bool

        public init(
            path: String, label: String, kind: Kind, options: String? = nil, min: Double? = nil,
            max: Double? = nil, step: Double? = nil, unit: String? = nil, resettable: Bool = true
        ) {
            self.path = path
            self.label = label
            self.kind = kind
            self.options = options
            self.min = min
            self.max = max
            self.step = step
            self.unit = unit
            self.resettable = resettable
        }
    }

    public struct TokenGroup: Equatable, Sendable, Identifiable {
        public let id: String
        public let modeSwitch: Bool
        public let fields: [TokenField]
    }

    /// A field's options (`$builtinThemes`, … → the fixture list).
    public static func fieldOptions(_ field: TokenField) -> [String] {
        switch field.options {
        case "$builtinThemes": builtinThemes
        case "$densities": densities
        case "$iconStyles": iconStyles
        case "$fontFamilies": fontFamilies
        case "$monoFamilies": monoFamilies
        default: []
        }
    }

    /// A typed colour (`hexCases`): `#rgb` / `#rrggbb`, any case, trimmed →
    /// lowercase `#rrggbb`; anything else → nil (not applied).
    public static func normalizeHex(_ input: String) -> String? {
        let trimmed = input.trimmingCharacters(in: .whitespacesAndNewlines)
        guard trimmed.hasPrefix("#") else { return nil }
        let hex = trimmed.dropFirst().lowercased()
        guard hex.count == 3 || hex.count == 6, hex.allSatisfy({ $0.isHexDigit && $0.isASCII }) else { return nil }
        return "#" + (hex.count == 3 ? hex.map { "\($0)\($0)" }.joined() : hex)
    }

    static func segments(_ path: String, _ mode: Mode) -> [String] {
        path.replacingOccurrences(of: "{mode}", with: mode.rawValue).split(separator: ".", omittingEmptySubsequences: false).map(String.init)
    }

    /// The document's value at a field path (`{mode}` substituted), or nil.
    public static func fieldValue(_ document: CardJSON, path: String, mode: Mode) -> CardJSON? {
        var at: CardJSON = document
        for key in segments(path, mode) {
            guard let object = at.objectValue, let next = object[key] else { return nil }
            at = next
        }
        return at == .null ? nil : at
    }

    /// The token field of a path (for its clamp), if any.
    public static func tokenField(_ path: String) -> TokenField? {
        for group in tokenGroups {
            if let hit = group.fields.first(where: { $0.path == path }) { return hit }
        }
        return nil
    }

    /// An edit (`fieldCases`): a copy with the value set (numbers clamped to
    /// the field), or deleted when nil, pruning the objects left empty.
    public static func setField(_ document: CardJSON, path: String, mode: Mode, value: CardJSON?) -> CardJSON {
        var next = value == .null ? nil : value
        if case let .number(number)? = next, let field = tokenField(path) {
            var clamped = number
            if let min = field.min { clamped = Swift.max(min, clamped) }
            if let max = field.max { clamped = Swift.min(max, clamped) }
            next = .number(clamped)
        }
        let keys = segments(path, mode)
        func walk(_ object: [String: CardJSON], _ i: Int) -> [String: CardJSON] {
            var object = object
            let key = keys[i]
            if i == keys.count - 1 {
                if let next { object[key] = next } else { object.removeValue(forKey: key) }
                return object
            }
            var child: [String: CardJSON]
            if let existing = object[key]?.objectValue {
                child = existing
            } else {
                if next == nil { return object }
                child = [:]
            }
            child = walk(child, i + 1)
            if child.isEmpty { object.removeValue(forKey: key) } else { object[key] = .object(child) }
            return object
        }
        return .object(walk(document.objectValue ?? [:], 0))
    }

    // MARK: The document's parts (the specimen page's Sources / Extensions)

    public struct SourceWarning: Equatable, Sendable {
        public let path: String
        public let message: String
    }

    public struct Source: Equatable, Sendable {
        public let kind: String
        public let ref: String
        public let linked: Bool
        public let warnings: [SourceWarning]
    }

    public struct Extension: Equatable, Sendable {
        public let name: String
        public let version: String
        public let requires: String
        public let platforms: [String]?
        public let components: [String]
    }

    public static func sources(_ document: CardJSON?) -> [Source] {
        guard case let .array(items)? = document?.objectValue?["sources"] else { return [] }
        return items.compactMap { item in
            guard let o = item.objectValue else { return nil }
            let warnings: [SourceWarning] = {
                guard case let .array(list)? = o["warnings"] else { return [] }
                return list.compactMap { w in
                    guard let wo = w.objectValue else { return nil }
                    return SourceWarning(path: wo["path"]?.stringValue ?? "", message: wo["message"]?.stringValue ?? "")
                }
            }()
            return Source(
                kind: o["kind"]?.stringValue ?? "",
                ref: o["ref"]?.stringValue ?? "",
                linked: o["linked"] == .bool(true),
                warnings: warnings
            )
        }
    }

    public static func extensions(_ document: CardJSON?) -> [Extension] {
        guard case let .array(items)? = document?.objectValue?["extensions"] else { return [] }
        return items.compactMap { item in
            guard let o = item.objectValue else { return nil }
            let strings: (String) -> [String]? = { key in
                guard case let .array(list)? = o[key] else { return nil }
                return list.compactMap(\.stringValue)
            }
            return Extension(
                name: o["name"]?.stringValue ?? "",
                version: o["version"]?.stringValue ?? "",
                requires: o["requires"]?.stringValue ?? "",
                platforms: strings("platforms"),
                components: strings("components") ?? []
            )
        }
    }

    /// The document's guidance (markdown).
    public static func guidance(_ document: CardJSON?) -> String {
        document?.objectValue?["guidance"]?.stringValue ?? ""
    }

    /// Details' Unlink: the source with `ref` removed from the document.
    public static func unlinking(_ document: CardJSON, ref: String) -> CardJSON {
        guard var object = document.objectValue, case let .array(items)? = object["sources"] else { return document }
        object["sources"] = .array(items.filter { $0.objectValue?["ref"]?.stringValue != ref })
        return .object(object)
    }

    /// A copy with the guidance set.
    public static func settingGuidance(_ document: CardJSON, _ text: String) -> CardJSON {
        var object = document.objectValue ?? [:]
        object["guidance"] = .string(text)
        return .object(object)
    }

    // MARK: The specimen (`specimen`)

    public struct Screen: Equatable, Sendable {
        public let id: String
        public let title: String
        /// The nested surface ({version, root}).
        public let surface: CardJSON
    }

    public struct Specimen: Equatable, Sendable {
        public let screenHeight: Double
        /// The component surface ({version, root}).
        public let components: CardJSON
        public let screens: [Screen]
    }

    /// `fontSpecs`, parsed.
    public static let fontSpecs: [String: CardJSON] = CardJSON(jsonText: fontSpecsJSON)?.objectValue ?? [:]

    public static let specimen: Specimen = {
        let raw = (try? JSONSerialization.jsonObject(with: Data(specimenJSON.utf8))).flatMap { CardJSON(any: $0) }
        let object = raw?.objectValue ?? [:]
        let screens: [Screen] = {
            guard case let .array(items)? = object["screens"] else { return [] }
            return items.compactMap { item in
                guard let o = item.objectValue, let surface = o["surface"] else { return nil }
                return Screen(id: o["id"]?.stringValue ?? "", title: o["title"]?.stringValue ?? "", surface: surface)
            }
        }()
        let height: Double = if case let .number(n)? = object["screenHeight"] { n } else { 420 }
        return Specimen(screenHeight: height, components: object["components"] ?? .null, screens: screens)
    }()
}

public extension CardJSON {
    var stringValue: String? {
        if case let .string(value) = self { return value }
        return nil
    }

    /// Parse JSON text (nil = not JSON).
    init?(jsonText: String) {
        guard let data = jsonText.data(using: .utf8),
              let object = try? JSONSerialization.jsonObject(with: data, options: [.fragmentsAllowed])
        else { return nil }
        self.init(any: object)
    }
}

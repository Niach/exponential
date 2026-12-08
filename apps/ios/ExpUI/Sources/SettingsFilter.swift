import ExpCore
import SwiftUI

// #EXP-2549 (settings-nav.json `dialog.search`): a settings page rendered in
// FILTER MODE. The search results draw each page's own rows, live controls
// and all; every settings row primitive (`GlassToggleRow`,
// `GlassPickerRowLabel`, a page's `.settingsRow(…)`) shows only when it
// matches: every query word in its label, its description or its page's
// label (`SettingsDialog.rowMatches`). A band (`.settingsBand()`) without a
// shown row hides; page text that is no row (`.settingsChrome()`) hides.
// nil = no search (the page as is). Android `LocalSettingsFilter`, web
// `SettingsFilter`.

public struct SettingsFilter: Equatable, Sendable {
    public let words: [String]
    public let pageLabel: String

    public init(words: [String], pageLabel: String) {
        self.words = words
        self.pageLabel = pageLabel
    }

    public func matches(_ label: String, description: String? = nil) -> Bool {
        SettingsDialog.rowMatches(words, label: label, description: description, pageLabel: pageLabel)
    }
}

extension EnvironmentValues {
    /// The open search's filter (nil = the page as is).
    @Entry public var settingsFilter: SettingsFilter?
}

/// The settings rows a filtered page (or band) still shows.
public struct SettingsRowCountKey: PreferenceKey {
    public static let defaultValue = 0
    public static func reduce(value: inout Int, nextValue: () -> Int) { value += nextValue() }
}

private struct SettingsRowModifier: ViewModifier {
    let label: String
    let description: String?
    @Environment(\.settingsFilter) private var filter

    func body(content: Content) -> some View {
        if let filter {
            if filter.matches(label, description: description) {
                content.preference(key: SettingsRowCountKey.self, value: 1)
            }
        } else {
            content
        }
    }
}

private struct SettingsBandModifier: ViewModifier {
    let spacing: CGFloat
    @Environment(\.settingsFilter) private var filter
    @State private var count = 0

    func body(content: Content) -> some View {
        if filter != nil {
            content
                .onPreferenceChange(SettingsRowCountKey.self) { count = $0 }
                // Collapsed, not removed: the rows keep counting, so data
                // arriving later can bring the band back. The band's own gap
                // rides below it (a filtered page stacks with no spacing).
                .padding(.bottom, count > 0 ? spacing : 0)
                .frame(height: count > 0 ? nil : 0, alignment: .top)
                .clipped()
                .opacity(count > 0 ? 1 : 0)
                .accessibilityHidden(count == 0)
        } else {
            content
        }
    }
}

private struct SettingsChromeModifier: ViewModifier {
    @Environment(\.settingsFilter) private var filter

    func body(content: Content) -> some View {
        if filter == nil { content }
    }
}

extension View {
    /// ONE settings row: in a search it shows only when it matches.
    public func settingsRow(_ label: String, description: String? = nil) -> some View {
        modifier(SettingsRowModifier(label: label, description: description))
    }

    /// A band (its header + its rows): in a search it hides without a shown
    /// row. `spacing` = the page's gap under it while filtered.
    public func settingsBand(spacing: CGFloat = 24) -> some View {
        modifier(SettingsBandModifier(spacing: spacing))
    }

    /// Page content that is no settings row (notes, empty states, skeletons):
    /// gone in a search.
    public func settingsChrome() -> some View {
        modifier(SettingsChromeModifier())
    }
}

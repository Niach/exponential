import AppIntents
import SwiftUI
import WidgetKit

// #VAPP-358 (home-widgets.json APP): the fourth home screen widget, one of
// the widgets the member's Exponential apps offer. The server computes the
// card (`AppWidgets.Client`, the token off the shared keychain group); the
// last one is kept per widget, so offline draws it. A button runs its action
// from here, the app not opened; the card is drawn by `HomeWidgetView`.

/// The signed-in accounts, the home account's order kept. Empty = signed out;
/// throws when the keychain cannot be read yet (before the first unlock).
private func signedInAccounts() throws -> [ServerAccount] {
    try ServerAccount.stored(in: KeychainStore()).filter { $0.token != nil }
}

// MARK: - The pick

struct AppWidgetEntity: AppEntity {
    static let typeDisplayRepresentation: TypeDisplayRepresentation = "App"
    static let defaultQuery = AppWidgetQuery()

    /// `AppWidgets.Pick.id`.
    let id: String
    let title: String
    let appName: String

    var displayRepresentation: DisplayRepresentation {
        DisplayRepresentation(title: "\(title)", subtitle: "\(appName)")
    }

    init(accountId: String, offer: AppWidgets.Offer) {
        id = AppWidgets.Pick(accountId: accountId, appId: offer.appId, name: offer.name).id
        title = offer.title
        appName = offer.appName
    }

    /// A placed one: named by its last card, no request.
    init(placed id: String, answer: AppWidgets.Answer?) {
        self.id = id
        title = answer?.card.title ?? HomeWidgets.Copy.pickApp
        appName = answer?.appName ?? ""
    }
}

struct AppWidgetQuery: EntityQuery {
    /// Every account's offers; an account that does not answer adds none.
    static func offers() async -> [AppWidgetEntity] {
        var all: [AppWidgetEntity] = []
        for account in (try? signedInAccounts()) ?? [] {
            let offers = (try? await AppWidgets.Client(account: account)?.list()) ?? []
            all += offers.map { AppWidgetEntity(accountId: account.id, offer: $0) }
        }
        return all
    }

    func entities(for identifiers: [String]) async throws -> [AppWidgetEntity] {
        let store = AppWidgets.Store()
        let cards = identifiers.map { id in (id, AppWidgets.Pick(id: id).flatMap { store.load($0) }?.answer) }
        // Only a pick without a card yet is worth a request for its name.
        let offers = cards.contains { $0.1 == nil } ? await Self.offers() : []
        return cards.map { id, answer in
            offers.first { $0.id == id } ?? AppWidgetEntity(placed: id, answer: answer)
        }
    }

    func suggestedEntities() async throws -> [AppWidgetEntity] { await Self.offers() }

    func defaultResult() async -> AppWidgetEntity? { await Self.offers().first }
}

struct AppWidgetIntent: WidgetConfigurationIntent {
    static let title: LocalizedStringResource = "App"

    // The fixture's `copy.pickApp` (App Intents metadata takes literals only).
    @Parameter(title: "App")
    var widget: AppWidgetEntity?

    init() {}
}

// MARK: - A tap

/// The buttons whose tap is running: no second one meanwhile.
private actor RunningTaps {
    static let shared = RunningTaps()
    private var picks: Set<AppWidgets.Pick> = []

    func begin(_ pick: AppWidgets.Pick) -> Bool { picks.insert(pick).inserted }
    func end(_ pick: AppWidgets.Pick) { picks.remove(pick) }
}

/// A button of an app's widget: `apps.widgets.run`, no agent, the app not
/// opened. The system reloads the timeline once it returns.
struct RunAppWidgetIntent: AppIntent {
    static let title: LocalizedStringResource = "Log"
    static let isDiscoverable = false
    /// Like a notification's button: nothing is written from a locked phone.
    static let authenticationPolicy: IntentAuthenticationPolicy = .requiresAuthentication

    @Parameter(title: "Widget")
    var pick: String

    @Parameter(title: "Action")
    var action: Int

    /// The button as drawn: the server refuses another one at its place.
    @Parameter(title: "Title")
    var button: String

    init() {}

    init(pick: String, action: Int, button: String) {
        self.pick = pick
        self.action = action
        self.button = button
    }

    func perform() async throws -> some IntentResult {
        guard let pick = AppWidgets.Pick(id: pick), await RunningTaps.shared.begin(pick) else { return .result() }
        let account = (try? signedInAccounts())?.first { $0.id == pick.accountId }
        _ = await AppWidgets.run(pick, action: action, title: button, value: nil, account: account)
        await RunningTaps.shared.end(pick)
        return .result()
    }
}

// MARK: - The timeline

struct AppWidgetProvider: AppIntentTimelineProvider {
    func placeholder(in context: Context) -> HomeWidgetEntry {
        HomeWidgetEntry(date: Date(), content: .line(""))
    }

    func snapshot(for configuration: AppWidgetIntent, in context: Context) async -> HomeWidgetEntry {
        await entry(configuration, context)
    }

    func timeline(for configuration: AppWidgetIntent, in context: Context) async -> Timeline<HomeWidgetEntry> {
        Timeline(
            entries: [await entry(configuration, context)],
            policy: .after(AppWidgets.nextRefresh(after: Date()))
        )
    }

    private func entry(_ configuration: AppWidgetIntent, _ context: Context) async -> HomeWidgetEntry {
        HomeWidgetEntry(date: Date(), content: await content(configuration, small: context.family == .systemSmall))
    }

    private func content(_ configuration: AppWidgetIntent, small: Bool) async -> HomeWidgetContent {
        let accounts = try? signedInAccounts()
        if let accounts, accounts.isEmpty { return .signedOut }
        var picked = configuration.widget?.id
        if picked == nil { picked = await AppWidgetQuery.offers().first?.id }
        guard let pick = picked.flatMap({ AppWidgets.Pick(id: $0) }) else { return .line(HomeWidgets.Copy.emptyApps) }
        let store = AppWidgets.Store()
        let account = accounts?.first { $0.id == pick.accountId }
        // Signed out of the widget's own server, another one still in.
        if accounts != nil, account == nil { return .signedOut }
        if AppWidgets.isStale(store.load(pick), now: Date()), let client = account.flatMap({ AppWidgets.Client(account: $0) }) {
            let began = Date()
            // Offline or refused: the last card stays.
            if case let .success(answer) = await Result(catching: { try await client.read(pick) }) {
                store.save(AppWidgets.merged(store.load(pick), answer: answer, began: began, now: Date()), for: pick)
            }
        }
        return .app(pick, stored: store.load(pick), userId: account?.userId, small: small)
    }
}

private extension Result where Failure == any Error {
    init(catching body: () async throws -> Success) async {
        do { self = .success(try await body()) } catch { self = .failure(error) }
    }
}

struct AppHomeWidget: Widget {
    var body: some WidgetConfiguration {
        AppIntentConfiguration(
            kind: HomeWidgets.Kind.app.rawValue, intent: AppWidgetIntent.self, provider: AppWidgetProvider()
        ) { entry in
            HomeWidgetEntryView(entry: entry)
        }
        .configurationDisplayName(HomeWidgets.Copy.appGallery)
        .description(HomeWidgets.Copy.appGalleryDescription)
        .supportedFamilies([.systemSmall, .systemMedium])
        .contentMarginsDisabled()
    }
}

// MARK: - Drawing

extension HomeWidgetContent {
    /// The one muted line (`copy.emptyApps`, `copy.gone`; "" = the first
    /// read has not answered yet).
    static func line(_ text: String) -> HomeWidgetContent {
        HomeWidgetContent(
            glyph: "", glyphTint: .clear, title: "", count: 0, rows: [], empty: text, link: HomeWidgets.Links.app
        )
    }

    static func app(_ pick: AppWidgets.Pick, stored: AppWidgets.Stored?, userId: String?, small: Bool) -> HomeWidgetContent {
        guard let answer = stored?.answer, stored?.gone == false else {
            return .line(stored?.gone == true ? HomeWidgets.Copy.gone : "")
        }
        let layout = HomeWidgets.appWidget(answer.card, small: small, failed: stored?.failed == true)
        return HomeWidgetContent(
            glyph: layout.icon.flatMap { AppIcons.conceptOrName($0) }.flatMap { AppIcons.assetName($0) } ?? "",
            glyphTint: layout.color.flatMap { Color(hex: $0) } ?? DesignTokens.Palette.mutedForeground,
            title: layout.title,
            count: 0,
            rows: [],
            empty: "",
            link: HomeWidgets.Links.app(pick.appId, screen: answer.screen, params: answer.params, userId: userId),
            app: App(pick: pick.id, layout: layout, small: small)
        )
    }
}

/// The value over its label, then the buttons: under it (small, full width)
/// or beside it (medium, `look.buttonColumn` wide).
struct AppWidgetBody: View {
    let app: HomeWidgetContent.App

    private typealias Look = HomeWidgets.Look
    private var hasButtons: Bool { !app.layout.buttons.isEmpty || app.layout.logged != nil }

    var body: some View {
        if app.small {
            VStack(alignment: .leading, spacing: 0) {
                Spacer(minLength: 0)
                value
                Spacer(minLength: 0)
                if hasButtons { buttons }
            }
        } else {
            HStack(spacing: 16) {
                value.frame(maxWidth: .infinity, alignment: .leading)
                if hasButtons { buttons.frame(width: Look.buttonColumn) }
            }
            .frame(maxHeight: .infinity)
        }
    }

    private var value: some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(app.layout.value)
                .font(.system(size: Look.valueText, weight: .semibold))
                .monospacedDigit()
                .foregroundStyle(DesignTokens.Palette.foreground)
                .lineLimit(1)
                .minimumScaleFactor(0.5)
            if let label = app.layout.label {
                Text(label)
                    .font(.system(size: DesignTokens.Typography.Size.xs))
                    .foregroundStyle(DesignTokens.Palette.mutedForeground)
                    .lineLimit(1)
            }
        }
    }

    /// What a button's tap area adds above and below its face, which stays
    /// where `look` puts it: half the gap to the next one, or, standing
    /// alone, what makes it 44pt tall.
    private var tapPadding: CGFloat {
        app.layout.buttons.count > 1 ? Look.buttonGap / 2 : (44 - Look.buttonHeight) / 2
    }

    private var buttons: some View {
        VStack(spacing: 0) {
            ForEach(app.layout.buttons, id: \.index) { button in
                Group {
                    if button.typed {
                        Button(intent: AppWidgetInputIntent(pick: app.pick, action: button.index)) { face(button) }
                    } else {
                        Button(intent: RunAppWidgetIntent(pick: app.pick, action: button.index, button: button.title)) {
                            face(button)
                        }
                    }
                }
                .buttonStyle(.plain)
            }
            // The system's own mark for what a tap will change. It pauses the
            // widget's reloads until the intent returns, so no dimmed card of
            // ours can be drawn meanwhile; the simulator (iOS 27) shows no
            // mark, and a Toggle's other state stays painted after the answer.
            .invalidatableContent()
            if let logged = app.layout.logged {
                HStack(spacing: 6) {
                    Image(AppIcons.conceptOrName(HomeWidgets.Icons.logged).flatMap { AppIcons.assetName($0) } ?? "")
                        .renderingMode(.template)
                        .resizable()
                        .scaledToFit()
                        .frame(width: Look.glyph, height: Look.glyph)
                    Text(logged)
                }
                .modifier(ButtonFace(primary: false))
                .padding(.vertical, tapPadding)
            }
        }
        .padding(.vertical, -tapPadding)
    }

    private func face(_ button: HomeWidgets.AppButton) -> some View {
        Text(button.title)
            .modifier(ButtonFace(primary: button.primary))
            .padding(.vertical, tapPadding)
            .contentShape(Rectangle())
    }

    private struct ButtonFace: ViewModifier {
        let primary: Bool

        func body(content: Content) -> some View {
            content
                .font(.system(size: DesignTokens.Typography.Size.sm, weight: .medium))
                .lineLimit(1)
                .padding(.horizontal, 8)
                .frame(maxWidth: .infinity)
                .frame(height: Look.buttonHeight)
                .foregroundStyle(primary ? DesignTokens.Palette.primaryForeground : DesignTokens.Palette.secondaryForeground)
                .background(
                    primary ? DesignTokens.Palette.primary : DesignTokens.Palette.secondary,
                    in: RoundedRectangle(cornerRadius: Look.buttonRadius)
                )
        }
    }
}

import AppIntents

/// #VAPP-358 (home-widgets.json APP `typed`): an app widget's button that
/// asks for a value opens the app on the small input. Compiled into the app
/// AND the widget extension: the extension only names it on the button, the
/// system opens the app and performs it there.
struct AppWidgetInputIntent: AppIntent {
    static let title: LocalizedStringResource = "Log"
    static let openAppWhenRun = true
    static let isDiscoverable = false

    /// `AppWidgets.Pick.id`.
    @Parameter(title: "Widget")
    var pick: String

    @Parameter(title: "Action")
    var action: Int

    init() {}

    init(pick: String, action: Int) {
        self.pick = pick
        self.action = action
    }

    @MainActor
    func perform() async throws -> some IntentResult {
        #if !LIVE_ACTIVITY_EXTENSION
        AppIntentsHost.deps?.deepLinkBus.askAppWidgetInput(pick: pick, action: action)
        #endif
        return .result()
    }
}

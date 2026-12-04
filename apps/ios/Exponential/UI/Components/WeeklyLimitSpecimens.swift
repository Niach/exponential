import ExpCore
import ExpUI
import SwiftUI

/// #EXP-2370 (weekly-usage.json): the weekly limit specimens, capture only
/// (`-uiTesting -uiTestingStyleguide weekly-limit-s|weekly-limit-m|
/// weekly-limit-s-sheet`): THE inline Alert in the Dock band over the
/// composer, fed by the fixture's `s-blocked` / `m-blocked` stub (the
/// server's `USAGE_WEEKLY_STUB`); `-sheet` = the usage sheet open over it,
/// the weekly section first.
struct WeeklyLimitSpecimens: View {
    static let kinds: Set<String> = ["weekly-limit-s", "weekly-limit-m", "weekly-limit-s-sheet"]

    let kind: String

    private var view: WeeklyUsageView? {
        let now = Date()
        return WeeklyUsage.view(
            feed: WeeklyUsage.stub(kind.hasPrefix("weekly-limit-s") ? "s-blocked" : "m-blocked", now: now),
            now: now,
            utcOffsetMinutes: TimeZone.current.secondsFromGMT(for: now) / 60
        )
    }

    var body: some View {
        ZStack {
            AppBackground()
            VStack(spacing: 0) {
                header
                transcript
                    .frame(maxHeight: .infinity, alignment: .bottom)
                    .clipped()
                VStack(spacing: DockMetrics.bandGap) {
                    if let alert = view?.alert {
                        CiSurface(surfaceId: "weekly-limit-specimen", tree: WeeklyUsage.alertTree(alert)) { _, _, _ in }
                            .padding(.horizontal, DockMetrics.gutter)
                            .accessibilityIdentifier(WeeklyUsage.TestIds.alert)
                    }
                    composer
                }
            }
        }
        .preferredColorScheme(.dark)
        .sheet(isPresented: .constant(kind == "weekly-limit-s-sheet")) {
            AgentUsageSheet(
                agent: "claude", runAccount: nil, account: AgentAccount(signedIn: true, email: "alex@acme.dev", plan: "Max"),
                usage: nil, weekly: view
            )
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("chat-cards-screen")
    }

    private var header: some View {
        Text("#APP-5 Reduce cold start")
            .font(.expHeadline)
            .foregroundStyle(.white)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 16)
            .padding(.top, 8)
            .padding(.bottom, 12)
    }

    private var transcript: some View {
        VStack(spacing: 10) {
            bubble("Get cold start under 800 ms on Android.", own: true)
            bubble("Deferred the shape subscribe and added a board snapshot cache: 740 ms on the Pixel 6a.", own: false)
        }
        .padding(.horizontal, 16)
        .padding(.bottom, 12)
    }

    private func bubble(_ text: String, own: Bool) -> some View {
        Text(text)
            .font(.expSubheadline)
            .foregroundStyle(.white)
            .padding(.horizontal, 12)
            .padding(.vertical, 8)
            .background(own ? DesignTokens.Palette.secondary : GlassTokens.opaqueCardFill, in: RoundedRectangle(cornerRadius: 14))
            .frame(maxWidth: 290, alignment: own ? .trailing : .leading)
            .frame(maxWidth: .infinity, alignment: own ? .trailing : .leading)
    }

    private var composer: some View {
        Text("Type / for commands")
            .font(.expSubheadline)
            .foregroundStyle(DesignTokens.Palette.mutedForeground)
            .frame(maxWidth: .infinity, minHeight: 72, alignment: .topLeading)
            .padding(12)
            .glassCard()
            .padding(.horizontal, DockMetrics.gutter)
            .padding(.bottom, 8)
    }
}

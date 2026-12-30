import ExpCore
import ExpUI
import SwiftUI

/// EXP-846: Exponential's OWN brand mark, drawn from the logo's edges
/// (`LogoMark.blades`, generated from the master) so it stays crisp at any
/// size and takes the caller's tint.
///
/// Where it is used: an Exponential MCP tool row in a session transcript
/// (EXP-846) — "Created issue" wears OUR mark, not the generic tool glyph, so
/// an agent touching the tracker reads apart from an agent touching the repo.
/// Size it with `size:`; the tint defaults to white like every other
/// transcript glyph.
struct ExpLogoMark: View {
    var size: CGFloat = 12
    var color: Color = .white

    var body: some View {
        MarkCanvas(color: color)
            .frame(width: size, height: size)
            .accessibilityHidden(true)
    }
}

#Preview {
    HStack(spacing: 12) {
        ExpLogoMark(size: 12)
        ExpLogoMark(size: 24)
        ExpLogoMark(size: 96)
    }
    .padding()
    .background(Color.black)
}

/// FEED-100: Home's DAWN — the brand mark drawn BIG and faint, its upper
/// HALF rising over the composer like a sun over the horizon, standing on
/// the card and FADING toward it (EXP-1314: solid for its top third,
/// transparent at the card, no gap). The IDE's `dawn` on every client: ~69%
/// of the column (the IDE's mark-to-card ratio, web's `HomeDawn`), 2.5% ink.
/// Replaces the small mark + greeting headline; decoration only.
struct HomeDawn: View {
    /// The mark's diameter; the dawn shows its upper half.
    static let size: CGFloat = 240
    static let opacity: Double = 0.025
    /// The space between the dawn and the composer card: none, it stands on it.
    static let gap: CGFloat = 0

    var body: some View {
        ExpLogoMark(size: Self.size, color: .white.opacity(Self.opacity))
            .frame(height: Self.size / 2, alignment: .top)
            .clipped()
            .mask(
                LinearGradient(
                    stops: [
                        .init(color: .black, location: 0.33),
                        .init(color: .clear, location: 1),
                    ],
                    startPoint: .top,
                    endPoint: .bottom
                )
            )
            .frame(maxWidth: .infinity)
            .accessibilityHidden(true)
            .accessibilityIdentifier(HomeGreeting.TestId.mark)
    }
}

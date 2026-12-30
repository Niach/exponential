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

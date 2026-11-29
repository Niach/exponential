package at.exponential.ui.measure

import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import at.exponential.ui.R

/** The family the `exponential` theme names (`type.family.sans`) and the apps draw their text in. */
const val INTER_FAMILY = "Inter"

/**
 * #EXP-2215: Inter (rsms/inter 4.001, SIL OFL 1.1, `OFL-Inter.txt`), the
 * four weights the clients use: Regular, Medium, SemiBold, Bold, and
 * the Regular italic (#EXP-2221)
 * (`res/font/inter_*.ttf`, the very files the desktop and the conformance
 * set embed). A host that registers no `Inter` gets these, so genUI draws
 * Inter on Android like on the web and the desktop instead of Roboto; the
 * app takes the same copy for its own typography (`ExponentialUi.inter`).
 */
internal object InterFont {
    val bundled: FontFamily by lazy {
        FontFamily(
            Font(R.font.inter_regular, FontWeight.W400),
            Font(R.font.inter_medium, FontWeight.W500),
            Font(R.font.inter_semibold, FontWeight.W600),
            Font(R.font.inter_bold, FontWeight.W700),
            // #EXP-2221: Inter's italic face (regular weight, the desktop's
            // `Inter-Italic.ttf`).
            Font(R.font.inter_italic, FontWeight.W400, FontStyle.Italic),
            // #EXP-2223: a heavier italic = the real heavier face slanted by
            // Inter-Italic's angle (-9.4°), as iOS and the web draw it, never
            // a synthetic bold (`fonts/slant.py` derives these files).
            Font(R.font.inter_medium_italic, FontWeight.W500, FontStyle.Italic),
            Font(R.font.inter_semibold_italic, FontWeight.W600, FontStyle.Italic),
            Font(R.font.inter_bold_italic, FontWeight.W700, FontStyle.Italic),
        )
    }
}

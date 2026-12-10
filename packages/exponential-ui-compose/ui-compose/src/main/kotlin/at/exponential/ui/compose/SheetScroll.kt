package at.exponential.ui.compose

import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.nestedscroll.NestedScrollConnection
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.unit.Velocity

/**
 * #EXP-2697: THE scroll rule of a bottom sheet holding a list, put on the
 * sheet's content (between the list and material3's `ModalBottomSheet`).
 *
 * material3 hands the sheet every fling the list leaves over
 * (`onPostFling` settles the sheet with that velocity): a fling that hits the
 * list's end bounced the sheet past its anchor with the spring motion, and a
 * fling down that hit the list's top could dismiss it. The sheet now settles
 * from a gesture only when that gesture really moved it: a finger that kept
 * pulling down once the list reached its top (the scroll material3 drags the
 * sheet with). Every other leftover fling stays in the list. Drags on the
 * sheet's handle never pass through here: they are the sheet's own.
 */
@Composable
fun Modifier.sheetListScroll(): Modifier = nestedScroll(remember { SheetListScrollConnection() })

/** The connection behind [sheetListScroll] (pure: JVM-testable). */
class SheetListScrollConnection : NestedScrollConnection {
    /** This gesture pulled the sheet (a finger's leftover downward scroll went to it). */
    var dragged: Boolean = false
        private set

    override fun onPostScroll(consumed: Offset, available: Offset, source: NestedScrollSource): Offset {
        if (source == NestedScrollSource.UserInput && available.y > 0f) dragged = true
        return Offset.Zero
    }

    override suspend fun onPostFling(consumed: Velocity, available: Velocity): Velocity {
        val pulled = dragged
        dragged = false
        // Pulled: material3 settles the sheet (back, or dismissed). Else the
        // list's leftover velocity is spent here, never on the sheet.
        return if (pulled) Velocity.Zero else available
    }
}

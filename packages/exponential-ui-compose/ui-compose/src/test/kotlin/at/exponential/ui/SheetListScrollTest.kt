package at.exponential.ui

import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import androidx.compose.ui.unit.Velocity
import at.exponential.ui.compose.SheetListScrollConnection
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Test

/** #EXP-2697: a bottom sheet settles only from a gesture that pulled it, never from the list's leftover fling. */
class SheetListScrollTest {
    @Test
    fun aListFlingsLeftoverNeverReachesTheSheet() = runBlocking {
        val c = SheetListScrollConnection()
        c.onPostScroll(Offset(0f, -40f), Offset(0f, -12f), NestedScrollSource.UserInput)
        c.onPostScroll(Offset.Zero, Offset(0f, 30f), NestedScrollSource.SideEffect)
        assertEquals(Velocity(0f, -3000f), c.onPostFling(Velocity.Zero, Velocity(0f, -3000f)))
        assertEquals(Velocity(0f, 2500f), c.onPostFling(Velocity.Zero, Velocity(0f, 2500f)))
    }

    @Test
    fun aFingerPullingPastTheListsTopSettlesTheSheet() = runBlocking {
        val c = SheetListScrollConnection()
        c.onPostScroll(Offset(0f, 10f), Offset(0f, 25f), NestedScrollSource.UserInput)
        assertEquals(Velocity.Zero, c.onPostFling(Velocity.Zero, Velocity(0f, 1800f)))
        // The next gesture starts over.
        assertEquals(Velocity(0f, 1800f), c.onPostFling(Velocity.Zero, Velocity(0f, 1800f)))
    }
}

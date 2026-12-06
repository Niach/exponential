package com.exponential.app.ui.session

import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.dp
import com.exponential.app.domain.Chats

/** #EXP-2520: px between the viewport's (padded) end and the content's end;
 *  the last item off screen = far (+∞), an empty list = 0. */
internal fun LazyListState.bottomDistance(): Float {
    val info = layoutInfo
    val last = info.visibleItemsInfo.lastOrNull() ?: return 0f
    if (last.index < info.totalItemsCount - 1) return Float.POSITIVE_INFINITY
    return (last.offset + last.size - (info.viewportEndOffset - info.afterContentPadding)).toFloat()
}

/**
 * #EXP-2520 chats.json FOLLOW on a bottom-anchored LazyColumn: every
 * decision goes through [Chats.transcriptFollow]; this holds what it reads
 * between events: [unseen] (THE new-messages hint's count) and where the
 * reader last came to rest (the `distance` a `rows` event is measured at:
 * BEFORE the new rows lay out). Following itself stays the host's flag.
 */
@Stable
internal class TranscriptFollower(val slackPx: Float) {
    var unseen by mutableIntStateOf(0)
        private set
    private var rest = 0f

    private fun take(d: Chats.FollowDecision): Chats.FollowDecision {
        unseen = d.unseen
        if (d.follow) rest = 0f
        return d
    }

    /** The reader scrolled (mid-drag or settled) to [distance]. */
    fun scrolled(distance: Float, down: Boolean, held: Boolean = false): Chats.FollowDecision {
        rest = distance
        val event = if (down) Chats.FollowEvent.SCROLL_DOWN else Chats.FollowEvent.SCROLL_UP
        return take(Chats.transcriptFollow(distance, event, slackPx, held, unseen))
    }

    /** [added] rows landed; [following] = the host's flag before them. A
     *  reader off the tail is past the slack by definition (a deep link's
     *  take or a held list never measured a rest). */
    fun rows(added: Int, following: Boolean, held: Boolean = false): Chats.FollowDecision {
        val distance = when {
            following -> 0f
            rest > slackPx -> rest
            else -> Float.POSITIVE_INFINITY
        }
        return take(Chats.transcriptFollow(distance, Chats.FollowEvent.ROWS, slackPx, held, unseen, added))
    }

    /** The reader's own send (or the jump circle): follows from anywhere. */
    fun send(): Chats.FollowDecision = take(Chats.transcriptFollow(Float.POSITIVE_INFINITY, Chats.FollowEvent.SEND, slackPx))
    fun jump(): Chats.FollowDecision = take(Chats.transcriptFollow(Float.POSITIVE_INFINITY, Chats.FollowEvent.JUMP, slackPx))

    /** The host's flag came back on by itself (a tab switch, an open). */
    fun followed() {
        unseen = 0
        rest = 0f
    }
}

/** A [TranscriptFollower] at the chats' `transcript.followSlack` (dp → px). */
@Composable
internal fun rememberTranscriptFollower(key: Any? = Unit): TranscriptFollower {
    val slackPx = with(LocalDensity.current) { Chats.Transcript.FOLLOW_SLACK.dp.toPx() }
    return remember(key, slackPx) { TranscriptFollower(slackPx) }
}

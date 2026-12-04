package at.exponential.ui.compose

/**
 * FEED-346 (fixtures/audio-session.json, the TS `AudioSession`): AudioPlayer
 * plays ONE AT A TIME PER APP. Every player joins one session; starting one
 * pauses the one playing (it keeps its position). Framework-free: a player
 * hands itself in and pauses what [play] returns. Main thread only.
 */
class AudioSession<P : Any> {
    /** The player playing, null = none. */
    var playing: P? = null
        private set

    /** [player] starts: returns the one to pause (null = none). */
    fun play(player: P): P? {
        val other = playing?.takeIf { it !== player }
        playing = player
        return other
    }

    /** [player] paused, ended or left the screen; another player's stop changes nothing. */
    fun stop(player: P) {
        if (playing === player) playing = null
    }

    companion object {
        /**
         * The app's one session: every eUI AudioPlayer (any surface, a
         * Markdown audio) and a host's own audio players join it. Video and
         * the host's call / voice audio stay out.
         */
        val app = AudioSession<AudioSessionPlayer>()
    }
}

/** A player in an [AudioSession]: [pauseForSession] = another one started. */
fun interface AudioSessionPlayer {
    fun pauseForSession()
}

/** [player] starts in this session: the one playing pauses. */
fun AudioSession<AudioSessionPlayer>.start(player: AudioSessionPlayer) {
    play(player)?.pauseForSession()
}

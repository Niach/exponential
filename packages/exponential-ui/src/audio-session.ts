// FEED-346 (fixtures/audio-session.json): AudioPlayer plays one at a time
// per app. Every player joins ONE session; starting one pauses the one
// playing (it keeps its position). Framework-free: a renderer hands in its
// player (an <audio>, a native handle) and pauses what `play` returns.

export class AudioSession<P> {
  private current: P | null = null

  /** The player playing, null = none. */
  get playing(): P | null {
    return this.current
  }

  /** `player` starts: returns the one to pause (null = none). */
  play(player: P): P | null {
    const other = this.current !== null && this.current !== player ? this.current : null
    this.current = player
    return other
  }

  /** `player` paused, ended or left the screen; another player's stop
   *  changes nothing. */
  stop(player: P): void {
    if (this.current === player) this.current = null
  }
}

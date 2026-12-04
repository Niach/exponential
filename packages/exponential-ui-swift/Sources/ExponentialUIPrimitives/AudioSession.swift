import Foundation

/// FEED-346 (fixtures/audio-session.json): AudioPlayer plays ONE AT A TIME
/// PER APP, like a phone's media session. Every audio playback joins one
/// session (any surface, a Markdown audio, a host's own audio players);
/// starting one pauses the one playing, which keeps its position. A pause,
/// end or stop of another player changes nothing. Framework-free: a player
/// hands itself in and pauses what `play` returns.
@MainActor
public final class AudioSession<Player: AnyObject> {
    private weak var current: Player?

    public init() {}

    /// The player playing, nil = none.
    public var playing: Player? { current }

    /// `player` starts: returns the one to pause (nil = none).
    public func play(_ player: Player) -> Player? {
        let other = current.flatMap { $0 === player ? nil : $0 }
        current = player
        return other
    }

    /// `player` paused, ended or left the screen.
    public func stop(_ player: Player) {
        if current === player { current = nil }
    }
}

/// A player in the app's audio session: `pauseForSession` runs when another
/// one starts. Its owner holds it (the session keeps it weakly).
@MainActor
public final class AudioSessionPlayer {
    private let pause: @MainActor () -> Void

    public init(pause: @escaping @MainActor () -> Void) {
        self.pause = pause
    }

    public func pauseForSession() { pause() }

    /// The app's ONE audio session: every genUI AudioPlayer (any surface, a
    /// Markdown audio) and the host app's own audio players join it. Video
    /// and the host's call / voice audio stay out.
    public static let app = AudioSession<AudioSessionPlayer>()

    /// This player starts in the app's session: the one playing pauses.
    public func start() {
        Self.app.play(self)?.pauseForSession()
    }

    /// This player paused, ended or left the screen.
    public func stop() {
        Self.app.stop(self)
    }
}

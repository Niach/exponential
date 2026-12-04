import AVFoundation
import Observation

/// FEED-346 (fixtures/audio-session.json): AudioPlayer plays ONE AT A TIME
/// PER APP, like a phone's media session. Every audio playback joins one
/// session (any surface, a Markdown audio); starting one pauses the one
/// playing, which keeps its position. A pause, end or stop of another
/// player changes nothing.
@MainActor
final class AudioSession<Player: AnyObject> {
    private weak var current: Player?

    /// The player playing, nil = none.
    var playing: Player? { current }

    /// `player` starts: returns the one to pause (nil = none).
    func play(_ player: Player) -> Player? {
        let other = current.flatMap { $0 === player ? nil : $0 }
        current = player
        return other
    }

    /// `player` paused, ended or left the screen.
    func stop(_ player: Player) {
        if current === player { current = nil }
    }
}

/// One Video / AudioPlayer's player (VAPP-103): its `src` plays ONLY through
/// the surface's policed media request (`SurfaceModel.mediaRequest`: the
/// host's resolveUrl, then the media policy); a denied src never reaches a
/// player and the leaf stays the static poster / controls. Nothing loads
/// before playback starts (a press, or `autoplay`); an http(s) request
/// streams with its headers, a `data:` one plays from a temporary file
/// (`MediaLoader.playable`). ONE open runs at a time: a second play of the
/// same request while it opens waits for it (`loading`), another request
/// replaces it.
@MainActor
@Observable
final class MediaPlayback {
    /// The player once a policed source opened (nil = not started, denied
    /// or failed).
    private(set) var player: AVPlayer?
    private(set) var playing = false
    /// True while a source opens (the play button waits).
    private(set) var loading = false
    /// Seconds played and the item's length (nil until it is known).
    private(set) var time: Double = 0
    private(set) var duration: Double?
    /// #FEED-323: the last open or playback failed (the leaf reads
    /// `mediaFailed` instead of going silent; a press retries).
    private(set) var failed = false
    /// The request playback opened (tests).
    @ObservationIgnored private(set) var openedKey: String?
    /// How many players this playback built (tests).
    @ObservationIgnored private(set) var playersBuilt = 0
    @ObservationIgnored private var opening: (generation: Int, task: Task<Void, Never>)?
    @ObservationIgnored private var generation = 0
    @ObservationIgnored private var source: MediaLoader.Playable?
    @ObservationIgnored private var timeObserver: Any?
    @ObservationIgnored private var endObserver: NSObjectProtocol?
    @ObservationIgnored private var statusObserver: NSKeyValueObservation?
    let kind: MediaKind

    init(kind: MediaKind = .video) {
        self.kind = kind
    }

    /// FEED-346: the app's ONE audio session (Video is not in it).
    static let audioSession = AudioSession<MediaPlayback>()

    /// An audio playback starts: the one playing pauses.
    private func claim() {
        guard kind == .audio else { return }
        Self.audioSession.play(self)?.pause()
    }

    private func release() {
        if kind == .audio { Self.audioSession.stop(self) }
    }

    /// Start playing `request` (muted for `autoplay`); a later request
    /// replaces the player. nil (a denied src) stops and loads nothing.
    /// `options` = the media policy a redirect passes.
    /// `startSeconds` (#FEED-324 `startMs`) = where the first play starts.
    func play(_ request: URLRequest?, muted: Bool = false, options: MediaOptions? = nil, startSeconds: Double = 0) async {
        guard let request else { return stop() }
        claim()
        let key = MediaLoader.key(request)
        if key == openedKey, !failed {
            if let player {
                player.play()
                playing = true
                return
            }
            if let opening {
                await opening.task.value
                return
            }
        }
        stop()
        claim()
        openedKey = key
        loading = true
        generation += 1
        let gen = generation
        let task = Task { await self.open(request, generation: gen, muted: muted, options: options, startSeconds: startSeconds) }
        opening = (gen, task)
        await task.value
        if opening?.generation == gen {
            opening = nil
            loading = false
        }
    }

    private func open(_ request: URLRequest, generation gen: Int, muted: Bool, options: MediaOptions?, startSeconds: Double) async {
        let got = await MediaLoader.shared.playable(request, kind: kind, options: options)
        guard gen == generation, !Task.isCancelled, let got else {
            MediaLoader.shared.release(got)
            if gen == generation, !Task.isCancelled { failed = true }
            return
        }
        detach()
        source = got
        let asset = got.headers.isEmpty ? AVURLAsset(url: got.url) : AVURLAsset(url: got.url, options: ["AVURLAssetHTTPHeaderFieldsKey": got.headers])
        let item = AVPlayerItem(asset: asset)
        let player = AVPlayer(playerItem: item)
        if startSeconds > 0 {
            item.seek(to: CMTime(seconds: startSeconds, preferredTimescale: 600), completionHandler: nil)
            time = startSeconds
        }
        statusObserver = item.observe(\.status) { [weak self] item, _ in
            guard item.status == .failed else { return }
            Task { @MainActor in
                self?.failed = true
                self?.playing = false
                self?.release()
            }
        }
        playersBuilt += 1
        player.isMuted = muted
        timeObserver = player.addPeriodicTimeObserver(forInterval: CMTime(seconds: 0.25, preferredTimescale: 600), queue: .main) { [weak self] t in
            MainActor.assumeIsolated { self?.tick(t) }
        }
        endObserver = NotificationCenter.default.addObserver(forName: .AVPlayerItemDidPlayToEndTime, object: item, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated {
                self?.playing = false
                self?.player?.seek(to: .zero)
                self?.release()
            }
        }
        self.player = player
        player.play()
        playing = true
    }

    /// A pause while the source still opens drops the open (a later press
    /// opens it again): it never starts behind the player that paused it.
    func pause() {
        if opening != nil, player == nil {
            opening?.task.cancel()
            opening = nil
            generation += 1
            openedKey = nil
            loading = false
        }
        player?.pause()
        playing = false
        release()
    }

    /// Seek to `fraction` (0...1) of the known length.
    func seek(fraction: Double, fallbackDuration: Double?) {
        guard let player, let total = duration ?? fallbackDuration, total > 0 else { return }
        let to = min(1, max(0, fraction)) * total
        time = to
        player.seek(to: CMTime(seconds: to, preferredTimescale: 600))
    }

    /// Drop the player and any open in flight (the leaf left the screen or
    /// its src changed); a fetched file no other player uses is deleted.
    func stop() {
        release()
        opening?.task.cancel()
        opening = nil
        generation += 1
        detach()
        openedKey = nil
        loading = false
        playing = false
        failed = false
        time = 0
        duration = nil
    }

    /// The current player's observers removed BEFORE it goes, its source
    /// released.
    private func detach() {
        if let timeObserver { player?.removeTimeObserver(timeObserver) }
        if let endObserver { NotificationCenter.default.removeObserver(endObserver) }
        statusObserver?.invalidate()
        statusObserver = nil
        timeObserver = nil
        endObserver = nil
        player?.pause()
        player?.replaceCurrentItem(with: nil)
        player = nil
        MediaLoader.shared.release(source)
        source = nil
    }

    /// The observers attached to the current player (tests).
    var observing: Bool { timeObserver != nil || endObserver != nil }

    private func tick(_ t: CMTime) {
        time = t.seconds.isFinite ? t.seconds : 0
        if let d = player?.currentItem?.duration.seconds, d.isFinite, d > 0 { duration = d }
        playing = (player?.rate ?? 0) != 0
    }
}

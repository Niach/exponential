import AVFoundation
internal import ExponentialUIPrimitives
import Observation

/// The AVPlayer behind an inline audio row (`InlineAudioPlayerView`), kept in
/// `@State` so the periodic time observer outlives view re-renders.
/// Main-actor: every mutation lands on the observable state SwiftUI reads.
///
/// FEED-346 (fixtures/audio-session.json): the row joins the app's ONE audio
/// session (`AudioSessionPlayer.app`) with every genUI AudioPlayer: starting
/// it pauses the one playing, and another starting pauses it (it keeps its
/// position). Video stays out.
@MainActor
@Observable
public final class AudioPlayerController {
    public private(set) var player: AVPlayer?
    public private(set) var isPlaying = false
    public private(set) var currentMs = 0
    public private(set) var durationMs: Int?
    @ObservationIgnored private var timeObserver: Any?
    @ObservationIgnored private var endObserver: NSObjectProtocol?
    /// This row in the app's audio session.
    @ObservationIgnored private(set) lazy var sessionPlayer = AudioSessionPlayer { [weak self] in self?.pause() }

    public init() {}

    public func load(asset: AVURLAsset) {
        let item = AVPlayerItem(asset: asset)
        let player = AVPlayer(playerItem: item)
        self.player = player
        timeObserver = player.addPeriodicTimeObserver(
            forInterval: CMTime(seconds: 0.25, preferredTimescale: 600),
            queue: .main
        ) { [weak self] time in
            // The observer's queue is main; hop through the actor explicitly
            // so the closure stays Sendable under strict concurrency.
            let seconds = time.seconds
            Task { @MainActor [weak self] in
                guard let self, seconds.isFinite else { return }
                self.currentMs = Int(seconds * 1000)
                if let duration = self.player?.currentItem?.duration.seconds, duration.isFinite, duration > 0 {
                    self.durationMs = Int(duration * 1000)
                }
            }
        }
        endObserver = NotificationCenter.default.addObserver(
            forName: .AVPlayerItemDidPlayToEndTime, object: item, queue: .main
        ) { [weak self] _ in
            Task { @MainActor [weak self] in
                self?.isPlaying = false
                self?.player?.seek(to: .zero)
                self?.currentMs = 0
                self?.sessionPlayer.stop()
            }
        }
    }

    public func toggle() {
        guard player != nil else { return }
        if isPlaying {
            pause()
        } else {
            play()
        }
    }

    /// Start (or resume) the loaded player: the one playing pauses.
    public func play() {
        guard let player else { return }
        sessionPlayer.start()
        player.play()
        isPlaying = true
    }

    public func pause() {
        player?.pause()
        isPlaying = false
        sessionPlayer.stop()
    }

    public func seek(toMs ms: Int) {
        currentMs = ms
        player?.seek(to: CMTime(seconds: Double(ms) / 1000, preferredTimescale: 600))
    }

    /// Release the player + observers. Called from the row's `onDisappear`
    /// rather than a `deinit`: a deinit is nonisolated under strict
    /// concurrency and may not touch this actor's state. The next tap
    /// rebuilds the player from the asset.
    public func tearDown() {
        pause()
        if let timeObserver { player?.removeTimeObserver(timeObserver) }
        if let endObserver { NotificationCenter.default.removeObserver(endObserver) }
        timeObserver = nil
        endObserver = nil
        player = nil
        currentMs = 0
    }
}

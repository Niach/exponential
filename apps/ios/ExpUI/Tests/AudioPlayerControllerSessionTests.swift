import AVFoundation
import ExponentialUIPrimitives
import XCTest
@testable import ExpUI

/// FEED-346 (fixtures/audio-session.json): the app's own audio rows (Markdown
/// audio, attachment strips) play one at a time WITH genUI's AudioPlayer:
/// they join `AudioSessionPlayer.app`, the session genUI's `MediaPlayback`
/// joins. Two real rows (local WAV files, no network) and a stand-in for a
/// genUI player pause each other.
@MainActor
final class AudioPlayerControllerSessionTests: XCTestCase {
    private var files: [URL] = []

    override func tearDown() async throws {
        for file in files { try? FileManager.default.removeItem(at: file) }
        files = []
    }

    /// `seconds` of 8 kHz mono 16-bit silence as a WAV file.
    private func wav(_ seconds: Int = 5) throws -> AVURLAsset {
        let samples = 8000 * seconds
        var d = Data()
        func u32(_ v: UInt32) { withUnsafeBytes(of: v.littleEndian) { d.append(contentsOf: $0) } }
        func u16(_ v: UInt16) { withUnsafeBytes(of: v.littleEndian) { d.append(contentsOf: $0) } }
        d.append(contentsOf: Array("RIFF".utf8)); u32(UInt32(36 + samples * 2))
        d.append(contentsOf: Array("WAVEfmt ".utf8)); u32(16); u16(1); u16(1); u32(8000); u32(16000); u16(2); u16(16)
        d.append(contentsOf: Array("data".utf8)); u32(UInt32(samples * 2))
        d.append(Data(count: samples * 2))
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("audio-session-\(UUID().uuidString).wav")
        try d.write(to: url)
        files.append(url)
        return AVURLAsset(url: url)
    }

    func testPlayingOneRowPausesTheOther() throws {
        let a = AudioPlayerController()
        let b = AudioPlayerController()
        defer {
            a.tearDown()
            b.tearDown()
        }
        a.load(asset: try wav())
        b.load(asset: try wav())

        a.toggle()
        XCTAssertTrue(a.isPlaying)
        XCTAssertTrue(AudioSessionPlayer.app.playing === a.sessionPlayer)

        b.toggle()
        XCTAssertTrue(b.isPlaying)
        XCTAssertFalse(a.isPlaying, "the first row paused")
        XCTAssertEqual(a.player?.rate ?? 0, 0)
        XCTAssertNotNil(a.player, "it keeps its player (and position) for a resume")
        XCTAssertTrue(AudioSessionPlayer.app.playing === b.sessionPlayer)

        // A press on the playing row: none plays; the other stays paused.
        b.toggle()
        XCTAssertFalse(b.isPlaying)
        XCTAssertFalse(a.isPlaying)
        XCTAssertNil(AudioSessionPlayer.app.playing)

        // Leaving the screen leaves the session.
        a.toggle()
        a.tearDown()
        XCTAssertNil(AudioSessionPlayer.app.playing)
    }

    func testARowAndAGenUIPlayerPauseEachOther() throws {
        let row = AudioPlayerController()
        // A genUI AudioPlayer's `MediaPlayback` joins the same session.
        var genUIPlaying = false
        let genUI = AudioSessionPlayer { genUIPlaying = false }
        defer {
            row.tearDown()
            genUI.stop()
        }
        row.load(asset: try wav())

        genUI.start()
        genUIPlaying = true
        row.toggle()
        XCTAssertTrue(row.isPlaying)
        XCTAssertFalse(genUIPlaying, "the row paused genUI's player")

        genUI.start()
        genUIPlaying = true
        XCTAssertFalse(row.isPlaying, "genUI's player paused the row")
        XCTAssertEqual(row.player?.rate ?? 0, 0)
        XCTAssertTrue(AudioSessionPlayer.app.playing === genUI)

        // A pause of the paused row changes nothing.
        row.pause()
        XCTAssertTrue(AudioSessionPlayer.app.playing === genUI)
    }
}

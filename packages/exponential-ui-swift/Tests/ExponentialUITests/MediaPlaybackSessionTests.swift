import XCTest
import AVFoundation
import ExponentialUIPrimitives
@testable import ExponentialUI

/// FEED-346 (fixtures/audio-session.json): AudioPlayer plays one at a time
/// per app. The session replays every fixture case; two real audio
/// playbacks (from `data:` sources, no network) prove playing one pauses
/// the other while a Video plays on.
@MainActor
final class MediaPlaybackSessionTests: XCTestCase {
    final class Player {
        let id: String
        init(_ id: String) { self.id = id }
    }

    func testTheFixtureCases() throws {
        try XCTSkipUnless(Fixtures.available())
        let data = try Data(contentsOf: Fixtures.dir.appendingPathComponent("audio-session.json"))
        let root = try XCTUnwrap(try JSONSerialization.jsonObject(with: data) as? [String: Any])
        let cases = try XCTUnwrap(root["cases"] as? [[String: Any]])
        XCTAssertFalse(cases.isEmpty)
        for c in cases {
            let name = c["name"] as? String ?? ""
            let players = Dictionary(uniqueKeysWithValues: try XCTUnwrap(c["players"] as? [[String: Any]]).map { p in
                let id = p["id"] as! String
                return (id, Player(id))
            })
            // One session for the app: every surface's players join it.
            let session = AudioSession<Player>()
            for step in try XCTUnwrap(c["steps"] as? [[String: Any]]) {
                if let id = step["play"] as? String {
                    let paused = session.play(players[id]!)
                    if let want = step["paused"] as? [String] {
                        XCTAssertEqual(paused.map { [$0.id] } ?? [], want, name)
                    }
                } else {
                    let id = (step["pause"] ?? step["end"] ?? step["remove"]) as! String
                    session.stop(players[id]!)
                }
                XCTAssertEqual(session.playing?.id, step["playing"] as? String, "\(name): \(step)")
            }
        }
    }

    func dataRequest(_ base64: String, mime: String) -> URLRequest {
        URLRequest(url: URL(string: "data:\(mime);base64,\(base64)")!)
    }

    /// A real (playable) WAV: `seconds` of 8 kHz mono 16-bit silence; `tag`
    /// makes each source its own request.
    func wav(_ seconds: Int = 5, tag: UInt8 = 0) -> URLRequest {
        let samples = 8000 * seconds
        var d = Data()
        func u32(_ v: UInt32) { withUnsafeBytes(of: v.littleEndian) { d.append(contentsOf: $0) } }
        func u16(_ v: UInt16) { withUnsafeBytes(of: v.littleEndian) { d.append(contentsOf: $0) } }
        d.append(contentsOf: Array("RIFF".utf8)); u32(UInt32(36 + samples * 2))
        d.append(contentsOf: Array("WAVEfmt ".utf8)); u32(16); u16(1); u16(1); u32(8000); u32(16000); u16(2); u16(16)
        d.append(contentsOf: Array("data".utf8)); u32(UInt32(samples * 2))
        var pcm = Data(count: samples * 2)
        pcm[0] = tag
        d.append(pcm)
        return dataRequest(d.base64EncodedString(), mime: "audio/wav")
    }

    func testPlayingOneAudioPausesTheOther() async throws {
        let a = MediaPlayback(kind: .audio)
        let b = MediaPlayback(kind: .audio)
        let video = MediaPlayback(kind: .video)
        defer {
            a.stop()
            b.stop()
            video.stop()
        }
        await video.play(dataRequest("AAAAIGZ0eXBpc29t", mime: "video/mp4"), muted: true)
        XCTAssertNil(AudioSessionPlayer.app.playing, "Video is not in the audio session")
        await a.play(wav(tag: 1))
        XCTAssertTrue(a.playing)
        XCTAssertTrue(AudioSessionPlayer.app.playing === a.sessionPlayer)

        await b.play(wav(tag: 2))
        XCTAssertTrue(b.playing)
        XCTAssertFalse(a.playing, "the first player paused")
        XCTAssertEqual(a.player?.rate ?? 0, 0)
        XCTAssertNotNil(a.player, "it keeps its player (and position) for a resume")
        XCTAssertTrue(AudioSessionPlayer.app.playing === b.sessionPlayer)

        // Resuming the first pauses the second again.
        await a.play(wav(tag: 1))
        XCTAssertTrue(a.playing)
        XCTAssertFalse(b.playing)

        // A press on the playing one: none plays.
        a.pause()
        XCTAssertNil(AudioSessionPlayer.app.playing)
        // Leaving the screen leaves the session.
        await b.play(wav(tag: 2))
        b.stop()
        XCTAssertNil(AudioSessionPlayer.app.playing)
    }

    /// The session is the APP's: a host's own audio player (the iOS app's
    /// attachment rows) joins it beside genUI's, and each pauses the other.
    func testAHostPlayerSharesTheSession() async throws {
        let a = MediaPlayback(kind: .audio)
        var hostPlaying = false
        let host = AudioSessionPlayer { hostPlaying = false }
        defer {
            a.stop()
            host.stop()
        }
        host.start()
        hostPlaying = true
        await a.play(wav(tag: 4))
        XCTAssertTrue(a.playing)
        XCTAssertFalse(hostPlaying, "genUI's player paused the host's")
        XCTAssertTrue(AudioSessionPlayer.app.playing === a.sessionPlayer)

        host.start()
        hostPlaying = true
        XCTAssertFalse(a.playing, "the host's player paused genUI's")
        XCTAssertTrue(AudioSessionPlayer.app.playing === host)
    }

    func testAPauseWhileTheSourceOpensDropsTheOpen() async throws {
        let saved = MediaLoader.shared.session
        let config = URLSessionConfiguration.ephemeral
        config.protocolClasses = [SafeHostTests.StubProtocol.self]
        MediaLoader.shared.session = URLSession(configuration: config)
        defer {
            MediaLoader.shared.session = saved
            SafeHostTests.StubProtocol.delay = 0
        }
        SafeHostTests.StubProtocol.reply = (["Content-Type": "audio/mpeg"], Data("ID3\u{3}\u{0}".utf8))
        SafeHostTests.StubProtocol.delay = 0.3
        let options = MediaOptions(
            rules: [.init(prefix: "https://app.exponential.at/api/", headers: ["authorization": "Bearer expu_test"])],
            hosts: ["app.exponential.at"]
        )
        let slow = MediaPlayback(kind: .audio)
        let fast = MediaPlayback(kind: .audio)
        defer {
            slow.stop()
            fast.stop()
        }
        let first = Task { await slow.play(policyMediaRequest("https://app.exponential.at/api/attachments/slow", options: options), options: options) }
        try await Task.sleep(nanoseconds: 50_000_000)
        XCTAssertTrue(slow.loading)
        await fast.play(wav(tag: 3))
        await first.value
        XCTAssertTrue(fast.playing)
        XCTAssertFalse(slow.playing, "the slow open never starts behind the newer player")
        XCTAssertFalse(slow.loading)
        XCTAssertNil(slow.player)
        XCTAssertTrue(AudioSessionPlayer.app.playing === fast.sessionPlayer)
    }
}

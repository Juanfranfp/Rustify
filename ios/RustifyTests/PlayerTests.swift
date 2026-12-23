import AVFoundation
import XCTest
@testable import Rustify

/// Reproductor real (AVQueuePlayer) con archivos locales: m4a fragmentados, como los de YouTube.
actor FakeSource: AudioSource {
    var bad: Set<String> = []
    var badOnce: Set<String> = []
    private(set) var calls: [String] = []

    init(bad: Set<String> = [], badOnce: Set<String> = []) {
        self.bad = bad
        self.badOnce = badOnce
    }

    func url(for track: Track, fresh: Bool) async throws -> URL {
        calls.append(track.id)
        if bad.contains(track.id) { throw AppError("bloqueado") }
        if !fresh, badOnce.contains(track.id) { return URL(fileURLWithPath: "/no/existe.m4a") }
        return Bundle(for: PlayerTests.self).url(forResource: track.id == "id2" ? "tono2" : "tono1", withExtension: "m4a")!
    }
}

@MainActor
final class PlayerTests: XCTestCase {
    private func wait(_ secs: Double, _ what: String, line: UInt = #line, _ ok: () -> Bool) async {
        let end = Date().addingTimeInterval(secs)
        while Date() < end {
            if ok() { return }
            try? await Task.sleep(for: .milliseconds(50))
        }
        XCTFail("no ocurrió: \(what)", line: line)
    }

    private func player(_ s: AudioSource, file: URL? = nil, radio: [Track] = []) -> Player {
        let p = Player(source: s, radio: { _ in radio }, sessionFile: file)
        p.autoplay = !radio.isEmpty
        return p
    }

    func testPlaysWholeQueueAndStops() async {
        let p = player(FakeSource())
        var heard: [String] = []
        p.onPlayed = { heard.append($0.id) }
        p.play([T(1), T(2), T(3)])
        await wait(10, "suena") { p.isPlaying && p.time > 0.5 }
        await wait(10, "pasa a la 2") { p.current?.id == "id2" }
        await wait(10, "pasa a la 3") { p.current?.id == "id3" }
        await wait(12, "se para al final") { !p.isPlaying && !p.isLoading && p.time == 0 }
        XCTAssertEqual(heard, ["id1", "id2", "id3"])
    }

    func testRadioContinues() async {
        let p = player(FakeSource(), radio: [T(1), T(2)])
        p.play([T(1)])
        await wait(12, "sigue la radio") { p.current?.id == "id2" && p.isPlaying }
        XCTAssertEqual(p.queue.entries.count, 2, "no repite la que ya sonó")
        p.pause()
    }

    func testRepeatOne() async {
        let s = FakeSource()
        let p = player(s)
        p.cycleRepeat(); p.cycleRepeat()
        p.play([T(1), T(2)])
        await wait(10, "llega al final") { p.time > 3 }
        await wait(5, "vuelve a empezar") { p.time < 1.5 && p.isPlaying }
        XCTAssertEqual(p.current?.id, "id1")
        p.pause()
    }

    func testPauseSeekNextPrevious() async {
        let p = player(FakeSource())
        p.play([T(1), T(2)])
        await wait(10, "suena") { p.isPlaying }
        p.pause()
        await wait(3, "pausa") { !p.isPlaying }
        p.seek(to: 2)
        XCTAssertEqual(p.time, 2)
        p.resume()
        await wait(5, "sigue desde 2 s") { p.isPlaying && p.time >= 2 }
        p.next()
        await wait(5, "siguiente") { p.current?.id == "id2" && p.isPlaying }
        p.previous()
        await wait(5, "anterior") { p.current?.id == "id1" && p.isPlaying }
        p.pause()
    }

    func testExpiredURLIsRetriedOnce() async {
        let s = FakeSource(badOnce: ["id1"])
        let p = player(s)
        p.play([T(1)])
        await wait(10, "se recupera") { p.isPlaying && p.time > 0.3 }
        let calls = await s.calls
        XCTAssertEqual(calls, ["id1", "id1"])
        p.pause()
    }

    /// Con YouTube bloqueando, se para: el PC repetía la petición sin límite.
    func testBlockedStopsAfterThreeTracks() async {
        let s = FakeSource(bad: Set((1...9).map { "id\($0)" }))
        let p = player(s)
        p.play((1...9).map(T))
        await wait(5, "se rinde") { p.error != nil && !p.isLoading }
        try? await Task.sleep(for: .seconds(1))
        let calls = await s.calls
        XCTAssertEqual(calls.count, 6, "3 canciones x 2 intentos")
        XCTAssertEqual(p.error, "bloqueado")
    }

    /// Si falla la preparación de la siguiente, no se repite mientras suena la actual.
    func testFailedPreloadIsNotRepeated() async {
        let s = FakeSource(bad: ["id2"])
        let p = player(s)
        p.play([T(1), T(2)])
        await wait(10, "casi al final") { p.time > 3 }
        let calls = await s.calls
        XCTAssertEqual(calls, ["id1", "id2"])
        p.pause()
    }

    func testSessionIsRestoredPaused() async {
        let f = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        let p = player(FakeSource(), file: f)
        p.play([T(1), T(2)])
        await wait(10, "suena") { p.time > 1 }
        p.pause()
        let s = FakeSource()
        let q = player(s, file: f)
        XCTAssertEqual(q.current?.id, "id1")
        XCTAssertGreaterThan(q.time, 1)
        XCTAssertFalse(q.isPlaying)
        let calls = await s.calls
        XCTAssertEqual(calls, [])
        q.resume()
        await wait(5, "retoma") { q.isPlaying && q.time > 1 }
        q.pause()
    }
}

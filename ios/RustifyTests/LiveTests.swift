import AVFoundation
import XCTest
@testable import Rustify

/// Contra YouTube de verdad. Dependen de la red: YouTube suele bloquear los servidores,
/// así que un fallo aquí no implica un fallo en casa.
@MainActor
final class LiveTests: XCTestCase {
    func testSearchMusic() async throws {
        let r = try await YouTubeAPI.search("queen bohemian rhapsody", source: .music)
        print("LIVE música: \(r.count) \(r.prefix(3))")
        XCTAssertGreaterThan(r.count, 3)
        XCTAssertTrue(r.contains { $0.artist.contains("Queen") && ($0.duration ?? 0) > 300 })
    }

    func testSearchYouTube() async throws {
        let r = try await YouTubeAPI.search("queen bohemian rhapsody", source: .youtube)
        print("LIVE youtube: \(r.count) \(r.prefix(3))")
        XCTAssertGreaterThan(r.count, 3)
    }

    func testRadioAndLink() async throws {
        let one = try await YouTubeAPI.search("https://youtu.be/fJ9rUzIMcZQ", source: .music)
        print("LIVE enlace: \(one)")
        XCTAssertEqual(one.first?.id, "fJ9rUzIMcZQ")
        let r = try await YouTubeAPI.radio("fJ9rUzIMcZQ")
        print("LIVE radio: \(r.count) \(r.prefix(3))")
        XCTAssertGreaterThan(r.count, 5)
    }

    func testPlaylistOver100() async throws {
        // Lista pública de más de 100 canciones, para probar la paginación.
        let r = try await YouTubeAPI.search("https://www.youtube.com/playlist?list=PLFgquLnL59alCl_2TQvOiD5Vgm1hCaGSI", source: .music)
        print("LIVE lista: \(r.count) \(r.prefix(2))")
        XCTAssertGreaterThan(r.count, 100)
    }

    func testSuggestionsAndLyrics() async throws {
        let s = await YouTubeAPI.suggestions("daft pu")
        print("LIVE sugerencias: \(s)")
        XCTAssertFalse(s.isEmpty)
        let l = await Lyrics.fetch(Track(id: "fJ9rUzIMcZQ", title: "Bohemian Rhapsody", artist: "Queen", duration: 355))
        if case .synced(let lines) = l { print("LIVE letra: \(lines.count) líneas") } else { XCTFail("sin letra sincronizada") }
    }

    func testRealPlayback() async throws {
        let t = Track(id: "fJ9rUzIMcZQ", title: "Bohemian Rhapsody", artist: "Queen", duration: 355)
        do {
            let u = try await YouTubeSource.shared.url(for: t, fresh: true)
            let q = URLComponents(url: u, resolvingAgainstBaseURL: false)?.queryItems ?? []
            print("LIVE audio: itag \(q.first { $0.name == "itag" }?.value ?? "?") cliente \(q.first { $0.name == "c" }?.value ?? "?")")
            let d = try await AVURLAsset(url: u).load(.duration)
            print("LIVE duración según iOS: \(d.seconds)")
        } catch { print("LIVE audio falló: \(error)") }
        let p = Player(radio: { _ in [] })
        p.play([t])
        for _ in 0..<300 where p.time < 5 && !(p.error != nil && !p.isLoading) { try await Task.sleep(for: .milliseconds(100)) }
        print("LIVE reproducción: t=\(p.time) error=\(p.error ?? "ninguno")")
        XCTAssertGreaterThan(p.time, 4)
        p.seek(to: 200)
        for _ in 0..<150 where p.time < 202 { try await Task.sleep(for: .milliseconds(100)) }
        print("LIVE salto a 200: t=\(p.time)")
        XCTAssertGreaterThan(p.time, 201)
        p.pause()
    }

    func testRealDownload() async throws {
        let t = Track(id: "fJ9rUzIMcZQ", title: "Bohemian Rhapsody", artist: "Queen", duration: 355)
        Offline.remove(t.id)
        try await Offline.download(t, source: YouTubeSource.shared) { _ in }
        let f = try XCTUnwrap(Offline.file(t.id))
        let size = try FileManager.default.attributesOfItem(atPath: f.path)[.size] as? Int ?? 0
        print("LIVE descarga: \(size) bytes")
        Offline.remove(t.id)
        XCTAssertGreaterThan(size, 2_000_000)
    }
}

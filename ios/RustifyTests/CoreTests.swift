import XCTest
@testable import Rustify

func T(_ n: Int) -> Track { Track(id: "id\(n)", title: "t\(n)", artist: "a", duration: 4) }

final class QueueTests: XCTestCase {
    private func ids(_ q: PlayQueue) -> [String] { q.entries.map(\.track.id) }

    func testAdvanceAndRepeat() {
        var q = PlayQueue()
        q.replace(with: [T(1), T(2)], startAt: 0)
        XCTAssertEqual(q.advance(auto: true)?.track.id, "id2")
        XCTAssertNil(q.advance(auto: true))
        q.repeatMode = .all
        XCTAssertEqual(q.advance(auto: true)?.track.id, "id1")
        q.repeatMode = .one
        XCTAssertEqual(q.advance(auto: true)?.track.id, "id1")
        XCTAssertEqual(q.advance(auto: false)?.track.id, "id2", "el botón siguiente sí avanza")
    }

    func testShuffleKeepsCurrentAndRestoresOrder() {
        var q = PlayQueue()
        q.replace(with: (0..<20).map(T), startAt: 3)
        q.setShuffle(true)
        XCTAssertEqual(q.current?.track.id, "id3")
        XCTAssertEqual(Set(ids(q)), Set((0..<20).map { "id\($0)" }))
        q.setShuffle(false)
        XCTAssertEqual(ids(q), (0..<20).map { "id\($0)" })
    }

    func testShuffledReplacePlaysWholeList() {
        var q = PlayQueue()
        q.setShuffle(true)
        q.replace(with: (0..<10).map(T), startAt: 7)
        XCTAssertEqual(q.current?.track.id, "id7")
        XCTAssertEqual(q.upcoming.count, 9)
    }

    func testEditUpcoming() {
        var q = PlayQueue()
        q.replace(with: [T(1), T(2), T(3), T(4)], startAt: 0)
        q.insertNext(T(9))
        XCTAssertEqual(ids(q), ["id1", "id9", "id2", "id3", "id4"])
        q.moveUpcoming(from: IndexSet(integer: 0), to: 3)
        XCTAssertEqual(ids(q), ["id1", "id2", "id3", "id9", "id4"])
        q.removeUpcoming(id: q.current!.id)
        XCTAssertEqual(q.entries.count, 5, "la que suena no se quita")
    }
}

final class ParseTests: XCTestCase {
    private func json(_ s: String) -> Any { try! JSONSerialization.jsonObject(with: Data(s.utf8)) }

    func testMusicSearch() {
        let r = json(#"""
        {"a":[{"musicResponsiveListItemRenderer":{"playlistItemData":{"videoId":"abc"},"flexColumns":[
        {"musicResponsiveListItemFlexColumnRenderer":{"text":{"runs":[{"text":"Agenda"}]}}},
        {"musicResponsiveListItemFlexColumnRenderer":{"text":{"runs":[{"text":"Uno"},{"text":" y "},{"text":"Dos"},{"text":" • "},{"text":"Disco"},{"text":" • "},{"text":"3:05"}]}}}]}}]}
        """#)
        XCTAssertEqual(YouTubeAPI.parseMusicItems(r), [Track(id: "abc", title: "Agenda", artist: "Uno y Dos", duration: 185)])
    }

    func testVideosSkipLive() {
        let r = json(#"""
        [{"videoRenderer":{"videoId":"x","title":{"runs":[{"text":"T"}]},"ownerText":{"runs":[{"text":"C - Topic"}]},"lengthText":{"simpleText":"1:00:01"}}},
        {"videoRenderer":{"videoId":"live","title":{"runs":[{"text":"L"}]}}}]
        """#)
        XCTAssertEqual(YouTubeAPI.parseVideos(r), [Track(id: "x", title: "T", artist: "C", duration: 3601)])
    }

    func testLinks() {
        XCTAssertEqual(YouTubeAPI.parseLink("https://youtu.be/dQw4w9WgXcQ?si=1"), .video("dQw4w9WgXcQ"))
        XCTAssertEqual(YouTubeAPI.parseLink("https://www.youtube.com/watch?v=dQw4w9WgXcQ&list=PL1"), .playlist("PL1"))
        XCTAssertEqual(YouTubeAPI.parseLink("https://youtube.com/shorts/dQw4w9WgXcQ"), .video("dQw4w9WgXcQ"))
        XCTAssertNil(YouTubeAPI.parseLink("https://evilyoutube.com/watch?v=dQw4w9WgXcQ"))
        XCTAssertNil(YouTubeAPI.parseLink("queen bohemian"))
    }

    func testSuggestions() {
        let d = Data(#"["daft",["daft punk","daft","  "]]"#.utf8)
        XCTAssertEqual(YouTubeAPI.parseSuggestions(d, query: "Daft"), ["daft punk"])
        XCTAssertEqual(YouTubeAPI.parseSuggestions(Data("x".utf8), query: ""), [])
    }

    func testLyrics() {
        let l = Lyrics.parseLRC("[00:12.50] Hola\n[01:02.00]Adiós\n[00:00.00]")
        XCTAssertEqual(l.map(\.time), [0, 12.5, 62])
        let t = Track(id: "x", title: "Myke Towers - TE IMAGINO (Official Video)", artist: "MykeTowersVEVO", duration: nil)
        XCTAssertEqual(Lyrics.cleanTitle(t).0, "Myke Towers")
        XCTAssertEqual(Lyrics.cleanTitle(t).1, "TE IMAGINO")
    }

    func testExpiry() {
        let u = URL(string: "https://x.googlevideo.com/videoplayback?expire=2000000000&a=1")!
        XCTAssertEqual(YouTubeSource.expiry(u).timeIntervalSince1970, 1_999_999_400)
    }
}

@MainActor
final class LibraryTests: XCTestCase {
    private func temp() -> URL { FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString + ".json") }

    /// Formato exacto que escribe src/store.rs en Windows.
    func testImportFromPC() throws {
        let f = temp()
        let l = Library(file: f)
        let pc = Data(#"{"discord_client_id":"","volume":70.0,"repeat":"Off","liked":[{"id":"a","title":"A","artist":"X","duration":null}],"playlists":[{"name":"Rock","tracks":[{"id":"b","title":"B","artist":"Y","duration":12.0}]}]}"#.utf8)
        XCTAssertTrue(try l.importPC(pc) == (1, 1))
        XCTAssertTrue(try l.importPC(pc) == (0, 0), "importar dos veces no duplica")
        XCTAssertEqual(Library(file: f).data.playlists.first?.tracks.first?.title, "B", "se guarda en disco")
        XCTAssertThrowsError(try l.importPC(Data("{}".utf8)))
    }

    func testDamagedFileIsKept() throws {
        let f = temp()
        try Data("basura".utf8).write(to: f)
        let l = Library(file: f)
        XCTAssertNotNil(l.message)
        let bad = f.deletingPathExtension().appendingPathExtension("dañado.json")
        XCTAssertEqual(try String(contentsOf: bad, encoding: .utf8), "basura")
    }
}

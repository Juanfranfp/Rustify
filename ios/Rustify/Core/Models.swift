import Foundation

/// Mismo formato que `Track` en src/yt.rs, para que data.json del PC se pueda importar tal cual.
struct Track: Codable, Hashable, Identifiable, Sendable {
    var id: String
    var title: String
    var artist: String
    var duration: Double?

    var url: URL { URL(string: "https://www.youtube.com/watch?v=\(id)")! }
}

struct Playlist: Codable, Identifiable, Hashable {
    var id = UUID()
    var name: String
    var tracks: [Track]

    init(name: String, tracks: [Track] = []) {
        self.name = name
        self.tracks = tracks
    }

    enum CodingKeys: String, CodingKey { case id, name, tracks }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decodeIfPresent(UUID.self, forKey: .id) ?? UUID() // el PC no guarda id
        name = try c.decode(String.self, forKey: .name)
        tracks = try c.decode([Track].self, forKey: .tracks)
    }
}

enum RepeatMode: String, Codable, CaseIterable {
    case off, all, one
    var next: RepeatMode { self == .off ? .all : self == .all ? .one : .off }
}

func formatTime(_ secs: Double?) -> String {
    guard let secs, secs.isFinite, secs >= 0 else { return "--:--" }
    let s = Int(secs)
    return s >= 3600
        ? String(format: "%d:%02d:%02d", s / 3600, s / 60 % 60, s % 60)
        : String(format: "%d:%02d", s / 60, s % 60)
}

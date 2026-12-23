import Foundation

/// Letras de LRCLIB. Misma lógica que src/lyrics.rs.
enum Lyrics: Equatable {
    struct Line: Equatable { let time: Double; let text: String }
    case synced([Line]), plain(String), none

    static func fetch(_ t: Track) async -> Lyrics {
        let (artist, title) = cleanTitle(t)
        var found = await get([.init(name: "track_name", value: title), .init(name: "artist_name", value: artist)])
        if found.isEmpty { found = await get([.init(name: "q", value: "\(artist) \(title)")]) }
        return pick(found, duration: t.duration ?? 0)
    }

    struct Candidate: Decodable {
        var duration: Double?
        var instrumental: Bool?
        var syncedLyrics: String?
        var plainLyrics: String?
    }

    private static func get(_ q: [URLQueryItem]) async -> [Candidate] {
        var c = URLComponents(string: "https://lrclib.net/api/search")!
        c.queryItems = q
        var req = URLRequest(url: c.url!)
        req.setValue("Rustify iOS", forHTTPHeaderField: "User-Agent")
        guard let (d, _) = try? await URLSession.shared.data(for: req) else { return [] }
        return (try? JSONDecoder().decode([Candidate].self, from: d)) ?? []
    }

    /// La más parecida en duración, priorizando las sincronizadas.
    static func pick(_ list: [Candidate], duration: Double) -> Lyrics {
        func key(_ c: Candidate) -> (Int, Int, Double) {
            let d = abs((c.duration ?? 0) - duration)
            return (duration > 0 && d > 8 ? 1 : 0, (c.syncedLyrics ?? "").isEmpty ? 1 : 0, d)
        }
        guard let best = list.filter({ $0.instrumental != true }).min(by: { key($0) < key($1) }) else { return .none }
        let lines = parseLRC(best.syncedLyrics ?? "")
        if !lines.isEmpty { return .synced(lines) }
        if let p = best.plainLyrics, !p.isEmpty { return .plain(p) }
        return .none
    }

    static func parseLRC(_ s: String) -> [Line] {
        var out: [Line] = []
        for raw in s.split(whereSeparator: \.isNewline) {
            var rest = raw.trimmingCharacters(in: .whitespaces)
            var times: [Double] = []
            while rest.hasPrefix("["), let end = rest.firstIndex(of: "]") {
                let p = rest[rest.index(after: rest.startIndex)..<end].split(separator: ":")
                if p.count == 2, let m = Double(p[0]), let sec = Double(p[1]) { times.append(m * 60 + sec) }
                rest = rest[rest.index(after: end)...].trimmingCharacters(in: .whitespaces)
            }
            out += times.map { Line(time: $0, text: rest) }
        }
        return out.sorted { $0.time < $1.time }
    }

    /// "Artista - Canción (Official Video)" -> ("Artista", "Canción")
    static func cleanTitle(_ t: Track) -> (String, String) {
        let junk = "official|video|audio|lyric|letra|visualizer|oficial|hd|4k|mv|remaster"
        var title = t.title.replacingOccurrences(of: "[(\\[][^)\\]]*(\(junk))[^)\\]]*[)\\]]", with: "",
                                                 options: [.regularExpression, .caseInsensitive])
        var artist = t.artist.replacingOccurrences(of: " - Topic", with: "").replacingOccurrences(of: "VEVO", with: "")
        if let r = title.range(of: " - ") ?? title.range(of: " – ") {
            artist = String(title[..<r.lowerBound])
            title = String(title[r.upperBound...])
        }
        for mark in [" ft.", " feat."] { title = title.components(separatedBy: mark)[0] }
        return (artist.trimmingCharacters(in: .whitespaces), title.trimmingCharacters(in: .whitespaces))
    }
}

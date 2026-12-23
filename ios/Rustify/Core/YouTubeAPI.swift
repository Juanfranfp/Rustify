import Foundation

struct AppError: LocalizedError {
    let message: String
    init(_ m: String) { message = m }
    var errorDescription: String? { message }
}

enum SearchSource: String, CaseIterable { case music, youtube }

/// Búsqueda, listas, radio y sugerencias. Equivale a src/yt.rs y src/suggest.rs, pero hablando
/// directamente con la API web de YouTube, porque iOS no permite ejecutar yt-dlp.
enum YouTubeAPI {
    // MARK: Red

    private static func post(_ endpoint: String, music: Bool, body: [String: Any]) async throws -> Any {
        let host = music ? "music.youtube.com" : "www.youtube.com"
        let version = music ? "1.20260701.01.00" : "2.20260708.00.00"
        var req = URLRequest(url: URL(string: "https://\(host)/youtubei/v1/\(endpoint)?prettyPrint=false")!)
        req.httpMethod = "POST"
        req.timeoutInterval = 20
        req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        req.setValue("https://\(host)", forHTTPHeaderField: "Origin")
        req.setValue("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.5 Safari/605.1.15", forHTTPHeaderField: "User-Agent")
        var full = body
        full["context"] = ["client": ["clientName": music ? "WEB_REMIX" : "WEB", "clientVersion": version, "hl": "es", "gl": "ES"]]
        req.httpBody = try JSONSerialization.data(withJSONObject: full)
        let (data, resp) = try await URLSession.shared.data(for: req)
        let code = (resp as? HTTPURLResponse)?.statusCode ?? 0
        if code == 429 { throw AppError("YouTube está limitando las peticiones. Espera unos minutos.") }
        guard code == 200 else { throw AppError("YouTube respondió con el error \(code).") }
        return try JSONSerialization.jsonObject(with: data)
    }

    static func search(_ query: String, source: SearchSource) async throws -> [Track] {
        if let link = parseLink(query) { return try await open(link) }
        if source == .music {
            // Este parámetro es el filtro «Canciones» de YouTube Music.
            let r = try? await post("search", music: true, body: ["query": query, "params": "EgWKAQIIAWoMEA4QChADEAQQCRAF"])
            if let r, case let list = parseMusicItems(r), !list.isEmpty { return list }
        }
        let r = try await post("search", music: false, body: ["query": query, "params": "EgIQAQ=="])
        return parseVideos(r)
    }

    /// «Mix» automático de YouTube Music a partir de una canción.
    static func radio(_ id: String) async throws -> [Track] {
        let r = try await post("next", music: true, body: ["videoId": id, "playlistId": "RDAMVM\(id)", "isAudioOnly": true])
        return parsePanel(r).filter { $0.id != id && ($0.duration ?? 0) <= 900 }
    }

    static func open(_ link: Link) async throws -> [Track] {
        switch link {
        case .video(let id):
            let r = try await post("next", music: true, body: ["videoId": id])
            if let t = parsePanel(r).first(where: { $0.id == id }) { return [t] }
            throw AppError("No he encontrado ese vídeo.")
        case .playlist(let id):
            if id.hasPrefix("RD") {
                return parsePanel(try await post("next", music: true, body: ["playlistId": id]))
            }
            var page = try await post("browse", music: true, body: ["browseId": "VL\(id)"])
            let shelf: Any = collect(page, "musicPlaylistShelfRenderer").first ?? page
            var list = parseMusicItems(shelf)
            var token = continuation(shelf)
            while let t = token, list.count < 200 {
                page = try await post("browse", music: true, body: ["continuation": t])
                let more = parseMusicItems(page)
                if more.isEmpty { break }
                list += more
                token = continuation(page)
            }
            if list.isEmpty { throw AppError("No he encontrado canciones en esa lista. ¿Es privada?") }
            return Array(list.prefix(200))
        }
    }

    static func suggestions(_ q: String) async -> [String] {
        var c = URLComponents(string: "https://suggestqueries.google.com/complete/search")!
        c.queryItems = [.init(name: "client", value: "firefox"), .init(name: "ds", value: "yt"),
                        .init(name: "hl", value: "es"), .init(name: "ie", value: "utf-8"),
                        .init(name: "oe", value: "utf-8"), .init(name: "q", value: q)]
        guard let (data, _) = try? await URLSession.shared.data(from: c.url!) else { return [] }
        return parseSuggestions(data, query: q)
    }

    // MARK: Enlaces

    enum Link: Equatable { case video(String), playlist(String) }

    static func parseLink(_ text: String) -> Link? {
        let t = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !t.contains(" "), let c = URLComponents(string: t), c.scheme == "https" || c.scheme == "http",
              let host = c.host?.lowercased(),
              host == "youtu.be" || host == "youtube.com" || host.hasSuffix(".youtube.com") else { return nil }
        let q = Dictionary((c.queryItems ?? []).map { ($0.name, $0.value ?? "") }, uniquingKeysWith: { a, _ in a })
        if let l = q["list"], !l.isEmpty { return .playlist(l) }
        let parts = c.path.split(separator: "/").map(String.init)
        let id = host == "youtu.be" ? parts.first
            : ["shorts", "live", "embed"].contains(parts.first ?? "") ? parts.dropFirst().first : q["v"]
        return id.flatMap { $0.count == 11 ? .video($0) : nil }
    }

    // MARK: Lectura de respuestas (búsqueda recursiva: aguanta cambios de envoltorio)

    static func collect(_ node: Any, _ key: String) -> [[String: Any]] {
        if let d = node as? [String: Any] {
            if let hit = d[key] as? [String: Any] { return [hit] }
            return d.keys.sorted().flatMap { collect(d[$0]!, key) }
        }
        return (node as? [Any])?.flatMap { collect($0, key) } ?? []
    }

    private static func runs(_ node: Any?) -> [[String: Any]] {
        guard let d = node as? [String: Any] else { return [] }
        if let r = d["runs"] as? [[String: Any]] { return r }
        return (d["simpleText"] as? String).map { [["text": $0]] } ?? []
    }

    private static func text(_ node: Any?) -> String {
        runs(node).compactMap { $0["text"] as? String }.joined()
    }

    static func seconds(_ s: String) -> Double? {
        let p = s.trimmingCharacters(in: .whitespaces).split(separator: ":", omittingEmptySubsequences: false).map { Int($0) }
        guard (2...3).contains(p.count), !p.contains(nil) else { return nil }
        return Double(p.reduce(0) { $0 * 60 + $1! })
    }

    /// Autor de una línea tipo «Artista A y Artista B • Álbum • 3:45».
    private static func artist(_ runs: [[String: Any]]) -> String {
        let groups = runs.compactMap { $0["text"] as? String }.joined().components(separatedBy: " • ")
        let kinds: Set = ["Canción", "Vídeo", "Video", "Song", "Episodio"]
        return (groups.first { !kinds.contains($0) && seconds($0) == nil } ?? "").replacingOccurrences(of: " - Topic", with: "")
    }

    static func parseMusicItems(_ root: Any) -> [Track] {
        collect(root, "musicResponsiveListItemRenderer").compactMap { r in
            let cols = (r["flexColumns"] as? [Any] ?? []).flatMap { collect($0, "musicResponsiveListItemFlexColumnRenderer") }
            let fixed = (r["fixedColumns"] as? [Any] ?? []).flatMap { collect($0, "musicResponsiveListItemFixedColumnRenderer") }
            guard let id = (r["playlistItemData"] as? [String: Any])?["videoId"] as? String
                    ?? collect(r, "watchEndpoint").first?["videoId"] as? String,
                  let first = cols.first else { return nil }
            let title = text(first["text"])
            guard !title.isEmpty else { return nil }
            let sub = cols.dropFirst().flatMap { runs($0["text"]) }
            let all = (sub + fixed.flatMap { runs($0["text"]) }).compactMap { $0["text"] as? String }
            return Track(id: id, title: title, artist: artist(cols.count > 1 ? runs(cols[1]["text"]) : []),
                         duration: all.lazy.compactMap(seconds).last)
        }
    }

    static func parseVideos(_ root: Any) -> [Track] {
        collect(root, "videoRenderer").compactMap { r in
            guard let id = r["videoId"] as? String, let d = seconds(text(r["lengthText"])) else { return nil } // sin duración = directo
            return Track(id: id, title: text(r["title"]), artist: artist(runs(r["ownerText"])), duration: d)
        }
    }

    static func parsePanel(_ root: Any) -> [Track] {
        collect(root, "playlistPanelVideoRenderer").compactMap { r in
            guard let id = r["videoId"] as? String else { return nil }
            return Track(id: id, title: text(r["title"]), artist: artist(runs(r["longBylineText"])),
                         duration: seconds(text(r["lengthText"])))
        }
    }

    static func continuation(_ root: Any) -> String? {
        for r in collect(root, "continuationItemRenderer") {
            if let t = collect(r, "continuationCommand").first?["token"] as? String { return t }
        }
        return collect(root, "nextContinuationData").first?["continuation"] as? String
    }

    static func parseSuggestions(_ data: Data, query: String) -> [String] {
        guard let a = try? JSONSerialization.jsonObject(with: data) as? [Any], a.count > 1, let l = a[1] as? [String] else { return [] }
        let q = query.trimmingCharacters(in: .whitespaces).lowercased()
        return Array(l.map { $0.trimmingCharacters(in: .whitespaces) }.filter { !$0.isEmpty && $0.lowercased() != q }.prefix(7))
    }
}

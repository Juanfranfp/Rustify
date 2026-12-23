import Foundation
import YouTubeKit

/// De dónde sale el audio de una canción. Es un protocolo para probar el reproductor sin YouTube.
protocol AudioSource: Sendable {
    /// `fresh`: descarta la URL guardada (caducada o rechazada) y pide otra.
    func url(for track: Track, fresh: Bool) async throws -> URL
}

/// Audio directo de YouTube, extraído en el propio iPhone con YouTubeKit.
actor YouTubeSource: AudioSource {
    static let shared = YouTubeSource()

    private var cache: [String: (url: URL, until: Date)] = [:]
    private var running: [String: Task<(URL, Date), Error>] = [:]

    func url(for track: Track, fresh: Bool) async throws -> URL {
        if let f = Offline.file(track.id) { return f }
        if fresh { cache[track.id] = nil }
        if let c = cache[track.id], c.until > Date() { return c.url }
        let job = running[track.id] ?? Task { try await Self.extract(track.id) }
        running[track.id] = job
        defer { running[track.id] = nil }
        let (url, until) = try await job.value
        cache[track.id] = (url, until)
        return url
    }

    private static func extract(_ id: String) async throws -> (URL, Date) {
        let methods: [YouTube.ExtractionMethod] =
            UserDefaults.standard.bool(forKey: "remoteFallback") ? [.local, .remote] : [.local]
        let streams: [YouTubeKit.Stream]
        do {
            streams = try await YouTube(videoID: id, methods: methods).streams
        } catch let e as YouTubeKitError {
            throw AppError(message(e))
        }
        // AAC en m4a: es lo que el iPhone reproduce por hardware. Si no hay, vídeo con audio.
        let playable = streams.filter { $0.includesAudioTrack && $0.isNativelyPlayable }
        let best = playable.filter { !$0.includesVideoTrack && $0.fileExtension == .m4a }
            .max { ($0.averageBitrate ?? $0.bitrate ?? 0) < ($1.averageBitrate ?? $1.bitrate ?? 0) }
            ?? playable.filter { $0.includesVideoTrack }.min { ($0.bitrate ?? .max) < ($1.bitrate ?? .max) }
        guard let best else { throw AppError("YouTube no ha dado audio para esta canción.") }
        try await best.waitUntilAvailable()
        return (best.url, expiry(best.url))
    }

    static func expiry(_ url: URL) -> Date {
        let v = URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems?.first { $0.name == "expire" }?.value
        let limit = v.flatMap(Double.init).map { Date(timeIntervalSince1970: $0) } ?? Date().addingTimeInterval(3600)
        return limit.addingTimeInterval(-600)
    }

    private static func message(_ e: YouTubeKitError) -> String {
        switch e {
        case .videoAgeRestricted: return "YouTube pide iniciar sesión para esta canción."
        case .videoPrivate: return "El vídeo es privado."
        case .membersOnly: return "Solo para miembros del canal."
        case .videoRegionBlocked: return "No disponible en tu país."
        case .videoUnavailable, .recordingUnavailable: return "El vídeo ya no está disponible."
        default: return "YouTube no ha dado el audio (\(e.rawValue))."
        }
    }
}

/// Canciones descargadas para escuchar sin conexión.
enum Offline {
    static let dir: URL = {
        var d = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0].appendingPathComponent("offline")
        try? FileManager.default.createDirectory(at: d, withIntermediateDirectories: true)
        var v = URLResourceValues()
        v.isExcludedFromBackup = true
        try? d.setResourceValues(v)
        return d
    }()

    static func file(_ id: String) -> URL? {
        ["m4a", "mp4"].map { dir.appendingPathComponent("\(id).\($0)") }.first { FileManager.default.fileExists(atPath: $0.path) }
    }

    static func remove(_ id: String) {
        if let f = file(id) { try? FileManager.default.removeItem(at: f) }
    }

    /// Descarga por trozos: YouTube frena mucho las descargas de una sola pieza.
    static func download(_ track: Track, source: AudioSource, progress: @escaping @Sendable (Double) -> Void) async throws {
        let url = try await source.url(for: track, fresh: false)
        let ext = url.absoluteString.contains("mime=video") ? "mp4" : "m4a"
        let tmp = dir.appendingPathComponent("\(track.id).part")
        FileManager.default.createFile(atPath: tmp.path, contents: nil)
        let out = try FileHandle(forWritingTo: tmp)
        defer {
            try? out.close()
            try? FileManager.default.removeItem(at: tmp)
        }
        let chunk = 1 << 20
        var done = 0
        var total = Int.max
        while done < total {
            try Task.checkCancellation()
            var req = URLRequest(url: url)
            req.setValue("bytes=\(done)-\(done + chunk - 1)", forHTTPHeaderField: "Range")
            let (data, resp) = try await URLSession.shared.data(for: req)
            guard let http = resp as? HTTPURLResponse, http.statusCode == 206 || http.statusCode == 200, !data.isEmpty else {
                throw AppError("La descarga ha fallado (\((resp as? HTTPURLResponse)?.statusCode ?? 0)).")
            }
            try out.write(contentsOf: data)
            done += data.count
            if http.statusCode == 200 {
                total = done
            } else if let t = http.value(forHTTPHeaderField: "Content-Range")?.split(separator: "/").last.flatMap({ Int($0) }) {
                total = t
            } else {
                throw AppError("La descarga ha fallado (respuesta sin tamaño).")
            }
            progress(Double(done) / Double(max(total, 1)))
        }
        let final = dir.appendingPathComponent("\(track.id).\(ext)")
        try? FileManager.default.removeItem(at: final)
        try FileManager.default.moveItem(at: tmp, to: final)
    }
}

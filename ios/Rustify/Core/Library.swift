import Foundation
import Observation

/// Playlists, me gusta, historial y descargas. Se guarda en Application Support/library.json.
@MainActor @Observable
final class Library {
    struct Data: Codable {
        var liked: [Track] = []
        var playlists: [Playlist] = []
        var history: [Track] = []
        var downloads: [Track] = []
    }

    private(set) var data = Data()
    private(set) var progress: [String: Double] = [:]
    var message: String?

    private let file: URL
    private let source: AudioSource

    init(file: URL? = nil, source: AudioSource = YouTubeSource.shared) {
        self.source = source
        let base = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
        try? FileManager.default.createDirectory(at: base, withIntermediateDirectories: true)
        self.file = file ?? base.appendingPathComponent("library.json")
        guard let raw = try? Foundation.Data(contentsOf: self.file) else { return }
        if let d = try? JSONDecoder().decode(Data.self, from: raw) {
            data = d
        } else {
            // Dañado: se aparta en vez de sobrescribirlo.
            let bad = self.file.deletingPathExtension().appendingPathExtension("dañado.json")
            try? FileManager.default.removeItem(at: bad)
            try? FileManager.default.moveItem(at: self.file, to: bad)
            message = "La biblioteca estaba dañada. He guardado el archivo aparte y empiezo una nueva."
        }
    }

    private func save() {
        do { try JSONEncoder().encode(data).write(to: file, options: .atomic) }
        catch { message = "No se ha podido guardar la biblioteca: \(error.localizedDescription)" }
    }

    func isLiked(_ t: Track) -> Bool { data.liked.contains { $0.id == t.id } }

    func toggleLike(_ t: Track) {
        if isLiked(t) { data.liked.removeAll { $0.id == t.id } } else { data.liked.insert(t, at: 0) }
        save()
    }

    func addPlaylist(_ name: String, tracks: [Track] = []) {
        data.playlists.append(Playlist(name: name, tracks: tracks))
        save()
    }

    func removePlaylist(_ id: UUID) { data.playlists.removeAll { $0.id == id }; save() }

    func rename(_ id: UUID, to name: String) {
        guard let i = data.playlists.firstIndex(where: { $0.id == id }) else { return }
        data.playlists[i].name = name
        save()
    }

    func add(_ t: Track, to id: UUID) {
        guard let i = data.playlists.firstIndex(where: { $0.id == id }),
              !data.playlists[i].tracks.contains(where: { $0.id == t.id }) else { return }
        data.playlists[i].tracks.append(t)
        save()
    }

    func remove(at offsets: IndexSet, from id: UUID) {
        guard let i = data.playlists.firstIndex(where: { $0.id == id }) else { return }
        for k in offsets.reversed() { data.playlists[i].tracks.remove(at: k) }
        save()
    }

    func played(_ t: Track) {
        data.history.removeAll { $0.id == t.id }
        data.history.insert(t, at: 0)
        data.history = Array(data.history.prefix(200))
        save()
    }

    // MARK: Descargas

    func isDownloaded(_ t: Track) -> Bool { data.downloads.contains { $0.id == t.id } }

    func download(_ t: Track) {
        guard progress[t.id] == nil, !isDownloaded(t) else { return }
        progress[t.id] = 0
        Task {
            do {
                try await Offline.download(t, source: source) { p in Task { @MainActor in if self.progress[t.id] != nil { self.progress[t.id] = p } } }
                data.downloads.insert(t, at: 0)
                save()
            } catch {
                message = "No se ha descargado «\(t.title)»: \(error.localizedDescription)"
            }
            progress[t.id] = nil
        }
    }

    func removeDownload(_ t: Track) {
        Offline.remove(t.id)
        data.downloads.removeAll { $0.id == t.id }
        save()
    }

    // MARK: Importar del PC

    private struct PCData: Decodable { var liked: [Track]?; var playlists: [Playlist]? }

    /// Lee data.json de Rustify para Windows. Suma, nunca borra. Devuelve (playlists, me gusta) añadidos.
    @discardableResult
    func importPC(_ raw: Foundation.Data) throws -> (Int, Int) {
        guard let pc = try? JSONDecoder().decode(PCData.self, from: raw), pc.liked != nil || pc.playlists != nil else {
            throw AppError("Ese archivo no es el data.json de Rustify.")
        }
        var lists = 0
        for p in pc.playlists ?? [] {
            if let i = data.playlists.firstIndex(where: { $0.name == p.name }) {
                let have = Set(data.playlists[i].tracks.map(\.id))
                data.playlists[i].tracks += p.tracks.filter { !have.contains($0.id) }
            } else {
                data.playlists.append(Playlist(name: p.name, tracks: p.tracks))
                lists += 1
            }
        }
        let have = Set(data.liked.map(\.id))
        let new = (pc.liked ?? []).filter { !have.contains($0.id) }
        data.liked += new
        save()
        return (lists, new.count)
    }
}

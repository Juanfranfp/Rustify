import SwiftUI

struct LibraryView: View {
    @Environment(Library.self) private var library
    @State private var creating = false
    @State private var name = ""

    var body: some View {
        NavigationStack {
            List {
                NavigationLink { TrackList(title: "Me gusta", tracks: library.data.liked) } label: { row("Me gusta", "heart.fill", library.data.liked.count) }
                NavigationLink { TrackList(title: "Descargas", tracks: library.data.downloads) } label: { row("Descargas", "arrow.down.circle.fill", library.data.downloads.count) }
                NavigationLink { TrackList(title: "Historial", tracks: library.data.history) } label: { row("Historial", "clock.fill", library.data.history.count) }
                Section("Playlists") {
                    if library.data.playlists.isEmpty {
                        Text("Crea una con el botón +, o trae las del PC desde Ajustes.").foregroundStyle(.secondary)
                    }
                    ForEach(library.data.playlists) { p in
                        NavigationLink { PlaylistView(id: p.id) } label: {
                            HStack(spacing: 12) {
                                Cover(id: p.tracks.first?.id ?? "").frame(width: 46, height: 46)
                                VStack(alignment: .leading) {
                                    Text(p.name).lineLimit(1)
                                    Text(count(p.tracks.count)).font(.subheadline).foregroundStyle(.secondary)
                                }
                            }
                        }
                    }
                }
            }
            .navigationTitle("Biblioteca")
            .toolbar { Button("Nueva playlist", systemImage: "plus") { creating = true } }
            .alert("Nueva playlist", isPresented: $creating) {
                TextField("Nombre", text: $name)
                Button("Crear") { if !name.isEmpty { library.addPlaylist(name) }; name = "" }
                Button("Cancelar", role: .cancel) { name = "" }
            }
        }
    }

    private func row(_ t: String, _ icon: String, _ n: Int) -> some View {
        Label(t, systemImage: icon).badge(n)
    }
}

func count(_ n: Int) -> String { n == 1 ? "1 canción" : "\(n) canciones" }

/// Botones de reproducir y aleatorio que encabezan cualquier lista.
private struct PlayAll: View {
    @Environment(Player.self) private var player
    let tracks: [Track]

    var body: some View {
        HStack(spacing: 12) {
            Button { player.setShuffle(false); player.play(tracks) } label: {
                Label("Reproducir", systemImage: "play.fill").frame(maxWidth: .infinity)
            }
            .buttonStyle(.borderedProminent)
            Button { player.setShuffle(true); player.play(tracks, at: .random(in: tracks.indices)) } label: {
                Label("Aleatorio", systemImage: "shuffle").frame(maxWidth: .infinity)
            }
            .buttonStyle(.bordered)
        }
        .controlSize(.large)
        .listRowSeparator(.hidden).listRowBackground(Color.clear)
    }
}

struct TrackList: View {
    @Environment(Player.self) private var player
    let title: String
    let tracks: [Track]

    var body: some View {
        List {
            if tracks.isEmpty {
                ContentUnavailableView("Aún no hay nada aquí", systemImage: "music.note").listRowBackground(Color.clear)
            } else {
                PlayAll(tracks: tracks)
                ForEach(Array(tracks.enumerated()), id: \.offset) { i, t in TrackRow(track: t) { player.play(tracks, at: i) } }
            }
        }
        .listStyle(.plain)
        .navigationTitle(title)
    }
}

struct PlaylistView: View {
    @Environment(Player.self) private var player
    @Environment(Library.self) private var library
    @Environment(\.dismiss) private var dismiss
    let id: UUID
    @State private var renaming = false
    @State private var deleting = false
    @State private var name = ""

    var body: some View {
        if let p = library.data.playlists.first(where: { $0.id == id }) {
            List {
                if p.tracks.isEmpty {
                    ContentUnavailableView("Playlist vacía", systemImage: "music.note.list",
                                           description: Text("Añade canciones desde el menú ··· de cualquier canción."))
                        .listRowBackground(Color.clear)
                } else {
                    PlayAll(tracks: p.tracks)
                    ForEach(Array(p.tracks.enumerated()), id: \.offset) { i, t in TrackRow(track: t) { player.play(p.tracks, at: i) } }
                        .onDelete { library.remove(at: $0, from: id) }
                }
            }
            .listStyle(.plain)
            .navigationTitle(p.name)
            .toolbar {
                Menu("Opciones", systemImage: "ellipsis") {
                    Button("Descargar todo", systemImage: "arrow.down.circle") { p.tracks.forEach { library.download($0) } }
                    Button("Cambiar nombre", systemImage: "pencil") { name = p.name; renaming = true }
                    Button("Eliminar playlist", systemImage: "trash", role: .destructive) { deleting = true }
                }
            }
            .alert("Cambiar nombre", isPresented: $renaming) {
                TextField("Nombre", text: $name)
                Button("Guardar") { if !name.isEmpty { library.rename(id, to: name) } }
                Button("Cancelar", role: .cancel) {}
            }
            .confirmationDialog("¿Eliminar «\(p.name)»?", isPresented: $deleting, titleVisibility: .visible) {
                Button("Eliminar", role: .destructive) { dismiss(); library.removePlaylist(id) }
            }
        }
    }
}

import SwiftUI

struct RootView: View {
    @Environment(Player.self) private var player
    @Environment(Library.self) private var library
    @State private var showPlayer = false

    var body: some View {
        @Bindable var library = library
        tabs
            .sheet(isPresented: $showPlayer) { NowPlayingView() }
            .alert("Rustify", isPresented: Binding(get: { library.message != nil }, set: { if !$0 { library.message = nil } })) {
                Button("Vale") {}
            } message: { Text(library.message ?? "") }
    }

    @ViewBuilder private var tabs: some View {
        if #available(iOS 26.0, *) {
            // Con iOS 26 la barra y el mini-reproductor usan el Liquid Glass del sistema.
            if player.current != nil {
                content(inset: false).tabViewBottomAccessory { MiniPlayer { showPlayer = true } }
            } else {
                content(inset: false)
            }
        } else {
            content(inset: true)
        }
    }

    private func content(inset: Bool) -> some View {
        TabView {
            SearchView().modifier(MiniInset(on: inset) { showPlayer = true })
                .tabItem { Label("Buscar", systemImage: "magnifyingglass") }
            LibraryView().modifier(MiniInset(on: inset) { showPlayer = true })
                .tabItem { Label("Biblioteca", systemImage: "square.stack") }
            SettingsView().modifier(MiniInset(on: inset) { showPlayer = true })
                .tabItem { Label("Ajustes", systemImage: "gearshape") }
        }
    }
}

private struct MiniInset: ViewModifier {
    @Environment(Player.self) private var player
    let on: Bool
    let open: () -> Void
    func body(content: Content) -> some View {
        content.safeAreaInset(edge: .bottom) {
            if on, player.current != nil {
                MiniPlayer(open: open)
                    .padding(.vertical, 8)
                    .background(.ultraThinMaterial, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
                    .padding(.horizontal, 10).padding(.bottom, 6)
            }
        }
    }
}

struct MiniPlayer: View {
    @Environment(Player.self) private var player
    let open: () -> Void

    var body: some View {
        if let t = player.current {
            HStack(spacing: 10) {
                Button(action: open) {
                    HStack(spacing: 10) {
                        Cover(id: t.id, radius: 6).frame(width: 34, height: 34)
                        VStack(alignment: .leading, spacing: 1) {
                            Text(t.title).font(.subheadline.weight(.semibold)).lineLimit(1)
                            Text(player.error ?? t.artist).font(.caption).lineLimit(1)
                                .foregroundStyle(player.error == nil ? AnyShapeStyle(.secondary) : AnyShapeStyle(.orange))
                        }
                        Spacer(minLength: 0)
                    }
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Abrir reproductor: \(t.title), \(t.artist)")
                .accessibilityIdentifier("mini")
                PlayButton(size: 20).frame(width: 44, height: 44)
                Button { player.next() } label: { Image(systemName: "forward.fill").frame(width: 44, height: 44) }
                    .buttonStyle(.plain).accessibilityLabel("Siguiente")
            }
            .padding(.horizontal, 12)
        }
    }
}

struct PlayButton: View {
    @Environment(Player.self) private var player
    var size: CGFloat

    var body: some View {
        Button { player.toggle() } label: {
            if player.isLoading {
                ProgressView()
            } else {
                Image(systemName: player.isPlaying ? "pause.fill" : "play.fill").font(.system(size: size))
                    .contentTransition(.symbolEffect(.replace))
            }
        }
        .buttonStyle(.plain)
        .accessibilityLabel(player.isPlaying ? "Pausa" : "Reproducir")
        .accessibilityIdentifier("playpause")
    }
}

/// Fila de canción con su menú. Toda la app usa esta.
struct TrackRow: View {
    @Environment(Player.self) private var player
    @Environment(Library.self) private var library
    let track: Track
    let play: () -> Void
    @State private var newList = false
    @State private var name = ""

    var body: some View {
        HStack(spacing: 12) {
            Button(action: play) {
                HStack(spacing: 12) {
                    Cover(id: track.id, radius: 6).frame(width: 46, height: 46)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(track.title).lineLimit(1)
                            .foregroundStyle(player.current?.id == track.id ? AnyShapeStyle(.tint) : AnyShapeStyle(.primary))
                        HStack(spacing: 4) {
                            if library.isDownloaded(track) {
                                Image(systemName: "arrow.down.circle.fill").font(.caption2).accessibilityLabel("Descargada")
                            }
                            Text(track.artist).lineLimit(1)
                        }
                        .font(.subheadline).foregroundStyle(.secondary)
                    }
                    Spacer(minLength: 0)
                    if let p = library.progress[track.id] {
                        ProgressView(value: p).progressViewStyle(.circular).accessibilityLabel("Descargando")
                    } else {
                        Text(formatTime(track.duration)).font(.caption.monospacedDigit()).foregroundStyle(.secondary)
                    }
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            Menu { menu } label: {
                Image(systemName: "ellipsis").frame(width: 32, height: 44).contentShape(Rectangle())
            }
            .foregroundStyle(.secondary)
            .accessibilityLabel("Más opciones de \(track.title)")
        }
        .listRowBackground(Color.clear)
        .alert("Nueva playlist", isPresented: $newList) {
            TextField("Nombre", text: $name)
            Button("Crear") { if !name.isEmpty { library.addPlaylist(name, tracks: [track]) }; name = "" }
            Button("Cancelar", role: .cancel) { name = "" }
        }
    }

    @ViewBuilder private var menu: some View {
        Button("Reproducir a continuación", systemImage: "text.insert") { player.playNext(track) }
        Button("Añadir a la cola", systemImage: "text.append") { player.enqueue(track) }
        Button(library.isLiked(track) ? "Quitar me gusta" : "Me gusta", systemImage: library.isLiked(track) ? "heart.slash" : "heart") { library.toggleLike(track) }
        Menu("Añadir a playlist", systemImage: "plus") {
            ForEach(library.data.playlists) { p in Button(p.name) { library.add(track, to: p.id) } }
            Button("Nueva playlist…", systemImage: "plus") { newList = true }
        }
        if library.isDownloaded(track) {
            Button("Borrar descarga", systemImage: "trash", role: .destructive) { library.removeDownload(track) }
        } else {
            Button("Descargar", systemImage: "arrow.down.circle") { library.download(track) }
        }
        ShareLink(item: track.url)
    }
}

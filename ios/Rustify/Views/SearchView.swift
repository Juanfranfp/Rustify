import SwiftUI

struct SearchView: View {
    @Environment(Player.self) private var player
    @Environment(Library.self) private var library
    @AppStorage("source") private var source = SearchSource.music.rawValue
    @State private var text = ""
    @State private var results: [Track] = []
    @State private var suggestions: [String] = []
    @State private var loading = false
    @State private var error: String?
    @State private var searched = ""
    @State private var job: Task<Void, Never>?

    private var isLink: Bool { YouTubeAPI.parseLink(text) != nil }

    var body: some View {
        NavigationStack {
            List {
                if text != searched, !suggestions.isEmpty {
                    ForEach(suggestions, id: \.self) { s in
                        Button { text = s; search() } label: { Label(s, systemImage: "magnifyingglass") }
                            .foregroundStyle(.primary).listRowBackground(Color.clear)
                    }
                } else if let error {
                    ContentUnavailableView {
                        Label("No ha funcionado", systemImage: "wifi.exclamationmark")
                    } description: { Text(error) } actions: { Button("Reintentar", action: search) }
                        .listRowBackground(Color.clear)
                } else if !results.isEmpty {
                    tracks(results)
                } else if text.isEmpty, !library.data.history.isEmpty {
                    Section("Escuchado hace poco") { tracks(library.data.history) }
                } else if !loading {
                    ContentUnavailableView("Busca una canción", systemImage: "music.note",
                                           description: Text("También puedes pegar un enlace de YouTube, de una canción o de una lista."))
                        .listRowBackground(Color.clear)
                }
            }
            .listStyle(.plain)
            .overlay { if loading { ProgressView() } }
            .navigationTitle("Buscar")
            .searchable(text: $text, placement: .navigationBarDrawer(displayMode: .always), prompt: "Canción, artista o enlace")
            .autocorrectionDisabled()
            .onSubmit(of: .search, search)
            .toolbar {
                Menu {
                    Picker("Buscar en", selection: $source) {
                        Text("YouTube Music").tag(SearchSource.music.rawValue)
                        Text("YouTube").tag(SearchSource.youtube.rawValue)
                    }
                } label: { Label("Fuente de búsqueda", systemImage: "line.3.horizontal.decrease") }
            }
            .onChange(of: source) { if !searched.isEmpty, text == searched { search() } }
            .onChange(of: text) { if text.isEmpty { job?.cancel(); loading = false; results = []; error = nil; searched = "" } }
            .task(id: text) {
                // Espera a que dejes de escribir antes de pedir sugerencias.
                guard !text.isEmpty, text != searched, !isLink else { suggestions = []; return }
                try? await Task.sleep(for: .milliseconds(300))
                guard !Task.isCancelled else { return }
                let s = await YouTubeAPI.suggestions(text)
                if !Task.isCancelled { suggestions = s }
            }
        }
    }

    private func tracks(_ list: [Track]) -> some View {
        ForEach(Array(list.enumerated()), id: \.offset) { i, t in
            // Un resultado suelto suena y sigue con la radio; una lista enlazada suena entera.
            TrackRow(track: t) { isLink ? player.play(list, at: i) : player.play([t]) }
        }
    }

    private func search() {
        let q = text
        guard !q.isEmpty else { return }
        searched = q
        error = nil
        results = []
        loading = true
        job?.cancel()
        job = Task {
            do {
                let r = try await YouTubeAPI.search(q, source: SearchSource(rawValue: source) ?? .music)
                guard !Task.isCancelled else { return }
                results = r
                if r.isEmpty { error = "No hay resultados para «\(q)»." }
            } catch {
                guard !Task.isCancelled else { return }
                self.error = error.localizedDescription
            }
            loading = false
        }
    }
}

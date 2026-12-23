import SwiftUI

@main
struct RustifyApp: App {
    @State private var library: Library
    @State private var player: Player

    init() {
        let base = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
        #if DEBUG
        let demo = ProcessInfo.processInfo.environment["RUSTIFY_DEMO"].map { URL(fileURLWithPath: $0) }
        #else
        let demo: URL? = nil
        #endif
        let lib: Library
        let p: Player
        if let demo {
            // Solo en las pruebas de interfaz: audio local y biblioteca de ejemplo, sin YouTube.
            let tmp = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
            lib = Library(file: tmp)
            lib.addPlaylist("Para el coche", tracks: DemoSource.tracks)
            DemoSource.tracks.prefix(2).forEach { lib.toggleLike($0) }
            p = Player(source: DemoSource(file: demo), radio: { _ in [] })
        } else {
            lib = Library()
            p = Player(sessionFile: base.appendingPathComponent("session.json"))
        }
        p.onPlayed = { [weak lib] in lib?.played($0) }
        _library = State(initialValue: lib)
        _player = State(initialValue: p)
    }

    var body: some Scene {
        WindowGroup {
            RootView()
                .environment(library)
                .environment(player)
                .preferredColorScheme(.dark)
                .tint(.accentColor)
        }
    }
}

struct DemoSource: AudioSource {
    let file: URL
    static let tracks = (1...6).map { Track(id: "demo0000000\($0)".suffix(11).description, title: "Canción de prueba \($0)", artist: "Artista \($0)", duration: 60) }
    func url(for track: Track, fresh: Bool) async throws -> URL { file }
}

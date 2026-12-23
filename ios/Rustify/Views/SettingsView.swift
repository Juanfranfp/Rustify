import SwiftUI
import UniformTypeIdentifiers

struct SettingsView: View {
    @Environment(Player.self) private var player
    @Environment(Library.self) private var library
    @AppStorage("remoteFallback") private var remote = false
    @State private var importing = false

    var body: some View {
        @Bindable var player = player
        NavigationStack {
            Form {
                Section {
                    Toggle("Radio automática", isOn: $player.autoplay)
                } footer: { Text("Al acabar la cola sigue con canciones parecidas.") }
                Section {
                    Button("Importar data.json del PC", systemImage: "square.and.arrow.down") { importing = true }
                } header: { Text("Traer tu música del PC") } footer: {
                    Text("En el PC está en %APPDATA%\\Rustify\\data.json. Pásalo a Archivos del iPhone. Se suman tus playlists y me gusta; aquí no se borra nada.")
                }
                Section {
                    Toggle("Servidor de respaldo", isOn: $remote)
                } footer: {
                    Text("Si el iPhone no consigue el audio, lo intenta con el servidor del autor de YouTubeKit. Ese servidor ajeno verá qué canción pides. Desactivado de serie.")
                }
                Section { Text("Rustify para iPhone \(Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? "") · Hecho por Juanfran") }
            }
            .navigationTitle("Ajustes")
            .fileImporter(isPresented: $importing, allowedContentTypes: [.json]) { r in
                do {
                    let url = try r.get()
                    let access = url.startAccessingSecurityScopedResource()
                    defer { if access { url.stopAccessingSecurityScopedResource() } }
                    let (lists, liked) = try library.importPC(Data(contentsOf: url))
                    library.message = "Importado: \(lists) playlists nuevas y \(liked) me gusta."
                } catch { library.message = error.localizedDescription }
            }
        }
    }
}

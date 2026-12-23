import AVKit
import SwiftUI

struct NowPlayingView: View {
    enum Page: String, CaseIterable { case cover = "Portada", lyrics = "Letra", queue = "Cola" }

    @Environment(Player.self) private var player
    @Environment(Library.self) private var library
    @State private var page = Page.cover
    @State private var drag: Double?

    var body: some View {
        if let t = player.current {
            VStack(spacing: 18) {
                Picker("Vista", selection: $page) { ForEach(Page.allCases, id: \.self) { Text($0.rawValue) } }
                    .pickerStyle(.segmented).padding(.top, 28)
                Group {
                    switch page {
                    case .cover: Cover(id: t.id, radius: 20).shadow(color: .black.opacity(0.4), radius: 24, y: 12).padding(.horizontal, 12)
                    case .lyrics: LyricsView(track: t)
                    case .queue: QueueView()
                    }
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                header(t)
                slider
                controls
                extras
            }
            .padding(.horizontal, 24).padding(.bottom, 12)
            .background { backdrop(t) }
            .presentationDragIndicator(.visible)
        }
    }

    private func header(_ t: Track) -> some View {
        HStack {
            VStack(alignment: .leading, spacing: 3) {
                Text(t.title).font(.title3.bold()).lineLimit(2).accessibilityIdentifier("title")
                Text(t.artist).foregroundStyle(.secondary).lineLimit(1)
                if let e = player.error { Text(e).font(.footnote).foregroundStyle(.orange) }
            }
            Spacer()
            Button { library.toggleLike(t) } label: {
                Image(systemName: library.isLiked(t) ? "heart.fill" : "heart").font(.title2).frame(width: 44, height: 44)
            }
            .accessibilityLabel(library.isLiked(t) ? "Quitar me gusta" : "Me gusta")
        }
    }

    private var slider: some View {
        VStack(spacing: 2) {
            Slider(value: Binding(get: { min(drag ?? player.time, max(player.duration, 1)) }, set: { drag = $0 }),
                   in: 0...max(player.duration, 1)) { editing in
                if !editing, let d = drag { player.seek(to: d); drag = nil }
            }
            .accessibilityLabel("Posición")
            .accessibilityValue(formatTime(player.time))
            HStack {
                Text(formatTime(drag ?? player.time)).accessibilityIdentifier("time")
                Spacer()
                Text(formatTime(player.duration))
            }
            .font(.caption.monospacedDigit()).foregroundStyle(.secondary)
        }
    }

    private var controls: some View {
        HStack {
            Button { player.setShuffle(!player.queue.shuffled) } label: { icon("shuffle", 18) }
                .foregroundStyle(player.queue.shuffled ? AnyShapeStyle(.tint) : AnyShapeStyle(.secondary))
                .accessibilityLabel("Aleatorio").accessibilityValue(player.queue.shuffled ? "Activado" : "Desactivado")
            Spacer()
            Button { player.previous() } label: { icon("backward.fill", 26) }.accessibilityLabel("Anterior")
            Spacer()
            PlayButton(size: 44).frame(width: 64, height: 64)
            Spacer()
            Button { player.next() } label: { icon("forward.fill", 26) }
                .accessibilityLabel("Siguiente").accessibilityIdentifier("next")
            Spacer()
            Button { player.cycleRepeat() } label: { icon(player.queue.repeatMode == .one ? "repeat.1" : "repeat", 18) }
                .foregroundStyle(player.queue.repeatMode == .off ? AnyShapeStyle(.secondary) : AnyShapeStyle(.tint))
                .accessibilityLabel("Repetir")
                .accessibilityValue(["off": "No", "all": "Todo", "one": "Una"][player.queue.repeatMode.rawValue]!)
        }
        .buttonStyle(.plain)
    }

    private var extras: some View {
        HStack {
            Menu {
                ForEach([0.75, 1, 1.25, 1.5, 2] as [Float], id: \.self) { r in
                    Button { player.setRate(r) } label: { if player.rate == r { Label(speed(r), systemImage: "checkmark") } else { Text(speed(r)) } }
                }
            } label: { Text(speed(player.rate)).font(.footnote.bold()).frame(width: 52, height: 44) }
                .accessibilityLabel("Velocidad")
            Spacer()
            RoutePicker().frame(width: 44, height: 44).accessibilityLabel("Salida de audio")
            Spacer()
            Menu {
                ForEach([15, 30, 45, 60, 90], id: \.self) { m in Button("\(m) minutos") { player.sleep(minutes: m) } }
                if player.sleepAt != nil { Button("Desactivar", role: .destructive) { player.sleep(minutes: nil) } }
            } label: { Image(systemName: player.sleepAt == nil ? "moon" : "moon.fill").frame(width: 52, height: 44) }
                .accessibilityLabel("Temporizador para dormir")
        }
        .foregroundStyle(.secondary)
    }

    private func icon(_ n: String, _ s: CGFloat) -> some View {
        Image(systemName: n).font(.system(size: s)).frame(width: 44, height: 44).contentShape(Rectangle())
    }

    private func speed(_ r: Float) -> String { "\(r.formatted(.number.locale(Locale(identifier: "es"))))×" }

    private func backdrop(_ t: Track) -> some View {
        ZStack {
            Color(red: 0.07, green: 0.07, blue: 0.1)
            Cover(id: t.id, radius: 0).scaleEffect(2.4).blur(radius: 70).opacity(0.45)
        }
        .clipped().ignoresSafeArea().allowsHitTesting(false)
    }
}

private struct RoutePicker: UIViewRepresentable {
    func makeUIView(context: Context) -> AVRoutePickerView {
        let v = AVRoutePickerView()
        v.tintColor = .secondaryLabel
        return v
    }
    func updateUIView(_ v: AVRoutePickerView, context: Context) {}
}

private struct LyricsView: View {
    @Environment(Player.self) private var player
    let track: Track
    @State private var lyrics: Lyrics?

    var body: some View {
        Group {
            switch lyrics {
            case nil: ProgressView()
            case .some(.none): ContentUnavailableView("No hay letra para esta canción", systemImage: "quote.bubble")
            case .plain(let s): ScrollView { Text(s).font(.title3).frame(maxWidth: .infinity, alignment: .leading) }
            case .synced(let lines): synced(lines)
            }
        }
        .task(id: track.id) { lyrics = nil; lyrics = await Lyrics.fetch(track) }
    }

    private func synced(_ lines: [Lyrics.Line]) -> some View {
        let now = lines.lastIndex { $0.time <= player.time + 0.2 }
        return ScrollViewReader { proxy in
            ScrollView {
                VStack(alignment: .leading, spacing: 16) {
                    ForEach(Array(lines.enumerated()), id: \.offset) { i, l in
                        Button { player.seek(to: l.time) } label: {
                            Text(l.text.isEmpty ? "♪" : l.text).font(.title2.bold()).multilineTextAlignment(.leading)
                                .opacity(i == now ? 1 : 0.4)
                        }
                        .buttonStyle(.plain).id(i)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading).padding(.vertical, 40)
            }
            .scrollIndicators(.hidden)
            .onChange(of: now) { if let now { withAnimation { proxy.scrollTo(now, anchor: .center) } } }
        }
    }
}

private struct QueueView: View {
    @Environment(Player.self) private var player

    var body: some View {
        List {
            if player.queue.upcoming.isEmpty {
                Text(player.autoplay ? "Cuando acabe esta canción sigue la radio." : "No hay más canciones en la cola.")
                    .foregroundStyle(.secondary).listRowBackground(Color.clear)
            }
            ForEach(player.queue.upcoming) { e in
                Button { player.jump(to: e.id) } label: {
                    HStack(spacing: 12) {
                        Cover(id: e.track.id, radius: 6).frame(width: 40, height: 40)
                        VStack(alignment: .leading) {
                            Text(e.track.title).lineLimit(1)
                            Text(e.track.artist).font(.caption).foregroundStyle(.secondary).lineLimit(1)
                        }
                    }
                }
                .buttonStyle(.plain).listRowBackground(Color.clear)
            }
            .onDelete { s in
                let ids = Array(player.queue.upcoming).map(\.id)
                s.map { ids[$0] }.forEach { player.removeUpcoming($0) }
            }
            .onMove { player.moveUpcoming(from: $0, to: $1) }
        }
        .listStyle(.plain).scrollContentBackground(.hidden)
    }
}

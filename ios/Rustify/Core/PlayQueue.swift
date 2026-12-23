import Foundation

/// Lógica pura de la cola (sin audio), para poder probarla entera.
struct PlayQueue: Codable {
    struct Entry: Codable, Identifiable, Hashable {
        var id = UUID()
        var track: Track
        var order: Int
    }

    private(set) var entries: [Entry] = []
    private(set) var index: Int?
    private(set) var shuffled = false
    var repeatMode: RepeatMode = .off
    private var nextOrder = 0

    var current: Entry? { index.flatMap { entries.indices.contains($0) ? entries[$0] : nil } }
    var upcoming: ArraySlice<Entry> { index.map { entries[($0 + 1)...] } ?? entries[...] }

    private mutating func make(_ t: Track) -> Entry {
        defer { nextOrder += 1 }
        return Entry(track: t, order: nextOrder)
    }

    /// Sustituye la cola y se coloca en `start`.
    mutating func replace(with tracks: [Track], startAt start: Int) {
        nextOrder = 0
        entries = tracks.map { make($0) }
        index = entries.isEmpty ? nil : min(max(start, 0), entries.count - 1)
        guard shuffled, let i = index else { return }
        // En aleatorio suena toda la lista, empezando por la elegida.
        let first = entries.remove(at: i)
        entries = [first] + entries.shuffled()
        index = 0
    }

    mutating func append(_ tracks: [Track]) {
        for t in tracks { entries.append(make(t)) }
        if index == nil, !entries.isEmpty { index = 0 }
    }

    mutating func insertNext(_ t: Track) {
        let e = make(t)
        guard let i = index else { entries = [e]; index = 0; return }
        entries.insert(e, at: i + 1)
    }

    mutating func removeUpcoming(id: UUID) {
        guard let i = index, let k = entries.firstIndex(where: { $0.id == id }), k > i else { return }
        entries.remove(at: k)
    }

    mutating func moveUpcoming(from: IndexSet, to: Int) {
        guard let i = index else { return }
        var rest = Array(entries[(i + 1)...])
        let moving = from.map { rest[$0] }
        let target = to - from.filter { $0 < to }.count
        for k in from.reversed() { rest.remove(at: k) }
        rest.insert(contentsOf: moving, at: target)
        entries.replaceSubrange((i + 1)..., with: rest)
    }

    mutating func setShuffle(_ on: Bool) {
        guard on != shuffled else { return }
        shuffled = on
        guard let i = index, i + 1 < entries.count else { return }
        let rest = Array(entries[(i + 1)...])
        entries.replaceSubrange((i + 1)..., with: on ? rest.shuffled() : rest.sorted { $0.order < $1.order })
    }

    /// Posición a la que iría. `auto` = la canción ha terminado sola (ahí sí cuenta «repetir una»).
    func nextIndex(auto: Bool) -> Int? {
        guard let i = index, !entries.isEmpty else { return nil }
        if auto, repeatMode == .one { return i }
        if i + 1 < entries.count { return i + 1 }
        return repeatMode == .off ? nil : 0
    }

    func peekNext() -> Entry? { nextIndex(auto: true).map { entries[$0] } }

    @discardableResult
    mutating func advance(auto: Bool) -> Entry? {
        guard let n = nextIndex(auto: auto) else { return nil }
        index = n
        return entries[n]
    }

    @discardableResult
    mutating func goBack() -> Entry? {
        guard let i = index else { return nil }
        index = i > 0 ? i - 1 : (repeatMode == .all ? entries.count - 1 : 0)
        return current
    }

    @discardableResult
    mutating func jump(to id: UUID) -> Entry? {
        guard let k = entries.firstIndex(where: { $0.id == id }) else { return nil }
        index = k
        return entries[k]
    }
}

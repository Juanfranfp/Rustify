import AVFoundation
import MediaPlayer
import Observation
import UIKit

/// Reproductor: cola + AVQueuePlayer. La siguiente canción se deja puesta de antemano en el
/// AVQueuePlayer; así el cambio de canción lo hace iOS solo, también con la pantalla bloqueada.
@MainActor @Observable
final class Player {
    private(set) var queue = PlayQueue()
    private(set) var isPlaying = false
    private(set) var isLoading = false
    private(set) var time = 0.0
    private(set) var duration = 0.0
    private(set) var error: String?
    private(set) var sleepAt: Date?
    var autoplay = UserDefaults.standard.object(forKey: "autoplay") as? Bool ?? true {
        didSet { UserDefaults.standard.set(autoplay, forKey: "autoplay"); refreshNext() }
    }
    private(set) var rate: Float = 1

    var current: Track? { queue.current?.track }
    @ObservationIgnored var onPlayed: ((Track) -> Void)?

    @ObservationIgnored private let av = AVQueuePlayer()
    @ObservationIgnored private let source: AudioSource
    @ObservationIgnored private let fetchRadio: @Sendable (String) async throws -> [Track]
    @ObservationIgnored private let sessionFile: URL?

    @ObservationIgnored private var currentItem: AVPlayerItem?
    @ObservationIgnored private var nextItem: (entry: UUID, item: AVPlayerItem)?
    @ObservationIgnored private var loadTask: Task<Void, Never>?
    @ObservationIgnored private var nextTask: Task<Void, Never>?
    @ObservationIgnored private var sleepTask: Task<Void, Never>?
    @ObservationIgnored private var observers: [NSKeyValueObservation] = []
    @ObservationIgnored private var tokens: [NSObjectProtocol] = []
    @ObservationIgnored private var wantsPlay = false
    @ObservationIgnored private var retried = false
    @ObservationIgnored private var failures = 0
    /// Canción cuya siguiente ya se intentó preparar: un fallo no se repite en bucle.
    @ObservationIgnored private var preparedFor: UUID?
    @ObservationIgnored private var resumeAt = 0.0
    @ObservationIgnored private var counted: UUID?

    init(source: AudioSource = YouTubeSource.shared,
         radio: @escaping @Sendable (String) async throws -> [Track] = { try await YouTubeAPI.radio($0) },
         sessionFile: URL? = nil) {
        self.source = source
        fetchRadio = radio
        self.sessionFile = sessionFile
        av.actionAtItemEnd = .advance
        observe()
        remoteCommands()
        restore()
    }

    // MARK: Órdenes

    func play(_ tracks: [Track], at i: Int = 0) {
        guard !tracks.isEmpty else { return }
        queue.replace(with: tracks, startAt: i)
        failures = 0
        load(from: 0, play: true)
    }

    func toggle() { wantsPlay ? pause() : resume() }

    func resume() {
        guard current != nil else { return }
        guard currentItem != nil || isLoading else { failures = 0; load(from: resumeAt, play: true); return }
        wantsPlay = true
        if !isLoading { activateSession(); av.playImmediately(atRate: rate) }
        updateInfo()
    }

    func pause() {
        wantsPlay = false
        av.pause()
        saveSession()
        updateInfo()
    }

    func next() {
        failures = 0
        // Si la siguiente ya está preparada, el salto es instantáneo.
        if queue.repeatMode != .one, let n = nextItem, queue.peekNext()?.id == n.entry, av.items().contains(n.item) {
            wantsPlay = true
            av.advanceToNextItem()
            av.playImmediately(atRate: rate)
            return
        }
        if queue.advance(auto: false) != nil { load(from: 0, play: true) }
    }

    func previous() {
        if time > 4 || (queue.index == 0 && queue.repeatMode != .all) { seek(to: 0); return }
        failures = 0
        if queue.goBack() != nil { load(from: 0, play: true) }
    }

    func jump(to id: UUID) {
        failures = 0
        if queue.jump(to: id) != nil { load(from: 0, play: true) }
    }

    func seek(to t: Double) {
        let t = max(0, duration > 0 ? min(t, duration - 0.5) : t)
        time = t
        resumeAt = t
        if currentItem != nil {
            av.seek(to: CMTime(seconds: t, preferredTimescale: 600), toleranceBefore: .zero, toleranceAfter: .zero) { [weak self] _ in
                Task { @MainActor in self?.updateInfo() }
            }
        }
        updateInfo()
    }

    func playNext(_ t: Track) { edit { $0.insertNext(t) } }
    func enqueue(_ t: Track) { edit { $0.append([t]) } }
    func removeUpcoming(_ id: UUID) { edit { $0.removeUpcoming(id: id) } }
    func moveUpcoming(from: IndexSet, to: Int) { edit { $0.moveUpcoming(from: from, to: to) } }
    func setShuffle(_ on: Bool) { edit { $0.setShuffle(on) } }
    func cycleRepeat() { edit { $0.repeatMode = $0.repeatMode.next } }

    private func edit(_ f: (inout PlayQueue) -> Void) {
        let wasEmpty = current == nil
        f(&queue)
        if wasEmpty, current != nil { load(from: 0, play: true) } else { refreshNext() }
        saveSession()
    }

    func setRate(_ r: Float) {
        rate = r
        if isPlaying { av.rate = r }
        updateInfo()
    }

    func sleep(minutes: Int?) {
        sleepTask?.cancel()
        sleepAt = minutes.map { Date().addingTimeInterval(Double($0) * 60) }
        guard let at = sleepAt else { return }
        sleepTask = Task { [weak self] in
            try? await Task.sleep(for: .seconds(at.timeIntervalSinceNow))
            guard !Task.isCancelled else { return }
            self?.pause()
            self?.sleepAt = nil
        }
    }

    // MARK: Carga

    private func load(from start: Double, play: Bool, fresh: Bool = false) {
        guard let entry = queue.current else { return }
        loadTask?.cancel()
        dropNext()
        currentItem = nil
        av.removeAllItems()
        if !fresh { retried = false }
        wantsPlay = play
        isLoading = true
        error = nil
        time = start
        resumeAt = start
        duration = entry.track.duration ?? 0
        if play { activateSession() }
        updateInfo()
        // Permite terminar de pedir la canción aunque la app esté en segundo plano y en silencio.
        let bg = UIApplication.shared.beginBackgroundTask()
        loadTask = Task { [weak self, source] in
            defer { UIApplication.shared.endBackgroundTask(bg) }
            do {
                let url = try await source.url(for: entry.track, fresh: fresh)
                guard let self, !Task.isCancelled, self.queue.current?.id == entry.id else { return }
                let item = self.makeItem(url, entry.track)
                self.currentItem = item
                self.isLoading = false
                self.av.insert(item, after: nil)
                if start > 0 { await self.av.seek(to: CMTime(seconds: start, preferredTimescale: 600)) }
                guard self.currentItem === item else { return }
                if self.wantsPlay { self.av.playImmediately(atRate: self.rate) }
                self.updateInfo()
                self.saveSession()
            } catch {
                guard let self, !Task.isCancelled, self.queue.current?.id == entry.id else { return }
                self.failed(error.localizedDescription)
            }
        }
    }

    private func makeItem(_ url: URL, _ t: Track) -> AVPlayerItem {
        let item = AVPlayerItem(url: url)
        // En algunos m4a de YouTube iOS calcula el doble de duración: se corta en la real.
        if let d = t.duration, d > 0 { item.forwardPlaybackEndTime = CMTime(seconds: d + 1, preferredTimescale: 600) }
        item.audioTimePitchAlgorithm = .timeDomain
        return item
    }

    private func failed(_ message: String) {
        let at = time
        if !retried {
            // Puede ser una URL caducada: se pide otra una sola vez y se sigue donde estaba.
            retried = true
            load(from: at, play: wantsPlay, fresh: true)
            return
        }
        isLoading = false
        error = message
        failures += 1
        av.removeAllItems()
        currentItem = nil
        // Salta a la siguiente, pero tras 3 fallos seguidos para: no se insiste contra un bloqueo de YouTube.
        if wantsPlay, failures < 3, queue.advance(auto: false) != nil {
            load(from: 0, play: true)
            error = message
        } else {
            wantsPlay = false
            isPlaying = false
            updateInfo()
        }
    }

    // MARK: Siguiente canción

    private func dropNext() {
        nextTask?.cancel()
        nextTask = nil
        if let n = nextItem { av.remove(n.item) }
        nextItem = nil
        preparedFor = nil
    }

    private func refreshNext() {
        if let n = nextItem, queue.peekNext()?.id == n.entry { return }
        dropNext()
        prepareNextIfNeeded()
    }

    /// Se llama con la canción ya sonando: a los 10 s, o antes si es corta.
    private func prepareNextIfNeeded() {
        guard let cur = queue.current, currentItem != nil, isPlaying, preparedFor != cur.id,
              time > 10 || (duration > 0 && duration - time < 60) else { return }
        preparedFor = cur.id
        nextTask = Task { [weak self, source, fetchRadio] in
            guard let self else { return }
            if self.autoplay, self.queue.repeatMode == .off, self.queue.upcoming.isEmpty,
               let more = try? await fetchRadio(cur.track.id), !Task.isCancelled {
                let have = Set(self.queue.entries.map(\.track.id))
                self.queue.append(more.filter { !have.contains($0.id) })
            }
            guard !Task.isCancelled, let n = self.queue.peekNext(),
                  let url = try? await source.url(for: n.track, fresh: false),
                  !Task.isCancelled, self.queue.current?.id == cur.id, self.queue.peekNext()?.id == n.id,
                  let playing = self.currentItem, self.av.currentItem === playing else { return }
            let item = self.makeItem(url, n.track)
            self.nextItem = (n.id, item)
            self.av.insert(item, after: playing)
        }
    }

    /// iOS ha pasado solo a la canción que estaba preparada.
    private func movedToNext(_ item: AVPlayerItem) {
        queue.advance(auto: queue.peekNext()?.id == nextItem?.entry)
        currentItem = item
        nextItem = nil
        nextTask = nil
        preparedFor = nil
        counted = nil
        retried = false
        error = nil
        time = 0
        resumeAt = 0
        duration = current?.duration ?? 0
        updateInfo()
        saveSession()
        if item.status == .failed { failed(item.error?.localizedDescription ?? "No se puede reproducir.") }
    }

    /// La canción terminó y no había otra preparada.
    private func ended() {
        currentItem = nil
        counted = nil
        if queue.advance(auto: true) != nil {
            load(from: 0, play: true)
        } else {
            wantsPlay = false
            time = 0
            resumeAt = 0
            updateInfo()
            saveSession()
        }
    }

    // MARK: Avisos del sistema

    private func observe() {
        observers = [
            av.observe(\.timeControlStatus) { [weak self] _, _ in Task { @MainActor in self?.statusChanged() } },
            av.observe(\.currentItem?.status) { [weak self] _, _ in Task { @MainActor in self?.itemChanged() } },
            av.observe(\.currentItem) { [weak self] _, _ in Task { @MainActor in self?.itemChanged() } },
        ]
        // El reproductor vive lo que la app, así que este observador no se retira.
        _ = av.addPeriodicTimeObserver(forInterval: CMTime(seconds: 0.5, preferredTimescale: 600), queue: .main) { [weak self] t in
            MainActor.assumeIsolated { self?.tick(t.seconds) }
        }
        let nc = NotificationCenter.default
        func on(_ n: Notification.Name, _ f: @escaping @MainActor (Player, Notification) -> Void) {
            tokens.append(nc.addObserver(forName: n, object: nil, queue: .main) { [weak self] note in
                MainActor.assumeIsolated { if let self { f(self, note) } }
            })
        }
        on(.AVPlayerItemDidPlayToEndTime) { p, n in
            guard let i = n.object as? AVPlayerItem, i === p.currentItem, p.nextItem == nil else { return }
            p.ended()
        }
        on(.AVPlayerItemFailedToPlayToEndTime) { p, n in
            guard let i = n.object as? AVPlayerItem, i === p.currentItem else { return }
            p.failed((n.userInfo?[AVPlayerItemFailedToPlayToEndTimeErrorKey] as? Error)?.localizedDescription ?? "Se ha cortado el audio.")
        }
        on(AVAudioSession.interruptionNotification) { p, n in
            guard let raw = n.userInfo?[AVAudioSessionInterruptionTypeKey] as? UInt,
                  let type = AVAudioSession.InterruptionType(rawValue: raw) else { return }
            if type == .began {
                p.interrupted = p.wantsPlay
                p.pause()
            } else {
                let o = AVAudioSession.InterruptionOptions(rawValue: n.userInfo?[AVAudioSessionInterruptionOptionKey] as? UInt ?? 0)
                if p.interrupted, o.contains(.shouldResume) { p.resume() }
                p.interrupted = false
            }
        }
        on(AVAudioSession.routeChangeNotification) { p, n in
            // Se desconectan los auriculares: pausa, como Spotify.
            let r = n.userInfo?[AVAudioSessionRouteChangeReasonKey] as? UInt
            if r == AVAudioSession.RouteChangeReason.oldDeviceUnavailable.rawValue { p.pause() }
        }
        on(UIApplication.didEnterBackgroundNotification) { p, _ in p.saveSession() }
    }

    @ObservationIgnored private var interrupted = false

    private func statusChanged() {
        isPlaying = av.timeControlStatus == .playing
        updateInfo()
    }

    private func itemChanged() {
        guard let item = av.currentItem else { return }
        if item === nextItem?.item { movedToNext(item); return }
        if item === currentItem, item.status == .failed {
            failed(item.error?.localizedDescription ?? "No se puede reproducir.")
        }
    }

    private func tick(_ t: Double) {
        guard let item = currentItem, av.currentItem === item, t.isFinite else { return }
        time = t
        resumeAt = t
        if duration <= 0, item.duration.seconds.isFinite { duration = item.duration.seconds; updateInfo() }
        if t > 1, isPlaying, let c = queue.current, counted != c.id {
            counted = c.id
            failures = 0
            onPlayed?(c.track)
        }
        prepareNextIfNeeded()
    }

    private func activateSession() {
        let s = AVAudioSession.sharedInstance()
        do {
            try s.setCategory(.playback, mode: .default)
            try s.setActive(true)
        } catch {
            self.error = "iOS no deja usar el audio ahora: \(error.localizedDescription)"
        }
    }

    // MARK: Pantalla bloqueada y centro de control

    private func remoteCommands() {
        let c = MPRemoteCommandCenter.shared()
        func on(_ cmd: MPRemoteCommand, _ f: @escaping @MainActor (Player) -> Void) {
            cmd.addTarget { [weak self] _ in
                Task { @MainActor in if let self { f(self) } }
                return .success
            }
        }
        on(c.playCommand) { $0.resume() }
        on(c.pauseCommand) { $0.pause() }
        on(c.togglePlayPauseCommand) { $0.toggle() }
        on(c.nextTrackCommand) { $0.next() }
        on(c.previousTrackCommand) { $0.previous() }
        c.changePlaybackPositionCommand.addTarget { [weak self] e in
            guard let t = (e as? MPChangePlaybackPositionCommandEvent)?.positionTime else { return .commandFailed }
            Task { @MainActor in self?.seek(to: t) }
            return .success
        }
    }

    private func updateInfo() {
        let center = MPNowPlayingInfoCenter.default()
        guard let t = current else { center.nowPlayingInfo = nil; return }
        var info: [String: Any] = [
            MPMediaItemPropertyTitle: t.title,
            MPMediaItemPropertyArtist: t.artist,
            MPMediaItemPropertyPlaybackDuration: duration,
            MPNowPlayingInfoPropertyElapsedPlaybackTime: time,
            MPNowPlayingInfoPropertyPlaybackRate: isPlaying ? Double(rate) : 0,
            MPNowPlayingInfoPropertyDefaultPlaybackRate: 1.0,
        ]
        if let img = Artwork.cached(t.id) {
            info[MPMediaItemPropertyArtwork] = Self.artwork(img)
        } else {
            Task { [weak self] in if await Artwork.load(t.id) != nil, self?.current?.id == t.id { self?.updateInfo() } }
        }
        center.nowPlayingInfo = info
    }

    /// Fuera del MainActor: iOS llama a este bloque desde otro hilo.
    nonisolated private static func artwork(_ img: UIImage) -> MPMediaItemArtwork {
        MPMediaItemArtwork(boundsSize: img.size) { _ in img }
    }

    // MARK: Sesión

    private struct Session: Codable { var queue: PlayQueue; var time: Double }

    private func saveSession() {
        guard let f = sessionFile, let d = try? JSONEncoder().encode(Session(queue: queue, time: time)) else { return }
        try? d.write(to: f, options: .atomic)
    }

    /// Recupera la cola y el segundo donde estaba, en pausa y sin pedir nada a YouTube.
    private func restore() {
        guard let f = sessionFile, let d = try? Data(contentsOf: f), let s = try? JSONDecoder().decode(Session.self, from: d) else { return }
        queue = s.queue
        time = s.time
        resumeAt = s.time
        duration = current?.duration ?? 0
    }
}

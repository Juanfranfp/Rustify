package com.juanfran.rustify

import android.content.ComponentName
import android.content.Context
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.Player
import androidx.media3.session.MediaController
import androidx.media3.session.SessionToken
import com.google.common.util.concurrent.ListenableFuture
import com.google.common.util.concurrent.MoreExecutors
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** Lo que la interfaz ve del reproductor, y las órdenes que le da. Solo desde el hilo principal. */
class PlayerState(context: Context) {
    private val app = context.applicationContext
    private val prefs = Prefs(app)
    private var future: ListenableFuture<MediaController>? = null
    private var c: MediaController? = null
    private var pending: ((MediaController) -> Unit)? = null

    var queue by mutableStateOf(emptyList<Track>()); private set
    var index by mutableIntStateOf(0); private set
    var isPlaying by mutableStateOf(false); private set
    var isLoading by mutableStateOf(false); private set
    var duration by mutableStateOf(0.0); private set
    var repeat by mutableIntStateOf(Player.REPEAT_MODE_OFF); private set
    var speed by mutableFloatStateOf(1f); private set
    var shuffle by mutableStateOf(prefs.shuffle); private set

    val current get() = queue.getOrNull(index)
    val position get() = (c?.currentPosition ?: 0) / 1000.0

    private val listener = object : Player.Listener {
        override fun onEvents(player: Player, events: Player.Events) = sync()
    }

    fun connect() {
        if (future != null) return
        val f = MediaController.Builder(app, SessionToken(app, ComponentName(app, PlaybackService::class.java))).buildAsync()
        future = f
        f.addListener({
            if (future !== f || f.isCancelled) return@addListener
            val now = runCatching { f.get() }.getOrNull() ?: return@addListener
            c = now // antes de sync(), que lo lee
            now.addListener(listener)
            sync()
            pending?.invoke(now)
            pending = null
        }, MoreExecutors.directExecutor())
    }

    fun disconnect() {
        c?.removeListener(listener)
        c = null
        future?.let { MediaController.releaseFuture(it) }
        future = null
    }

    private fun sync() {
        val p = c ?: return
        queue = (0 until p.mediaItemCount).map { p.getMediaItemAt(it).toTrack() }
        index = p.currentMediaItemIndex
        isPlaying = p.isPlaying
        isLoading = p.playbackState == Player.STATE_BUFFERING && p.playWhenReady
        // La duración de la ficha manda: algunos m4a declaran una distinta.
        duration = current?.duration ?: p.duration.takeIf { it != C.TIME_UNSET }?.div(1000.0) ?: 0.0
        repeat = p.repeatMode
        speed = p.playbackParameters.speed
    }

    /** Si el servicio aún está arrancando, la orden se guarda y se ejecuta al conectar. */
    private fun run(f: (MediaController) -> Unit) {
        val now = c
        if (now != null) f(now) else pending = f
    }

    fun play(tracks: List<Track>, at: Int = 0) = run { p ->
        if (tracks.isEmpty()) return@run
        Graph.playError.value = null
        val items = tracks.mapIndexed { i, t -> t.toItem(i) }
        if (shuffle) p.setMediaItems(listOf(items[at]) + (items - items[at]).shuffled(), 0, 0) else p.setMediaItems(items, at, 0)
        p.prepare()
        p.play()
    }

    fun toggle() = run { p ->
        if (p.playWhenReady && p.playbackState != Player.STATE_IDLE && p.playbackState != Player.STATE_ENDED) { p.pause(); return@run }
        Graph.playError.value = null
        if (p.playbackState == Player.STATE_ENDED) p.seekToDefaultPosition()
        p.prepare()
        p.play()
    }

    fun next() = run { it.seekToNextMediaItem(); it.prepare(); it.play() }
    fun previous() = run { it.seekToPrevious(); it.prepare() } // antes de 3 s va a la anterior; después, al principio
    fun jump(i: Int) = run { it.seekToDefaultPosition(i); it.prepare(); it.play() }
    fun seek(secs: Double) = run { it.seekTo((secs * 1000).toLong()) }
    fun setRate(s: Float) = run { it.setPlaybackSpeed(s) }

    fun playNext(t: Track) = add(t) { it.currentMediaItemIndex + 1 }
    fun enqueue(t: Track) = add(t) { it.mediaItemCount }

    private fun add(t: Track, at: (Player) -> Int) = run { p ->
        if (p.mediaItemCount == 0) { play(listOf(t)); return@run }
        val order = (0 until p.mediaItemCount).maxOf { p.getMediaItemAt(it).order } + 1
        p.addMediaItem(at(p), t.toItem(order))
    }

    fun remove(i: Int) = run { if (i != it.currentMediaItemIndex) it.removeMediaItem(i) }

    fun cycleRepeat() = run {
        it.repeatMode = when (it.repeatMode) {
            Player.REPEAT_MODE_OFF -> Player.REPEAT_MODE_ALL
            Player.REPEAT_MODE_ALL -> Player.REPEAT_MODE_ONE
            else -> Player.REPEAT_MODE_OFF
        }
    }

    /** Baraja lo que queda por sonar, a la vista en la cola. Al quitarlo vuelve el orden original. */
    fun toggleShuffle() {
        shuffle = !shuffle
        prefs.shuffle = shuffle
        val p = c ?: return
        val from = p.currentMediaItemIndex + 1
        if (from >= p.mediaItemCount) return
        val rest: List<MediaItem> = (from until p.mediaItemCount).map { p.getMediaItemAt(it) }
        p.replaceMediaItems(from, p.mediaItemCount, if (shuffle) rest.shuffled() else rest.sortedBy { it.order })
    }

    companion object {
        // El temporizador no depende de que la pantalla siga abierta.
        var sleepAt by mutableStateOf<Long?>(null); private set
        private var job: Job? = null

        fun sleep(context: Context, minutes: Int?) {
            job?.cancel()
            sleepAt = minutes?.let { System.currentTimeMillis() + it * 60_000L }
            val m = minutes ?: return
            val s = PlayerState(context)
            job = Graph.scope.launch {
                delay(m * 60_000L)
                s.pending = { it.pause(); sleepAt = null }
                s.connect()
                delay(5_000)
                s.disconnect()
            }
        }
    }
}

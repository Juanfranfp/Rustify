package com.juanfran.rustify

import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.net.ConnectivityManager
import android.net.Uri
import android.os.Bundle
import androidx.annotation.OptIn
import androidx.media3.common.AudioAttributes
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.MediaMetadata
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.common.util.UnstableApi
import androidx.media3.datasource.DefaultDataSource
import androidx.media3.datasource.DefaultHttpDataSource
import androidx.media3.datasource.HttpDataSource
import androidx.media3.datasource.ResolvingDataSource
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory
import androidx.media3.exoplayer.upstream.DefaultLoadErrorHandlingPolicy
import androidx.media3.exoplayer.upstream.LoadErrorHandlingPolicy
import androidx.media3.session.MediaSession
import androidx.media3.session.MediaSessionService
import com.google.common.util.concurrent.Futures
import com.google.common.util.concurrent.ListenableFuture
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.serialization.Serializable
import kotlinx.serialization.encodeToString
import java.io.File

@Serializable
data class SavedSession(val tracks: List<Track>, val index: Int, val position: Long)

private const val ORDER = "order"

/** El audio se pide a YouTube cuando el reproductor va a cargarlo, no al añadirlo a la cola. */
@OptIn(UnstableApi::class)
fun Track.toItem(order: Int = 0): MediaItem = MediaItem.Builder()
    .setMediaId(id)
    .setUri(Uri.parse("rustify://audio/$id"))
    .setMediaMetadata(
        MediaMetadata.Builder().setTitle(title).setArtist(artist)
            .setArtworkUri(Uri.parse("https://i.ytimg.com/vi/$id/mqdefault.jpg"))
            .setDurationMs(duration?.let { (it * 1000).toLong() })
            .setExtras(Bundle().apply { putInt(ORDER, order) })
            .setIsPlayable(true).setIsBrowsable(false).build()
    ).build()

@OptIn(UnstableApi::class)
fun MediaItem.toTrack() = Track(
    mediaId, mediaMetadata.title?.toString().orEmpty(), mediaMetadata.artist?.toString().orEmpty(),
    mediaMetadata.durationMs?.let { it / 1000.0 },
)

val MediaItem.order get() = mediaMetadata.extras?.getInt(ORDER) ?: 0

/**
 * Servicio de reproducción: sigue sonando con la app cerrada o la pantalla bloqueada, y pone la
 * notificación con controles. La interfaz lo maneja con un MediaController (ver PlayerState).
 */
@OptIn(UnstableApi::class)
class PlaybackService : MediaSessionService() {
    private lateinit var player: ExoPlayer
    private var session: MediaSession? = null
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private val prefs by lazy { Prefs(this) }
    private val saved by lazy { File(filesDir, "session.json") }

    private var retried: String? = null   // canción a la que ya se le pidió otra URL
    private var failures = 0              // canciones seguidas que han fallado
    private var radioFor: String? = null
    private var counted: String? = null

    override fun onCreate() {
        super.onCreate()
        val http = DefaultHttpDataSource.Factory().setUserAgent(YouTube.streamUserAgent)
        val source = ResolvingDataSource.Factory(DefaultDataSource.Factory(this, http)) { spec ->
            if (spec.uri.scheme != "rustify") return@Factory spec
            val id = spec.uri.lastPathSegment!!
            try { spec.withUri(Graph.audio(id)) } catch (e: AppError) { throw e.also { it.id = id } }
        }
        player = ExoPlayer.Builder(this)
            .setMediaSourceFactory(DefaultMediaSourceFactory(source).setLoadErrorHandlingPolicy(RetryPolicy))
            .setAudioAttributes(AudioAttributes.Builder().setUsage(C.USAGE_MEDIA).setContentType(C.AUDIO_CONTENT_TYPE_MUSIC).build(), true)
            .setHandleAudioBecomingNoisy(true) // al desconectar los auriculares, pausa
            .setWakeMode(C.WAKE_MODE_NETWORK)
            .build()
        player.addListener(Events())
        load()?.let { player.setMediaItems(it.tracks.mapIndexed { i, t -> t.toItem(i) }, it.index, it.position) }
        val open = PendingIntent.getActivity(this, 0, Intent(this, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE)
        session = MediaSession.Builder(this, player).setSessionActivity(open).setCallback(Callback()).build()
    }

    override fun onGetSession(info: MediaSession.ControllerInfo) = session

    override fun onDestroy() {
        save()
        scope.cancel()
        session?.release()
        session = null
        player.release()
        super.onDestroy()
    }

    /** Los fallos definitivos no se reintentan: insistir contra un bloqueo de YouTube lo empeora. */
    private object RetryPolicy : DefaultLoadErrorHandlingPolicy() {
        override fun getRetryDelayMsFor(info: LoadErrorHandlingPolicy.LoadErrorInfo): Long {
            val e = info.exception
            val final = e is AppError || e.cause is AppError || (e is HttpDataSource.InvalidResponseCodeException && e.responseCode in 400..499)
            return if (final) C.TIME_UNSET else super.getRetryDelayMsFor(info)
        }
    }

    private inner class Events : Player.Listener {
        override fun onIsPlayingChanged(isPlaying: Boolean) {
            if (isPlaying) {
                failures = 0
                Graph.playError.value = null
                val t = player.currentMediaItem?.toTrack() ?: return
                if (counted != t.id) { counted = t.id; Graph.library.played(t) }
                radio()
            } else {
                save()
            }
        }

        override fun onMediaItemTransition(item: MediaItem?, reason: Int) {
            if (retried != item?.mediaId) retried = null // puede venir ya gastado de la precarga
            counted = null
            if (player.isPlaying) onIsPlayingChanged(true)
            save()
        }

        override fun onTimelineChanged(timeline: androidx.media3.common.Timeline, reason: Int) {
            if (reason == Player.TIMELINE_CHANGE_REASON_PLAYLIST_CHANGED && player.isPlaying) radio()
        }

        override fun onPlayerError(error: PlaybackException) {
            val id = player.currentMediaItem?.mediaId ?: return
            val cause = generateSequence<Throwable>(error) { it.cause }.firstNotNullOfOrNull { it as? AppError }
            val why = cause?.message
            if (!online()) {
                // Sin red no tiene sentido saltar canciones: se queda aquí y al dar a Play sigue.
                Graph.playError.value = "Sin conexión a internet."
                player.pause()
                return
            }
            val next = player.nextMediaItemIndex.takeIf { it != C.INDEX_UNSET }?.let { player.getMediaItemAt(it).mediaId }
            if (cause?.id != null && cause.id != id && cause.id == next) {
                // La que falla es la siguiente, que se prepara antes de que acabe esta: esta ya ha sonado
                // entera, así que no se le pide otra URL. Se pasa a la siguiente con su único reintento.
                YouTube.forget(next)
                player.seekToNextMediaItem()
                retried = next
                player.prepare()
                return
            }
            if (retried != id) {
                // Puede ser una URL caducada: se pide otra una sola vez y sigue por donde iba.
                retried = id
                YouTube.forget(id)
                player.prepare()
                return
            }
            failures++
            Graph.playError.value = why ?: "No se ha podido reproducir (${error.errorCodeName})."
            if (failures < 3 && player.hasNextMediaItem()) {
                player.seekToNextMediaItem()
                player.prepare()
            } else {
                failures = 0
                retried = null
                player.pause()
            }
        }
    }

    @Suppress("DEPRECATION") // la forma nueva no existe en Android 5
    private fun online() = (getSystemService(Context.CONNECTIVITY_SERVICE) as ConnectivityManager).activeNetworkInfo?.isConnected == true

    /** En la última canción de la cola, añade parecidas. Una petición por canción. */
    private fun radio() {
        val id = player.currentMediaItem?.mediaId ?: return
        if (!prefs.autoplay || player.repeatMode != Player.REPEAT_MODE_OFF || player.hasNextMediaItem() || radioFor == id) return
        radioFor = id
        scope.launch {
            val more = withContext(Dispatchers.IO) { runCatching { Graph.radio(id) }.getOrDefault(emptyList()) }
            if (player.currentMediaItem?.mediaId != id || player.hasNextMediaItem()) return@launch
            val have = (0 until player.mediaItemCount).map { player.getMediaItemAt(it).mediaId }.toSet()
            val base = player.mediaItemCount
            player.addMediaItems(more.filter { it.id !in have }.mapIndexed { i, t -> t.toItem(base + i) })
        }
    }

    private fun save() {
        if (player.mediaItemCount == 0) return
        val s = SavedSession((0 until player.mediaItemCount).map { player.getMediaItemAt(it).toTrack() }, player.currentMediaItemIndex, player.currentPosition)
        runCatching { saved.writeAtomic(json.encodeToString(s)) }
    }

    private fun load(): SavedSession? = runCatching { json.decodeFromString<SavedSession>(saved.readText()) }.getOrNull()
        ?.takeIf { it.index in it.tracks.indices }

    private inner class Callback : MediaSession.Callback {
        /** El controlador manda las canciones sin la dirección del audio: se la ponemos aquí. */
        override fun onAddMediaItems(s: MediaSession, c: MediaSession.ControllerInfo, items: MutableList<MediaItem>): ListenableFuture<MutableList<MediaItem>> =
            Futures.immediateFuture(items.map { it.toTrack().toItem(it.order) }.toMutableList())

        /** Botón de los auriculares o del sistema con la app cerrada: retoma lo último. */
        override fun onPlaybackResumption(s: MediaSession, c: MediaSession.ControllerInfo): ListenableFuture<MediaSession.MediaItemsWithStartPosition> {
            val l = load() ?: return Futures.immediateFailedFuture(UnsupportedOperationException())
            return Futures.immediateFuture(MediaSession.MediaItemsWithStartPosition(l.tracks.mapIndexed { i, t -> t.toItem(i) }, l.index, l.position))
        }
    }
}

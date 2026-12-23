package com.juanfran.rustify

import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import java.util.UUID

/** Mismo formato que `Track` en src/yt.rs: el data.json del PC se importa tal cual. */
@Serializable
data class Track(val id: String, val title: String, val artist: String = "", val duration: Double? = null) {
    val url get() = "https://www.youtube.com/watch?v=$id"
}

@Serializable
data class Playlist(val name: String, val tracks: List<Track> = emptyList(), val id: String = UUID.randomUUID().toString())

/** Error con un mensaje que se puede enseñar tal cual. */
class AppError(message: String, cause: Throwable? = null) : java.io.IOException(message, cause) {
    /** Canción a la que se refiere, si se sabe. */
    var id: String? = null
}

val json = Json { ignoreUnknownKeys = true; encodeDefaults = true; coerceInputValues = true }

fun formatTime(secs: Double?): String {
    if (secs == null || !secs.isFinite() || secs < 0) return "--:--"
    val s = secs.toLong()
    fun p(n: Long) = n.toString().padStart(2, '0')
    return if (s >= 3600) "${s / 3600}:${p(s / 60 % 60)}:${p(s % 60)}" else "${s / 60}:${p(s % 60)}"
}

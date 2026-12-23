package com.juanfran.rustify

import kotlinx.serialization.Serializable
import okhttp3.HttpUrl.Companion.toHttpUrl
import okhttp3.Request
import kotlin.math.abs

/** Letras de LRCLIB. Misma lógica que src/lyrics.rs. */
sealed interface Lyrics {
    data class Line(val time: Double, val text: String)
    data class Synced(val lines: List<Line>) : Lyrics
    data class Plain(val text: String) : Lyrics
    data object None : Lyrics

    @Serializable
    data class Candidate(
        val duration: Double? = null, val instrumental: Boolean? = null,
        val syncedLyrics: String? = null, val plainLyrics: String? = null,
    )

    companion object {
        fun fetch(t: Track): Lyrics {
            val (artist, title) = cleanTitle(t)
            val found = get("track_name" to title, "artist_name" to artist).ifEmpty { get("q" to "$artist $title") }
            return pick(found, t.duration ?: 0.0)
        }

        private fun get(vararg q: Pair<String, String>): List<Candidate> = runCatching {
            val url = "https://lrclib.net/api/search".toHttpUrl().newBuilder().apply { q.forEach { addQueryParameter(it.first, it.second) } }.build()
            YouTube.http.newCall(Request.Builder().url(url).header("User-Agent", "Rustify Android").build()).execute().use {
                json.decodeFromString<List<Candidate>>(it.body!!.string())
            }
        }.getOrDefault(emptyList())

        /** La más parecida en duración, priorizando las sincronizadas. */
        fun pick(list: List<Candidate>, duration: Double): Lyrics {
            fun off(c: Candidate) = abs((c.duration ?: 0.0) - duration)
            val best = list.filter { it.instrumental != true }.minWithOrNull(
                compareBy({ duration > 0 && off(it) > 8 }, { it.syncedLyrics.isNullOrEmpty() }, { off(it) })
            ) ?: return None
            val lines = parseLrc(best.syncedLyrics.orEmpty())
            return when {
                lines.isNotEmpty() -> Synced(lines)
                !best.plainLyrics.isNullOrEmpty() -> Plain(best.plainLyrics)
                else -> None
            }
        }

        fun parseLrc(s: String): List<Line> = s.lines().flatMap { raw ->
            var rest = raw.trim()
            val times = mutableListOf<Double>()
            while (rest.startsWith("[") && "]" in rest) {
                val p = rest.substring(1, rest.indexOf(']')).split(':')
                val m = p[0].toDoubleOrNull()
                val sec = p.getOrNull(1)?.toDoubleOrNull()
                if (p.size == 2 && m != null && sec != null) times += m * 60 + sec
                rest = rest.substringAfter(']').trim()
            }
            times.map { Line(it, rest) }
        }.sortedBy { it.time }

        private val junk = Regex("[(\\[][^)\\]]*(official|video|audio|lyric|letra|visualizer|oficial|hd|4k|mv|remaster)[^)\\]]*[)\\]]", RegexOption.IGNORE_CASE)

        /** "Artista - Canción (Official Video)" -> ("Artista", "Canción") */
        fun cleanTitle(t: Track): Pair<String, String> {
            var title = t.title.replace(junk, "")
            var artist = t.artist.replace(" - Topic", "").replace("VEVO", "")
            listOf(" - ", " – ").firstOrNull { it in title }?.let {
                artist = title.substringBefore(it)
                title = title.substringAfter(it)
            }
            return artist.trim() to title.substringBefore(" ft.").substringBefore(" feat.").trim()
        }
    }
}

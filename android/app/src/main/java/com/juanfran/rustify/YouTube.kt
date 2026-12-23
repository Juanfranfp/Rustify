package com.juanfran.rustify

import okhttp3.OkHttpClient
import okhttp3.RequestBody.Companion.toRequestBody
import org.schabi.newpipe.extractor.NewPipe
import org.schabi.newpipe.extractor.ServiceList
import org.schabi.newpipe.extractor.downloader.Downloader
import org.schabi.newpipe.extractor.downloader.Request
import org.schabi.newpipe.extractor.downloader.Response
import org.schabi.newpipe.extractor.exceptions.AgeRestrictedContentException
import org.schabi.newpipe.extractor.exceptions.ContentNotAvailableException
import org.schabi.newpipe.extractor.exceptions.GeographicRestrictionException
import org.schabi.newpipe.extractor.exceptions.PaidContentException
import org.schabi.newpipe.extractor.exceptions.PrivateContentException
import org.schabi.newpipe.extractor.exceptions.ReCaptchaException
import org.schabi.newpipe.extractor.exceptions.SignInConfirmNotBotException
import org.schabi.newpipe.extractor.localization.ContentCountry
import org.schabi.newpipe.extractor.localization.Localization
import org.schabi.newpipe.extractor.playlist.PlaylistInfo
import org.schabi.newpipe.extractor.search.SearchInfo
import org.schabi.newpipe.extractor.services.youtube.YoutubeParsingHelper
import org.schabi.newpipe.extractor.services.youtube.linkHandler.YoutubeSearchQueryHandlerFactory
import org.schabi.newpipe.extractor.stream.AudioTrackType
import org.schabi.newpipe.extractor.stream.DeliveryMethod
import org.schabi.newpipe.extractor.stream.StreamInfoItem
import org.schabi.newpipe.extractor.stream.StreamType
import org.schabi.newpipe.extractor.MediaFormat
import java.net.URI
import java.net.URLDecoder
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.TimeUnit

enum class Source { MUSIC, YOUTUBE }

/** Búsqueda, listas, radio y audio de YouTube. Hace en Android lo que yt-dlp hace en el PC (src/yt.rs). */
object YouTube {
    val http: OkHttpClient = OkHttpClient.Builder()
        .connectTimeout(15, TimeUnit.SECONDS).readTimeout(30, TimeUnit.SECONDS).build()

    private const val BROWSER = "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:140.0) Gecko/20100101 Firefox/140.0"

    /** YouTube da el audio al cliente que lo pidió: hay que presentarse igual al descargarlo. */
    val streamUserAgent: String by lazy { YoutubeParsingHelper.getVisionOsUserAgent(Localization("es", "ES")) }

    private val service get() = ServiceList.YouTube

    fun init() = NewPipe.init(OkDownloader, Localization("es", "ES"), ContentCountry("ES"))

    private object OkDownloader : Downloader() {
        override fun execute(request: Request): Response {
            val b = okhttp3.Request.Builder().url(request.url())
                .method(request.httpMethod(), request.dataToSend()?.toRequestBody())
                .header("User-Agent", BROWSER)
            for ((k, values) in request.headers()) {
                b.removeHeader(k)
                values.forEach { b.addHeader(k, it) }
            }
            http.newCall(b.build()).execute().use { r ->
                if (r.code == 429) throw ReCaptchaException("429", request.url())
                return Response(r.code, r.message, r.headers.toMultimap(), r.body?.string(), r.request.url.toString())
            }
        }
    }

    // ---- Búsqueda y listas (bloquean: llamar fuera del hilo principal) ----

    fun search(query: String, source: Source): List<Track> = friendly {
        val link = parseLink(query)
        when {
            link != null -> open(link)
            source == Source.MUSIC -> runCatching { find(query, YoutubeSearchQueryHandlerFactory.MUSIC_SONGS) }
                .getOrDefault(emptyList()).ifEmpty { find(query, YoutubeSearchQueryHandlerFactory.VIDEOS) }
            else -> find(query, YoutubeSearchQueryHandlerFactory.VIDEOS)
        }
    }

    private fun find(q: String, filter: String): List<Track> {
        val handler = service.searchQHFactory.fromQuery(q, listOf(filter), "")
        return SearchInfo.getInfo(service, handler).relatedItems.filterIsInstance<StreamInfoItem>().mapNotNull(::track)
    }

    private fun track(i: StreamInfoItem): Track? {
        if (i.streamType == StreamType.LIVE_STREAM || i.streamType == StreamType.AUDIO_LIVE_STREAM) return null
        val id = (parseLink(i.url) as? Link.Video)?.id ?: return null
        return Track(id, i.name, i.uploaderName.orEmpty().removeSuffix(" - Topic"), i.duration.takeIf { it > 0 }?.toDouble())
    }

    /** «Mix» automático de YouTube, igual que en el PC. Fuera lo que pase de 15 minutos. */
    fun radio(id: String): List<Track> = friendly {
        open(Link.Mix(id, "RD$id")).filter { it.id != id && (it.duration ?: 0.0) <= 900 }
    }

    private fun open(link: Link): List<Track> = when (link) {
        is Link.Video -> {
            val e = service.getStreamExtractor("https://www.youtube.com/watch?v=${link.id}")
            e.fetchPage()
            listOf(Track(link.id, e.name, e.uploaderName.removeSuffix(" - Topic"), e.length.toDouble()))
        }
        is Link.Mix -> items("https://www.youtube.com/watch?v=${link.video}&list=${link.id}", 50)
        is Link.List -> items("https://www.youtube.com/playlist?list=${link.id}", 200)
    }

    private fun items(url: String, max: Int): List<Track> {
        val info = PlaylistInfo.getInfo(service, url)
        val out = info.relatedItems.mapNotNull(::track).toMutableList()
        var next = info.nextPage
        while (next != null && out.size < max) {
            val page = PlaylistInfo.getMoreItems(service, url, next)
            val new = page.items.mapNotNull(::track)
            if (new.isEmpty()) break
            out += new
            next = page.nextPage
        }
        if (out.isEmpty()) throw AppError("No he encontrado canciones en esa lista. ¿Es privada?")
        return out.distinctBy { it.id }.take(max)
    }

    fun suggestions(q: String): List<String> =
        runCatching { service.suggestionExtractor.suggestionList(q) }.getOrDefault(emptyList())
            .filter { it.isNotBlank() && !it.equals(q.trim(), ignoreCase = true) }.take(7)

    // ---- Enlaces ----

    sealed interface Link {
        data class Video(val id: String) : Link
        data class List(val id: String) : Link
        data class Mix(val video: String, val id: String) : Link
    }

    fun parseLink(text: String): Link? {
        val t = text.trim()
        if (t.any { it.isWhitespace() } || !(t.startsWith("https://") || t.startsWith("http://"))) return null
        val u = runCatching { URI(t) }.getOrNull() ?: return null
        val host = u.host?.lowercase() ?: return null
        if (host != "youtu.be" && host != "youtube.com" && !host.endsWith(".youtube.com")) return null
        val q = u.rawQuery.orEmpty().split('&').filter { '=' in it }
            .associate { it.substringBefore('=') to URLDecoder.decode(it.substringAfter('='), "UTF-8") }
        val parts = u.path.orEmpty().split('/').filter { it.isNotEmpty() }
        val video = when {
            host == "youtu.be" -> parts.firstOrNull()
            parts.firstOrNull() in setOf("shorts", "live", "embed") -> parts.getOrNull(1)
            else -> q["v"]
        }?.takeIf { it.length == 11 }
        val list = q["list"]?.takeIf { it.isNotEmpty() }
        return when {
            list != null && list.startsWith("RD") ->
                (video ?: list.takeLast(11).takeIf { list.length >= 13 })?.let { Link.Mix(it, list) }
            list != null -> Link.List(list)
            else -> video?.let { Link.Video(it) }
        }
    }

    // ---- Audio ----

    private class Cached(val url: String, val until: Long)

    private val cache = ConcurrentHashMap<String, Cached>()

    fun forget(id: String) { cache.remove(id) }

    /** URL directa del audio. Se guarda hasta que caduca, para no repetir peticiones. */
    fun audioUrl(id: String): String {
        cache[id]?.takeIf { it.until > System.currentTimeMillis() }?.let { return it.url }
        // Una petición a la vez por canción: el reproductor y una descarga pueden coincidir.
        synchronized(id.intern()) {
            cache[id]?.takeIf { it.until > System.currentTimeMillis() }?.let { return it.url }
            val url = friendly { extract(id) }
            cache[id] = Cached(url, expiry(url))
            return url
        }
    }

    private fun extract(id: String): String {
        val e = service.getStreamExtractor("https://www.youtube.com/watch?v=$id")
        e.fetchPage()
        val direct = e.audioStreams.filter { it.isUrl && it.deliveryMethod == DeliveryMethod.PROGRESSIVE_HTTP }
        // Pistas dobladas fuera, si se sabe cuál es la original.
        val own = direct.filter { it.audioTrackType == null || it.audioTrackType == AudioTrackType.ORIGINAL }.ifEmpty { direct }
        // AAC (m4a) primero: lo reproduce por hardware cualquier Android.
        val best = own.filter { it.format == MediaFormat.M4A }.maxByOrNull { it.averageBitrate }
            ?: own.maxByOrNull { it.averageBitrate }
            ?: throw AppError("YouTube no ha dado audio para esta canción.")
        return best.content
    }

    fun expiry(url: String): Long {
        val at = Regex("[?&]expire=(\\d+)").find(url)?.groupValues?.get(1)?.toLongOrNull()?.times(1000)
            ?: (System.currentTimeMillis() + 3_600_000)
        return at - 600_000
    }

    private inline fun <T> friendly(f: () -> T): T = try {
        f()
    } catch (e: AppError) {
        throw e
    } catch (e: Exception) {
        throw AppError(message(e), e)
    }

    private fun message(e: Exception): String = when (e) {
        is SignInConfirmNotBotException, is ReCaptchaException -> "YouTube está bloqueando esta conexión. Espera un rato o cambia de red."
        is AgeRestrictedContentException -> "YouTube pide iniciar sesión para esta canción."
        is GeographicRestrictionException -> "No disponible en tu país."
        is PrivateContentException -> "El vídeo es privado."
        is PaidContentException -> "Es contenido de pago."
        is ContentNotAvailableException -> "YouTube no deja reproducirla: ${e.message}"
        is java.net.UnknownHostException, is java.net.ConnectException -> "Sin conexión a internet."
        is java.net.SocketTimeoutException -> "YouTube tarda demasiado en responder."
        else -> "Fallo con YouTube: ${e.message ?: e.javaClass.simpleName}"
    }
}

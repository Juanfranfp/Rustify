package com.juanfran.rustify

import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Semaphore
import kotlinx.coroutines.sync.withPermit
import kotlinx.serialization.Serializable
import kotlinx.serialization.encodeToString
import okhttp3.Request
import java.io.File

@Serializable
data class LibraryData(
    val liked: List<Track> = emptyList(),
    val playlists: List<Playlist> = emptyList(),
    val history: List<Track> = emptyList(),
    val downloads: List<Track> = emptyList(),
)

/** Escribe primero a .tmp y luego renombra: un corte no deja el archivo a medias. */
fun File.writeAtomic(text: String) {
    val tmp = File("$path.tmp")
    tmp.writeText(text)
    if (!tmp.renameTo(this)) throw java.io.IOException("no se pudo renombrar")
}

/** Playlists, me gusta, historial y descargas. Todo en files/library.json. */
class Library(private val dir: File, private val scope: CoroutineScope, private val audioUrl: (String) -> String) {
    private val file = File(dir, "library.json")
    private val offline = File(dir, "offline").apply { mkdirs() }

    private val _data = MutableStateFlow(LibraryData())
    val data: StateFlow<LibraryData> = _data
    val progress = MutableStateFlow<Map<String, Float>>(emptyMap())
    val message = MutableStateFlow<String?>(null)
    private val slots = Semaphore(2)

    init {
        if (file.exists()) {
            runCatching { json.decodeFromString<LibraryData>(file.readText()) }
                .onSuccess { _data.value = it }
                .onFailure {
                    // Dañado: se aparta en vez de sobrescribirlo.
                    file.renameTo(File(dir, "library.danado.json"))
                    message.value = "La biblioteca estaba dañada. He guardado el archivo aparte y empiezo una nueva."
                }
        }
    }

    @Synchronized
    private fun edit(f: (LibraryData) -> LibraryData) {
        _data.update(f)
        runCatching { file.writeAtomic(json.encodeToString(_data.value)) }
            .onFailure { message.value = "No se ha podido guardar la biblioteca: ${it.message}" }
    }

    fun toggleLike(t: Track) = edit { d ->
        d.copy(liked = if (d.liked.any { it.id == t.id }) d.liked.filter { it.id != t.id } else listOf(t) + d.liked)
    }

    fun addPlaylist(name: String, tracks: List<Track> = emptyList()) = edit { it.copy(playlists = it.playlists + Playlist(name, tracks)) }
    fun removePlaylist(id: String) = edit { d -> d.copy(playlists = d.playlists.filter { it.id != id }) }
    fun rename(id: String, name: String) = editList(id) { it.copy(name = name) }
    fun add(t: Track, id: String) = editList(id) { p -> if (p.tracks.any { it.id == t.id }) p else p.copy(tracks = p.tracks + t) }
    fun removeFrom(id: String, t: Track) = editList(id) { p -> p.copy(tracks = p.tracks.filter { it.id != t.id }) }

    private fun editList(id: String, f: (Playlist) -> Playlist) =
        edit { d -> d.copy(playlists = d.playlists.map { if (it.id == id) f(it) else it }) }

    fun played(t: Track) = edit { d -> d.copy(history = (listOf(t) + d.history.filter { it.id != t.id }).take(200)) }

    // ---- Descargas ----

    fun offlineFile(id: String): File? = File(offline, "$id.m4a").takeIf { it.exists() }

    fun download(t: Track) {
        if (progress.value.containsKey(t.id) || offlineFile(t.id) != null) return
        progress.update { it + (t.id to 0f) }
        scope.launch(Dispatchers.IO) {
            slots.withPermit { // dos a la vez como mucho, para no saturar a YouTube
                runCatching { fetch(t) }
                    .onSuccess { edit { d -> d.copy(downloads = listOf(t) + d.downloads.filter { it.id != t.id }) } }
                    .onFailure { message.value = "No se ha descargado «${t.title}»: ${it.message}" }
            }
            progress.update { it - t.id }
        }
    }

    fun removeDownload(t: Track) {
        offlineFile(t.id)?.delete()
        edit { d -> d.copy(downloads = d.downloads.filter { it.id != t.id }) }
    }

    /** Por trozos de 1 MB: YouTube frena las descargas de una sola pieza. */
    private fun fetch(t: Track) {
        val url = audioUrl(t.id)
        val part = File(offline, "${t.id}.part")
        try {
            part.outputStream().use { out ->
                var done = 0L
                var total = Long.MAX_VALUE
                while (done < total) {
                    val req = Request.Builder().url(url).header("User-Agent", YouTube.streamUserAgent)
                        .header("Range", "bytes=$done-${done + (1 shl 20) - 1}").build()
                    YouTube.http.newCall(req).execute().use { r ->
                        if (r.code != 200 && r.code != 206) throw AppError("error ${r.code}")
                        val n = r.body!!.byteStream().copyTo(out)
                        if (n == 0L) throw AppError("respuesta vacía")
                        done += n
                        total = if (r.code == 200) done
                        else r.header("Content-Range")?.substringAfterLast('/')?.toLongOrNull() ?: throw AppError("respuesta sin tamaño")
                    }
                    progress.update { it + (t.id to (done.toFloat() / total)) }
                }
            }
            if (!part.renameTo(File(offline, "${t.id}.m4a"))) throw AppError("no se pudo guardar")
        } finally {
            part.delete()
        }
    }

    // ---- Importar del PC ----

    @Serializable
    private data class PcPlaylist(val name: String, val tracks: List<Track> = emptyList())

    @Serializable
    private data class PcData(val liked: List<Track>? = null, val playlists: List<PcPlaylist>? = null)

    /** Lee el data.json de Rustify para Windows. Suma, nunca borra. Devuelve (playlists nuevas, me gusta nuevos). */
    fun importPc(text: String): Pair<Int, Int> {
        val pc = runCatching { json.decodeFromString<PcData>(text) }.getOrNull()
        if (pc == null || (pc.liked == null && pc.playlists == null)) throw AppError("Ese archivo no es el data.json de Rustify.")
        var lists = 0
        var likes = 0
        edit { d ->
            val all = d.playlists.toMutableList()
            lists = 0
            for (p in pc.playlists.orEmpty()) {
                val i = all.indexOfFirst { it.name == p.name }
                if (i < 0) { all += Playlist(p.name, p.tracks); lists++ } else {
                    val have = all[i].tracks.map { it.id }.toSet()
                    all[i] = all[i].copy(tracks = all[i].tracks + p.tracks.filter { it.id !in have })
                }
            }
            val have = d.liked.map { it.id }.toSet()
            val new = pc.liked.orEmpty().filter { it.id !in have }
            likes = new.size
            d.copy(playlists = all, liked = d.liked + new)
        }
        return lists to likes
    }
}

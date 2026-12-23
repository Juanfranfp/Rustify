package com.juanfran.rustify

import android.app.Application
import android.content.Context
import android.net.Uri
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow

class App : Application() {
    override fun onCreate() {
        super.onCreate()
        YouTube.init()
        Graph.start(this)
    }
}

/** Piezas únicas de la app. Los `var` se sustituyen en las pruebas para no depender de YouTube. */
object Graph {
    lateinit var library: Library
        private set
    val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)

    /** Bloquean: se llaman desde hilos de carga. */
    @Volatile var audio: (String) -> Uri = { id -> library.offlineFile(id)?.let(Uri::fromFile) ?: Uri.parse(YouTube.audioUrl(id)) }
    @Volatile var radio: (String) -> List<Track> = YouTube::radio

    /** Último error de reproducción, para enseñarlo en pantalla. */
    val playError = MutableStateFlow<String?>(null)

    fun start(c: Context) {
        library = Library(c.filesDir, scope) { YouTube.audioUrl(it) }
    }
}

/** Ajustes que comparten la interfaz y el servicio. */
class Prefs(c: Context) {
    private val p = c.getSharedPreferences("ajustes", Context.MODE_PRIVATE)
    var autoplay: Boolean
        get() = p.getBoolean("autoplay", true)
        set(v) = p.edit().putBoolean("autoplay", v).apply()
    var shuffle: Boolean
        get() = p.getBoolean("shuffle", false)
        set(v) = p.edit().putBoolean("shuffle", v).apply()
    var source: Source
        get() = if (p.getString("source", "") == "YOUTUBE") Source.YOUTUBE else Source.MUSIC
        set(v) = p.edit().putString("source", v.name).apply()
}

package com.juanfran.rustify

import android.net.Uri
import android.os.SystemClock
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import java.util.Collections

val inst get() = InstrumentationRegistry.getInstrumentation()

fun t(n: Int, secs: Double = 4.0) = Track("id$n", "Canción de prueba $n", "Artista $n", secs)

/** Hace de YouTube con audios locales (m4a fragmentados, como los suyos). */
class FakeAudio(val file: String = "tono1.m4a", val bad: Set<String> = emptySet(), val badOnce: Set<String> = emptySet()) : (String) -> Uri {
    val calls: MutableList<String> = Collections.synchronizedList(mutableListOf())
    override fun invoke(id: String): Uri {
        val first = id !in calls
        calls += id
        if (id in bad || (first && id in badOnce)) throw AppError("bloqueado")
        val f = File(inst.targetContext.cacheDir, file)
        if (!f.exists()) inst.context.assets.open(file).use { i -> f.outputStream().use { i.copyTo(it) } }
        return Uri.fromFile(f)
    }
}

fun <T> onMain(f: () -> T): T {
    var r: Result<T>? = null
    inst.runOnMainSync { r = runCatching(f) }
    return r!!.getOrThrow()
}

/** Lo que se añade a un fallo para entenderlo. */
var describe: () -> String = { "" }

fun waitFor(secs: Int, what: String, ok: () -> Boolean) {
    val end = SystemClock.elapsedRealtime() + secs * 1000
    while (SystemClock.elapsedRealtime() < end) { if (onMain(ok)) return; SystemClock.sleep(50) }
    throw AssertionError("no ocurrió: $what · ${onMain(describe)}")
}

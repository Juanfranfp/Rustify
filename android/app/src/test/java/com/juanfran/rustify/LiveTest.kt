package com.juanfran.rustify

import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import okhttp3.Request
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.Assume.assumeTrue
import java.nio.file.Files

/** Contra YouTube de verdad: solo con LIVE=1. YouTube suele bloquear los servidores, así que un fallo aquí no implica un fallo en casa. */
class LiveTest {
    private val queen = "fJ9rUzIMcZQ"

    @Before fun setup() { assumeTrue(System.getenv("LIVE") == "1"); YouTube.init() }

    @Test fun searchMusic() {
        val r = YouTube.search("queen bohemian rhapsody", Source.MUSIC)
        println("LIVE música: ${r.size} ${r.take(3)}")
        assertTrue(r.any { it.artist.contains("Queen") && (it.duration ?: 0.0) > 300 })
    }

    @Test fun searchYouTube() {
        val r = YouTube.search("queen bohemian rhapsody", Source.YOUTUBE)
        println("LIVE youtube: ${r.size} ${r.take(3)}")
        assertTrue(r.size > 3)
    }

    @Test fun radio() {
        val r = YouTube.radio(queen)
        println("LIVE radio: ${r.size} ${r.take(3)}")
        assertTrue(r.size > 5)
    }

    @Test fun longPlaylist() {
        val r = YouTube.search("https://www.youtube.com/playlist?list=PLFgquLnL59alCl_2TQvOiD5Vgm1hCaGSI", Source.MUSIC)
        println("LIVE lista: ${r.size} ${r.take(2)}")
        assertTrue(r.size > 100)
    }

    @Test fun suggestionsAndLyrics() {
        val s = YouTube.suggestions("daft pu")
        println("LIVE sugerencias: $s")
        val l = Lyrics.fetch(Track(queen, "Bohemian Rhapsody", "Queen", 355.0))
        println("LIVE letra: ${(l as? Lyrics.Synced)?.lines?.size ?: l}")
        assertTrue(s.isNotEmpty() && l is Lyrics.Synced)
    }

    @Test fun audio() {
        val url = YouTube.audioUrl(queen)
        println("LIVE audio: " + Regex("[?&](c|itag|mime|dur|clen)=([^&]*)").findAll(url).joinToString { it.value })
        for (range in listOf(null, "bytes=0-", "bytes=0-1048575", "bytes=3000000-")) {
            val t0 = System.nanoTime()
            val req = Request.Builder().url(url).header("User-Agent", YouTube.streamUserAgent).apply { range?.let { header("Range", it) } }.build()
            YouTube.http.newCall(req).execute().use { r ->
                val n = r.body!!.bytes().size
                val s = (System.nanoTime() - t0) / 1e9
                println("LIVE rango $range: ${r.code}, $n bytes en ${"%.1f".format(s)} s")
                assertTrue("código ${r.code} con $range", r.code in 200..206)
            }
        }
    }

    @Test fun download() {
        val dir = Files.createTempDirectory("r").toFile()
        val lib = Library(dir, CoroutineScope(Dispatchers.Default)) { YouTube.audioUrl(it) }
        lib.download(Track(queen, "Bohemian Rhapsody", "Queen", 355.0))
        val end = System.currentTimeMillis() + 90_000
        while (lib.progress.value.isNotEmpty() && System.currentTimeMillis() < end) Thread.sleep(200)
        println("LIVE descarga: ${lib.offlineFile(queen)?.length()} bytes, aviso: ${lib.message.value}")
        assertTrue((lib.offlineFile(queen)?.length() ?: 0) > 2_000_000)
    }
}

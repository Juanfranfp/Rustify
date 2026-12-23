package com.juanfran.rustify

import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.File

class CoreTest {
    @get:Rule val tmp = TemporaryFolder()
    private fun lib() = Library(tmp.root, CoroutineScope(Dispatchers.Unconfined)) { error("sin red") }

    /** Formato exacto que escribe src/store.rs en Windows. */
    private val pc = """{"discord_client_id":"","volume":70.0,"repeat":"Off","eq":[0.0,0.0],
        "liked":[{"id":"a","title":"A","artist":"X","duration":null}],
        "playlists":[{"name":"Rock","tracks":[{"id":"b","title":"B","artist":"Y","duration":12.0}]}]}"""

    @Test fun importFromPc() {
        val l = lib()
        assertEquals(1 to 1, l.importPc(pc))
        assertEquals("importar dos veces no duplica", 0 to 0, l.importPc(pc))
        assertEquals("se guarda en disco", "B", lib().data.value.playlists.single().tracks.single().title)
        assertThrows(AppError::class.java) { l.importPc("{}") }
        assertThrows(AppError::class.java) { l.importPc("no es json") }
    }

    @Test fun damagedLibraryIsKept() {
        File(tmp.root, "library.json").writeText("basura")
        val l = lib()
        assertNotNull(l.message.value)
        assertEquals("basura", File(tmp.root, "library.danado.json").readText())
    }

    @Test fun libraryEdits() {
        val l = lib()
        val t = Track("a", "A")
        l.toggleLike(t); l.addPlaylist("P", listOf(t))
        val id = l.data.value.playlists[0].id
        l.add(t, id); l.add(Track("b", "B"), id); l.rename(id, "Q"); l.removeFrom(id, t)
        l.played(t); l.played(Track("b", "B")); l.played(t)
        with(lib().data.value) {
            assertEquals(listOf(t), liked)
            assertEquals("Q", playlists[0].name)
            assertEquals(listOf("b"), playlists[0].tracks.map { it.id })
            assertEquals(listOf("a", "b"), history.map { it.id })
        }
    }

    @Test fun links() {
        fun p(s: String) = YouTube.parseLink(s)
        assertEquals(YouTube.Link.Video("dQw4w9WgXcQ"), p("https://youtu.be/dQw4w9WgXcQ?si=1"))
        assertEquals(YouTube.Link.Video("dQw4w9WgXcQ"), p("https://youtube.com/shorts/dQw4w9WgXcQ"))
        assertEquals(YouTube.Link.List("PL1"), p("https://music.youtube.com/watch?v=dQw4w9WgXcQ&list=PL1"))
        assertEquals(YouTube.Link.Mix("dQw4w9WgXcQ", "RDdQw4w9WgXcQ"), p("https://www.youtube.com/watch?v=dQw4w9WgXcQ&list=RDdQw4w9WgXcQ"))
        assertNull(p("https://evilyoutube.com/watch?v=dQw4w9WgXcQ"))
        assertNull(p("queen bohemian rhapsody"))
        assertNull(p("https://open.spotify.com/track/1"))
    }

    @Test fun lyrics() {
        assertEquals(listOf(0.0, 12.5, 62.0), Lyrics.parseLrc("[00:12.50] Hola\n[01:02.00]Adiós\n[00:00.00]").map { it.time })
        assertEquals("Myke Towers" to "TE IMAGINO", Lyrics.cleanTitle(Track("x", "Myke Towers - TE IMAGINO (Official Video)", "MykeTowersVEVO")))
        val c = listOf(Lyrics.Candidate(100.0, syncedLyrics = "[00:01.00]mal"), Lyrics.Candidate(200.0, plainLyrics = "bien"))
        assertEquals(Lyrics.Plain("bien"), Lyrics.pick(c, 201.0))
    }

    @Test fun misc() {
        assertEquals("1:01:01", formatTime(3661.0))
        assertEquals("--:--", formatTime(null))
        assertEquals(1_999_999_400_000, YouTube.expiry("https://x/videoplayback?a=1&expire=2000000000&b=2"))
    }
}

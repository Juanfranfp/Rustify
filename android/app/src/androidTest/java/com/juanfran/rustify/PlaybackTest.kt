package com.juanfran.rustify

import android.app.Activity
import android.app.ActivityManager
import android.content.Context
import android.content.Intent
import android.os.SystemClock
import androidx.media3.common.Player
import androidx.test.ext.junit.runners.AndroidJUnit4
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import java.io.File

/** Servicio y reproductor reales, sin tocar YouTube. El APK final lo prueba prueba_final.py. */
@RunWith(AndroidJUnit4::class)
class PlaybackTest {
    private val ctx get() = inst.targetContext
    private lateinit var p: PlayerState
    private var screen: Activity? = null

    @Before fun setup() {
        close()
        File(ctx.filesDir, "session.json").delete()
        Prefs(ctx).apply { autoplay = false; shuffle = false }
        Graph.playError.value = null
        Graph.radio = { emptyList() }
        open()
        describe = { "suena=${p.isPlaying} carga=${p.isLoading} pos=${p.position} i=${p.index} cola=${p.queue.size} error=${Graph.playError.value}" }
    }

    /** Con la app en pantalla: Android 15 no da el sonido a quien no se ve ni está sonando ya. */
    private fun open() {
        screen = inst.startActivitySync(Intent(ctx, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
        p = onMain { PlayerState(ctx).also { it.connect() } }
    }

    /** Como quien pausa y quita la app de las recientes: el servicio tiene que acabar cerrándose. */
    @Suppress("DEPRECATION")
    private fun close() {
        val am = ctx.getSystemService(Context.ACTIVITY_SERVICE) as ActivityManager
        if (::p.isInitialized) {
            onMain { if (p.isPlaying || p.isLoading) p.toggle() }
            waitFor(5, "pausa para cerrar") { !p.isPlaying && !p.isLoading }
        }
        onMain { am.appTasks.forEach { it.finishAndRemoveTask() }; if (::p.isInitialized) p.disconnect() }
        screen = null
        waitFor(10, "se cierra el servicio") { am.getRunningServices(50).none { it.service.className == PlaybackService::class.java.name } }
        SystemClock.sleep(500)
    }

    @After fun end() {
        close()
    }

    private fun play(vararg n: Int) = onMain { p.play(n.map { t(it) }) }

    @Test fun playsWholeQueueAndStops() {
        val a = FakeAudio(); Graph.audio = a
        play(1, 2, 3)
        waitFor(15, "suena") { p.isPlaying && p.position > 0.5 }
        waitFor(10, "pasa a la 2") { p.index == 1 }
        waitFor(10, "pasa a la 3") { p.index == 2 }
        waitFor(10, "se para al final") { !p.isPlaying && !p.isLoading }
        assertEquals("una petición por canción", listOf("id1", "id2", "id3"), a.calls.toList())
        assertEquals(listOf("id3", "id2", "id1"), Graph.library.data.value.history.take(3).map { it.id })
        onMain { p.toggle() }
        waitFor(5, "al dar a Play tras el final vuelve a sonar") { p.isPlaying }
    }

    @Test fun radioContinues() {
        Graph.audio = FakeAudio()
        Graph.radio = { listOf(t(1), t(2)) }
        Prefs(ctx).autoplay = true
        play(1)
        waitFor(15, "sigue la radio") { p.index == 1 && p.isPlaying }
        assertEquals("no repite la que ya sonó", listOf("id1", "id2"), onMain { p.queue.map { it.id } })
    }

    @Test fun controls() {
        Graph.audio = FakeAudio()
        play(1, 2)
        waitFor(15, "suena") { p.isPlaying }
        onMain { p.toggle() }
        waitFor(3, "pausa") { !p.isPlaying }
        onMain { p.seek(2.0) }
        waitFor(3, "salta a 2 s") { p.position in 1.9..2.2 }
        onMain { p.toggle() }
        waitFor(3, "sigue") { p.isPlaying && p.position > 2.0 }
        onMain { p.next() }
        waitFor(5, "siguiente") { p.index == 1 && p.isPlaying }
        onMain { p.previous() }
        waitFor(5, "anterior") { p.index == 0 }
        onMain { p.cycleRepeat(); p.cycleRepeat() }
        waitFor(3, "repetir una") { p.repeat == Player.REPEAT_MODE_ONE }
        onMain { p.seek(3.5) }
        waitFor(5, "vuelve a empezar la misma") { p.index == 0 && p.isPlaying && p.position in 0.1..2.0 }
        onMain { p.cycleRepeat() }
    }

    @Test fun shuffleAndQueueEdits() {
        Graph.audio = FakeAudio()
        onMain { p.play((1..20).map { t(it) }, 3) }
        waitFor(15, "suena") { p.isPlaying && p.queue.size == 20 }
        val rest = onMain { p.queue.drop(4).map { it.id } }
        onMain { p.toggleShuffle() }
        waitFor(5, "baraja lo que queda") { p.queue.drop(4).map { it.id }.let { it != rest && it.toSet() == rest.toSet() } }
        assertEquals("la que suena no cambia", "id4", onMain { p.current?.id })
        onMain { p.toggleShuffle() }
        waitFor(5, "recupera el orden") { p.queue.drop(4).map { it.id } == rest }
        onMain { p.playNext(t(99)) }
        waitFor(3, "a continuación") { p.queue[p.index + 1].id == "id99" }
        onMain { p.remove(p.index + 1) }
        waitFor(3, "quitar") { p.queue.none { it.id == "id99" } }
    }

    @Test fun expiredUrlIsRetriedOnce() {
        val a = FakeAudio(badOnce = setOf("id1")); Graph.audio = a
        play(1)
        waitFor(15, "se recupera") { p.isPlaying && p.position > 0.3 }
        assertEquals(listOf("id1", "id1"), a.calls.toList())
        assertEquals(null, Graph.playError.value)
    }

    /** Con YouTube bloqueando, se para: el PC repetía la petición sin límite. */
    @Test fun blockedStopsAfterThreeTracks() {
        val a = FakeAudio(bad = (1..9).map { "id$it" }.toSet()); Graph.audio = a
        play(1, 2, 3, 4, 5, 6, 7, 8, 9)
        waitFor(20, "se rinde") { Graph.playError.value != null && !p.isLoading && p.index == 2 }
        SystemClock.sleep(2000)
        assertEquals("3 canciones x 2 intentos", 6, a.calls.size)
        assertEquals("bloqueado", Graph.playError.value)
        assertFalse(onMain { p.isPlaying })
    }

    /** Si falla la preparación de la siguiente, no se repite mientras suena la actual. */
    @Test fun failedPreloadIsNotRepeated() {
        val a = FakeAudio(bad = setOf("id2")); Graph.audio = a
        play(1, 2)
        var heard = 0.0
        waitFor(15, "pasa a la 2") { if (p.index == 0) heard = maxOf(heard, p.position); p.index == 1 }
        assertTrue("la 1 suena casi entera: $heard", heard > 2.8)
        waitFor(5, "se rinde") { Graph.playError.value == "bloqueado" && !p.isLoading }
        SystemClock.sleep(2000)
        assertEquals("a la 1 no se le vuelve a pedir", listOf("id1", "id2", "id2"), a.calls.toList())
    }

    @Test fun sessionIsRestoredPaused() {
        Graph.audio = FakeAudio()
        play(1, 2)
        waitFor(15, "suena") { p.position > 1 }
        onMain { p.toggle() }
        waitFor(3, "pausa") { !p.isPlaying }
        close()
        val a = FakeAudio(); Graph.audio = a
        open()
        waitFor(5, "recupera la cola") { p.queue.size == 2 }
        assertTrue(onMain { p.position } > 0.9)
        SystemClock.sleep(1000)
        assertEquals("no pide nada hasta dar a Play", 0, a.calls.size)
        onMain { p.toggle() }
        waitFor(5, "retoma") { p.isPlaying && p.position > 1 }
    }
}

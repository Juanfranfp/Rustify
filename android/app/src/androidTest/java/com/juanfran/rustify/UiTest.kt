package com.juanfran.rustify

import android.content.Intent
import android.os.SystemClock
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.uiautomator.By
import androidx.test.uiautomator.UiDevice
import androidx.test.uiautomator.Until
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import java.io.File

/** Recorre la app como lo haría una persona y saca capturas. */
@RunWith(AndroidJUnit4::class)
class UiTest {
    private val d = UiDevice.getInstance(inst)
    private val shots = File(if (android.os.Build.VERSION.SDK_INT < 23) inst.targetContext.filesDir else inst.targetContext.getExternalFilesDir(null), "shots").apply { mkdirs() }

    private fun shot(name: String) { SystemClock.sleep(700); d.takeScreenshot(File(shots, "$name.png")) }
    private fun fallo() {
        val main = android.os.Looper.getMainLooper().thread.stackTrace.take(25).joinToString("\n  ")
        val tree = java.io.ByteArrayOutputStream().also { o -> runCatching { d.dumpWindowHierarchy(o) }.onFailure { o.write("$it".toByteArray()) } }
        println("HILO PRINCIPAL:\n  $main\nPANTALLA: ${Regex("(?:text|content-desc)=\"([^\"]+)\"").findAll(tree.toString()).map { it.groupValues[1] }.toList()} (${tree.size()} bytes)")
        println("VENTANAS: " + inst.uiAutomation.windows.map { it.toString().take(200) })
        shot("fallo")
    }
    private fun find(text: String) = d.wait(Until.findObject(By.text(text)), 10_000).also { if (it == null) fallo(); assertNotNull("no aparece «$text»", it) }
    private fun desc(text: String) = d.wait(Until.findObject(By.desc(text)), 10_000).also { if (it == null) fallo(); assertNotNull("no aparece [$text]", it) }
    private fun tag(id: String) = d.wait(Until.findObject(By.res(id)), 10_000).also { if (it == null) fallo(); assertNotNull("no aparece #$id", it) }
    private fun number() = tag("titulo").text.substringAfterLast(' ').toInt()
    /** Segundos desde el principio de la primera canción (duran 60 s), por si el emulador va lento. */
    private fun secs() = (number() - 1) * 60 + tag("tiempo").text.split(":").fold(0) { a, s -> a * 60 + s.toInt() }

    @Test fun mainFlow() {
        val ctx = inst.targetContext
        Graph.audio = FakeAudio("demo.m4a")
        Prefs(ctx).apply { autoplay = false; shuffle = false }
        Graph.library.data.value.playlists.forEach { Graph.library.removePlaylist(it.id) }
        Graph.library.addPlaylist("Para el coche", (1..6).map { t(it, 60.0) })
        d.wakeUp()
        d.pressHome()
        // Sin animación: Android 5 da a las pruebas la posición de la ventana a mitad de abrirse.
        ctx.startActivity(ctx.packageManager.getLaunchIntentForPackage(ctx.packageName)!!.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TASK or Intent.FLAG_ACTIVITY_NO_ANIMATION))

        find("YouTube Music"); shot("1-buscar")
        find("Biblioteca").click(); find("Para el coche"); shot("2-biblioteca")
        find("Para el coche").click(); find("Aleatorio"); find("Reproducir").click()
        desc("Reproductor"); desc("Pausa"); shot("3-playlist")
        desc("Reproductor").click()
        assertEquals("Canción de prueba 1", tag("titulo").text)
        SystemClock.sleep(3000)
        assertTrue("el tiempo avanza", secs() >= 2)
        shot("4-reproductor")

        // Fuera de la app y con la pantalla apagada 15 s: tiene que haber seguido.
        val before = secs()
        d.pressHome(); SystemClock.sleep(1000); d.sleep()
        SystemClock.sleep(15_000)
        d.wakeUp(); d.executeShellCommand("wm dismiss-keyguard"); d.pressMenu()
        d.openNotification(); shot("5-notificacion"); d.pressBack()
        ctx.startActivity(ctx.packageManager.getLaunchIntentForPackage(ctx.packageName)!!.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_NO_ANIMATION))
        val after = secs()
        assertTrue("se paró en segundo plano: $before -> $after", after - before >= 14)

        val n = number()
        desc("Siguiente").click()
        assertTrue("pasa a la siguiente", d.wait(Until.hasObject(By.text("Canción de prueba ${n + 1}")), 8000))
        find("Cola").click(); find("Canción de prueba ${n + 2}"); shot("6-cola")
        d.setOrientationLeft(); shot("7-horizontal"); d.setOrientationNatural()
        desc("Pausa").click(); desc("Reproducir")
    }
}

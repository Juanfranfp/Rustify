package com.juanfran.rustify

import android.content.Intent
import android.graphics.Color
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.runtime.mutableStateOf
import com.juanfran.rustify.ui.RustifyUi

class MainActivity : ComponentActivity() {
    private lateinit var player: PlayerState
    private val shared = mutableStateOf<String?>(null)

    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        enableEdgeToEdge(SystemBarStyle.dark(Color.TRANSPARENT), SystemBarStyle.dark(Color.TRANSPARENT))
        player = PlayerState(this)
        if (state == null) read(intent)
        setContent { RustifyUi(player, shared.value) { shared.value = null } }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        read(intent)
    }

    /** Enlace compartido desde YouTube: el texto puede traer el título delante. */
    private fun read(i: Intent) {
        if (i.action != Intent.ACTION_SEND) return
        shared.value = i.getStringExtra(Intent.EXTRA_TEXT)?.split(Regex("\\s+"))?.firstOrNull { YouTube.parseLink(it) != null }
    }

    override fun onStart() { super.onStart(); player.connect() }
    override fun onStop() { player.disconnect(); super.onStop() }
}

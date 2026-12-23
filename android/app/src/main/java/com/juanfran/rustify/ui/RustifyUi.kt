package com.juanfran.rustify.ui

import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.focusable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.IconButton
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.testTagsAsResourceId
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.juanfran.rustify.Graph
import com.juanfran.rustify.PlayerState
import com.juanfran.rustify.R

@Composable
fun RustifyUi(player: PlayerState, shared: String?, sharedDone: () -> Unit) = MaterialTheme(Colors) {
    // Fuera de un Surface el texto sale negro: el reproductor a pantalla completa no tiene ninguno.
    CompositionLocalProvider(LocalContentColor provides Color.White) { Content(player, shared, sharedDone) }
}

@Composable
private fun Content(player: PlayerState, shared: String?, sharedDone: () -> Unit) {
    var tab by rememberSaveable { mutableIntStateOf(0) }
    var open by rememberSaveable { mutableStateOf(false) }
    val message by Graph.library.message.collectAsStateWithLifecycle()
    val keep = rememberSaveableStateHolder()

    LaunchedEffect(shared) { if (shared != null) { tab = 0; open = false } }

    Box(Modifier.fillMaxSize().background(Ink).semantics { testTagsAsResourceId = true }) {
        // Android 5-8 da el foco al primer elemento que lo admita: sin esto, abre el teclado al arrancar.
        Box(Modifier.size(1.dp).focusable())
        Scaffold(
            containerColor = Ink,
            bottomBar = {
                Column {
                    if (player.current != null) MiniPlayer(player) { open = true }
                    NavigationBar(containerColor = Ink) {
                        listOf("Buscar" to R.drawable.i_search, "Biblioteca" to R.drawable.i_library, "Ajustes" to R.drawable.i_tune).forEachIndexed { i, (name, icon) ->
                            NavigationBarItem(tab == i, { tab = i }, { Ico(icon, null) }, label = { Text(name) })
                        }
                    }
                }
            },
        ) { pad ->
            Box(Modifier.padding(pad).consumeWindowInsets(pad).fillMaxSize(), Alignment.TopCenter) {
                // En tabletas y en horizontal las filas no se estiran sin límite.
                Box(Modifier.widthIn(max = 840.dp).fillMaxSize()) {
                    keep.SaveableStateProvider(tab) {
                        when (tab) {
                            0 -> SearchScreen(player, shared, sharedDone)
                            1 -> LibraryScreen(player)
                            else -> SettingsScreen()
                        }
                    }
                }
            }
        }
        AnimatedVisibility(open && player.current != null, enter = slideInVertically { it }, exit = slideOutVertically { it }) {
            BackHandler { open = false }
            NowPlaying(player) { open = false }
        }
    }
    message?.let {
        AlertDialog({ Graph.library.message.value = null }, { TextButton({ Graph.library.message.value = null }) { Text("Vale") } }, text = { Text(it) })
    }
}

@Composable
private fun MiniPlayer(player: PlayerState, open: () -> Unit) {
    val t = player.current ?: return
    val error by Graph.playError.collectAsStateWithLifecycle()
    Row(
        Modifier.padding(horizontal = 8.dp).fillMaxWidth().clip(RoundedCornerShape(14.dp)).background(Panel)
            .clickable(onClickLabel = "Abrir reproductor", onClick = open).semantics { contentDescription = "Reproductor" }.padding(8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Cover(t.id, Modifier.size(40.dp), 6.dp)
        Column(Modifier.weight(1f).padding(horizontal = 12.dp)) {
            Text(t.title, maxLines = 1, overflow = TextOverflow.Ellipsis, fontWeight = FontWeight.SemiBold)
            Text(error ?: t.artist, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodySmall, color = if (error != null) Pink else Dim)
        }
        PlayPause(player, 28)
        IconButton(player::next) { Ico(R.drawable.i_next, "Siguiente") }
    }
}

@Composable
fun PlayPause(player: PlayerState, icon: Int, modifier: Modifier = Modifier) {
    IconButton(player::toggle, modifier) {
        when {
            player.isLoading -> CircularProgressIndicator(Modifier.size(icon.dp), strokeWidth = 2.dp)
            player.isPlaying -> Ico(R.drawable.i_pause, "Pausa", icon.dp)
            else -> Ico(R.drawable.i_play, "Reproducir", icon.dp)
        }
    }
}

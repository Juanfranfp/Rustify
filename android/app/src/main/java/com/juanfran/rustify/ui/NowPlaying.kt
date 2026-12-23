package com.juanfran.rustify.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Slider
import androidx.compose.material3.Tab
import androidx.compose.material3.TabRow
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableDoubleStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.media3.common.Player
import com.juanfran.rustify.Graph
import com.juanfran.rustify.Lyrics
import com.juanfran.rustify.PlayerState
import com.juanfran.rustify.R
import com.juanfran.rustify.Track
import com.juanfran.rustify.formatTime
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext

@Composable
fun NowPlaying(player: PlayerState, close: () -> Unit) {
    val t = player.current ?: return
    var page by rememberSaveable { mutableIntStateOf(0) }
    var time by remember { mutableDoubleStateOf(player.position) }
    LaunchedEffect(player) { while (true) { time = player.position; delay(250) } } // solo con esta pantalla abierta

    BoxWithConstraints(
        Modifier.fillMaxSize().background(Brush.verticalGradient(listOf(Color(0xFF45243F), Ink, Ink)))
            .clickable(remember { MutableInteractionSource() }, null) {} // que no se pulse lo de detrás
            .safeDrawingPadding(),
    ) {
        val wide = maxWidth > maxHeight
        @Composable fun pages(m: Modifier) = Column(m) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                IconButton(close) { Ico(R.drawable.i_down, "Cerrar reproductor", 28.dp) }
                TabRow(page, Modifier.weight(1f).padding(end = 48.dp), containerColor = Color.Transparent, divider = {}) {
                    listOf("Portada", "Letra", "Cola").forEachIndexed { i, n -> Tab(page == i, { page = i }, text = { Text(n) }) }
                }
            }
            Box(Modifier.fillMaxSize().padding(horizontal = 24.dp, vertical = 12.dp), Alignment.Center) {
                when (page) {
                    0 -> Cover(t.id, Modifier.aspectRatio(1f, matchHeightConstraintsFirst = wide), 20.dp)
                    1 -> LyricsPage(t, time, player::seek)
                    else -> QueuePage(player)
                }
            }
        }
        if (wide) Row(Modifier.fillMaxSize(), verticalAlignment = Alignment.CenterVertically) {
            pages(Modifier.weight(1f).fillMaxHeight())
            Controls(player, t, time, Modifier.weight(1f).verticalScroll(rememberScrollState()))
        } else Column(Modifier.fillMaxSize(), horizontalAlignment = Alignment.CenterHorizontally) {
            pages(Modifier.weight(1f).widthIn(max = 640.dp))
            Controls(player, t, time, Modifier.widthIn(max = 640.dp))
        }
    }
}

@Composable
private fun Controls(player: PlayerState, t: Track, time: Double, modifier: Modifier) {
    val data by Graph.library.data.collectAsStateWithLifecycle()
    val error by Graph.playError.collectAsStateWithLifecycle()
    val ctx = LocalContext.current
    val liked = data.liked.any { it.id == t.id }
    var drag by remember { mutableStateOf<Float?>(null) }
    val total = player.duration.toFloat().coerceAtLeast(1f)

    Column(modifier.padding(24.dp, 8.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Text(t.title, Modifier.testTag("titulo"), style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.Bold, maxLines = 2, overflow = TextOverflow.Ellipsis)
                Text(t.artist, color = Dim, maxLines = 1, overflow = TextOverflow.Ellipsis)
                error?.let { Text(it, color = Pink, style = MaterialTheme.typography.bodySmall) }
            }
            IconButton({ Graph.library.toggleLike(t) }) {
                Ico(if (liked) R.drawable.i_heart else R.drawable.i_heart_empty, if (liked) "Quitar me gusta" else "Me gusta", 28.dp, if (liked) Pink else Color.White)
            }
        }
        Slider(
            (drag ?: time.toFloat()).coerceIn(0f, total), { drag = it }, Modifier.semantics { contentDescription = "Posición" },
            valueRange = 0f..total, onValueChangeFinished = { drag?.let { player.seek(it.toDouble()) }; drag = null },
        )
        Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween) {
            Text(formatTime(drag?.toDouble() ?: time), Modifier.testTag("tiempo"), color = Dim, style = MaterialTheme.typography.bodySmall)
            Text(formatTime(player.duration), color = Dim, style = MaterialTheme.typography.bodySmall)
        }
        Row(Modifier.fillMaxWidth().padding(vertical = 4.dp), Arrangement.SpaceBetween, Alignment.CenterVertically) {
            IconButton(player::toggleShuffle, Modifier.semantics { stateDescription = if (player.shuffle) "Activado" else "Desactivado" }) {
                Ico(R.drawable.i_shuffle, "Aleatorio", tint = if (player.shuffle) Pink else Dim)
            }
            IconButton(player::previous, Modifier.size(56.dp)) { Ico(R.drawable.i_prev, "Anterior", 36.dp) }
            PlayPause(player, 56, Modifier.size(72.dp))
            IconButton(player::next, Modifier.size(56.dp)) { Ico(R.drawable.i_next, "Siguiente", 36.dp) }
            IconButton(player::cycleRepeat) {
                val one = player.repeat == Player.REPEAT_MODE_ONE
                Ico(if (one) R.drawable.i_repeat_one else R.drawable.i_repeat, if (one) "Repetir una" else if (player.repeat == Player.REPEAT_MODE_ALL) "Repetir todo" else "Repetir: no",
                    tint = if (player.repeat == Player.REPEAT_MODE_OFF) Dim else Pink)
            }
        }
        Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween, Alignment.CenterVertically) {
            var speeds by remember { mutableStateOf(false) }
            var sleeps by remember { mutableStateOf(false) }
            fun name(s: Float) = (if (s == s.toInt().toFloat()) "${s.toInt()}" else "$s".replace('.', ',')) + "×"
            Box {
                TextButton({ speeds = true }, Modifier.semantics { contentDescription = "Velocidad ${name(player.speed)}" }) { Text(name(player.speed), color = Dim) }
                DropdownMenu(speeds, { speeds = false }) {
                    listOf(0.75f, 1f, 1.25f, 1.5f, 2f).forEach { s -> DropdownMenuItem({ Text(name(s)) }, { player.setRate(s); speeds = false }) }
                }
            }
            Box {
                IconButton({ sleeps = true }) { Ico(R.drawable.i_moon, "Temporizador para dormir", tint = if (PlayerState.sleepAt != null) Pink else Dim) }
                DropdownMenu(sleeps, { sleeps = false }) {
                    listOf(15, 30, 45, 60, 90).forEach { m -> DropdownMenuItem({ Text("$m minutos") }, { PlayerState.sleep(ctx, m); sleeps = false }) }
                    if (PlayerState.sleepAt != null) DropdownMenuItem({ Text("Desactivar") }, { PlayerState.sleep(ctx, null); sleeps = false })
                }
            }
        }
    }
}

@Composable
private fun LyricsPage(t: Track, time: Double, seek: (Double) -> Unit) {
    val lyrics by produceState<Lyrics?>(null, t.id) { value = null; value = withContext(Dispatchers.IO) { Lyrics.fetch(t) } }
    when (val l = lyrics) {
        null -> CircularProgressIndicator()
        Lyrics.None -> Text("No hay letra para esta canción.", color = Dim)
        is Lyrics.Plain -> Text(l.text, Modifier.fillMaxSize().verticalScroll(rememberScrollState()), style = MaterialTheme.typography.titleMedium)
        is Lyrics.Synced -> {
            val now = l.lines.indexOfLast { it.time <= time + 0.2 }
            val list = rememberLazyListState()
            LaunchedEffect(now) { if (now >= 0) list.animateScrollToItem(now, -250) }
            LazyColumn(Modifier.fillMaxSize(), list, contentPadding = PaddingValues(vertical = 24.dp)) {
                itemsIndexed(l.lines) { i, line ->
                    Text(line.text.ifEmpty { "♪" }, Modifier.fillMaxWidth().clickable { seek(line.time) }.padding(vertical = 8.dp),
                        style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.Bold, color = if (i == now) Color.White else Color.White.copy(alpha = 0.4f))
                }
            }
        }
    }
}

@Composable
private fun QueuePage(player: PlayerState) {
    val from = player.index + 1
    val rest = player.queue.drop(from)
    LazyColumn(Modifier.fillMaxSize()) {
        if (rest.isEmpty()) item { Text("No hay más canciones en la cola.", color = Dim) }
        itemsIndexed(rest) { i, t ->
            Row(Modifier.fillMaxWidth().clickable { player.jump(from + i) }.padding(vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
                Cover(t.id, Modifier.size(44.dp), 6.dp)
                Column(Modifier.weight(1f).padding(horizontal = 12.dp)) {
                    Text(t.title, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    Text(t.artist, color = Dim, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodySmall)
                }
                IconButton({ player.remove(from + i) }) { Ico(R.drawable.i_close, "Quitar de la cola", 20.dp, Dim) }
            }
        }
    }
}

package com.juanfran.rustify.ui

import android.content.Intent
import android.graphics.Bitmap
import androidx.annotation.DrawableRes
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import coil3.compose.AsyncImage
import coil3.request.ImageRequest
import coil3.request.transformations
import coil3.size.Size
import coil3.transform.Transformation
import com.juanfran.rustify.Graph
import com.juanfran.rustify.PlayerState
import com.juanfran.rustify.R
import com.juanfran.rustify.Track
import com.juanfran.rustify.formatTime

// Los colores de la versión de Windows (src/theme.rs)
val Ink = Color(0xFF12121A)
val Panel = Color(0xFF1F1F2B)
val Pink = Color(0xFFFF4D79)
val Dim = Color(0xFFB2B2C0)

val Colors = darkColorScheme(
    primary = Pink, onPrimary = Color.White, secondary = Pink, secondaryContainer = Color(0xFF47283A), onSecondaryContainer = Color.White,
    background = Ink, surface = Ink, onBackground = Color(0xFFF5F5FA), onSurface = Color(0xFFF5F5FA), onSurfaceVariant = Dim,
    surfaceVariant = Panel, surfaceContainer = Panel, surfaceContainerLow = Panel, surfaceContainerHigh = Color(0xFF292938),
    surfaceContainerHighest = Color(0xFF333344), outline = Color(0xFF6D6D80), outlineVariant = Color(0xFF3A3A4A),
)

@Composable
fun Ico(@DrawableRes id: Int, label: String?, size: Dp = 24.dp, tint: Color = LocalContentColor.current) =
    Icon(painterResource(id), label, Modifier.size(size), tint)

/** hqdefault trae bandas negras arriba y abajo: se queda el cuadrado central. */
private object Square : Transformation() {
    override val cacheKey = "cuadrado"
    override suspend fun transform(input: Bitmap, size: Size): Bitmap {
        val side = minOf(input.width, input.height * 3 / 4).coerceAtLeast(1)
        return Bitmap.createBitmap(input, (input.width - side) / 2, (input.height - side) / 2, side, side)
    }
}

@Composable
fun Cover(id: String?, modifier: Modifier, radius: Dp = 8.dp) {
    val ctx = LocalContext.current
    Box(modifier.clip(RoundedCornerShape(radius)).background(Color(0xFF2A2A38)), Alignment.Center) {
        Ico(R.drawable.i_note, null, tint = Color(0xFF6D6D80))
        if (id != null) {
            val req = remember(id) { ImageRequest.Builder(ctx).data("https://i.ytimg.com/vi/$id/hqdefault.jpg").transformations(Square).build() }
            AsyncImage(req, null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
        }
    }
}

fun songs(n: Int) = if (n == 1) "1 canción" else "$n canciones"

@Composable
fun Empty(title: String, text: String = "", action: (@Composable () -> Unit)? = null) {
    Column(Modifier.fillMaxWidth().padding(32.dp, 56.dp), Arrangement.Center, Alignment.CenterHorizontally) {
        Text(title, style = MaterialTheme.typography.titleMedium, textAlign = TextAlign.Center)
        if (text.isNotEmpty()) { Spacer(Modifier.height(8.dp)); Text(text, color = Dim, textAlign = TextAlign.Center) }
        if (action != null) { Spacer(Modifier.height(16.dp)); action() }
    }
}

@Composable
fun NameDialog(title: String, initial: String = "", ok: String, close: () -> Unit, done: (String) -> Unit) {
    var name by remember { mutableStateOf(initial) }
    AlertDialog(
        close, { TextButton({ done(name.trim()); close() }, enabled = name.isNotBlank()) { Text(ok) } },
        dismissButton = { TextButton(close) { Text("Cancelar") } }, title = { Text(title) },
        text = { OutlinedTextField(name, { name = it }, label = { Text("Nombre") }, singleLine = true) },
    )
}

/** Fila de canción con su menú. Toda la app usa esta. */
@Composable
fun TrackRow(track: Track, player: PlayerState, remove: Pair<String, () -> Unit>? = null, play: () -> Unit) {
    val lib = Graph.library
    val data by lib.data.collectAsStateWithLifecycle()
    val progress by lib.progress.collectAsStateWithLifecycle()
    val ctx = LocalContext.current
    var menu by remember { mutableStateOf(false) }
    var lists by remember { mutableStateOf(false) }
    var newList by remember { mutableStateOf(false) }
    val downloaded = data.downloads.any { it.id == track.id }

    Row(Modifier.fillMaxWidth().clickable(onClick = play).padding(start = 16.dp, top = 6.dp, bottom = 6.dp), verticalAlignment = Alignment.CenterVertically) {
        Cover(track.id, Modifier.size(48.dp), 6.dp)
        Column(Modifier.weight(1f).padding(horizontal = 12.dp)) {
            Text(track.title, maxLines = 1, overflow = TextOverflow.Ellipsis, color = if (player.current?.id == track.id) Pink else Color.Unspecified)
            Row(verticalAlignment = Alignment.CenterVertically) {
                if (downloaded) { Ico(R.drawable.i_download, "Descargada", 14.dp, Pink); Spacer(Modifier.size(4.dp)) }
                Text(track.artist, maxLines = 1, overflow = TextOverflow.Ellipsis, color = Dim, style = MaterialTheme.typography.bodySmall)
            }
        }
        progress[track.id]?.let { CircularProgressIndicator({ it }, Modifier.size(20.dp), strokeWidth = 2.dp) }
            ?: Text(formatTime(track.duration), color = Dim, style = MaterialTheme.typography.bodySmall)
        Box {
            IconButton({ menu = true }) { Ico(R.drawable.i_more, "Más opciones de ${track.title}", tint = Dim) }
            DropdownMenu(menu, { menu = false; lists = false }) {
                @Composable fun item(text: String, f: () -> Unit) = DropdownMenuItem({ Text(text) }, { f(); menu = false; lists = false })
                if (lists) {
                    data.playlists.forEach { p -> item(p.name) { lib.add(track, p.id) } }
                    item("Nueva playlist…") { newList = true }
                } else {
                    item("Reproducir a continuación") { player.playNext(track) }
                    item("Añadir a la cola") { player.enqueue(track) }
                    item(if (data.liked.any { it.id == track.id }) "Quitar me gusta" else "Me gusta") { lib.toggleLike(track) }
                    DropdownMenuItem({ Text("Añadir a playlist…") }, { lists = true })
                    if (downloaded) item("Borrar descarga") { lib.removeDownload(track) } else item("Descargar") { lib.download(track) }
                    item("Compartir") {
                        val i = Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, track.url)
                        ctx.startActivity(Intent.createChooser(i, null))
                    }
                    if (remove != null) item(remove.first, remove.second)
                }
            }
        }
    }
    if (newList) NameDialog("Nueva playlist", ok = "Crear", close = { newList = false }) { lib.addPlaylist(it, listOf(track)) }
}

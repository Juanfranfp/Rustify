package com.juanfran.rustify.ui

import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.annotation.DrawableRes
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.FilterChip
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.juanfran.rustify.Graph
import com.juanfran.rustify.PlayerState
import com.juanfran.rustify.Prefs
import com.juanfran.rustify.R
import com.juanfran.rustify.Source
import com.juanfran.rustify.Track
import com.juanfran.rustify.YouTube
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

@Composable
private fun Title(text: String, back: (() -> Unit)? = null, actions: @Composable () -> Unit = {}) =
    Row(Modifier.fillMaxWidth().padding(start = if (back == null) 16.dp else 4.dp, end = 4.dp, top = 8.dp, bottom = 4.dp), verticalAlignment = Alignment.CenterVertically) {
        if (back != null) IconButton(back) { Ico(R.drawable.i_back, "Atrás") }
        Text(text, Modifier.weight(1f), style = MaterialTheme.typography.headlineSmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
        actions()
    }

// ---- Buscar ----

@Composable
fun SearchScreen(player: PlayerState, shared: String?, sharedDone: () -> Unit) {
    val ctx = LocalContext.current
    val prefs = remember { Prefs(ctx) }
    val scope = rememberCoroutineScope()
    val focus = LocalFocusManager.current
    val data by Graph.library.data.collectAsStateWithLifecycle()
    var text by rememberSaveable { mutableStateOf("") }
    var searched by remember { mutableStateOf("") }
    var source by remember { mutableStateOf(prefs.source) }
    var results by remember { mutableStateOf(emptyList<Track>()) }
    var hints by remember { mutableStateOf(emptyList<String>()) }
    var loading by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    var job by remember { mutableStateOf<Job?>(null) }

    fun search(q: String = text) {
        if (q.isBlank()) return
        text = q
        searched = q
        focus.clearFocus()
        results = emptyList(); hints = emptyList(); error = null; loading = true
        job?.cancel()
        job = scope.launch {
            val r = withContext(Dispatchers.IO) { runCatching { YouTube.search(q, source) } }
            if (searched != q) return@launch
            results = r.getOrDefault(emptyList())
            error = r.exceptionOrNull()?.message ?: if (results.isEmpty()) "No hay resultados para «$q»." else null
            loading = false
        }
    }

    LaunchedEffect(shared) { if (shared != null) { search(shared); sharedDone() } }
    LaunchedEffect(text) {
        hints = emptyList()
        if (text.isBlank()) { job?.cancel(); searched = ""; results = emptyList(); error = null; loading = false; return@LaunchedEffect }
        if (text == searched || YouTube.parseLink(text) != null) return@LaunchedEffect
        delay(300) // espera a que dejes de escribir
        hints = withContext(Dispatchers.IO) { YouTube.suggestions(text) }
    }

    Column(Modifier.fillMaxSize().imePadding()) {
        Title("Buscar")
        OutlinedTextField(
            text, { text = it }, Modifier.fillMaxWidth().padding(horizontal = 16.dp).testTag("busqueda"),
            placeholder = { Text("Canción, artista o enlace") }, singleLine = true, shape = RoundedCornerShape(16.dp),
            leadingIcon = { Ico(R.drawable.i_search, null) },
            trailingIcon = { if (text.isNotEmpty()) IconButton({ text = "" }) { Ico(R.drawable.i_close, "Borrar") } },
            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search), keyboardActions = KeyboardActions(onSearch = { search() }),
        )
        Row(Modifier.padding(horizontal = 16.dp), Arrangement.spacedBy(8.dp)) {
            listOf(Source.MUSIC to "YouTube Music", Source.YOUTUBE to "YouTube").forEach { (s, name) ->
                FilterChip(source == s, { source = s; prefs.source = s; if (searched.isNotEmpty() && text == searched) search() }, { Text(name) })
            }
        }
        val isList = YouTube.parseLink(searched) != null
        LazyColumn(Modifier.fillMaxSize()) {
            when {
                loading -> item { Box(Modifier.fillMaxWidth().padding(48.dp), Alignment.Center) { CircularProgressIndicator() } }
                text != searched && hints.isNotEmpty() -> itemsIndexed(hints) { _, h ->
                    Row(Modifier.fillMaxWidth().clickable { search(h) }.padding(16.dp, 14.dp)) {
                        Ico(R.drawable.i_search, null, 20.dp, Dim); Spacer(Modifier.width(16.dp)); Text(h)
                    }
                }
                error != null -> item { Empty("No ha funcionado", error!!) { FilledTonalButton({ search() }) { Text("Reintentar") } } }
                // Un resultado suelto suena y sigue con la radio; una lista enlazada suena entera.
                results.isNotEmpty() -> itemsIndexed(results) { i, t -> TrackRow(t, player) { if (isList) player.play(results, i) else player.play(listOf(t)) } }
                data.history.isNotEmpty() -> {
                    item { Text("Escuchado hace poco", Modifier.padding(16.dp, 12.dp), style = MaterialTheme.typography.titleMedium) }
                    itemsIndexed(data.history.take(30)) { _, t -> TrackRow(t, player) { player.play(listOf(t)) } }
                }
                else -> item { Empty("Busca una canción", "También puedes pegar un enlace de YouTube, o compartirlo desde la app de YouTube con Rustify.") }
            }
        }
    }
}

// ---- Biblioteca ----

@Composable
fun LibraryScreen(player: PlayerState) {
    val lib = Graph.library
    val data by lib.data.collectAsStateWithLifecycle()
    var open by rememberSaveable { mutableStateOf<String?>(null) }
    var creating by remember { mutableStateOf(false) }

    val list = data.playlists.firstOrNull { it.id == open }
    if (open != null) BackHandler { open = null }
    when {
        open == "liked" -> TrackList("Me gusta", data.liked, player, { open = null })
        open == "downloads" -> TrackList("Descargas", data.downloads, player, { open = null })
        open == "history" -> TrackList("Historial", data.history, player, { open = null })
        list != null -> {
            var menu by remember { mutableStateOf(false) }
            var renaming by remember { mutableStateOf(false) }
            var deleting by remember { mutableStateOf(false) }
            TrackList(list.name, list.tracks, player, { open = null }, { t -> "Quitar de la playlist" to { lib.removeFrom(list.id, t) } }) {
                IconButton({ menu = true }) { Ico(R.drawable.i_more, "Opciones de la playlist") }
                DropdownMenu(menu, { menu = false }) {
                    DropdownMenuItem({ Text("Descargar todo") }, { menu = false; list.tracks.forEach(lib::download) })
                    DropdownMenuItem({ Text("Cambiar nombre") }, { menu = false; renaming = true })
                    DropdownMenuItem({ Text("Eliminar playlist") }, { menu = false; deleting = true })
                }
            }
            if (renaming) NameDialog("Cambiar nombre", list.name, "Guardar", { renaming = false }) { lib.rename(list.id, it) }
            if (deleting) AlertDialog(
                { deleting = false }, { TextButton({ open = null; lib.removePlaylist(list.id) }) { Text("Eliminar") } },
                dismissButton = { TextButton({ deleting = false }) { Text("Cancelar") } }, title = { Text("¿Eliminar «${list.name}»?") },
            )
        }
        else -> LazyColumn(Modifier.fillMaxSize()) {
            item { Title("Biblioteca") { IconButton({ creating = true }) { Ico(R.drawable.i_add, "Nueva playlist") } } }
            item { Shelf(R.drawable.i_heart, "Me gusta", data.liked.size) { open = "liked" } }
            item { Shelf(R.drawable.i_download, "Descargas", data.downloads.size) { open = "downloads" } }
            item { Shelf(R.drawable.i_history, "Historial", data.history.size) { open = "history" } }
            item { Text("Playlists", Modifier.padding(16.dp, 16.dp, 16.dp, 8.dp), style = MaterialTheme.typography.titleMedium) }
            if (data.playlists.isEmpty()) item { Text("Crea una con el botón +, o trae las del PC desde Ajustes.", Modifier.padding(horizontal = 16.dp), color = Dim) }
            itemsIndexed(data.playlists) { _, p ->
                Row(Modifier.fillMaxWidth().clickable { open = p.id }.padding(16.dp, 8.dp), verticalAlignment = Alignment.CenterVertically) {
                    Cover(p.tracks.firstOrNull()?.id, Modifier.size(52.dp))
                    Column(Modifier.padding(start = 14.dp)) {
                        Text(p.name, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        Text(songs(p.tracks.size), color = Dim, style = MaterialTheme.typography.bodySmall)
                    }
                }
            }
        }
    }
    if (creating) NameDialog("Nueva playlist", ok = "Crear", close = { creating = false }) { lib.addPlaylist(it) }
}

@Composable
private fun Shelf(@DrawableRes icon: Int, name: String, n: Int, open: () -> Unit) =
    Row(Modifier.fillMaxWidth().clickable(onClick = open).padding(16.dp, 14.dp), verticalAlignment = Alignment.CenterVertically) {
        Ico(icon, null, tint = Pink)
        Text(name, Modifier.weight(1f).padding(start = 16.dp))
        Text("$n", color = Dim)
    }

@Composable
private fun TrackList(
    title: String, tracks: List<Track>, player: PlayerState, back: () -> Unit,
    remove: ((Track) -> Pair<String, () -> Unit>)? = null, actions: @Composable () -> Unit = {},
) = LazyColumn(Modifier.fillMaxSize()) {
    item { Title(title, back) { Box { actions() } } }
    if (tracks.isEmpty()) { item { Empty("Aún no hay nada aquí") }; return@LazyColumn }
    item {
        Row(Modifier.padding(16.dp, 4.dp, 16.dp, 12.dp), Arrangement.spacedBy(12.dp)) {
            Button({ if (player.shuffle) player.toggleShuffle(); player.play(tracks) }, Modifier.weight(1f)) {
                Ico(R.drawable.i_play, null, 20.dp); Spacer(Modifier.width(8.dp)); Text("Reproducir", maxLines = 1)
            }
            FilledTonalButton({ if (!player.shuffle) player.toggleShuffle(); player.play(tracks, tracks.indices.random()) }, Modifier.weight(1f)) {
                Ico(R.drawable.i_shuffle, null, 20.dp); Spacer(Modifier.width(8.dp)); Text("Aleatorio", maxLines = 1)
            }
        }
    }
    itemsIndexed(tracks) { i, t -> TrackRow(t, player, remove?.invoke(t)) { player.play(tracks, i) } }
}

// ---- Ajustes ----

@Composable
fun SettingsScreen() {
    val ctx = LocalContext.current
    val prefs = remember { Prefs(ctx) }
    val scope = rememberCoroutineScope()
    var autoplay by remember { mutableStateOf(prefs.autoplay) }
    val version = remember { ctx.packageManager.getPackageInfo(ctx.packageName, 0).versionName }
    val pick = rememberLauncherForActivityResult(ActivityResultContracts.GetContent()) { uri ->
        if (uri != null) scope.launch {
            Graph.library.message.value = withContext(Dispatchers.IO) {
                runCatching {
                    val text = ctx.contentResolver.openInputStream(uri)!!.use { it.readBytes().decodeToString() }
                    val (lists, liked) = Graph.library.importPc(text)
                    "Importado: $lists playlists nuevas y $liked me gusta."
                }.getOrElse { it.message ?: "No se ha podido leer el archivo." }
            }
        }
    }
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState())) {
        Title("Ajustes")
        Row(Modifier.fillMaxWidth().padding(16.dp), verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f).padding(end = 12.dp)) {
                Text("Radio automática")
                Text("Al acabar la cola sigue con canciones parecidas.", color = Dim, style = MaterialTheme.typography.bodySmall)
            }
            Switch(autoplay, { autoplay = it; prefs.autoplay = it })
        }
        Column(Modifier.padding(16.dp)) {
            Text("Traer tu música del PC")
            Text(
                "Pasa al móvil el archivo %APPDATA%\\Rustify\\data.json del PC y elígelo aquí. Se suman tus playlists y me gusta; no se borra nada.",
                Modifier.padding(top = 4.dp, bottom = 12.dp), color = Dim, style = MaterialTheme.typography.bodySmall,
            )
            FilledTonalButton({ pick.launch("*/*") }) { Text("Importar data.json") }
        }
        Text("Rustify $version · Hecho por Juanfran", Modifier.padding(16.dp), color = Dim)
    }
}

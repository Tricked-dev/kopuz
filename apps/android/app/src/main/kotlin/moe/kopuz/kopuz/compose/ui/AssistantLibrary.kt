package moe.kopuz.kopuz.compose.ui

import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import kopuz.v1.KopuzOuterClass as K
import kotlinx.coroutines.launch
import moe.kopuz.kopuz.compose.KopuzViewModel
import moe.kopuz.kopuz.compose.assistant

@Composable
internal fun AssistantLibrary(model: KopuzViewModel) {
    var open by remember { mutableStateOf(false) }
    TextButton(onClick = { open = true }) { Text("Open Music Assistant library") }
    if (!open) return
    Dialog(onDismissRequest = { open = false }, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        val scope = rememberCoroutineScope()
        var queue by remember { mutableStateOf<K.AssistantRow?>(null) }
        var rows by remember { mutableStateOf(emptyList<K.AssistantRow>()) }
        var query by remember { mutableStateOf("") }
        var notice by remember { mutableStateOf("") }
        var browse by remember { mutableStateOf(listOf("queues")) }
        var busy by remember { mutableStateOf(false) }
        fun request(words: List<String>, list: Boolean = true) {
            if (busy) return
            busy = true
            notice = "Loading…"
            scope.launch {
                try {
                    val result = model.fetch { assistant(words) }
                    if (result == null) {
                        notice = "Could not reach Music Assistant. Check the URL, access token and player."
                    } else if (list) {
                        rows = result
                        browse = words
                        notice = if (rows.isEmpty()) "No results" else ""
                    } else {
                        notice = "Sent to Music Assistant"
                        if (words.first() in listOf("favorite","unfavorite")) {
                            model.fetch { assistant(browse) }?.let { rows = it }
                        }
                    }
                } finally { busy = false }
            }
        }
        LaunchedEffect(Unit) { request(listOf("queues")) }
        LaunchedEffect(model) {
            var revision = "0"
            while (true) {
                val event = model.fetch { assistant(listOf("changes", revision)) }?.firstOrNull() ?: break
                if (revision == event.reference) continue
                revision = event.reference
                val queueView = browse.first() in listOf("queue", "queues")
                if (queueView == (event.kind == "queue")) request(browse)
            }
        }
        Surface(modifier = Modifier.fillMaxSize()) {
            Column(Modifier.safeDrawingPadding().padding(12.dp)) {
                Row {
                    TextButton(onClick = { open = false }) { Text("Close") }
                    TextButton(onClick = { request(listOf("queues")) }) { Text(queue?.title ?: "Select a player") }
                }
                Row {
                    OutlinedTextField(query, { query = it }, Modifier.weight(1f), singleLine = true,
                        label = { Text("Search Music Assistant") })
                    TextButton(onClick = { request(listOf("search", query)) }, enabled = query.isNotBlank()) { Text("Search") }
                }
                Row(Modifier.horizontalScroll(rememberScrollState())) {
                    listOf("tracks","albums","artists","playlists","radios").forEach { kind ->
                        TextButton(onClick = { request(listOf("library",kind,"0")) }) { Text(kind.replaceFirstChar { it.uppercase() }) }
                    }
                }
                queue?.let { target ->
                    Row(Modifier.horizontalScroll(rememberScrollState())) {
                        TextButton(onClick = { request(listOf("queue",target.reference)) }) { Text("Queue") }
                        listOf("previous","play","pause","next").forEach { cmd ->
                            TextButton(onClick = { request(listOf(cmd,target.reference),false) }) { Text(cmd) }
                        }
                    }
                }
                if (notice.isNotEmpty()) Text(notice)
                LazyColumn(Modifier.weight(1f)) {
                    items(rows) { row ->
                        Column(Modifier.padding(vertical = 6.dp)) {
                            Text(row.title, style = MaterialTheme.typography.titleMedium)
                            Text(row.detail, style = MaterialTheme.typography.bodySmall)
                            Row {
                                if (row.kind == "queue") {
                                    TextButton(onClick = { queue = row; request(listOf("library","tracks","0")) }) { Text("Select") }
                                } else {
                                    queue?.let { target ->
                                        TextButton(onClick = { request(listOf("play",target.reference,row.reference),false) }) { Text("Play") }
                                        TextButton(onClick = { request(listOf("append",target.reference,row.reference),false) }) { Text("Add to queue") }
                                    }
                                    if (!row.favorite || row.libraryId.isNotBlank()) {
                                        TextButton(onClick = {
                                            request(if (row.favorite) listOf("unfavorite",row.kind,row.libraryId)
                                                else listOf("favorite",row.reference),false)
                                        }) { Text(if (row.favorite) "Unfavorite" else "Favorite") }
                                    }
                                }
                            }
                        }
                    }
                }
                if (browse.first() == "library") {
                    val offset = browse.last().toInt()
                    Row {
                        TextButton(enabled = offset > 0, onClick = { request(listOf("library",browse[1],(offset-100).toString())) }) { Text("Previous page") }
                        TextButton(enabled = rows.isNotEmpty(), onClick = { request(listOf("library",browse[1],(offset+100).toString())) }) { Text("Next page") }
                    }
                }
            }
        }
    }
}

package dev.rustbrowser.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.activity.compose.BackHandler
import dev.rustbrowser.R
import dev.rustbrowser.engine.BrowserEngine
import dev.rustbrowser.ffi.UserContent
import dev.rustbrowser.ffi.UserContentKind

/** Scripts and styles that the user adds to websites. */
@Composable
fun UserContentScreen(engine: BrowserEngine, onBack: () -> Unit) {
    val contents = stored(engine, emptyList<UserContent>()) { userContent() }
    var editing by remember { mutableStateOf<UserContent?>(null) }
    editing?.let { content ->
        return UserContentEditor(content, onBack = { editing = null }) { changed, onFailure ->
            contents.change(onFailure, onDone = { editing = null }) { saveUserContent(changed) }
        }
    }
    fun new(kind: UserContentKind, source: String) {
        editing = UserContent(id = 0, kind = kind, name = "", site = "", source = source, enabled = true)
    }
    FullScreen(stringResource(R.string.user_content), onBack) {
        Row(Modifier.padding(horizontal = 8.dp)) {
            TextButton({ new(UserContentKind.SCRIPT, NEW_SCRIPT) }) { Text(stringResource(R.string.new_script)) }
            TextButton({ new(UserContentKind.STYLE, "") }) { Text(stringResource(R.string.new_style)) }
        }
        if (contents.value.isEmpty()) return@FullScreen EmptyNotice(stringResource(R.string.no_user_content))
        LazyColumn(contentPadding = screenEnd()) {
            items(contents.value, key = { it.id }) { content ->
                val isStyle = content.kind == UserContentKind.STYLE
                ListItem(
                    headlineContent = { Text(content.name, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                    supportingContent = {
                        val kind = stringResource(if (isStyle) R.string.style else R.string.script)
                        Text(if (isStyle) "$kind · ${content.site}" else kind)
                    },
                    trailingContent = {
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            Switch(
                                content.enabled,
                                { on -> contents.change { enableUserContent(content.id, on) } },
                                Modifier.semantics { contentDescription = content.name },
                            )
                            ActionButton(Icons.Default.Delete, R.string.delete, {
                                contents.change { deleteUserContent(content.id) }
                            })
                        }
                    },
                    modifier = Modifier.clickable { editing = content },
                )
            }
        }
    }
}

@Composable
private fun UserContentEditor(
    content: UserContent,
    onBack: () -> Unit,
    onSave: (UserContent, onFailure: (String) -> Unit) -> Unit,
) {
    var draft by remember { mutableStateOf(content) }
    var problem by remember { mutableStateOf<String?>(null) }
    val isStyle = content.kind == UserContentKind.STYLE
    BackHandler(onBack = onBack)
    FullScreen(stringResource(if (isStyle) R.string.style else R.string.script), onBack, actions = {
        TextButton({ onSave(draft) { problem = it } }) { Text(stringResource(R.string.save)) }
    }) {
        Column(Modifier.verticalScroll(rememberScrollState()).padding(screenEnd()).padding(16.dp)) {
            if (isStyle) {
                NameField(draft.name) { draft = draft.copy(name = it) }
                AddressTextField(draft.site, null, R.string.style_site) { draft = draft.copy(site = it) }
            }
            Text(
                stringResource(if (isStyle) R.string.style_help else R.string.script_help),
                Modifier.padding(vertical = 8.dp), style = MaterialTheme.typography.bodySmall,
            )
            OutlinedTextField(
                draft.source, { draft = draft.copy(source = it) },
                Modifier.fillMaxWidth().heightIn(min = 240.dp).testTag(SOURCE_FIELD),
                textStyle = MaterialTheme.typography.bodySmall.copy(fontFamily = FontFamily.Monospace),
                isError = problem != null, supportingText = problem?.let { { Text(it) } },
                keyboardOptions = KeyboardOptions(autoCorrectEnabled = false),
            )
        }
    }
}

private const val NEW_SCRIPT = """// ==UserScript==
// @name     My script
// @match    https://example.com/*
// @run-at   document-end
// ==/UserScript==

"""

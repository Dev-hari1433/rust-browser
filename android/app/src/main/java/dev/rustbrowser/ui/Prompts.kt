package dev.rustbrowser.ui

import android.content.ActivityNotFoundException
import android.net.Uri
import android.text.format.Formatter
import android.util.Log
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.annotation.StringRes
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Checkbox
import androidx.compose.material3.Icon
import androidx.compose.material3.ListItem
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.rustbrowser.R
import dev.rustbrowser.device.ExternalApps
import dev.rustbrowser.device.Folders
import dev.rustbrowser.device.Uploads
import dev.rustbrowser.engine.BrowserEngine
import dev.rustbrowser.engine.Message
import dev.rustbrowser.ffi.Permission
import dev.rustbrowser.ffi.Prompt
import dev.rustbrowser.ffi.PromptAnswer
import dev.rustbrowser.ffi.PromptKind
import java.io.IOException
import kotlinx.coroutines.launch

val Permission.label: Int
    @StringRes get() = when (this) {
        Permission.GEOLOCATION -> R.string.permission_location
        Permission.CAMERA -> R.string.permission_camera
        Permission.MICROPHONE -> R.string.permission_microphone
        Permission.CAMERA_AND_MICROPHONE -> R.string.permission_camera_and_microphone
        Permission.NOTIFICATIONS -> R.string.permission_notifications
    }

/** Shows what pages ask, one at a time. */
@Composable
fun Prompts(engine: BrowserEngine) {
    val prompts by engine.prompts.collectOnMainThread()
    val prompt = prompts.firstOrNull() ?: return
    key(prompt.id) {
        val answer: (PromptAnswer) -> Unit = { engine.answer(prompt, it) }
        when (val kind = prompt.kind) {
            is PromptKind.Alert -> Question(prompt, kind.message, answer, dismiss = null)
            is PromptKind.Confirm -> Question(prompt, kind.message, answer)
            is PromptKind.Input -> InputPrompt(prompt, kind, answer)
            is PromptKind.Select -> SelectPrompt(kind, answer)
            is PromptKind.File -> FilePrompt(engine, prompt, kind, answer)
            is PromptKind.Date -> DatePrompt(kind, answer)
            is PromptKind.Color -> ColorPrompt(kind, answer)
            is PromptKind.LeavePage -> LeavePagePrompt(answer)
            is PromptKind.Permission -> PermissionPrompt(prompt, kind.permission, answer)
            is PromptKind.ContextMenu -> ContextMenu(engine, prompt, kind, answer)
            is PromptKind.SignIn -> SignInPrompt(kind, answer)
            is PromptKind.ExternalLink -> ExternalLinkPrompt(engine, prompt, kind, answer)
            is PromptKind.SaveFile -> SaveFilePrompt(engine, prompt, kind, answer)
        }
    }
}

/** Always names the site, so that a page cannot pass its words off as the app's. */
@Composable
private fun Question(
    prompt: Prompt,
    message: String,
    answer: (PromptAnswer) -> Unit,
    accept: PromptAnswer = PromptAnswer.Accept,
    @StringRes confirm: Int = R.string.ok,
    @StringRes dismiss: Int? = R.string.cancel,
    content: @Composable () -> Unit = {},
) {
    AlertDialog(
        onDismissRequest = { answer(PromptAnswer.Dismiss) },
        title = {
            Text(
                prompt.host?.let { stringResource(R.string.site_says, it) } ?: stringResource(R.string.page_says),
                style = MaterialTheme.typography.titleMedium,
            )
        },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState())) {
                Text(message)
                content()
            }
        },
        confirmButton = { TextButton({ answer(accept) }) { Text(stringResource(confirm)) } },
        dismissButton = dismiss?.let {
            { TextButton({ answer(PromptAnswer.Dismiss) }) { Text(stringResource(it)) } }
        },
    )
}

@Composable
private fun InputPrompt(prompt: Prompt, kind: PromptKind.Input, answer: (PromptAnswer) -> Unit) {
    var text by rememberSaveable { mutableStateOf(kind.defaultText) }
    Question(prompt, kind.message, answer, accept = PromptAnswer.Text(text)) {
        OutlinedTextField(text, { text = it }, Modifier.padding(top = 16.dp).testTag(PROMPT_FIELD))
    }
}

@Composable
private fun SignInPrompt(kind: PromptKind.SignIn, answer: (PromptAnswer) -> Unit) {
    var user by remember { mutableStateOf("") }
    var password by remember { mutableStateOf("") }
    AlertDialog(
        onDismissRequest = { answer(PromptAnswer.Dismiss) },
        title = { Text(stringResource(R.string.sign_in_to, kind.server), style = MaterialTheme.typography.titleMedium) },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState())) {
                if (kind.again) Text(stringResource(R.string.wrong_password), color = MaterialTheme.colorScheme.error)
                OutlinedTextField(user, { user = it }, label = { Text(stringResource(R.string.user_name)) }, singleLine = true)
                OutlinedTextField(
                    password, { password = it },
                    label = { Text(stringResource(R.string.password)) },
                    singleLine = true,
                    visualTransformation = PasswordVisualTransformation(),
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password),
                )
            }
        },
        confirmButton = {
            TextButton({ answer(PromptAnswer.SignIn(user, password)) }) { Text(stringResource(R.string.sign_in)) }
        },
        dismissButton = { TextButton({ answer(PromptAnswer.Dismiss) }) { Text(stringResource(R.string.cancel)) } },
    )
}

@Composable
private fun LeavePagePrompt(answer: (PromptAnswer) -> Unit) = AlertDialog(
    onDismissRequest = { answer(PromptAnswer.Dismiss) },
    title = { Text(stringResource(R.string.leave_page)) },
    text = { Text(stringResource(R.string.leave_page_details)) },
    confirmButton = { TextButton({ answer(PromptAnswer.Accept) }) { Text(stringResource(R.string.leave)) } },
    dismissButton = { TextButton({ answer(PromptAnswer.Dismiss) }) { Text(stringResource(R.string.stay)) } },
)

@Composable
private fun SelectPrompt(kind: PromptKind.Select, answer: (PromptAnswer) -> Unit) {
    var selected by remember { mutableStateOf(kind.selected.toSet()) }
    AlertDialog(
        onDismissRequest = { answer(PromptAnswer.Dismiss) },
        text = {
            LazyColumn(Modifier.heightIn(max = 480.dp)) {
                items(kind.options, key = { it.id.toInt() }) { option ->
                    val index = kind.options.indexOf(option)
                    if (option.group != null && kind.options.getOrNull(index - 1)?.group != option.group) {
                        Text(
                            option.group.orEmpty(),
                            Modifier.padding(top = 12.dp),
                            style = MaterialTheme.typography.labelLarge,
                            color = MaterialTheme.colorScheme.primary,
                        )
                    }
                    val isSelected = option.id in selected
                    val row = if (kind.multiple) {
                        Modifier.toggleable(isSelected, !option.disabled, Role.Checkbox) {
                            selected = if (it) selected + option.id else selected - option.id
                        }
                    } else {
                        Modifier.selectable(isSelected, !option.disabled, Role.RadioButton) {
                            answer(PromptAnswer.Options(listOf(option.id)))
                        }
                    }
                    Row(row.fillMaxWidth().heightIn(min = 48.dp), verticalAlignment = Alignment.CenterVertically) {
                        if (kind.multiple) {
                            Checkbox(isSelected, null, enabled = !option.disabled)
                        } else {
                            RadioButton(isSelected, null, enabled = !option.disabled)
                        }
                        Text(option.label, Modifier.padding(start = 12.dp))
                    }
                }
            }
        },
        confirmButton = {
            if (kind.multiple) {
                TextButton({ answer(PromptAnswer.Options(selected.sorted())) }) { Text(stringResource(R.string.ok)) }
            }
        },
        dismissButton = { TextButton({ answer(PromptAnswer.Dismiss) }) { Text(stringResource(R.string.cancel)) } },
    )
}

@Composable
private fun FilePrompt(engine: BrowserEngine, prompt: Prompt, kind: PromptKind.File, answer: (PromptAnswer) -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    fun picked(uris: List<Uri>) {
        if (uris.isEmpty()) return answer(PromptAnswer.Dismiss)
        scope.launch {
            val copies = try {
                Uploads.copy(context, uris)
            } catch (error: IOException) {
                Log.w("RustBrowser", "A picked file could not be read", error)
                engine.show(Message.Resource(R.string.file_unreadable))
                return@launch answer(PromptAnswer.Dismiss)
            }
            answer(PromptAnswer.Files(copies.map(Uri::toString)))
        }
    }
    val one = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { picked(listOfNotNull(it)) }
    val several = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments(), ::picked)
    // Stays true while Android's picker is open, even if this activity is recreated.
    var asked by rememberSaveable(prompt.id.toLong()) { mutableStateOf(false) }
    LaunchedEffect(prompt.id) {
        if (!asked) {
            asked = true
            val types = Uploads.mimeTypes(kind.types)
            try {
                if (kind.multiple) several.launch(types) else one.launch(types)
            } catch (error: ActivityNotFoundException) {
                Log.w("RustBrowser", "There is no file picker", error)
                engine.show(Message.Resource(R.string.no_file_picker))
                answer(PromptAnswer.Dismiss)
            }
        }
    }
}

@Composable
private fun PermissionPrompt(prompt: Prompt, permission: Permission, answer: (PromptAnswer) -> Unit) {
    var always by rememberSaveable { mutableStateOf(false) }
    AlertDialog(
        onDismissRequest = { answer(PromptAnswer.Dismiss) },
        title = { Text(prompt.host ?: stringResource(R.string.page_says), style = MaterialTheme.typography.titleMedium) },
        text = {
            Column {
                Text(stringResource(R.string.permission_question, stringResource(permission.label)))
                Row(
                    Modifier.fillMaxWidth().padding(top = 8.dp).heightIn(min = 48.dp)
                        .toggleable(always, role = Role.Checkbox) { always = it },
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Checkbox(always, null)
                    Text(
                        stringResource(if (prompt.private) R.string.remember_private else R.string.remember),
                        Modifier.padding(start = 12.dp),
                    )
                }
            }
        },
        confirmButton = {
            TextButton({ answer(PromptAnswer.Permission(allow = true, remember = always)) }) {
                Text(stringResource(R.string.allow))
            }
        },
        dismissButton = {
            TextButton({ answer(PromptAnswer.Permission(allow = false, remember = always)) }) {
                Text(stringResource(R.string.block))
            }
        },
    )
}

@Composable
private fun ContextMenu(engine: BrowserEngine, prompt: Prompt, kind: PromptKind.ContextMenu, answer: (PromptAnswer) -> Unit) {
    val context = LocalContext.current

    @Composable
    fun Item(@StringRes label: Int, action: () -> Unit) = SheetItem(stringResource(label)) {
        answer(PromptAnswer.Dismiss)
        action()
    }

    BottomSheet({ answer(PromptAnswer.Dismiss) }) {
        val address = kind.link ?: kind.image
        if (address != null) {
            Text(
                address,
                Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
                style = MaterialTheme.typography.bodySmall,
                maxLines = 3,
                overflow = TextOverflow.Ellipsis,
            )
        }
        kind.link?.let { link ->
            val isWeb = link.startsWith("http:") || link.startsWith("https:")
            if (isWeb) {
                Item(R.string.open_in_new_tab) { engine.send { openLink(link, background = true) } }
                if (!prompt.private) Item(R.string.open_in_private_tab) { engine.send { openInTab(link, true, false) } }
            }
            Item(R.string.copy_link) { copy(context, engine, link) }
            Item(R.string.share_link) { ExternalApps.share(context, link) }
            if (isWeb) Item(R.string.open_in_other_app) { ExternalApps.openPage(context, link) }
            if (isWeb) Item(R.string.download_link) { engine.send { startDownload(link) } }
        }
        kind.image?.let { image ->
            if (image.startsWith("http:") || image.startsWith("https:")) {
                Item(R.string.open_image) { engine.send { openLink(image, background = true) } }
                Item(R.string.download_image) { engine.send { startDownload(image) } }
            }
        }
    }
}

@Composable
private fun ExternalLinkPrompt(
    engine: BrowserEngine,
    prompt: Prompt,
    kind: PromptKind.ExternalLink,
    answer: (PromptAnswer) -> Unit,
) {
    val context = LocalContext.current
    Question(prompt, stringResource(R.string.open_other_app, kind.target), {
        answer(it)
        val fallback = kind.fallback
        if (it == PromptAnswer.Accept && !ExternalApps.openLink(context, kind.url)) {
            if (fallback != null) {
                engine.send { this.open(fallback) }
            } else {
                engine.show(Message.Resource(R.string.no_app_for_link, kind.scheme))
            }
        }
    }, confirm = R.string.open)
}

/** Where a download goes, and under which name. */
@Composable
private fun SaveFilePrompt(engine: BrowserEngine, prompt: Prompt, kind: PromptKind.SaveFile, answer: (PromptAnswer) -> Unit) {
    val context = LocalContext.current
    val settings by engine.settings.collectOnMainThread()
    var name by remember { mutableStateOf(kind.fileName) }
    var picked by remember { mutableStateOf<String?>(null) }
    val folder = picked ?: settings?.downloadFolder
    val pick = rememberFolderPicker(engine) { picked = it }
    AlertDialog(
        onDismissRequest = { answer(PromptAnswer.Dismiss) },
        title = { Text(stringResource(R.string.save_file)) },
        text = {
            Column {
                val size = kind.total?.let { Formatter.formatShortFileSize(context, it.toLong()) }
                val details = listOfNotNull(prompt.host, size).joinToString(", ")
                if (details.isNotEmpty()) Text(details, Modifier.padding(bottom = 12.dp), style = MaterialTheme.typography.bodyMedium)
                NameField(name) { name = it }
                ListItem(
                    headlineContent = { Text(folder?.let(Folders::nameOf) ?: stringResource(R.string.downloads_folder)) },
                    overlineContent = { Text(stringResource(R.string.folder)) },
                    leadingContent = { Icon(painterResource(R.drawable.ic_folder), null) },
                    modifier = Modifier.clickable(role = Role.Button, onClick = pick),
                    colors = ListItemDefaults.colors(containerColor = Color.Transparent),
                )
            }
        },
        confirmButton = {
            TextButton({ answer(PromptAnswer.Save(name.trim(), folder)) }, enabled = name.isNotBlank()) {
                Text(stringResource(R.string.download))
            }
        },
        dismissButton = { TextButton({ answer(PromptAnswer.Dismiss) }) { Text(stringResource(R.string.cancel)) } },
    )
}

/** Android's own picker, which also gives the app the right to write there. */
@Composable
fun rememberFolderPicker(engine: BrowserEngine, onPicked: (String) -> Unit): () -> Unit {
    val context = LocalContext.current
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) { uri ->
        if (uri != null && Folders.keep(context, uri)) onPicked(uri.toString())
    }
    return {
        try {
            picker.launch(null)
        } catch (_: ActivityNotFoundException) {
            engine.show(Message.Resource(R.string.no_file_picker))
        }
    }
}

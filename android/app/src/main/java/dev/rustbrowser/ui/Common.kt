package dev.rustbrowser.ui

import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.Clear
import androidx.compose.material.icons.filled.Search
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.State
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.painter.Painter
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.rustbrowser.R
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.StateFlow

/**
 * Rust threads update the flows of the engine. The app collects them on the main thread
 * anyway, but Compose's test rule would do so on the thread of the update, and the
 * screen could then change in the middle of being drawn.
 */
@Composable
fun <T> StateFlow<T>.collectOnMainThread(): State<T> =
    collectAsStateWithLifecycle(context = Dispatchers.Main.immediate)

/** A screen that covers the page. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun FullScreen(
    title: String,
    onBack: () -> Unit,
    actions: @Composable RowScope.() -> Unit = {},
    /** The content goes on below Android's own bar, and ends with [screenEnd]. */
    toEdge: Boolean = true,
    content: @Composable () -> Unit,
) {
    Surface(Modifier.fillMaxSize()) {
        val free = WindowInsets.safeDrawing
        Column(Modifier.windowInsetsPadding(if (toEdge) free.only(WindowInsetsSides.Horizontal + WindowInsetsSides.Top) else free)) {
            TopAppBar(
                title = { Text(title) },
                navigationIcon = { ActionButton(Icons.AutoMirrored.Filled.ArrowBack, R.string.back, onBack) },
                actions = actions,
                windowInsets = WindowInsets(0, 0, 0, 0),
            )
            content()
        }
    }
}

/** What a list on a whole screen leaves free at its end, so that its last row can be reached. */
@Composable
fun screenEnd(): PaddingValues =
    PaddingValues(bottom = 16.dp + WindowInsets.safeDrawing.asPaddingValues().calculateBottomPadding())

@Composable
fun ActionButton(icon: ImageVector, @StringRes label: Int, onClick: () -> Unit, enabled: Boolean = true) {
    IconButton(onClick = onClick, enabled = enabled) { Icon(icon, contentDescription = stringResource(label)) }
}

@Composable
fun ActionButton(icon: Painter, @StringRes label: Int, onClick: () -> Unit, enabled: Boolean = true) {
    IconButton(onClick = onClick, enabled = enabled) { Icon(icon, contentDescription = stringResource(label)) }
}

@Composable
fun EmptyNotice(text: String) {
    Box(Modifier.fillMaxSize().padding(32.dp), contentAlignment = Alignment.Center) {
        Text(text, style = MaterialTheme.typography.bodyLarge, textAlign = TextAlign.Center)
    }
}

@Composable
fun SearchField(text: String, @StringRes hint: Int, modifier: Modifier = Modifier, onChange: (String) -> Unit) {
    OutlinedTextField(
        value = text,
        onValueChange = onChange,
        modifier = modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp),
        placeholder = { Text(stringResource(hint)) },
        leadingIcon = { Icon(Icons.Default.Search, contentDescription = null) },
        trailingIcon = if (text.isEmpty()) null else ({ ActionButton(Icons.Default.Clear, R.string.clear, { onChange("") }) }),
        shape = CircleShape,
        singleLine = true,
        keyboardOptions = KeyboardOptions(autoCorrectEnabled = false, imeAction = ImeAction.Search),
    )
}

@Composable
fun ConfirmDialog(text: String, @StringRes confirm: Int, onDismiss: () -> Unit, onConfirm: () -> Unit) {
    AlertDialog(
        onDismissRequest = onDismiss,
        text = { Text(text) },
        confirmButton = {
            TextButton(onClick = { onDismiss(); onConfirm() }) { Text(stringResource(confirm)) }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) { Text(stringResource(R.string.cancel)) }
        },
    )
}

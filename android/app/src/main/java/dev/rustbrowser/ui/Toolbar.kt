package dev.rustbrowser.ui

import androidx.compose.foundation.focusable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsFocusedAsState
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.Lock
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material.icons.filled.Refresh
import androidx.compose.material.icons.filled.Warning
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.LocalTextStyle
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.unit.dp
import dev.rustbrowser.R
import dev.rustbrowser.engine.BrowserController
import dev.rustbrowser.ffi.PageView
import kotlinx.coroutines.delay

/** In milliseconds. */
private const val FIRST_TAP = 300L

/** What the menu can open. */
enum class MenuAction { DETAILS, ADD_TO_HOME_SCREEN, CRASH_REPORTS, START_PAGE }

@Composable
fun Toolbar(page: PageView, browser: BrowserController, onMenu: (MenuAction) -> Unit) {
    Surface(color = MaterialTheme.colorScheme.surfaceContainer) {
        Column {
            Row(Modifier.fillMaxWidth().padding(4.dp), verticalAlignment = Alignment.CenterVertically) {
                IconButton({ browser.back() }, enabled = !page.home) {
                    Icon(Icons.AutoMirrored.Filled.ArrowBack, stringResource(R.string.back))
                }
                AddressField(page, browser::open, Modifier.weight(1f))
                if (page.loading) {
                    IconButton(browser::stop) { Icon(Icons.Filled.Close, stringResource(R.string.stop)) }
                } else {
                    IconButton(browser::reload, enabled = !page.home) {
                        Icon(Icons.Filled.Refresh, stringResource(R.string.reload))
                    }
                }
                Menu(page, onMenu)
            }
            // Keeps its place, so that the page does not jump when it appears.
            Box(Modifier.fillMaxWidth().height(3.dp)) {
                if (page.loading) {
                    // Never empty: the bar has to be visible from the first moment.
                    val progress = page.progress.toInt().coerceAtLeast(5) / 100f
                    LinearProgressIndicator(
                        progress = { progress },
                        modifier = Modifier.fillMaxWidth().height(3.dp).testTag("progress"),
                        drawStopIndicator = {},
                    )
                }
            }
        }
    }
}

@Composable
private fun Menu(page: PageView, onMenu: (MenuAction) -> Unit) {
    var open by remember { mutableStateOf(false) }
    Box {
        IconButton({ open = true }) { Icon(Icons.Filled.MoreVert, stringResource(R.string.menu)) }
        DropdownMenu(open, { open = false }) {
            @Composable
            fun item(text: Int, action: MenuAction, enabled: Boolean = true) = DropdownMenuItem(
                text = { Text(stringResource(text)) },
                onClick = {
                    open = false
                    onMenu(action)
                },
                enabled = enabled,
            )
            item(R.string.start_page, MenuAction.START_PAGE, enabled = !page.home)
            item(R.string.page_details, MenuAction.DETAILS)
            item(R.string.add_to_home_screen, MenuAction.ADD_TO_HOME_SCREEN, enabled = !page.home && page.error == null)
            item(R.string.crash_reports, MenuAction.CRASH_REPORTS)
        }
    }
}

@Composable
private fun AddressField(page: PageView, onOpen: (String) -> Unit, modifier: Modifier) {
    val keyboard = LocalSoftwareKeyboardController.current
    val rest = remember { FocusRequester() }
    val interactions = remember { MutableInteractionSource() }
    val focused by interactions.collectIsFocusedAsState()
    var text by remember { mutableStateOf(TextFieldValue()) }
    var justFocused by remember { mutableStateOf(false) }
    fun selectAll() {
        text = text.copy(selection = TextRange(0, text.text.length))
    }
    // What the user types stays, even if the page goes elsewhere meanwhile.
    LaunchedEffect(page.url, focused) {
        if (!focused) text = TextFieldValue(page.url)
    }
    LaunchedEffect(focused) {
        if (focused) {
            selectAll()
            // The tap that gave the focus also puts the cursor somewhere, a moment later.
            justFocused = true
            delay(FIRST_TAP)
            justFocused = false
        }
    }
    // Without a place to go, the focus returns to the text field on old Android versions
    // and after a key press, and the keyboard stays open.
    Surface(modifier.focusRequester(rest).focusable(), RoundedCornerShape(24.dp), MaterialTheme.colorScheme.surfaceContainerHighest) {
        Row(Modifier.height(44.dp).padding(horizontal = 12.dp), verticalAlignment = Alignment.CenterVertically) {
            if (!focused && !page.home && !page.loading && page.error == null) {
                Icon(
                    if (page.secure) Icons.Filled.Lock else Icons.Filled.Warning,
                    stringResource(if (page.secure) R.string.secure else R.string.not_secure),
                    Modifier.padding(end = 8.dp).size(16.dp),
                )
            }
            BasicTextField(
                value = text,
                onValueChange = { if (justFocused && it.text == text.text) selectAll() else text = it },
                modifier = Modifier.weight(1f).testTag("address"),
                textStyle = LocalTextStyle.current.copy(color = MaterialTheme.colorScheme.onSurface),
                keyboardOptions = KeyboardOptions(
                    capitalization = KeyboardCapitalization.None,
                    autoCorrectEnabled = false,
                    keyboardType = KeyboardType.Uri,
                    imeAction = ImeAction.Go,
                ),
                keyboardActions = KeyboardActions(onGo = {
                    if (text.text.isNotBlank()) {
                        onOpen(text.text)
                        rest.requestFocus()
                        keyboard?.hide()
                    }
                }),
                singleLine = true,
                interactionSource = interactions,
                cursorBrush = SolidColor(MaterialTheme.colorScheme.primary),
                decorationBox = { field ->
                    Box(contentAlignment = Alignment.CenterStart) {
                        if (text.text.isEmpty()) {
                            Text(
                                stringResource(R.string.address_hint),
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                                maxLines = 1,
                            )
                        }
                        field()
                    }
                },
            )
        }
    }
}

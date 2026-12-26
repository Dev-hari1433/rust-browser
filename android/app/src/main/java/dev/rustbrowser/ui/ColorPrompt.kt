package dev.rustbrowser.ui

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import dev.rustbrowser.R
import dev.rustbrowser.ffi.PromptAnswer
import dev.rustbrowser.ffi.PromptKind

/** Common colors to tap, and a field for any other one. */
@Composable
fun ColorPrompt(kind: PromptKind.Color, answer: (PromptAnswer) -> Unit) {
    var code by remember { mutableStateOf(kind.defaultText) }
    val color = colorOf(code)
    AlertDialog(
        onDismissRequest = { answer(PromptAnswer.Dismiss) },
        title = { Text(stringResource(R.string.choose_color)) },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()), Arrangement.spacedBy(8.dp)) {
                COLORS.chunked(COLUMNS).forEach { row ->
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        row.forEach { Swatch(it, isChosen = it.equals(code, ignoreCase = true)) { code = it } }
                    }
                }
                OutlinedTextField(
                    code, { code = it }, Modifier.testTag(PROMPT_FIELD),
                    label = { Text(stringResource(R.string.color_code)) },
                    leadingIcon = { if (color != null) Surface(Modifier.size(24.dp), CircleShape, color) {} },
                    isError = color == null,
                    singleLine = true,
                    keyboardOptions = ADDRESS_KEYBOARD,
                )
            }
        },
        confirmButton = {
            TextButton({ answer(PromptAnswer.Text(code.lowercase())) }, enabled = color != null) { Text(stringResource(R.string.ok)) }
        },
        dismissButton = { TextButton({ answer(PromptAnswer.Dismiss) }) { Text(stringResource(R.string.cancel)) } },
    )
}

@Composable
private fun Swatch(code: String, isChosen: Boolean, onClick: () -> Unit) = Surface(
    onClick,
    Modifier.size(40.dp).semantics { contentDescription = code },
    shape = CircleShape,
    color = colorOf(code) ?: Color.Transparent,
    border = BorderStroke(if (isChosen) 3.dp else 1.dp, MaterialTheme.colorScheme.outline),
) {}

/** Only the form that HTML inputs use: `#rrggbb`. */
internal fun colorOf(code: String): Color? {
    if (!Regex("#[0-9a-fA-F]{6}").matches(code)) return null
    return Color(0xFF000000 or code.drop(1).toLong(16))
}

private const val COLUMNS = 5
private val COLORS = listOf(
    "#000000", "#5f6368", "#9aa0a6", "#dadce0", "#ffffff",
    "#d93025", "#f29900", "#fdd663", "#188038", "#12b5cb",
    "#1a73e8", "#8430ce", "#e52592", "#795548", "#b7410e",
)

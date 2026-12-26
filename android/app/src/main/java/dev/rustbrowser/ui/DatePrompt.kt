package dev.rustbrowser.ui

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DatePicker
import androidx.compose.material3.DatePickerDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TimePicker
import androidx.compose.material3.rememberDatePickerState
import androidx.compose.material3.rememberTimePickerState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import dev.rustbrowser.R
import dev.rustbrowser.ffi.DateKind
import dev.rustbrowser.ffi.PromptAnswer
import dev.rustbrowser.ffi.PromptKind
import java.time.DateTimeException
import java.time.Instant
import java.time.LocalDate
import java.time.LocalTime
import java.time.ZoneOffset
import java.time.temporal.IsoFields
import java.util.Locale

/** What an HTML input for a day, a time or both holds. Weeks and months are one of their days. */
data class DateValue(val date: LocalDate?, val time: LocalTime?) {
    /** The way HTML writes it. Empty if something is missing. */
    fun format(kind: DateKind): String = when (kind) {
        DateKind.TIME -> clock()
        DateKind.DATE -> date?.toString()
        DateKind.DATE_TIME -> date?.let { day -> clock()?.let { "${day}T$it" } }
        DateKind.MONTH -> date?.let { "%04d-%02d".format(Locale.ROOT, it.year, it.monthValue) }
        DateKind.WEEK -> date?.let {
            "%04d-W%02d".format(Locale.ROOT, it.get(IsoFields.WEEK_BASED_YEAR), it.get(IsoFields.WEEK_OF_WEEK_BASED_YEAR))
        }
    }.orEmpty()

    private fun clock() = time?.let { "%02d:%02d".format(Locale.ROOT, it.hour, it.minute) }

    companion object {
        /** Pages can write anything into their inputs. */
        fun parse(kind: DateKind, text: String): DateValue = try {
            when (kind) {
                DateKind.TIME -> DateValue(null, LocalTime.parse(text))
                DateKind.DATE -> DateValue(LocalDate.parse(text), null)
                DateKind.DATE_TIME -> DateValue(LocalDate.parse(text.substringBefore('T')), LocalTime.parse(text.substringAfter('T')))
                DateKind.MONTH -> DateValue(LocalDate.parse("$text-01"), null)
                DateKind.WEEK -> DateValue(java.time.format.DateTimeFormatter.ISO_WEEK_DATE.parse("$text-1", LocalDate::from), null)
            }
        } catch (_: DateTimeException) {
            DateValue(null, null)
        }
    }
}

/** For a day and a time, asks for one after the other. */
@Composable
fun DatePrompt(kind: PromptKind.Date, answer: (PromptAnswer) -> Unit) {
    val start = remember { DateValue.parse(kind.kind, kind.defaultText) }
    var date by remember { mutableStateOf(start.date) }
    var askTime by remember { mutableStateOf(kind.kind == DateKind.TIME) }
    fun done(value: DateValue) = answer(PromptAnswer.Text(value.format(kind.kind)))
    if (askTime) {
        TimeDialog(start.time ?: LocalTime.NOON, answer) { done(DateValue(date, it)) }
    } else {
        DateDialog(start.date ?: LocalDate.now(), isLast = kind.kind != DateKind.DATE_TIME, answer) {
            date = it
            if (kind.kind == DateKind.DATE_TIME) askTime = true else done(DateValue(it, null))
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun DateDialog(start: LocalDate, isLast: Boolean, answer: (PromptAnswer) -> Unit, onPick: (LocalDate) -> Unit) {
    val state = rememberDatePickerState(start.atStartOfDay(ZoneOffset.UTC).toInstant().toEpochMilli())
    DatePickerDialog(
        onDismissRequest = { answer(PromptAnswer.Dismiss) },
        confirmButton = {
            TextButton(
                { state.selectedDateMillis?.let { onPick(Instant.ofEpochMilli(it).atZone(ZoneOffset.UTC).toLocalDate()) } },
                enabled = state.selectedDateMillis != null,
            ) { Text(stringResource(if (isLast) R.string.ok else R.string.next)) }
        },
        dismissButton = { ClearOrCancel(answer) },
    ) { DatePicker(state, Modifier.verticalScroll(rememberScrollState())) }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun TimeDialog(start: LocalTime, answer: (PromptAnswer) -> Unit, onPick: (LocalTime) -> Unit) {
    val state = rememberTimePickerState(start.hour, start.minute)
    AlertDialog(
        onDismissRequest = { answer(PromptAnswer.Dismiss) },
        text = { Column(Modifier.verticalScroll(rememberScrollState())) { TimePicker(state) } },
        confirmButton = { TextButton({ onPick(LocalTime.of(state.hour, state.minute)) }) { Text(stringResource(R.string.ok)) } },
        dismissButton = { ClearOrCancel(answer) },
    )
}

@Composable
private fun ClearOrCancel(answer: (PromptAnswer) -> Unit) = Row {
    TextButton({ answer(PromptAnswer.Text("")) }) { Text(stringResource(R.string.clear)) }
    TextButton({ answer(PromptAnswer.Dismiss) }) { Text(stringResource(R.string.cancel)) }
}

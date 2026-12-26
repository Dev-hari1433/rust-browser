package dev.rustbrowser.ui

import androidx.compose.ui.graphics.Color
import dev.rustbrowser.ffi.DateKind
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** The formats of HTML inputs, which pages compare as texts. */
class DateValueTest {
    @Test
    fun everyKindIsReadAndWrittenTheSameWay() {
        for ((kind, text) in listOf(
            DateKind.DATE to "2026-02-28",
            DateKind.TIME to "09:05",
            DateKind.DATE_TIME to "2026-12-25T23:59",
            DateKind.MONTH to "2026-02",
            DateKind.WEEK to "2026-W53",
            // Its Monday belongs to the year before.
            DateKind.WEEK to "2025-W01",
        )) {
            assertEquals(text, DateValue.parse(kind, text).format(kind))
        }
    }

    @Test
    fun whatIsMissingOrWrongStaysEmpty() {
        for (kind in DateKind.entries) {
            for (text in listOf("", "junk", "2026-13-45T99:99")) {
                assertEquals("$kind $text", "", DateValue.parse(kind, text).format(kind))
            }
        }
    }

    @Test
    fun onlyWholeColorCodesAreColors() {
        assertEquals(Color(0xFFB7410E), colorOf("#b7410E"))
        for (code in listOf("", "#fff", "b7410e", "#b7410e0", "#gggggg")) assertNull(code, colorOf(code))
    }
}

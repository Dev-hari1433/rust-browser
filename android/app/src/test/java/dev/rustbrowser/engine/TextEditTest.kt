package dev.rustbrowser.engine

import org.junit.Assert.assertEquals
import org.junit.Test

class TextEditTest {
    @Test
    fun `typing appends`() = assertEquals(TextEdit(0, "o"), editBetween("hell", "hello"))

    @Test
    fun `a correction only replaces what differs`() =
        assertEquals(TextEdit(1, "lo"), editBetween("helo", "hello"))

    @Test
    fun `nothing changes when a word is committed as composed`() =
        assertEquals(TextEdit(0, ""), editBetween("hello", "hello"))

    @Test
    fun `deleting shortens`() = assertEquals(TextEdit(2, ""), editBetween("hello", "hel"))

    @Test
    fun `an accent replaces the whole character`() =
        assertEquals(TextEdit(1, "e\u0301"), editBetween("e", "e\u0301"))

    @Test
    fun `surrogate pairs are one character`() =
        assertEquals(TextEdit(1, "\uD83D\uDE01"), editBetween("\uD83D\uDE00", "\uD83D\uDE01"))
}

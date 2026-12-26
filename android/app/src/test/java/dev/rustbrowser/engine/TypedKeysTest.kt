package dev.rustbrowser.engine

import org.junit.Assert.assertEquals
import org.junit.Test

class TypedKeysTest {
    private val seen = StringBuilder()
    private val timers = ArrayDeque<() -> Unit>()
    private val keys = TypedKeys<Char>({ seen.append(it) }) { _, action -> timers += action }

    private fun type(text: String) = text.forEach { keys.type(it, isLetter = it.isLetter()) }

    @Test
    fun everyLetterWaitsForTheOneBefore() {
        type("ab^c")
        assertEquals("a", seen.toString())
        keys.settle()
        assertEquals("ab", seen.toString())
        keys.settle()
        assertEquals("other keys keep their place, but nobody waits for them", "ab^c", seen.toString())
        keys.settle()
        type("^^d")
        assertEquals("ab^c^^d", seen.toString())
    }

    @Test
    fun aPageThatSaysNothingDoesNotHoldThemUp() {
        type("abc")
        assertEquals("a", seen.toString())
        timers.removeFirst()()
        assertEquals("only the first letter waits", "abc", seen.toString())
        type("de")
        assertEquals("abcde", seen.toString())
        // Now it lets them in, perhaps in another field.
        keys.settle()
        type("fg")
        assertEquals("abcdef", seen.toString())
        keys.settle()
        assertEquals("abcdefg", seen.toString())
        // Meant for a letter that is through.
        timers.removeFirst()()
        assertEquals(true, keys.isBusy)
        timers.removeFirst()()
        assertEquals(false, keys.isBusy)
    }
}

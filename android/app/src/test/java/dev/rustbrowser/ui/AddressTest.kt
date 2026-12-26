package dev.rustbrowser.ui

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import org.junit.Assert.assertEquals
import org.junit.Test

/** The part that says whose page it is must not be mistaken. */
class AddressTest {
    private fun bold(url: String, domain: String): Pair<String, String> {
        val text = highlighted(url, domain, Color.Gray)
        val strong = text.spanStyles.filter { it.item.fontWeight == FontWeight.SemiBold }
        return text.text to strong.joinToString("|") { text.text.substring(it.start, it.end) }
    }

    @Test
    fun theDomainStandsOut() {
        assertEquals("m.youtube.com/watch?v=1" to "youtube.com", bold("https://m.youtube.com/watch?v=1", "youtube.com"))
        assertEquals("example.com" to "example.com", bold("https://www.example.com/", "example.com"))
        assertEquals("127.0.0.1:8080/a" to "127.0.0.1", bold("http://127.0.0.1:8080/a", "127.0.0.1"))
    }

    @Test
    fun imitationsDoNot() {
        assertEquals("evil.test", bold("https://bank.example.evil.test/bank.example", "evil.test").second)
        assertEquals("evil.test", bold("https://evil.test@x.evil.test/", "evil.test").second)
        assertEquals("", bold("https://evil.test/?bank.example", "bank.example").second)
        assertEquals("", bold("about:blank", "").second)
    }
}

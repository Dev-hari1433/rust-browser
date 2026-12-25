package dev.rustbrowser.device

import java.nio.file.Files
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Test

class FilesTest {
    @Test
    fun namesFromOtherAppsStayInTheirDirectory() {
        assertEquals("a.pdf", Uploads.safeName("a.pdf"))
        assertEquals(".._.._etc_passwd", Uploads.safeName("../../etc/passwd"))
        for (name in listOf(null, "", " ", ".", "..")) assertEquals("file", Uploads.safeName(name))
    }

    @Test
    fun thePickerRatherOffersTooMuch() {
        assertArrayEquals(arrayOf("image/png"), Uploads.mimeTypes(listOf("image/png", "image/png")))
        assertArrayEquals(arrayOf("*/*"), Uploads.mimeTypes(listOf("image/png", ".pdf")))
        assertArrayEquals(arrayOf("*/*"), Uploads.mimeTypes(emptyList()))
    }

    @Test
    fun downloadsNeverReplaceAFile() {
        val directory = Files.createTempDirectory("downloads").toFile()
        val names = List(3) { Downloads.freeName(directory, "a.tar.gz").also { it.createNewFile() }.name }
        assertEquals(listOf("a.tar.gz", "a.tar (1).gz", "a.tar (2).gz"), names)
        assertEquals("noextension", Downloads.freeName(directory, "noextension").name)
        directory.deleteRecursively()
    }
}

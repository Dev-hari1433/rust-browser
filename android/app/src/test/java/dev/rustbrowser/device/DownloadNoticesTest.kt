package dev.rustbrowser.device

import dev.rustbrowser.ffi.DownloadInfo
import dev.rustbrowser.ffi.DownloadState
import org.junit.Assert.assertEquals
import org.junit.Test

class DownloadNoticesTest {
    private fun download(id: Int, state: DownloadState, received: Long = 0) = DownloadInfo(
        id = id.toULong(), fileName = "file", mime = null, host = "files.test", received = received.toULong(), total = 200uL,
        state = state, error = null, path = "", publicUri = null, folder = null, private = false, createdAtMillis = 0,
    )

    @Test
    fun onlyAnotherStateIsNews() {
        val before = mapOf(1uL to DownloadState.RUNNING, 2uL to DownloadState.SAVED, 3uL to DownloadState.RUNNING)
        val now = listOf(
            download(1, DownloadState.RUNNING, 50), download(2, DownloadState.SAVED), download(3, DownloadState.PAUSED),
            download(4, DownloadState.QUEUED),
        )
        assertEquals(listOf(3uL, 4uL), DownloadNotices.changed(before, now).map { it.id })
    }

    @Test
    fun theShareIsOnlyKnownWithASize() {
        assertEquals(25, download(1, DownloadState.RUNNING, 50).percent)
        assertEquals("more than announced", 100, download(1, DownloadState.RUNNING, 500).percent)
        assertEquals(null, download(1, DownloadState.RUNNING, 50).copy(total = null).percent)
        assertEquals(null, download(1, DownloadState.RUNNING, 50).copy(total = 0uL).percent)
    }
}

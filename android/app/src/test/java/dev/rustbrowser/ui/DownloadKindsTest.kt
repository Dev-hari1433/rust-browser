package dev.rustbrowser.ui

import dev.rustbrowser.ffi.DownloadInfo
import dev.rustbrowser.ffi.DownloadState
import java.time.LocalDate
import java.time.ZoneOffset
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class DownloadKindsTest {
    private fun download(
        id: Int, name: String, mime: String? = null, host: String = "files.test", received: Long = 0, total: Long? = null,
        state: DownloadState = DownloadState.RUNNING, day: String = "2026-12-26",
    ) = DownloadInfo(
        id = id.toULong(), fileName = name, mime = mime, host = host, received = received.toULong(), total = total?.toULong(),
        state = state, error = null, path = "", publicUri = null, folder = null, private = false,
        createdAtMillis = LocalDate.parse(day).atStartOfDay().toInstant(ZoneOffset.UTC).toEpochMilli() + id,
    )

    @Test
    fun theTypeDecidesAndElseTheName() {
        val kinds = listOf(
            Triple("clip", "video/mp4", DownloadKind.VIDEO),
            Triple("song.mp3", "application/octet-stream", DownloadKind.AUDIO),
            Triple("photo.JPG", null, DownloadKind.IMAGES),
            Triple("report", "application/pdf; charset=binary", DownloadKind.DOCUMENTS),
            Triple("page.html", "text/html; charset=utf-8", DownloadKind.PAGES),
            Triple("notes.txt", "text/plain", DownloadKind.DOCUMENTS),
            Triple("app.apk", "application/vnd.android.package-archive", DownloadKind.OTHER),
            Triple("no ending", null, DownloadKind.OTHER),
        )
        for ((name, mime, kind) in kinds) assertEquals("$name as $mime", kind, DownloadKind.of(name, mime))
    }

    @Test
    fun theListIsByDayAndNarrowedByKindAndWords() {
        val downloads = listOf(
            download(1, "old.pdf", day = "2026-11-01"), download(2, "Rome guide.pdf", host = "travel.test", day = "2026-12-25"),
            download(3, "song.mp3"), download(4, "rome.mp4", host = "video.test"),
        )
        fun found(kind: DownloadKind?, search: String) =
            arranged(downloads, kind, search, LocalDate.parse("2026-12-26"), ZoneOffset.UTC).mapValues { (_, files) -> files.map { it.id.toInt() } }
        assertEquals(
            mapOf(DownloadDay.TODAY to listOf(4, 3), DownloadDay.YESTERDAY to listOf(2), DownloadDay.EARLIER to listOf(1)), found(null, " "),
        )
        assertEquals(mapOf(DownloadDay.YESTERDAY to listOf(2), DownloadDay.EARLIER to listOf(1)), found(DownloadKind.DOCUMENTS, ""))
        assertEquals(mapOf(DownloadDay.YESTERDAY to listOf(2)), found(null, "ROME travel"))
        assertEquals(emptyMap<DownloadDay, List<Int>>(), found(DownloadKind.AUDIO, "rome"))
    }

    @Test
    fun speedAndRestAreKnownAfterAMoment() {
        val meter = SpeedMeter()
        fun at(time: Long, received: Long, state: DownloadState = DownloadState.RUNNING) =
            download(1, "a", received = received, total = 10_000, state = state).also { meter.update(listOf(it), time) }
        assertNull(meter.remaining(at(0, 1_000)))
        assertNull("too soon to tell", meter.remaining(at(100, 1_500)))
        assertEquals(7L, meter.remaining(at(1_000, 2_000).also { assertEquals(1_000L, meter.speed(it.id)) })?.minus(1))
        at(1_500, 2_000, DownloadState.PAUSED)
        assertNull("it does not count while it rests", meter.remaining(at(60_000, 2_000)))
    }
}

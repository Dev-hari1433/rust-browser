package dev.rustbrowser.ui

import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.runtime.mutableStateMapOf
import dev.rustbrowser.R
import dev.rustbrowser.ffi.DownloadInfo
import dev.rustbrowser.ffi.DownloadState
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId

/** What the list of downloads can be narrowed to. */
enum class DownloadKind(@get:StringRes val label: Int, @get:DrawableRes val icon: Int) {
    VIDEO(R.string.kind_video, R.drawable.ic_video),
    AUDIO(R.string.kind_audio, R.drawable.ic_audio),
    IMAGES(R.string.kind_images, R.drawable.ic_image),
    DOCUMENTS(R.string.kind_documents, R.drawable.ic_document),
    PAGES(R.string.kind_pages, R.drawable.ic_site),
    OTHER(R.string.kind_other, R.drawable.ic_file);

    companion object {
        /** Many servers call everything a stream of bytes, so then the name decides. */
        fun of(name: String, mime: String?): DownloadKind {
            val type = mime?.substringBefore(';')?.trim()?.lowercase().orEmpty()
            return when {
                type in PAGE_TYPES -> PAGES
                type.startsWith("video/") -> VIDEO
                type.startsWith("audio/") || type == "application/ogg" -> AUDIO
                type.startsWith("image/") -> IMAGES
                type.startsWith("text/") || DOCUMENT_TYPES.any(type::startsWith) -> DOCUMENTS
                else -> BY_EXTENSION[name.substringAfterLast('.', "").lowercase()] ?: OTHER
            }
        }

        private val PAGE_TYPES = setOf("text/html", "application/xhtml+xml", "multipart/related", "message/rfc822", "application/x-mimearchive")
        private val DOCUMENT_TYPES = listOf(
            "application/pdf", "application/msword", "application/vnd.ms-", "application/vnd.openxmlformats-officedocument",
            "application/vnd.oasis.opendocument", "application/epub", "application/rtf", "application/json", "application/xml",
        )
        private val BY_EXTENSION = mapOf(
            VIDEO to "mp4 mkv webm mov avi m4v 3gp", AUDIO to "mp3 m4a ogg opus wav flac aac", IMAGES to "jpg jpeg png gif webp svg avif heic bmp",
            DOCUMENTS to "pdf doc docx xls xlsx ppt pptx odt ods odp epub txt csv rtf md", PAGES to "html htm mhtml mht xhtml",
        ).flatMap { (kind, endings) -> endings.split(' ').map { it to kind } }.toMap()
    }
}

val DownloadInfo.kind: DownloadKind get() = DownloadKind.of(fileName, mime)

enum class DownloadDay(@get:StringRes val label: Int) {
    TODAY(R.string.today), YESTERDAY(R.string.yesterday), EARLIER(R.string.earlier);

    companion object {
        fun of(millis: Long, today: LocalDate, zone: ZoneId): DownloadDay {
            val day = Instant.ofEpochMilli(millis).atZone(zone).toLocalDate()
            return when {
                // The clock may have been set back since.
                day >= today -> TODAY
                day == today.minusDays(1) -> YESTERDAY
                else -> EARLIER
            }
        }
    }
}

/** The latest first, by day, and only what was asked for. Empty days are left out. */
fun arranged(
    downloads: List<DownloadInfo>,
    kind: DownloadKind?,
    search: String,
    today: LocalDate = LocalDate.now(),
    zone: ZoneId = ZoneId.systemDefault(),
): Map<DownloadDay, List<DownloadInfo>> {
    val words = search.trim().lowercase().split(' ').filter(String::isNotEmpty)
    return downloads
        .filter { kind == null || it.kind == kind }
        .filter { download -> words.all { it in download.fileName.lowercase() || it in download.host.lowercase() } }
        .sortedByDescending { it.createdAtMillis }
        .groupBy { DownloadDay.of(it.createdAtMillis, today, zone) }
        .toSortedMap()
}

/** How fast downloads are, from how much there was of them a little earlier. */
class SpeedMeter {
    private class Sample(val bytes: Long, val at: Long, val speed: Double?)

    // Who shows a speed is drawn again when it changes.
    private val samples = mutableStateMapOf<ULong, Sample>()

    /** Call with every change. [now] is in milliseconds and never goes back. */
    fun update(downloads: List<DownloadInfo>, now: Long) {
        samples.keys.retainAll(downloads.filter { it.state == DownloadState.RUNNING }.map { it.id }.toSet())
        for (download in downloads) {
            if (download.state != DownloadState.RUNNING) continue
            val before = samples[download.id]
            val bytes = download.received.toLong()
            if (before == null || bytes < before.bytes) {
                samples[download.id] = Sample(bytes, now, null)
                continue
            }
            val passed = now - before.at
            if (passed < SHORTEST) continue
            val measured = (bytes - before.bytes) * 1000.0 / passed
            // Steady enough to read, and still quick to follow.
            val speed = before.speed?.let { it * 0.6 + measured * 0.4 } ?: measured
            samples[download.id] = Sample(bytes, now, speed)
        }
    }

    /** In bytes per second. Null until it is known. */
    fun speed(id: ULong): Long? = samples[id]?.speed?.toLong()

    /** In seconds. */
    fun remaining(download: DownloadInfo): Long? {
        val speed = speed(download.id)?.takeIf { it > 0 } ?: return null
        val total = download.total?.toLong() ?: return null
        return ((total - download.received.toLong()).coerceAtLeast(0) + speed - 1) / speed
    }

    private companion object {
        const val SHORTEST = 700L
    }
}

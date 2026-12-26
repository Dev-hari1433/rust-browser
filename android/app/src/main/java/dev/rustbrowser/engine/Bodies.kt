package dev.rustbrowser.engine

import java.io.File
import java.io.IOException
import java.io.InputStream
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicLong
import kotlin.concurrent.thread

/** Files that servers sent instead of a page, until Rust says what to do with them. */
class Bodies {
    private val streams = ConcurrentHashMap<ULong, InputStream>()
    private val next = AtomicLong(1)

    fun keep(stream: InputStream): ULong = next.getAndIncrement().toULong().also { streams[it] = stream }

    /** Also ends [save], which then fails. */
    fun drop(id: ULong) {
        val stream = streams.remove(id) ?: return
        // Closing may wait for the network.
        thread { runCatching { stream.close() } }
    }

    /** Both functions are called on another thread, [onDone] with the size or an exception. */
    fun save(id: ULong, path: String, onProgress: (ULong) -> Unit, onDone: (Result<ULong>) -> Unit) {
        thread(name = "download $id") {
            onDone(
                runCatching {
                    val input = streams[id] ?: throw IOException("The download is gone")
                    input.use { copy(id, it, File(path), onProgress) }
                },
            )
            streams.remove(id)
        }
    }

    private fun copy(id: ULong, input: InputStream, file: File, onProgress: (ULong) -> Unit): ULong {
        val part = ByteArray(1 shl 16)
        var size = 0L
        var reported = System.nanoTime()
        file.outputStream().use { output ->
            while (true) {
                val length = input.read(part)
                if (length < 0) break
                // Someone else may be writing into the file already, after a pause.
                if (!streams.containsKey(id)) throw IOException("The download was stopped")
                output.write(part, 0, length)
                size += length
                val now = System.nanoTime()
                if (now - reported >= REPORT_NANOS) {
                    reported = now
                    onProgress(size.toULong())
                }
            }
        }
        return size.toULong()
    }

    private companion object {
        const val REPORT_NANOS = 200_000_000L
    }
}

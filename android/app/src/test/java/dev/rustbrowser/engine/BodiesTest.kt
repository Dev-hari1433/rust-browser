package dev.rustbrowser.engine

import java.io.ByteArrayInputStream
import java.io.IOException
import java.io.InputStream
import java.nio.file.Files
import java.util.concurrent.CountDownLatch
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import kotlin.concurrent.thread
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class BodiesTest {
    private val directory = Files.createTempDirectory("bodies").toFile().apply { deleteOnExit() }
    private val bodies = Bodies()
    private val results = LinkedBlockingQueue<Result<ULong>>()

    private fun save(id: ULong, name: String) =
        directory.resolve(name).also { file -> bodies.save(id, file.path, onProgress = {}, onDone = results::add) }

    private fun result() = checkNotNull(results.poll(10, TimeUnit.SECONDS)) { "No answer came" }

    @Test
    fun filesArriveWhole() {
        val content = ByteArray(300_000) { (it * 7).toByte() }
        val file = save(bodies.keep(ByteArrayInputStream(content)), "whole")
        assertEquals(content.size.toULong(), result().getOrThrow())
        assertArrayEquals(content, file.readBytes())
    }

    @Test
    fun everyFaultIsAnAnswer() {
        save(99u, "never-there")
        assertTrue(result().exceptionOrNull() is IOException)
        // The engine closes streams by itself when a tab goes.
        val closed = object : InputStream() {
            override fun read() = throw IOException("Stream is closed")
        }
        save(bodies.keep(closed), "closed")
        assertEquals("Stream is closed", result().exceptionOrNull()?.message)
        val broken = object : InputStream() {
            override fun read() = error("Already have EOF")
        }
        save(bodies.keep(broken), "broken")
        assertTrue(result().isFailure)
        val id = bodies.keep(ByteArrayInputStream(ByteArray(10)))
        bodies.save(id, "$directory/no/such/place", onProgress = {}, onDone = results::add)
        assertTrue(result().isFailure)
    }

    /** After a pause, the next attempt may write into the same file. */
    @Test
    fun nothingIsWrittenAfterTheStop() {
        val waits = CountDownLatch(1)
        val stopped = CountDownLatch(1)
        var reads = 0
        val slow = object : InputStream() {
            override fun read() = 1
            override fun read(part: ByteArray, offset: Int, length: Int): Int {
                if (reads++ > 0) {
                    waits.countDown()
                    // Closing does not wake every stream that waits for the network.
                    stopped.await()
                }
                return 100
            }
        }
        val id = bodies.keep(slow)
        val file = save(id, "paused")
        waits.await()
        bodies.drop(id)
        stopped.countDown()
        assertTrue(result().exceptionOrNull() is IOException)
        assertEquals(100, file.length())
    }

    @Test
    fun manyAtOnceThatStopAtAnyMoment() {
        val content = ByteArray(200_000) { it.toByte() }
        val count = 200
        val droppers = (0 until count).map { number ->
            val id = bodies.keep(ByteArrayInputStream(content))
            save(id, "many-$number")
            thread { if (number % 2 == 0) bodies.drop(id) }
        }
        droppers.forEach(Thread::join)
        val all = List(count) { result() }
        assertTrue("half of them were left alone", all.count { it.isSuccess } >= count / 2)
        assertTrue(all.all { it.isSuccess || it.exceptionOrNull() is IOException })
    }
}

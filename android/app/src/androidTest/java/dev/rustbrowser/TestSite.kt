package dev.rustbrowser

import java.io.Closeable
import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicInteger
import kotlin.concurrent.thread

/** A web server on the device, so that the tests do not depend on the network. */
class TestSite(
    private val pages: Map<String, String>,
    /** Offered as downloads, under the last part of their path. */
    private val files: Map<String, ByteArray> = emptyMap(),
) : Closeable {
    private val socket = ServerSocket(0, 50, InetAddress.getByName("127.0.0.1"))
    private val hits = ConcurrentHashMap<String, AtomicInteger>()

    init {
        thread(name = "test-site", isDaemon = true) {
            while (!socket.isClosed) {
                val client = runCatching { socket.accept() }.getOrNull() ?: break
                thread(isDaemon = true) { runCatching { client.use(::answer) } }
            }
        }
    }

    fun url(path: String) = "http://127.0.0.1:${socket.localPort}$path"

    fun hits(path: String) = hits[path]?.get() ?: 0

    private fun answer(client: Socket) {
        val lines = client.getInputStream().bufferedReader()
        val path = lines.readLine()?.split(' ')?.getOrNull(1) ?: return
        while (!lines.readLine().isNullOrEmpty()) Unit

        hits.getOrPut(path) { AtomicInteger() }.incrementAndGet()
        val file = files[path]
        val page = pages[path] ?: pages[path.substringBefore('?')]
        val body = file ?: (page ?: "not found").toByteArray()
        val type = if (file == null) {
            if (path.endsWith(".css")) "text/css" else "text/html; charset=utf-8"
        } else {
            "application/octet-stream\r\nContent-Disposition: attachment; filename=\"${path.substringAfterLast('/')}\""
        }
        val head = "HTTP/1.1 ${if (file == null && page == null) "404 Not Found" else "200 OK"}\r\n" +
            "Content-Type: $type\r\nContent-Length: ${body.size}\r\n" +
            "Cache-Control: no-store\r\nConnection: close\r\n\r\n"
        client.getOutputStream().run {
            write(head.toByteArray())
            write(body)
            flush()
        }
    }

    override fun close() = socket.close()
}

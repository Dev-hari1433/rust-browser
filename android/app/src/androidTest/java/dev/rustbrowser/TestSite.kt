package dev.rustbrowser

import java.io.Closeable
import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicInteger
import kotlin.concurrent.thread

/** A web server on the device, so that the tests do not depend on the network. */
class TestSite(private val pages: Map<String, String>) : Closeable {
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
        val page = pages[path]
        val body = (page ?: "not found").toByteArray()
        val head = "HTTP/1.1 ${if (page == null) "404 Not Found" else "200 OK"}\r\n" +
            "Content-Type: text/html; charset=utf-8\r\nContent-Length: ${body.size}\r\n" +
            "Cache-Control: no-store\r\nConnection: close\r\n\r\n"
        client.getOutputStream().run {
            write(head.toByteArray())
            write(body)
            flush()
        }
    }

    override fun close() = socket.close()
}

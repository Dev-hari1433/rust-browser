package dev.rustbrowser.e2e

import android.os.SystemClock
import java.io.Closeable
import java.io.InputStream
import java.io.OutputStream
import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket
import java.net.URLDecoder
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.CopyOnWriteArrayList
import kotlin.concurrent.thread

class Request(val method: String, val target: String, val headers: Map<String, String>, val body: String) {
    val path = target.substringBefore('?')
}

class Answer(
    val body: ByteArray,
    val type: String = "text/html; charset=utf-8",
    val status: String = "200 OK",
    val headers: List<String> = emptyList(),
    /** Sends the body this slowly. 0 is as fast as possible. */
    val bytesPerSecond: Int = 0,
    /** The same, for a speed that changes on the way. */
    val speed: () -> Int = { bytesPerSecond },
) {
    constructor(html: String, status: String = "200 OK", headers: List<String> = emptyList()) :
        this(html.toByteArray(), status = status, headers = headers)
}

/**
 * A website on the device. It remembers what the browser asked for, and what its pages
 * said: `say(text)` in a page shows a text and also sends it here. So the tests see both
 * what is on the screen and what really arrived at the server.
 */
class TestSite : Closeable {
    private val socket = ServerSocket(0, 50, InetAddress.getByName("127.0.0.1"))
    private val answers = ConcurrentHashMap<String, (Request) -> Answer>()
    val requests = CopyOnWriteArrayList<Request>()
    private val said = CopyOnWriteArrayList<String>()

    val port get() = socket.localPort

    init {
        thread(name = "test-site", isDaemon = true) {
            while (!socket.isClosed) {
                val client = runCatching { socket.accept() }.getOrNull() ?: break
                thread(isDaemon = true) { runCatching { client.use(::serve) } }
            }
        }
    }

    fun url(path: String) = "http://127.0.0.1:$port$path"

    /** What the pages of [measuredPage] told. */
    val sizes = CopyOnWriteArrayList<String>()

    fun on(path: String, answer: (Request) -> Answer) {
        answers[path] = answer
    }

    /** A page with a color of its own, to be recognized in pictures. */
    fun page(path: String, title: String, color: String = "#fff", body: String = "<h1>$title</h1>") {
        val html = html(title, color, body)
        on(path) { Answer(html) }
    }

    fun html(title: String, color: String, body: String) =
        """<!doctype html><html lang="en"><meta charset="utf-8"><title>$title</title>
        <meta name="viewport" content="width=device-width,initial-scale=1">
        <style>
          html { background: $color } body { margin: 16px; font: 20px sans-serif }
          a.big, button { display: block; width: 100%; padding: 20px; margin: 12px 0; font-size: 20px;
            box-sizing: border-box; background: #ddd; color: #000; border: 1px solid #333 }
          input, select { font-size: 20px; padding: 12px; width: 90% }
        </style>
        <script>
          function say(text) {
            fetch('/say?' + encodeURIComponent(text));
            const line = document.createElement('p');
            line.textContent = text;
            (document.body || document.documentElement).append(line);
          }
        </script><body>$body</body></html>"""

    /** A page like that, which also tells how much room the engine gives it, see [sizes]. */
    fun measuredPage(path: String, title: String, color: String) = page(
        path, title, color,
        """<h1>$title</h1><script>
             let last;
             setInterval(() => {
               const size = '$title:' + innerWidth + 'x' + innerHeight + ',' + Math.round(visualViewport.height);
               if (size != last) fetch('/room?' + (last = size));
             }, 500)
           </script>""",
    )

    fun hits(path: String) = requests.count { it.path == path }

    /** Waits until a page said something that `what` matches, and returns it. */
    fun waitForWords(what: Regex, timeout: Long = 40_000): String {
        val end = SystemClock.uptimeMillis() + timeout
        while (true) {
            said.firstOrNull(what::containsMatchIn)?.let { return it }
            check(SystemClock.uptimeMillis() < end) { "No page said $what, only $said. Requests: ${requests.map { it.target }}" }
            SystemClock.sleep(200)
        }
    }

    fun waitForWords(text: String, timeout: Long = 40_000) = waitForWords(Regex("^${Regex.escape(text)}$"), timeout)

    fun heard(text: String) = text in said

    fun forget() {
        said.clear()
        requests.clear()
    }

    private fun serve(client: Socket) {
        val request = read(client.getInputStream()) ?: return
        requests += request
        val answer = when {
            request.path == "/say" -> {
                said += URLDecoder.decode(request.target.substringAfter('?').replace("+", "%2B"), "UTF-8")
                Answer("")
            }
            request.path == "/room" -> {
                sizes += request.target.substringAfter('?')
                Answer("")
            }
            else -> answers[request.path]?.invoke(request) ?: Answer("nothing here", "404 Not Found")
        }
        write(client.getOutputStream(), request, answer)
    }

    private fun read(input: InputStream): Request? {
        fun line(): String {
            val bytes = StringBuilder()
            while (true) {
                val byte = input.read()
                if (byte < 0 || byte == '\n'.code) return bytes.toString().trimEnd('\r')
                bytes.append(byte.toChar())
            }
        }
        val (method, target) = line().split(' ').takeIf { it.size == 3 } ?: return null
        val headers = generateSequence { line().ifEmpty { null } }
            .associate { it.substringBefore(':').lowercase() to it.substringAfter(':').trim() }
        val body = ByteArray(headers["content-length"]?.toInt() ?: 0)
        var read = 0
        while (read < body.size) read += input.read(body, read, body.size - read).also { if (it < 0) return null }
        // One character for each byte, so that files survive.
        return Request(method, target, headers, String(body, Charsets.ISO_8859_1))
    }

    private fun write(output: OutputStream, request: Request, answer: Answer) {
        val size = answer.body.size
        val from = request.headers["range"]?.let { Regex("bytes=(\\d+)-").find(it) }?.groupValues?.get(1)?.toInt()?.coerceAtMost(size) ?: 0
        val status = if (from > 0) "206 Partial Content" else answer.status
        val headers = listOf(
            "Content-Type: ${answer.type}", "Content-Length: ${size - from}", "Accept-Ranges: bytes",
            "Cache-Control: no-store", "Connection: close",
        ) + answer.headers + if (from > 0) listOf("Content-Range: bytes $from-${size - 1}/$size") else emptyList()
        output.write(("HTTP/1.1 $status\r\n" + headers.joinToString("") { "$it\r\n" } + "\r\n").toByteArray())
        if (request.method == "HEAD") return
        var start = from
        while (start < size) {
            val speed = answer.speed()
            val step = if (speed == 0) size - start else minOf(speed / 5, size - start)
            output.write(answer.body, start, step)
            start += step
            if (speed == 0) continue
            output.flush()
            SystemClock.sleep(200)
        }
        output.flush()
    }

    override fun close() = socket.close()
}

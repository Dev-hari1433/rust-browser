package dev.rustbrowser.engine

import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.util.Base64
import android.util.Log
import androidx.annotation.MainThread
import androidx.annotation.WorkerThread
import dev.rustbrowser.R
import dev.rustbrowser.ffi.BrowserInterface
import dev.rustbrowser.ffi.ConsoleLevel
import dev.rustbrowser.ffi.EngineNews
import dev.rustbrowser.ffi.PageEvent
import dev.rustbrowser.ffi.PageRequest
import dev.rustbrowser.ffi.PageRules
import dev.rustbrowser.ffi.Verdict
import java.util.concurrent.Executors
import org.json.JSONArray
import org.json.JSONObject
import org.mozilla.geckoview.GeckoRuntime
import org.mozilla.geckoview.GeckoSession
import org.mozilla.geckoview.WebExtension

/**
 * The app's end of the extension in `assets/extension`, through which Rust judges requests
 * and changes pages. Pages load without it as well, but with ads.
 */
@MainThread
class PageExtension(
    private val runtime: GeckoRuntime,
    private val core: BrowserInterface,
    private val pages: () -> Collection<Page>,
    private val host: EngineHost,
    private val onReady: () -> Unit,
) {
    private var extension: WebExtension? = null
    private var background: WebExtension.Port? = null
    private var nextId = 1
    private val main = Handler(Looper.getMainLooper())
    private val worker = Executors.newSingleThreadExecutor { Thread(it, "page additions") }
    private val waiting = HashMap<Int, (Any?) -> Unit>()

    /** Whether to report what pages write to their console. */
    var console = false
        set(value) {
            field = value
            tell(JSONObject().put("type", "console").put("on", value))
        }

    /** What the extension does by itself. */
    var rules: PageRules? = null
        set(value) {
            if (value == null || value == field) return
            field = value
            send(value)
        }

    private fun send(rules: PageRules) = tell(
        JSONObject().put("type", "rules").put(
            "rules",
            JSONObject()
                .put("uncloak", rules.uncloak)
                .put("scriptless", JSONArray(rules.scriptless))
                .put("allScriptless", rules.allScriptless)
                .put("scripted", JSONArray(rules.scripted))
                .put("ads", JSONArray(rules.youtubeAds))
                .put("shorts", JSONArray(rules.youtubeShorts))
                .put("promoted", JSONArray(rules.youtubePromoted))
                .put("members", JSONArray(rules.youtubeMembers)),
        ),
    )

    fun install() {
        val controller = runtime.webExtensionController
        controller.ensureBuiltIn("resource://android/assets/extension/", "extension@rustbrowser.dev")
            .then { installed ->
                if (installed == null || installed.metaData.allowedInPrivateBrowsing) {
                    org.mozilla.geckoview.GeckoResult.fromValue(installed)
                } else {
                    controller.setAllowedInPrivateBrowsing(installed, true)
                }
            }
            .accept(
                { installed -> if (installed != null) listen(installed) else unavailable(null) },
                { error -> unavailable(error) },
            )
    }

    private fun unavailable(error: Throwable?) {
        Log.e(TAG, "The extension is missing, so nothing is blocked", error)
        host.onMessage(Message.Resource(R.string.blocker_fault))
        onReady()
    }

    private fun listen(installed: WebExtension) {
        extension = installed
        installed.setMessageDelegate(
            object : WebExtension.MessageDelegate {
                override fun onConnect(port: WebExtension.Port) {
                    background = port
                    port.setDelegate(
                        object : WebExtension.PortDelegate {
                            override fun onPortMessage(message: Any, port: WebExtension.Port) = contained {
                                if (message is JSONObject) receive(message, port)
                            }

                            override fun onDisconnect(port: WebExtension.Port) {
                                if (background === port) background = null
                            }
                        },
                    )
                }
            },
            "browser",
        )
        pages().forEach(::watch)
    }

    /** Lets the script in the page of a session talk to the app. */
    fun watch(page: Page) {
        val extension = extension ?: return
        page.session.webExtensionController.setMessageDelegate(
            extension,
            object : WebExtension.MessageDelegate {
                override fun onConnect(port: WebExtension.Port) {
                    page.port = port
                    port.setDelegate(
                        object : WebExtension.PortDelegate {
                            override fun onPortMessage(message: Any, port: WebExtension.Port) = contained {
                                if (message is JSONObject) receive(message, page)
                            }

                            override fun onDisconnect(port: WebExtension.Port) {
                                if (page.port === port) page.port = null
                            }
                        },
                    )
                    port.postMessage(JSONObject().put("type", "welcome"))
                }
            },
            "page",
        )
    }

    // --- The background script ---

    private fun receive(message: JSONObject, port: WebExtension.Port) {
        val id = message.optInt("id")
        fun answer(value: Any) =
            port.postMessage(JSONObject().put("type", "answer").put("id", id).put("value", value))
        when (message.getString("type")) {
            "ready" -> {
                port.postMessage(JSONObject().put("type", "welcome"))
                if (console) console = true
                rules?.let(::send)
                onReady()
            }
            "judge" -> answer(judge(message))
            "additions" -> {
                val zoom = pages().find { it.extensionTab == message.getInt("tab") }?.zoom ?: 1f
                prepare({ additions(message, zoom) }, ::answer)
            }
            "scripts" -> prepare({ core.pageScripts(message.getString("url")) }, ::answer)
            "tap" -> pages().find { it.extensionTab == message.getInt("tab") }?.tap =
                Tap(message.text("link"), message.getBoolean("control"), SystemClock.uptimeMillis())
            "hiding" -> prepare(
                {
                    core.hidingRules(
                        message.getString("url"), message.getJSONArray("classes").texts(), message.getJSONArray("ids").texts(),
                    )
                },
                ::answer,
            )
            "answered" -> {
                val status = message.getInt("status")
                if (status in 100..999) news(message, PageEvent.Response(status.toUShort(), message.text("server")))
            }
            "failed" -> news(message, PageEvent.RequestFailed(message.getString("error")))
            "icon" -> {
                val picture = Base64.decode(message.getString("picture"), Base64.DEFAULT)
                host.onIcon(message.getString("host"), picture)
            }
            "fault" -> host.onMessage(Message.Resource(R.string.blocker_fault))
            "answer" -> waiting.remove(id)?.invoke(message.opt("value").takeUnless { it == JSONObject.NULL })
        }
    }

    private fun news(message: JSONObject, event: PageEvent) {
        val page = page(message.getInt("tab"), message.getString("url")) ?: return
        core.engineNews(EngineNews.Page(page.tab, event))
    }

    /** What the extension has to return for a request. */
    private fun judge(message: JSONObject): JSONObject {
        val url = message.getString("url")
        val kind = message.getString("kind")
        val tab = message.getInt("tab")
        val page = if (kind == "main_frame") page(tab, url) else pages().find { it.extensionTab == tab }
        val request = PageRequest(
            tab = page?.tab,
            url = url,
            method = message.getString("method"),
            kind = kind,
            initiator = message.text("initiator"),
            page = message.text("page"),
            `private` = message.getBoolean("private"),
            canonical = message.text("canonical"),
        )
        return when (val verdict = core.judge(listOf(request)).single()) {
            Verdict.Allow -> JSONObject()
            Verdict.Block -> JSONObject().put("cancel", true)
            is Verdict.Redirect -> JSONObject().put("redirectUrl", verdict.url)
        }
    }

    /** Does something that may take longer than a frame, and answers on the main thread. */
    private fun prepare(work: () -> Any, answer: (Any) -> Unit) = worker.execute {
        contained {
            val value = work()
            main.post { contained { answer(value) } }
        }
    }

    @WorkerThread
    private fun additions(message: JSONObject, zoom: Float): JSONObject {
        val additions = core.pageAdditions(message.getString("url"))
        return JSONObject()
            .put("styles", JSONArray(additions.styles))
            .put("scripts", JSONArray(additions.scripts))
            .put("procedures", JSONArray(additions.procedures))
            .put("zoom", zoom.toDouble())
    }

    /**
     * The page behind the extension's number for a tab. The first request of a page comes
     * before its script can say where it runs, but then the address is known.
     */
    private fun page(extensionTab: Int, url: String): Page? {
        if (extensionTab < 0) return null
        pages().find { it.extensionTab == extensionTab }?.let { return it }
        val free = pages().filter { it.extensionTab == null && it.session.isOpen }
        val address = url.substringBefore('#')
        val page = free.singleOrNull { it.expected?.substringBefore('#') == address } ?: free.singleOrNull()
        return page?.also { it.extensionTab = extensionTab }
    }

    fun zoom(page: Page) {
        val tab = page.extensionTab ?: return
        tell(JSONObject().put("type", "zoom").put("tab", tab).put("zoom", page.zoom.toDouble()))
    }

    /** Moves the video of a page by this much. Returns whether the page could be asked. */
    fun skip(page: Page, seconds: Int): Boolean {
        val tab = page.extensionTab ?: return false
        if (background == null) return false
        tell(JSONObject().put("type", "skip").put("tab", tab).put("seconds", seconds))
        return true
    }

    /** Lets the video cover the page, or not any more. */
    fun fill(page: Page, on: Boolean) {
        page.port?.postMessage(JSONObject().put("type", "fill").put("on", on))
    }

    /** Icons that the app no longer has are to be sent again. */
    fun forgetIcons() = tell(JSONObject().put("type", "forget"))

    /** Asks for the value of the header `Cookie`. Null if it could not be found out. */
    fun cookies(url: String, private: Boolean, answer: (String?) -> Unit) {
        if (background == null) return answer(null)
        val id = nextId++
        waiting[id] = { answer(it as? String) }
        tell(JSONObject().put("type", "cookies").put("id", id).put("url", url).put("private", private))
    }

    private fun tell(message: JSONObject) {
        background?.postMessage(message)
    }

    // --- The script in a page ---

    private fun receive(message: JSONObject, page: Page) {
        when (message.getString("type")) {
            "video" -> {
                val (width, height) = message.getInt("width") to message.getInt("height")
                page.media.inPage = VideoSize(width, height).takeIf { width > 0 && height > 0 }
            }
            "hello" -> {
                page.media.inPage = null
                val tab = message.getInt("tab")
                pages().filter { it.extensionTab == tab && it !== page }.forEach { it.extensionTab = null }
                val isNew = page.extensionTab != tab
                page.extensionTab = tab
                if (isNew && page.zoom != 1f) zoom(page)
            }
            "console" -> {
                val level = when (message.getString("level")) {
                    "error" -> ConsoleLevel.ERROR
                    "warn" -> ConsoleLevel.WARNING
                    "debug" -> ConsoleLevel.DEBUG
                    else -> ConsoleLevel.INFO
                }
                if (console) core.engineNews(EngineNews.Console(page.tab, level, message.getString("message")))
            }
            "article" -> host.onArticle(page.tab, message.getString("url"))
            "html" -> waiting.remove(message.getInt("id"))?.invoke(message.text("html"))
        }
    }

    /** Asks for the HTML of a page as it is now. Null if it is too large or not a web page. */
    fun read(page: Page, answer: (String?) -> Unit) {
        val port = page.port ?: return answer(null)
        val id = nextId++
        waiting[id] = { answer(it as? String) }
        port.postMessage(JSONObject().put("type", "read").put("id", id).put("limit", MAX_HTML))
    }

    private fun contained(action: () -> Unit) {
        try {
            action()
        } catch (error: Exception) {
            // Neither a strange message nor a fault in Rust may end the app.
            Log.e(TAG, "A message of the extension went wrong", error)
        }
    }

    private fun JSONObject.text(name: String): String? =
        opt(name).takeUnless { it == JSONObject.NULL }?.toString()?.takeIf(String::isNotEmpty)

    private fun JSONArray.texts() = List(length()) { getString(it) }

    private companion object {
        const val TAG = "RustBrowser"
        const val MAX_HTML = 8_000_000
    }
}

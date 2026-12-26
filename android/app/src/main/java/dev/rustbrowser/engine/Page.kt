package dev.rustbrowser.engine

import android.os.SystemClock
import dev.rustbrowser.ffi.PageTap
import java.io.File
import org.mozilla.geckoview.GeckoSession
import org.mozilla.geckoview.GeckoSession.PermissionDelegate.ContentPermission
import org.mozilla.geckoview.WebExtension

/** What the user touched, as the script in the page tells it. */
class Tap(val link: String?, val onControl: Boolean, private val at: Long) {
    /** Whether it has opened a window already. */
    var isUsed = false

    fun isYoungerThan(millis: Long) = SystemClock.uptimeMillis() - at < millis
}

class Opener(val tab: ULong, val url: String, val tap: PageTap?)

/** What the engine keeps for a tab that has a page. Only used on the main thread. */
class Page(val tab: ULong, val private: Boolean, val session: GeckoSession) {
    var zoom = 1f

    /** Whether the engine was told that the page is on screen. Null for a new session. */
    var active: Boolean? = null

    /** The address that is about to load, to recognize the page by its first request. */
    var expected: String? = null

    /** The site that is shown. */
    var host: String? = null

    /** The address that is shown. */
    var url: String? = null

    /** What the user touched last in it. */
    var tap: Tap? = null

    /** The page that opened this one while it was still empty, until it is known what for. */
    var opener: Opener? = null

    /** The number that extensions know the tab by. */
    var extensionTab: Int? = null

    /** The way to the extension's script in the page. */
    var port: WebExtension.Port? = null

    /** The latest history of the tab, with what was typed into the pages and where they stood. */
    var state: GeckoSession.SessionState? = null

    /** A document that the app wrote for this tab. */
    var document: File? = null

    /** What it plays. Set right after the page was made. */
    lateinit var media: PageMedia

    /** Whether it goes on playing although the app is not on screen. */
    var playsUnseen = false

    /** Whether the view leaves it alone when its surface goes. */
    var isKept = false

    /** What the page may do until it is left. Rust remembers the user's choice, not Gecko. */
    val granted = mutableListOf<ContentPermission>()

    /** For what a crash leaves behind: everything belongs to a page that is gone. */
    fun forgetConnection() {
        extensionTab = null
        port = null
        playsUnseen = false
        media.forget()
    }
}

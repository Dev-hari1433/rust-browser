package dev.rustbrowser.engine

import kotlin.math.abs
import org.mozilla.geckoview.PanZoomController

/** What the app does with a finger on the page. All distances are in pixels of the screen. */
interface TouchHost {
    /** The page scrolls by so much, up if negative, and the bars go with it. */
    fun onScroll(distance: Float)

    fun onScrollEnd()

    fun areBarsShown(): Boolean

    /** The page is at its top, and is pulled further down. */
    fun onPull(distance: Float)

    fun onPullEnd(released: Boolean)

    /** Whether there is a page before, or after this one. */
    fun canTurn(back: Boolean): Boolean

    /** The finger came in from an edge of the screen: [distance] is positive towards the middle. */
    fun onTurn(back: Boolean, distance: Float)

    fun onTurnEnd(back: Boolean, released: Boolean)
}

/**
 * Tells what a finger on the page means. The page comes first: what it does with a touch by
 * itself, such as moving a map, leaves the app alone.
 */
class PageTouches(private val slop: Float, private val edge: Float, private val host: TouchHost) {
    private enum class Kind { UNKNOWN, NOTHING, SCROLL, PULL, TURN_BACK, TURN_FORWARD }

    private var touch = 0
    private var kind = Kind.NOTHING
    private var startX = 0f
    private var startY = 0f
    private var lastY = 0f
    private var width = 0f

    /** What the page said about this touch. It answers a little later. */
    private var isKnown = false
    private var belongsToPage = false
    private var scrollable = 0
    private var overscroll = 0

    /** Returns a number for [learn]. */
    fun begin(x: Float, y: Float, width: Float): Int {
        end(released = false)
        kind = Kind.UNKNOWN
        isKnown = false
        startX = x
        startY = y
        lastY = y
        this.width = width
        return ++touch
    }

    fun learn(touch: Int, result: Int, scrollable: Int, overscroll: Int) {
        if (touch != this.touch) return
        isKnown = true
        belongsToPage = result == PanZoomController.INPUT_RESULT_HANDLED_CONTENT
        this.scrollable = scrollable
        this.overscroll = overscroll
    }

    fun move(x: Float, y: Float) {
        if (kind == Kind.UNKNOWN && isKnown) kind = kindOf(x - startX, y - startY)
        when (kind) {
            // Nor is it made up for later, or the bars would jump.
            Kind.UNKNOWN -> Unit
            Kind.SCROLL -> host.onScroll(y - lastY)
            Kind.PULL -> host.onPull((y - startY - slop).coerceAtLeast(0f))
            Kind.TURN_BACK -> host.onTurn(true, (x - startX - slop).coerceAtLeast(0f))
            Kind.TURN_FORWARD -> host.onTurn(false, (startX - x - slop).coerceAtLeast(0f))
            Kind.NOTHING -> Unit
        }
        lastY = y
    }

    private fun kindOf(right: Float, down: Float): Kind {
        if (abs(right) < slop && abs(down) < slop) return Kind.UNKNOWN
        if (belongsToPage) return Kind.NOTHING
        fun scrolls(flag: Int) = scrollable and flag != 0
        if (abs(right) > abs(down) * 1.5f) {
            return when {
                right > 0 && startX < edge && !scrolls(PanZoomController.SCROLLABLE_FLAG_LEFT) && host.canTurn(true) -> Kind.TURN_BACK
                right < 0 && startX > width - edge && !scrolls(PanZoomController.SCROLLABLE_FLAG_RIGHT) && host.canTurn(false) ->
                    Kind.TURN_FORWARD
                else -> Kind.NOTHING
            }
        }
        val isAtTop = !scrolls(PanZoomController.SCROLLABLE_FLAG_TOP)
        return when {
            down > 0 && isAtTop && host.areBarsShown() ->
                if (overscroll and PanZoomController.OVERSCROLL_FLAG_VERTICAL != 0) Kind.PULL else Kind.NOTHING
            scrolls(PanZoomController.SCROLLABLE_FLAG_TOP or PanZoomController.SCROLLABLE_FLAG_BOTTOM) -> Kind.SCROLL
            // A page that cannot scroll must not keep the bars away.
            down > 0 -> Kind.SCROLL
            else -> Kind.NOTHING
        }
    }

    /** Not [released] if Android took the touch away, or if a second finger came. */
    fun end(released: Boolean) {
        val ended = kind
        kind = Kind.NOTHING
        when (ended) {
            Kind.SCROLL -> host.onScrollEnd()
            Kind.PULL -> host.onPullEnd(released)
            Kind.TURN_BACK -> host.onTurnEnd(true, released)
            Kind.TURN_FORWARD -> host.onTurnEnd(false, released)
            Kind.UNKNOWN, Kind.NOTHING -> Unit
        }
    }
}

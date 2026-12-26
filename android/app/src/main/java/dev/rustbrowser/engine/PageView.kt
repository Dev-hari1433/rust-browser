package dev.rustbrowser.engine

import android.content.Context
import android.os.Bundle
import android.view.MotionEvent
import android.view.accessibility.AccessibilityNodeInfo
import android.view.accessibility.AccessibilityNodeProvider
import org.mozilla.geckoview.GeckoView

/** The view that pages are in. */
class PageView(context: Context) : GeckoView(context) {
    /** Follows the finger for what the app itself does with it. */
    var touches: PageTouches? = null

    override fun onTouchEvent(event: MotionEvent): Boolean {
        val touches = touches ?: return super.onTouchEvent(event)
        // On the screen, because the view itself moves with the bars.
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                val touch = touches.begin(event.rawX, event.rawY, resources.displayMetrics.widthPixels.toFloat())
                onTouchEventForDetailResult(event).accept(
                    { page ->
                        if (page != null) {
                            touches.learn(touch, page.handledResult(), page.scrollableDirections(), page.overscrollDirections())
                        }
                    },
                    // The page is gone.
                    {},
                )
                return true
            }
            MotionEvent.ACTION_MOVE -> touches.move(event.rawX, event.rawY)
            MotionEvent.ACTION_UP -> touches.end(released = true)
            MotionEvent.ACTION_CANCEL, MotionEvent.ACTION_POINTER_DOWN -> touches.end(released = false)
        }
        return super.onTouchEvent(event)
    }

    /** Null as long as nothing covers the page. */
    private var covered: Int? = null

    /**
     * Bars of the app cover the page: [all] pixels of its height, if nothing is hidden. The page
     * starts [top] pixels down, and [hidden] of all of them are out of the way.
     */
    fun placeBars(top: Int, hidden: Int, all: Int) {
        translationY = top.toFloat()
        if (all != covered) {
            covered = all
            // Never outside of what the engine expects while one changes after the other.
            setVerticalClipping(0)
            setDynamicToolbarMaxHeight(all)
        }
        setVerticalClipping(-hidden)
    }

    private var gecko: AccessibilityNodeProvider? = null
    private var named: AccessibilityNodeProvider? = null

    override fun getAccessibilityNodeProvider(): AccessibilityNodeProvider? {
        val provider = super.getAccessibilityNodeProvider()
        if (provider !== gecko) {
            gecko = provider
            named = provider?.let { NamedNodes(it, context.packageName) }
        }
        return named
    }
}

/**
 * Asked for something that just left the page, Gecko answers with an empty node that belongs
 * to no app. On Android 8 that crashes whoever asked, such as a screen reader.
 */
private class NamedNodes(private val nodes: AccessibilityNodeProvider, private val app: String) :
    AccessibilityNodeProvider() {

    override fun createAccessibilityNodeInfo(virtualViewId: Int): AccessibilityNodeInfo? =
        named(nodes.createAccessibilityNodeInfo(virtualViewId))

    override fun findFocus(focus: Int): AccessibilityNodeInfo? = named(nodes.findFocus(focus))

    override fun findAccessibilityNodeInfosByText(text: String, virtualViewId: Int): List<AccessibilityNodeInfo>? =
        nodes.findAccessibilityNodeInfosByText(text, virtualViewId)

    override fun addExtraDataToAccessibilityNodeInfo(
        virtualViewId: Int, info: AccessibilityNodeInfo, extraDataKey: String, arguments: Bundle?,
    ) = nodes.addExtraDataToAccessibilityNodeInfo(virtualViewId, info, extraDataKey, arguments)

    override fun performAction(virtualViewId: Int, action: Int, arguments: Bundle?): Boolean =
        nodes.performAction(virtualViewId, action, arguments)

    private fun named(node: AccessibilityNodeInfo?) = node?.apply { if (packageName == null) packageName = app }
}

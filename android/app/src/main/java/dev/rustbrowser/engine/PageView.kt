package dev.rustbrowser.engine

import android.content.Context
import android.os.Bundle
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.accessibility.AccessibilityNodeInfo
import android.view.accessibility.AccessibilityNodeProvider
import android.view.inputmethod.CursorAnchorInfo
import android.view.inputmethod.ExtractedText
import android.view.inputmethod.ExtractedTextRequest
import android.view.inputmethod.InputMethodManager
import org.mozilla.geckoview.GeckoSession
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

    private val keyboard = context.getSystemService(InputMethodManager::class.java)
    private val keys = TypedKeys<KeyEvent>(::pass) { time, action -> postDelayed(action, time) }

    /** The page has said where the cursor is. */
    fun onCursor() = keys.settle()

    override fun onKeyDown(keyCode: Int, event: KeyEvent): Boolean = typed(event) || super.onKeyDown(keyCode, event)

    override fun onKeyUp(keyCode: Int, event: KeyEvent): Boolean = typed(event) || super.onKeyUp(keyCode, event)

    /** Only what goes into a text field queues: games want their keys at once. */
    private fun typed(event: KeyEvent): Boolean {
        if (event.isSystem || event.keyCode == KeyEvent.KEYCODE_BACK) return false
        val isLetter = event.action == KeyEvent.ACTION_DOWN && event.unicodeChar != 0 && !event.isCtrlPressed && !event.isMetaPressed &&
            keyboard.isActive(this) && keyboard.isAcceptingText
        if (!isLetter && !keys.isBusy) return false
        keys.type(event, isLetter)
        return true
    }

    private fun pass(event: KeyEvent) {
        if (event.action == KeyEvent.ACTION_UP) super.onKeyUp(event.keyCode, event) else super.onKeyDown(event.keyCode, event)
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

/** Tells of the cursor, and leaves the keyboard on the screen to [usual]. */
class CursorWatch(
    private val usual: GeckoSession.TextInputDelegate,
    private val onCursor: () -> Unit,
) : GeckoSession.TextInputDelegate {
    override fun updateSelection(session: GeckoSession, selStart: Int, selEnd: Int, compositionStart: Int, compositionEnd: Int) {
        usual.updateSelection(session, selStart, selEnd, compositionStart, compositionEnd)
        onCursor()
    }

    override fun restartInput(session: GeckoSession, reason: Int) = usual.restartInput(session, reason)

    override fun showSoftInput(session: GeckoSession) = usual.showSoftInput(session)

    override fun hideSoftInput(session: GeckoSession) = usual.hideSoftInput(session)

    override fun updateExtractedText(session: GeckoSession, request: ExtractedTextRequest, text: ExtractedText) =
        usual.updateExtractedText(session, request, text)

    override fun updateCursorAnchorInfo(session: GeckoSession, info: CursorAnchorInfo) = usual.updateCursorAnchorInfo(session, info)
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

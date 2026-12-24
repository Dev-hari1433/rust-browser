package dev.rustbrowser.engine

import android.annotation.SuppressLint
import android.content.Context
import android.os.Bundle
import android.view.HapticFeedbackConstants
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.SurfaceHolder
import android.view.SurfaceView
import android.view.ViewConfiguration
import android.view.accessibility.AccessibilityManager
import android.view.accessibility.AccessibilityNodeInfo
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputMethodManager
import androidx.compose.runtime.mutableFloatStateOf
import androidx.core.view.ViewCompat
import dev.rustbrowser.R
import dev.rustbrowser.ffi.Key
import dev.rustbrowser.ffi.Touch
import kotlin.math.abs
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch

/**
 * The window Servo draws into with OpenGL ES, and the source of all page input.
 *
 * Nothing is drawn on the UI thread; this view only forwards events.
 */
@SuppressLint("ViewConstructor") // Never inflated from XML.
class BrowserSurfaceView(context: Context, private val engine: BrowserEngine) :
    SurfaceView(context), SurfaceHolder.Callback {

    private var attached = false
    /** Whether a field of the page wants the keyboard. */
    private var editing = false
    private var multiline = false
    private var scope: CoroutineScope? = null
    private val inputMethods = context.getSystemService(InputMethodManager::class.java)
    private val accessibilityManager = context.getSystemService(AccessibilityManager::class.java)
    private val accessibility = PageAccessibility(this, engine)

    private var finger: Finger? = null
    private val touchSlop = ViewConfiguration.get(context).scaledTouchSlop
    private val pullDistance = PULL_DISTANCE_DP * resources.displayMetrics.density

    /** How far the page is pulled down: at 1, letting go reloads it. */
    val pulled = mutableFloatStateOf(0f)

    init {
        ViewCompat.setAccessibilityDelegate(this, accessibility)
        isFocusable = true
        isFocusableInTouchMode = true
        holder.addCallback(this)
    }

    // --- Surface lifecycle ---

    override fun surfaceCreated(holder: SurfaceHolder) = Unit // Always followed by surfaceChanged.

    override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) {
        if (attached) {
            engine.send { resizeSurface(width.toUInt(), height.toUInt()) }
        } else {
            attached = true
            engine.attachSurface(holder.surface, width, height, resources.displayMetrics.density)
        }
    }

    override fun surfaceDestroyed(holder: SurfaceHolder) {
        // Does not wait: the engine holds its own reference to the window, so a
        // frame that is still being drawn goes nowhere instead of crashing.
        attached = false
        engine.send { detachSurface() }
    }

    // --- Touch ---

    /**
     * Forwards raw touches. Servo recognises taps, scrolling, pinching and flings
     * itself, so that pages get to see and cancel them first. Recognising a fling
     * here as well would scroll twice.
     *
     * Two gestures are the app's own, and take the finger away from the page: a long
     * press, and pulling the page down when it cannot scroll any further up.
     */
    override fun onTouchEvent(event: MotionEvent): Boolean {
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                finger = Finger(event.getPointerId(0), event.x, event.y)
                postDelayed(longPress, ViewConfiguration.getLongPressTimeout().toLong())
                send(event, 0, Touch.DOWN)
            }
            MotionEvent.ACTION_POINTER_DOWN -> {
                stopGestures()
                send(event, event.actionIndex, Touch.DOWN)
            }
            MotionEvent.ACTION_MOVE ->
                if (!pull(event)) repeat(event.pointerCount) { send(event, it, Touch.MOVE) }
            MotionEvent.ACTION_POINTER_UP -> send(event, event.actionIndex, Touch.UP)
            MotionEvent.ACTION_UP -> {
                send(event, event.actionIndex, Touch.UP)
                if (pulled.floatValue >= 1f) engine.send { reload() }
                stopGestures()
                performClick()
            }
            MotionEvent.ACTION_CANCEL -> {
                repeat(event.pointerCount) { send(event, it, Touch.CANCEL) }
                stopGestures()
            }
            else -> return super.onTouchEvent(event)
        }
        return true
    }

    /** Called for accessibility services; pages receive the touch itself. */
    override fun performClick(): Boolean {
        super.performClick()
        return true
    }

    private fun send(event: MotionEvent, index: Int, phase: Touch) {
        if (finger?.owner != Owner.PULL && finger?.owner != Owner.LONG_PRESS) {
            engine.touch(event.getPointerId(index), phase, event.getX(index), event.getY(index))
        }
    }

    /** Returns whether the finger is pulling the page down. */
    private fun pull(event: MotionEvent): Boolean {
        val finger = finger ?: return false
        val down = event.y - finger.y
        val across = abs(event.x - finger.x)
        if (maxOf(abs(down), across) > touchSlop) {
            removeCallbacks(longPress)
            // The page may take a moment to say whether it is at its top.
            if (finger.owner == Owner.UNDECIDED && finger.atTop != null) {
                if (finger.atTop == true && down > across) {
                    finger.owner = Owner.PULL
                    engine.touch(finger.pointer, Touch.CANCEL, event.x, event.y)
                } else {
                    finger.owner = Owner.PAGE
                }
            }
        }
        if (finger.owner != Owner.PULL) return false
        pulled.floatValue = ((down - touchSlop) / pullDistance).coerceIn(0f, 1f)
        return true
    }

    private fun stopGestures() {
        removeCallbacks(longPress)
        finger = null
        pulled.floatValue = 0f
    }

    private val longPress = Runnable {
        val finger = finger ?: return@Runnable
        // The engine also ends the touch.
        finger.owner = Owner.LONG_PRESS
        performHapticFeedback(HapticFeedbackConstants.LONG_PRESS)
        engine.send { longPress(finger.x, finger.y) }
    }

    private enum class Owner { UNDECIDED, PAGE, PULL, LONG_PRESS }

    /** The first finger on the page, until another one joins it. */
    private class Finger(val pointer: Int, val x: Float, val y: Float) {
        /** Null until the page has answered. */
        var atTop: Boolean? = null
        /** Undecided and page touches both go to the page. */
        var owner = Owner.UNDECIDED
    }

    // --- Accessibility ---

    /** Spoken after the text of a link. */
    val linkDescription: String get() = context.getString(R.string.link)

    override fun dispatchHoverEvent(event: MotionEvent): Boolean =
        accessibility.dispatchHoverEvent(event) || super.dispatchHoverEvent(event)

    override fun performAccessibilityAction(action: Int, arguments: Bundle?): Boolean = when (action) {
        AccessibilityNodeInfo.ACTION_SCROLL_FORWARD -> accessibility.scroll(forward = true)
        AccessibilityNodeInfo.ACTION_SCROLL_BACKWARD -> accessibility.scroll(forward = false)
        else -> super.performAccessibilityAction(action, arguments)
    }

    private val accessibilityListener = AccessibilityManager.AccessibilityStateChangeListener { enabled ->
        engine.send { setAccessibility(enabled) }
    }

    // --- Keyboard ---

    override fun onAttachedToWindow() {
        super.onAttachedToWindow()
        // Otherwise the address bar gets the focus at launch before Android 9.
        post(::requestFocus)
        scope = CoroutineScope(Dispatchers.Main.immediate).also { scope ->
            scope.launch { engine.pageAtTop.collect { finger?.atTop = it } }
            scope.launch { engine.accessibleNodes.collect(accessibility::update) }
            scope.launch {
                engine.keyboard.collect { request ->
                    when (request) {
                        is KeyboardRequest.Show -> showKeyboard(request.multiline)
                        KeyboardRequest.Hide -> hideKeyboard()
                    }
                }
            }
        }
        accessibilityManager.addAccessibilityStateChangeListener(accessibilityListener)
        engine.send { setAccessibility(accessibilityManager.isEnabled) }
    }

    override fun onDetachedFromWindow() {
        accessibilityManager.removeAccessibilityStateChangeListener(accessibilityListener)
        stopGestures()
        scope?.cancel()
        scope = null
        super.onDetachedFromWindow()
    }

    private fun showKeyboard(multiline: Boolean) {
        editing = true
        this.multiline = multiline
        requestFocus()
        // A different field may need a different keyboard.
        inputMethods.restartInput(this)
        inputMethods.showSoftInput(this, 0)
    }

    private fun hideKeyboard() {
        editing = false
        inputMethods.hideSoftInputFromWindow(windowToken, 0)
    }

    // Before Android 9 this view gets the focus whenever the address bar loses it,
    // and must not keep the keyboard open then.
    override fun onCheckIsTextEditor() = editing

    override fun onCreateInputConnection(attributes: EditorInfo): InputConnection? {
        if (!editing) return null
        // The engine does not say whether a field is a password, so never let the
        // keyboard learn from or suggest what is typed.
        attributes.inputType = EditorInfo.TYPE_CLASS_TEXT or EditorInfo.TYPE_TEXT_FLAG_NO_SUGGESTIONS
        attributes.imeOptions = EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING or
            EditorInfo.IME_FLAG_NO_EXTRACT_UI or EditorInfo.IME_FLAG_NO_FULLSCREEN
        if (multiline) {
            attributes.inputType = attributes.inputType or EditorInfo.TYPE_TEXT_FLAG_MULTI_LINE
            attributes.imeOptions = attributes.imeOptions or EditorInfo.IME_ACTION_NONE
        } else {
            attributes.imeOptions = attributes.imeOptions or EditorInfo.IME_ACTION_GO
        }
        return PageInputConnection(this, engine)
    }

    override fun onKeyDown(keyCode: Int, event: KeyEvent): Boolean =
        engine.handleKey(event) || super.onKeyDown(keyCode, event)

    private companion object {
        const val PULL_DISTANCE_DP = 96f
    }
}

/** Sends a hardware or soft key press to the page. Returns whether it was one. */
internal fun BrowserEngine.handleKey(event: KeyEvent): Boolean {
    val key = when (event.keyCode) {
        KeyEvent.KEYCODE_DEL -> Key.BACKSPACE
        KeyEvent.KEYCODE_FORWARD_DEL -> Key.DELETE
        KeyEvent.KEYCODE_ENTER, KeyEvent.KEYCODE_NUMPAD_ENTER -> Key.ENTER
        KeyEvent.KEYCODE_TAB -> Key.TAB
        KeyEvent.KEYCODE_DPAD_LEFT -> Key.LEFT
        KeyEvent.KEYCODE_DPAD_RIGHT -> Key.RIGHT
        KeyEvent.KEYCODE_DPAD_UP -> Key.UP
        KeyEvent.KEYCODE_DPAD_DOWN -> Key.DOWN
        else -> null
    }
    if (key != null) {
        pressKey(key)
        return true
    }
    val character = event.unicodeChar
    val isText = character != 0 && !Character.isISOControl(character) &&
        !event.isCtrlPressed && !event.isMetaPressed &&
        character and android.view.KeyCharacterMap.COMBINING_ACCENT == 0
    if (isText) insertText(String(Character.toChars(character)))
    return isText
}

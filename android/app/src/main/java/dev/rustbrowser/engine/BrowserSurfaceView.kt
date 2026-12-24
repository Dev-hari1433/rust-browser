package dev.rustbrowser.engine

import android.annotation.SuppressLint
import android.content.Context
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.SurfaceHolder
import android.view.SurfaceView
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputMethodManager
import dev.rustbrowser.ffi.Key
import dev.rustbrowser.ffi.Touch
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

    init {
        isFocusable = true
        isFocusableInTouchMode = true
        holder.addCallback(this)
    }

    // --- Surface lifecycle ---

    override fun surfaceCreated(holder: SurfaceHolder) = Unit // Always followed by surfaceChanged.

    override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) {
        if (attached) {
            engine.resizeSurface(width, height)
        } else {
            attached = true
            engine.attachSurface(holder.surface, width, height, resources.displayMetrics.density)
        }
    }

    override fun surfaceDestroyed(holder: SurfaceHolder) {
        // Does not wait: the engine holds its own reference to the window, so a
        // frame that is still being drawn goes nowhere instead of crashing.
        attached = false
        engine.detachSurface()
    }

    // --- Touch ---

    /**
     * Forwards raw touches. Servo recognises taps, scrolling, pinching and flings
     * itself, so that pages get to see and cancel them first. Recognising a fling
     * here as well would scroll twice.
     */
    override fun onTouchEvent(event: MotionEvent): Boolean {
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN, MotionEvent.ACTION_POINTER_DOWN ->
                send(event, event.actionIndex, Touch.DOWN)
            MotionEvent.ACTION_MOVE ->
                repeat(event.pointerCount) { send(event, it, Touch.MOVE) }
            MotionEvent.ACTION_POINTER_UP ->
                send(event, event.actionIndex, Touch.UP)
            MotionEvent.ACTION_UP -> {
                send(event, event.actionIndex, Touch.UP)
                performClick()
            }
            MotionEvent.ACTION_CANCEL ->
                repeat(event.pointerCount) { send(event, it, Touch.CANCEL) }
            else -> return super.onTouchEvent(event)
        }
        return true
    }

    /** Called for accessibility services; pages receive the touch itself. */
    override fun performClick(): Boolean {
        super.performClick()
        return true
    }

    private fun send(event: MotionEvent, index: Int, phase: Touch) =
        engine.touch(event.getPointerId(index), phase, event.getX(index), event.getY(index))

    // --- Keyboard ---

    override fun onAttachedToWindow() {
        super.onAttachedToWindow()
        // Otherwise the address bar gets the focus at launch before Android 9.
        post(::requestFocus)
        scope = CoroutineScope(Dispatchers.Main.immediate).also { scope ->
            scope.launch {
                engine.keyboard.collect { request ->
                    when (request) {
                        is KeyboardRequest.Show -> showKeyboard(request.multiline)
                        KeyboardRequest.Hide -> hideKeyboard()
                    }
                }
            }
        }
    }

    override fun onDetachedFromWindow() {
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

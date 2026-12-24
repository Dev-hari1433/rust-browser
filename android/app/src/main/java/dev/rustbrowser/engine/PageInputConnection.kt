package dev.rustbrowser.engine

import android.view.KeyEvent
import android.view.View
import android.view.inputmethod.BaseInputConnection
import dev.rustbrowser.ffi.Key
import java.text.BreakIterator

/**
 * Lets the soft keyboard type into the focused field of the page.
 *
 * The field's text lives in the engine, so edits are sent as insertions and key
 * presses. Text that the keyboard is still composing is already inserted, and is
 * corrected in place whenever the keyboard changes its mind.
 */
internal class PageInputConnection(view: View, private val engine: BrowserEngine) :
    BaseInputConnection(view, false) {

    private var composing = ""

    override fun setComposingText(text: CharSequence, newCursorPosition: Int): Boolean {
        replaceComposing(text.toString())
        return true
    }

    override fun commitText(text: CharSequence, newCursorPosition: Int): Boolean {
        replaceComposing(text.toString())
        composing = ""
        return true
    }

    override fun finishComposingText(): Boolean {
        composing = ""
        return true
    }

    override fun deleteSurroundingText(beforeLength: Int, afterLength: Int): Boolean {
        repeat(beforeLength) { engine.pressKey(Key.BACKSPACE) }
        repeat(afterLength) { engine.pressKey(Key.DELETE) }
        return true
    }

    override fun sendKeyEvent(event: KeyEvent): Boolean {
        if (event.action == KeyEvent.ACTION_DOWN) {
            composing = ""
            engine.handleKey(event)
        }
        return true
    }

    override fun performEditorAction(actionCode: Int): Boolean {
        engine.pressKey(Key.ENTER)
        return true
    }

    private fun replaceComposing(text: String) {
        val edit = editBetween(composing, text)
        repeat(edit.backspaces) { engine.pressKey(Key.BACKSPACE) }
        edit.insertion.split('\n').forEachIndexed { index, line ->
            if (index > 0) engine.pressKey(Key.ENTER)
            if (line.isNotEmpty()) engine.insertText(line)
        }
        composing = text
    }
}

internal data class TextEdit(val backspaces: Int, val insertion: String)

/** The smallest edit at the end of [old] that turns it into [new]. */
internal fun editBetween(old: String, new: String): TextEdit {
    // Backspace removes a whole user-perceived character, so the shared prefix
    // may only end where both strings have a character boundary.
    val oldBoundaries = characterBoundaries(old)
    val newBoundaries = characterBoundaries(new).toSet()
    val shared = old.commonPrefixWith(new).length
    val keep = oldBoundaries.last { it <= shared && it in newBoundaries }
    return TextEdit(
        backspaces = oldBoundaries.count { it > keep },
        insertion = new.substring(keep),
    )
}

private fun characterBoundaries(text: String): List<Int> {
    val iterator = BreakIterator.getCharacterInstance().apply { setText(text) }
    return generateSequence(iterator.first()) { iterator.next().takeIf { it != BreakIterator.DONE } }.toList()
}

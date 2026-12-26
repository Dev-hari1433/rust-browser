package dev.rustbrowser.engine

/**
 * Lets the keys of a real keyboard reach a page one after the other. The engine puts a letter
 * where it believes the cursor to be, and learns from the page where it went. If the next letter
 * comes before that, both can change places.
 */
class TypedKeys<T>(
    private val pass: (T) -> Unit,
    /** Does something after so many milliseconds. */
    private val later: (Long, () -> Unit) -> Unit,
) {
    private data class Waiting<T>(val key: T, val isLetter: Boolean)

    private val queue = ArrayDeque<Waiting<T>>()

    /** The letter that the page has not confirmed yet, or 0. */
    private var open = 0
    private var last = 0

    /** Some pages do not let letters in, and say nothing. Only the first one waits there. */
    private var isAnswering = true

    /** Whether keys have to queue. */
    val isBusy get() = open != 0

    fun type(key: T, isLetter: Boolean) {
        if (isBusy) queue += Waiting(key, isLetter) else send(Waiting(key, isLetter))
    }

    /** The page has said where the cursor is now. */
    fun settle() {
        isAnswering = true
        goOn()
    }

    private fun goOn() {
        open = 0
        while (!isBusy) send(queue.removeFirstOrNull() ?: return)
    }

    private fun send(next: Waiting<T>) {
        if (next.isLetter && isAnswering) {
            val letter = ++last
            open = letter
            later(LONGEST) {
                if (open == letter) {
                    isAnswering = false
                    goOn()
                }
            }
        }
        pass(next.key)
    }

    private companion object {
        const val LONGEST = 1_000L
    }
}

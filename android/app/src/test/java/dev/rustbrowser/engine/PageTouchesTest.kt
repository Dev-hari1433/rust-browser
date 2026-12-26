package dev.rustbrowser.engine

import org.junit.Assert.assertEquals
import org.junit.Test
import org.mozilla.geckoview.PanZoomController

class PageTouchesTest {
    private val events = mutableListOf<String>()
    private var barsShown = true
    private var pagesAround = true

    private val touches = PageTouches(
        slop = 10f, edge = 30f,
        object : TouchHost {
            override fun onScroll(distance: Float) = events.add("scroll ${distance.toInt()}").let {}
            override fun onScrollEnd() = events.add("scrolled").let {}
            override fun areBarsShown() = barsShown
            override fun onPull(distance: Float) = events.add("pull ${distance.toInt()}").let {}
            override fun onPullEnd(released: Boolean) = events.add("pulled $released").let {}
            override fun canTurn(back: Boolean) = pagesAround
            override fun onTurn(back: Boolean, distance: Float) = events.add("turn $back ${distance.toInt()}").let {}
            override fun onTurnEnd(back: Boolean, released: Boolean) = events.add("turned $back $released").let {}
        },
    )

    /** A finger that goes from one place to others, on a page of 1000 pixels. */
    private fun drag(
        vararg places: Pair<Int, Int>,
        scrollable: Int = BOTTOM,
        result: Int = PanZoomController.INPUT_RESULT_HANDLED,
        overscroll: Int = PanZoomController.OVERSCROLL_FLAG_VERTICAL,
    ): List<String> {
        events.clear()
        val (startX, startY) = places.first()
        val touch = touches.begin(startX.toFloat(), startY.toFloat(), 1000f)
        touches.learn(touch, result, scrollable, overscroll)
        places.drop(1).forEach { (x, y) -> touches.move(x.toFloat(), y.toFloat()) }
        touches.end(released = true)
        return events.toList()
    }

    @Test
    fun scrollingMovesTheBars() {
        assertEquals(listOf("scroll -40", "scroll -60", "scrolled"), drag(500 to 500, 500 to 460, 500 to 400))
        // In the middle of a page, pulling down is scrolling as well.
        assertEquals(listOf("scroll 50", "scrolled"), drag(500 to 500, 500 to 550, scrollable = TOP or BOTTOM))
        assertEquals("a trembling finger is a tap", emptyList<String>(), drag(500 to 500, 504 to 495))
    }

    @Test
    fun onlyTheTopOfAPageCanBePulled() {
        assertEquals(listOf("pull 90", "pulled true"), drag(500 to 100, 500 to 200))
        barsShown = false
        assertEquals("first the bars come back", listOf("scroll 100", "scrolled"), drag(500 to 100, 500 to 200))
        barsShown = true
        // `overscroll-behavior` in a page says that it has a use for that itself.
        assertEquals(emptyList<String>(), drag(500 to 100, 500 to 200, overscroll = 0))
    }

    @Test
    fun edgesTurnThePage() {
        assertEquals(listOf("turn true 90", "turned true true"), drag(5 to 500, 105 to 510))
        assertEquals(listOf("turn false 90", "turned false true"), drag(995 to 500, 895 to 510))
        assertEquals("not from the middle", emptyList<String>(), drag(400 to 500, 500 to 510))
        assertEquals("the page itself moves sideways", emptyList<String>(), drag(5 to 500, 105 to 510, scrollable = LEFT))
        pagesAround = false
        assertEquals("there is nowhere to go", emptyList<String>(), drag(5 to 500, 105 to 510))
    }

    @Test
    fun aMapKeepsItsTouches() {
        val map = PanZoomController.INPUT_RESULT_HANDLED_CONTENT
        assertEquals(emptyList<String>(), drag(500 to 500, 500 to 300, result = map))
        assertEquals(emptyList<String>(), drag(5 to 500, 205 to 500, result = map))
    }

    @Test
    fun answersThatComeTooLateAreForAnotherTouch() {
        val first = touches.begin(500f, 500f, 1000f)
        val second = touches.begin(500f, 500f, 1000f)
        touches.learn(first, PanZoomController.INPUT_RESULT_HANDLED, BOTTOM, 0)
        touches.move(500f, 400f)
        assertEquals("nothing is known yet", emptyList<String>(), events)
        touches.learn(second, PanZoomController.INPUT_RESULT_HANDLED, BOTTOM, 0)
        touches.move(500f, 380f)
        // A second finger zooms, and takes the touch away.
        touches.end(released = false)
        assertEquals(listOf("scroll -20", "scrolled"), events)
    }

    private companion object {
        const val TOP = PanZoomController.SCROLLABLE_FLAG_TOP
        const val BOTTOM = PanZoomController.SCROLLABLE_FLAG_BOTTOM
        const val LEFT = PanZoomController.SCROLLABLE_FLAG_LEFT
    }
}

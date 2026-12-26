package dev.rustbrowser.ui

import androidx.compose.animation.core.animate
import androidx.compose.animation.core.tween
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.automirrored.filled.ArrowForward
import androidx.compose.material.icons.filled.Refresh
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.painter.Painter
import androidx.compose.ui.graphics.vector.rememberVectorPainter
import androidx.compose.ui.hapticfeedback.HapticFeedback
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import dev.rustbrowser.engine.TouchHost
import kotlin.math.roundToInt
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch

/**
 * The bars around the page, and how far they are out of the way. They are pushed by the finger on
 * the page, and come to rest either shown or hidden.
 */
@Stable
class Bars(private val scope: CoroutineScope) {
    /** In pixels, and all of it if nothing is hidden. */
    var top by mutableIntStateOf(0)
    var bottom by mutableIntStateOf(0)

    /** From 0 to 1. Both bars move together. */
    var hidden by mutableFloatStateOf(0f)
        private set
    private var settling: Job? = null

    val hiddenTop get() = (top * hidden).roundToInt()
    val hiddenBottom get() = (bottom * hidden).roundToInt()

    fun push(distance: Float) {
        val length = maxOf(top, bottom)
        if (length == 0) return
        settling?.cancel()
        hidden = (hidden - distance / length).coerceIn(0f, 1f)
    }

    fun settle() = moveTo(if (hidden < 0.5f) 0f else 1f)

    fun show() = moveTo(0f)

    private fun moveTo(target: Float) {
        settling?.cancel()
        if (hidden == target) return
        settling = scope.launch {
            animate(hidden, target, animationSpec = tween(SETTLE_MS)) { value, _ -> hidden = value }
        }
    }
}

/** What a finger on the page does besides scrolling it: moves the bars, reloads, or turns the page. */
@Stable
class PageGestures(
    private val scope: CoroutineScope,
    private val haptic: HapticFeedback,
    /** How far to pull for something to happen, in pixels. */
    private val threshold: Float,
    val bars: Bars,
) : TouchHost {
    var canHide = false

    /** Whether pulling the page down loads it again. */
    var canPull = true
    var canGoBack = false
    var canGoForward = false
    var onReload: () -> Unit = {}
    var onGo: (back: Boolean) -> Unit = {}

    /** 1 is far enough. */
    var pulled by mutableFloatStateOf(0f)
        private set
    var turned by mutableFloatStateOf(0f)
        private set
    var turnsBack by mutableStateOf(true)
        private set

    override fun onScroll(distance: Float) {
        if (canHide) bars.push(distance)
    }

    override fun onScrollEnd() = bars.settle()

    override fun areBarsShown() = bars.hidden == 0f

    override fun onPull(distance: Float) {
        if (!canPull) return
        val next = resisted(distance)
        if (next >= 1 && pulled < 1) feel()
        pulled = next
    }

    override fun onPullEnd(released: Boolean) {
        if (released && pulled >= 1) onReload()
        release(pulled) { pulled = it }
    }

    override fun canTurn(back: Boolean) = if (back) canGoBack else canGoForward

    override fun onTurn(back: Boolean, distance: Float) {
        turnsBack = back
        val next = resisted(distance)
        if (next >= 1 && turned < 1) feel()
        turned = next
    }

    override fun onTurnEnd(back: Boolean, released: Boolean) {
        if (released && turned >= 1) onGo(back)
        release(turned) { turned = it }
    }

    /** The further it is, the less it gives way. */
    private fun resisted(distance: Float): Float {
        val part = distance / threshold
        return if (part < 1) part else 1 + (part - 1) / 4
    }

    private fun feel() = haptic.performHapticFeedback(HapticFeedbackType.LongPress)

    private fun release(from: Float, set: (Float) -> Unit) {
        scope.launch { animate(from, 0f, animationSpec = tween(SETTLE_MS)) { value, _ -> set(value) } }
    }
}

@Composable
fun rememberPageGestures(): PageGestures {
    val scope = rememberCoroutineScope()
    val haptic = LocalHapticFeedback.current
    val density = LocalDensity.current
    return remember(scope, haptic, density) {
        PageGestures(scope, haptic, with(density) { PULL_DISTANCE.toPx() }, Bars(scope))
    }
}

/** What comes in with the finger, and is filled once letting go does something. */
@Composable
fun GestureSigns(gestures: PageGestures, modifier: Modifier) = Box(modifier.fillMaxSize()) {
    val isPulled by remember(gestures) { derivedStateOf { gestures.pulled > 0f } }
    if (isPulled) {
        Sign(
            rememberVectorPainter(Icons.Default.Refresh), { gestures.pulled }, turning = true,
            Modifier.align(Alignment.TopCenter).offset {
                IntOffset(0, (gestures.pulled * 56.dp.toPx() - 44.dp.toPx()).roundToInt())
            },
        )
    }
    val isTurned by remember(gestures) { derivedStateOf { gestures.turned > 0f } }
    if (isTurned) {
        val back = gestures.turnsBack
        Sign(
            rememberVectorPainter(if (back) Icons.AutoMirrored.Filled.ArrowBack else Icons.AutoMirrored.Filled.ArrowForward),
            { gestures.turned }, turning = false,
            Modifier.align(if (back) Alignment.CenterStart else Alignment.CenterEnd).offset {
                val x = (gestures.turned * 56.dp.toPx() - 44.dp.toPx()).roundToInt()
                IntOffset(if (back) x else -x, 0)
            },
        )
    }
}

@Composable
private fun Sign(icon: Painter, progress: () -> Float, turning: Boolean, modifier: Modifier) {
    val isReady by remember { derivedStateOf { progress() >= 1f } }
    val colors = MaterialTheme.colorScheme
    Surface(
        modifier.size(44.dp).clearAndSetSemantics {}, shape = CircleShape, shadowElevation = 4.dp,
        color = if (isReady) colors.primary else colors.surfaceContainerHighest,
        contentColor = if (isReady) colors.onPrimary else colors.onSurface,
    ) {
        Box(contentAlignment = Alignment.Center) {
            Icon(icon, null, Modifier.size(22.dp).graphicsLayer { if (turning) rotationZ = progress() * 270f })
        }
    }
}

private const val SETTLE_MS = 180
private val PULL_DISTANCE = 96.dp

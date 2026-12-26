package dev.rustbrowser.ui

import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Spacer
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.luminance
import dev.rustbrowser.R
import kotlin.math.PI
import kotlin.math.sin
import kotlin.random.Random

/** The colors of one landscape, from far to near. */
@Immutable
class Light(val sky: List<Color>, val glow: Color, val ridges: List<Color>)

/**
 * A landscape behind the start page. They are drawn, not loaded: that costs no storage and no
 * reading, and is sharp on every screen.
 */
@Immutable
enum class Scenery(
    /** How the settings know it. */
    val id: String,
    @get:StringRes val label: Int,
    val night: Light,
    val day: Light,
    /** Where the light comes from, as a part of the width and height. */
    val sun: Offset,
    /** How high the hills are; water has none. */
    val height: Float,
) {
    EMBER(
        "ember", R.string.scenery_ember,
        Light(sky(0xFF0B0D18, 0xFF1A1B38, 0xFF4E2740, 0xFFB64E2E), Color(0xFFFF8A3C), sky(0xFF4A2338, 0xFF27182D, 0xFF0F111A)),
        Light(sky(0xFFD9E4F7, 0xFFEFE6EC, 0xFFFFDCC4, 0xFFFFBE8F), Color(0xFFFFE9CF), sky(0xFFF0B898, 0xFFF7D8C6, 0xFFFFFFFF)),
        Offset(0.72f, 0.66f), 0.05f,
    ),
    TIDE(
        "tide", R.string.scenery_tide,
        Light(sky(0xFF070C18, 0xFF0D2036, 0xFF17465A, 0xFF4F9296), Color(0xFFBFE8DC), sky(0xFF1B4C5C, 0xFF0F2A38, 0xFF0B141F)),
        Light(sky(0xFFD5E7F5, 0xFFDDF0F1, 0xFFCBE9E4, 0xFFA8DAD6), Color(0xFFFFFFFF), sky(0xFF93CCCB, 0xFFC3E4E2, 0xFFFFFFFF)),
        Offset(0.3f, 0.62f), 0.012f,
    ),
    AURORA(
        "aurora", R.string.scenery_aurora,
        Light(sky(0xFF070A16, 0xFF0B1B2B, 0xFF0F3D3E, 0xFF206B58), Color(0xFF5FE0A8), sky(0xFF17403F, 0xFF10262C, 0xFF0D121B)),
        Light(sky(0xFFE0ECF4, 0xFFDDF1E8, 0xFFC7ECD8, 0xFFA5DDBF), Color(0xFFF4FFE9), sky(0xFF8FCBAC, 0xFFC4E5D2, 0xFFFFFFFF)),
        Offset(0.45f, 0.34f), 0.07f,
    ),
    DUSK(
        "dusk", R.string.scenery_dusk,
        Light(sky(0xFF120D22, 0xFF2A1A45, 0xFF64335E, 0xFFC4706E), Color(0xFFFFC09A), sky(0xFF4B2A51, 0xFF2A1A38, 0xFF13101E)),
        Light(sky(0xFFE3DDF5, 0xFFF1DDEC, 0xFFFBD3D7, 0xFFF7B7B4), Color(0xFFFFF0E2), sky(0xFFDDA3AF, 0xFFF0CDD3, 0xFFFFFFFF)),
        Offset(0.2f, 0.6f), 0.06f,
    ),
    MIST(
        "mist", R.string.scenery_mist,
        Light(sky(0xFF0E1219, 0xFF1A232F, 0xFF31404F, 0xFF62737F), Color(0xFFD5DEE3), sky(0xFF3B4A57, 0xFF222D38, 0xFF10151D)),
        Light(sky(0xFFE6EBF1, 0xFFE9EEF2, 0xFFDDE4EA, 0xFFC6D1DA), Color(0xFFFFFFFF), sky(0xFFB4C1CC, 0xFFD6DEE5, 0xFFFFFFFF)),
        Offset(0.6f, 0.55f), 0.09f,
    ),
    DAWN(
        "dawn", R.string.scenery_dawn,
        Light(sky(0xFF0A1024, 0xFF1C2A55, 0xFF515A8E, 0xFFD69A7C), Color(0xFFFFDFA8), sky(0xFF3A4270, 0xFF1F2747, 0xFF0F1322)),
        Light(sky(0xFFCFDDF8, 0xFFE1E4F8, 0xFFF9E4DA, 0xFFFFD3AE), Color(0xFFFFFBE6), sky(0xFFB9BEDD, 0xFFDDE0EF, 0xFFFFFFFF)),
        Offset(0.5f, 0.68f), 0.035f,
    ),
    ;

    companion object {
        /** The names that are no single landscape. */
        const val RANDOM = "random"
        const val OWN = "own"
        const val NONE = "none"

        /** Nothing was chosen yet: a landscape, except for those who asked for black screens. */
        private const val AUTO = "auto"

        fun chosen(id: String, black: Boolean) = if (id != AUTO) id else if (black) NONE else RANDOM

        /** Null for a plain background. The [seed] decides where the user left it open. */
        fun of(id: String, seed: ULong): Scenery? = when (id) {
            NONE -> null
            else -> entries.firstOrNull { it.id == id } ?: entries[(seed % entries.size.toULong()).toInt()]
        }
    }
}

private fun sky(vararg colors: Long) = colors.map(::Color)

/** Fills its place with the landscape, as light or dark as the app is. */
@Composable
fun Landscape(scenery: Scenery, modifier: Modifier = Modifier) {
    val dark = MaterialTheme.colorScheme.surface.luminance() < 0.5f
    val light = if (dark) scenery.night else scenery.day
    // On black screens, the nearest hill joins the black bar below it.
    val nearest = MaterialTheme.colorScheme.surface
    Spacer(
        // Kept as a picture, so that what moves in front of it does not have it painted again.
        modifier.graphicsLayer { compositingStrategy = CompositingStrategy.Offscreen }.drawWithCache {
            val horizon = size.height * HORIZON
            val sky = Brush.verticalGradient(light.sky, endY = horizon + size.height * 0.1f)
            val sun = Offset(size.width * scenery.sun.x, size.height * scenery.sun.y)
            val glow = Brush.radialGradient(
                0f to light.glow.copy(alpha = if (dark) 0.5f else 0.85f), 0.35f to light.glow.copy(alpha = 0.16f), 1f to Color.Transparent,
                center = sun, radius = size.maxDimension * 0.42f,
            )
            val ridges = light.ridges.mapIndexed { index, color ->
                val isLast = index == light.ridges.lastIndex
                ridge(size, horizon + size.height * (0.02f + index * 0.09f), size.height * scenery.height * (if (isLast) 0.45f else 1f), scenery.ordinal * 7 + index) to
                    if (isLast) nearest else color
            }
            val stars = if (dark) starsIn(size, scenery.ordinal) else emptyList()
            onDrawBehind {
                drawRect(sky)
                stars.forEach { (place, brightness) -> drawCircle(Color.White.copy(alpha = brightness), density * (0.4f + brightness), place) }
                drawRect(glow)
                ridges.forEach { (path, color) -> drawPath(path, color) }
            }
        },
    )
}

/** Three waves over each other, which never repeat within the width of a phone. */
private fun ridge(size: Size, base: Float, height: Float, seed: Int): Path {
    val phase = seed * 1.7f
    return Path().apply {
        moveTo(0f, size.height)
        for (step in 0..RIDGE_STEPS) {
            val x = step.toFloat() / RIDGE_STEPS
            val angle = x * 2 * PI.toFloat()
            val wave = sin(angle * 0.8f + phase) + 0.45f * sin(angle * 2.1f + phase * 2.3f) + 0.16f * sin(angle * 5.3f + phase * 0.7f)
            lineTo(x * size.width, base - wave * height)
        }
        lineTo(size.width, size.height)
        close()
    }
}

private fun starsIn(size: Size, seed: Int): List<Pair<Offset, Float>> = Random(seed + 11).run {
    List(STARS) { Offset(nextFloat() * size.width, nextFloat() * nextFloat() * size.height * 0.5f) to 0.15f + nextFloat() * 0.5f }
}

private const val HORIZON = 0.66f
private const val RIDGE_STEPS = 72
private const val STARS = 60

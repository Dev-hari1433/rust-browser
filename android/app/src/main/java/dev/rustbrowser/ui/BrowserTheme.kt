package dev.rustbrowser.ui

import android.graphics.Color as AndroidColor
import android.os.Build
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.LocalActivity
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.ColorScheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Shapes
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.dynamicDarkColorScheme
import androidx.compose.material3.dynamicLightColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.rustbrowser.ffi.Theme

/**
 * Colors that Material has no name for. Everything else comes from `MaterialTheme`, and nothing
 * in the screens has a color of its own.
 */
@Immutable
data class BrandColors(
    /** From top to bottom, behind the start page. */
    val canvas: List<Color>,
    /** The fire of the emblem. Only for what is raised or switched on. */
    val ember: List<Color>,
    /** On [ember]. */
    val onEmber: Color,
    /** Panels that let the start page's background through. */
    val glass: Color,
    val glassEdge: Color,
)

val LocalBrandColors = staticCompositionLocalOf { DARK_BRAND }

val MaterialTheme.brand: BrandColors
    @Composable get() = LocalBrandColors.current

@Composable
fun isDark(theme: Theme): Boolean = when (theme) {
    Theme.SYSTEM -> isSystemInDarkTheme()
    Theme.LIGHT -> false
    Theme.DARK, Theme.AMOLED -> true
}

@Composable
fun BrowserTheme(theme: Theme, dynamic: Boolean = false, content: @Composable () -> Unit) {
    val dark = isDark(theme)
    val context = LocalContext.current
    val isDynamic = dynamic && Build.VERSION.SDK_INT >= Build.VERSION_CODES.S
    val colors = remember(theme, dark, isDynamic, context) {
        val colors = when {
            isDynamic -> if (dark) dynamicDarkColorScheme(context) else dynamicLightColorScheme(context)
            dark -> DARK_COLORS
            else -> LIGHT_COLORS
        }
        if (theme == Theme.AMOLED) colors.onBlack() else colors
    }
    val brand = remember(colors) {
        val base = if (dark) DARK_BRAND else LIGHT_BRAND
        when {
            isDynamic -> base.copy(
                canvas = listOf(colors.surface, colors.surfaceContainer),
                ember = listOf(colors.primary, colors.tertiary), onEmber = colors.onPrimary,
            )
            theme == Theme.AMOLED -> base.copy(canvas = listOf(Color.Black, Color.Black))
            else -> base
        }
    }
    CompositionLocalProvider(LocalBrandColors provides brand) {
        MaterialTheme(colors, shapes = SHAPES, typography = TYPOGRAPHY, content = content)
    }
}

/** Keeps the icons of the system's bars visible: they have to stand out from what is below. */
@Composable
fun SystemBars(background: Color) {
    val dark = background.luminance() < 0.5f
    val activity = LocalActivity.current as? ComponentActivity
    LaunchedEffect(activity, dark) {
        val style = SystemBarStyle.auto(AndroidColor.TRANSPARENT, AndroidColor.TRANSPARENT) { dark }
        activity?.enableEdgeToEdge(statusBarStyle = style, navigationBarStyle = style)
    }
}

/** Makes private tabs look different at first sight, whatever the theme. */
@Composable
fun PrivateColors(private: Boolean, content: @Composable () -> Unit) {
    val black = MaterialTheme.colorScheme.background == Color.Black
    val brand = when {
        !private -> MaterialTheme.brand
        black -> PRIVATE_BRAND.copy(canvas = listOf(Color.Black, Color.Black))
        else -> PRIVATE_BRAND
    }
    CompositionLocalProvider(LocalBrandColors provides brand) {
        MaterialTheme(
            when {
                !private -> MaterialTheme.colorScheme
                black -> PRIVATE_ON_BLACK
                else -> PRIVATE_COLORS
            },
            content = content,
        )
    }
}

private val DARK_BRAND = BrandColors(
    canvas = listOf(Color(0xFF0F111A), Color(0xFF1C1F33)),
    ember = listOf(Color(0xFFFF5722), Color(0xFFFF8A00)),
    onEmber = Color(0xFF2B0E00),
    glass = Color(0x73121624),
    glassEdge = Color(0x24FFFFFF),
)

private val LIGHT_BRAND = BrandColors(
    canvas = listOf(Color(0xFFFFFFFF), Color(0xFFE9ECF6)),
    ember = listOf(Color(0xFFFF5722), Color(0xFFFF8A00)),
    onEmber = Color(0xFF2B0E00),
    glass = Color(0xB3FFFFFF),
    glassEdge = Color(0x1F1C1F33),
)

private val PRIVATE_BRAND = BrandColors(
    canvas = listOf(Color(0xFF0D0916), Color(0xFF291848)),
    ember = listOf(Color(0xFF9D7BFF), Color(0xFFC9A6FF)),
    onEmber = Color(0xFF1B0B3B),
    glass = Color(0x1AE3D4FF),
    glassEdge = Color(0x2EE3D4FF),
)

/** Night blue instead of grey, and the ember only where something is on. */
private val DARK_COLORS = darkColorScheme(
    primary = Color(0xFFFF9262),
    onPrimary = Color(0xFF3B1300),
    primaryContainer = Color(0xFF5E2710),
    onPrimaryContainer = Color(0xFFFFDBCC),
    inversePrimary = Color(0xFFB23C0E),
    secondary = Color(0xFFB9C1E3),
    onSecondary = Color(0xFF232B45),
    secondaryContainer = Color(0xFF30364F),
    onSecondaryContainer = Color(0xFFDDE2F9),
    tertiary = Color(0xFFFFC46B),
    onTertiary = Color(0xFF432C00),
    background = Color(0xFF0F111A),
    onBackground = Color(0xFFECEEF6),
    surface = Color(0xFF0F111A),
    onSurface = Color(0xFFECEEF6),
    surfaceVariant = Color(0xFF2A2F43),
    onSurfaceVariant = Color(0xFFAEB4CB),
    surfaceTint = Color(0xFFFF9262),
    inverseSurface = Color(0xFFECEEF6),
    inverseOnSurface = Color(0xFF1C1F2C),
    outline = Color(0xFF7D849E),
    outlineVariant = Color(0xFF30354A),
    surfaceBright = Color(0xFF353A50),
    surfaceDim = Color(0xFF0F111A),
    surfaceContainerLowest = Color(0xFF0A0C13),
    surfaceContainerLow = Color(0xFF151824),
    surfaceContainer = Color(0xFF1A1D2B),
    surfaceContainerHigh = Color(0xFF222637),
    surfaceContainerHighest = Color(0xFF2B3044),
)

private val LIGHT_COLORS = lightColorScheme(
    primary = Color(0xFFB23C0E),
    onPrimary = Color(0xFFFFFFFF),
    primaryContainer = Color(0xFFFFDBCC),
    onPrimaryContainer = Color(0xFF5E2006),
    inversePrimary = Color(0xFFFF9262),
    secondary = Color(0xFF50587A),
    onSecondary = Color(0xFFFFFFFF),
    secondaryContainer = Color(0xFFDFE3F5),
    onSecondaryContainer = Color(0xFF262D49),
    tertiary = Color(0xFF7F5600),
    onTertiary = Color(0xFFFFFFFF),
    background = Color(0xFFFFFFFF),
    onBackground = Color(0xFF171A26),
    surface = Color(0xFFFFFFFF),
    onSurface = Color(0xFF171A26),
    surfaceVariant = Color(0xFFE3E6F0),
    onSurfaceVariant = Color(0xFF525870),
    surfaceTint = Color(0xFFB23C0E),
    inverseSurface = Color(0xFF2A2E3F),
    inverseOnSurface = Color(0xFFF1F2F8),
    outline = Color(0xFF767C94),
    outlineVariant = Color(0xFFD5D9E6),
    surfaceBright = Color(0xFFFFFFFF),
    surfaceDim = Color(0xFFDDE0EA),
    surfaceContainerLowest = Color(0xFFFFFFFF),
    surfaceContainerLow = Color(0xFFF7F8FC),
    surfaceContainer = Color(0xFFF1F3F9),
    surfaceContainerHigh = Color(0xFFEAEDF5),
    surfaceContainerHighest = Color(0xFFE2E6F0),
)

private val PRIVATE_COLORS = darkColorScheme(
    primary = Color(0xFFCBB2FF),
    onPrimary = Color(0xFF2F1766),
    primaryContainer = Color(0xFF462E7E),
    onPrimaryContainer = Color(0xFFEADDFF),
    background = Color(0xFF120C1E),
    onBackground = Color(0xFFEDE5F8),
    surface = Color(0xFF120C1E),
    onSurface = Color(0xFFEDE5F8),
    surfaceVariant = Color(0xFF3A2E54),
    surfaceContainerLowest = Color(0xFF0B0714),
    surfaceContainerLow = Color(0xFF1A122B),
    surfaceContainer = Color(0xFF211836),
    surfaceContainerHigh = Color(0xFF2C2146),
    surfaceContainerHighest = Color(0xFF382B57),
    secondaryContainer = Color(0xFF43336B),
    onSecondaryContainer = Color(0xFFEDE5F8),
    onSurfaceVariant = Color(0xFFC9BCDD),
    outline = Color(0xFF9688AD),
    outlineVariant = Color(0xFF43375C),
)

private val PRIVATE_ON_BLACK = PRIVATE_COLORS.copy(
    background = Color.Black, surface = Color.Black, surfaceDim = Color.Black, surfaceContainerLowest = Color.Black,
    surfaceContainerLow = Color(0xFF0E0A17), surfaceContainer = Color(0xFF150F22),
)

/** Black pixels are switched off on an OLED screen. */
private fun ColorScheme.onBlack() = copy(
    background = Color.Black,
    surface = Color.Black,
    surfaceDim = Color.Black,
    surfaceContainerLowest = Color.Black,
    surfaceContainerLow = Color(0xFF0B0C12),
    surfaceContainer = Color(0xFF10121A),
    surfaceContainerHigh = Color(0xFF181A25),
    surfaceContainerHighest = Color(0xFF212431),
)

/** Four steps, so that an edge tells what kind of thing it belongs to. */
private val SHAPES = Shapes(
    extraSmall = RoundedCornerShape(8.dp),
    small = RoundedCornerShape(12.dp),
    medium = RoundedCornerShape(16.dp),
    large = RoundedCornerShape(24.dp),
    extraLarge = RoundedCornerShape(28.dp),
)

private val TYPOGRAPHY = Typography().run {
    fun TextStyle.strong(tracking: Float = 0f) = copy(fontWeight = FontWeight.SemiBold, letterSpacing = tracking.sp)
    copy(
        headlineMedium = headlineMedium.strong(-0.4f),
        headlineSmall = headlineSmall.strong(-0.3f),
        titleLarge = titleLarge.strong(-0.2f),
        titleMedium = titleMedium.strong(),
        titleSmall = titleSmall.strong(),
        bodyLarge = bodyLarge.copy(letterSpacing = 0.sp),
        bodyMedium = bodyMedium.copy(letterSpacing = 0.sp),
        bodySmall = bodySmall.copy(letterSpacing = 0.1.sp),
        labelLarge = labelLarge.copy(letterSpacing = 0.sp),
        labelMedium = labelMedium.copy(letterSpacing = 0.sp),
        labelSmall = labelSmall.copy(letterSpacing = 0.sp),
    )
}

/** Digits of one width, so that a counter does not shake. */
val TextStyle.counting get() = copy(fontFeatureSettings = "tnum")

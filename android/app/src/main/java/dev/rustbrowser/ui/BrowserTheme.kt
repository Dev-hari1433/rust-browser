package dev.rustbrowser.ui

import android.graphics.Color as AndroidColor
import android.os.Build
import androidx.activity.SystemBarStyle
import androidx.activity.compose.LocalActivity
import androidx.activity.enableEdgeToEdge
import androidx.activity.ComponentActivity
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.ColorScheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.dynamicDarkColorScheme
import androidx.compose.material3.dynamicLightColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.platform.LocalContext
import dev.rustbrowser.ffi.Theme

@Composable
fun isDark(theme: Theme): Boolean = when (theme) {
    Theme.SYSTEM -> isSystemInDarkTheme()
    Theme.LIGHT -> false
    Theme.DARK, Theme.AMOLED -> true
}

@Composable
fun BrowserTheme(theme: Theme, content: @Composable () -> Unit) {
    val dark = isDark(theme)
    val context = LocalContext.current
    val colors = when {
        Build.VERSION.SDK_INT >= Build.VERSION_CODES.S ->
            if (dark) dynamicDarkColorScheme(context) else dynamicLightColorScheme(context)
        dark -> darkColorScheme()
        else -> lightColorScheme()
    }
    MaterialTheme(colorScheme = if (theme == Theme.AMOLED) colors.onBlack() else colors, content = content)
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
fun PrivateColors(private: Boolean, content: @Composable () -> Unit) =
    MaterialTheme(if (private) PRIVATE_COLORS else MaterialTheme.colorScheme, content = content)

private val PRIVATE_COLORS = darkColorScheme(
    primary = Color(0xFFD0BCFF),
    onPrimary = Color(0xFF381E72),
    background = Color(0xFF1B1429),
    onBackground = Color(0xFFEAE0F5),
    surface = Color(0xFF1B1429),
    onSurface = Color(0xFFEAE0F5),
    surfaceContainer = Color(0xFF2A2040),
    surfaceContainerHigh = Color(0xFF35294F),
    surfaceContainerHighest = Color(0xFF40325E),
    secondaryContainer = Color(0xFF4F3F75),
    onSecondaryContainer = Color(0xFFEAE0F5),
    onSurfaceVariant = Color(0xFFCDC2DC),
    outline = Color(0xFF9A8DB0),
    outlineVariant = Color(0xFF4F4466),
)

/** Black pixels are switched off on an OLED screen. */
private fun ColorScheme.onBlack() = copy(
    background = Color.Black,
    surface = Color.Black,
    surfaceDim = Color.Black,
    surfaceContainerLowest = Color.Black,
    surfaceContainerLow = Color(0xFF0A0A0A),
    surfaceContainer = Color(0xFF101010),
    surfaceContainerHigh = Color(0xFF161616),
    surfaceContainerHighest = Color(0xFF1E1E1E),
)

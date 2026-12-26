package dev.rustbrowser.ui

import android.graphics.Bitmap
import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Dp
import dev.rustbrowser.R
import dev.rustbrowser.device.Favicons

/** Null in previews, where everything has its letter. */
val LocalFavicons = staticCompositionLocalOf<Favicons?> { null }

/** The icon of a site that was visited before, and else the first letter of its name. */
@Composable
fun SiteIcon(url: String?, name: String, size: Dp, modifier: Modifier = Modifier) {
    // The start page belongs to the browser itself.
    if (url == null) return Image(painterResource(R.drawable.ic_emblem), null, modifier.size(size))
    val icons = LocalFavicons.current
    val host = remember(url) { shortAddress(url) }
    var picture by remember(host) { mutableStateOf(icons?.known(host)) }
    if (icons != null) {
        val changes by icons.changes.collectOnMainThread()
        LaunchedEffect(host, changes) { picture = icons.load(host) }
    }
    val found = picture
    if (found == null) {
        LetterIcon(name.ifBlank { host }, size, modifier)
    } else {
        val image = remember(found) { found.asImageBitmap() }
        Image(image, null, modifier.size(size).clip(RoundedCornerShape(size / 4)))
    }
}

/** Stands for a site or search engine, without asking it for a picture. */
@Composable
fun LetterIcon(name: String, size: Dp, modifier: Modifier = Modifier) {
    val letter = name.trim().take(1).uppercase()
    val color = LETTER_COLORS[Math.floorMod(name.trim().lowercase().hashCode(), LETTER_COLORS.size)]
    Surface(
        modifier.size(size).clearAndSetSemantics {},
        shape = RoundedCornerShape(size / 4), color = color, contentColor = Color.White,
    ) {
        Box(contentAlignment = Alignment.Center) {
            // Part of a picture, so it does not grow with the letters of the phone.
            val height = with(LocalDensity.current) { (size * 0.52f).toSp() }
            Text(letter, fontSize = height, lineHeight = height, fontWeight = FontWeight.SemiBold)
        }
    }
}

/** Dark enough for white letters. */
private val LETTER_COLORS = listOf(
    0xFFB23C0E, 0xFF2F5DB8, 0xFF26735A, 0xFF7A4BB5, 0xFF00707F, 0xFFA83464, 0xFF7A5A1E, 0xFF4B5678,
).map(::Color)

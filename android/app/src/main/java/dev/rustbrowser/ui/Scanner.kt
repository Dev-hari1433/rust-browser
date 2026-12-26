package dev.rustbrowser.ui

import android.Manifest
import android.content.pm.PackageManager
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Close
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import dev.rustbrowser.R
import dev.rustbrowser.device.CodeCamera
import dev.rustbrowser.engine.BrowserEngine
import dev.rustbrowser.engine.Message

/** Reads a QR code with the camera and hands over what it says. */
@Composable
fun Scanner(engine: BrowserEngine, onDismiss: () -> Unit, onCode: (String) -> Unit) {
    val context = LocalContext.current
    var allowed by remember { mutableStateOf(context.checkSelfPermission(Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED) }
    val launcher = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        allowed = granted
        if (!granted) {
            onDismiss()
            engine.show(Message.Resource(R.string.permission_missing))
        }
    }
    LaunchedEffect(Unit) { if (!allowed) launcher.launch(Manifest.permission.CAMERA) }
    BackHandler(onBack = onDismiss)
    Box(Modifier.fillMaxSize().background(Color.Black).pointerInput(Unit) {}.testTag(SCANNER)) {
        if (allowed) {
            AndroidView(
                factory = {
                    CodeCamera(it, onCode) {
                        onDismiss()
                        engine.show(Message.Resource(R.string.no_camera))
                    }
                },
                modifier = Modifier.fillMaxSize(),
                onRelease = CodeCamera::close,
            )
        }
        CompositionLocalProvider(LocalContentColor provides Color.White) {
            Box(Modifier.align(Alignment.Center).size(240.dp).border(3.dp, Color.White, MaterialTheme.shapes.large))
            Column(Modifier.fillMaxSize().safeDrawingPadding().padding(8.dp)) {
                ActionButton(Icons.Default.Close, R.string.close, onDismiss)
                Box(Modifier.weight(1f))
                Text(
                    stringResource(R.string.scan_hint), Modifier.align(Alignment.CenterHorizontally).padding(24.dp),
                    textAlign = TextAlign.Center, style = MaterialTheme.typography.bodyLarge,
                )
            }
        }
    }
}

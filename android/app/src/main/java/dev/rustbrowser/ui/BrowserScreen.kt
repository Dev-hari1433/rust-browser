package dev.rustbrowser.ui

import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.Context
import android.net.Uri
import android.util.Log
import androidx.activity.compose.BackHandler
import androidx.activity.compose.LocalActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.testTagsAsResourceId
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.rustbrowser.R
import dev.rustbrowser.device.HomeScreen
import dev.rustbrowser.device.PhoneFacts
import dev.rustbrowser.device.Uploads
import dev.rustbrowser.engine.BrowserController
import dev.rustbrowser.engine.EnginePort
import dev.rustbrowser.engine.FileRequest
import dev.rustbrowser.engine.Message
import java.io.IOException
import kotlinx.coroutines.launch

@Composable
fun BrowserScreen(browser: BrowserController) {
    val context = LocalContext.current
    val resources = LocalResources.current
    val activity = LocalActivity.current
    val scope = rememberCoroutineScope()
    val page by browser.page.collectAsStateWithLifecycle()
    val engine by browser.ready.collectAsStateWithLifecycle()
    val failure by browser.failure.collectAsStateWithLifecycle()
    val fullScreen by browser.fullScreen.collectAsStateWithLifecycle()
    val files by browser.files.collectAsStateWithLifecycle()
    val snackbars = remember { SnackbarHostState() }
    var showDetails by remember { mutableStateOf(false) }
    var showCrashes by remember { mutableStateOf(false) }

    val reason = failure
    if (reason != null) {
        FailureScreen(reason) { scope.launch { copyFailure(context, browser, reason) } }
        return
    }
    BackHandler { if (!browser.back()) activity?.moveTaskToBack(true) }
    LaunchedEffect(browser, resources) {
        browser.messages.collect { message ->
            val text = when (message) {
                is Message.Resource ->
                    message.argument?.let { resources.getString(message.id, it) } ?: resources.getString(message.id)
                is Message.Text -> message.text
            }
            // The latest message counts, so it does not wait for the ones before.
            snackbars.currentSnackbarData?.dismiss()
            scope.launch { snackbars.showSnackbar(text) }
        }
    }
    SystemBarsHidden(activity, fullScreen)
    files?.let { FilePicker(it, browser) }

    Scaffold(
        Modifier.semantics { testTagsAsResourceId = true },
        topBar = {},
        snackbarHost = { SnackbarHost(snackbars, Modifier.imePadding()) },
    ) { bars ->
        val insets = if (fullScreen) Modifier else Modifier.padding(bars).consumeWindowInsets(bars).imePadding()
        Column(Modifier.fillMaxSize().then(insets)) {
            if (!fullScreen) {
                Toolbar(page, browser) { action ->
                    when (action) {
                        MenuAction.DETAILS -> showDetails = true
                        MenuAction.CRASH_REPORTS -> showCrashes = true
                        MenuAction.START_PAGE -> browser.goHome()
                        MenuAction.ADD_TO_HOME_SCREEN ->
                            if (!HomeScreen.pin(context, page.url, page.title.orEmpty())) {
                                browser.show(Message.Resource(R.string.home_screen_refused))
                            }
                    }
                }
                page.httpError?.let { status -> HttpNotice(page, status.toInt()) { showDetails = true } }
            }
            Box(Modifier.weight(1f)) {
                // Stays while something covers it, because a new surface takes time.
                engine?.let { EngineView(it, browser) }
                val error = page.error
                when {
                    page.home -> StartPage(browser::open)
                    error != null -> ErrorPage(page, error, browser) {
                        scope.launch { copyErrorReport(context, browser) }
                    }
                    page.slow -> SlowNotice(
                        page, browser::stop, { showDetails = true }, Modifier.align(Alignment.BottomCenter),
                    )
                }
            }
        }
    }
    if (showDetails) DetailsDialog(browser, page) { showDetails = false }
    if (showCrashes) CrashReportsDialog(browser) { showCrashes = false }
}

@Composable
private fun EngineView(engine: EnginePort, browser: BrowserController) = AndroidView(
    factory = { context -> browser.createView(engine, context) },
    modifier = Modifier.fillMaxSize(),
    onRelease = engine::releaseView,
)

/** Hides Android's own bars while a video covers the screen. */
@Composable
private fun SystemBarsHidden(activity: Activity?, hidden: Boolean) {
    DisposableEffect(activity, hidden) {
        val window = activity?.window
        val controller = window?.let { WindowCompat.getInsetsController(it, it.decorView) }
        if (hidden && controller != null) {
            controller.systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
            controller.hide(WindowInsetsCompat.Type.systemBars())
        }
        onDispose { if (hidden) controller?.show(WindowInsetsCompat.Type.systemBars()) }
    }
}

/** Android's file picker, for a page that wants files. */
@Composable
private fun FilePicker(request: FileRequest, browser: BrowserController) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    fun picked(uris: List<Uri>) {
        scope.launch {
            val copies = try {
                Uploads.copy(context, uris)
            } catch (error: IOException) {
                Log.w("RustBrowser", "A picked file could not be read", error)
                browser.show(Message.Resource(R.string.file_unreadable))
                emptyList()
            }
            browser.answerFiles(request, copies)
        }
    }
    val one = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { picked(listOfNotNull(it)) }
    val several = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { picked(it) }
    LaunchedEffect(request) {
        val types = Uploads.mimeTypes(request.mimeTypes)
        try {
            if (request.multiple) several.launch(types) else one.launch(types)
        } catch (error: ActivityNotFoundException) {
            Log.w("RustBrowser", "There is no file picker", error)
            browser.show(Message.Resource(R.string.no_file_picker))
            browser.answerFiles(request, emptyList())
        }
    }
}

/** Rust may be what failed, so this report has to do without it if necessary. */
private suspend fun copyFailure(context: Context, browser: BrowserController, reason: String) {
    val facts = PhoneFacts.collect(context)
    val report = browser.errorReport(facts).ifEmpty { facts.toString() }
    copy(context, browser, "The browser stopped: $reason\n$report")
}

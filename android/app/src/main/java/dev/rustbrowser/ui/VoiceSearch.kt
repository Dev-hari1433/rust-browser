package dev.rustbrowser.ui

import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.Intent
import android.speech.RecognizerIntent
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.res.stringResource
import dev.rustbrowser.R
import dev.rustbrowser.engine.BrowserEngine
import dev.rustbrowser.engine.Message

/** Has the phone's own speech recognition listen. This app never gets the microphone for it. */
@Composable
fun rememberVoiceSearch(engine: BrowserEngine, onText: (String) -> Unit): () -> Unit {
    val current by rememberUpdatedState(onText)
    val hint = stringResource(R.string.voice_prompt)
    val launcher = rememberLauncherForActivityResult(ActivityResultContracts.StartActivityForResult()) { result ->
        val said = result.data?.takeIf { result.resultCode == Activity.RESULT_OK }
            ?.getStringArrayListExtra(RecognizerIntent.EXTRA_RESULTS)?.firstOrNull()?.trim()
        if (!said.isNullOrEmpty()) current(said)
    }
    return remember(launcher, hint) {
        {
            val intent = Intent(RecognizerIntent.ACTION_RECOGNIZE_SPEECH)
                .putExtra(RecognizerIntent.EXTRA_LANGUAGE_MODEL, RecognizerIntent.LANGUAGE_MODEL_WEB_SEARCH)
                .putExtra(RecognizerIntent.EXTRA_PROMPT, hint)
            try {
                launcher.launch(intent)
            } catch (_: ActivityNotFoundException) {
                engine.show(Message.Resource(R.string.no_voice))
            } catch (_: SecurityException) {
                engine.show(Message.Resource(R.string.no_voice))
            }
        }
    }
}

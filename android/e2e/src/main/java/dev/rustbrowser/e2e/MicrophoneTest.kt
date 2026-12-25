package dev.rustbrowser.e2e

import android.util.Log
import androidx.test.ext.junit.runners.AndroidJUnit4
import org.junit.Assert.assertNotEquals
import org.junit.Test
import org.junit.runner.RunWith

/** Apart from the other questions of pages, because recording can stop a whole emulator. */
@RunWith(AndroidJUnit4::class)
class MicrophoneTest : FeatureTest() {
    @Test
    fun theMicrophoneIsOnlyGivenAwayIfAllowed() {
        site.page(
            "/record", "Record", "#fff",
            """<h1>Record</h1><button onclick="navigator.mediaDevices.getUserMedia({audio: true}).then(
                 s => { say('recording ' + s.getAudioTracks().length); s.getTracks().forEach(t => t.stop()) },
                 e => say('refused ' + e.name))">Record me</button>""",
        )
        open("/record", "Record")
        app.tapInPage("Record me")
        // Gecko looks for microphones first, which the app itself has to be allowed to.
        app.allowInAndroid()
        app.see("This site wants to use: your microphone")
        app.tap("Block")
        site.waitForWords("refused NotAllowedError")
        site.forget()
        app.tapInPage("Record me")
        app.see("This site wants to use: your microphone")
        app.tap("Allow")
        val answer = site.waitForWords(Regex("^(recording|refused)"), 60_000)
        Log.i("E2E", "RESULT microphone: $answer")
        assertNotEquals("refused NotAllowedError", answer)
    }
}

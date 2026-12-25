package dev.rustbrowser.e2e

import android.os.SystemClock
import android.util.Base64
import android.util.Log
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.uiautomator.By
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

/** Everything a page can ask, answered by hand. */
@RunWith(AndroidJUnit4::class)
class PromptsTest : FeatureTest() {
    @Test
    fun questionsOfThePage() {
        site.page(
            "/ask", "Ask", "#fff",
            """<h1>Ask</h1><button onclick="alert('Hello there'); say('sure: ' + confirm('Are you sure?'));
               say('name: ' + prompt('Your name?', 'nobody')); say('again: ' + prompt('And again?', 'x'))">Ask me</button>""",
        )
        open("/ask", "Ask")
        app.tapInPage("Ask me")
        app.see("Hello there")
        app.see("127.0.0.1 says")
        app.screenshot("alert")
        app.tap("OK")
        app.see("Are you sure?")
        app.tap("Cancel")
        site.waitForWords("sure: false")
        app.see("Your name?")
        app.fill("Asha")
        app.tap("OK")
        site.waitForWords("name: Asha")
        app.see("And again?")
        app.tap("Cancel")
        site.waitForWords("again: null")
    }

    @Test
    fun lists() {
        site.page(
            "/select", "Select", "#fff",
            """<h1>Select</h1>
               <select aria-label="Fruit" onchange="say('one: ' + value)">
                 <option>apple<option>banana<option disabled>cherry</select>
               <p><select multiple aria-label="Colors" size=1 onchange="say('many: ' + [...selectedOptions].map(o => o.value))">
                 <optgroup label="Warm"><option>red<option>orange</optgroup><option>blue</select>
               <script>
                 const [one, many] = document.querySelectorAll('select');
                 for (const [name, list] of [['Choose a fruit', one], ['Choose colors', many]]) {
                   const button = document.createElement('button'); button.textContent = name;
                   button.onclick = () => list.showPicker ? list.showPicker() : say('no showPicker'); document.body.append(button);
                 }
               </script>""",
        )
        open("/select", "Select")
        app.tapInPage("Choose a fruit")
        app.see("cherry")
        app.screenshot("select")
        app.tap("banana")
        site.waitForWords("one: banana")
        // Lists for several choices stay open. They open with a finger only.
        val list = app.seeInPage("Choose a fruit")
        app.device.click(list.centerX(), list.top - list.height() * 3 / 4)
        if (app.find(By.text("Warm"), 8_000) != null) {
            app.tap("red")
            app.tap("blue")
            app.tap("OK")
            site.waitForWords("many: red,blue")
        } else {
            error("The list for several choices did not open. ${app.pageTexts()}")
        }
    }

    @Test
    fun datesTimesAndColors() {
        val inputs = mapOf(
            "day" to ("date" to "2026-03-14"), "clock" to ("time" to "09:26"), "moment" to ("datetime-local" to "2026-03-14T09:26"),
            "month" to ("month" to "2026-03"), "week" to ("week" to "2026-W11"), "paint" to ("color" to "#123456"),
        )
        site.page(
            "/dates", "Dates", "#fff",
            "<h1>Dates</h1>" + inputs.map { (name, input) ->
                "<input id=$name type=${input.first} style='display:none' value='${input.second}' onchange=\"say('$name: ' + value)\">" +
                    "<button onclick=\"$name.style.display='';$name.showPicker();$name.style.display='none'\">Pick $name</button>"
            }.joinToString(""),
        )
        open("/dates", "Dates")
        app.tapInPage("Pick day")
        app.see(By.textContains("Mar"))
        app.screenshot("date")
        app.tap(By.textContains("March 20"))
        app.tap("OK")
        site.waitForWords("day: 2026-03-20")

        app.tapInPage("Pick clock")
        app.see("OK")
        app.screenshot("time")
        app.tap("Clear")
        site.waitForWords("clock: ")

        app.tapInPage("Pick moment")
        app.tap(By.textContains("March 21"))
        app.tap("Next")
        app.tap("OK")
        site.waitForWords("moment: 2026-03-21T09:26")

        app.tapInPage("Pick paint")
        app.see("Choose a color")
        app.screenshot("color")
        app.tap(By.desc("#188038"))
        app.tap("OK")
        site.waitForWords("paint: #188038")
    }

    /** Also proves that a downloaded file ends up where other apps find it. */
    @Test
    fun filesCanBeSent() {
        site.on("/note.txt") {
            Answer("a note from the lighthouse".toByteArray(), "text/plain", headers = listOf("Content-Disposition: attachment; filename=\"e2e-note.txt\""))
        }
        site.page(
            "/upload", "Upload", "#fff",
            """<h1>Upload</h1><a class=big href='/note.txt'>Get the note</a>
               <input type=file id=file style='display:none' onchange="this.files[0].text().then(t => say(this.files[0].name + ': ' + t))">
               <button onclick='file.click()'>Send a file</button>""",
        )
        app.shell("rm -f /sdcard/Download/e2e-note.txt")
        open("/upload", "Upload")
        app.tapInPage("Get the note")
        app.allowInAndroid()
        app.waitUntil("the file is in the shared folder") { "e2e-note" in app.shell("ls /sdcard/Download") }
        app.tapInPage("Send a file")
        app.waitUntil("Android's file picker is open") { "documentsui" in app.appOnTop() }
        val file = By.textStartsWith("e2e-note")
        if (app.find(file, 8_000) == null) {
            app.tap(By.desc("Show roots"))
            app.tap(By.text("Downloads"))
        }
        app.screenshot("file-picker")
        app.tap(file)
        site.waitForWords(Regex("^e2e-note.*\\.txt: a note from the lighthouse$"))
    }

    @Test
    fun theLocationIsOnlyGivenAwayIfAllowed() {
        site.page(
            "/where", "Where", "#fff",
            """<h1>Where</h1><button onclick="navigator.geolocation.getCurrentPosition(
                 p => say('here: ' + p.coords.latitude.toFixed(1)), e => say('refused ' + e.code), {timeout: 60000})">Find me</button>""",
        )
        open("/where", "Where")
        app.tapInPage("Find me")
        app.see("This site wants to use: your location")
        app.screenshot("permission")
        app.tap("Block")
        site.waitForWords("refused 1")
        site.forget()

        app.tapInPage("Find me")
        app.see("This site wants to use: your location")
        app.tap("Remember for this site")
        app.tap("Allow")
        app.allowInAndroid()
        val answer = site.waitForWords(Regex("^(here|refused)"), 90_000)
        Log.i("E2E", "RESULT location: $answer")
        // Code 1 is the only one that means "not allowed".
        assertNotEquals("refused 1", answer)
        site.forget()

        // It is not asked again, and can be taken back.
        app.tapInPage("Find me")
        assertNotEquals("refused 1", site.waitForWords(Regex("^(here|refused)"), 90_000))
        app.openSettings()
        app.reach(By.text("your location: allowed"))
        app.screenshot("site-permissions")
        app.tap(By.desc("Delete"))
        app.seeNoMore(By.text("your location: allowed"))
        app.back()
        app.tapInPage("Find me")
        app.see("This site wants to use: your location")
        app.tap("Block")
    }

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
        app.see("This site wants to use: your microphone")
        app.tap("Block")
        site.waitForWords("refused NotAllowedError")
        site.forget()
        app.tapInPage("Record me")
        app.see("This site wants to use: your microphone")
        app.tap("Allow")
        app.allowInAndroid()
        val answer = site.waitForWords(Regex("^(recording|refused)"), 60_000)
        Log.i("E2E", "RESULT microphone: $answer")
        assertNotEquals("refused NotAllowedError", answer)
    }

    @Test
    fun signingIn() {
        val right = "Basic " + Base64.encodeToString("asha:tide".toByteArray(), Base64.NO_WRAP)
        site.on("/members") {
            if (it.headers["authorization"] == right) {
                Answer(site.html("Members", "#fff", "<h1>Welcome back</h1>"))
            } else {
                Answer(site.html("No", "#fff", "<h1>Not for you</h1>"), "401 Unauthorized", listOf("WWW-Authenticate: Basic realm=\"Members\""))
            }
        }
        app.type(site.url("/members"))
        app.see(By.textStartsWith("Sign in to 127.0.0.1"))
        app.fill("asha")
        app.fill("wave", 1)
        app.screenshot("sign-in")
        app.tap("Sign in")
        app.see("The user name or the password was wrong.")
        app.fill("asha")
        app.fill("tide", 1)
        app.tap("Sign in")
        app.seeInPage("Welcome back")
    }

    @Test
    fun otherAppsAreOnlyOpenedIfAllowed() {
        site.page("/call", "Call", "#fff", "<h1>Call</h1><a class=big href='tel:+15550100'>Call us</a><a class=big href='nosuchapp:x'>No app</a>")
        open("/call", "Call")
        app.tapInPage("Call us")
        app.see(By.textContains("This link opens another app: +15550100"))
        app.screenshot("other-app")
        app.tap("Cancel")
        SystemClock.sleep(1_000)
        assertEquals(APP, app.appOnTop())
        app.tapInPage("No app")
        app.tap("Open")
        app.see(By.textContains("No app can open"))
        app.tapInPage("Call us")
        app.tap("Open")
        app.waitUntil("the phone app is open") { app.appOnTop() != APP }
        Log.i("E2E", "RESULT tel: opened ${app.appOnTop()}")
    }

    @Test
    fun holdingALink() {
        site.page("/hold", "Hold", "#fff", "<h1>Hold</h1><a class=big href='/held'>Hold this link</a>")
        site.page("/held", "Held")
        open("/hold", "Hold")
        app.holdInPage("Hold this link")
        app.see(site.url("/held"))
        app.screenshot("context-menu")
        app.tapInList("Open in new tab")
        tabCount(2)
        app.holdInPage("Hold this link")
        app.tapInList("Copy link")
        app.see("Copied")
        app.tap(App.address)
        app.tap("Paste and go")
        app.seeInPage("Held")
        assertTrue(site.hits("/held") >= 1)
        open("/hold", "Hold")
        app.holdInPage("Hold this link")
        app.tapInList("Open in private tab")
        app.see(By.desc("Close private tabs and delete their data"))
        app.seeInPage("Held")
    }
}

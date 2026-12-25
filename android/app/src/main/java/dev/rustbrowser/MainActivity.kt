package dev.rustbrowser

import android.app.Activity
import android.os.Bundle
import android.text.InputType
import android.util.Log
import android.view.inputmethod.EditorInfo
import android.widget.EditText
import android.widget.LinearLayout
import org.mozilla.geckoview.GeckoResult
import org.mozilla.geckoview.GeckoRuntime
import org.mozilla.geckoview.GeckoRuntimeSettings
import org.mozilla.geckoview.GeckoSession
import org.mozilla.geckoview.GeckoView
import org.mozilla.geckoview.WebRequestError

/** The smallest browser: an address field above a page. Proves the engine, nothing else. */
class MainActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val runtime = runtime ?: GeckoRuntime.create(
            applicationContext,
            GeckoRuntimeSettings.Builder()
                .trustedRecursiveResolverMode(GeckoRuntimeSettings.TRR_MODE_OFF)
                .build(),
        ).also { runtime = it }
        val session = GeckoSession()
        session.progressDelegate = object : GeckoSession.ProgressDelegate {
            override fun onPageStart(session: GeckoSession, url: String) = log("start $url")

            override fun onProgressChange(session: GeckoSession, progress: Int) = log("progress $progress")

            override fun onPageStop(session: GeckoSession, success: Boolean) = log("stop success=$success")
        }
        session.navigationDelegate = object : GeckoSession.NavigationDelegate {
            override fun onLoadError(session: GeckoSession, uri: String?, error: WebRequestError): GeckoResult<String>? {
                log("error code=${error.code} category=${error.category} $uri")
                return null
            }
        }
        session.contentDelegate = object : GeckoSession.ContentDelegate {
            override fun onTitleChange(session: GeckoSession, title: String?) = log("title $title")

            override fun onFirstContentfulPaint(session: GeckoSession) = log("painted")

            override fun onCrash(session: GeckoSession) = log("page crashed")
        }
        session.open(runtime)

        val page = GeckoView(this).apply { setSession(session) }
        val address = EditText(this).apply {
            setSingleLine()
            hint = "Address"
            inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_URI
            imeOptions = EditorInfo.IME_ACTION_GO
            setOnEditorActionListener { _, _, _ -> session.loadUri(text.toString()); true }
        }
        val match = LinearLayout.LayoutParams.MATCH_PARENT
        setContentView(
            LinearLayout(this).apply {
                orientation = LinearLayout.VERTICAL
                fitsSystemWindows = true
                addView(address, LinearLayout.LayoutParams(match, LinearLayout.LayoutParams.WRAP_CONTENT))
                addView(page, LinearLayout.LayoutParams(match, 0, 1f))
            },
        )
        session.loadUri(intent.getStringExtra("url") ?: "https://en.wikipedia.org/wiki/Rust_(programming_language)")
    }

    private fun log(message: String) {
        Log.i("Spike", message)
    }

    private companion object {
        /** One per process, whatever happens to the activity. */
        var runtime: GeckoRuntime? = null
    }
}

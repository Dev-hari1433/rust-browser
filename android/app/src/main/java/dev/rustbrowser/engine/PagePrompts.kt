package dev.rustbrowser.engine

import android.Manifest.permission.POST_NOTIFICATIONS
import android.content.Context
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import dev.rustbrowser.R
import dev.rustbrowser.device.ExternalApps
import dev.rustbrowser.ffi.DateKind
import dev.rustbrowser.ffi.EngineAnswer
import dev.rustbrowser.ffi.EngineNews
import dev.rustbrowser.ffi.EnginePrompt
import dev.rustbrowser.ffi.PageEvent
import dev.rustbrowser.ffi.Permission
import dev.rustbrowser.ffi.SelectOption
import org.mozilla.geckoview.AllowOrDeny
import org.mozilla.geckoview.GeckoResult
import org.mozilla.geckoview.GeckoSession
import org.mozilla.geckoview.GeckoSession.PermissionDelegate
import org.mozilla.geckoview.GeckoSession.PermissionDelegate.ContentPermission
import org.mozilla.geckoview.GeckoSession.PermissionDelegate.MediaSource
import org.mozilla.geckoview.GeckoSession.PromptDelegate
import org.mozilla.geckoview.GeckoSession.PromptDelegate.AuthPrompt.AuthOptions
import org.mozilla.geckoview.GeckoSession.PromptDelegate.BasePrompt
import org.mozilla.geckoview.GeckoSession.PromptDelegate.ChoicePrompt
import org.mozilla.geckoview.GeckoSession.PromptDelegate.DateTimePrompt
import org.mozilla.geckoview.GeckoSession.PromptDelegate.PromptResponse

/** Passes on what pages ask the user, and brings back the answers. */
class PagePrompts(
    private val context: Context,
    private val news: (EngineNews) -> Unit,
    private val host: EngineHost,
    /** Takes a permission back that a page had until it was left. */
    private val onLeft: (ContentPermission) -> Unit,
) {
    private class Open(val page: Page, val answer: (EngineAnswer) -> Unit)

    /** What the user chose for all pages. */
    var blockPopups = true
    var protectedMedia = true

    private val open = HashMap<ULong, Open>()
    private var nextId = 0uL

    fun answer(id: ULong, answer: EngineAnswer) {
        open.remove(id)?.answer(answer)
    }

    /** The tab is closed, so nobody waits for its answers. */
    fun drop(page: Page) {
        val ids = open.filterValues { it.page === page }.keys.toList()
        ids.forEach { id ->
            open.remove(id)
            news(EngineNews.PromptDismissed(id))
        }
    }

    private fun ask(page: Page, prompt: EnginePrompt, answer: (EngineAnswer) -> Unit): ULong {
        val id = nextId++
        open[id] = Open(page, answer)
        news(EngineNews.Prompt(page.tab, id, prompt))
        return id
    }

    fun contextMenu(page: Page, link: String?, image: String?) {
        ask(page, EnginePrompt.ContextMenu(link, image)) {}
    }

    // --- Dialogs ---

    fun of(page: Page): PromptDelegate = Dialogs(page)

    private inner class Dialogs(private val page: Page) : PromptDelegate {
        /** An answer that does not fit counts as none. */
        private fun <P : BasePrompt> P.ask(
            prompt: EnginePrompt,
            respond: P.(EngineAnswer) -> PromptResponse?,
        ): GeckoResult<PromptResponse> {
            val result = GeckoResult<PromptResponse>()
            val id = ask(page, prompt) { answer ->
                if (!isComplete) result.complete(respond(answer) ?: dismiss())
            }
            delegate = object : PromptDelegate.PromptInstanceDelegate {
                override fun onPromptDismiss(prompt: BasePrompt) {
                    if (open.remove(id) != null) news(EngineNews.PromptDismissed(id))
                }
            }
            return result
        }

        /** Whether a load may go on. Gecko says nothing more about one that may not. */
        private fun <P : BasePrompt> P.askToGoOn(prompt: EnginePrompt, confirm: P.(AllowOrDeny) -> PromptResponse) =
            ask(prompt) { answer ->
                val goOn = answer == EngineAnswer.Accept
                if (!goOn) news(EngineNews.Page(page.tab, PageEvent.Kept))
                confirm(if (goOn) AllowOrDeny.ALLOW else AllowOrDeny.DENY)
            }

        override fun onAlertPrompt(session: GeckoSession, prompt: PromptDelegate.AlertPrompt) =
            prompt.ask(EnginePrompt.Alert(prompt.message.orEmpty())) { null }

        override fun onButtonPrompt(session: GeckoSession, prompt: PromptDelegate.ButtonPrompt) =
            prompt.ask(EnginePrompt.Confirm(prompt.message.orEmpty())) { answer ->
                val button =
                    if (answer == EngineAnswer.Accept) PromptDelegate.ButtonPrompt.Type.POSITIVE else PromptDelegate.ButtonPrompt.Type.NEGATIVE
                confirm(button)
            }

        override fun onTextPrompt(session: GeckoSession, prompt: PromptDelegate.TextPrompt) =
            prompt.ask(EnginePrompt.Input(prompt.message.orEmpty(), prompt.defaultValue.orEmpty())) { answer ->
                (answer as? EngineAnswer.Text)?.let { confirm(it.text) }
            }

        override fun onAuthPrompt(session: GeckoSession, prompt: PromptDelegate.AuthPrompt): GeckoResult<PromptResponse> {
            val options = prompt.authOptions
            val server = options.uri?.let { Uri.parse(it).host } ?: options.uri.orEmpty()
            val again = options.flags and AuthOptions.Flags.PREVIOUS_FAILED != 0
            return prompt.ask(EnginePrompt.SignIn(server, again)) { answer ->
                (answer as? EngineAnswer.SignIn)?.let {
                    if (options.flags and AuthOptions.Flags.ONLY_PASSWORD != 0) confirm(it.password) else confirm(it.user, it.password)
                }
            }
        }

        override fun onBeforeUnloadPrompt(session: GeckoSession, prompt: PromptDelegate.BeforeUnloadPrompt) =
            prompt.askToGoOn(EnginePrompt.LeavePage) { confirm(it) }

        override fun onRepostConfirmPrompt(session: GeckoSession, prompt: PromptDelegate.RepostConfirmPrompt) =
            prompt.askToGoOn(EnginePrompt.Confirm(context.getString(R.string.send_again))) { confirm(it) }

        private val popups get() = if (blockPopups) AllowOrDeny.DENY else AllowOrDeny.ALLOW

        /** Pages may open tabs when the user taps something, and otherwise only if the user wants that. */
        override fun onPopupPrompt(session: GeckoSession, prompt: PromptDelegate.PopupPrompt): GeckoResult<PromptResponse> =
            GeckoResult.fromValue(prompt.confirm(popups))

        override fun onRedirectPrompt(session: GeckoSession, prompt: PromptDelegate.RedirectPrompt): GeckoResult<PromptResponse> =
            GeckoResult.fromValue(prompt.confirm(popups))

        override fun onChoicePrompt(session: GeckoSession, prompt: ChoicePrompt): GeckoResult<PromptResponse> {
            val choices = mutableListOf<ChoicePrompt.Choice>()
            val options = mutableListOf<SelectOption>()
            fun add(items: Array<ChoicePrompt.Choice>, group: String?, disabled: Boolean) {
                for (choice in items) {
                    val children = choice.items
                    if (children != null) {
                        add(children, choice.label, disabled || choice.disabled)
                    } else if (!choice.separator) {
                        options += SelectOption(choices.size.toUInt(), choice.label, group, disabled || choice.disabled)
                        choices += choice
                    }
                }
            }
            add(prompt.choices, null, false)
            val selected = choices.indices.filter { choices[it].selected }.map(Int::toUInt)
            val multiple = prompt.type == ChoicePrompt.Type.MULTIPLE
            return prompt.ask(EnginePrompt.Select(options, selected, multiple)) { answer ->
                val picked = (answer as? EngineAnswer.Options)?.ids?.mapNotNull { choices.getOrNull(it.toInt())?.id }
                when {
                    picked == null -> null
                    multiple -> confirm(picked.toTypedArray())
                    else -> picked.firstOrNull()?.let { confirm(it) }
                }
            }
        }

        override fun onColorPrompt(session: GeckoSession, prompt: PromptDelegate.ColorPrompt) =
            prompt.ask(EnginePrompt.Color(prompt.defaultValue.orEmpty())) { answer ->
                (answer as? EngineAnswer.Text)?.let { confirm(it.text) }
            }

        override fun onDateTimePrompt(session: GeckoSession, prompt: DateTimePrompt): GeckoResult<PromptResponse> {
            val kind = when (prompt.type) {
                DateTimePrompt.Type.TIME -> DateKind.TIME
                DateTimePrompt.Type.DATETIME_LOCAL -> DateKind.DATE_TIME
                DateTimePrompt.Type.MONTH -> DateKind.MONTH
                DateTimePrompt.Type.WEEK -> DateKind.WEEK
                else -> DateKind.DATE
            }
            return prompt.ask(EnginePrompt.Date(kind, prompt.defaultValue.orEmpty())) { answer ->
                (answer as? EngineAnswer.Text)?.let { confirm(it.text) }
            }
        }

        override fun onFilePrompt(session: GeckoSession, prompt: PromptDelegate.FilePrompt): GeckoResult<PromptResponse> {
            val file = EnginePrompt.File(
                types = prompt.mimeTypes.orEmpty().toList(),
                multiple = prompt.type == PromptDelegate.FilePrompt.Type.MULTIPLE,
                capture = prompt.capture != PromptDelegate.FilePrompt.Capture.NONE,
            )
            return prompt.ask(file) { answer ->
                (answer as? EngineAnswer.Files)?.uris?.takeIf { it.isNotEmpty() }
                    ?.let { uris -> confirm(context, uris.map(Uri::parse).toTypedArray()) }
            }
        }

        override fun onSharePrompt(session: GeckoSession, prompt: PromptDelegate.SharePrompt): GeckoResult<PromptResponse> {
            val text = listOfNotNull(prompt.text, prompt.uri).filter(String::isNotBlank).joinToString("\n")
            val shared = ExternalApps.share(context, text)
            return GeckoResult.fromValue(
                prompt.confirm(if (shared) PromptDelegate.SharePrompt.Result.SUCCESS else PromptDelegate.SharePrompt.Result.FAILURE),
            )
        }
    }

    // --- Permissions ---

    fun permissionsOf(page: Page): PermissionDelegate = Permissions(page)

    private inner class Permissions(private val page: Page) : PermissionDelegate {
        override fun onContentPermissionRequest(session: GeckoSession, perm: ContentPermission): GeckoResult<Int>? {
            val allowed = when (perm.permission) {
                PermissionDelegate.PERMISSION_GEOLOCATION -> return askFor(perm, Permission.GEOLOCATION)
                // What a private tab says would stay behind on the screen.
                PermissionDelegate.PERMISSION_DESKTOP_NOTIFICATION -> if (!page.private) return askFor(perm, Permission.NOTIFICATIONS) else false
                PermissionDelegate.PERMISSION_AUTOPLAY_INAUDIBLE,
                PermissionDelegate.PERMISSION_PERSISTENT_STORAGE,
                -> true
                PermissionDelegate.PERMISSION_MEDIA_KEY_SYSTEM_ACCESS -> protectedMedia
                // Sound starts with a tap.
                else -> false
            }
            return GeckoResult.fromValue(if (allowed) ContentPermission.VALUE_ALLOW else ContentPermission.VALUE_DENY)
        }

        private fun askFor(content: ContentPermission, permission: Permission): GeckoResult<Int> {
            val result = GeckoResult<Int>()
            fun complete(allowed: Boolean) {
                // Gecko would keep the answer for good. Rust does, if the user wants that.
                page.granted += content
                result.complete(if (allowed) ContentPermission.VALUE_ALLOW else ContentPermission.VALUE_DENY)
            }
            ask(page, EnginePrompt.Permission(permission)) { answer ->
                val allowed = (answer as? EngineAnswer.Allow)?.allow == true
                if (allowed && permission == Permission.NOTIFICATIONS && !mayNotify()) {
                    host.onAndroidPermissions(PermissionRequest(listOf(POST_NOTIFICATIONS), ::complete))
                } else {
                    complete(allowed)
                }
            }
            return result
        }

        private fun mayNotify() = Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU ||
            context.checkSelfPermission(POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED

        override fun onMediaPermissionRequest(
            session: GeckoSession,
            uri: String,
            video: Array<MediaSource>?,
            audio: Array<MediaSource>?,
            callback: PermissionDelegate.MediaCallback,
        ) {
            val camera = video?.firstOrNull { it.source == MediaSource.SOURCE_CAMERA }
            val microphone = audio?.firstOrNull { it.source == MediaSource.SOURCE_MICROPHONE }
            // Also when a page wants the screen, which this browser does not share.
            if (camera == null && !video.isNullOrEmpty() || microphone == null && !audio.isNullOrEmpty()) return callback.reject()
            val permission = when {
                camera != null && microphone != null -> Permission.CAMERA_AND_MICROPHONE
                camera != null -> Permission.CAMERA
                microphone != null -> Permission.MICROPHONE
                else -> return callback.reject()
            }
            ask(page, EnginePrompt.Permission(permission)) { answer ->
                if ((answer as? EngineAnswer.Allow)?.allow == true) callback.grant(camera, microphone) else callback.reject()
            }
        }

        override fun onAndroidPermissionsRequest(
            session: GeckoSession,
            permissions: Array<String>?,
            callback: PermissionDelegate.Callback,
        ) {
            val missing = permissions.orEmpty().filter { context.checkSelfPermission(it) != PackageManager.PERMISSION_GRANTED }
            if (missing.isEmpty()) return callback.grant()
            host.onAndroidPermissions(PermissionRequest(missing) { allowed -> if (allowed) callback.grant() else callback.reject() })
        }
    }

    /** The page was left, and with it what it was allowed to do. */
    fun left(page: Page) {
        page.granted.forEach(onLeft)
        page.granted.clear()
    }
}

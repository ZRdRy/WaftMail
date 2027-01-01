package app.waftmail.mail

import android.annotation.SuppressLint
import android.content.Context
import android.content.MutableContextWrapper
import android.graphics.Color
import android.graphics.Rect
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.view.ActionMode
import android.view.DragEvent
import android.view.KeyEvent
import android.view.Menu
import android.view.MenuItem
import android.view.MotionEvent
import android.view.View
import android.view.accessibility.AccessibilityManager
import android.view.textclassifier.TextClassifier
import android.webkit.ConsoleMessage
import android.webkit.JavascriptInterface
import android.webkit.RenderProcessGoneDetail
import android.webkit.WebChromeClient
import android.webkit.WebResourceRequest
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.geometry.Rect as Place
import androidx.compose.ui.unit.Dp
import androidx.core.net.toUri
import app.waftmail.BuildConfig
import app.waftmail.R
import app.waftmail.core.CoreJson
import app.waftmail.stores.app
import app.waftmail.system.Clipboard
import app.waftmail.ui.Shortcut
import app.waftmail.ui.menus
import app.waftmail.ui.text
import kotlin.coroutines.resume
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.float
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive

/** What the reader can do inside a mail. */
class MailWebActions(
    /** A link was tapped; with the words it was behind. */
    val open: (address: String, words: String, isBeside: Boolean) -> Unit,
    val translate: (String) -> Unit,
    /** `null` while AI is off. */
    val ask: ((String) -> Unit)?,
)

/**
 * Shows a mail body and cannot reach anything: the page runs no script but ours, loads nothing but the
 * pictures the app hands it, and goes nowhere when a link is tapped. It is as tall as the mail and
 * scrolls with the page around it; of the longest mails it shows the part the reader is in.
 */
@SuppressLint("ViewConstructor", "SetJavaScriptEnabled", "ClickableViewAccessibility")
class MailWebView private constructor(private val shell: MutableContextWrapper) : WebView(shell) {
    var actions: MailWebActions? = null

    /** The system ended what draws it; it needs another one in its place. */
    var onGone: (() -> Unit)? = null

    /** The page on it is the wanted one, and drawn. */
    var isReady by mutableStateOf(false)
        private set
    var mail: MailBody? = null
        private set

    /** Hears that the page came anew, or found another height. */
    var onChange: (() -> Unit)? = null

    /** Nothing covers the page with the mail on it. The system looks for itself where a key leads to, and would find it behind others too. */
    var isInFront = true

    private val pictures = MailPictures()
    private var page = MailPage()
    private var isDead = false
    private var touch = 0f to 0f
    private var textChange: Job? = null

    init {
        settings.apply {
            javaScriptEnabled = true
            blockNetworkLoads = true
            allowFileAccess = false
            allowContentAccess = false
            setGeolocationEnabled(false)
            setSupportZoom(false)
            cacheMode = WebSettings.LOAD_NO_CACHE
            safeBrowsingEnabled = false
            if (Build.VERSION.SDK_INT >= 33) isAlgorithmicDarkeningAllowed = false
        }
        addJavascriptInterface(Listener(), "waftApp")
        webViewClient = Client()
        // What is wrong with a mail, and what is in it, is not for the log.
        webChromeClient = object : WebChromeClient() {
            override fun onConsoleMessage(message: ConsoleMessage) = !BuildConfig.DEBUG
        }
        setBackgroundColor(Color.TRANSPARENT)
        isVerticalScrollBarEnabled = false
        isHorizontalScrollBarEnabled = false
        overScrollMode = View.OVER_SCROLL_NEVER
        defaultFocusHighlightEnabled = false
        // The system would offer a translation of its own; ours keeps to the chosen service.
        setTextClassifier(TextClassifier.NO_OP)
        setOnLongClickListener { holdsLink() }
    }

    // Showing a mail

    fun show(page: MailPage, mail: MailBody) {
        val isSame = this.mail === mail
        val before = this.page
        if (!isSame) this.mail?.isGone(this)
        this.mail = mail
        mail.isShown(this)
        pictures.mail = mail
        val wanted = page.copy(id = before.id)
        if (isSame && wanted == before) return
        this.page = wanted
        // These change the page in place, or have already; for anything else it is drawn anew.
        val inPlace = before.copy(showsRemote = page.showsRemote, textSize = page.textSize, openQuotes = page.openQuotes)
        if (isSame && inPlace == wanted && (page.showsRemote || !before.showsRemote)) {
            if (page.showsRemote != before.showsRemote) evaluateJavascript("waft.showPictures()", null)
            if (page.textSize != before.textSize) resizeText()
            return
        }
        drawAnew()
    }

    fun drawAnew() {
        val mail = mail ?: return
        isReady = false
        page = page.copy(id = page.id + 1, openQuotes = mail.openQuotes)
        settings.textZoom = page.textSize
        // It would only begin to describe its pages once a screen reader asks, and that is too late for the page to tell it of the mail.
        if (readers.isEnabled) getAccessibilityNodeProvider()
        val document = mail.content.run { page.document(html, pageStyle, isStandard) }
        loadDataWithBaseURL(null, document, "text/html", "utf-8", null)
    }

    /** The page is told once the web view has passed the new size on to it. */
    private fun resizeText() {
        settings.textZoom = page.textSize
        textChange?.cancel()
        textChange = app.scope.launch {
            repeat(2) {
                delay(60)
                evaluateJavascript("waft.setTextSize(100)", null)
            }
        }
    }

    /** The mail was left. What drew it is kept for the next one, if there is none yet. */
    fun close() {
        mail?.isGone(this)
        mail = null
        pictures.mail = null
        actions = null
        onChange = null
        onGone = null
        isReady = false
        textChange?.cancel()
        if (isDead || spares.isNotEmpty()) return destroy()
        page = MailPage(id = page.id + 1)
        shell.baseContext = app.context
        loadUrl("about:blank")
        spares += this
    }

    /** Of a mail longer than any view, the page moves in this one: to the part the reader is in, and never by a finger. */
    private fun letMove(mail: MailBody) = evaluateJavascript("{ const s = document.documentElement.style; s.overflow = 'visible'; s.touchAction = 'pan-x' }") {
        postVisualStateCallback(0, object : VisualStateCallback() {
            override fun onComplete(request: Long) {
                if (this@MailWebView.mail === mail) scrollTo(0, mail.part)
            }
        })
    }

    /** Runs one of our own scripts in the page and returns what comes of it. */
    suspend fun run(script: String): JsonElement? {
        if (!isReady || isDead) return null
        return suspendCancellableCoroutine { answer ->
            evaluateJavascript(script) { json ->
                if (answer.isActive) answer.resume(runCatching { CoreJson.parseToJsonElement(json) }.getOrNull())
            }
        }
    }

    /** Until every picture is there, or will not come. */
    suspend fun waitForPictures() {
        run("waft.pictures().then(() => { waft.hasPictures = true; }); 0")
        for (attempt in 0 until 200) {
            if ((run("waft.hasPictures === true") as? JsonPrimitive)?.boolean == true) return
            delay(50)
        }
    }

    private inner class Listener {
        /** Called on a thread of the web view. */
        @JavascriptInterface
        fun hear(json: String) {
            val message = runCatching { CoreJson.parseToJsonElement(json).jsonObject }.getOrNull() ?: return
            main.post { hear(message) }
        }
    }

    private fun hear(message: JsonObject) {
        val mail = mail ?: return
        if (message["page"]?.jsonPrimitive?.int != page.id) return
        val height = message["height"]?.jsonPrimitive?.float
        when {
            "link" in message -> actions?.open(message.getValue("link").jsonPrimitive.content, message["text"]?.jsonPrimitive?.content.orEmpty(), false)
            "openQuotes" in message -> mail.openQuotes = message.getValue("openQuotes").jsonArray.map { it.jsonPrimitive.int }
            height != null -> {
                val isNew = "ready" in message
                if (isNew) isReady = true
                // One that is about to go has another width.
                if (mail.web !== this) return
                if (isNew) mail.pageIsReady(height, message["isSheet"]?.jsonPrimitive?.boolean == true) else mail.resize(height)
                if (height * resources.displayMetrics.density > TALLEST) letMove(mail)
                if (isNew) onChange?.invoke()
            }
        }
    }

    override fun onSizeChanged(width: Int, height: Int, oldWidth: Int, oldHeight: Int) {
        super.onSizeChanged(width, height, oldWidth, oldHeight)
        if (isReady && oldWidth > 0 && width != oldWidth) onChange?.invoke()
    }

    override fun addFocusables(views: ArrayList<View>, direction: Int, mode: Int) {
        if (isInFront) super.addFocusables(views, direction, mode)
    }

    override fun requestFocus(direction: Int, previous: Rect?) = isInFront && super.requestFocus(direction, previous)

    // The page goes nowhere

    private inner class Client : WebViewClient() {
        override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest) = true

        override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest) =
            if (request.isForMainFrame || request.url.scheme == "data") null else pictures.answer(request.url)

        /** Where our script does not run, or not to its end, the mail is still there, only not laid out as well. */
        override fun onPageFinished(view: WebView, url: String) {
            val mail = mail ?: return
            val number = page.id
            evaluateJavascript("document.getElementById('mail') && typeof waft") { kind ->
                // The empty page of a web view that waited may end only now.
                if (kind == "null") return@evaluateJavascript
                postDelayed({
                    if (isReady || number != page.id || mail.web !== this@MailWebView) return@postDelayed
                    isReady = true
                    mail.pageIsReady(contentHeight.toFloat(), isSheet = true)
                    evaluateJavascript("document.getElementById('mail').removeAttribute('aria-hidden')", null)
                }, if (kind == "\"undefined\"") 120 else 2_000)
            }
        }

        override fun onRenderProcessGone(view: WebView, detail: RenderProcessGoneDetail): Boolean {
            isDead = true
            spares.remove(view)
            onGone?.invoke() ?: destroy()
            return true
        }
    }

    // What to do with selected words, and with links

    override fun startActionMode(callback: ActionMode.Callback, type: Int): ActionMode? = super.startActionMode(Selecting(callback), type)

    private inner class Selecting(private val own: ActionMode.Callback) : ActionMode.Callback2() {
        override fun onCreateActionMode(mode: ActionMode, menu: Menu) = own.onCreateActionMode(mode, menu).also {
            if (!it) return@also
            selecting = this@MailWebView to mode
            add(menu)
        }

        override fun onPrepareActionMode(mode: ActionMode, menu: Menu) = own.onPrepareActionMode(mode, menu).also { add(menu) }

        override fun onDestroyActionMode(mode: ActionMode) {
            if (selecting?.second === mode) selecting = null
            own.onDestroyActionMode(mode)
        }

        override fun onGetContentRect(mode: ActionMode, view: View, place: Rect) {
            if (own is ActionMode.Callback2) own.onGetContentRect(mode, view, place) else super.onGetContentRect(mode, view, place)
        }

        override fun onActionItemClicked(mode: ActionMode, item: MenuItem): Boolean {
            val act = when (item.itemId) {
                R.id.translate_words -> actions?.translate
                R.id.ask_words -> actions?.ask
                else -> return own.onActionItemClicked(mode, item)
            }
            app.scope.launch {
                val words = run("waft.selection()")?.jsonPrimitive?.content.orEmpty()
                mode.finish()
                if (words.isNotEmpty()) act?.invoke(words)
            }
            return true
        }

        private fun add(menu: Menu) {
            if (actions == null || menu.findItem(R.id.translate_words) != null) return
            menu.add(Menu.NONE, R.id.translate_words, AFTER_COPY, text(R.string.translate)).setShowAsAction(MenuItem.SHOW_AS_ACTION_IF_ROOM)
            if (actions?.ask != null) menu.add(Menu.NONE, R.id.ask_words, AFTER_COPY, text(R.string.ask_ai)).setShowAsAction(MenuItem.SHOW_AS_ACTION_IF_ROOM)
        }
    }

    /** Nothing can be put into a letter. What is dragged across it is for the page. */
    override fun onDragEvent(event: DragEvent) = false

    /** The app's own keys work here too, also those that scroll: the page around the mail does. The others are for what is selected. */
    override fun dispatchKeyEvent(event: KeyEvent) = Shortcut.of(event) == null && super.dispatchKeyEvent(event)

    override fun onTouchEvent(event: MotionEvent): Boolean {
        if (event.actionMasked == MotionEvent.ACTION_DOWN) touch = event.x to event.y
        return super.onTouchEvent(event)
    }

    private fun holdsLink(): Boolean {
        val actions = actions ?: return false
        val kind = hitTestResult.type
        if (kind != HitTestResult.SRC_ANCHOR_TYPE && kind != HitTestResult.SRC_IMAGE_ANCHOR_TYPE && kind != HitTestResult.EMAIL_TYPE) return false
        val (x, y) = touch
        requestFocusNodeHref(Handler(Looper.getMainLooper()) { found ->
            val address = found.data.getString("url").orEmpty().ifEmpty { hitTestResult.extra.orEmpty() }
            if (address.isEmpty()) return@Handler true
            val at = IntArray(2).also(::getLocationInWindow)
            menus.open(Place(at[0] + x - 1, at[1] + y - 24, at[0] + x + 1, at[1] + y + 24), MENU) {
                heading(address.removePrefix("mailto:"))
                item(text(R.string.open_link), R.drawable.ic_language) { actions.open(address, "", false) }
                if (app.router.isSideBySide && address.toUri().scheme != "mailto") {
                    item(text(R.string.open_in_split_screen), R.drawable.ic_splitscreen_right) { actions.open(address, "", true) }
                }
                item(text(R.string.copy_link), R.drawable.ic_link) {
                    Clipboard.put(address.removePrefix("mailto:"))
                    app.toasts.show(text(R.string.link_copied))
                }
            }
            true
        }.obtainMessage())
        return true
    }

    companion object {
        private val MENU = Dp(280f)

        /** In the web view's own menu for selected words. */
        private const val AFTER_COPY = 4
        private val main = Handler(Looper.getMainLooper())
        private val readers = app.context.getSystemService(AccessibilityManager::class.java)

        /** Where words are selected. */
        private var selecting: Pair<MailWebView, ActionMode>? = null

        private var touchedAt = 0L

        /** Every touch of the window. A finger that comes down anywhere but in the mail lets go of the selected words. */
        fun touched(event: MotionEvent) {
            touchedAt = event.eventTime
            if (event.actionMasked != MotionEvent.ACTION_DOWN) return
            val (view, mode) = selecting ?: return
            val place = Rect()
            if (!view.getGlobalVisibleRect(place) || !place.contains(event.x.toInt(), event.y.toInt())) mode.finish()
        }

        /** A few phones have none, and any has none while it is updated. Then a mail is its text alone. */
        val isThere: Boolean get() = runCatching { getCurrentWebViewPackage() }.getOrNull() != null

        /** Web views that are ready to draw: the first mail opens without waiting for one. */
        private val spares = ArrayList<MailWebView>()

        fun next(context: Context): MailWebView {
            val view = spares.removeLastOrNull() ?: MailWebView(MutableContextWrapper(context))
            view.shell.baseContext = context
            return view
        }

        /** Makes one once nothing moves. That takes a moment, and a list may still glide after the finger has left it. */
        suspend fun prepareCalmly() {
            do delay(maxOf(300, touchedAt + 1_200 - SystemClock.uptimeMillis())) while (SystemClock.uptimeMillis() < touchedAt + 1_200)
            prepareSpare()
        }

        /** Makes [count] of them now. */
        fun prepareSpare(count: Int = 1) {
            if (!isThere) return
            MailPage.prepare()
            while (spares.size < count) spares += MailWebView(MutableContextWrapper(app.context)).apply { loadUrl("about:blank") }
        }

        /** They go with the window, and when memory runs short. */
        fun dropSpares() {
            spares.forEach(WebView::destroy)
            spares.clear()
        }
    }
}

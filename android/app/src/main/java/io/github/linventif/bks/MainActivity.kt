package io.github.linventif.bks

import android.annotation.SuppressLint
import android.content.ActivityNotFoundException
import android.content.Intent
import android.graphics.Bitmap
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.view.View
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import android.view.WindowManager
import android.view.inputmethod.EditorInfo
import android.webkit.CookieManager
import android.webkit.RenderProcessGoneDetail
import android.webkit.WebResourceError
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebStorage
import android.webkit.WebView
import android.webkit.WebViewClient
import android.widget.Button
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.TextView
import android.widget.Toast
import androidx.activity.addCallback
import androidx.activity.enableEdgeToEdge
import androidx.biometric.BiometricPrompt
import androidx.core.graphics.ColorUtils
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.isVisible
import androidx.fragment.app.FragmentActivity
import androidx.lifecycle.lifecycleScope
import androidx.webkit.WebSettingsCompat
import androidx.webkit.WebViewFeature
import kotlinx.coroutines.launch

/**
 * Shows the site of the chosen bks server and adds what a browser tab cannot do: a lock, launcher shortcuts, automatic
 * updates, and the functions of [Bridge].
 */
class MainActivity : FragmentActivity() {
    private lateinit var server: Server
    private lateinit var web: WebView
    private lateinit var setup: View
    private lateinit var offline: View
    private lateinit var locked: View
    private lateinit var unlockPrompt: BiometricPrompt
    private val bridge = Bridge(this)
    private val bars = Bars()

    lateinit var lock: Lock
        private set

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        server = Server(this)
        lock = Lock(this)
        unlockPrompt = BiometricPrompt(this, object : BiometricPrompt.AuthenticationCallback() {
            override fun onAuthenticationSucceeded(result: BiometricPrompt.AuthenticationResult) {
                lock.unlock()
                showLock()
            }
        })
        web = createWebView()
        val root = FrameLayout(this).apply {
            background = bars
            addView(web, MATCH_PARENT, MATCH_PARENT)
            // One above the other: the lock hides everything else.
            for (screen in listOf(R.layout.offline, R.layout.setup, R.layout.locked)) layoutInflater.inflate(screen, this)
        }
        ViewCompat.setOnApplyWindowInsetsListener(root) { view, insets ->
            val space = insets.getInsets(
                WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout() or WindowInsetsCompat.Type.ime(),
            )
            view.setPadding(space.left, space.top, space.right, space.bottom)
            WindowInsetsCompat.CONSUMED
        }
        setContentView(root)
        setup = findViewById(R.id.setup)
        offline = findViewById(R.id.offline)
        locked = findViewById(R.id.locked)
        paintBars(getColor(R.color.background), getColor(R.color.background))
        findViewById<Button>(R.id.retry).setOnClickListener { web.reload() }
        findViewById<Button>(R.id.offline_server).setOnClickListener { showSetup("") }
        findViewById<Button>(R.id.unlock).setOnClickListener { unlockPrompt.authenticate(lock.prompt()) }
        findViewById<Button>(R.id.setup_go).setOnClickListener { connect() }
        findViewById<Button>(R.id.setup_cancel).setOnClickListener { setup.isVisible = false }
        findViewById<EditText>(R.id.address).setOnEditorActionListener { _, action, _ ->
            if (action == EditorInfo.IME_ACTION_GO) connect()
            action == EditorInfo.IME_ACTION_GO
        }
        onBackPressedDispatcher.addCallback(this) { goBack() }

        val origin = server.origin
        // Android closed the app in the meantime: back to the same page. Reopened from the recent apps, the first
        // intent comes again and must not be replayed.
        val replayed = intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY != 0
        val page = savedInstanceState?.getString(PAGE)
        when {
            origin == null -> if (replayed || !open(intent)) showSetup("")
            page != null && server.owns(page) -> load(origin, page)
            replayed || !open(intent) -> load(origin, "$origin/")
        }
        Updater.schedule(this)
    }

    /** App already running: a shortcut or a link was touched. */
    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        open(intent)
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        outState.putString(PAGE, web.url)
    }

    override fun onStart() {
        super.onStart()
        inUse = true
        lock.comeBack()
        showLock()
        if (locked.isVisible) unlockPrompt.authenticate(lock.prompt())
    }

    override fun onPause() {
        super.onPause()
        // The session must survive if Android kills the app.
        CookieManager.getInstance().flush()
    }

    override fun onStop() {
        super.onStop()
        inUse = false
        lock.leave()
        if (!isChangingConfigurations) Updater.checkSoon(this)
    }

    override fun onDestroy() {
        super.onDestroy()
        web.destroy()
    }

    // ---------- Lock ----------

    fun setLock(enabled: Boolean) {
        lock.enabled = enabled
        // Just chosen in the open app: it closes when the person leaves, not now.
        lock.unlock()
        showLock()
    }

    private fun showLock() {
        // Nothing to hide before a server is chosen.
        locked.isVisible = lock.closed && server.origin != null
        web.visibility = if (locked.isVisible) View.INVISIBLE else View.VISIBLE
        // Same for the preview in the list of recent apps.
        if (Build.VERSION.SDK_INT >= 33) {
            setRecentsScreenshotEnabled(!lock.enabled)
        } else if (lock.enabled) {
            window.addFlags(WindowManager.LayoutParams.FLAG_SECURE)
        } else {
            window.clearFlags(WindowManager.LayoutParams.FLAG_SECURE)
        }
    }

    // ---------- Server ----------

    /** `bks://open?path=/budget` (shortcuts) or `bks://open?link=https://…` (enrolment). True if it was followed. */
    private fun open(intent: Intent): Boolean {
        val data = intent.data?.takeIf { it.scheme == "bks" } ?: return false
        val origin = server.origin
        val link = data.getQueryParameter("link")
        val path = data.getQueryParameter("path")
        when {
            link != null -> {
                val address = server.parse(link) ?: return false
                // Any page can send this: another server is only used after the person has seen its address.
                if (address.origin == origin) load(origin, address.url) else showSetup(link)
            }
            path != null && path.startsWith("/") && origin != null -> load(origin, origin + path)
            else -> return false
        }
        return true
    }

    fun showSetup(address: String) {
        findViewById<EditText>(R.id.address).setText(address)
        findViewById<View>(R.id.setup_cancel).isVisible = server.origin != null
        showSetupError(null)
        setup.isVisible = true
    }

    private fun showSetupError(message: Int?) = findViewById<TextView>(R.id.setup_error).run {
        isVisible = message != null
        text = message?.let(::getString)
    }

    private fun connect() {
        val go = findViewById<Button>(R.id.setup_go)
        if (!go.isEnabled) return
        val address = server.parse(findViewById<EditText>(R.id.address).text.toString())
            ?: return showSetupError(R.string.setup_invalid)
        showSetupError(null)
        go.isEnabled = false
        go.setText(R.string.setup_checking)
        lifecycleScope.launch {
            when (server.check(address.origin)) {
                Server.Check.OK -> use(address)
                Server.Check.UNREACHABLE -> showSetupError(R.string.setup_unreachable)
                Server.Check.NOT_BKS -> showSetupError(R.string.setup_not_bks)
            }
            go.isEnabled = true
            go.setText(R.string.setup_go)
        }
    }

    private fun use(address: Address) {
        if (server.origin != address.origin) {
            // Nothing of the previous server stays on the phone.
            CookieManager.getInstance().removeAllCookies(null)
            WebStorage.getInstance().deleteAllData()
            server.origin = address.origin
            // The person is there and has just typed: locking starts the next time.
            lock.unlock()
        }
        WindowCompat.getInsetsController(window, setup).hide(WindowInsetsCompat.Type.ime())
        setup.isVisible = false
        load(address.origin, address.url)
    }

    // ---------- Site ----------

    private fun load(origin: String, url: String) {
        bridge.attach(web, origin)
        val samePage = web.url?.substringBefore('#') == url.substringBefore('#')
        web.loadUrl(url)
        // Only the part after # changed: the page would not read its new link.
        if (samePage && '#' in url) web.reload()
    }

    /** Colours behind the system bars: the header of the site above, its background below. */
    fun paintBars(top: Int, bottom: Int) {
        bars.top = top
        bars.bottom = bottom
        bars.invalidateSelf()
        WindowCompat.getInsetsController(window, window.decorView).apply {
            isAppearanceLightStatusBars = ColorUtils.calculateLuminance(top) > 0.4
            isAppearanceLightNavigationBars = ColorUtils.calculateLuminance(bottom) > 0.4
        }
    }

    private fun goBack() {
        when {
            locked.isVisible -> moveTaskToBack(true)
            setup.isVisible && server.origin != null -> setup.isVisible = false
            setup.isVisible -> moveTaskToBack(true)
            // The site first closes its own menu or window, see web/src/native.ts.
            else -> web.evaluateJavascript("window.bksBack?.() === true") { closed ->
                if (closed != "true") {
                    if (web.canGoBack()) web.goBack() else moveTaskToBack(true)
                }
            }
        }
    }

    @SuppressLint("SetJavaScriptEnabled") // Only the chosen server is loaded, see shouldOverrideUrlLoading.
    private fun createWebView() = WebView(this).apply {
        setBackgroundColor(getColor(R.color.background))
        settings.apply {
            javaScriptEnabled = true
            domStorageEnabled = true
            allowFileAccess = false
            allowContentAccess = false
            userAgentString += " BksApp/${BuildConfig.VERSION_NAME}"
        }
        if (WebViewFeature.isFeatureSupported(WebViewFeature.WEB_AUTHENTICATION)) {
            WebSettingsCompat.setWebAuthenticationSupport(settings, WebSettingsCompat.WEB_AUTHENTICATION_SUPPORT_FOR_APP)
        }
        WebView.setWebContentsDebuggingEnabled(BuildConfig.DEBUG)
        webViewClient = Pages()
    }

    private inner class Pages : WebViewClient() {
        private var failed = false

        override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean {
            if (server.owns(request.url.toString())) return false
            openOutside(request.url)
            return true
        }

        override fun onPageStarted(view: WebView, url: String, favicon: Bitmap?) {
            failed = false
        }

        override fun onReceivedError(view: WebView, request: WebResourceRequest, error: WebResourceError) = fail(request)

        /** The tunnel answers in place of the server when it is down. */
        override fun onReceivedHttpError(view: WebView, request: WebResourceRequest, response: WebResourceResponse) {
            if (response.statusCode >= 500) fail(request)
        }

        private fun fail(request: WebResourceRequest) {
            if (!request.isForMainFrame) return
            failed = true
            offline.isVisible = true
        }

        override fun onPageFinished(view: WebView, url: String) {
            if (!failed) offline.isVisible = false
        }

        /** Android closed the web engine to save memory: start again with a new one instead of crashing. */
        override fun onRenderProcessGone(view: WebView, detail: RenderProcessGoneDetail): Boolean {
            recreate()
            return true
        }
    }

    private fun openOutside(uri: Uri) {
        // No "intent:" nor "file:": a page must not be able to drive the phone.
        if (uri.scheme !in setOf("https", "http", "mailto")) return
        try {
            startActivity(Intent(Intent.ACTION_VIEW, uri).addCategory(Intent.CATEGORY_BROWSABLE))
        } catch (_: ActivityNotFoundException) {
            Toast.makeText(this, R.string.no_app, Toast.LENGTH_LONG).show()
        }
    }

    companion object {
        private const val PAGE = "page"

        /** True while the app is on screen: an update would close it under the person's fingers. */
        @Volatile
        var inUse = false
            private set
    }
}

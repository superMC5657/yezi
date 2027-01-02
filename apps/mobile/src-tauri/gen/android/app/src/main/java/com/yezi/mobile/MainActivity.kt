package com.yezi.mobile

import android.content.res.Configuration
import android.os.Bundle
import android.view.View
import android.webkit.WebView
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import kotlin.math.roundToInt

class MainActivity : TauriActivity() {
    companion object {
        internal var resumed: MainActivity? = null
            private set
    }

    override fun onResume() {
        super.onResume()
        resumed = this
    }

    override fun onPause() {
        if (resumed === this) resumed = null
        super.onPause()
    }

    private var browser: WebView? = null
    internal val catalogDocuments = CatalogDocuments(this)
    internal val fileExports = FileExports(this)
    private var darkCanvas: Boolean? = null

    internal fun applyTheme(dark: Boolean?): Boolean {
        darkCanvas = dark
        return syncSystemBars(resources.configuration)
    }

    // The system result only wakes the snapshot reader. Success, cancellation
    // and an interrupted request all need a fresh observation of the package.
    internal val uninstaller = registerForActivityResult(ActivityResultContracts.StartActivityForResult()) {
        browser?.evaluateJavascript("window.dispatchEvent(new Event('yezi://downloads-changed'))", null)
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge()
        super.onCreate(savedInstanceState)
        val content = findViewById<View>(android.R.id.content)
        syncSystemBars(resources.configuration)
        ViewCompat.setOnApplyWindowInsetsListener(content) { view, insets ->
            val safe = insets.getInsets(
                WindowInsetsCompat.Type.systemBars() or
                    WindowInsetsCompat.Type.displayCutout() or WindowInsetsCompat.Type.ime()
            )
            view.setPadding(safe.left, safe.top, safe.right, safe.bottom)
            WindowInsetsCompat.CONSUMED
        }
        ViewCompat.requestApplyInsets(content)
    }

    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        syncSystemBars(newConfig)
        // Keep the WebView and its system Back callback together across font changes.
        browser?.let {
            syncTextZoom(it, newConfig)
            // Older WebViews update prefers-color-scheme only on navigation.
            if (darkCanvas == null) {
                it.evaluateJavascript("window.dispatchEvent(new Event('yezi://theme-changed'))", null)
            }
        }
    }

    private fun syncTextZoom(webView: WebView, config: Configuration) {
        val zoom = (config.fontScale * 100).roundToInt()
        if (webView.settings.textZoom != zoom) webView.settings.textZoom = zoom
    }

    // The Activity handles uiMode without recreation. Match the WebView canvas
    // in the inset area, including when the navigation bar moves to the side.
    private fun syncSystemBars(config: Configuration): Boolean {
        val light = darkCanvas?.not()
            ?: (config.uiMode and Configuration.UI_MODE_NIGHT_MASK != Configuration.UI_MODE_NIGHT_YES)
        val content = findViewById<View>(android.R.id.content)
        content.setBackgroundColor(if (light) 0xFFFAFAFA.toInt() else 0xFF0F0F0F.toInt())
        WindowCompat.getInsetsController(window, content).apply {
            isAppearanceLightStatusBars = light
            isAppearanceLightNavigationBars = light
        }
        return !light
    }

    override fun onWebViewCreate(webView: WebView) {
        super.onWebViewCreate(webView)
        browser = webView
        syncTextZoom(webView, resources.configuration)
        webView.settings.allowFileAccess = false
        webView.settings.allowContentAccess = false
        webView.settings.setGeolocationEnabled(false)
        webView.settings.javaScriptCanOpenWindowsAutomatically = false
    }
}

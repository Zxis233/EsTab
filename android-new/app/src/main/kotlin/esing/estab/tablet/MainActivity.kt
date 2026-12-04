package esing.estab.tablet

import android.os.Bundle
import android.view.Gravity
import android.view.KeyEvent
import android.view.View
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import android.view.ViewGroup.LayoutParams.WRAP_CONTENT
import android.view.Window
import android.view.WindowInsets
import android.view.WindowInsetsController
import android.view.WindowManager
import android.widget.FrameLayout
import android.widget.LinearLayout
import androidx.activity.ComponentActivity
import androidx.compose.runtime.Composable
import androidx.compose.ui.platform.ComposeView
import androidx.compose.ui.platform.ViewCompositionStrategy
import androidx.core.view.WindowCompat
import kotlin.math.roundToInt

class MainActivity : ComponentActivity() {
    private lateinit var session: TabletSession
    private lateinit var penSurface: PenSurface
    private lateinit var diagnostics: ComposeView

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        WindowCompat.setDecorFitsSystemWindows(window, false)
        hideSystemBars()

        session = TabletSession(this)
        penSurface = session.createPenSurface()
        diagnostics = compose { DiagnosticsPanel(session) }.apply {
            id = R.id.tablet_diagnostics
            visibility = View.GONE
        }
        val padding = (12 * resources.displayMetrics.density).roundToInt()
        val capture = FrameLayout(this).apply {
            addView(penSurface, FrameLayout.LayoutParams(MATCH_PARENT, MATCH_PARENT))
            addView(diagnostics, FrameLayout.LayoutParams(WRAP_CONTENT, WRAP_CONTENT, Gravity.BOTTOM or Gravity.END))
        }
        val root = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setBackgroundColor(getColor(R.color.window_background))
            setPadding(padding, 0, padding, padding)
            val toolbar = compose { TabletToolbar(session, ::toggleDiagnostics) }.apply {
                id = R.id.tablet_toolbar
            }
            addView(toolbar, LinearLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT))
            addView(capture, LinearLayout.LayoutParams(MATCH_PARENT, 0, 1f))
        }
        setContentView(root)
        val originalCallback = window.callback
        window.callback = object : Window.Callback by originalCallback {
            override fun dispatchKeyEvent(event: KeyEvent): Boolean =
                session.dispatchKey(event) || originalCallback.dispatchKeyEvent(event)
        }
        penSurface.requestFocus()
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (hasFocus) {
            hideSystemBars()
            if (::penSurface.isInitialized) penSurface.requestFocus()
        } else if (::penSurface.isInitialized) {
            penSurface.clearPen()
        }
    }

    override fun onPause() {
        if (::session.isInitialized) session.pause()
        super.onPause()
    }

    private fun hideSystemBars() {
        window.insetsController?.let { controller ->
            controller.systemBarsBehavior = WindowInsetsController.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
            controller.hide(WindowInsets.Type.systemBars())
        }
    }

    private fun toggleDiagnostics() {
        session.diagnosticsVisible = !session.diagnosticsVisible
        diagnostics.visibility = if (session.diagnosticsVisible) View.VISIBLE else View.GONE
        penSurface.requestFocus()
    }

    private fun compose(content: @Composable () -> Unit) = ComposeView(this).apply {
        setViewCompositionStrategy(ViewCompositionStrategy.DisposeOnViewTreeLifecycleDestroyed)
        setContent { EsTabTheme(content) }
    }
}

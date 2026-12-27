package app.waftmail

import android.app.UiModeManager
import android.content.Intent
import android.graphics.Color
import android.os.Build
import android.os.Bundle
import android.os.SystemClock
import android.view.KeyEvent
import android.view.KeyboardShortcutGroup
import android.view.Menu
import android.view.MotionEvent
import android.view.View
import android.view.ViewTreeObserver
import android.view.WindowInsetsController.APPEARANCE_LIGHT_CAPTION_BARS
import android.view.WindowInsetsController.APPEARANCE_TRANSPARENT_CAPTION_BAR_BACKGROUND
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.platform.LocalView
import androidx.core.graphics.drawable.toDrawable
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import app.waftmail.mail.MailWebView
import app.waftmail.shell.Commands
import app.waftmail.shell.Pages
import app.waftmail.shell.Root
import app.waftmail.shell.closes
import app.waftmail.shell.leaveLaunchScreen
import app.waftmail.shell.staysInFront
import app.waftmail.stores.AppModel
import app.waftmail.stores.Launch
import app.waftmail.stores.app
import app.waftmail.system.Clipboard
import app.waftmail.ui.Haptic
import app.waftmail.ui.SystemBars
import app.waftmail.ui.WaftTheme
import app.waftmail.ui.areKeysUsed
import app.waftmail.ui.colors

class MainActivity : ComponentActivity() {
    /** The time and the battery are white. */
    private var areBarsWhite = false

    override fun onCreate(savedInstanceState: Bundle?) {
        app.activity = this
        Launch.read(intent)
        // Android ended the app meanwhile: it goes on where it was.
        if (isFirst) savedInstanceState?.getString(PAGES)?.let(Pages::restore)
        isFirst = false
        Pages.listen()
        app.start()
        // Not again when Android brings the app back from its list.
        if (savedInstanceState == null && intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY == 0) Pages.arrive(intent)
        super.onCreate(savedInstanceState)
        if (Build.VERSION.SDK_INT >= 31) splashScreen.setOnExitAnimationListener(::leaveLaunchScreen)
        // It sets their colour anew whenever the window changes.
        val bars = SystemBarStyle.auto(Color.TRANSPARENT, Color.TRANSPARENT) { areBarsWhite }
        enableEdgeToEdge(bars, bars)
        setContent {
            val isDark = isDark()
            val view = LocalView.current
            val isBlack = SystemBars.areOnBlack
            val hidden = if (SystemBars.areHidden) WindowInsetsCompat.Type.systemBars() else if (SystemBars.isClockHidden) WindowInsetsCompat.Type.statusBars() else 0
            SideEffect {
                Haptic.attach(view)
                areBarsWhite = isDark || isBlack
                WindowCompat.getInsetsController(window, view).run {
                    isAppearanceLightStatusBars = !areBarsWhite
                    isAppearanceLightNavigationBars = !areBarsWhite
                    systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
                    hide(hidden)
                    show(WindowInsetsCompat.Type.systemBars() and hidden.inv())
                }
                // The buttons of a free window stand on the page as the clock does.
                if (Build.VERSION.SDK_INT >= 35) window.insetsController?.setSystemBarsAppearance(
                    APPEARANCE_TRANSPARENT_CAPTION_BAR_BACKGROUND or if (areBarsWhite) 0 else APPEARANCE_LIGHT_CAPTION_BARS,
                    APPEARANCE_TRANSPARENT_CAPTION_BAR_BACKGROUND or APPEARANCE_LIGHT_CAPTION_BARS,
                )
            }
            WaftTheme(isDark) {
                // What is to be seen for a moment where the window has just grown.
                val paper = colors.paper.toArgb()
                LaunchedEffect(paper) { window.setBackgroundDrawable(paper.toDrawable()) }
                Root()
            }
        }
        holdLaunchScreen()
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        if (Launch.isDemo && Launch.read(intent)) Pages.showScene() else Pages.arrive(intent)
    }

    override fun onTopResumedActivityChanged(isTopResumed: Boolean) {
        super.onTopResumedActivityChanged(isTopResumed)
        if (!isTopResumed) Pages.turnAway()
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        // Among the recent apps, this one still counts as the topmost since Android 17.
        if (hasFocus) Clipboard.tidy() else Pages.turnAway()
    }

    /** Back from the first page leaves the app as it is, which Android sees to itself since version 12. */
    override fun finishAfterTransition() {
        if (Build.VERSION.SDK_INT >= 31 || !isTaskRoot || !moveTaskToBack(false)) super.finishAfterTransition()
    }

    override fun onDestroy() {
        super.onDestroy()
        // The next one may be there already.
        if (app.activity !== this) return
        app.activity = null
        MailWebView.dropSpares()
    }

    override fun dispatchTouchEvent(event: MotionEvent): Boolean {
        areKeysUsed = false
        MailWebView.touched(event)
        return super.dispatchTouchEvent(event)
    }

    /** What nothing on a page took, and every key while nothing there has the focus, as after a touch. */
    override fun onKeyDown(keyCode: Int, event: KeyEvent): Boolean =
        onBackPressedDispatcher.closes(event) || staysInFront(event) || Commands.run(event) || super.onKeyDown(keyCode, event)

    override fun onProvideKeyboardShortcuts(data: MutableList<KeyboardShortcutGroup>, menu: Menu?, deviceId: Int) {
        data += Commands.listed()
    }

    override fun onSaveInstanceState(state: Bundle) {
        super.onSaveInstanceState(state)
        state.putString(PAGES, Pages.save())
    }

    /** The launch screen stays until the first page has its mail, so that nothing flashes by; but never for long. */
    private fun holdLaunchScreen() {
        val content = findViewById<View>(android.R.id.content)
        val latest = SystemClock.uptimeMillis() + 1500
        content.viewTreeObserver.addOnPreDrawListener(object : ViewTreeObserver.OnPreDrawListener {
            override fun onPreDraw(): Boolean {
                if (!Pages.isReady && SystemClock.uptimeMillis() < latest) return false
                content.viewTreeObserver.removeOnPreDrawListener(this)
                return true
            }
        })
    }

    /** The appearance chosen in the settings; without a choice, the system's. */
    @Composable
    private fun isDark(): Boolean {
        val theme = Launch.theme ?: app.settings.theme
        if (Build.VERSION.SDK_INT >= 31 && !Launch.isDemo && app.phase == AppModel.Phase.Ready) {
            // The system knows it too, so that the launch screen and everything it draws for the app follow.
            LaunchedEffect(theme) {
                getSystemService(UiModeManager::class.java).setApplicationNightMode(
                    when (theme) {
                        "light" -> UiModeManager.MODE_NIGHT_NO
                        "dark" -> UiModeManager.MODE_NIGHT_YES
                        else -> UiModeManager.MODE_NIGHT_AUTO
                    },
                )
            }
        }
        return when (theme) {
            "light" -> false
            "dark" -> true
            else -> isSystemInDarkTheme()
        }
    }

    private companion object {
        const val PAGES = "pages"

        /** No window was there before in this process, though it may have been receiving mail for a while. */
        var isFirst = true
    }
}

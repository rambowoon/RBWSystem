package com.rbwsystem.monitor

import android.content.pm.ActivityInfo
import android.os.Bundle
import android.view.WindowManager
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.viewModels
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import com.rbwsystem.monitor.ui.MonitorScreen
import com.rbwsystem.monitor.ui.MonitorViewModel

class MainActivity : ComponentActivity() {
    private val viewModel: MonitorViewModel by viewModels()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)

        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        WindowCompat.setDecorFitsSystemWindows(window, false)
        applyImmersiveFullscreen()

        lifecycle.addObserver(
            LifecycleEventObserver { _, event ->
                when (event) {
                    Lifecycle.Event.ON_START -> viewModel.startListening()
                    Lifecycle.Event.ON_STOP -> viewModel.stopListening()
                    else -> Unit
                }
            }
        )

        setContent {
            val state by viewModel.uiState.collectAsState()

            LaunchedEffect(state.portraitMode) {
                val targetOrientation = if (state.portraitMode) {
                    ActivityInfo.SCREEN_ORIENTATION_PORTRAIT
                } else {
                    ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
                }
                if (requestedOrientation != targetOrientation) {
                    requestedOrientation = targetOrientation
                }
            }

            MonitorScreen(
                state = state,
                onSelectTab = viewModel::selectTab,
                onToggleAutoSwitch = viewModel::toggleAutoSwitch,
                onToggleLightMode = viewModel::toggleLightMode,
                onToggleDimScreen = viewModel::toggleDimScreen,
                onTogglePortraitMode = viewModel::togglePortraitMode,
                onToggleDemoMode = viewModel::toggleDemoMode,
                onRefreshIp = viewModel::refreshLocalIp,
            )
        }
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (hasFocus) {
            applyImmersiveFullscreen()
        }
    }

    private fun applyImmersiveFullscreen() {
        val controller = WindowInsetsControllerCompat(window, window.decorView)
        controller.systemBarsBehavior =
            WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
        controller.hide(WindowInsetsCompat.Type.systemBars())
    }
}

package com.rbwsystem.monitor.ui

import android.app.Application
import android.content.Context
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import com.rbwsystem.monitor.model.TelemetryPayload
import com.rbwsystem.monitor.net.ConnectionStatus
import com.rbwsystem.monitor.net.UdpTelemetryReceiver
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.launch

data class MonitorUiState(
    val activeTab: Int = 0,
    val autoSwitch: Boolean = false,
    val lightMode: Boolean = false,
    val dimScreen: Boolean = false,
    val portraitMode: Boolean = false,
    val demoMode: Boolean = false,
    val payload: TelemetryPayload? = null,
    val connectionStatus: ConnectionStatus = ConnectionStatus.Waiting,
    val localIp: String? = null,
) {
    val displayedPayload: TelemetryPayload?
        get() = payload ?: if (demoMode) TelemetryPayload.demoSample() else null
}

private data class MonitorPrefsState(
    val activeTab: Int = 0,
    val autoSwitch: Boolean = false,
    val lightMode: Boolean = false,
    val dimScreen: Boolean = false,
    val portraitMode: Boolean = false,
    val demoMode: Boolean = false,
)

class MonitorViewModel(application: Application) : AndroidViewModel(application) {
    private val prefs = application.getSharedPreferences("rbw_monitor_prefs", Context.MODE_PRIVATE)
    private val receiver = UdpTelemetryReceiver(application)

    private val prefsState = MutableStateFlow(
        MonitorPrefsState(
            activeTab = prefs.getInt(KEY_ACTIVE_TAB, 0).coerceIn(0, 1),
            autoSwitch = prefs.getBoolean(KEY_AUTO_SWITCH, false),
            lightMode = prefs.getBoolean(KEY_LIGHT_MODE, false),
            dimScreen = prefs.getBoolean(KEY_DIM_SCREEN, false),
            portraitMode = prefs.getBoolean(KEY_PORTRAIT_MODE, false),
            demoMode = false,
        )
    )

    val uiState: StateFlow<MonitorUiState> = combine(
        prefsState,
        receiver.payload,
        receiver.status,
        receiver.localIp,
    ) { p, payload, status, ip ->
        MonitorUiState(
            activeTab = p.activeTab,
            autoSwitch = p.autoSwitch,
            lightMode = p.lightMode,
            dimScreen = p.dimScreen,
            portraitMode = p.portraitMode,
            demoMode = p.demoMode && payload == null,
            payload = payload,
            connectionStatus = status,
            localIp = ip,
        )
    }.stateIn(
        scope = viewModelScope,
        started = SharingStarted.WhileSubscribed(5000),
        initialValue = MonitorUiState(
            activeTab = prefsState.value.activeTab,
            autoSwitch = prefsState.value.autoSwitch,
            lightMode = prefsState.value.lightMode,
            dimScreen = prefsState.value.dimScreen,
            portraitMode = prefsState.value.portraitMode,
        ),
    )

    private var autoSwitchJob: Job? = null

    init {
        if (prefsState.value.autoSwitch) {
            restartAutoSwitchTimer()
        }
    }

    fun startListening() {
        receiver.start()
    }

    fun stopListening() {
        receiver.stop()
    }

    fun refreshLocalIp() {
        receiver.refreshLocalIp()
    }

    fun selectTab(tab: Int) {
        val next = tab.coerceIn(0, 1)
        prefsState.value = prefsState.value.copy(activeTab = next)
        prefs.edit().putInt(KEY_ACTIVE_TAB, next).apply()
        if (prefsState.value.autoSwitch) {
            restartAutoSwitchTimer()
        }
    }

    fun toggleAutoSwitch() {
        val next = !prefsState.value.autoSwitch
        prefsState.value = prefsState.value.copy(autoSwitch = next)
        prefs.edit().putBoolean(KEY_AUTO_SWITCH, next).apply()
        if (next) {
            restartAutoSwitchTimer()
        } else {
            autoSwitchJob?.cancel()
            autoSwitchJob = null
        }
    }

    fun toggleLightMode() {
        val next = !prefsState.value.lightMode
        prefsState.value = prefsState.value.copy(lightMode = next)
        prefs.edit().putBoolean(KEY_LIGHT_MODE, next).apply()
    }

    fun toggleDimScreen() {
        val next = !prefsState.value.dimScreen
        prefsState.value = prefsState.value.copy(dimScreen = next)
        prefs.edit().putBoolean(KEY_DIM_SCREEN, next).apply()
    }

    fun togglePortraitMode() {
        val next = !prefsState.value.portraitMode
        prefsState.value = prefsState.value.copy(portraitMode = next)
        prefs.edit().putBoolean(KEY_PORTRAIT_MODE, next).apply()
    }

    fun toggleDemoMode() {
        val next = !prefsState.value.demoMode
        prefsState.value = prefsState.value.copy(demoMode = next)
    }

    private fun restartAutoSwitchTimer() {
        autoSwitchJob?.cancel()
        autoSwitchJob = viewModelScope.launch {
            while (true) {
                delay(AUTO_SWITCH_INTERVAL_MS)
                val cur = prefsState.value.activeTab
                val next = if (cur == 0) 1 else 0
                prefsState.value = prefsState.value.copy(activeTab = next)
                prefs.edit().putInt(KEY_ACTIVE_TAB, next).apply()
            }
        }
    }

    override fun onCleared() {
        super.onCleared()
        autoSwitchJob?.cancel()
        receiver.stop()
    }

    companion object {
        private const val AUTO_SWITCH_INTERVAL_MS = 15_000L
        private const val KEY_ACTIVE_TAB = "active_tab"
        private const val KEY_AUTO_SWITCH = "auto_switch"
        private const val KEY_LIGHT_MODE = "light_mode"
        private const val KEY_DIM_SCREEN = "dim_screen"
        private const val KEY_PORTRAIT_MODE = "portrait_mode"
    }
}

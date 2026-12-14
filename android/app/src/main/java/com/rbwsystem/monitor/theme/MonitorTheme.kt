package com.rbwsystem.monitor.theme

import androidx.compose.ui.graphics.Color

data class MonitorPalette(
    val bgMain: Color,
    val bgCard: Color,
    val bgSub: Color,
    val border: Color,
    val track: Color,
    val textPrimary: Color,
    val textMuted: Color,
    val tabActiveBg: Color,
    val tabActiveFg: Color,
    val cpuTitle: Color,
    val gpuTitle: Color,
    val netDown: Color,
    val netUp: Color,
    val read: Color,
    val write: Color,
    val green: Color,
    val yellow: Color,
    val red: Color,
)

val DarkPalette = MonitorPalette(
    bgMain = Color(0xFF0B0E14),
    bgCard = Color(0xFF151B26),
    bgSub = Color(0xFF1B2332),
    border = Color(0xFF1E2634),
    track = Color(0xFF1E2634),
    textPrimary = Color(0xFFF8FAFC),
    textMuted = Color(0xFF94A3B8),
    tabActiveBg = Color(0xFFF8FAFC),
    tabActiveFg = Color(0xFF0B0E14),
    cpuTitle = Color(0xFF38BDF8),
    gpuTitle = Color(0xFFF59E0B),
    netDown = Color(0xFF38BDF8),
    netUp = Color(0xFF22C55E),
    read = Color(0xFF38BDF8),
    write = Color(0xFFF59E0B),
    green = Color(0xFF22C55E),
    yellow = Color(0xFFF59E0B),
    red = Color(0xFFEF4444),
)

val LightPalette = MonitorPalette(
    bgMain = Color(0xFFF1F5F9),
    bgCard = Color(0xFFFFFFFF),
    bgSub = Color(0xFFE2E8F0),
    border = Color(0xFFCBD5E1),
    track = Color(0xFFE2E8F0),
    textPrimary = Color(0xFF0F172A),
    textMuted = Color(0xFF475569),
    tabActiveBg = Color(0xFF0F172A),
    tabActiveFg = Color(0xFFFFFFFF),
    cpuTitle = Color(0xFF0284C7),
    gpuTitle = Color(0xFFD97706),
    netDown = Color(0xFF0284C7),
    netUp = Color(0xFF16A34A),
    read = Color(0xFF0284C7),
    write = Color(0xFFD97706),
    green = Color(0xFF16A34A),
    yellow = Color(0xFFD97706),
    red = Color(0xFFDC2626),
)

fun paletteFor(lightMode: Boolean): MonitorPalette = if (lightMode) LightPalette else DarkPalette

/**
 * Color rule for CPU, GPU, RAM, and VRAM load percentages (`< 65`, `65..84`, `>= 85`),
 * matching `load_color` in `src/theme.rs`.
 */
fun loadColor(pct: Int, palette: MonitorPalette): Color = when {
    pct < 65 -> palette.green
    pct < 85 -> palette.yellow
    else -> palette.red
}

/**
 * Color rule for GPU temperature in °C (`< 70`, `70..82`, `>= 83`),
 * matching `gpu_temp_color` in `src/theme.rs`.
 */
fun gpuTempColor(tempC: Int, palette: MonitorPalette): Color = when {
    tempC < 70 -> palette.green
    tempC < 83 -> palette.yellow
    else -> palette.red
}

/**
 * Color rule for disk capacity used percentage (`< 75`, `75..89`, `>= 90`),
 * matching `disk_used_color` in `src/theme.rs`.
 */
fun diskUsedColor(usedPct: Int, palette: MonitorPalette): Color = when {
    usedPct < 75 -> palette.green
    usedPct < 90 -> palette.yellow
    else -> palette.red
}

/**
 * Color rule for S.M.A.R.T. health percentage (`>= 80`, `50..79`, `< 50`),
 * matching `smart_health_color` in `src/theme.rs`.
 */
fun smartHealthColor(healthPct: Int, palette: MonitorPalette): Color = when {
    healthPct >= 80 -> palette.green
    healthPct >= 50 -> palette.yellow
    else -> palette.red
}

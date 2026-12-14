package com.rbwsystem.monitor.model

import org.json.JSONArray
import org.json.JSONObject
import java.util.Locale
import kotlin.math.roundToInt

/**
 * Aggregated telemetry for a single physical storage drive (`PhysicalDriveN`),
 * matching `DiskTelemetry` in `src/model.rs`.
 */
data class DiskTelemetry(
    val index: Int,
    val letters: String,
    val bus: String,
    val usedGb: Long,
    val totalGb: Long,
    val freeGb: Long,
    val usedPct: Int,
    val readMbs: Double,
    val writeMbs: Double,
    val healthPct: Int,
    val healthStatus: String,
) {
    val readText: String get() = formatOneDecimal(readMbs)
    val writeText: String get() = formatOneDecimal(writeMbs)
    val usedSummaryText: String get() = "$usedGb of $totalGb GB used"
}

/**
 * Top-level telemetry payload broadcast over UDP (port 9876),
 * matching `TelemetryPayload` in `src/model.rs`.
 */
data class TelemetryPayload(
    val cpuLoad: Int,
    val cpuClockGhz: Double,
    val gpuLoad: Int,
    val gpuTemp: Int,
    val gpuPowerW: Int,
    val gpuClockMhz: Int,
    val vramUsedGb: Double,
    val vramTotalGb: Double,
    val ramUsedGb: Double,
    val ramTotalGb: Double,
    val netDownMbps: Double,
    val netUpMbps: Double,
    val disks: List<DiskTelemetry>,
) {
    val clampedCpuLoad: Int get() = cpuLoad.coerceIn(0, 100)
    val clampedGpuLoad: Int get() = gpuLoad.coerceIn(0, 100)

    val ramPct: Int
        get() = if (ramTotalGb > 0.0) {
            ((ramUsedGb / ramTotalGb) * 100.0).roundToInt().coerceIn(0, 100)
        } else {
            0
        }

    val vramPct: Int
        get() = if (vramTotalGb > 0.0) {
            ((vramUsedGb / vramTotalGb) * 100.0).roundToInt().coerceIn(0, 100)
        } else {
            0
        }

    val cpuClockText: String get() = String.format(Locale.US, "%.2f", cpuClockGhz.coerceAtLeast(0.0))
    val ramUsedText: String get() = formatOneDecimal(ramUsedGb)
    val ramTotalText: String get() = formatOneDecimal(ramTotalGb)
    val vramUsedText: String get() = formatOneDecimal(vramUsedGb)
    val vramTotalText: String get() = formatOneDecimal(vramTotalGb)
    val netDownText: String get() = formatNetSpeed(netDownMbps)
    val netUpText: String get() = formatNetSpeed(netUpMbps)

    val gpuTempText: String get() = if (gpuTemp >= 0) gpuTemp.toString() else "--"
    val gpuPowerText: String get() = if (gpuPowerW >= 0) gpuPowerW.toString() else "--"
    val gpuClockText: String get() = if (gpuClockMhz >= 0) gpuClockMhz.toString() else "--"

    companion object {
        fun demoSample(): TelemetryPayload = TelemetryPayload(
            cpuLoad = 28,
            cpuClockGhz = 4.12,
            gpuLoad = 68,
            gpuTemp = 61,
            gpuPowerW = 64,
            gpuClockMhz = 1746,
            vramUsedGb = 2.6,
            vramTotalGb = 4.0,
            ramUsedGb = 12.8,
            ramTotalGb = 32.0,
            netDownMbps = 68.4,
            netUpMbps = 14.2,
            disks = listOf(
                DiskTelemetry(
                    index = 0,
                    letters = "C:",
                    bus = "NVMe",
                    usedGb = 245,
                    totalGb = 500,
                    freeGb = 255,
                    usedPct = 49,
                    readMbs = 412.5,
                    writeMbs = 128.0,
                    healthPct = 96,
                    healthStatus = "Good",
                ),
                DiskTelemetry(
                    index = 1,
                    letters = "D:",
                    bus = "SATA",
                    usedGb = 780,
                    totalGb = 931,
                    freeGb = 151,
                    usedPct = 84,
                    readMbs = 85.2,
                    writeMbs = 24.6,
                    healthPct = 88,
                    healthStatus = "Good",
                ),
            ),
        )
    }
}

fun formatOneDecimal(value: Double): String {
    val safe = if (value.isFinite() && value >= 0.0) value else 0.0
    return String.format(Locale.US, "%.1f", safe)
}

fun formatNetSpeed(mbps: Double): String {
    val safe = if (mbps.isFinite() && mbps >= 0.0) mbps else 0.0
    return if (safe > 0.0 && safe < 0.1) {
        String.format(Locale.US, "%.2f", safe)
    } else {
        String.format(Locale.US, "%.1f", safe)
    }
}

object TelemetryParser {
    fun parse(rawJson: String): Result<TelemetryPayload> = runCatching {
        val obj = JSONObject(rawJson)
        val disksArray = obj.optJSONArray("disks") ?: JSONArray()
        val disks = ArrayList<DiskTelemetry>(disksArray.length())

        for (i in 0 until disksArray.length()) {
            val d = disksArray.optJSONObject(i) ?: continue
            val healthPct = d.optInt("health_pct", 100).coerceIn(0, 100)
            disks.add(
                DiskTelemetry(
                    index = d.optInt("index", i),
                    letters = d.optString("letters", "?"),
                    bus = d.optString("bus", "DISK"),
                    usedGb = d.optLong("used_gb", 0L).coerceAtLeast(0L),
                    totalGb = d.optLong("total_gb", 0L).coerceAtLeast(0L),
                    freeGb = d.optLong("free_gb", 0L).coerceAtLeast(0L),
                    usedPct = d.optInt("used_pct", 0).coerceIn(0, 100),
                    readMbs = d.optDouble("read_mbs", 0.0),
                    writeMbs = d.optDouble("write_mbs", 0.0),
                    healthPct = healthPct,
                    healthStatus = d.optString("health_status", defaultHealthStatus(healthPct)),
                )
            )
        }

        TelemetryPayload(
            cpuLoad = obj.optInt("cpu_load", 0).coerceIn(0, 100),
            cpuClockGhz = obj.optDouble("cpu_clock_ghz", 0.0),
            gpuLoad = obj.optInt("gpu_load", 0).coerceIn(0, 100),
            gpuTemp = obj.optInt("gpu_temp", -1),
            gpuPowerW = obj.optInt("gpu_power_w", -1),
            gpuClockMhz = obj.optInt("gpu_clock_mhz", -1),
            vramUsedGb = obj.optDouble("vram_used_gb", 0.0),
            vramTotalGb = obj.optDouble("vram_total_gb", 0.0),
            ramUsedGb = obj.optDouble("ram_used_gb", 0.0),
            ramTotalGb = obj.optDouble("ram_total_gb", 0.0),
            netDownMbps = obj.optDouble("net_down_mbps", 0.0),
            netUpMbps = obj.optDouble("net_up_mbps", 0.0),
            disks = disks,
        )
    }

    private fun defaultHealthStatus(pct: Int): String = when {
        pct >= 80 -> "Good"
        pct >= 50 -> "Warning"
        else -> "Critical"
    }
}

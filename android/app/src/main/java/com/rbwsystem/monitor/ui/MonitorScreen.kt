package com.rbwsystem.monitor.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.rbwsystem.monitor.model.DiskTelemetry
import com.rbwsystem.monitor.model.TelemetryPayload
import com.rbwsystem.monitor.net.ConnectionStatus
import com.rbwsystem.monitor.net.DEFAULT_UDP_PORT
import com.rbwsystem.monitor.theme.MonitorPalette
import com.rbwsystem.monitor.theme.diskUsedColor
import com.rbwsystem.monitor.theme.gpuTempColor
import com.rbwsystem.monitor.theme.loadColor
import com.rbwsystem.monitor.theme.paletteFor
import com.rbwsystem.monitor.theme.smartHealthColor

@Composable
fun MonitorScreen(
    state: MonitorUiState,
    onSelectTab: (Int) -> Unit,
    onToggleAutoSwitch: () -> Unit,
    onToggleLightMode: () -> Unit,
    onToggleDimScreen: () -> Unit,
    onTogglePortraitMode: () -> Unit,
    onToggleDemoMode: () -> Unit,
    onRefreshIp: () -> Unit,
) {
    val palette = paletteFor(state.lightMode)

    Box(
        modifier = Modifier
            .fillMaxSize()
            .background(palette.bgMain),
    ) {
        Column(
            modifier = Modifier
                .fillMaxSize()
                .padding(horizontal = 10.dp, vertical = 8.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            TopNavBar(
                state = state,
                palette = palette,
                onSelectTab = onSelectTab,
                onToggleAutoSwitch = onToggleAutoSwitch,
                onToggleLightMode = onToggleLightMode,
                onToggleDimScreen = onToggleDimScreen,
                onTogglePortraitMode = onTogglePortraitMode,
            )

            Box(
                modifier = Modifier
                    .weight(1f)
                    .fillMaxWidth(),
            ) {
                val payload = state.displayedPayload
                if (payload == null) {
                    WaitingForPcCard(
                        localIp = state.localIp,
                        palette = palette,
                        onEnableDemo = onToggleDemoMode,
                        onRefreshIp = onRefreshIp,
                    )
                } else {
                    when (state.activeTab) {
                        0 -> SystemDashboard(payload = payload, palette = palette)
                        else -> StorageDashboard(disks = payload.disks, palette = palette)
                    }
                }
            }
        }

        // Night Dim overlay (touches still pass through to controls underneath).
        if (state.dimScreen) {
            Box(
                modifier = Modifier
                    .fillMaxSize()
                    .background(Color.Black.copy(alpha = 0.42f)),
            )
        }
    }
}

@Composable
private fun TopNavBar(
    state: MonitorUiState,
    palette: MonitorPalette,
    onSelectTab: (Int) -> Unit,
    onToggleAutoSwitch: () -> Unit,
    onToggleLightMode: () -> Unit,
    onToggleDimScreen: () -> Unit,
    onTogglePortraitMode: () -> Unit,
) {
    BoxWithConstraints(modifier = Modifier.fillMaxWidth()) {
        val compact = maxWidth < 520.dp

        Row(
            modifier = Modifier
                .fillMaxWidth()
                .height(32.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween,
        ) {
            // Left: [ System | Storage ] segmented tabs
            Row(
                modifier = Modifier
                    .height(32.dp)
                    .clip(RoundedCornerShape(9.dp))
                    .background(palette.bgCard)
                    .border(1.dp, palette.border, RoundedCornerShape(9.dp))
                    .padding(3.dp),
                horizontalArrangement = Arrangement.spacedBy(3.dp),
            ) {
                TabPill(
                    title = "System",
                    selected = state.activeTab == 0,
                    palette = palette,
                    onClick = { onSelectTab(0) },
                )
                TabPill(
                    title = "Storage",
                    selected = state.activeTab == 1,
                    palette = palette,
                    onClick = { onSelectTab(1) },
                )
            }

            // Right: Status chip + Auto switch + Theme + Dim + Orientation
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(5.dp),
            ) {
                ConnectionBadge(
                    status = state.connectionStatus,
                    demoMode = state.demoMode,
                    compact = compact,
                    palette = palette,
                )
                TopPillButton(
                    text = if (compact) "Auto" else if (state.autoSwitch) "Auto: On" else "Auto: Off",
                    active = state.autoSwitch,
                    dotColor = Color(0xFF38BDF8),
                    palette = palette,
                    onClick = onToggleAutoSwitch,
                )
                TopPillButton(
                    text = if (state.lightMode) "Light" else "Dark",
                    active = state.lightMode,
                    palette = palette,
                    onClick = onToggleLightMode,
                )
                TopPillButton(
                    text = "Dim",
                    active = state.dimScreen,
                    dotColor = Color(0xFFF59E0B),
                    palette = palette,
                    onClick = onToggleDimScreen,
                )
                TopPillButton(
                    text = if (state.portraitMode) "Dọc" else "Ngang",
                    active = state.portraitMode,
                    palette = palette,
                    onClick = onTogglePortraitMode,
                )
            }
        }
    }
}

@Composable
private fun TabPill(
    title: String,
    selected: Boolean,
    palette: MonitorPalette,
    onClick: () -> Unit,
) {
    Box(
        modifier = Modifier
            .fillMaxHeight()
            .clip(RoundedCornerShape(6.dp))
            .background(if (selected) palette.tabActiveBg else Color.Transparent)
            .clickable(onClick = onClick)
            .padding(horizontal = 12.dp),
        contentAlignment = Alignment.Center,
    ) {
        Text(
            text = title,
            fontSize = 11.sp,
            fontWeight = FontWeight.SemiBold,
            color = if (selected) palette.tabActiveFg else palette.textMuted,
            maxLines = 1,
        )
    }
}

@Composable
private fun ConnectionBadge(
    status: ConnectionStatus,
    demoMode: Boolean,
    compact: Boolean,
    palette: MonitorPalette,
) {
    val (dotColor, label) = when {
        status is ConnectionStatus.Live -> palette.green to if (compact) "Live" else status.senderIp
        status is ConnectionStatus.Stale -> palette.yellow to if (compact) "${status.secondsOffline}s" else "Chờ ${status.secondsOffline}s"
        demoMode -> Color(0xFF38BDF8) to "Demo"
        else -> palette.textMuted to if (compact) ":$DEFAULT_UDP_PORT" else "UDP :$DEFAULT_UDP_PORT"
    }

    Row(
        modifier = Modifier
            .height(30.dp)
            .clip(RoundedCornerShape(8.dp))
            .background(palette.bgCard)
            .border(1.dp, palette.border, RoundedCornerShape(8.dp))
            .padding(horizontal = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(5.dp),
    ) {
        Box(
            modifier = Modifier
                .size(6.dp)
                .clip(CircleShape)
                .background(dotColor),
        )
        Text(
            text = label,
            fontSize = 11.sp,
            fontWeight = FontWeight.Medium,
            fontFamily = FontFamily.Monospace,
            color = palette.textMuted,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
    }
}

@Composable
private fun SystemDashboard(
    payload: TelemetryPayload,
    palette: MonitorPalette,
) {
    BoxWithConstraints(modifier = Modifier.fillMaxSize()) {
        val isLandscape = maxWidth >= maxHeight
        if (isLandscape) {
            Row(
                modifier = Modifier.fillMaxSize(),
                horizontalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                CpuCard(
                    payload = payload,
                    palette = palette,
                    modifier = Modifier
                        .weight(1f)
                        .fillMaxHeight(),
                )
                GpuCard(
                    payload = payload,
                    palette = palette,
                    compactBoxes = false,
                    modifier = Modifier
                        .weight(1f)
                        .fillMaxHeight(),
                )
                Column(
                    modifier = Modifier
                        .weight(1.08f)
                        .fillMaxHeight(),
                    verticalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    MemoryCard(
                        title = "System RAM",
                        usedText = payload.ramUsedText,
                        totalText = payload.ramTotalText,
                        pct = payload.ramPct,
                        palette = palette,
                        modifier = Modifier
                            .weight(1f)
                            .fillMaxWidth(),
                    )
                    MemoryCard(
                        title = "GPU VRAM",
                        usedText = payload.vramUsedText,
                        totalText = payload.vramTotalText,
                        pct = payload.vramPct,
                        palette = palette,
                        modifier = Modifier
                            .weight(1f)
                            .fillMaxWidth(),
                    )
                    NetworkCard(
                        downText = payload.netDownText,
                        upText = payload.netUpText,
                        palette = palette,
                        modifier = Modifier
                            .weight(0.88f)
                            .fillMaxWidth(),
                    )
                }
            }
        } else {
            Column(
                modifier = Modifier
                    .fillMaxSize()
                    .verticalScroll(rememberScrollState()),
                verticalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .height(220.dp),
                    horizontalArrangement = Arrangement.spacedBy(10.dp),
                ) {
                    CpuCard(
                        payload = payload,
                        palette = palette,
                        modifier = Modifier
                            .weight(1f)
                            .fillMaxHeight(),
                    )
                    GpuCard(
                        payload = payload,
                        palette = palette,
                        compactBoxes = true,
                        modifier = Modifier
                            .weight(1f)
                            .fillMaxHeight(),
                    )
                }
                MemoryCard(
                    title = "System RAM",
                    usedText = payload.ramUsedText,
                    totalText = payload.ramTotalText,
                    pct = payload.ramPct,
                    palette = palette,
                    modifier = Modifier
                        .fillMaxWidth()
                        .height(104.dp),
                )
                MemoryCard(
                    title = "GPU VRAM",
                    usedText = payload.vramUsedText,
                    totalText = payload.vramTotalText,
                    pct = payload.vramPct,
                    palette = palette,
                    modifier = Modifier
                        .fillMaxWidth()
                        .height(104.dp),
                )
                NetworkCard(
                    downText = payload.netDownText,
                    upText = payload.netUpText,
                    palette = palette,
                    modifier = Modifier
                        .fillMaxWidth()
                        .height(92.dp),
                )
            }
        }
    }
}

@Composable
private fun CpuCard(
    payload: TelemetryPayload,
    palette: MonitorPalette,
    modifier: Modifier = Modifier,
) {
    val cpuLoad = payload.clampedCpuLoad
    val cpuColor = loadColor(cpuLoad, palette)

    Column(
        modifier = modifier
            .clip(RoundedCornerShape(13.dp))
            .background(palette.bgCard)
            .border(1.dp, palette.border, RoundedCornerShape(13.dp))
            .padding(12.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Text(
            text = "CPU",
            fontSize = 14.sp,
            fontWeight = FontWeight.Bold,
            color = palette.cpuTitle,
        )

        ArcGauge(
            pct = cpuLoad,
            arcColor = cpuColor,
            palette = palette,
            modifier = Modifier
                .weight(1f)
                .fillMaxWidth(),
        )

        SubMetricBox(
            label = "Clock",
            value = payload.cpuClockText,
            unit = "GHz",
            palette = palette,
            valueSize = 17.sp,
            modifier = Modifier
                .fillMaxWidth()
                .height(46.dp),
        )
    }
}

@Composable
private fun GpuCard(
    payload: TelemetryPayload,
    palette: MonitorPalette,
    compactBoxes: Boolean,
    modifier: Modifier = Modifier,
) {
    val gpuLoad = payload.clampedGpuLoad
    val gpuColor = loadColor(gpuLoad, palette)
    val tempColor = if (payload.gpuTemp >= 0) {
        gpuTempColor(payload.gpuTemp, palette)
    } else {
        palette.textMuted
    }
    val subTextSize = if (compactBoxes) 13.sp else 15.sp

    Column(
        modifier = modifier
            .clip(RoundedCornerShape(13.dp))
            .background(palette.bgCard)
            .border(1.dp, palette.border, RoundedCornerShape(13.dp))
            .padding(12.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Text(
            text = "GPU",
            fontSize = 14.sp,
            fontWeight = FontWeight.Bold,
            color = palette.gpuTitle,
        )

        ArcGauge(
            pct = gpuLoad,
            arcColor = gpuColor,
            palette = palette,
            modifier = Modifier
                .weight(1f)
                .fillMaxWidth(),
        )

        Row(
            modifier = Modifier
                .fillMaxWidth()
                .height(46.dp),
            horizontalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            SubMetricBox(
                label = "Temp",
                value = payload.gpuTempText,
                unit = if (payload.gpuTemp >= 0 && !compactBoxes) "°C" else "",
                valueColor = tempColor,
                valueSize = subTextSize,
                palette = palette,
                modifier = Modifier
                    .weight(1f)
                    .fillMaxHeight(),
            )
            SubMetricBox(
                label = "Power",
                value = payload.gpuPowerText,
                unit = if (payload.gpuPowerW >= 0 && !compactBoxes) "W" else "",
                valueColor = if (payload.gpuPowerW >= 0) palette.textPrimary else palette.textMuted,
                valueSize = subTextSize,
                palette = palette,
                modifier = Modifier
                    .weight(1f)
                    .fillMaxHeight(),
            )
            SubMetricBox(
                label = "MHz",
                value = payload.gpuClockText,
                valueColor = if (payload.gpuClockMhz >= 0) palette.textPrimary else palette.textMuted,
                valueSize = subTextSize,
                palette = palette,
                modifier = Modifier
                    .weight(1f)
                    .fillMaxHeight(),
            )
        }
    }
}

@Composable
private fun MemoryCard(
    title: String,
    usedText: String,
    totalText: String,
    pct: Int,
    palette: MonitorPalette,
    modifier: Modifier = Modifier,
) {
    val barColor = loadColor(pct, palette)

    Column(
        modifier = modifier
            .clip(RoundedCornerShape(13.dp))
            .background(palette.bgCard)
            .border(1.dp, palette.border, RoundedCornerShape(13.dp))
            .padding(horizontal = 12.dp, vertical = 9.dp),
        verticalArrangement = Arrangement.SpaceBetween,
    ) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                text = title,
                fontSize = 12.sp,
                fontWeight = FontWeight.SemiBold,
                color = barColor,
            )
            Text(
                text = "$pct%",
                fontSize = 13.sp,
                fontWeight = FontWeight.Bold,
                fontFamily = FontFamily.Monospace,
                color = barColor,
            )
        }

        Row(verticalAlignment = Alignment.Bottom) {
            Text(
                text = usedText,
                fontSize = 21.sp,
                fontWeight = FontWeight.Bold,
                fontFamily = FontFamily.Monospace,
                color = palette.textPrimary,
            )
            Spacer(modifier = Modifier.width(5.dp))
            Text(
                text = "/ $totalText GB",
                fontSize = 11.sp,
                fontWeight = FontWeight.SemiBold,
                color = palette.textMuted,
                modifier = Modifier.padding(bottom = 2.dp),
            )
        }

        MonitorProgressBar(
            pct = pct,
            barColor = barColor,
            trackColor = palette.track,
            height = 7.dp,
        )
    }
}

@Composable
private fun NetworkCard(
    downText: String,
    upText: String,
    palette: MonitorPalette,
    modifier: Modifier = Modifier,
) {
    Row(
        modifier = modifier
            .clip(RoundedCornerShape(13.dp))
            .background(palette.bgCard)
            .border(1.dp, palette.border, RoundedCornerShape(13.dp))
            .padding(horizontal = 12.dp, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.SpaceAround,
    ) {
        Column(
            modifier = Modifier.weight(1f),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.Center,
        ) {
            Text(
                text = "↓ Down Mbps",
                fontSize = 10.sp,
                fontWeight = FontWeight.SemiBold,
                color = palette.textMuted,
                maxLines = 1,
            )
            Spacer(modifier = Modifier.height(2.dp))
            Text(
                text = downText,
                fontSize = 20.sp,
                fontWeight = FontWeight.Bold,
                fontFamily = FontFamily.Monospace,
                color = palette.netDown,
                maxLines = 1,
            )
        }

        Column(
            modifier = Modifier.weight(1f),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.Center,
        ) {
            Text(
                text = "↑ Up Mbps",
                fontSize = 10.sp,
                fontWeight = FontWeight.SemiBold,
                color = palette.textMuted,
                maxLines = 1,
            )
            Spacer(modifier = Modifier.height(2.dp))
            Text(
                text = upText,
                fontSize = 20.sp,
                fontWeight = FontWeight.Bold,
                fontFamily = FontFamily.Monospace,
                color = palette.netUp,
                maxLines = 1,
            )
        }
    }
}

@Composable
private fun StorageDashboard(
    disks: List<DiskTelemetry>,
    palette: MonitorPalette,
) {
    if (disks.isEmpty()) {
        Box(
            modifier = Modifier
                .fillMaxSize()
                .clip(RoundedCornerShape(13.dp))
                .background(palette.bgCard)
                .border(1.dp, palette.border, RoundedCornerShape(13.dp)),
            contentAlignment = Alignment.Center,
        ) {
            Text(
                text = "Đang chờ dữ liệu ổ cứng từ PC...",
                fontSize = 13.sp,
                fontWeight = FontWeight.SemiBold,
                color = palette.textMuted,
            )
        }
        return
    }

    BoxWithConstraints(modifier = Modifier.fillMaxSize()) {
        val isLandscape = maxWidth >= maxHeight
        if (isLandscape) {
            if (disks.size <= 3) {
                Row(
                    modifier = Modifier.fillMaxSize(),
                    horizontalArrangement = Arrangement.spacedBy(10.dp),
                ) {
                    disks.forEach { disk ->
                        DiskCard(
                            disk = disk,
                            palette = palette,
                            modifier = Modifier
                                .weight(1f)
                                .fillMaxHeight(),
                        )
                    }
                }
            } else {
                LazyRow(
                    modifier = Modifier.fillMaxSize(),
                    horizontalArrangement = Arrangement.spacedBy(10.dp),
                ) {
                    items(disks, key = { it.index }) { disk ->
                        DiskCard(
                            disk = disk,
                            palette = palette,
                            modifier = Modifier
                                .width(220.dp)
                                .fillMaxHeight(),
                        )
                    }
                }
            }
        } else {
            LazyColumn(
                modifier = Modifier.fillMaxSize(),
                verticalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                items(disks, key = { it.index }) { disk ->
                    DiskCard(
                        disk = disk,
                        palette = palette,
                        modifier = Modifier
                            .fillMaxWidth()
                            .height(240.dp),
                    )
                }
            }
        }
    }
}

@Composable
private fun DiskCard(
    disk: DiskTelemetry,
    palette: MonitorPalette,
    modifier: Modifier = Modifier,
) {
    val healthCol = smartHealthColor(disk.healthPct, palette)
    val usedCol = diskUsedColor(disk.usedPct, palette)

    Column(
        modifier = modifier
            .clip(RoundedCornerShape(13.dp))
            .background(palette.bgCard)
            .border(1.dp, palette.border, RoundedCornerShape(13.dp))
            .padding(12.dp),
        verticalArrangement = Arrangement.SpaceBetween,
    ) {
        // Top: Drive letters + Bus badge
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                text = disk.letters,
                fontSize = 18.sp,
                fontWeight = FontWeight.Bold,
                color = palette.textPrimary,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            Box(
                modifier = Modifier
                    .clip(RoundedCornerShape(7.dp))
                    .background(palette.bgSub)
                    .padding(horizontal = 9.dp, vertical = 3.dp),
            ) {
                Text(
                    text = disk.bus,
                    fontSize = 11.sp,
                    fontWeight = FontWeight.SemiBold,
                    color = palette.textMuted,
                    maxLines = 1,
                )
            }
        }

        // Middle: S.M.A.R.T. Health + Read / Write MB/s
        Column(
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(8.dp),
            modifier = Modifier.fillMaxWidth(),
        ) {
            Column(horizontalAlignment = Alignment.CenterHorizontally) {
                Row(verticalAlignment = Alignment.Bottom) {
                    Text(
                        text = disk.healthPct.toString(),
                        fontSize = 36.sp,
                        fontWeight = FontWeight.Bold,
                        fontFamily = FontFamily.Monospace,
                        color = healthCol,
                        lineHeight = 36.sp,
                    )
                    Spacer(modifier = Modifier.width(2.dp))
                    Text(
                        text = "%",
                        fontSize = 18.sp,
                        fontWeight = FontWeight.Bold,
                        color = healthCol,
                        modifier = Modifier.padding(bottom = 3.dp),
                    )
                }
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(
                        text = "• ${disk.healthStatus}",
                        fontSize = 11.sp,
                        fontWeight = FontWeight.SemiBold,
                        color = healthCol,
                    )
                    Text(
                        text = " · S.M.A.R.T. health",
                        fontSize = 11.sp,
                        color = palette.textMuted,
                    )
                }
            }

            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .height(48.dp),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                SubMetricBox(
                    label = "Read MB/s",
                    value = disk.readText,
                    valueColor = palette.read,
                    valueSize = 16.sp,
                    palette = palette,
                    modifier = Modifier
                        .weight(1f)
                        .fillMaxHeight(),
                )
                SubMetricBox(
                    label = "Write MB/s",
                    value = disk.writeText,
                    valueColor = palette.write,
                    valueSize = 16.sp,
                    palette = palette,
                    modifier = Modifier
                        .weight(1f)
                        .fillMaxHeight(),
                )
            }
        }

        // Bottom: Free GB + Progress bar + Used summary
        Column(verticalArrangement = Arrangement.spacedBy(5.dp)) {
            Row(verticalAlignment = Alignment.Bottom) {
                Text(
                    text = disk.freeGb.toString(),
                    fontSize = 18.sp,
                    fontWeight = FontWeight.Bold,
                    fontFamily = FontFamily.Monospace,
                    color = palette.textPrimary,
                )
                Spacer(modifier = Modifier.width(4.dp))
                Text(
                    text = "GB free",
                    fontSize = 11.sp,
                    fontWeight = FontWeight.SemiBold,
                    color = palette.textMuted,
                    modifier = Modifier.padding(bottom = 1.dp),
                )
            }

            MonitorProgressBar(
                pct = disk.usedPct,
                barColor = usedCol,
                trackColor = palette.track,
                height = 7.dp,
            )

            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
            ) {
                Text(
                    text = disk.usedSummaryText,
                    fontSize = 11.sp,
                    color = palette.textMuted,
                    maxLines = 1,
                )
                Text(
                    text = "${disk.usedPct}%",
                    fontSize = 11.sp,
                    fontWeight = FontWeight.Bold,
                    fontFamily = FontFamily.Monospace,
                    color = usedCol,
                    maxLines = 1,
                )
            }
        }
    }
}

@Composable
private fun WaitingForPcCard(
    localIp: String?,
    palette: MonitorPalette,
    onEnableDemo: () -> Unit,
    onRefreshIp: () -> Unit,
) {
    Column(
        modifier = Modifier
            .fillMaxSize()
            .clip(RoundedCornerShape(14.dp))
            .background(palette.bgCard)
            .border(1.dp, palette.border, RoundedCornerShape(14.dp))
            .padding(18.dp),
        verticalArrangement = Arrangement.Center,
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Text(
            text = "Đang chờ dữ liệu từ PC (UDP Broadcast :$DEFAULT_UDP_PORT)",
            fontSize = 16.sp,
            fontWeight = FontWeight.Bold,
            color = palette.cpuTitle,
        )
        Spacer(modifier = Modifier.height(6.dp))
        Text(
            text = if (localIp != null) {
                "IP Redmi 7A hiện tại: $localIp"
            } else {
                "Chưa thấy IP mạng LAN — hãy bật Wi-Fi hoặc USB Tethering"
            },
            fontSize = 12.sp,
            fontFamily = FontFamily.Monospace,
            color = palette.textPrimary,
        )
        Spacer(modifier = Modifier.height(10.dp))
        Text(
            text = "1. Trên PC RBW System Monitor, bật \"UDP: On\" (phát mỗi 0.5s).\n" +
                "2. Đảm bảo PC và Redmi 7A chung mạng Wi-Fi LAN (hoặc nối cáp USB Tethering).\n" +
                "3. Nếu Windows Firewall hỏi, cho phép rbw-system.exe truy cập mạng Private.",
            fontSize = 12.sp,
            color = palette.textMuted,
            lineHeight = 18.sp,
        )
        Spacer(modifier = Modifier.height(14.dp))
        Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            Box(
                modifier = Modifier
                    .clip(RoundedCornerShape(9.dp))
                    .background(palette.tabActiveBg)
                    .clickable(onClick = onEnableDemo)
                    .padding(horizontal = 14.dp, vertical = 8.dp),
            ) {
                Text(
                    text = "Xem thử giao diện (Demo)",
                    fontSize = 12.sp,
                    fontWeight = FontWeight.SemiBold,
                    color = palette.tabActiveFg,
                )
            }

            Box(
                modifier = Modifier
                    .clip(RoundedCornerShape(9.dp))
                    .background(palette.bgSub)
                    .border(1.dp, palette.border, RoundedCornerShape(9.dp))
                    .clickable(onClick = onRefreshIp)
                    .padding(horizontal = 14.dp, vertical = 8.dp),
            ) {
                Text(
                    text = "Làm mới IP",
                    fontSize = 12.sp,
                    fontWeight = FontWeight.SemiBold,
                    color = palette.textPrimary,
                )
            }
        }
    }
}

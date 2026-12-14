package com.rbwsystem.monitor.ui

import androidx.compose.foundation.Canvas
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
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.min
import androidx.compose.ui.unit.sp
import com.rbwsystem.monitor.theme.MonitorPalette

/**
 * 270-degree circular arc gauge matching `ArcGauge` in `ui/app.slint`.
 * Automatically scales to fit available width/height so Redmi 7A 720×360dp never clips.
 */
@Composable
fun ArcGauge(
    pct: Int,
    arcColor: Color,
    palette: MonitorPalette,
    modifier: Modifier = Modifier,
) {
    val clamped = pct.coerceIn(0, 100)

    BoxWithConstraints(
        modifier = modifier,
        contentAlignment = Alignment.Center,
    ) {
        val diameter = min(maxWidth, maxHeight).coerceAtLeast(88.dp)
        val strokeDp = (diameter.value * 0.115f).coerceIn(8f, 16f).dp
        val valueFontSize = (diameter.value * 0.25f).coerceIn(22f, 44f).sp
        val pctFontSize = (diameter.value * 0.125f).coerceIn(12f, 22f).sp
        val labelFontSize = (diameter.value * 0.082f).coerceIn(10f, 13f).sp

        Box(
            modifier = Modifier.size(diameter),
            contentAlignment = Alignment.Center,
        ) {
            Canvas(modifier = Modifier.fillMaxSize()) {
                val strokePx = strokeDp.toPx()
                val pad = strokePx / 2f + 2f
                val arcSize = Size(
                    width = (size.width - pad * 2f).coerceAtLeast(1f),
                    height = (size.height - pad * 2f).coerceAtLeast(1f),
                )
                val topLeft = Offset(pad, pad)

                drawArc(
                    color = palette.track,
                    startAngle = 135f,
                    sweepAngle = 270f,
                    useCenter = false,
                    topLeft = topLeft,
                    size = arcSize,
                    style = Stroke(width = strokePx, cap = StrokeCap.Round),
                )

                if (clamped > 0) {
                    val sweep = (clamped * 2.7f).coerceAtLeast(2.7f)
                    drawArc(
                        color = arcColor,
                        startAngle = 135f,
                        sweepAngle = sweep,
                        useCenter = false,
                        topLeft = topLeft,
                        size = arcSize,
                        style = Stroke(width = strokePx, cap = StrokeCap.Round),
                    )
                }
            }

            Column(
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.Center,
            ) {
                Row(verticalAlignment = Alignment.Bottom) {
                    Text(
                        text = clamped.toString(),
                        fontSize = valueFontSize,
                        fontWeight = FontWeight.Bold,
                        fontFamily = FontFamily.Monospace,
                        color = arcColor,
                        lineHeight = valueFontSize,
                        maxLines = 1,
                    )
                    Spacer(modifier = Modifier.width(1.dp))
                    Text(
                        text = "%",
                        fontSize = pctFontSize,
                        fontWeight = FontWeight.Bold,
                        color = arcColor,
                        modifier = Modifier.padding(bottom = 4.dp),
                        maxLines = 1,
                    )
                }
                Text(
                    text = "Load",
                    fontSize = labelFontSize,
                    fontWeight = FontWeight.SemiBold,
                    color = palette.textMuted,
                    maxLines = 1,
                )
            }
        }
    }
}

@Composable
fun MonitorProgressBar(
    pct: Int,
    barColor: Color,
    trackColor: Color,
    modifier: Modifier = Modifier,
    height: Dp = 8.dp,
) {
    val fraction = (pct.coerceIn(0, 100) / 100f)
    Box(
        modifier = modifier
            .fillMaxWidth()
            .height(height)
            .clip(RoundedCornerShape(height / 2))
            .background(trackColor),
    ) {
        if (fraction > 0f) {
            Box(
                modifier = Modifier
                    .fillMaxWidth(fraction)
                    .fillMaxHeight()
                    .clip(RoundedCornerShape(height / 2))
                    .background(barColor),
            )
        }
    }
}

@Composable
fun TopPillButton(
    text: String,
    active: Boolean,
    palette: MonitorPalette,
    modifier: Modifier = Modifier,
    dotColor: Color? = null,
    onClick: () -> Unit,
) {
    val shape = RoundedCornerShape(8.dp)
    Row(
        modifier = modifier
            .height(30.dp)
            .clip(shape)
            .background(if (active) palette.bgSub else palette.bgCard)
            .border(
                width = 1.dp,
                color = if (active) palette.textMuted else palette.border,
                shape = shape,
            )
            .clickable(onClick = onClick)
            .padding(horizontal = 9.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(5.dp),
    ) {
        if (dotColor != null) {
            Box(
                modifier = Modifier
                    .size(6.dp)
                    .clip(CircleShape)
                    .background(if (active) dotColor else Color(0xFF64748B)),
            )
        }
        Text(
            text = text,
            fontSize = 11.sp,
            fontWeight = FontWeight.SemiBold,
            color = if (active) palette.textPrimary else palette.textMuted,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
    }
}

@Composable
fun SubMetricBox(
    label: String,
    value: String,
    palette: MonitorPalette,
    modifier: Modifier = Modifier,
    unit: String = "",
    valueColor: Color = palette.textPrimary,
    valueSize: TextUnit = 16.sp,
) {
    Column(
        modifier = modifier
            .clip(RoundedCornerShape(9.dp))
            .background(palette.bgSub)
            .padding(horizontal = 6.dp, vertical = 5.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.Center,
    ) {
        Text(
            text = label,
            fontSize = 10.sp,
            fontWeight = FontWeight.SemiBold,
            color = palette.textMuted,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
        Spacer(modifier = Modifier.height(1.dp))
        Row(
            verticalAlignment = Alignment.Bottom,
            horizontalArrangement = Arrangement.Center,
        ) {
            Text(
                text = value,
                fontSize = valueSize,
                fontWeight = FontWeight.Bold,
                fontFamily = FontFamily.Monospace,
                color = valueColor,
                maxLines = 1,
            )
            if (unit.isNotEmpty()) {
                Spacer(modifier = Modifier.width(2.dp))
                Text(
                    text = unit,
                    fontSize = 10.sp,
                    fontWeight = FontWeight.SemiBold,
                    color = if (valueColor == palette.textPrimary) palette.textMuted else valueColor,
                    modifier = Modifier.padding(bottom = 1.dp),
                    maxLines = 1,
                )
            }
        }
    }
}

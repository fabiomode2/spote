package dev.spote.app.ui.components

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.spring
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.draggable
import androidx.compose.foundation.gestures.rememberDraggableState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Pause
import androidx.compose.material.icons.rounded.PlayArrow
import androidx.compose.material.icons.rounded.SkipNext
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.spote.app.model.PlayerState
import dev.spote.app.ui.theme.LocalSpoteColors
import kotlinx.coroutines.launch
import kotlin.math.roundToInt

/**
 * Reproductor flotante.
 *
 * Es una tarjeta elevada, teñida por la pista y con gestos: arrastrar en
 * horizontal hacia los lados salta de canción (con banda elástica y muelle de
 * vuelta) y arrastrar hacia arriba abre el "now playing".
 *
 * [progressProvider] existe para que el avance se lea dentro de `drawBehind`:
 * sin `progressProvider` se usa la fracción del estado, con él se puede pasar
 * `{ controller.progress() }` y el tick de progreso solo repinta la barra.
 */
@Composable
fun MiniPlayer(
    player: PlayerState,
    onExpand: () -> Unit,
    onTogglePlay: () -> Unit,
    onNext: () -> Unit,
    modifier: Modifier = Modifier,
    onPrevious: () -> Unit = {},
    progressProvider: (() -> Float)? = null,
) {
    val track = player.track ?: return
    val colors = LocalSpoteColors.current
    val shape = remember { RoundedCornerShape(14.dp) }
    val glass = remember(colors.surfaceHigh, colors.accent) {
        lerp(colors.surfaceHigh, colors.accent, 0.12f)
    }
    val rim = Color.White.copy(alpha = 0.09f)
    val trackColor = Color.White.copy(alpha = 0.10f)
    val fallbackFraction = player.progress.fraction
    val density = LocalDensity.current
    val scope = rememberCoroutineScope()
    val offsetX = remember { Animatable(0f) }
    val offsetY = remember { Animatable(0f) }
    val skipThreshold = with(density) { 88.dp.toPx() }
    val expandThreshold = with(density) { 40.dp.toPx() }
    val settle = spring<Float>(dampingRatio = 0.55f, stiffness = Spring.StiffnessMediumLow)
    val subtitle = remember(track.artist, player.playbackSpeed) {
        buildString {
            append(track.artist)
            if (player.playbackSpeed != 1f) append("  ·  ${player.playbackSpeed}×")
        }
    }

    Box(
        modifier = modifier
            .fillMaxWidth()
            .padding(horizontal = 10.dp)
            .padding(bottom = 6.dp)
            .offset {
                IntOffset(
                    x = offsetX.value.roundToInt(),
                    y = offsetY.value.roundToInt(),
                )
            }
            .shadow(elevation = 10.dp, shape = shape, clip = false)
            .clip(shape)
            .background(glass)
            .border(1.dp, rim, shape)
            .clickable(onClick = onExpand)
            .draggable(
                orientation = Orientation.Horizontal,
                state = rememberDraggableState { delta ->
                    scope.launch {
                        val limit = skipThreshold * 1.4f
                        offsetX.snapTo((offsetX.value + delta * 0.55f).coerceIn(-limit, limit))
                    }
                },
                onDragStopped = {
                    val released = offsetX.value
                    if (released <= -skipThreshold) onNext() else if (released >= skipThreshold) onPrevious()
                    offsetX.animateTo(0f, settle)
                },
            )
            .draggable(
                orientation = Orientation.Vertical,
                state = rememberDraggableState { delta ->
                    scope.launch {
                        val limit = expandThreshold * 1.6f
                        offsetY.snapTo((offsetY.value + delta * 0.6f).coerceIn(-limit, 0f))
                    }
                },
                onDragStopped = {
                    if (offsetY.value <= -expandThreshold) onExpand()
                    offsetY.animateTo(0f, settle)
                },
            )
            .drawBehind {
                val inset = 10.dp.toPx()
                val thickness = 2.5.dp.toPx()
                val width = (size.width - inset * 2).coerceAtLeast(0f)
                val fraction = (progressProvider?.invoke() ?: fallbackFraction).coerceIn(0f, 1f)
                val top = size.height - thickness
                val corner = CornerRadius(thickness / 2f)
                drawRoundRect(
                    color = trackColor,
                    topLeft = Offset(inset, top),
                    size = Size(width, thickness),
                    cornerRadius = corner,
                )
                if (fraction > 0f) {
                    drawRoundRect(
                        color = colors.accent,
                        topLeft = Offset(inset, top),
                        size = Size(width * fraction, thickness),
                        cornerRadius = corner,
                    )
                }
            },
    ) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .height(64.dp)
                .padding(start = 9.dp, end = 6.dp, bottom = 3.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            CoverArt(
                cover = track.cover,
                size = 46.dp,
                corner = 9.dp,
                labelSize = 13.sp,
                shadowElevation = 5.dp,
            )
            Column(
                modifier = Modifier.weight(1f),
                verticalArrangement = Arrangement.spacedBy(1.dp),
            ) {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    if (player.isPlaying && !player.isBuffering) {
                        PlayingEqualizerBars(
                            isPlaying = true,
                            color = colors.accent,
                            height = 11.dp,
                            barWidth = 2.dp,
                        )
                    }
                    Text(
                        text = track.title,
                        style = MaterialTheme.typography.titleMedium,
                        color = colors.onBackground,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
                Text(
                    text = subtitle,
                    style = MaterialTheme.typography.bodySmall,
                    color = colors.onSurfaceVariant,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            if (player.isBuffering) {
                CircularProgressIndicator(
                    modifier = Modifier.size(20.dp),
                    color = colors.accent,
                    strokeWidth = 2.dp,
                )
            } else {
                CircleIconButton(
                    icon = if (player.isPlaying) Icons.Rounded.Pause else Icons.Rounded.PlayArrow,
                    contentDescription = if (player.isPlaying) "Pausar" else "Reproducir",
                    onClick = onTogglePlay,
                    size = 38.dp,
                    iconSize = 23.dp,
                    tint = colors.onBackground,
                )
            }
            CircleIconButton(
                icon = Icons.Rounded.SkipNext,
                contentDescription = "Siguiente",
                onClick = onNext,
                size = 36.dp,
                iconSize = 21.dp,
                tint = colors.onBackground,
            )
        }
    }
}

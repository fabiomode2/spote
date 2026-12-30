package dev.spote.app.ui.components

import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.State
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import dev.spote.app.ui.theme.LocalSpoteColors
import dev.spote.app.ui.theme.LocalSpoteUiStyle
import dev.spote.app.ui.theme.SpoteUiStyle
import kotlin.math.PI
import kotlin.math.abs
import kotlin.math.sin

/**
 * Líneas horizontales muy suaves; solo en el nivel Medio.
 *
 * El trazado se construye una vez por tamaño de canvas (`drawWithCache`) en vez
 * de emitir cientos de `drawLine` en cada frame.
 */
@Composable
fun ScanlineOverlay(modifier: Modifier = Modifier) {
    if (LocalSpoteUiStyle.current != SpoteUiStyle.Medium) return
    val color = LocalSpoteColors.current.onBackground.copy(alpha = 0.035f)
    Spacer(
        modifier = modifier.drawWithCache {
            val step = 3.dp.toPx().coerceAtLeast(2f)
            val path = Path()
            var y = 0f
            while (y < size.height) {
                path.moveTo(0f, y)
                path.lineTo(size.width, y)
                y += step
            }
            onDrawBehind {
                drawPath(path = path, color = color, style = Stroke(width = 1f))
            }
        },
    )
}

/**
 * Espectro decorativo con fase continua. Cuando la reproducción está en pausa no
 * se crea ningún `infiniteTransition`: se pintan barras en reposo, así el
 * composable deja de gastar batería a 120fps.
 */
@Composable
fun SpectrumStrip(
    playing: Boolean,
    modifier: Modifier = Modifier,
    bars: Int = 28,
) {
    if (LocalSpoteUiStyle.current != SpoteUiStyle.Medium) return
    val colors = LocalSpoteColors.current
    val phase = if (playing) rememberSpectrumPhase() else null
    val activeColor = colors.accent
    val idleColor = colors.accent.copy(alpha = 0.25f)
    Canvas(modifier = modifier) {
        if (bars <= 0 || size.width <= 0f) return@Canvas
        val current = phase?.value ?: 0f
        val gap = 2.dp.toPx()
        val barWidth = ((size.width - gap * (bars - 1)) / bars).coerceAtLeast(1f)
        val radius = CornerRadius(barWidth / 2f, barWidth / 2f)
        repeat(bars) { index ->
            val wave = if (playing) {
                sin(current * 2f * PI.toFloat() + index * 0.58f) * 0.5f + 0.5f
            } else {
                // Reposo determinista: una silueta baja y quieta.
                0.18f + 0.22f * (sin(index * 0.9f) * 0.5f + 0.5f)
            }
            val barHeight = if (playing) {
                size.height * (0.12f + 0.88f * wave)
            } else {
                size.height * wave
            }
            drawRoundRect(
                color = if (playing) activeColor else idleColor,
                topLeft = Offset(index * (barWidth + gap), size.height - barHeight),
                size = Size(barWidth, barHeight),
                cornerRadius = radius,
            )
        }
    }
}

@Composable
private fun rememberSpectrumPhase(): State<Float> {
    val transition = rememberInfiniteTransition(label = "spectrum")
    return transition.animateFloat(
        initialValue = 0f,
        targetValue = 1f,
        animationSpec = infiniteRepeatable(
            animation = tween(durationMillis = 2200, easing = LinearEasing),
            repeatMode = RepeatMode.Restart,
        ),
        label = "spectrum-phase",
    )
}

/**
 * Barras mini de "sonando", para filas y el MiniPlayer.
 *
 * Con [isPlaying] la fase se lee dentro del `DrawScope`: anima el dibujo sin
 * recomponer el composable. En pausa se queda en una silueta baja, sin
 * transición infinita.
 */
@Composable
fun PlayingEqualizerBars(
    isPlaying: Boolean,
    color: Color,
    modifier: Modifier = Modifier,
    bars: Int = 3,
    barWidth: Dp = 2.dp,
    height: Dp = 13.dp,
) {
    val phase = if (isPlaying) rememberEqualizerPhase() else null
    val gap = 1.5.dp
    Canvas(
        modifier = modifier.size(
            width = barWidth * bars + gap * (bars - 1),
            height = height,
        ),
    ) {
        val current = phase?.value ?: 0f
        val stroke = barWidth.toPx()
        val space = gap.toPx()
        val radius = CornerRadius(stroke / 2f, stroke / 2f)
        repeat(bars) { index ->
            val ratio = if (isPlaying) {
                0.30f + 0.70f * abs(sin(current * 2f * PI.toFloat() + index * 0.9f))
            } else {
                0.22f + 0.08f * index
            }
            val barHeight = (size.height * ratio).coerceAtLeast(stroke)
            drawRoundRect(
                color = color,
                topLeft = Offset(index * (stroke + space), size.height - barHeight),
                size = Size(stroke, barHeight),
                cornerRadius = radius,
            )
        }
    }
}

@Composable
private fun rememberEqualizerPhase(): State<Float> {
    val transition = rememberInfiniteTransition(label = "equalizer")
    return transition.animateFloat(
        initialValue = 0f,
        targetValue = 1f,
        animationSpec = infiniteRepeatable(
            animation = tween(durationMillis = 900, easing = LinearEasing),
            repeatMode = RepeatMode.Restart,
        ),
        label = "equalizer-phase",
    )
}

/** Marco de terminal opcional para tarjetas destacadas. */
@Composable
fun TuiFrame(color: Color, modifier: Modifier = Modifier) {
    if (LocalSpoteUiStyle.current == SpoteUiStyle.Off) return
    Canvas(modifier = modifier) {
        drawRect(
            color = color.copy(alpha = 0.16f),
            style = Stroke(width = 1.dp.toPx()),
        )
    }
}

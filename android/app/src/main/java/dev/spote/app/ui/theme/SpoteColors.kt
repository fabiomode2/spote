package dev.spote.app.ui.theme

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.tween
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.luminance
import dev.spote.app.model.CoverPalette

/**
 * Paleta de la app.
 *
 * [hairline] y [canvasDeep] existen para dar profundidad sin inventar grises en
 * cada componente: el borde fino y el fondo del degradado salen de la paleta
 * activa, así que siguen a la portada cuando el tema es dinámico.
 */
@Immutable
data class SpoteColors(
    val accent: Color,
    val accentInk: Color,
    val background: Color,
    val surface: Color,
    val surfaceHigh: Color,
    val onBackground: Color,
    val onSurfaceVariant: Color,
    val outline: Color,
    val coverStart: Color,
    val coverEnd: Color,
    val success: Color,
    val danger: Color,
    /** Borde de 1dp para tarjetas y cristal. */
    val hairline: Color = outline,
    /** Color del canvas por debajo del degradado ambiental. */
    val canvasDeep: Color = background,
) {
    companion object {
        /**
         * Medianoche: negro azulado, jerarquía por luminancia y lima de acento.
         * Cada nivel sube ~6% de luminancia para que las tarjetas se separen del
         * fondo sin recurrir a bordes duros.
         */
        val Night = SpoteColors(
            accent = Color(0xFFC6F24E),
            accentInk = Color(0xFF0B0F02),
            background = Color(0xFF07080A),
            surface = Color(0xFF101216),
            surfaceHigh = Color(0xFF191C21),
            onBackground = Color(0xFFF5F6F8),
            onSurfaceVariant = Color(0xFF9EA2AD),
            outline = Color(0xFF2B2E36),
            coverStart = Color(0xFF3C4049),
            coverEnd = Color(0xFF14161B),
            success = Color(0xFF63D68B),
            danger = Color(0xFFFF6B6B),
            hairline = Color(0x1FFFFFFF),
            canvasDeep = Color(0xFF040507),
        )

        /**
         * Cálido y editorial, con la portada mandando y un coral de acento.
         * Menos "app de streaming genérica", más fanzine/vinilo de noche.
         */
        val Nocturne = SpoteColors(
            accent = Color(0xFFF18477),
            accentInk = Color(0xFF2A120C),
            background = Color(0xFF130C06),
            surface = Color(0xFF22160D),
            surfaceHigh = Color(0xFF312013),
            onBackground = Color(0xFFF8EEE5),
            onSurfaceVariant = Color(0xFFC2AF9E),
            outline = Color(0xFF3C2A1B),
            coverStart = Color(0xFF4A3020),
            coverEnd = Color(0xFF130C06),
            success = Color(0xFF7FD6B0),
            danger = Color(0xFFFF7A6B),
            hairline = Color(0x1FFFE8D6),
            canvasDeep = Color(0xFF0B0603),
        )
    }
}

/**
 * `compositionLocalOf` y no `staticCompositionLocalOf`: con el tema animado el
 * valor cambia cada frame, y solo deben recomponerse los lectores reales.
 */
val LocalSpoteColors = compositionLocalOf { SpoteColors.Night }

/** Tema de spote con las superficies y acentos de la portada (paleta del core). */
fun SpoteColors.withCoverPalette(palette: CoverPalette): SpoteColors = copy(
    accent = palette.primary,
    accentInk = if (palette.primary.luminance() > 0.55f) Color(0xFF0B0F02) else Color.White,
    background = palette.background,
    surface = palette.surface,
    surfaceHigh = palette.surfaceHigh,
    onBackground = palette.text,
    onSurfaceVariant = palette.muted,
    outline = palette.outline,
    coverStart = palette.primary,
    coverEnd = palette.secondary,
    success = palette.success,
    danger = palette.danger,
    hairline = Color.White.copy(alpha = 0.12f),
    canvasDeep = palette.deep,
)

/**
 * Interpola los colores que cambian con la pista (acento, superficies y
 * portada) durante [durationMillis] para que el cambio de tema no dé un salto
 * seco. El texto no se anima a propósito: parpadea y no aporta nada.
 */
@Composable
fun animateSpoteColors(target: SpoteColors, durationMillis: Int = 500): SpoteColors {
    val spec = tween<Color>(durationMillis)
    val accent by animateColorAsState(
        targetValue = target.accent,
        animationSpec = spec,
        label = "spote-accent",
    )
    val background by animateColorAsState(
        targetValue = target.background,
        animationSpec = spec,
        label = "spote-background",
    )
    val surface by animateColorAsState(
        targetValue = target.surface,
        animationSpec = spec,
        label = "spote-surface",
    )
    val surfaceHigh by animateColorAsState(
        targetValue = target.surfaceHigh,
        animationSpec = spec,
        label = "spote-surface-high",
    )
    val coverStart by animateColorAsState(
        targetValue = target.coverStart,
        animationSpec = spec,
        label = "spote-cover-start",
    )
    val coverEnd by animateColorAsState(
        targetValue = target.coverEnd,
        animationSpec = spec,
        label = "spote-cover-end",
    )
    val canvasDeep by animateColorAsState(
        targetValue = target.canvasDeep,
        animationSpec = spec,
        label = "spote-canvas-deep",
    )
    return target.copy(
        accent = accent,
        background = background,
        surface = surface,
        surfaceHigh = surfaceHigh,
        coverStart = coverStart,
        coverEnd = coverEnd,
        canvasDeep = canvasDeep,
    )
}

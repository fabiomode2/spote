package dev.spote.app.ui.components

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import coil3.compose.AsyncImage
import coil3.request.ImageRequest
import coil3.request.crossfade
import dev.spote.app.model.Cover
import java.io.File

/**
 * Portada cuadrada.
 *
 * Todo lo que se puede recordar entre recomposiciones se recuerda: la forma, el
 * degradado de respaldo y la petición de Coil (con crossfade de 250ms, que es lo
 * que evita el "pop" al cargar sobre la lista). [fillWidth] hace que la portada
 * ocupe el ancho disponible con proporción 1:1, para rejillas de dos columnas.
 */
@Composable
fun CoverArt(
    cover: Cover,
    size: Dp,
    modifier: Modifier = Modifier,
    corner: Dp = 10.dp,
    labelSize: TextUnit = 22.sp,
    shadowElevation: Dp = 0.dp,
    ambientGlow: Boolean = false,
    fillWidth: Boolean = false,
) {
    val context = LocalContext.current
    val shape = remember(corner) { RoundedCornerShape(corner) }
    val gradient = remember(cover.start, cover.end) {
        Brush.linearGradient(colors = listOf(cover.start, cover.end))
    }
    val imageModel = remember(cover.localPath, cover.remoteUrl) {
        cover.localPath?.takeIf { it.isNotBlank() }?.let(::File)
            ?: cover.remoteUrl?.takeIf { it.isNotBlank() }
    }
    val request = remember(imageModel) {
        imageModel?.let { model ->
            ImageRequest.Builder(context)
                .data(model)
                .crossfade(durationMillis = 250)
                .build()
        }
    }
    val elevation = if (ambientGlow) maxOf(shadowElevation, 12.dp) else shadowElevation
    val glow = cover.start.copy(alpha = 0.55f)
    Box(
        modifier = modifier
            .then(
                if (fillWidth) {
                    Modifier
                        .fillMaxWidth()
                        .aspectRatio(1f)
                } else {
                    Modifier.size(size)
                },
            )
            .then(
                if (elevation > 0.dp) {
                    Modifier.shadow(
                        elevation = elevation,
                        shape = shape,
                        clip = false,
                        ambientColor = glow,
                        spotColor = glow,
                    )
                } else {
                    Modifier
                },
            )
            .clip(shape)
            .background(gradient)
            .border(1.dp, Color.White.copy(alpha = 0.08f), shape),
        contentAlignment = Alignment.Center,
    ) {
        if (request != null) {
            AsyncImage(
                model = request,
                contentDescription = null,
                contentScale = ContentScale.Crop,
                modifier = Modifier.fillMaxSize(),
            )
        } else {
            CoverPlaceholder(
                label = cover.label,
                labelSize = labelSize,
                showLabel = fillWidth || size >= 56.dp,
            )
        }
    }
}

/**
 * Portada sin arte: malla diagonal, luz interior suave y monograma con un anillo
 * fino. La idea es que el hueco parezca intencionado y no una letra gigante.
 */
@Composable
private fun CoverPlaceholder(
    label: String,
    labelSize: TextUnit,
    showLabel: Boolean,
) {
    Box(
        modifier = Modifier
            .fillMaxSize()
            .background(
                Brush.linearGradient(
                    colors = listOf(
                        Color.White.copy(alpha = 0.12f),
                        Color.Transparent,
                        Color.Black.copy(alpha = 0.30f),
                    ),
                ),
            ),
        contentAlignment = Alignment.Center,
    ) {
        Box(
            modifier = Modifier
                .fillMaxSize()
                .background(
                    Brush.radialGradient(
                        colors = listOf(
                            Color.White.copy(alpha = 0.08f),
                            Color.Transparent,
                        ),
                    ),
                ),
        )
        if (showLabel) {
            Box(
                modifier = Modifier
                    .fillMaxSize()
                    .drawBehind {
                        drawCircle(
                            color = Color.White.copy(alpha = 0.10f),
                            radius = size.minDimension * 0.30f,
                            style = Stroke(width = 1.dp.toPx()),
                        )
                    },
            )
            val monogram = label.trim().take(1).uppercase()
            if (monogram.isNotEmpty()) {
                Text(
                    text = monogram,
                    color = Color.White.copy(alpha = 0.92f),
                    style = MaterialTheme.typography.headlineMedium.copy(
                        fontWeight = FontWeight.SemiBold,
                        fontSize = labelSize,
                        letterSpacing = (-0.5).sp,
                    ),
                    textAlign = TextAlign.Center,
                    modifier = Modifier.padding(4.dp),
                )
            }
        }
    }
}

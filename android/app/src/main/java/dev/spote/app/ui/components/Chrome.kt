package dev.spote.app.ui.components

import android.graphics.BitmapFactory
import android.util.Base64
import android.util.LruCache
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.ArrowBack
import androidx.compose.material.icons.rounded.ChevronRight
import androidx.compose.material.icons.rounded.CloudOff
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import coil3.compose.AsyncImage
import dev.spote.app.artwork.rememberCoverPalette
import dev.spote.app.model.Cover
import dev.spote.app.ui.theme.LocalSpoteColors
import dev.spote.app.ui.theme.animateSpoteColors
import dev.spote.app.ui.theme.withCoverPalette
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.io.File

/** Navegación global al perfil de un artista, disponible desde cualquier fila. */
val LocalArtistNavigation = staticCompositionLocalOf<((String) -> Unit)?> { null }

/** Navegación global al álbum de una pista, si el catálogo lo conoce. */
val LocalAlbumNavigation = staticCompositionLocalOf<((dev.spote.app.model.Track) -> Unit)?> { null }

/**
 * Fondo ambiental de una pantalla.
 *
 * Tres capas: el canvas profundo de la paleta, un halo radial superior teñido
 * por la portada (la luz del artwork "ilumina" la cabecera) y un velo vertical
 * hacia el fondo que garantiza contraste de texto en la zona baja.
 *
 * Con [animateColors] el cambio de paleta se interpola en 500ms, así que pasar
 * de una pista a otra no da un salto seco de color.
 */
@Composable
fun AppBackground(
    accentStart: Color = LocalSpoteColors.current.coverStart,
    cover: Cover? = null,
    animateColors: Boolean = true,
    content: @Composable BoxScope.() -> Unit,
) {
    val base = LocalSpoteColors.current
    val palette = if (cover != null) rememberCoverPalette(cover) else null
    val target = palette?.let { base.withCoverPalette(it) } ?: base
    val colors = if (animateColors) animateSpoteColors(target) else target
    val bloom = animatedColor(
        value = palette?.primary ?: accentStart,
        enabled = animateColors,
        label = "background-bloom",
    )
    CompositionLocalProvider(LocalSpoteColors provides colors) {
        Box(
            modifier = Modifier
                .fillMaxSize()
                .background(colors.canvasDeep),
        ) {
            Box(
                modifier = Modifier
                    .fillMaxWidth()
                    .fillMaxHeight(0.68f)
                    .align(Alignment.TopCenter)
                    .background(
                        Brush.radialGradient(
                            colors = listOf(
                                bloom.copy(alpha = 0.30f),
                                bloom.copy(alpha = 0.11f),
                                bloom.copy(alpha = 0.03f),
                                Color.Transparent,
                            ),
                        ),
                    ),
            )
            Box(
                modifier = Modifier
                    .fillMaxSize()
                    .background(
                        Brush.verticalGradient(
                            colors = listOf(
                                Color.Transparent,
                                colors.background.copy(alpha = 0.34f),
                                colors.background.copy(alpha = 0.98f),
                            ),
                        ),
                    ),
            )
            content()
        }
    }
}

@Composable
private fun animatedColor(value: Color, enabled: Boolean, label: String): Color =
    if (enabled) {
        animateColorAsState(
            targetValue = value,
            animationSpec = tween(durationMillis = 500),
            label = label,
        ).value
    } else {
        value
    }

/**
 * Barra superior de las pantallas con scroll. El velo translúcido mantiene el
 * título legible sobre el halo de la portada y el botón de volver tiene su
 * propio cristal para que se lea sobre cualquier fondo.
 */
@Composable
fun TopBar(
    title: String? = null,
    onBack: (() -> Unit)? = null,
    modifier: Modifier = Modifier,
    actions: @Composable RowScope.() -> Unit = {},
    translucent: Boolean = true,
) {
    val colors = LocalSpoteColors.current
    Box(
        modifier = modifier
            .fillMaxWidth()
            .statusBarsPadding(),
    ) {
        if (translucent) {
            Box(
                modifier = Modifier
                    .matchParentSize()
                    .background(
                        Brush.verticalGradient(
                            listOf(
                                colors.background.copy(alpha = 0.72f),
                                Color.Transparent,
                            ),
                        ),
                    ),
            )
        }
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .height(56.dp)
                .padding(horizontal = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(4.dp),
        ) {
            if (onBack != null) {
                CircleIconButton(
                    icon = Icons.Rounded.ArrowBack,
                    contentDescription = "Volver",
                    onClick = onBack,
                    size = 40.dp,
                    background = Color.White.copy(alpha = 0.06f),
                )
            }
            if (title != null) {
                Text(
                    text = title,
                    style = MaterialTheme.typography.titleLarge,
                    color = MaterialTheme.colorScheme.onBackground,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.padding(horizontal = 6.dp),
                )
            }
            Spacer(Modifier.weight(1f))
            actions()
        }
    }
}

/**
 * Cabecera común de las pestañas: avatar (abre Ajustes), título y acciones.
 * El avatar vive aquí para que el perfil esté a un toque desde cualquier tab.
 */
@Composable
fun SpoteHeader(
    title: String,
    userName: String,
    avatarUri: String?,
    onOpenSettings: () -> Unit,
    modifier: Modifier = Modifier,
    actions: @Composable RowScope.() -> Unit = {},
    subtitle: String? = null,
) {
    val colors = LocalSpoteColors.current
    Row(
        modifier = modifier
            .fillMaxWidth()
            .statusBarsPadding()
            .padding(horizontal = 20.dp, vertical = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Avatar(
            name = userName.ifBlank { "Tú" },
            size = 40.dp,
            imageUri = avatarUri,
            modifier = Modifier
                .clip(CircleShape)
                .clickable(onClick = onOpenSettings),
        )
        Column(
            modifier = Modifier.weight(1f),
            verticalArrangement = Arrangement.spacedBy(1.dp),
        ) {
            Text(
                text = title,
                style = MaterialTheme.typography.headlineLarge,
                color = MaterialTheme.colorScheme.onBackground,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            if (subtitle != null) {
                Text(
                    text = subtitle,
                    style = MaterialTheme.typography.bodyMedium,
                    color = colors.onSurfaceVariant,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
        actions()
    }
}

@Composable
fun SectionHeader(
    title: String,
    modifier: Modifier = Modifier,
    actionLabel: String? = null,
    onAction: (() -> Unit)? = null,
) {
    val colors = LocalSpoteColors.current
    Row(
        modifier = modifier
            .fillMaxWidth()
            .padding(start = 20.dp, end = 12.dp, top = 16.dp, bottom = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Text(
            text = title,
            style = MaterialTheme.typography.headlineSmall,
            color = MaterialTheme.colorScheme.onBackground,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.weight(1f),
        )
        if (actionLabel != null && onAction != null) {
            Row(
                modifier = Modifier
                    .clip(RoundedCornerShape(50))
                    .clickable(onClick = onAction)
                    .padding(start = 10.dp, end = 6.dp, top = 5.dp, bottom = 5.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(2.dp),
            ) {
                Text(
                    text = actionLabel,
                    style = MaterialTheme.typography.labelLarge,
                    color = colors.accent,
                    maxLines = 1,
                )
                Icon(
                    imageVector = Icons.Rounded.ChevronRight,
                    contentDescription = null,
                    tint = colors.accent,
                    modifier = Modifier.size(14.dp),
                )
            }
        }
    }
}

@Composable
fun SpoteChip(
    text: String,
    selected: Boolean,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = LocalSpoteColors.current
    val shape = RoundedCornerShape(50)
    val container by animateColorAsState(
        targetValue = if (selected) colors.accent else colors.surfaceHigh,
        animationSpec = tween(durationMillis = 220),
        label = "chip-container",
    )
    val content by animateColorAsState(
        targetValue = if (selected) colors.accentInk else colors.onBackground,
        animationSpec = tween(durationMillis = 220),
        label = "chip-content",
    )
    val rim by animateColorAsState(
        targetValue = if (selected) Color.Transparent else Color.White.copy(alpha = 0.10f),
        animationSpec = tween(durationMillis = 220),
        label = "chip-rim",
    )
    Box(
        modifier = modifier
            .clip(shape)
            .background(container)
            .border(1.dp, rim, shape)
            .clickable(onClick = onClick)
            .padding(horizontal = 15.dp, vertical = 9.dp),
        contentAlignment = Alignment.Center,
    ) {
        Text(
            text = text,
            style = MaterialTheme.typography.labelLarge,
            color = content,
            maxLines = 1,
        )
    }
}

@Composable
fun FilterChips(
    labels: List<String>,
    selected: String,
    onSelect: (String) -> Unit,
    modifier: Modifier = Modifier,
) {
    Row(
        modifier = modifier
            .fillMaxWidth()
            .horizontalScroll(rememberScrollState())
            .padding(horizontal = 20.dp),
        horizontalArrangement = Arrangement.spacedBy(7.dp),
    ) {
        labels.forEach { label ->
            SpoteChip(
                text = label,
                selected = label == selected,
                onClick = { onSelect(label) },
            )
        }
    }
}

/** Cache de avatares decodificados: mismo base64 devuelve el mismo bitmap. */
private val avatarCache = LruCache<Int, ImageBitmap>(24)

/**
 * Decodifica el avatar en `Dispatchers.Default` y lo cachea. Antes se decodificaba
 * un base64 dentro de `remember`, es decir en el hilo principal en cada cambio.
 */
@Composable
private fun rememberAvatarBitmap(imageUri: String?): ImageBitmap? {
    val raw = imageUri?.takeIf { it.startsWith("data:image/") } ?: return null
    val key = remember(raw) { raw.hashCode() }
    avatarCache.get(key)?.let { return it }
    val bitmap by produceState<ImageBitmap?>(initialValue = null, key1 = key) {
        val decoded = withContext(Dispatchers.Default) {
            runCatching {
                val bytes = Base64.decode(raw.substringAfter(','), Base64.DEFAULT)
                BitmapFactory.decodeByteArray(bytes, 0, bytes.size)?.asImageBitmap()
            }.getOrNull()
        }
        if (decoded != null) avatarCache.put(key, decoded)
        value = decoded
    }
    return bitmap
}

@Composable
fun Avatar(
    name: String,
    size: Dp = 34.dp,
    modifier: Modifier = Modifier,
    imageUri: String? = null,
) {
    val colors = LocalSpoteColors.current
    val bitmap = rememberAvatarBitmap(imageUri)
    val monogramStyle = when {
        size >= 72.dp -> MaterialTheme.typography.headlineLarge
        size >= 48.dp -> MaterialTheme.typography.titleLarge
        else -> MaterialTheme.typography.labelLarge
    }
    Box(
        modifier = modifier
            .size(size)
            .clip(CircleShape)
            .background(
                Brush.linearGradient(
                    listOf(colors.accent.copy(alpha = 0.85f), colors.surfaceHigh),
                ),
            )
            .border(1.dp, Color.White.copy(alpha = 0.12f), CircleShape),
        contentAlignment = Alignment.Center,
    ) {
        Text(
            text = name.trim().take(1).uppercase(),
            style = monogramStyle.copy(fontWeight = FontWeight.Bold),
            color = colors.accentInk,
        )
        when {
            bitmap != null -> Image(
                bitmap = bitmap,
                contentDescription = null,
                contentScale = ContentScale.Crop,
                modifier = Modifier.matchParentSize(),
            )

            !imageUri.isNullOrBlank() -> AsyncImage(
                model = if (imageUri.startsWith("/")) File(imageUri) else imageUri,
                contentDescription = null,
                contentScale = ContentScale.Crop,
                modifier = Modifier.matchParentSize(),
            )
        }
    }
}

/** Punto "en directo": el halo late para distinguir una sala viva de un badge fijo. */
@Composable
fun LiveDot(modifier: Modifier = Modifier, pulse: Boolean = true) {
    val color = LocalSpoteColors.current.success
    val halo = if (pulse) {
        val transition = rememberInfiniteTransition(label = "live-dot")
        val value by transition.animateFloat(
            initialValue = 0.42f,
            targetValue = 0.06f,
            animationSpec = infiniteRepeatable(
                animation = tween(durationMillis = 1400, easing = FastOutSlowInEasing),
                repeatMode = RepeatMode.Reverse,
            ),
            label = "live-dot-halo",
        )
        value
    } else {
        0f
    }
    Box(
        modifier = modifier.size(10.dp),
        contentAlignment = Alignment.Center,
    ) {
        Box(
            modifier = Modifier
                .size(10.dp)
                .alpha(halo)
                .clip(CircleShape)
                .background(color),
        )
        Box(
            modifier = Modifier
                .size(6.dp)
                .clip(CircleShape)
                .background(color),
        )
    }
}

@Composable
fun SettingsRow(
    title: String,
    modifier: Modifier = Modifier,
    subtitle: String? = null,
    icon: ImageVector? = null,
    onClick: (() -> Unit)? = null,
    trailing: @Composable (() -> Unit)? = null,
) {
    Row(
        modifier = modifier
            .fillMaxWidth()
            .then(
                if (onClick != null) {
                    Modifier.clickable(onClick = onClick)
                } else {
                    Modifier
                },
            )
            .padding(horizontal = 20.dp, vertical = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        if (icon != null) {
            Box(
                modifier = Modifier
                    .size(36.dp)
                    .clip(RoundedCornerShape(10.dp))
                    .background(LocalSpoteColors.current.surfaceHigh)
                    .border(
                        1.dp,
                        Color.White.copy(alpha = 0.06f),
                        RoundedCornerShape(10.dp),
                    ),
                contentAlignment = Alignment.Center,
            ) {
                Icon(
                    imageVector = icon,
                    contentDescription = null,
                    tint = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.size(19.dp),
                )
            }
        }
        Column(modifier = Modifier.weight(1f)) {
            Text(
                text = title,
                style = MaterialTheme.typography.titleMedium,
                color = MaterialTheme.colorScheme.onBackground,
            )
            if (subtitle != null) {
                Text(
                    text = subtitle,
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
        if (trailing != null) {
            trailing()
        } else if (onClick != null) {
            Icon(
                imageVector = Icons.Rounded.ChevronRight,
                contentDescription = null,
                tint = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.size(20.dp),
            )
        }
    }
}

@Composable
fun EmptyState(
    icon: ImageVector,
    title: String,
    text: String,
    modifier: Modifier = Modifier,
) {
    val colors = LocalSpoteColors.current
    Column(
        modifier = modifier
            .fillMaxWidth()
            .padding(horizontal = 36.dp, vertical = 48.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Box(
            modifier = Modifier
                .size(64.dp)
                .clip(CircleShape)
                .background(colors.accent.copy(alpha = 0.08f)),
            contentAlignment = Alignment.Center,
        ) {
            Icon(
                imageVector = icon,
                contentDescription = null,
                tint = colors.onSurfaceVariant,
                modifier = Modifier.size(28.dp),
            )
        }
        Spacer(Modifier.height(2.dp))
        Text(
            text = title,
            style = MaterialTheme.typography.titleMedium,
            color = MaterialTheme.colorScheme.onBackground,
        )
        Text(
            text = text,
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
    }
}

/**
 * Aviso compacto de "sin red". Pensado para colgarse bajo la cabecera; no
 * ocupa altura de banner completo porque la app sigue usable con lo descargado.
 */
@Composable
fun OfflineBanner(
    modifier: Modifier = Modifier,
    text: String = "Sin conexión · solo lo descargado",
) {
    val colors = LocalSpoteColors.current
    val shape = RoundedCornerShape(50)
    Row(
        modifier = modifier
            .clip(shape)
            .background(colors.surfaceHigh)
            .border(1.dp, Color.White.copy(alpha = 0.08f), shape)
            .padding(horizontal = 12.dp, vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(7.dp),
    ) {
        Icon(
            imageVector = Icons.Rounded.CloudOff,
            contentDescription = null,
            tint = colors.onSurfaceVariant,
            modifier = Modifier.size(13.dp),
        )
        Text(
            text = text,
            style = MaterialTheme.typography.labelMedium,
            color = colors.onSurfaceVariant,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
    }
}

@Composable
fun Hairline(modifier: Modifier = Modifier) {
    Box(
        modifier = modifier
            .fillMaxWidth()
            .height(1.dp)
            .background(LocalSpoteColors.current.hairline),
    )
}

@Composable
fun SheetHandle(modifier: Modifier = Modifier) {
    Box(
        modifier = modifier
            .width(38.dp)
            .height(4.dp)
            .clip(RoundedCornerShape(50))
            .background(MaterialTheme.colorScheme.onSurfaceVariant.copy(alpha = 0.35f)),
    )
}

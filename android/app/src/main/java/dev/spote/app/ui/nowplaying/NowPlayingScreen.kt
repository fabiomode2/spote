package dev.spote.app.ui.nowplaying

import androidx.compose.animation.Crossfade
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.gestures.detectVerticalDragGestures
import androidx.compose.foundation.gestures.waitForUpOrCancellation
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Download
import androidx.compose.material.icons.rounded.DownloadDone
import androidx.compose.material.icons.rounded.ErrorOutline
import androidx.compose.material.icons.rounded.KeyboardArrowDown
import androidx.compose.material.icons.rounded.KeyboardArrowUp
import androidx.compose.material.icons.rounded.Lyrics
import androidx.compose.material.icons.rounded.Pause
import androidx.compose.material.icons.rounded.PlayArrow
import androidx.compose.material.icons.rounded.QueueMusic
import androidx.compose.material.icons.rounded.Repeat
import androidx.compose.material.icons.rounded.RepeatOne
import androidx.compose.material.icons.rounded.Refresh
import androidx.compose.material.icons.rounded.Shuffle
import androidx.compose.material.icons.rounded.SkipNext
import androidx.compose.material.icons.rounded.SkipPrevious
import androidx.compose.material.icons.rounded.Tune
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import dev.spote.app.model.LyricLine
import dev.spote.app.model.PlaybackProgress
import dev.spote.app.model.PlayerState
import dev.spote.app.model.RepeatMode
import dev.spote.app.ui.components.AppBackground
import dev.spote.app.ui.components.CircleIconButton
import dev.spote.app.ui.components.CoverArt
import dev.spote.app.ui.components.LabelledAction
import dev.spote.app.ui.components.LikeButton
import dev.spote.app.ui.components.LocalAlbumNavigation
import dev.spote.app.ui.components.LocalArtistNavigation
import dev.spote.app.ui.components.PlayButton
import dev.spote.app.ui.components.SpoteChip
import dev.spote.app.ui.components.SubtlePill
import dev.spote.app.ui.theme.LocalSpoteColors
import dev.spote.app.util.asTrackDuration
import kotlinx.coroutines.launch
import java.util.Locale

@Composable
fun NowPlayingScreen(
    player: PlayerState,
    onClose: () -> Unit,
    onTogglePlay: () -> Unit,
    onNext: () -> Unit,
    onPrevious: () -> Unit,
    onSeek: (Long) -> Unit,
    onShuffle: () -> Unit,
    onRepeat: () -> Unit,
    onLike: () -> Unit,
    onDownload: () -> Unit,
    onQueue: () -> Unit,
    onRetryLyrics: () -> Unit = {},
    modifier: Modifier = Modifier,
    progressProvider: (() -> PlaybackProgress)? = null,
    onSpeedChange: (Float) -> Unit = {},
    onSkipSilenceChange: (Boolean) -> Unit = {},
    onSleepTimerSelect: (Int?) -> Unit = {},
    onLyricsOffsetChange: (Long) -> Unit = {},
) {
    val track = player.track
    if (track == null) {
        Box(
            modifier = Modifier
                .fillMaxSize()
                .statusBarsPadding(),
            contentAlignment = Alignment.Center,
        ) {
            Column(
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                Text(
                    text = "No hay nada sonando",
                    style = MaterialTheme.typography.titleLarge,
                    color = MaterialTheme.colorScheme.onBackground,
                )
                TextButton(onClick = onClose) { Text("Cerrar") }
            }
        }
        return
    }
    val colors = LocalSpoteColors.current
    val openArtist = LocalArtistNavigation.current
    val openAlbum = LocalAlbumNavigation.current
    val density = LocalDensity.current
    val scope = rememberCoroutineScope()
    var showLyrics by remember { mutableStateOf(false) }
    var showAudioSheet by remember { mutableStateOf(false) }

    // Gestos: deslizar hacia abajo cierra, deslizar en horizontal cambia de pista.
    val dismissThresholdPx = with(density) { 110.dp.toPx() }
    val skipThresholdPx = with(density) { 85.dp.toPx() }
    val dismissAnim = remember { Animatable(0f) }
    val skipAnim = remember { Animatable(0f) }
    val artScale by animateFloatAsState(
        targetValue = if (player.isPlaying) 1f else 0.90f,
        animationSpec = spring(
            dampingRatio = Spring.DampingRatioMediumBouncy,
            stiffness = Spring.StiffnessLow,
        ),
        label = "art-scale",
    )

    // La posición se lee dentro de los composables hoja (seek, letra) para que
    // los ticks no recompongan la pantalla entera.
    val positionProvider: (() -> Long)? = remember(progressProvider) {
        progressProvider?.let { provider -> { provider().positionMs } }
    }

    AppBackground(
        accentStart = track.cover.start,
        cover = track.cover,
    ) {
        Column(
            modifier = modifier
                .fillMaxSize()
                .statusBarsPadding()
                .navigationBarsPadding(),
        ) {
            // Cabecera + artwork: absorben el espacio sobrante con weight(1f),
            // así no queda ningún hueco muerto abajo.
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .weight(1f)
                    .graphicsLayer { translationY = dismissAnim.value }
                    .pointerInput(dismissThresholdPx, onClose) {
                        detectVerticalDragGestures(
                            onDragEnd = {
                                scope.launch {
                                    if (dismissAnim.value > dismissThresholdPx) {
                                        dismissAnim.animateTo(
                                            dismissThresholdPx * 4f,
                                            tween(durationMillis = 160),
                                        )
                                        onClose()
                                        dismissAnim.snapTo(0f)
                                    } else {
                                        dismissAnim.animateTo(
                                            0f,
                                            spring(dampingRatio = Spring.DampingRatioMediumBouncy),
                                        )
                                    }
                                }
                            },
                            onDragCancel = {
                                scope.launch {
                                    dismissAnim.animateTo(
                                        0f,
                                        spring(dampingRatio = Spring.DampingRatioMediumBouncy),
                                    )
                                }
                            },
                            onVerticalDrag = { _, dragAmount ->
                                scope.launch {
                                    // Rubber-band: el desplazamiento es la mitad del gesto.
                                    val target = (dismissAnim.value + dragAmount * 0.5f)
                                        .coerceAtLeast(0f)
                                    dismissAnim.snapTo(target)
                                }
                            },
                        )
                    },
            ) {
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .height(56.dp)
                        .padding(horizontal = 8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    CircleIconButton(
                        icon = Icons.Rounded.KeyboardArrowDown,
                        contentDescription = "Cerrar",
                        onClick = onClose,
                        size = 40.dp,
                        iconSize = 26.dp,
                        tint = MaterialTheme.colorScheme.onBackground,
                    )
                    Column(
                        modifier = Modifier.weight(1f),
                        horizontalAlignment = Alignment.CenterHorizontally,
                    ) {
                        Text(
                            text = "SONANDO AHORA",
                            style = MaterialTheme.typography.labelSmall,
                            color = colors.accent,
                        )
                        Text(
                            text = track.album ?: "Tu biblioteca",
                            style = MaterialTheme.typography.labelMedium,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                    Spacer(Modifier.size(40.dp))
                }

                Box(
                    modifier = Modifier
                        .fillMaxWidth()
                        .weight(1f)
                        .graphicsLayer {
                            translationX = skipAnim.value
                            scaleX = artScale
                            scaleY = artScale
                        }
                        .pointerInput(skipThresholdPx, onNext, onPrevious) {
                            detectHorizontalDragGestures(
                                onDragEnd = {
                                    scope.launch {
                                        when {
                                            skipAnim.value < -skipThresholdPx -> {
                                                onNext()
                                                skipAnim.snapTo(0f)
                                            }
                                            skipAnim.value > skipThresholdPx -> {
                                                onPrevious()
                                                skipAnim.snapTo(0f)
                                            }
                                            else -> skipAnim.animateTo(
                                                0f,
                                                spring(dampingRatio = Spring.DampingRatioMediumBouncy),
                                            )
                                        }
                                    }
                                },
                                onDragCancel = {
                                    scope.launch {
                                        skipAnim.animateTo(
                                            0f,
                                            spring(dampingRatio = Spring.DampingRatioMediumBouncy),
                                        )
                                    }
                                },
                                onHorizontalDrag = { _, dragAmount ->
                                    scope.launch {
                                        skipAnim.snapTo(skipAnim.value + dragAmount * 0.35f)
                                    }
                                },
                            )
                        },
                    contentAlignment = Alignment.Center,
                ) {
                    BoxWithConstraints(
                        modifier = Modifier.fillMaxSize(),
                        contentAlignment = Alignment.Center,
                    ) {
                        val coverSize = minOf(maxWidth - 56.dp, maxHeight - 32.dp)
                            .coerceAtLeast(150.dp)
                        Box {
                            CoverArt(
                                cover = track.cover,
                                size = coverSize,
                                corner = 20.dp,
                                labelSize = 72.sp,
                                shadowElevation = 24.dp,
                                ambientGlow = true,
                            )
                            if (player.isBuffering) {
                                Row(
                                    modifier = Modifier
                                        .align(Alignment.BottomCenter)
                                        .offset(y = (-14).dp)
                                        .clip(RoundedCornerShape(50))
                                        .background(colors.surfaceHigh.copy(alpha = 0.92f))
                                        .border(1.dp, colors.hairline, RoundedCornerShape(50))
                                        .padding(horizontal = 10.dp, vertical = 5.dp),
                                    verticalAlignment = Alignment.CenterVertically,
                                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                                ) {
                                    CircularProgressIndicator(
                                        modifier = Modifier.size(12.dp),
                                        strokeWidth = 2.dp,
                                        color = colors.accent,
                                    )
                                    Text(
                                        text = "Cargando",
                                        style = MaterialTheme.typography.labelSmall,
                                        color = colors.onSurfaceVariant,
                                    )
                                }
                            }
                        }
                    }
                }
            }

            // Metadatos.
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(start = 26.dp, end = 20.dp, top = 14.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Column(modifier = Modifier.weight(1f)) {
                    Text(
                        text = track.title,
                        style = MaterialTheme.typography.headlineSmall,
                        color = MaterialTheme.colorScheme.onBackground,
                        maxLines = 2,
                        overflow = TextOverflow.Ellipsis,
                    )
                    Spacer(Modifier.height(4.dp))
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                    ) {
                        Text(
                            text = track.artist,
                            style = MaterialTheme.typography.titleMedium,
                            color = if (openArtist != null) {
                                colors.accent
                            } else {
                                MaterialTheme.colorScheme.onSurfaceVariant
                            },
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                            modifier = Modifier
                                .weight(1f, fill = false)
                                .then(
                                    if (openArtist != null) {
                                        Modifier.clickable {
                                            openArtist(track.artists.firstOrNull() ?: track.artist)
                                        }
                                    } else {
                                        Modifier
                                    },
                                ),
                        )
                        track.album?.takeIf { it.isNotBlank() }?.let { album ->
                            Text(
                                text = "· $album",
                                style = MaterialTheme.typography.bodyMedium,
                                color = if (openAlbum != null) {
                                    colors.accent
                                } else {
                                    MaterialTheme.colorScheme.onSurfaceVariant
                                },
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                                modifier = Modifier.then(
                                    if (openAlbum != null) {
                                        Modifier.clickable { openAlbum(track) }
                                    } else {
                                        Modifier
                                    },
                                ),
                            )
                        }
                    }
                    player.error?.let { error ->
                        Spacer(Modifier.height(6.dp))
                        Row(
                            modifier = Modifier
                                .clip(RoundedCornerShape(50))
                                .background(colors.danger.copy(alpha = 0.14f))
                                .padding(horizontal = 10.dp, vertical = 4.dp),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(6.dp),
                        ) {
                            Icon(
                                imageVector = Icons.Rounded.ErrorOutline,
                                contentDescription = null,
                                tint = colors.danger,
                                modifier = Modifier.size(13.dp),
                            )
                            Text(
                                text = error,
                                style = MaterialTheme.typography.labelSmall,
                                color = colors.danger,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                        }
                    }
                }
                LikeButton(favorite = track.favorite, onClick = onLike)
            }

            SeekSection(
                progressProvider = progressProvider,
                fallback = player.progress,
                onSeek = onSeek,
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(start = 26.dp, end = 26.dp, top = 10.dp),
            )

            TransportRow(
                player = player,
                onShuffle = onShuffle,
                onPrevious = onPrevious,
                onTogglePlay = onTogglePlay,
                onNext = onNext,
                onRepeat = onRepeat,
            )

            LyricsPreviewCard(
                player = player,
                positionProvider = positionProvider,
                onClick = { showLyrics = true },
                onRetry = onRetryLyrics,
            )

            // Dock de utilidades.
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(start = 10.dp, end = 10.dp, top = 2.dp, bottom = 6.dp),
                horizontalArrangement = Arrangement.SpaceEvenly,
            ) {
                DockAction(
                    icon = Icons.Rounded.QueueMusic,
                    label = "Cola",
                    onClick = onQueue,
                    tint = MaterialTheme.colorScheme.onBackground,
                    badge = player.queue.size.takeIf { it > 0 }?.toString(),
                )
                DockAction(
                    icon = Icons.Rounded.Lyrics,
                    label = "Letra",
                    onClick = { showLyrics = true },
                    tint = MaterialTheme.colorScheme.onBackground,
                )
                DockAction(
                    icon = Icons.Rounded.Tune,
                    label = "Audio",
                    onClick = { showAudioSheet = true },
                    tint = MaterialTheme.colorScheme.onBackground,
                )
                DockAction(
                    icon = if (track.downloaded) {
                        Icons.Rounded.DownloadDone
                    } else {
                        Icons.Rounded.Download
                    },
                    label = if (track.downloaded) "Guardada" else "Guardar",
                    onClick = onDownload,
                    tint = if (track.downloaded) {
                        colors.accent
                    } else {
                        MaterialTheme.colorScheme.onBackground
                    },
                )
            }
        }
    }

    if (showLyrics) {
        LyricsOverlay(
            player = player,
            onDismiss = { showLyrics = false },
            onSeek = onSeek,
            onRetry = onRetryLyrics,
            onTogglePlay = onTogglePlay,
            onLyricsOffsetChange = onLyricsOffsetChange,
            positionProvider = positionProvider,
        )
    }
    if (showAudioSheet) {
        AudioSheet(
            player = player,
            onDismiss = { showAudioSheet = false },
            onSpeedChange = onSpeedChange,
            onSkipSilenceChange = onSkipSilenceChange,
            onSleepTimerSelect = onSleepTimerSelect,
            onLyricsOffsetChange = onLyricsOffsetChange,
        )
    }
}

/** Badge de fuente de la letra. La sincronía se comprueba ANTES que Genius. */
private fun lyricsBadge(player: PlayerState): String = when {
    player.lyrics.isEmpty() && player.lyricsLoading -> "Buscando…"
    player.lyrics.isEmpty() -> "Sin letra"
    player.lyricsSynced -> "Sincronizada"
    player.lyricsSource == "genius" -> "Genius"
    else -> player.lyricsSource?.replaceFirstChar { it.uppercase() }.orEmpty()
}

/** Última línea cuyo inicio ya pasó; búsqueda binaria sobre los tiempos. */
private fun binarySearchActiveLine(lines: List<LyricLine>, positionMs: Long): Int {
    var low = 0
    var high = lines.lastIndex
    var result = -1
    while (low <= high) {
        val mid = (low + high) ushr 1
        if (lines[mid].startMs <= positionMs) {
            result = mid
            low = mid + 1
        } else {
            high = mid - 1
        }
    }
    return result
}

@Composable
private fun TransportRow(
    player: PlayerState,
    onShuffle: () -> Unit,
    onPrevious: () -> Unit,
    onTogglePlay: () -> Unit,
    onNext: () -> Unit,
    onRepeat: () -> Unit,
) {
    val colors = LocalSpoteColors.current
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(start = 20.dp, end = 20.dp, top = 4.dp),
        verticalAlignment = Alignment.Top,
        horizontalArrangement = Arrangement.SpaceBetween,
    ) {
        TransportButton(
            icon = Icons.Rounded.Shuffle,
            contentDescription = "Aleatorio",
            onClick = onShuffle,
            active = player.shuffle,
            tint = if (player.shuffle) colors.accent else colors.onSurfaceVariant,
        )
        TransportButton(
            icon = Icons.Rounded.SkipPrevious,
            contentDescription = "Anterior",
            onClick = onPrevious,
            active = false,
            showDot = false,
            size = 52.dp,
            iconSize = 30.dp,
            tint = colors.onBackground,
        )
        Column(horizontalAlignment = Alignment.CenterHorizontally) {
            PlayButton(isPlaying = player.isPlaying, onClick = onTogglePlay, size = 68.dp)
            Spacer(Modifier.height(7.dp))
        }
        TransportButton(
            icon = Icons.Rounded.SkipNext,
            contentDescription = "Siguiente",
            onClick = onNext,
            active = false,
            showDot = false,
            size = 52.dp,
            iconSize = 30.dp,
            tint = colors.onBackground,
        )
        TransportButton(
            icon = if (player.repeat == RepeatMode.One) {
                Icons.Rounded.RepeatOne
            } else {
                Icons.Rounded.Repeat
            },
            contentDescription = "Repetir",
            onClick = onRepeat,
            active = player.repeat != RepeatMode.Off,
            tint = if (player.repeat != RepeatMode.Off) {
                colors.accent
            } else {
                colors.onSurfaceVariant
            },
        )
    }
}

@Composable
private fun TransportButton(
    icon: ImageVector,
    contentDescription: String,
    onClick: () -> Unit,
    active: Boolean,
    tint: Color,
    size: Dp = 44.dp,
    iconSize: Dp = 22.dp,
    showDot: Boolean = true,
) {
    val colors = LocalSpoteColors.current
    Column(horizontalAlignment = Alignment.CenterHorizontally) {
        CircleIconButton(
            icon = icon,
            contentDescription = contentDescription,
            onClick = onClick,
            size = size,
            iconSize = iconSize,
            tint = tint,
        )
        Spacer(Modifier.height(3.dp))
        Box(
            Modifier
                .size(4.dp)
                .clip(CircleShape)
                .background(if (active && showDot) colors.accent else Color.Transparent),
        )
    }
}

@Composable
private fun DockAction(
    icon: ImageVector,
    label: String,
    onClick: () -> Unit,
    tint: Color,
    badge: String? = null,
) {
    val colors = LocalSpoteColors.current
    Box {
        LabelledAction(icon = icon, label = label, onClick = onClick, tint = tint)
        if (badge != null) {
            Box(
                modifier = Modifier
                    .align(Alignment.TopEnd)
                    .offset(x = 4.dp, y = (-4).dp)
                    .clip(CircleShape)
                    .background(colors.accent)
                    .padding(horizontal = 5.dp, vertical = 1.dp),
            ) {
                Text(
                    text = badge,
                    style = MaterialTheme.typography.labelSmall.copy(fontSize = 9.sp),
                    color = colors.accentInk,
                    maxLines = 1,
                )
            }
        }
    }
}

/**
 * Barra de progreso táctil con marcas de tiempo. Lee la posición de
 * [progressProvider] dentro de su propia composición: los ticks solo recomponen
 * esta sección. Al arrastrar, la pista se engrosa y el tiempo transcurrido
 * muestra en vivo la posición de vista previa (no se congela).
 */
@Composable
private fun SeekSection(
    progressProvider: (() -> PlaybackProgress)?,
    fallback: PlaybackProgress,
    onSeek: (Long) -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = LocalSpoteColors.current
    val progress = progressProvider?.invoke() ?: fallback
    var dragFraction by remember { mutableStateOf<Float?>(null) }
    val dragging = dragFraction != null
    val fraction = dragFraction ?: progress.fraction
    val trackHeight by animateDpAsState(
        targetValue = if (dragging) 7.dp else 4.dp,
        label = "seek-track-height",
    )
    val thumbRadius by animateDpAsState(
        targetValue = if (dragging) 8.dp else 5.5.dp,
        label = "seek-thumb-radius",
    )
    val shownPosition = dragFraction?.let { (it * progress.durationMs).toLong() }
        ?: progress.positionMs

    Column(modifier = modifier) {
        Canvas(
            modifier = Modifier
                .fillMaxWidth()
                .height(32.dp)
                .pointerInput(progress.durationMs, onSeek) {
                    if (progress.durationMs <= 0L) return@pointerInput
                    awaitEachGesture {
                        val down = awaitFirstDown(requireUnconsumed = false)
                        var value = (down.position.x / size.width.toFloat()).coerceIn(0f, 1f)
                        dragFraction = value
                        while (true) {
                            val event = awaitPointerEvent()
                            val change = event.changes.firstOrNull { it.id == down.id } ?: break
                            value = (change.position.x / size.width.toFloat()).coerceIn(0f, 1f)
                            dragFraction = value
                            change.consume()
                            if (!change.pressed) break
                        }
                        onSeek((value * progress.durationMs).toLong())
                        dragFraction = null
                    }
                },
        ) {
            val centerY = size.height / 2f
            val barHeight = trackHeight.toPx()
            val thumb = thumbRadius.toPx()
            val corner = CornerRadius(barHeight / 2f, barHeight / 2f)
            drawRoundRect(
                color = colors.outline.copy(alpha = 0.45f),
                topLeft = Offset(0f, centerY - barHeight / 2f),
                size = Size(size.width, barHeight),
                cornerRadius = corner,
            )
            val playedWidth = (size.width * fraction).coerceIn(0f, size.width)
            drawRoundRect(
                color = colors.accent,
                topLeft = Offset(0f, centerY - barHeight / 2f),
                size = Size(playedWidth, barHeight),
                cornerRadius = corner,
            )
            if (dragging) {
                drawCircle(
                    color = colors.accent.copy(alpha = 0.25f),
                    radius = thumb * 2.1f,
                    center = Offset(playedWidth, centerY),
                )
            }
            drawCircle(
                color = colors.accent,
                radius = thumb,
                center = Offset(playedWidth, centerY),
            )
            drawCircle(
                color = colors.accentInk,
                radius = thumb * 0.45f,
                center = Offset(playedWidth, centerY),
            )
        }
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 2.dp),
        ) {
            Text(
                text = shownPosition.asTrackDuration(),
                style = MaterialTheme.typography.labelSmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            Spacer(Modifier.weight(1f))
            Text(
                text = progress.durationMs.asTrackDuration(),
                style = MaterialTheme.typography.labelSmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
}

/** Tarjeta de cristal con la línea activa y la siguiente, con crossfade. */
@Composable
private fun LyricsPreviewCard(
    player: PlayerState,
    positionProvider: (() -> Long)?,
    onClick: () -> Unit,
    onRetry: () -> Unit,
) {
    val colors = LocalSpoteColors.current
    val positionMs = positionProvider?.invoke() ?: player.positionMs
    val activeIndex = remember(positionMs, player.lyrics, player.lyricsSynced) {
        if (!player.lyricsSynced) -1
        else binarySearchActiveLine(player.lyrics, positionMs)
    }
    val currentLine = if (player.lyricsSynced) {
        player.lyrics.getOrNull(activeIndex)
    } else {
        player.lyrics.firstOrNull()
    }
    val nextLine = if (player.lyricsSynced) {
        player.lyrics.getOrNull(activeIndex + 1)
    } else {
        player.lyrics.getOrNull(1)
    }

    Surface(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 20.dp, vertical = 8.dp)
            .clip(RoundedCornerShape(16.dp))
            .clickable(onClick = onClick),
        color = colors.surfaceHigh.copy(alpha = 0.72f),
        shape = RoundedCornerShape(16.dp),
        border = BorderStroke(1.dp, colors.hairline),
    ) {
        Column(
            modifier = Modifier.padding(horizontal = 16.dp, vertical = 12.dp),
            verticalArrangement = Arrangement.spacedBy(5.dp),
        ) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(
                    text = "LETRA",
                    style = MaterialTheme.typography.labelSmall,
                    color = colors.accent,
                )
                Spacer(Modifier.weight(1f))
                Text(
                    text = lyricsBadge(player),
                    style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                Spacer(Modifier.width(4.dp))
                Icon(
                    imageVector = Icons.Rounded.KeyboardArrowUp,
                    contentDescription = "Abrir letra",
                    tint = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.size(18.dp),
                )
            }
            Crossfade(
                targetState = currentLine?.text.orEmpty(),
                animationSpec = tween(durationMillis = 220),
                label = "lyrics-preview-line",
            ) { line ->
                if (line.isNotEmpty()) {
                    Text(
                        text = line,
                        style = MaterialTheme.typography.titleLarge,
                        color = MaterialTheme.colorScheme.onBackground,
                        maxLines = 2,
                        overflow = TextOverflow.Ellipsis,
                    )
                } else {
                    Text(
                        text = if (player.lyricsLoading) {
                            "Buscando letra…"
                        } else {
                            "Sin letra para esta pista."
                        },
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
            if (nextLine != null) {
                Text(
                    text = nextLine.text,
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant.copy(alpha = 0.75f),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            if (currentLine == null && !player.lyricsLoading && player.lyrics.isEmpty()) {
                TextButton(onClick = onRetry) { Text("Buscar") }
            }
        }
    }
}

private fun speedLabel(speed: Float): String =
    String.format(Locale.US, "%.2f", speed).removeSuffix("0") + "x"

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun AudioSheet(
    player: PlayerState,
    onDismiss: () -> Unit,
    onSpeedChange: (Float) -> Unit,
    onSkipSilenceChange: (Boolean) -> Unit,
    onSleepTimerSelect: (Int?) -> Unit,
    onLyricsOffsetChange: (Long) -> Unit,
) {
    val colors = LocalSpoteColors.current
    val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    ModalBottomSheet(
        onDismissRequest = onDismiss,
        sheetState = sheetState,
        containerColor = colors.surface,
        contentColor = colors.onBackground,
    ) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .navigationBarsPadding()
                .padding(horizontal = 20.dp)
                .padding(bottom = 24.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Text(
                text = "Audio y reproducción",
                style = MaterialTheme.typography.titleLarge,
                color = colors.onBackground,
            )

            Text(
                text = "Velocidad",
                style = MaterialTheme.typography.labelLarge,
                color = colors.onSurfaceVariant,
            )
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                listOf(0.75f, 1f, 1.25f, 1.5f, 2f).forEach { speed ->
                    SpoteChip(
                        text = speedLabel(speed),
                        selected = kotlin.math.abs(player.playbackSpeed - speed) < 0.01f,
                        onClick = { onSpeedChange(speed) },
                    )
                }
            }

            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Column(modifier = Modifier.weight(1f)) {
                    Text(
                        text = "Saltar silencios",
                        style = MaterialTheme.typography.titleMedium,
                        color = colors.onBackground,
                    )
                    Text(
                        text = "Reduce las pausas entre frases",
                        style = MaterialTheme.typography.bodySmall,
                        color = colors.onSurfaceVariant,
                    )
                }
                Switch(
                    checked = player.skipSilence,
                    onCheckedChange = onSkipSilenceChange,
                )
            }

            Text(
                text = "Temporizador de sueño",
                style = MaterialTheme.typography.labelLarge,
                color = colors.onSurfaceVariant,
            )
            val remainingMin = player.sleepTimerEndMs?.let { end ->
                ((end - System.currentTimeMillis()) / 60_000L).toInt().coerceAtLeast(0)
            }
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                listOf<Int?>(null, 15, 30, 45, 60).forEach { option ->
                    val selected = if (option == null) {
                        remainingMin == null
                    } else {
                        remainingMin != null && remainingMin <= option && remainingMin > option - 15
                    }
                    SpoteChip(
                        text = if (option == null) "Apagado" else "${option}m",
                        selected = selected,
                        onClick = { onSleepTimerSelect(option) },
                    )
                }
            }

            Text(
                text = "Ajuste de letra",
                style = MaterialTheme.typography.labelLarge,
                color = colors.onSurfaceVariant,
            )
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                SubtlePill(
                    text = "-200ms",
                    onClick = { onLyricsOffsetChange(player.lyricsOffsetMs - 200L) },
                )
                Text(
                    text = if (player.lyricsOffsetMs == 0L) {
                        "0 ms"
                    } else {
                        "${if (player.lyricsOffsetMs > 0) "+" else ""}${player.lyricsOffsetMs} ms"
                    },
                    style = MaterialTheme.typography.labelLarge,
                    color = colors.onBackground,
                    textAlign = TextAlign.Center,
                    modifier = Modifier.weight(1f),
                )
                SubtlePill(
                    text = "+200ms",
                    onClick = { onLyricsOffsetChange(player.lyricsOffsetMs + 200L) },
                )
            }
        }
    }
}

/**
 * Letra a pantalla completa, edge-to-edge, con scroll automático que centra la
 * línea activa (se pausa unos segundos si el usuario toca la lista), resaltado
 * karaoke palabra a palabra y barra inferior con fuente, ajuste de offset,
 * reintento y play/pausa.
 */
@Composable
private fun LyricsOverlay(
    player: PlayerState,
    onDismiss: () -> Unit,
    onSeek: (Long) -> Unit,
    onRetry: () -> Unit,
    onTogglePlay: () -> Unit,
    onLyricsOffsetChange: (Long) -> Unit,
    positionProvider: (() -> Long)?,
) {
    val colors = LocalSpoteColors.current
    val track = player.track ?: return
    val listState = rememberLazyListState()
    val scope = rememberCoroutineScope()
    val positionMs = positionProvider?.invoke() ?: player.positionMs
    val activeIndex = remember(positionMs, player.lyrics, player.lyricsSynced) {
        if (!player.lyricsSynced) -1
        else binarySearchActiveLine(player.lyrics, positionMs)
    }
    var lastUserTouchMs by remember { mutableStateOf(0L) }

    LaunchedEffect(activeIndex) {
        // Si el usuario acaba de tocar la lista, no le robamos el scroll.
        if (player.lyricsSynced && activeIndex >= 0 &&
            !listState.isScrollInProgress &&
            System.currentTimeMillis() - lastUserTouchMs > 2500
        ) {
            listState.animateScrollToItem((activeIndex - 2).coerceAtLeast(0))
        }
    }

    Dialog(
        onDismissRequest = onDismiss,
        properties = DialogProperties(
            usePlatformDefaultWidth = false,
            decorFitsSystemWindows = false,
        ),
    ) {
        AppBackground(
            accentStart = track.cover.start,
            cover = track.cover,
        ) {
            Column(modifier = Modifier.fillMaxSize()) {
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .statusBarsPadding()
                        .height(56.dp)
                        .padding(horizontal = 8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    CircleIconButton(
                        icon = Icons.Rounded.KeyboardArrowDown,
                        contentDescription = "Cerrar letra",
                        onClick = onDismiss,
                        size = 40.dp,
                        iconSize = 26.dp,
                        tint = MaterialTheme.colorScheme.onBackground,
                    )
                    Column(
                        modifier = Modifier.weight(1f),
                        horizontalAlignment = Alignment.CenterHorizontally,
                    ) {
                        Text(
                            text = track.title,
                            style = MaterialTheme.typography.titleMedium,
                            color = MaterialTheme.colorScheme.onBackground,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                        Text(
                            text = track.artist,
                            style = MaterialTheme.typography.labelMedium,
                            color = colors.accent,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                    Spacer(Modifier.size(40.dp))
                }

                if (player.lyrics.isEmpty()) {
                    Box(
                        modifier = Modifier
                            .fillMaxWidth()
                            .weight(1f),
                        contentAlignment = Alignment.Center,
                    ) {
                        Column(horizontalAlignment = Alignment.CenterHorizontally) {
                            Text(
                                text = if (player.lyricsLoading) {
                                    "Buscando letra…"
                                } else {
                                    "Sin letra"
                                },
                                style = MaterialTheme.typography.titleLarge,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                            TextButton(onClick = onRetry) { Text("Buscar otra vez") }
                        }
                    }
                } else {
                    Box(
                        modifier = Modifier
                            .fillMaxWidth()
                            .weight(1f),
                    ) {
                        LazyColumn(
                            state = listState,
                            modifier = Modifier
                                .fillMaxSize()
                                .pointerInput(Unit) {
                                    awaitEachGesture {
                                        awaitFirstDown(requireUnconsumed = false)
                                        lastUserTouchMs = System.currentTimeMillis()
                                        waitForUpOrCancellation()
                                        lastUserTouchMs = System.currentTimeMillis()
                                    }
                                },
                            contentPadding = PaddingValues(
                                start = 28.dp,
                                end = 28.dp,
                                top = 140.dp,
                                bottom = 140.dp,
                            ),
                            verticalArrangement = Arrangement.spacedBy(18.dp),
                        ) {
                            itemsIndexed(
                                items = player.lyrics,
                                key = { index, line -> "$index-${line.startMs}" },
                                contentType = { _, _ -> "lyric_line" },
                            ) { index, line ->
                                LyricLineItem(
                                    line = line,
                                    active = player.lyricsSynced && index == activeIndex,
                                    synced = player.lyricsSynced,
                                    positionMs = positionMs,
                                    onSeek = {
                                        scope.launch { onSeek(line.startMs) }
                                    },
                                )
                            }
                        }
                        // Máscara de fundido suave arriba y abajo.
                        Box(
                            Modifier
                                .fillMaxWidth()
                                .height(64.dp)
                                .align(Alignment.TopCenter)
                                .background(
                                    Brush.verticalGradient(
                                        listOf(colors.canvasDeep, Color.Transparent),
                                    ),
                                ),
                        )
                        Box(
                            Modifier
                                .fillMaxWidth()
                                .height(64.dp)
                                .align(Alignment.BottomCenter)
                                .background(
                                    Brush.verticalGradient(
                                        listOf(Color.Transparent, colors.canvasDeep),
                                    ),
                                ),
                        )
                    }
                }

                Column(
                    modifier = Modifier
                        .fillMaxWidth()
                        .navigationBarsPadding()
                        .padding(horizontal = 20.dp, vertical = 10.dp),
                    verticalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Text(
                            text = lyricsBadge(player),
                            style = MaterialTheme.typography.labelSmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            maxLines = 1,
                            modifier = Modifier.weight(1f),
                        )
                        Text(
                            text = if (player.lyricsOffsetMs == 0L) {
                                "Sin ajuste"
                            } else {
                                "${if (player.lyricsOffsetMs > 0) "+" else ""}${player.lyricsOffsetMs} ms"
                            },
                            style = MaterialTheme.typography.labelSmall,
                            color = colors.accent,
                        )
                    }
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        SpoteChip(
                            text = "-200ms",
                            selected = false,
                            onClick = { onLyricsOffsetChange(player.lyricsOffsetMs - 200L) },
                        )
                        SpoteChip(
                            text = "0ms",
                            selected = player.lyricsOffsetMs == 0L,
                            onClick = { onLyricsOffsetChange(0L) },
                        )
                        SpoteChip(
                            text = "+200ms",
                            selected = false,
                            onClick = { onLyricsOffsetChange(player.lyricsOffsetMs + 200L) },
                        )
                        Spacer(Modifier.weight(1f))
                        CircleIconButton(
                            icon = Icons.Rounded.Refresh,
                            contentDescription = "Reintentar letra",
                            onClick = onRetry,
                            size = 36.dp,
                            iconSize = 18.dp,
                            tint = colors.onSurfaceVariant,
                        )
                        CircleIconButton(
                            icon = if (player.isPlaying) {
                                Icons.Rounded.Pause
                            } else {
                                Icons.Rounded.PlayArrow
                            },
                            contentDescription = if (player.isPlaying) "Pausar" else "Reproducir",
                            onClick = onTogglePlay,
                            size = 42.dp,
                            iconSize = 22.dp,
                            tint = colors.accent,
                        )
                    }
                }
            }
        }
    }
}

/**
 * Una línea de la letra. Sin truncar: la activa se lee entera. Con tiempos por
 * palabra, las ya cantadas se pintan en acento brillante y las próximas en
 * blanco atenuado (karaoke).
 */
@Composable
private fun LyricLineItem(
    line: LyricLine,
    active: Boolean,
    synced: Boolean,
    positionMs: Long,
    onSeek: () -> Unit,
) {
    val colors = LocalSpoteColors.current
    val karaoke = active && line.words.isNotEmpty()
    val text: AnnotatedString = remember(line, karaoke, positionMs, colors.accent, colors.onBackground) {
        if (karaoke) {
            buildAnnotatedString {
                line.words.forEachIndexed { index, word ->
                    val sung = positionMs >= word.startMs
                    withStyle(
                        SpanStyle(
                            color = if (sung) {
                                colors.accent
                            } else {
                                colors.onBackground.copy(alpha = 0.35f)
                            },
                        ),
                    ) {
                        append(word.text)
                    }
                    if (index < line.words.lastIndex) append(" ")
                }
            }
        } else {
            AnnotatedString(line.text)
        }
    }
    val baseColor = when {
        karaoke -> Color.Unspecified
        active -> colors.accent
        synced -> colors.onSurfaceVariant.copy(alpha = 0.55f)
        else -> colors.onSurfaceVariant.copy(alpha = 0.9f)
    }
    Text(
        text = text,
        style = if (active) {
            MaterialTheme.typography.headlineSmall
        } else {
            MaterialTheme.typography.titleLarge
        },
        color = baseColor,
        modifier = Modifier
            .fillMaxWidth()
            .then(
                if (synced) {
                    Modifier
                        .clip(RoundedCornerShape(8.dp))
                        .clickable(onClick = onSeek)
                } else {
                    Modifier
                },
            ),
    )
}

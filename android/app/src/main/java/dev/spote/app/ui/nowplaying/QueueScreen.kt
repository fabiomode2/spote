package dev.spote.app.ui.nowplaying

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.ArrowDownward
import androidx.compose.material.icons.rounded.ArrowUpward
import androidx.compose.material.icons.rounded.DeleteOutline
import androidx.compose.material.icons.rounded.DeleteSweep
import androidx.compose.material.icons.rounded.MoreHoriz
import androidx.compose.material.icons.rounded.QueueMusic
import androidx.compose.material.icons.rounded.Shuffle
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.SwipeToDismissBox
import androidx.compose.material3.SwipeToDismissBoxValue
import androidx.compose.material3.Text
import androidx.compose.material3.rememberSwipeToDismissBoxState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.spote.app.model.PlayerState
import dev.spote.app.model.Track
import dev.spote.app.ui.components.AppBackground
import dev.spote.app.ui.components.CircleIconButton
import dev.spote.app.ui.components.CoverArt
import dev.spote.app.ui.components.EmptyState
import dev.spote.app.ui.components.PlayingEqualizerBars
import dev.spote.app.ui.components.SubtlePill
import dev.spote.app.ui.components.TopBar
import dev.spote.app.ui.theme.LocalSpoteColors

@Composable
fun QueueScreen(
    player: PlayerState,
    onBack: () -> Unit,
    onPlayTrack: (Int) -> Unit,
    onMore: (Track, Int) -> Unit,
    modifier: Modifier = Modifier,
    onMoveItem: (Int, Int) -> Unit = { _, _ -> },
    onRemoveItem: (Int) -> Unit = {},
    onClearQueue: () -> Unit = {},
    onToggleShuffle: () -> Unit = {},
) {
    val colors = LocalSpoteColors.current
    val track = player.track
    val queue = player.queue
    // activeIndex manda; si no se conoce, se cae al key de la pista sonando.
    val playingIndex = remember(player.activeIndex, queue, track?.key) {
        if (player.activeIndex in queue.indices) {
            player.activeIndex
        } else {
            queue.indexOfFirst { it.key == track?.key }
        }
    }

    AppBackground(
        accentStart = track?.cover?.start ?: colors.coverStart,
        cover = track?.cover,
    ) {
        Column(modifier = modifier.fillMaxSize()) {
            TopBar(title = "Cola", onBack = onBack)
            if (track != null) {
                NowPlayingCard(track = track, isPlaying = player.isPlaying)
            }

            if (queue.isEmpty()) {
                EmptyState(
                    icon = Icons.Rounded.QueueMusic,
                    title = "La cola está vacía",
                    text = "Encola algo desde la biblioteca o desde una sala.",
                )
            } else {
                QueueHeader(
                    count = queue.size,
                    onToggleShuffle = onToggleShuffle,
                    onClearQueue = onClearQueue,
                )
                LazyColumn(
                    modifier = Modifier.fillMaxSize(),
                    contentPadding = PaddingValues(bottom = 24.dp),
                ) {
                    itemsIndexed(
                        items = queue,
                        // El índice viaja en la key: la misma pista encolada dos
                        // veces ya no produce keys duplicadas.
                        key = { index, item -> "${index}_${item.key}" },
                        contentType = { _, _ -> "queue_track" },
                    ) { index, item ->
                        QueueSwipeItem(
                            track = item,
                            isPlaying = index == playingIndex,
                            isPlayerPlaying = player.isPlaying,
                            canMoveUp = index > 0,
                            canMoveDown = index < queue.lastIndex,
                            onClick = { onPlayTrack(index) },
                            onMoveUp = { onMoveItem(index, index - 1) },
                            onMoveDown = { onMoveItem(index, index + 1) },
                            onMore = { onMore(item, index) },
                            onRemove = { onRemoveItem(index) },
                            modifier = Modifier.animateItem(),
                        )
                    }
                }
            }
        }
    }
}

/** Tarjeta de cristal de "Sonando ahora" con ecualizador animado. */
@Composable
private fun NowPlayingCard(track: Track, isPlaying: Boolean) {
    val colors = LocalSpoteColors.current
    Surface(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 20.dp, vertical = 8.dp),
        color = colors.surfaceHigh.copy(alpha = 0.72f),
        shape = RoundedCornerShape(16.dp),
        border = BorderStroke(1.dp, colors.hairline),
    ) {
        Row(
            modifier = Modifier.padding(12.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            CoverArt(
                cover = track.cover,
                size = 52.dp,
                corner = 10.dp,
                labelSize = 14.sp,
                shadowElevation = 6.dp,
            )
            Column(modifier = Modifier.weight(1f)) {
                Text(
                    text = "SONANDO AHORA",
                    style = MaterialTheme.typography.labelSmall,
                    color = colors.accent,
                )
                Text(
                    text = track.title,
                    style = MaterialTheme.typography.titleMedium,
                    color = MaterialTheme.colorScheme.onBackground,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                Text(
                    text = track.artist,
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            PlayingEqualizerBars(
                isPlaying = isPlaying,
                color = colors.accent,
                height = 16.dp,
            )
        }
    }
}

@Composable
private fun QueueHeader(
    count: Int,
    onToggleShuffle: () -> Unit,
    onClearQueue: () -> Unit,
) {
    val colors = LocalSpoteColors.current
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(start = 20.dp, end = 16.dp, top = 14.dp, bottom = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Column(modifier = Modifier.weight(1f)) {
            Text(
                text = "A continuación",
                style = MaterialTheme.typography.titleLarge,
                color = MaterialTheme.colorScheme.onBackground,
                maxLines = 1,
            )
            Text(
                text = "$count ${if (count == 1) "canción" else "canciones"}",
                style = MaterialTheme.typography.labelMedium,
                color = colors.onSurfaceVariant,
            )
        }
        SubtlePill(
            text = "Aleatorio",
            onClick = onToggleShuffle,
            icon = Icons.Rounded.Shuffle,
        )
        SubtlePill(
            text = "Vaciar",
            onClick = onClearQueue,
            icon = Icons.Rounded.DeleteSweep,
        )
    }
}

/**
 * Fila de la cola con swipe de derecha a izquierda para quitarla. El backdrop
 * rojo solo es visual: la confirmación devuelve false para que la fila vuelva a
 * su sitio y sea el estado de la cola (ya actualizado) el que la retire.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun QueueSwipeItem(
    track: Track,
    isPlaying: Boolean,
    isPlayerPlaying: Boolean,
    canMoveUp: Boolean,
    canMoveDown: Boolean,
    onClick: () -> Unit,
    onMoveUp: () -> Unit,
    onMoveDown: () -> Unit,
    onMore: () -> Unit,
    onRemove: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = LocalSpoteColors.current
    val dismissState = rememberSwipeToDismissBoxState(
        confirmValueChange = { value ->
            if (value == SwipeToDismissBoxValue.EndToStart) onRemove()
            false
        },
    )
    SwipeToDismissBox(
        state = dismissState,
        modifier = modifier,
        enableDismissFromStartToEnd = false,
        enableDismissFromEndToStart = true,
        backgroundContent = {
            Box(
                modifier = Modifier
                    .fillMaxSize()
                    .background(colors.danger.copy(alpha = 0.85f))
                    .padding(horizontal = 24.dp),
                contentAlignment = Alignment.CenterEnd,
            ) {
                Icon(
                    imageVector = Icons.Rounded.DeleteOutline,
                    contentDescription = "Quitar de la cola",
                    tint = Color.White,
                )
            }
        },
        content = {
            QueueRow(
                track = track,
                isPlaying = isPlaying,
                isPlayerPlaying = isPlayerPlaying,
                canMoveUp = canMoveUp,
                canMoveDown = canMoveDown,
                onClick = onClick,
                onMoveUp = onMoveUp,
                onMoveDown = onMoveDown,
                onMore = onMore,
            )
        },
    )
}

@Composable
private fun QueueRow(
    track: Track,
    isPlaying: Boolean,
    isPlayerPlaying: Boolean,
    canMoveUp: Boolean,
    canMoveDown: Boolean,
    onClick: () -> Unit,
    onMoveUp: () -> Unit,
    onMoveDown: () -> Unit,
    onMore: () -> Unit,
) {
    val colors = LocalSpoteColors.current
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(12.dp))
            .background(
                if (isPlaying) colors.accent.copy(alpha = 0.09f) else Color.Transparent,
            )
            .clickable(onClick = onClick)
            .padding(start = 12.dp, end = 6.dp, top = 7.dp, bottom = 7.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        CoverArt(
            cover = track.cover,
            size = 46.dp,
            corner = 9.dp,
            labelSize = 14.sp,
            shadowElevation = if (isPlaying) 4.dp else 0.dp,
        )
        Column(modifier = Modifier.weight(1f)) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                if (isPlaying) {
                    PlayingEqualizerBars(
                        isPlaying = isPlayerPlaying,
                        color = colors.accent,
                        height = 11.dp,
                    )
                }
                Text(
                    text = track.title,
                    style = MaterialTheme.typography.titleMedium,
                    color = if (isPlaying) colors.accent else colors.onBackground,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f, fill = false),
                )
            }
            Text(
                text = track.artist,
                style = MaterialTheme.typography.bodySmall,
                color = colors.onSurfaceVariant,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
        // Reordenar sin abrir el menú de los tres puntos.
        Column(horizontalAlignment = Alignment.CenterHorizontally) {
            CircleIconButton(
                icon = Icons.Rounded.ArrowUpward,
                contentDescription = "Subir en la cola",
                onClick = { if (canMoveUp) onMoveUp() },
                size = 28.dp,
                iconSize = 15.dp,
                tint = if (canMoveUp) {
                    colors.onSurfaceVariant
                } else {
                    colors.onSurfaceVariant.copy(alpha = 0.3f)
                },
            )
            CircleIconButton(
                icon = Icons.Rounded.ArrowDownward,
                contentDescription = "Bajar en la cola",
                onClick = { if (canMoveDown) onMoveDown() },
                size = 28.dp,
                iconSize = 15.dp,
                tint = if (canMoveDown) {
                    colors.onSurfaceVariant
                } else {
                    colors.onSurfaceVariant.copy(alpha = 0.3f)
                },
            )
        }
        CircleIconButton(
            icon = Icons.Rounded.MoreHoriz,
            contentDescription = "Más opciones",
            onClick = onMore,
            size = 32.dp,
            iconSize = 18.dp,
            tint = colors.onSurfaceVariant,
        )
    }
}

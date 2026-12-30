package dev.spote.app.ui.screens

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.DeleteOutline
import androidx.compose.material.icons.rounded.LibraryMusic
import androidx.compose.material.icons.rounded.Shuffle
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.spote.app.model.Playlist
import dev.spote.app.model.Track
import dev.spote.app.ui.components.AppBackground
import dev.spote.app.ui.components.CircleIconButton
import dev.spote.app.ui.components.CoverArt
import dev.spote.app.ui.components.EmptyState
import dev.spote.app.ui.components.SectionHeader
import dev.spote.app.ui.components.SubtlePill
import dev.spote.app.ui.components.TopBar
import dev.spote.app.ui.components.TrackRow
import dev.spote.app.ui.theme.LocalSpoteColors
import dev.spote.app.util.asAlbumDuration

@Composable
fun PlaylistScreen(
    playlist: Playlist,
    tracks: List<Track>,
    onBack: () -> Unit,
    onPlayTrack: (Track) -> Unit,
    onMore: (Track) -> Unit,
    onDelete: () -> Unit = {},
    modifier: Modifier = Modifier,
    onShuffle: () -> Unit = {},
    playingTrackKey: String? = null,
    isPlaying: Boolean = false,
) {
    val colors = LocalSpoteColors.current
    var confirmDelete by remember { mutableStateOf(false) }
    val durationLabel = remember(tracks) {
        val total = tracks.sumOf { it.durationMs }
        if (total > 0L) " · ${total.asAlbumDuration()}" else ""
    }
    val subtitle = "${tracks.size} canciones$durationLabel"

    AppBackground(
        accentStart = playlist.cover.start,
        cover = playlist.cover,
    ) {
        LazyColumn(
            modifier = modifier.fillMaxSize(),
            contentPadding = PaddingValues(bottom = 32.dp),
        ) {
            item(key = "topbar", contentType = "bar") { TopBar(onBack = onBack) }
            item(key = "header", contentType = "header") {
                Column(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalAlignment = Alignment.CenterHorizontally,
                ) {
                    CoverArt(
                        cover = playlist.cover,
                        size = 200.dp,
                        corner = 18.dp,
                        labelSize = 52.sp,
                        shadowElevation = 18.dp,
                        ambientGlow = true,
                    )
                    Spacer(Modifier.height(20.dp))
                    Text(
                        text = playlist.name,
                        style = MaterialTheme.typography.headlineLarge,
                        color = MaterialTheme.colorScheme.onBackground,
                        textAlign = TextAlign.Center,
                        modifier = Modifier.padding(horizontal = 24.dp),
                    )
                    if (playlist.description.isNotBlank()) {
                        Spacer(Modifier.height(6.dp))
                        Text(
                            text = playlist.description,
                            style = MaterialTheme.typography.bodyMedium,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            textAlign = TextAlign.Center,
                            modifier = Modifier.padding(horizontal = 24.dp),
                        )
                    }
                    Spacer(Modifier.height(12.dp))
                    Surface(
                        color = colors.surface.copy(alpha = 0.72f),
                        shape = RoundedCornerShape(50),
                        border = BorderStroke(1.dp, colors.hairline),
                        modifier = Modifier.padding(horizontal = 24.dp),
                    ) {
                        Text(
                            text = subtitle,
                            style = MaterialTheme.typography.labelMedium,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            maxLines = 1,
                            modifier = Modifier.padding(horizontal = 14.dp, vertical = 7.dp),
                        )
                    }
                    Spacer(Modifier.height(20.dp))
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .padding(horizontal = 20.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(10.dp),
                    ) {
                        HeroPlayPill(
                            label = "Reproducir",
                            isPlaying = false,
                            onClick = { tracks.firstOrNull()?.let(onPlayTrack) },
                            modifier = Modifier.weight(1f),
                        )
                        SubtlePill(
                            text = "Aleatorio",
                            icon = Icons.Rounded.Shuffle,
                            onClick = onShuffle,
                        )
                    }
                    Spacer(Modifier.height(10.dp))
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .padding(horizontal = 20.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(10.dp),
                    ) {
                        CircleIconButton(
                            icon = Icons.Rounded.DeleteOutline,
                            contentDescription = "Eliminar playlist",
                            onClick = { confirmDelete = true },
                            size = 40.dp,
                            iconSize = 20.dp,
                            background = colors.surfaceHigh,
                            tint = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                        Spacer(Modifier.weight(1f))
                    }
                }
            }
            item(key = "tracks-title", contentType = "title") {
                SectionHeader(title = "Canciones")
            }
            if (tracks.isEmpty()) {
                item(key = "empty", contentType = "empty") {
                    EmptyState(
                        icon = Icons.Rounded.LibraryMusic,
                        title = "Playlist vacía",
                        text = "Añade canciones desde cualquier menú de pista.",
                    )
                }
            }
            itemsIndexed(
                items = tracks,
                key = { index, track -> "${index}_${track.key}" },
                contentType = { _, _ -> "track" },
            ) { _, track ->
                TrackRow(
                    track = track,
                    onClick = { onPlayTrack(track) },
                    onMore = { onMore(track) },
                    isPlaying = isPlaying && track.key == playingTrackKey,
                )
            }
        }
    }

    if (confirmDelete) {
        AlertDialog(
            onDismissRequest = { confirmDelete = false },
            title = { Text("Eliminar «${playlist.name}»") },
            text = { Text("La lista se borra. Las canciones siguen en tu biblioteca.") },
            confirmButton = {
                TextButton(
                    onClick = {
                        confirmDelete = false
                        onDelete()
                    },
                ) { Text("Eliminar") }
            },
            dismissButton = {
                TextButton(onClick = { confirmDelete = false }) { Text("Cancelar") }
            },
            containerColor = MaterialTheme.colorScheme.surface,
        )
    }
}

package dev.spote.app.ui.screens

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material.icons.rounded.Download
import androidx.compose.material.icons.rounded.DownloadDone
import androidx.compose.material.icons.rounded.Refresh
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.spote.app.model.DownloadStatus
import dev.spote.app.model.DownloadUi
import dev.spote.app.model.Track
import dev.spote.app.ui.components.AppBackground
import dev.spote.app.ui.components.CircleIconButton
import dev.spote.app.ui.components.EmptyState
import dev.spote.app.ui.components.SectionHeader
import dev.spote.app.ui.components.ThinProgress
import dev.spote.app.ui.components.TopBar
import dev.spote.app.ui.components.TrackRow
import dev.spote.app.ui.theme.LocalSpoteColors
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.io.File

@Composable
fun DownloadsScreen(
    downloaded: List<Track>,
    onBack: () -> Unit,
    onPlayTrack: (Track) -> Unit,
    onMore: (Track) -> Unit,
    downloads: List<DownloadUi> = emptyList(),
    onCancelDownload: (String) -> Unit = {},
    onDismissDownload: (String) -> Unit = {},
    modifier: Modifier = Modifier,
    storageLabel: String = "",
    onRetryDownload: (String) -> Unit = {},
    playingTrackKey: String? = null,
    isPlaying: Boolean = false,
) {
    val colors = LocalSpoteColors.current
    /**
     * El tamaño se mide fuera del hilo principal y solo cuando cambia la lista:
     * `File.length()` por pista en composición bloqueaba el frame.
     */
    val totalBytes by produceState(initialValue = 0L, downloaded) {
        value = withContext(Dispatchers.IO) {
            downloaded.sumOf { track ->
                track.localPath?.let { path ->
                    val file = File(path)
                    if (file.isFile) file.length() else 0L
                } ?: 0L
            }
        }
    }
    val active = downloads.filter { it.status != DownloadStatus.Failed }
    val failed = downloads.filter { it.status == DownloadStatus.Failed }

    AppBackground {
        LazyColumn(
            modifier = modifier.fillMaxSize(),
            contentPadding = PaddingValues(bottom = 28.dp),
        ) {
            item(key = "topbar", contentType = "bar") {
                TopBar(title = "Descargas", onBack = onBack)
            }
            item(key = "summary", contentType = "summary") {
                StorageSummary(
                    count = downloaded.size,
                    totalBytes = totalBytes,
                    storageLabel = storageLabel,
                )
            }

            if (active.isNotEmpty() || failed.isNotEmpty()) {
                item(key = "active-title", contentType = "title") {
                    SectionHeader(title = "En curso")
                }
                items(
                    items = active + failed,
                    key = { "dl-${it.key}" },
                    contentType = { "download" },
                ) { download ->
                    ActiveDownloadRow(
                        download = download,
                        onCancel = {
                            if (download.status == DownloadStatus.Failed) {
                                onDismissDownload(download.key)
                            } else {
                                onCancelDownload(download.key)
                            }
                        },
                        onRetry = { onRetryDownload(download.key) },
                    )
                }
            }

            item(key = "done-title", contentType = "title") {
                SectionHeader(title = "Completadas")
            }
            if (downloaded.isEmpty()) {
                item(key = "empty", contentType = "empty") {
                    EmptyState(
                        icon = Icons.Rounded.Download,
                        title = "Todavía no hay nada",
                        text = "Busca en YouTube y descarga una canción para oírla sin cobertura.",
                    )
                }
            }
            items(
                items = downloaded,
                key = { "done-${it.key}" },
                contentType = { "track" },
            ) { track ->
                TrackRow(
                    track = track,
                    onClick = { onPlayTrack(track) },
                    onMore = { onMore(track) },
                    isPlaying = isPlaying && track.key == playingTrackKey,
                    showAlbum = true,
                )
            }
        }
    }
}

/** Resumen de almacenamiento: una tarjeta de cristal, tres datos, cero ruido. */
@Composable
private fun StorageSummary(count: Int, totalBytes: Long, storageLabel: String) {
    val colors = LocalSpoteColors.current
    val detail = buildString {
        append(if (count == 1) "1 canción" else "$count canciones")
        if (totalBytes > 0L) append(" · ${formatSize(totalBytes)}")
        if (storageLabel.isNotBlank()) append(" · $storageLabel")
    }
    Surface(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 20.dp, vertical = 8.dp),
        color = colors.surface,
        shape = RoundedCornerShape(18.dp),
        border = BorderStroke(1.dp, colors.hairline),
        shadowElevation = 10.dp,
    ) {
        Row(
            modifier = Modifier.padding(16.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Box(
                modifier = Modifier
                    .size(42.dp)
                    .clip(CircleShape)
                    .background(colors.accent.copy(alpha = 0.14f)),
                contentAlignment = Alignment.Center,
            ) {
                Icon(
                    imageVector = Icons.Rounded.DownloadDone,
                    contentDescription = null,
                    tint = colors.accent,
                    modifier = Modifier.size(21.dp),
                )
            }
            Column(
                modifier = Modifier.weight(1f),
                verticalArrangement = Arrangement.spacedBy(2.dp),
            ) {
                Text(
                    text = "Disponible sin conexión",
                    style = MaterialTheme.typography.titleMedium,
                    color = MaterialTheme.colorScheme.onBackground,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                Text(
                    text = detail,
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
    }
}

@Composable
private fun ActiveDownloadRow(
    download: DownloadUi,
    onCancel: () -> Unit,
    onRetry: () -> Unit,
) {
    val colors = LocalSpoteColors.current
    val failed = download.status == DownloadStatus.Failed
    val status = when (download.status) {
        DownloadStatus.Resolving -> "Resolviendo el stream…"
        DownloadStatus.Downloading -> "Descargando · ${(download.progress * 100).toInt()} %"
        DownloadStatus.Importing -> "Guardando en la biblioteca…"
        DownloadStatus.Failed -> download.error ?: "Error de descarga"
    }
    Surface(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 20.dp, vertical = 5.dp),
        color = colors.surface.copy(alpha = 0.9f),
        shape = RoundedCornerShape(14.dp),
        border = BorderStroke(1.dp, colors.hairline),
    ) {
        Row(
            modifier = Modifier.padding(horizontal = 14.dp, vertical = 12.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Column(
                modifier = Modifier.weight(1f),
                verticalArrangement = Arrangement.spacedBy(7.dp),
            ) {
                Text(
                    text = download.title,
                    style = MaterialTheme.typography.titleSmall,
                    color = MaterialTheme.colorScheme.onBackground,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                Text(
                    text = status,
                    style = MaterialTheme.typography.labelSmall,
                    color = if (failed) colors.danger else MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                )
                if (download.status == DownloadStatus.Downloading ||
                    download.status == DownloadStatus.Importing
                ) {
                    ThinProgress(
                        fraction = if (download.status == DownloadStatus.Importing) {
                            1f
                        } else {
                            download.progress.coerceIn(0f, 1f)
                        },
                        modifier = Modifier
                            .fillMaxWidth()
                            .height(4.dp),
                    )
                }
            }
            if (failed) {
                CircleIconButton(
                    icon = Icons.Rounded.Refresh,
                    contentDescription = "Reintentar",
                    onClick = onRetry,
                    size = 32.dp,
                    iconSize = 17.dp,
                    background = colors.surfaceHigh,
                    tint = colors.accent,
                )
            }
            CircleIconButton(
                icon = Icons.Rounded.Close,
                contentDescription = if (failed) "Descartar" else "Cancelar",
                onClick = onCancel,
                size = 32.dp,
                iconSize = 17.dp,
                background = colors.surfaceHigh,
                tint = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
}

private fun formatSize(bytes: Long): String = when {
    bytes >= 1_000_000_000 -> String.format("%.1f GB", bytes / 1_000_000_000.0)
    bytes >= 1_000_000 -> String.format("%.0f MB", bytes / 1_000_000.0)
    bytes >= 1_000 -> String.format("%.0f KB", bytes / 1_000.0)
    else -> "$bytes B"
}

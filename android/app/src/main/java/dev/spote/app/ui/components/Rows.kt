package dev.spote.app.ui.components

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.CheckCircle
import androidx.compose.material.icons.rounded.DownloadDone
import androidx.compose.material.icons.rounded.MoreHoriz
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.spote.app.model.Album
import dev.spote.app.model.Cover
import dev.spote.app.model.Genre
import dev.spote.app.model.Playlist
import dev.spote.app.model.Room
import dev.spote.app.model.Track
import dev.spote.app.ui.theme.LocalSpoteColors
import dev.spote.app.util.asTrackDuration

private val GlassRim = Color.White.copy(alpha = 0.07f)

/**
 * Acceso rápido de dos columnas: portada de 52dp pegada al borde, título a dos
 * líneas y una superficie apenas teñida de acento. Es la fila de "pon esto ya".
 */
@Composable
fun QuickPlayTile(
    title: String,
    cover: Cover,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    isPlaying: Boolean = false,
) {
    val colors = LocalSpoteColors.current
    val shape = RoundedCornerShape(10.dp)
    val tint = remember(colors.surfaceHigh, colors.accent) {
        lerp(colors.surfaceHigh, colors.accent, 0.10f)
    }
    Row(
        modifier = modifier
            .height(52.dp)
            .clip(shape)
            .background(tint)
            .border(1.dp, GlassRim, shape)
            .clickable(onClick = onClick),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(
            modifier = Modifier
                .size(52.dp)
                .clip(RoundedCornerShape(topStart = 10.dp, bottomStart = 10.dp)),
        ) {
            CoverArt(cover = cover, size = 52.dp, corner = 0.dp, labelSize = 16.sp)
        }
        Column(
            modifier = Modifier
                .weight(1f)
                .padding(horizontal = 10.dp),
            verticalArrangement = Arrangement.spacedBy(1.dp),
        ) {
            Text(
                text = title,
                style = MaterialTheme.typography.titleSmall.copy(fontWeight = FontWeight.SemiBold),
                color = colors.onBackground,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
            )
        }
        if (isPlaying) {
            PlayingEqualizerBars(
                isPlaying = true,
                color = colors.accent,
                modifier = Modifier.padding(end = 10.dp),
                height = 12.dp,
            )
        }
    }
}

@Composable
fun TrackRow(
    track: Track,
    onClick: () -> Unit,
    onMore: () -> Unit,
    modifier: Modifier = Modifier,
    isPlaying: Boolean = false,
    showCover: Boolean = true,
    showAlbum: Boolean = false,
) {
    val colors = LocalSpoteColors.current
    val openArtist = LocalArtistNavigation.current
    Row(
        modifier = modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(10.dp))
            .background(if (isPlaying) colors.accent.copy(alpha = 0.09f) else Color.Transparent)
            .clickable(onClick = onClick)
            .padding(horizontal = 12.dp, vertical = 7.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        if (showCover) {
            CoverArt(
                cover = track.cover,
                size = 48.dp,
                corner = 9.dp,
                labelSize = 14.sp,
                shadowElevation = if (isPlaying) 4.dp else 0.dp,
            )
        }
        Column(modifier = Modifier.weight(1f)) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                if (isPlaying) {
                    PlayingEqualizerBars(
                        isPlaying = true,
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
                if (track.explicit) ExplicitBadge()
            }
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                Text(
                    text = buildString {
                        append(track.artist)
                        if (showAlbum) {
                            track.album?.takeIf { it.isNotBlank() }?.let { append("  ·  $it") }
                        }
                        track.sourceLabel?.let { append("  ·  $it") }
                    },
                    style = MaterialTheme.typography.bodyMedium,
                    color = colors.onSurfaceVariant,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier
                        .weight(1f, fill = false)
                        .then(
                            if (openArtist != null) {
                                Modifier.clickable { openArtist(track.artist.primaryArtist()) }
                            } else {
                                Modifier
                            },
                        ),
                )
                DownloadBadge(track.downloaded, colors.accent)
            }
        }
        Text(
            text = track.durationMs.asTrackDuration(),
            style = MaterialTheme.typography.labelMedium,
            color = colors.onSurfaceVariant,
        )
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

@Composable
fun AlbumTrackRow(
    track: Track,
    index: Int,
    onClick: () -> Unit,
    onMore: () -> Unit,
    modifier: Modifier = Modifier,
    isPlaying: Boolean = false,
) {
    val colors = LocalSpoteColors.current
    val openArtist = LocalArtistNavigation.current
    Row(
        modifier = modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(10.dp))
            .background(if (isPlaying) colors.accent.copy(alpha = 0.09f) else Color.Transparent)
            .clickable(onClick = onClick)
            .padding(horizontal = 14.dp, vertical = 9.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Box(modifier = Modifier.width(24.dp), contentAlignment = Alignment.CenterStart) {
            if (isPlaying) {
                PlayingEqualizerBars(
                    isPlaying = true,
                    color = colors.accent,
                    height = 13.dp,
                    barWidth = 2.dp,
                )
            } else {
                Text(
                    text = index.toString().padStart(2, '0'),
                    style = MaterialTheme.typography.labelMedium,
                    color = colors.onSurfaceVariant,
                )
            }
        }
        Column(modifier = Modifier.weight(1f)) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                Text(
                    text = track.title,
                    style = MaterialTheme.typography.titleMedium,
                    color = if (isPlaying) colors.accent else colors.onBackground,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f, fill = false),
                )
                if (track.explicit) ExplicitBadge()
            }
            Text(
                text = track.artist,
                style = MaterialTheme.typography.bodySmall,
                color = colors.onSurfaceVariant,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = if (openArtist != null) {
                    Modifier.clickable { openArtist(track.artist.primaryArtist()) }
                } else {
                    Modifier
                },
            )
        }
        if (track.downloaded) {
            Icon(
                imageVector = Icons.Rounded.CheckCircle,
                contentDescription = "Descargada",
                tint = colors.success,
                modifier = Modifier.size(15.dp),
            )
        }
        Text(
            text = track.durationMs.asTrackDuration(),
            style = MaterialTheme.typography.labelMedium,
            color = colors.onSurfaceVariant,
        )
        CircleIconButton(
            icon = Icons.Rounded.MoreHoriz,
            contentDescription = "Más opciones",
            onClick = onMore,
            size = 30.dp,
            iconSize = 17.dp,
            tint = colors.onSurfaceVariant,
        )
    }
}

@Composable
fun CollectionRow(
    cover: Cover,
    title: String,
    subtitle: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    badge: String? = null,
) {
    val colors = LocalSpoteColors.current
    Row(
        modifier = modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(10.dp))
            .clickable(onClick = onClick)
            .padding(horizontal = 16.dp, vertical = 7.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        CoverArt(cover = cover, size = 54.dp, corner = 8.dp, labelSize = 15.sp)
        Column(modifier = Modifier.weight(1f)) {
            Text(
                text = title,
                style = MaterialTheme.typography.titleMedium,
                color = colors.onBackground,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            Text(
                text = subtitle,
                style = MaterialTheme.typography.bodyMedium,
                color = colors.onSurfaceVariant,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
        if (badge != null) {
            Box(
                modifier = Modifier
                    .clip(RoundedCornerShape(50))
                    .background(colors.surfaceHigh)
                    .border(1.dp, GlassRim, RoundedCornerShape(50))
                    .padding(horizontal = 8.dp, vertical = 4.dp),
            ) {
                Text(
                    text = badge,
                    style = MaterialTheme.typography.labelSmall,
                    color = colors.accent,
                )
            }
        }
    }
}

/**
 * Tarjeta de colección. Con `width = null` ocupa el ancho disponible y la
 * portada se expande a 1:1, que es lo que quiere una rejilla de dos columnas.
 */
@Composable
fun RecentCard(
    track: Track,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    width: Dp? = 148.dp,
) {
    CardShell(
        title = track.title,
        subtitle = track.artist,
        cover = track.cover,
        onClick = onClick,
        modifier = modifier,
        width = width,
        labelSize = 30.sp,
    )
}

@Composable
fun AlbumCard(
    album: Album,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    width: Dp? = 148.dp,
) {
    CardShell(
        title = album.title,
        subtitle = album.artist,
        cover = album.cover,
        onClick = onClick,
        modifier = modifier,
        width = width,
        labelSize = 28.sp,
    )
}

@Composable
fun PlaylistCard(
    playlist: Playlist,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    width: Dp? = 148.dp,
) {
    CardShell(
        title = playlist.name,
        subtitle = "${playlist.trackCount} canciones",
        cover = playlist.cover,
        onClick = onClick,
        modifier = modifier,
        width = width,
        labelSize = 28.sp,
    )
}

@Composable
private fun CardShell(
    title: String,
    subtitle: String,
    cover: Cover,
    onClick: () -> Unit,
    modifier: Modifier,
    width: Dp?,
    labelSize: TextUnit,
) {
    val colors = LocalSpoteColors.current
    Column(
        modifier = modifier
            .then(if (width != null) Modifier.width(width) else Modifier.fillMaxWidth())
            .clip(RoundedCornerShape(14.dp))
            .clickable(onClick = onClick)
            .padding(bottom = 4.dp),
        verticalArrangement = Arrangement.spacedBy(7.dp),
    ) {
        CoverArt(
            cover = cover,
            size = width ?: 0.dp,
            corner = 14.dp,
            labelSize = labelSize,
            shadowElevation = 6.dp,
            fillWidth = width == null,
        )
        Text(
            text = title,
            style = MaterialTheme.typography.titleMedium,
            color = colors.onBackground,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.padding(horizontal = 2.dp),
        )
        Text(
            text = subtitle,
            style = MaterialTheme.typography.bodySmall,
            color = colors.onSurfaceVariant,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.padding(horizontal = 2.dp),
        )
    }
}

@Composable
fun GenreCard(genre: Genre, onClick: () -> Unit, modifier: Modifier = Modifier) {
    val shape = RoundedCornerShape(14.dp)
    Box(
        modifier = modifier
            .height(86.dp)
            .clip(shape)
            .background(Brush.linearGradient(listOf(genre.cover.start, genre.cover.end)))
            .border(1.dp, GlassRim, shape)
            .clickable(onClick = onClick)
            .padding(13.dp),
    ) {
        Box(
            modifier = Modifier
                .size(46.dp)
                .align(Alignment.BottomEnd)
                .clip(CircleShape)
                .background(Color.White.copy(alpha = 0.10f)),
        )
        Text(
            text = genre.name,
            style = MaterialTheme.typography.titleLarge.copy(fontWeight = FontWeight.Bold),
            color = Color.White,
            maxLines = 2,
            overflow = TextOverflow.Ellipsis,
        )
    }
}

@Composable
fun RoomCard(room: Room, onClick: () -> Unit, modifier: Modifier = Modifier) {
    val colors = LocalSpoteColors.current
    val shape = RoundedCornerShape(16.dp)
    Column(
        modifier = modifier
            .width(286.dp)
            .clip(shape)
            .background(colors.surface)
            .border(1.dp, GlassRim, shape)
            .clickable(onClick = onClick)
            .padding(14.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            if (room.live) {
                LiveDot(pulse = true)
                Spacer(Modifier.width(7.dp))
            }
            Text(
                text = room.name,
                style = MaterialTheme.typography.titleMedium,
                color = colors.onBackground,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f),
            )
            Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                room.members.take(3).forEach { member ->
                    Avatar(
                        name = member,
                        size = 24.dp,
                        imageUri = room.memberAvatars[member],
                    )
                }
            }
        }
        room.nowPlaying?.let { track ->
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                CoverArt(cover = track.cover, size = 38.dp, corner = 7.dp, labelSize = 12.sp)
                Column(modifier = Modifier.weight(1f)) {
                    Text(
                        text = track.title,
                        style = MaterialTheme.typography.titleSmall,
                        color = colors.onBackground,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                    Text(
                        text = track.artist,
                        style = MaterialTheme.typography.bodySmall,
                        color = colors.onSurfaceVariant,
                        maxLines = 1,
                    )
                }
                PlayingEqualizerBars(
                    isPlaying = room.live,
                    color = colors.accent,
                    height = 14.dp,
                )
            }
        }
    }
}

@Composable
fun ArtistCircle(name: String, cover: Cover, onClick: () -> Unit, modifier: Modifier = Modifier) {
    val colors = LocalSpoteColors.current
    Column(
        modifier = modifier
            .width(112.dp)
            .clip(RoundedCornerShape(12.dp))
            .clickable(onClick = onClick),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(7.dp),
    ) {
        Box(
            modifier = Modifier
                .size(98.dp)
                .clip(CircleShape)
                .border(1.dp, GlassRim, CircleShape),
            contentAlignment = Alignment.Center,
        ) {
            CoverArt(cover = cover, size = 96.dp, corner = 48.dp, labelSize = 26.sp)
        }
        Text(
            text = name,
            style = MaterialTheme.typography.titleSmall,
            color = colors.onBackground,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
    }
}

@Composable
private fun ExplicitBadge(modifier: Modifier = Modifier) {
    val colors = LocalSpoteColors.current
    Box(
        modifier = modifier
            .size(13.dp)
            .clip(RoundedCornerShape(3.dp))
            .background(colors.onSurfaceVariant.copy(alpha = 0.18f)),
        contentAlignment = Alignment.Center,
    ) {
        Text(
            text = "E",
            style = MaterialTheme.typography.labelSmall.copy(
                fontSize = 8.sp,
                fontWeight = FontWeight.Bold,
            ),
            color = colors.onSurfaceVariant,
        )
    }
}

@Composable
private fun DownloadBadge(downloaded: Boolean, color: Color) {
    if (!downloaded) return
    Icon(
        imageVector = Icons.Rounded.DownloadDone,
        contentDescription = "Descargada",
        tint = color,
        modifier = Modifier.size(15.dp),
    )
}

private fun String.primaryArtist(): String {
    val lower = lowercase()
    val cut = listOf(",", " feat. ", " featuring ").map { lower.indexOf(it) }
        .filter { it >= 0 }
        .minOrNull()
    return if (cut == null) trim() else substring(0, cut).trim()
}

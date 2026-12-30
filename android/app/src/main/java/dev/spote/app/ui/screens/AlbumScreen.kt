package dev.spote.app.ui.screens

import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.spring
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Download
import androidx.compose.material.icons.rounded.Favorite
import androidx.compose.material.icons.rounded.FavoriteBorder
import androidx.compose.material.icons.rounded.Pause
import androidx.compose.material.icons.rounded.PlayArrow
import androidx.compose.material.icons.rounded.Shuffle
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.spote.app.model.Album
import dev.spote.app.model.PlayerState
import dev.spote.app.model.Track
import dev.spote.app.ui.components.AlbumTrackRow
import dev.spote.app.ui.components.AppBackground
import dev.spote.app.ui.components.CircleIconButton
import dev.spote.app.ui.components.CoverArt
import dev.spote.app.ui.components.LocalArtistNavigation
import dev.spote.app.ui.components.SectionHeader
import dev.spote.app.ui.components.SubtlePill
import dev.spote.app.ui.components.TopBar
import dev.spote.app.ui.theme.LocalSpoteColors
import dev.spote.app.util.asAlbumDuration

@Composable
fun AlbumScreen(
    album: Album,
    player: PlayerState,
    onBack: () -> Unit,
    onPlay: () -> Unit,
    onShuffle: () -> Unit,
    onPlayTrack: (Track) -> Unit,
    onMore: (Track) -> Unit,
    onDownload: () -> Unit,
    onLike: () -> Unit,
    isFavorite: Boolean = false,
    modifier: Modifier = Modifier,
    playingTrackKey: String? = null,
    isPlaying: Boolean = false,
) {
    val colors = LocalSpoteColors.current
    val openArtist = LocalArtistNavigation.current
    /**
     * Con [playingTrackKey] la pantalla no lee la posición del reproductor: deja
     * de recomponerse en cada tick de 500ms y solo cambia al cambiar de pista.
     */
    val activeKey = playingTrackKey ?: player.track?.key
    val activePlaying = if (playingTrackKey != null) isPlaying else player.isPlaying
    val albumPlaying = activePlaying && album.tracks.any { it.key == activeKey }
    val meta = remember(album) { albumMeta(album) }

    AppBackground(
        accentStart = album.cover.start,
        cover = album.cover,
    ) {
        LazyColumn(
            modifier = modifier.fillMaxSize(),
            contentPadding = PaddingValues(bottom = 32.dp),
        ) {
            item(key = "topbar", contentType = "bar") {
                TopBar(onBack = onBack)
            }
            item(key = "header", contentType = "header") {
                Column(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalAlignment = Alignment.CenterHorizontally,
                ) {
                    CoverArt(
                        cover = album.cover,
                        size = 220.dp,
                        corner = 18.dp,
                        labelSize = 58.sp,
                        shadowElevation = 20.dp,
                        ambientGlow = true,
                    )
                    Spacer(Modifier.height(22.dp))
                    Text(
                        text = album.title,
                        style = MaterialTheme.typography.headlineLarge,
                        color = MaterialTheme.colorScheme.onBackground,
                        textAlign = TextAlign.Center,
                        modifier = Modifier.padding(horizontal = 24.dp),
                    )
                    Spacer(Modifier.height(6.dp))
                    Text(
                        text = album.artist,
                        style = MaterialTheme.typography.titleMedium,
                        color = colors.accent,
                        textAlign = TextAlign.Center,
                        maxLines = 1,
                        modifier = Modifier
                            .padding(horizontal = 24.dp)
                            .then(
                                if (openArtist != null) {
                                    Modifier.clickable { openArtist(album.artist) }
                                } else {
                                    Modifier
                                },
                            ),
                    )
                    Spacer(Modifier.height(12.dp))
                    MetaPill(text = meta)
                    Spacer(Modifier.height(20.dp))
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .padding(horizontal = 20.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(10.dp),
                    ) {
                        HeroPlayPill(
                            label = if (albumPlaying) "Pausar" else "Reproducir",
                            isPlaying = albumPlaying,
                            onClick = onPlay,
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
                            icon = Icons.Rounded.Download,
                            contentDescription = "Descargar álbum",
                            onClick = onDownload,
                            size = 40.dp,
                            iconSize = 20.dp,
                            background = colors.surfaceHigh,
                            tint = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                        CircleIconButton(
                            icon = if (isFavorite) {
                                Icons.Rounded.Favorite
                            } else {
                                Icons.Rounded.FavoriteBorder
                            },
                            contentDescription = if (isFavorite) {
                                "Quitar álbum de favoritos"
                            } else {
                                "Añadir álbum a favoritos"
                            },
                            onClick = onLike,
                            size = 40.dp,
                            iconSize = 20.dp,
                            background = colors.surfaceHigh,
                            tint = if (isFavorite) {
                                colors.accent
                            } else {
                                MaterialTheme.colorScheme.onSurfaceVariant
                            },
                        )
                        Spacer(Modifier.weight(1f))
                    }
                }
            }
            item(key = "tracks-title", contentType = "title") {
                SectionHeader(title = "Canciones")
            }
            itemsIndexed(
                items = album.tracks,
                key = { index, track -> "${index}_${track.key}" },
                contentType = { _, _ -> "track" },
            ) { index, track ->
                AlbumTrackRow(
                    track = track,
                    index = index + 1,
                    onClick = { onPlayTrack(track) },
                    onMore = { onMore(track) },
                    isPlaying = activePlaying && track.key == activeKey,
                )
            }
        }
    }
}

/** Píldora de metadatos: año, número de canciones y duración, sin inventar iconos. */
@Composable
private fun MetaPill(text: String) {
    val colors = LocalSpoteColors.current
    if (text.isBlank()) return
    Surface(
        color = colors.surface.copy(alpha = 0.72f),
        shape = RoundedCornerShape(50),
        border = BorderStroke(1.dp, colors.hairline),
        modifier = Modifier.padding(horizontal = 24.dp),
    ) {
        Text(
            text = text,
            style = MaterialTheme.typography.labelMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            maxLines = 1,
            modifier = Modifier.padding(horizontal = 14.dp, vertical = 7.dp),
        )
    }
}

private fun albumMeta(album: Album): String = buildString {
    if (album.year > 0) append("${album.year}  ·  ")
    append("${album.tracks.size} canciones")
    if (album.durationMs > 0L) append("  ·  ${album.durationMs.asAlbumDuration()}")
}

/**
 * CTA principal del héroe: ancho completo, contenido centrado y el mismo brillo
 * del acento que el resto de la app. Ancho completo porque es la acción obvia
 * de la pantalla y debe alcanzarse con el pulgar.
 */
@Composable
internal fun HeroPlayPill(
    label: String,
    isPlaying: Boolean,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = LocalSpoteColors.current
    val interaction = remember { MutableInteractionSource() }
    val pressed by interaction.collectIsPressedAsState()
    val scale by animateFloatAsState(
        targetValue = if (pressed) 0.97f else 1f,
        animationSpec = spring(dampingRatio = 0.6f, stiffness = Spring.StiffnessMediumLow),
        label = "hero-play-scale",
    )
    val glow = remember(colors.accent) { colors.accent.copy(alpha = 0.42f) }
    val shape = RoundedCornerShape(50)
    Row(
        modifier = modifier
            .graphicsLayer {
                scaleX = scale
                scaleY = scale
            }
            .shadow(
                elevation = 12.dp,
                shape = shape,
                clip = false,
                ambientColor = glow,
                spotColor = glow,
            )
            .clip(shape)
            .background(colors.accent)
            .clickable(
                interactionSource = interaction,
                indication = null,
                onClick = onClick,
            )
            .padding(horizontal = 16.dp, vertical = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.Center,
    ) {
        Icon(
            imageVector = if (isPlaying) Icons.Rounded.Pause else Icons.Rounded.PlayArrow,
            contentDescription = null,
            tint = colors.accentInk,
            modifier = Modifier.size(19.dp),
        )
        Spacer(Modifier.width(8.dp))
        Text(
            text = label,
            style = MaterialTheme.typography.labelLarge.copy(fontWeight = FontWeight.Bold),
            color = colors.accentInk,
            maxLines = 1,
        )
    }
}

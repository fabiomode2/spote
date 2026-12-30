package dev.spote.app.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Add
import androidx.compose.material.icons.rounded.DownloadDone
import androidx.compose.material.icons.rounded.FavoriteBorder
import androidx.compose.material.icons.rounded.GridView
import androidx.compose.material.icons.rounded.LibraryMusic
import androidx.compose.material.icons.rounded.Search
import androidx.compose.material.icons.rounded.ViewList
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.spote.app.model.Album
import dev.spote.app.model.Cover
import dev.spote.app.model.LibraryFilter
import dev.spote.app.model.LibraryState
import dev.spote.app.model.Playlist
import dev.spote.app.model.Track
import dev.spote.app.ui.components.AlbumCard
import dev.spote.app.ui.components.AppBackground
import dev.spote.app.ui.components.CircleIconButton
import dev.spote.app.ui.components.CollectionRow
import dev.spote.app.ui.components.EmptyState
import dev.spote.app.ui.components.FilterChips
import dev.spote.app.ui.components.OfflineBanner
import dev.spote.app.ui.components.SectionHeader
import dev.spote.app.ui.components.SpoteHeader
import dev.spote.app.ui.components.SubtlePill
import dev.spote.app.ui.components.TrackRow
import dev.spote.app.ui.theme.LocalSpoteColors

@Composable
fun LibraryScreen(
    state: LibraryState,
    onFilter: (LibraryFilter) -> Unit,
    onToggleGrid: () -> Unit,
    onPlayTrack: (Track) -> Unit,
    onMore: (Track) -> Unit,
    onOpenAlbum: (Album) -> Unit,
    onOpenPlaylist: (Playlist) -> Unit,
    onOpenDownloads: () -> Unit,
    onOpenSearch: () -> Unit,
    onOpenArtist: (String) -> Unit,
    onCreatePlaylist: () -> Unit = {},
    onImport: () -> Unit = {},
    userName: String = "",
    avatarUri: String? = null,
    onOpenSettings: () -> Unit = {},
    modifier: Modifier = Modifier,
    isOffline: Boolean = false,
    playingTrackKey: String? = null,
    isPlaying: Boolean = false,
) {
    val colors = LocalSpoteColors.current
    val filters = LibraryFilter.entries
    val artists = remember(state.tracks) { state.tracks.map { it.artist }.distinct().sorted() }
    val downloaded = remember(state.tracks) { state.tracks.filter { it.downloaded } }
    val favorites = remember(state.tracks) { state.tracks.filter { it.favorite } }
    /** Una sola pasada por las pistas: antes cada fila de artista recorría la lista entera. */
    val artistCovers = remember(state.tracks) {
        val covers = HashMap<String, Cover>(artists.size)
        state.tracks.forEach { track -> covers.putIfAbsent(track.artist, track.cover) }
        covers
    }
    val albumRows = remember(state.albums) { state.albums.chunked(2) }
    val playlistLabel = countLabel(state.filter, state, artists.size, downloaded.size, favorites.size)

    AppBackground(
        cover = state.albums.firstOrNull()?.cover ?: state.tracks.firstOrNull()?.cover,
    ) {
        Column(modifier = modifier.fillMaxSize()) {
            Column(modifier = Modifier.fillMaxWidth()) {
                SpoteHeader(
                    title = "Tu biblioteca",
                    userName = userName,
                    avatarUri = avatarUri,
                    onOpenSettings = onOpenSettings,
                    actions = {
                        CircleIconButton(
                            icon = Icons.Rounded.Search,
                            contentDescription = "Buscar",
                            onClick = onOpenSearch,
                            tint = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                        CircleIconButton(
                            icon = Icons.Rounded.Add,
                            contentDescription = "Importar música",
                            onClick = onImport,
                            tint = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    },
                )
                if (isOffline) {
                    OfflineBanner(modifier = Modifier.padding(horizontal = 20.dp, vertical = 4.dp))
                }
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(horizontal = 20.dp, vertical = 8.dp),
                    horizontalArrangement = Arrangement.spacedBy(10.dp),
                ) {
                    QuickAccessCard(
                        icon = Icons.Rounded.FavoriteBorder,
                        title = "Favoritas",
                        subtitle = "${favorites.size} canciones",
                        tint = colors.accent,
                        onClick = { onFilter(LibraryFilter.Favorites) },
                        modifier = Modifier.weight(1f),
                    )
                    QuickAccessCard(
                        icon = Icons.Rounded.DownloadDone,
                        title = "Descargas",
                        subtitle = "${state.downloadedCount} · ${state.storageLabel}",
                        tint = colors.success,
                        onClick = onOpenDownloads,
                        modifier = Modifier.weight(1f),
                    )
                }
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(start = 20.dp, end = 20.dp, bottom = 8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    SubtlePill(
                        text = "Nueva playlist",
                        icon = Icons.Rounded.Add,
                        onClick = onCreatePlaylist,
                    )
                    Spacer(Modifier.weight(1f))
                }
                FilterChips(
                    labels = filters.map { it.label },
                    selected = state.filter.label,
                    onSelect = { label -> filters.firstOrNull { it.label == label }?.let(onFilter) },
                )
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(horizontal = 20.dp, vertical = 8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(10.dp),
                ) {
                    Text(
                        text = playlistLabel,
                        style = MaterialTheme.typography.labelMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.weight(1f),
                    )
                    SubtlePill(
                        text = if (state.isGrid) "Lista" else "Cuadrícula",
                        icon = if (state.isGrid) Icons.Rounded.ViewList else Icons.Rounded.GridView,
                        onClick = onToggleGrid,
                    )
                }
            }

            LazyColumn(
                modifier = Modifier.fillMaxSize(),
                contentPadding = PaddingValues(bottom = 28.dp),
            ) {
                when (state.filter) {
                    LibraryFilter.All -> {
                        if (state.playlists.isEmpty() && state.albums.isEmpty()) {
                            item(key = "empty", contentType = "empty") {
                                EmptyState(
                                    icon = Icons.Rounded.LibraryMusic,
                                    title = "Biblioteca vacía",
                                    text = "Importa audio o busca en el catálogo: lo que guardes vive aquí.",
                                )
                            }
                        }
                        if (state.playlists.isNotEmpty()) {
                            item(key = "playlists-title", contentType = "title") {
                                SectionHeader(title = "Playlists")
                            }
                            items(
                                items = state.playlists,
                                key = { "playlist-${it.id}" },
                                contentType = { "collection" },
                            ) { playlist ->
                                CollectionRow(
                                    cover = playlist.cover,
                                    title = playlist.name,
                                    subtitle = "${playlist.trackCount} canciones",
                                    onClick = { onOpenPlaylist(playlist) },
                                )
                            }
                        }
                        if (albumRows.isNotEmpty()) {
                            item(key = "albums-title", contentType = "title") {
                                SectionHeader(title = "Álbumes")
                            }
                            itemsIndexed(
                                items = albumRows,
                                key = { index, row -> "albums-$index-${row.joinToString("|") { it.id }}" },
                                contentType = { _, _ -> "album-row" },
                            ) { _, row -> AlbumGridRow(row = row, onOpenAlbum = onOpenAlbum) }
                        }
                    }

                    LibraryFilter.Playlists -> {
                        if (state.playlists.isEmpty()) {
                            item(key = "no-playlists", contentType = "empty") {
                                EmptyState(
                                    icon = Icons.Rounded.Add,
                                    title = "Sin playlists",
                                    text = "Crea una y ordena tu biblioteca a tu manera.",
                                )
                            }
                        }
                        items(
                            items = state.playlists,
                            key = { "playlist-${it.id}" },
                            contentType = { "collection" },
                        ) { playlist ->
                            CollectionRow(
                                cover = playlist.cover,
                                title = playlist.name,
                                subtitle = "${playlist.trackCount} canciones",
                                onClick = { onOpenPlaylist(playlist) },
                            )
                        }
                    }

                    LibraryFilter.Albums -> {
                        if (state.albums.isEmpty()) {
                            item(key = "no-albums", contentType = "empty") {
                                EmptyState(
                                    icon = Icons.Rounded.LibraryMusic,
                                    title = "Sin álbumes",
                                    text = "Los discos que importes o guardes aparecerán aquí.",
                                )
                            }
                        } else if (state.isGrid) {
                            itemsIndexed(
                                items = albumRows,
                                key = { index, row -> "albums-grid-$index-${row.joinToString("|") { it.id }}" },
                                contentType = { _, _ -> "album-row" },
                            ) { _, row -> AlbumGridRow(row = row, onOpenAlbum = onOpenAlbum) }
                        } else {
                            items(
                                items = state.albums,
                                key = { "album-${it.id}" },
                                contentType = { "collection" },
                            ) { album ->
                                CollectionRow(
                                    cover = album.cover,
                                    title = album.title,
                                    subtitle = "${album.artist} · ${album.year}",
                                    onClick = { onOpenAlbum(album) },
                                )
                            }
                        }
                    }

                    LibraryFilter.Artists -> {
                        if (artists.isEmpty()) {
                            item(key = "no-artists", contentType = "empty") {
                                EmptyState(
                                    icon = Icons.Rounded.LibraryMusic,
                                    title = "Sin artistas",
                                    text = "Cuando tengas canciones, sus artistas se listan aquí.",
                                )
                            }
                        }
                        items(
                            items = artists,
                            key = { "artist-$it" },
                            contentType = { "collection" },
                        ) { artist ->
                            CollectionRow(
                                cover = artistCovers[artist] ?: Cover(
                                    start = Color(0xFF3A3A42),
                                    end = Color(0xFF15151A),
                                    label = artist.take(1).uppercase(),
                                ),
                                title = artist,
                                subtitle = "Artista",
                                onClick = { onOpenArtist(artist) },
                            )
                        }
                    }

                    LibraryFilter.Favorites -> {
                        if (favorites.isEmpty()) {
                            item(key = "no-favorites", contentType = "empty") {
                                EmptyState(
                                    icon = Icons.Rounded.FavoriteBorder,
                                    title = "Sin favoritas",
                                    text = "Marca el corazón en una canción y la encontrarás aquí.",
                                )
                            }
                        }
                        items(
                            items = favorites,
                            key = { "fav-${it.key}" },
                            contentType = { "track" },
                        ) { track ->
                            TrackRow(
                                track = track,
                                onClick = { onPlayTrack(track) },
                                onMore = { onMore(track) },
                                isPlaying = isPlaying && track.key == playingTrackKey,
                            )
                        }
                    }

                    LibraryFilter.Downloaded -> {
                        if (downloaded.isEmpty()) {
                            item(key = "no-downloads", contentType = "empty") {
                                EmptyState(
                                    icon = Icons.Rounded.LibraryMusic,
                                    title = "Sin descargas",
                                    text = "Las canciones que guardes aparecerán aquí, listas para sonar sin conexión.",
                                )
                            }
                        }
                        items(
                            items = downloaded,
                            key = { "dl-${it.key}" },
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
        }
    }
}

private fun countLabel(
    filter: LibraryFilter,
    state: LibraryState,
    artistCount: Int,
    downloadedCount: Int,
    favoriteCount: Int,
): String = when (filter) {
    LibraryFilter.All -> "${state.playlists.size + state.albums.size} colecciones"
    LibraryFilter.Playlists -> "${state.playlists.size} playlists"
    LibraryFilter.Albums -> "${state.albums.size} álbumes"
    LibraryFilter.Artists -> "$artistCount artistas"
    LibraryFilter.Downloaded -> "$downloadedCount canciones offline"
    LibraryFilter.Favorites -> "$favoriteCount canciones"
}

/** Fila de rejilla de dos columnas: ancho completo, portada 1:1 y sin huecos raros. */
@Composable
private fun AlbumGridRow(row: List<Album>, onOpenAlbum: (Album) -> Unit) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 20.dp, vertical = 4.dp),
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        row.forEach { album ->
            AlbumCard(
                album = album,
                onClick = { onOpenAlbum(album) },
                width = null,
                modifier = Modifier.weight(1f),
            )
        }
        if (row.size == 1) {
            Spacer(Modifier.weight(1f))
        }
    }
}

/**
 * Acceso fijo de la biblioteca: icono teñido, título y dato útil. Compacto a
 * propósito para que las canciones empiecen a verse sin hacer scroll.
 */
@Composable
private fun QuickAccessCard(
    icon: ImageVector,
    title: String,
    subtitle: String,
    tint: Color,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = LocalSpoteColors.current
    val shape = RoundedCornerShape(14.dp)
    Row(
        modifier = modifier
            .height(58.dp)
            .clip(shape)
            .background(colors.surface.copy(alpha = 0.88f))
            .border(1.dp, colors.hairline, shape)
            .clickable(onClick = onClick)
            .padding(horizontal = 11.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(9.dp),
    ) {
        Box(
            modifier = Modifier
                .size(32.dp)
                .clip(CircleShape)
                .background(tint.copy(alpha = 0.15f)),
            contentAlignment = Alignment.Center,
        ) {
            Icon(
                imageVector = icon,
                contentDescription = null,
                tint = tint,
                modifier = Modifier.size(17.dp),
            )
        }
        Column(
            modifier = Modifier.weight(1f),
            verticalArrangement = Arrangement.spacedBy(1.dp),
        ) {
            Text(
                text = title,
                style = MaterialTheme.typography.titleSmall.copy(fontWeight = FontWeight.SemiBold),
                color = colors.onBackground,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            Text(
                text = subtitle,
                style = MaterialTheme.typography.labelSmall,
                color = colors.onSurfaceVariant,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
    }
}

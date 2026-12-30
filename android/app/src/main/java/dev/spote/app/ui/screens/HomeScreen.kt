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
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Add
import androidx.compose.material.icons.rounded.DownloadDone
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import dev.spote.app.model.Album
import dev.spote.app.model.Cover
import dev.spote.app.model.HomeState
import dev.spote.app.model.Playlist
import dev.spote.app.model.Room
import dev.spote.app.model.Track
import dev.spote.app.ui.components.AccentPill
import dev.spote.app.ui.components.AlbumCard
import dev.spote.app.ui.components.AppBackground
import dev.spote.app.ui.components.EmptyState
import dev.spote.app.ui.components.FilterChips
import dev.spote.app.ui.components.OfflineBanner
import dev.spote.app.ui.components.PlaylistCard
import dev.spote.app.ui.components.QuickPlayTile
import dev.spote.app.ui.components.RecentCard
import dev.spote.app.ui.components.RoomCard
import dev.spote.app.ui.components.SectionHeader
import dev.spote.app.ui.components.SpoteHeader
import dev.spote.app.ui.components.TrackRow
import dev.spote.app.ui.theme.LocalSpoteColors

private const val CHIP_ALL = "Todo"
private const val CHIP_DOWNLOADS = "Descargas"
private const val CHIP_ROOMS = "Salas"
private const val CHIP_NEW = "Nuevo"

/** Entrada del acceso rápido: puede ser una pista, una playlist o un álbum. */
private data class QuickEntry(
    val key: String,
    val title: String,
    val cover: Cover,
    val track: Track? = null,
    val playlist: Playlist? = null,
    val album: Album? = null,
)

@Composable
fun HomeScreen(
    state: HomeState,
    onPlayTrack: (Track) -> Unit,
    onOpenAlbum: (Album) -> Unit,
    onOpenPlaylist: (Playlist) -> Unit,
    onOpenRoom: (Room) -> Unit,
    onOpenSettings: () -> Unit,
    onImport: () -> Unit = {},
    userName: String = "",
    avatarUri: String? = null,
    modifier: Modifier = Modifier,
    isOffline: Boolean = false,
    playingTrackKey: String? = null,
    isPlaying: Boolean = false,
    onOpenDownloads: (() -> Unit)? = null,
    onMore: ((Track) -> Unit)? = null,
) {
    val colors = LocalSpoteColors.current
    val chips = remember(state.chips) {
        state.chips.ifEmpty { listOf(CHIP_ALL, CHIP_DOWNLOADS, CHIP_ROOMS, CHIP_NEW) }
    }
    var selectedChip by rememberSaveable { mutableStateOf(chips.firstOrNull() ?: CHIP_ALL) }
    val chip = remember(selectedChip, chips) {
        if (chips.contains(selectedChip)) selectedChip else chips.firstOrNull() ?: CHIP_ALL
    }

    val downloadedRecent = remember(state.recent) { state.recent.filter { it.downloaded } }
    val downloadedAlbums = remember(state.albums) {
        state.albums.filter { album -> album.tracks.any { it.downloaded } }
    }

    val quickEntries = remember(chip, state.recent, state.playlists, state.albums, downloadedAlbums) {
        val entries = when (chip) {
            CHIP_DOWNLOADS -> downloadedAlbums.map { album ->
                QuickEntry("a-${album.id}", album.title, album.cover, album = album)
            }

            CHIP_NEW -> state.recent.map { track ->
                QuickEntry("t-${track.key}", track.title, track.cover, track = track)
            }

            CHIP_ROOMS -> emptyList()

            else -> state.recent.take(4).map { track ->
                QuickEntry("t-${track.key}", track.title, track.cover, track = track)
            } + state.playlists.map { playlist ->
                QuickEntry("p-${playlist.id}", playlist.name, playlist.cover, playlist = playlist)
            }
        }
        entries.take(6)
    }
    val quickRows = remember(quickEntries) { quickEntries.chunked(2) }

    val downloadedRows = remember(downloadedRecent) { downloadedRecent.chunked(2) }
    val albumRows = remember(state.albums) { state.albums.chunked(2) }

    AppBackground(
        accentStart = state.recent.firstOrNull()?.cover?.start ?: colors.coverStart,
        cover = state.recent.firstOrNull()?.cover,
    ) {
        LazyColumn(
            modifier = modifier.fillMaxSize(),
            contentPadding = PaddingValues(bottom = 28.dp),
        ) {
            item(key = "header", contentType = "header") {
                Column(modifier = Modifier.fillMaxWidth()) {
                    SpoteHeader(
                        title = if (chip == CHIP_ROOMS) "Salas" else "Inicio",
                        userName = userName,
                        avatarUri = avatarUri,
                        onOpenSettings = onOpenSettings,
                        subtitle = state.greeting.takeIf { it.isNotBlank() },
                    )
                    if (isOffline) {
                        OfflineBanner(
                            modifier = Modifier.padding(horizontal = 20.dp, vertical = 4.dp),
                        )
                    }
                    Spacer(Modifier.height(8.dp))
                    FilterChips(
                        labels = chips,
                        selected = chip,
                        onSelect = { selectedChip = it },
                    )
                }
            }

            if (quickRows.isNotEmpty()) {
                itemsIndexed(
                    items = quickRows,
                    key = { index, row -> "quick-$index-${row.joinToString("|") { it.key }}" },
                    contentType = { _, _ -> "quick-row" },
                ) { index, row ->
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .padding(
                                start = 20.dp,
                                end = 20.dp,
                                top = if (index == 0) 14.dp else 4.dp,
                                bottom = if (index == quickRows.lastIndex) 6.dp else 0.dp,
                            ),
                        horizontalArrangement = Arrangement.spacedBy(10.dp),
                    ) {
                        row.forEach { entry ->
                            QuickPlayTile(
                                title = entry.title,
                                cover = entry.cover,
                                onClick = {
                                    entry.track?.let(onPlayTrack)
                                    entry.playlist?.let(onOpenPlaylist)
                                    entry.album?.let(onOpenAlbum)
                                },
                                isPlaying = entry.track != null &&
                                    isPlaying &&
                                    entry.track.key == playingTrackKey,
                                modifier = Modifier.weight(1f),
                            )
                        }
                        if (row.size == 1) {
                            Spacer(Modifier.weight(1f))
                        }
                    }
                }
            }

            when (chip) {
                CHIP_ROOMS -> {
                    item(key = "rooms-title", contentType = "title") {
                        SectionHeader(title = "Salas en directo")
                    }
                    if (state.rooms.isEmpty()) {
                        item(key = "rooms-empty", contentType = "empty") {
                            EmptyState(
                                icon = Icons.Rounded.Add,
                                title = "Nadie está en sala",
                                text = "Cuando alguien abra una sala compartida aparecerá aquí, en directo.",
                            )
                        }
                    } else {
                        item(key = "rooms", contentType = "rooms") {
                            LazyRow(
                                contentPadding = PaddingValues(horizontal = 20.dp),
                                horizontalArrangement = Arrangement.spacedBy(12.dp),
                            ) {
                                items(state.rooms, key = { "room-${it.id}" }, contentType = { "room" }) { room ->
                                    RoomCard(room = room, onClick = { onOpenRoom(room) })
                                }
                            }
                        }
                    }
                }

                CHIP_DOWNLOADS -> {
                    item(key = "downloads-title", contentType = "title") {
                        SectionHeader(title = "Canciones descargadas")
                    }
                    if (downloadedRecent.isEmpty()) {
                        item(key = "downloads-empty", contentType = "empty") {
                            Column(modifier = Modifier.fillMaxWidth()) {
                                EmptyState(
                                    icon = Icons.Rounded.DownloadDone,
                                    title = "Nada descargado",
                                    text = "Descarga un álbum y sonará igual con el móvil en modo avión.",
                                )
                                if (onOpenDownloads != null) {
                                    AccentPill(
                                        text = "Ir a descargas",
                                        onClick = onOpenDownloads,
                                        icon = Icons.Rounded.DownloadDone,
                                        modifier = Modifier.padding(horizontal = 20.dp),
                                    )
                                }
                            }
                        }
                    } else {
                        items(
                            items = downloadedRecent,
                            key = { "dl-${it.key}" },
                            contentType = { "track" },
                        ) { track ->
                            TrackRow(
                                track = track,
                                onClick = { onPlayTrack(track) },
                                onMore = { onMore?.invoke(track) },
                                isPlaying = isPlaying && track.key == playingTrackKey,
                                showAlbum = true,
                            )
                        }
                    }
                }

                CHIP_NEW -> {
                    item(key = "new-albums-title", contentType = "title") {
                        SectionHeader(title = "Añadido recientemente")
                    }
                    if (albumRows.isEmpty()) {
                        item(key = "new-empty", contentType = "empty") {
                            EmptyLibraryCard(onImport = onImport)
                        }
                    } else {
                        itemsIndexed(
                            items = albumRows,
                            key = { index, row -> "new-albums-$index-${row.joinToString("|") { it.id }}" },
                            contentType = { _, _ -> "album-row" },
                        ) { _, row -> AlbumGridRow(row = row, onOpenAlbum = onOpenAlbum) }
                    }
                }

                else -> {
                    item(key = "recent-title", contentType = "title") {
                        SectionHeader(title = "Sigue escuchando")
                    }
                    if (state.recent.isEmpty()) {
                        item(key = "empty-library", contentType = "empty") {
                            EmptyLibraryCard(onImport = onImport)
                        }
                    } else {
                        item(key = "recent", contentType = "recent") {
                            LazyRow(
                                contentPadding = PaddingValues(horizontal = 20.dp),
                                horizontalArrangement = Arrangement.spacedBy(12.dp),
                            ) {
                                items(
                                    items = state.recent,
                                    key = { "recent-${it.key}" },
                                    contentType = { "recent-card" },
                                ) { track ->
                                    RecentCard(track = track, onClick = { onPlayTrack(track) })
                                }
                            }
                        }
                    }

                    if (state.rooms.isNotEmpty()) {
                        item(key = "rooms-title", contentType = "title") {
                            SectionHeader(title = "Tus salas")
                        }
                        item(key = "rooms", contentType = "rooms") {
                            LazyRow(
                                contentPadding = PaddingValues(horizontal = 20.dp),
                                horizontalArrangement = Arrangement.spacedBy(12.dp),
                            ) {
                                items(state.rooms, key = { "room-${it.id}" }, contentType = { "room" }) { room ->
                                    RoomCard(room = room, onClick = { onOpenRoom(room) })
                                }
                            }
                        }
                    }

                    if (state.playlists.isNotEmpty()) {
                        item(key = "playlists-title", contentType = "title") {
                            SectionHeader(title = "Tus playlists")
                        }
                        item(key = "playlists", contentType = "playlists") {
                            LazyRow(
                                contentPadding = PaddingValues(horizontal = 20.dp),
                                horizontalArrangement = Arrangement.spacedBy(12.dp),
                            ) {
                                items(
                                    items = state.playlists,
                                    key = { "playlist-${it.id}" },
                                    contentType = { "playlist-card" },
                                ) { playlist ->
                                    PlaylistCard(
                                        playlist = playlist,
                                        onClick = { onOpenPlaylist(playlist) },
                                    )
                                }
                            }
                        }
                    }

                    if (albumRows.isNotEmpty()) {
                        item(key = "albums-title", contentType = "title") {
                            SectionHeader(title = "Añadido recientemente")
                        }
                        itemsIndexed(
                            items = albumRows,
                            key = { index, row -> "albums-$index-${row.joinToString("|") { it.id }}" },
                            contentType = { _, _ -> "album-row" },
                        ) { _, row -> AlbumGridRow(row = row, onOpenAlbum = onOpenAlbum) }
                    }
                }
            }
        }
    }
}

/** Fila de rejilla de dos columnas: las tarjetas se reparten el ancho disponible. */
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

@Composable
private fun EmptyLibraryCard(onImport: () -> Unit) {
    val colors = LocalSpoteColors.current
    Surface(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 20.dp, vertical = 6.dp),
        color = colors.surface,
        shape = RoundedCornerShape(18.dp),
        border = BorderStroke(1.dp, colors.hairline),
        shadowElevation = 10.dp,
    ) {
        Column(
            modifier = Modifier.padding(18.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Text(
                text = "Tu biblioteca está vacía",
                style = MaterialTheme.typography.titleLarge,
                color = MaterialTheme.colorScheme.onBackground,
            )
            Text(
                text = "Importa audio del teléfono y aparecerá aquí, listo para sonar sin conexión.",
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            AccentPill(
                text = "Importar música",
                onClick = onImport,
                icon = Icons.Rounded.Add,
            )
        }
    }
}

package dev.spote.app.ui.screens

import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.horizontalScroll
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
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material.icons.rounded.Search
import androidx.compose.material.icons.rounded.SearchOff
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.spote.app.model.Album
import dev.spote.app.model.Cover
import dev.spote.app.model.SearchState
import dev.spote.app.model.Track
import dev.spote.app.ui.components.AlbumCard
import dev.spote.app.ui.components.AppBackground
import dev.spote.app.ui.components.ArtistCircle
import dev.spote.app.ui.components.CircleIconButton
import dev.spote.app.ui.components.EmptyState
import dev.spote.app.ui.components.GenreCard
import dev.spote.app.ui.components.OfflineBanner
import dev.spote.app.ui.components.SectionHeader
import dev.spote.app.ui.components.SpoteChip
import dev.spote.app.ui.components.SpoteHeader
import dev.spote.app.ui.components.TrackRow
import dev.spote.app.ui.theme.LocalSpoteColors

@Composable
fun SearchScreen(
    state: SearchState,
    onQueryChange: (String) -> Unit,
    onPlayTrack: (Track) -> Unit,
    onOpenAlbum: (Album) -> Unit,
    onMore: (Track) -> Unit,
    onOpenArtist: (String, String?, String?) -> Unit = { name, _, _ -> onQueryChange(name) },
    onClearSearch: () -> Unit = { onQueryChange("") },
    onClearHistory: () -> Unit = {},
    onSearchCommit: (String) -> Unit = {},
    userName: String = "",
    avatarUri: String? = null,
    onOpenSettings: () -> Unit = {},
    modifier: Modifier = Modifier,
    isOffline: Boolean = false,
    playingTrackKey: String? = null,
    isPlaying: Boolean = false,
) {
    val colors = LocalSpoteColors.current
    val focusManager = LocalFocusManager.current
    val hasQuery = state.query.isNotBlank()
    val allAlbums = remember(state.albums, state.remoteAlbums) {
        (state.albums + state.remoteAlbums).distinctBy { it.id }
    }
    val localOnlyArtists = remember(state.artists, state.remoteArtists) {
        state.artists.filter { name ->
            state.remoteArtists.none { it.name.equals(name, ignoreCase = true) }
        }
    }
    /** Cobertura por artista en una pasada: las filas no vuelven a buscar en la lista. */
    val artistCovers = remember(allAlbums, state.results) {
        val covers = HashMap<String, Cover>(allAlbums.size + state.results.size)
        allAlbums.forEach { album -> covers.putIfAbsent(album.artist, album.cover) }
        state.results.forEach { track -> covers.putIfAbsent(track.artist, track.cover) }
        covers
    }
    val genreRows = remember(state.genres) { state.genres.chunked(2) }
    val hasResults = state.results.isNotEmpty() ||
        state.remoteResults.isNotEmpty() ||
        allAlbums.isNotEmpty() ||
        localOnlyArtists.isNotEmpty() ||
        state.remoteArtists.isNotEmpty()

    AppBackground(
        cover = state.remoteResults.firstOrNull()?.cover ?: state.results.firstOrNull()?.cover,
    ) {
        Column(modifier = modifier.fillMaxSize()) {
            Column(modifier = Modifier.fillMaxWidth()) {
                SpoteHeader(
                    title = "Buscar",
                    userName = userName,
                    avatarUri = avatarUri,
                    onOpenSettings = onOpenSettings,
                )
                if (isOffline) {
                    OfflineBanner(modifier = Modifier.padding(horizontal = 20.dp, vertical = 2.dp))
                }
                Spacer(Modifier.height(6.dp))
                SearchField(
                    query = state.query,
                    onQueryChange = onQueryChange,
                    onSearch = {
                        onSearchCommit(state.query)
                        focusManager.clearFocus()
                    },
                    onClear = {
                        onClearSearch()
                        focusManager.clearFocus()
                    },
                )
                Spacer(Modifier.height(10.dp))
            }

            LazyColumn(
                modifier = Modifier.fillMaxSize(),
                contentPadding = PaddingValues(bottom = 28.dp),
            ) {
                if (!hasQuery) {
                    if (state.recentQueries.isNotEmpty()) {
                        item(key = "recent-title", contentType = "title") {
                            SectionHeader(
                                title = "Búsquedas recientes",
                                actionLabel = "Limpiar",
                                onAction = onClearHistory,
                            )
                        }
                        item(key = "recent", contentType = "chips") {
                            Row(
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .horizontalScroll(rememberScrollState())
                                    .padding(horizontal = 20.dp),
                                horizontalArrangement = Arrangement.spacedBy(8.dp),
                            ) {
                                state.recentQueries.forEach { query ->
                                    SpoteChip(
                                        text = query,
                                        selected = false,
                                        onClick = { onQueryChange(query) },
                                    )
                                }
                            }
                        }
                    }
                    if (genreRows.isNotEmpty()) {
                        item(key = "genres-title", contentType = "title") {
                            SectionHeader(title = "Explorar")
                        }
                        item(key = "genres", contentType = "genres") {
                            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                                genreRows.forEach { row ->
                                    Row(
                                        modifier = Modifier
                                            .fillMaxWidth()
                                            .padding(horizontal = 20.dp),
                                        horizontalArrangement = Arrangement.spacedBy(12.dp),
                                    ) {
                                        row.forEach { genre ->
                                            GenreCard(
                                                genre = genre,
                                                onClick = { onQueryChange(genre.name) },
                                                modifier = Modifier.weight(1f),
                                            )
                                        }
                                        if (row.size == 1) {
                                            Spacer(Modifier.weight(1f))
                                        }
                                    }
                                }
                            }
                        }
                    }
                    if (state.recentQueries.isEmpty() && state.genres.isEmpty()) {
                        item(key = "search-hint", contentType = "empty") {
                            EmptyState(
                                icon = Icons.Rounded.Search,
                                title = "Busca en todas partes",
                                text = "Tu biblioteca y el catálogo, en el mismo sitio. Escribe un título o artista.",
                            )
                        }
                    }
                } else {
                    if (state.results.isNotEmpty()) {
                        item(key = "results-title", contentType = "title") {
                            SectionHeader(title = "En tu biblioteca")
                        }
                        items(
                            items = state.results,
                            key = { "local-${it.key}" },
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
                    if (state.remoteLoading) {
                        item(key = "remote-title", contentType = "title") {
                            SectionHeader(title = "En el catálogo")
                        }
                        items(3, key = { "loading-$it" }, contentType = { "placeholder" }) { index ->
                            SearchPlaceholderRow(index = index)
                        }
                    }
                    if (state.remoteResults.isNotEmpty()) {
                        if (!state.remoteLoading) {
                            item(key = "remote-title", contentType = "title") {
                                SectionHeader(title = "En el catálogo")
                            }
                        }
                        items(
                            items = state.remoteResults,
                            key = { "remote-${it.key}" },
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
                    if (state.remoteError != null && state.remoteResults.isEmpty() && !state.remoteLoading) {
                        item(key = "remote-error", contentType = "note") {
                            Text(
                                text = "La búsqueda remota falló: ${state.remoteError}",
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                                modifier = Modifier.padding(horizontal = 20.dp, vertical = 8.dp),
                            )
                        }
                    }
                    if (allAlbums.isNotEmpty()) {
                        item(key = "albums-title", contentType = "title") {
                            SectionHeader(title = "Álbumes")
                        }
                        item(key = "albums", contentType = "album-carousel") {
                            LazyRow(
                                contentPadding = PaddingValues(horizontal = 20.dp),
                                horizontalArrangement = Arrangement.spacedBy(12.dp),
                            ) {
                                items(
                                    items = allAlbums,
                                    key = { "album-${it.id}" },
                                    contentType = { "album-card" },
                                ) { album ->
                                    AlbumCard(
                                        album = album,
                                        onClick = { onOpenAlbum(album) },
                                        width = 132.dp,
                                    )
                                }
                            }
                        }
                    }
                    if (state.remoteArtists.isNotEmpty() || localOnlyArtists.isNotEmpty()) {
                        item(key = "artists-title", contentType = "title") {
                            SectionHeader(title = "Artistas")
                        }
                        item(key = "artists", contentType = "artist-carousel") {
                            LazyRow(
                                contentPadding = PaddingValues(horizontal = 20.dp),
                                horizontalArrangement = Arrangement.spacedBy(8.dp),
                            ) {
                                items(
                                    items = state.remoteArtists,
                                    key = { "remote-artist-${it.id}" },
                                    contentType = { "artist" },
                                ) { artist ->
                                    ArtistCircle(
                                        name = artist.name,
                                        cover = dev.spote.app.rust.coverFor(
                                            artist.name,
                                            null,
                                            artist.imageUrl,
                                        ),
                                        onClick = {
                                            onOpenArtist(artist.name, artist.provider, artist.providerId)
                                        },
                                    )
                                }
                                items(
                                    items = localOnlyArtists,
                                    key = { "local-artist-$it" },
                                    contentType = { "artist" },
                                ) { artist ->
                                    ArtistCircle(
                                        name = artist,
                                        cover = artistCovers[artist] ?: Cover(
                                            start = colors.coverStart,
                                            end = colors.coverEnd,
                                            label = artist.take(1).uppercase(),
                                        ),
                                        onClick = { onOpenArtist(artist, null, null) },
                                    )
                                }
                            }
                        }
                    }
                    if (!hasResults && !state.remoteLoading) {
                        item(key = "no-results", contentType = "empty") {
                            EmptyState(
                                icon = Icons.Rounded.SearchOff,
                                title = "Nada por aquí",
                                text = "Prueba con otro título, artista o álbum.",
                            )
                        }
                    }
                }
            }
        }
    }
}

/**
 * Barra de búsqueda flotante: superficie alta, borde fino y sombra propia para
 * que se lea como un campo activo y no como un hueco en el fondo.
 */
@Composable
private fun SearchField(
    query: String,
    onQueryChange: (String) -> Unit,
    onSearch: () -> Unit,
    onClear: () -> Unit,
) {
    val colors = LocalSpoteColors.current
    val shape = RoundedCornerShape(50)
    BasicTextField(
        value = query,
        onValueChange = onQueryChange,
        singleLine = true,
        textStyle = MaterialTheme.typography.bodyLarge.copy(
            color = MaterialTheme.colorScheme.onBackground,
        ),
        cursorBrush = SolidColor(colors.accent),
        keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
        keyboardActions = KeyboardActions(onSearch = { onSearch() }),
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 20.dp),
        decorationBox = { inner ->
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .height(50.dp)
                    .shadow(elevation = 12.dp, shape = shape, clip = false)
                    .clip(shape)
                    .background(colors.surfaceHigh)
                    .border(1.dp, colors.hairline, shape)
                    .padding(horizontal = 16.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Icon(
                    imageVector = Icons.Rounded.Search,
                    contentDescription = null,
                    tint = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.size(19.dp),
                )
                Spacer(Modifier.width(10.dp))
                Box(modifier = Modifier.weight(1f)) {
                    if (query.isEmpty()) {
                        Text(
                            text = "Artistas, canciones, álbumes…",
                            style = MaterialTheme.typography.bodyLarge,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                    inner()
                }
                if (query.isNotEmpty()) {
                    CircleIconButton(
                        icon = Icons.Rounded.Close,
                        contentDescription = "Limpiar",
                        onClick = onClear,
                        size = 26.dp,
                        iconSize = 16.dp,
                        background = colors.onBackground.copy(alpha = 0.08f),
                        tint = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
        },
    )
}

/** Fila fantasma mientras el catálogo responde: mantiene el ritmo de la lista. */
@Composable
private fun SearchPlaceholderRow(index: Int) {
    val colors = LocalSpoteColors.current
    val transition = rememberInfiniteTransition(label = "placeholder-$index")
    val alpha by transition.animateFloat(
        initialValue = 0.30f,
        targetValue = 0.10f,
        animationSpec = infiniteRepeatable(
            animation = tween(durationMillis = 900),
            repeatMode = RepeatMode.Reverse,
        ),
        label = "placeholder-alpha-$index",
    )
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 20.dp, vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Box(
            modifier = Modifier
                .size(44.dp)
                .clip(RoundedCornerShape(8.dp))
                .background(colors.surfaceHigh.copy(alpha = alpha)),
        )
        Column(
            modifier = Modifier.weight(1f),
            verticalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            Box(
                modifier = Modifier
                    .fillMaxWidth(if (index % 2 == 0) 0.62f else 0.48f)
                    .height(10.dp)
                    .clip(CircleShape)
                    .background(colors.surfaceHigh.copy(alpha = alpha)),
            )
            Box(
                modifier = Modifier
                    .fillMaxWidth(if (index % 2 == 0) 0.34f else 0.42f)
                    .height(8.dp)
                    .clip(CircleShape)
                    .background(colors.surfaceHigh.copy(alpha = alpha * 0.8f)),
            )
        }
    }
}

package dev.spote.app.ui

import android.app.Application
import android.content.Context
import android.media.MediaMetadataRetriever
import android.net.ConnectivityManager
import android.net.Network
import android.net.Uri
import android.provider.OpenableColumns
import android.webkit.MimeTypeMap
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import dev.spote.app.BuildConfig
import dev.spote.app.artwork.ArtworkResolver
import dev.spote.app.artwork.CoverPalettes
import dev.spote.app.data.CatalogClient
import dev.spote.app.data.CatalogSnapshot
import dev.spote.app.data.FavoriteStore
import dev.spote.app.data.MockData
import dev.spote.app.data.EmptySpoteRepository
import dev.spote.app.data.MockSpoteRepository
import dev.spote.app.data.RustSpoteRepository
import dev.spote.app.data.SearchHistory
import dev.spote.app.data.SpoteCacheManager
import dev.spote.app.data.SpoteRepository
import dev.spote.app.logging.ActionLog
import dev.spote.app.lyrics.LyricsRepository
import dev.spote.app.model.Album
import dev.spote.app.model.AppUiState
import dev.spote.app.model.Artist
import dev.spote.app.model.ArtistProfile
import dev.spote.app.model.DownloadStatus
import dev.spote.app.model.DownloadUi
import dev.spote.app.model.HomeState
import dev.spote.app.model.LibraryFilter
import dev.spote.app.model.LibraryState
import dev.spote.app.model.LyricLine
import dev.spote.app.model.LyricWord
import dev.spote.app.model.PlaybackProgress
import dev.spote.app.model.Playlist
import dev.spote.app.model.PlayerState
import dev.spote.app.model.RepeatMode
import dev.spote.app.model.SearchState
import dev.spote.app.model.Tab
import dev.spote.app.model.Track
import dev.spote.app.playback.PlaybackConnection
import dev.spote.app.playback.PlaybackErrorEvent
import dev.spote.app.playback.PlaybackTrack
import dev.spote.app.playback.PlaybackUiState
import dev.spote.app.remote.RemoteDownloader
import dev.spote.app.remote.RemoteResolver
import dev.spote.app.remote.RemoteTrack
import dev.spote.app.remote.ResolvedAudio
import dev.spote.app.profile.ProfileStore
import dev.spote.app.rust.RustBridge
import dev.spote.app.rust.coverFor
import java.io.File
import java.net.URI
import java.util.Locale
import java.util.UUID
import kotlin.math.abs
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asSharedFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.Semaphore
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.sync.withPermit
import kotlinx.coroutines.withContext

class AppViewModel(application: Application) : AndroidViewModel(application) {

    /**
     * El motor nativo (JNA + SQLite abierto) se construye en [Dispatchers.IO]:
     * dentro del constructor bloqueaba el primer frame entre 200 y 600 ms.
     * Mientras llega, [repo] responde [EmptySpoteRepository] y la carga inicial
     * espera a que esté listo.
     */
    @Volatile
    private var bridge: RustBridge? = null

    @Volatile
    private var repoImpl: SpoteRepository = EmptySpoteRepository()
    private val repo: SpoteRepository get() = repoImpl

    private val playback = PlaybackConnection(application)
    private val lyrics = LyricsRepository(application)
    /** El catálogo del core es bloqueante y los proveedores limitan peticiones. */
    private val catalogMutex = Mutex()
    /** Dos descargas a la vez como mucho: veinte en paralelo daban 429 en NewPipe. */
    private val downloadSemaphore = Semaphore(2)
    private var lyricsJob: Job? = null
    private var lyricsKey: String? = null
    private var searchJob: Job? = null
    private var remoteSearchJob: Job? = null
    private var artworkJob: Job? = null
    /** Un solo `play(track)` vivo: pulsar A y luego B no deja que A pise a B. */
    private var playJob: Job? = null
    private var preResolveJob: Job? = null
    private var sleepTimerJob: Job? = null
    private var connectivityCallback: ConnectivityManager.NetworkCallback? = null
    /** Una sola re-resolución por pista: sin tope, un enlace caducado era un bucle. */
    private val reResolved = java.util.concurrent.ConcurrentHashMap.newKeySet<String>()
    /** Pistas siguientes ya resueltas en background (evita repetir NewPipe). */
    private val preResolved = java.util.concurrent.ConcurrentHashMap.newKeySet<String>()
    /** true cuando el player ha tenido algo cargado alguna vez. */
    private var sawPlaybackContent = false
    private val artworkAttempts = java.util.concurrent.ConcurrentHashMap.newKeySet<String>()
    private val downloadJobs = java.util.concurrent.ConcurrentHashMap<String, Job>()

    private data class Loaded(
        val home: HomeState,
        val search: SearchState,
        val library: LibraryState,
        val player: PlayerState,
    )

    private suspend fun <T> withCatalog(block: suspend () -> T): T =
        withContext(Dispatchers.IO) { catalogMutex.withLock { block() } }

    /** LRU acotado de búsquedas de catálogo: se consulta desde varios hilos. */
    private val remoteCacheLock = Any()
    private val remoteCache = object : LinkedHashMap<String, CatalogSnapshot>(16, 0.75f, true) {
        override fun removeEldestEntry(eldest: MutableMap.MutableEntry<String, CatalogSnapshot>): Boolean =
            size > 40
    }

    private fun cachedCatalog(key: String): CatalogSnapshot? =
        synchronized(remoteCacheLock) { remoteCache[key] }

    private fun cacheCatalog(key: String, value: CatalogSnapshot) {
        synchronized(remoteCacheLock) { remoteCache[key] = value }
    }

    private fun clearCatalogCache() {
        synchronized(remoteCacheLock) { remoteCache.clear() }
    }

    private var knownLibraryRef: List<Track>? = null
    private var knownRecentRef: List<Track>? = null
    private var knownQueueRef: List<Track>? = null
    private var knownTracks: Map<String, Track> = emptyMap()

    private val _state = MutableStateFlow(
        AppUiState(
            home = HomeState(
                greeting = "Hola",
                chips = listOf("Todo", "Descargas", "Salas"),
                recent = emptyList(),
                rooms = emptyList(),
                playlists = emptyList(),
                albums = emptyList(),
            ),
            search = SearchState(),
            library = LibraryState(storageLabel = "Local"),
            player = PlayerState(),
        ),
    )
    val state: StateFlow<AppUiState> = _state.asStateFlow()

    /**
     * Posición/duración a 5 Hz, fuera de [state]: si viajara dentro de
     * [AppUiState] toda la app recompondría cinco veces por segundo.
     */
    val progress: StateFlow<PlaybackProgress> = playback.progress
        .map { PlaybackProgress(it.positionMs, it.durationMs) }
        .stateIn(viewModelScope, SharingStarted.Eagerly, PlaybackProgress())

    private val _messages = MutableSharedFlow<String>(extraBufferCapacity = 4)
    val messages: SharedFlow<String> = _messages.asSharedFlow()

    private val _cacheSizeBytes = MutableStateFlow(0L)
    /** Tamaño de las cachés de imagen, letra y medios. */
    val cacheSizeBytes: StateFlow<Long> = _cacheSizeBytes.asStateFlow()

    init {
        // Nada de I/O en el constructor: el bridge nativo, las preferencias y la
        // biblioteca arrancan en background.
        viewModelScope.launch(Dispatchers.IO) { initEngine(application) }
        viewModelScope.launch {
            SearchHistory.queries.collect { recent ->
                _state.update { it.copy(search = it.search.copy(recentQueries = recent)) }
            }
        }
        playback.connect(viewModelScope)
        viewModelScope.launch {
            playback.state.collect { playbackState ->
                // Antes se ignoraba `current == null`, así que vaciar la cola o
                // llamar a `stop()` dejaba el mini player con la pista anterior.
                val mapped = playbackState.toPlayerState(_state.value.player)
                if (mapped.track != null) sawPlaybackContent = true
                // El primer snapshot del MediaController llega vacío y borraría la
                // pista con la que arranca el mini player; una cola vacía de
                // verdad (stop, borrar todo) sí se aplica.
                if (mapped.track == null && !sawPlaybackContent) return@collect
                _state.update { ui -> ui.copy(player = mapped) }
                mapped.track?.let(::requestLyrics)
            }
        }
        viewModelScope.launch {
            playback.errors.collect { event -> handlePlaybackError(event) }
        }
        observeProgress()
        observeConnectivity()
        refreshCacheSize()
    }

    /** Arranque pesado (JNA, SQLite, SharedPreferences): nunca en el hilo principal. */
    private suspend fun initEngine(application: Application) {
        val created = if (BuildConfig.USE_MOCK_DATA) {
            null
        } else {
            RustBridge.create(application).getOrNull()
        }
        bridge = created
        repoImpl = when {
            BuildConfig.USE_MOCK_DATA -> MockSpoteRepository()
            created != null -> RustSpoteRepository(created)
            else -> EmptySpoteRepository()
        }
        ProfileStore.init(application)
        CoverPalettes.init(application, created)
        SearchHistory.init(application)
        FavoriteStore.init(application)
        loadInitialLibrary()
    }

    private suspend fun loadInitialLibrary() {
        val startedAt = System.currentTimeMillis()
        val home = runCatching { repo.home() }.getOrElse { EmptySpoteRepository().home() }
        val library = runCatching { repo.library() }.getOrElse { EmptySpoteRepository().library() }
        val search = runCatching { repo.search("") }.getOrDefault(SearchState())
        val player = home.recent.firstOrNull()?.let { track ->
            runCatching { repo.playerFor(track) }.getOrDefault(PlayerState(track = track))
        } ?: PlayerState()
        ActionLog.log(
            "library.load",
            "ms" to (System.currentTimeMillis() - startedAt),
            "tracks" to library.tracks.size,
            "albums" to library.albums.size,
            "playlists" to library.playlists.size,
            "mock" to BuildConfig.USE_MOCK_DATA,
        )
        _state.update {
            it.copy(
                home = home,
                search = search.copy(recentQueries = it.search.recentQueries),
                library = library,
                player = player,
            )
        }
        backfillArtwork()
    }

    override fun onCleared() {
        connectivityCallback?.let { callback ->
            runCatching {
                val manager = getApplication<Application>()
                    .getSystemService(Context.CONNECTIVITY_SERVICE) as? ConnectivityManager
                manager?.unregisterNetworkCallback(callback)
            }
        }
        connectivityCallback = null
        playback.release()
        super.onCleared()
    }

    // ------------------------------------------------- reproducción: ajustes

    fun setPlaybackSpeed(speed: Float) {
        if (!speed.isFinite() || speed <= 0f) return
        playback.setPlaybackSpeed(speed)
        _state.update { it.copy(player = it.player.copy(playbackSpeed = speed)) }
    }

    fun setSkipSilence(enabled: Boolean) {
        playback.setSkipSilence(enabled)
        _state.update { it.copy(player = it.player.copy(skipSilence = enabled)) }
    }

    /** `null` o `<= 0` cancela el temporizador. */
    fun setSleepTimer(minutes: Int?) {
        sleepTimerJob?.cancel()
        sleepTimerJob = null
        if (minutes == null || minutes <= 0) {
            _state.update { it.copy(player = it.player.copy(sleepTimerEndMs = null)) }
            return
        }
        val now = System.currentTimeMillis()
        val endMs = now + minutes * 60_000L
        _state.update { it.copy(player = it.player.copy(sleepTimerEndMs = endMs)) }
        sleepTimerJob = viewModelScope.launch {
            delay(minutes * 60_000L)
            if (playback.connected.value) playback.setPlaying(false)
            _state.update {
                it.copy(
                    player = it.player.copy(isPlaying = false, sleepTimerEndMs = null),
                )
            }
            _messages.emit("Temporizador: reproducción pausada")
        }
    }

    /** Desplazamiento manual de la letra (positivo = la letra va por detrás). */
    fun setLyricsOffset(offsetMs: Long) {
        _state.update { it.copy(player = it.player.copy(lyricsOffsetMs = offsetMs)) }
    }

    fun clearQueue() {
        ActionLog.log("queue.clear")
        playback.stop()
        _state.update { state ->
            state.copy(
                player = state.player.copy(
                    track = null,
                    isPlaying = false,
                    isBuffering = false,
                    positionMs = 0L,
                    durationMs = 0L,
                    queue = emptyList(),
                    activeIndex = -1,
                    lyrics = emptyList(),
                    lyricsSynced = false,
                    lyricsSource = null,
                    lyricsLoading = false,
                ),
            )
        }
        lyricsKey = null
        lyricsJob?.cancel()
    }

    // ------------------------------------------------------- caché del disco

    fun refreshCacheSize() {
        viewModelScope.launch {
            val bytes = withContext(Dispatchers.IO) {
                runCatching { SpoteCacheManager.measureTotalBytes(getApplication()) }.getOrDefault(0L)
            }
            _cacheSizeBytes.value = bytes
        }
    }

    fun clearAppCache() {
        viewModelScope.launch {
            _messages.emit("Limpiando caché…")
            val freed = withContext(Dispatchers.IO) {
                runCatching { SpoteCacheManager.clearAll(getApplication()) }.getOrDefault(0L)
            }
            artworkAttempts.clear()
            _cacheSizeBytes.value = 0L
            ActionLog.log("cache.clear", "freed" to freed)
            _messages.emit(
                if (freed > 0L) "Caché liberada: ${formatBytes(freed)}" else "La caché ya estaba vacía",
            )
        }
    }

    private fun formatBytes(bytes: Long): String = when {
        bytes <= 0L -> "0 MB"
        bytes >= 1_000_000_000 -> String.format(Locale.US, "%.1f GB", bytes / 1_000_000_000.0)
        bytes >= 1_000_000 -> String.format(Locale.US, "%.0f MB", bytes / 1_000_000.0)
        else -> String.format(Locale.US, "%.0f KB", bytes / 1_000.0)
    }

    // --------------------------------------------------- red y recuperación

    /** Un solo callback de conectividad; en Robolectric falla y se ignora. */
    private fun observeConnectivity() {
        val context = getApplication<Application>()
        val manager = runCatching {
            context.getSystemService(Context.CONNECTIVITY_SERVICE) as? ConnectivityManager
        }.getOrNull() ?: return
        val online = runCatching { manager.activeNetwork != null }.getOrDefault(true)
        _state.update { it.copy(isOffline = !online) }
        val callback = object : ConnectivityManager.NetworkCallback() {
            override fun onAvailable(network: Network) {
                _state.update { it.copy(isOffline = false) }
            }

            override fun onLost(network: Network) {
                _state.update { it.copy(isOffline = true) }
            }

            override fun onUnavailable() {
                _state.update { it.copy(isOffline = true) }
            }
        }
        val registered = runCatching {
            manager.registerDefaultNetworkCallback(callback)
            true
        }.getOrDefault(false)
        if (registered) connectivityCallback = callback
    }

    /**
     * Los enlaces directos (YouTube/SoundCloud) caducan: si el player falla con
     * 403/410 o un error de E/S de la fuente, se re-resuelve la pista una sola
     * vez, se sustituye el item y se sigue por donde iba.
     */
    private suspend fun handlePlaybackError(event: PlaybackErrorEvent) {
        val key = event.trackKey
        ActionLog.log(
            "playback.error",
            "key" to key,
            "code" to event.errorCode,
            "expired" to event.isHttpExpired,
            "message" to event.message,
        )
        val track = _state.value.player.track
        val retryable = event.isHttpExpired &&
            key != null &&
            track?.key == key &&
            track.isRemote &&
            reResolved.add(key)
        if (retryable) {
            val resolved = runCatching {
                withContext(Dispatchers.IO) { resolveRemoteAudio(track) }
            }.getOrNull()
            val playable = resolved?.let { audio ->
                track.copy(
                    streamUrl = audio.url,
                    streamMimeType = audio.mimeType,
                    durationMs = if (track.durationMs > 0L) track.durationMs else audio.durationMs,
                )
            }?.toPlaybackTrack()
            val index = playback.state.value.currentIndex
            if (playable != null && index >= 0 && playback.replaceMediaItem(index, playable)) {
                _state.update { ui ->
                    ui.copy(
                        player = ui.player.copy(
                            track = ui.player.track?.copy(
                                streamUrl = playable.uri,
                                streamMimeType = playable.mimeType,
                            ),
                            error = null,
                        ),
                    )
                }
                playback.setPlaying(true)
                _messages.emit("Reconectando «${track.title}»…")
                return
            }
        }
        _state.update { it.copy(player = it.player.copy(error = event.message)) }
        _messages.emit("Error de reproducción: ${event.message}")
    }

    /**
     * Pre-resuelve la siguiente pista cuando quedan entre 1 y 18 s: el salto
     * automático no paga entonces el "Resolviendo…" de NewPipe.
     */
    private fun observeProgress() {
        viewModelScope.launch {
            progress.collect { current ->
                val playerState = playback.state.value
                if (!playerState.isPlaying || current.durationMs <= 0L) return@collect
                val remaining = current.durationMs - current.positionMs
                if (remaining < PRE_RESOLVE_FROM_MS || remaining > PRE_RESOLVE_TO_MS) return@collect
                if (preResolveJob?.isActive == true) return@collect
                val nextIndex = playerState.currentIndex + 1
                if (nextIndex !in playerState.queue.indices) return@collect
                val nextKey = playerState.queue[nextIndex].key
                val nextTrack = _state.value.player.queue.getOrNull(nextIndex)
                    ?.takeIf { it.key == nextKey }
                    ?: findTrack(nextKey)
                    ?: return@collect
                if (!nextTrack.isRemote || nextTrack.localPath != null) return@collect
                if (nextTrack.streamUrl != null) return@collect
                if (nextKey in preResolved) return@collect
                preResolveJob = viewModelScope.launch {
                    val audio = runCatching {
                        withContext(Dispatchers.IO) { resolveRemoteAudio(nextTrack) }
                    }.getOrNull() ?: return@launch
                    val resolved = nextTrack.copy(
                        streamUrl = audio.url,
                        streamMimeType = audio.mimeType,
                        durationMs = if (nextTrack.durationMs > 0L) {
                            nextTrack.durationMs
                        } else {
                            audio.durationMs
                        },
                    )
                    val playable = resolved.toPlaybackTrack() ?: return@launch
                    if (!playback.replaceMediaItem(nextIndex, playable)) return@launch
                    preResolved += nextKey
                    _state.update { ui ->
                        ui.copy(
                            player = ui.player.copy(
                                queue = ui.player.queue.map { item ->
                                    if (item.key == resolved.key) {
                                        item.copy(
                                            streamUrl = resolved.streamUrl,
                                            streamMimeType = resolved.streamMimeType,
                                            durationMs = resolved.durationMs,
                                        )
                                    } else {
                                        item
                                    }
                                },
                            ),
                        )
                    }
                    ActionLog.log(
                        "playback.preresolve",
                        "index" to nextIndex,
                        "key" to resolved.key,
                        "title" to resolved.title,
                    )
                }
            }
        }
    }

    fun setQuery(query: String) {
        searchJob?.cancel()
        remoteSearchJob?.cancel()
        val trimmed = query.trim()
        _state.update {
            val changed = it.search.query.trim() != trimmed
            it.copy(
                search = it.search.copy(
                    query = query,
                    remoteLoading = trimmed.length >= 2,
                    remoteError = null,
                    remoteResults = if (changed) emptyList() else it.search.remoteResults,
                    remoteAlbums = if (changed) emptyList() else it.search.remoteAlbums,
                    remoteArtists = if (changed) emptyList() else it.search.remoteArtists,
                ),
            )
        }
        searchJob = viewModelScope.launch {
            delay(60)
            val local = withContext(Dispatchers.IO) { repo.search(query) }
            _state.update { current ->
                if (current.search.query != query) return@update current
                current.copy(
                    search = local.copy(
                        remoteResults = current.search.remoteResults,
                        remoteAlbums = current.search.remoteAlbums,
                        remoteArtists = current.search.remoteArtists,
                        remoteLoading = current.search.remoteLoading,
                        remoteError = null,
                        recentQueries = current.search.recentQueries,
                    ),
                )
            }
        }
        if (trimmed.length < 2) {
            _state.update {
                it.copy(
                    search = it.search.copy(
                        remoteResults = emptyList(),
                        remoteAlbums = emptyList(),
                        remoteArtists = emptyList(),
                        remoteLoading = false,
                        remoteError = null,
                    ),
                )
            }
            return
        }

        val normalized = trimmed.lowercase(Locale.ROOT)
        cachedCatalog(normalized)?.let { cached ->
            val refreshed = withFavorites(cached)
            _state.update {
                it.copy(
                    search = it.search.copy(
                        remoteResults = refreshed.tracks,
                        remoteAlbums = refreshed.albums,
                        remoteArtists = refreshed.artists,
                        remoteLoading = false,
                        remoteError = null,
                    ),
                )
            }
            return
        }

        remoteSearchJob = viewModelScope.launch {
            delay(350)
            if (_state.value.search.query.trim() != trimmed) return@launch
            _state.update { it.copy(search = it.search.copy(remoteLoading = true)) }
            val startedAt = System.currentTimeMillis()
            val result = runCatching {
                withCatalog { CatalogClient.search(trimmed, 20) }
            }
            val catalog = withFavorites(result.getOrDefault(CatalogSnapshot()))
            if (result.isSuccess) cacheCatalog(normalized, catalog)
            ActionLog.log(
                "search.catalog",
                "query" to trimmed,
                "tracks" to catalog.tracks.size,
                "albums" to catalog.albums.size,
                "artists" to catalog.artists.size,
                "ms" to (System.currentTimeMillis() - startedAt),
                "error" to result.exceptionOrNull()?.message,
            )
            _state.update { current ->
                if (current.search.query.trim() != trimmed) return@update current
                current.copy(
                    search = current.search.copy(
                        remoteResults = catalog.tracks,
                        remoteAlbums = catalog.albums,
                        remoteArtists = catalog.artists,
                        remoteLoading = false,
                        remoteError = result.exceptionOrNull()?.message,
                    ),
                )
            }
        }
    }

    private fun withFavorites(catalog: CatalogSnapshot): CatalogSnapshot {
        if (catalog.tracks.isEmpty()) return catalog
        val tracks = catalog.tracks.map { track ->
            track.copy(favorite = FavoriteStore.isFavorite(track.key))
        }
        val byKey = tracks.associateBy { it.key }
        val albums = catalog.albums.map { album ->
            album.copy(tracks = album.tracks.map { byKey[it.key] ?: it })
        }
        return catalog.copy(tracks = tracks, albums = albums)
    }

    fun commitSearch(query: String) {
        SearchHistory.record(query)
    }

    fun clearSearch() {
        searchJob?.cancel()
        remoteSearchJob?.cancel()
        clearCatalogCache()
        _state.update {
            it.copy(search = SearchState(query = "", recentQueries = it.search.recentQueries))
        }
    }

    fun clearSearchHistory() {
        SearchHistory.clear()
    }

    fun setFilter(filter: LibraryFilter) {
        _state.update { it.copy(library = it.library.copy(filter = filter)) }
    }

    fun toggleGrid() {
        _state.update { it.copy(library = it.library.copy(isGrid = !it.library.isGrid)) }
    }

    // Se escriben desde corrutinas de IO (carga progresiva de créditos) y se
    // leen desde composición: mapas sincronizados, no `mutableMapOf`.
    private val albumCache = java.util.concurrent.ConcurrentHashMap<String, Album>()
    private val artistTracksCache = java.util.concurrent.ConcurrentHashMap<String, List<Track>>()
    private val artistAlbumsCache = java.util.concurrent.ConcurrentHashMap<String, List<Album>>()

    fun cacheAlbum(album: Album) {
        albumCache[album.id] = album
    }

    fun album(id: String): Album? {
        val current = _state.value
        current.albumDetails[id]?.let { return it }
        // Un álbum local completo siempre gana a la copia parcial de búsqueda.
        if (id.startsWith("ralbum:") || id.startsWith("local:")) {
            current.library.albums.firstOrNull { it.id == id }?.let { return it }
        }
        albumCache[id]?.let { return it }
        return current.library.albums.firstOrNull { it.id == id }
            ?: current.home.albums.firstOrNull { it.id == id }
            ?: current.search.albums.firstOrNull { it.id == id }
            ?: current.search.remoteAlbums.firstOrNull { it.id == id }
            ?: current.albumDetails.values.firstOrNull { it.id == id }
    }

    /**
     * Carga un álbum bajo demanda. Los de catálogo piden la ficha completa al
     * core (tracklist real); los locales se completan desde SQLite y, si se
     * puede, se enriquecen con el catálogo.
     */
    fun loadAlbum(id: String) {
        val current = _state.value
        if (current.albumDetails.containsKey(id) || id in current.albumLoading) return
        val cached = album(id)
        if (cached != null && cached.tracks.isNotEmpty() && id.startsWith("catalog:")) {
            albumCache[id] = cached
            return
        }
        _state.update { it.copy(albumLoading = it.albumLoading + id) }
        viewModelScope.launch {
            val result = runCatching {
                withContext(Dispatchers.IO) { loadAlbumBlocking(id) }
            }
            val album = result.getOrNull()
            ActionLog.log(
                "album.load",
                "id" to id,
                "tracks" to (album?.tracks?.size ?: 0),
                "error" to result.exceptionOrNull()?.message,
            )
            // El álbum se pinta en cuanto llega el tracklist: los créditos de
            // interpretación tardaban 5-15 s y dejaban la pantalla en "Cargando".
            _state.update { state ->
                state.copy(
                    albumDetails = if (album != null) {
                        state.albumDetails + (id to album)
                    } else {
                        state.albumDetails
                    },
                    albumLoading = state.albumLoading - id,
                    albumErrors = if (album == null) {
                        state.albumErrors + (id to (result.exceptionOrNull()?.message ?: "No se encontró el álbum"))
                    } else {
                        state.albumErrors - id
                    },
                )
            }
            if (album != null) {
                albumCache[id] = album
                if (needsCredits(album)) enrichAlbumInBackground(id, album)
            }
        }
    }

    /** Solo merece la pena si hay proveedor por pista y faltan invitados. */
    private fun needsCredits(album: Album): Boolean = album.tracks.any { track ->
        track.providerId != null && track.artists.size <= 1
    }

    /** Completa los créditos sin bloquear la apertura del álbum. */
    private fun enrichAlbumInBackground(id: String, album: Album) {
        viewModelScope.launch {
            val enriched = runCatching {
                withContext(Dispatchers.IO) { enrichAlbumCredits(album) }
            }.getOrNull() ?: return@launch
            albumCache[id] = enriched
            _state.update { state ->
                if (state.albumDetails[id] == null) {
                    state
                } else {
                    state.copy(albumDetails = state.albumDetails + (id to enriched))
                }
            }
            ActionLog.log("album.credits", "id" to id, "tracks" to enriched.tracks.size)
        }
    }

    private suspend fun loadAlbumBlocking(id: String): Album {
        if (id.startsWith("lookup:")) {
            val parts = id.removePrefix("lookup:").split("|", limit = 2)
            require(parts.size == 2) { "álbum inválido" }
            val title = Uri.decode(parts[0])
            val artist = Uri.decode(parts[1])
            val current = _state.value
            val album = runCatching {
                withCatalog { CatalogClient.findAlbum(title, artist) }
            }.getOrNull()
            if (album != null) {
                return album.copy(
                    tracks = album.tracks.map { localizeTrack(it) },
                    trackCount = album.tracks.size,
                )
            }
            val key = normalizeName(artist)
            val local = current.library.albums.firstOrNull {
                val albumArtist = normalizeName(it.artist)
                normalizeName(it.title) == normalizeName(title) &&
                    (albumArtist == key || key.contains(albumArtist) || albumArtist.contains(key))
            } ?: error("No se encontró el álbum")
            val tracks = bridge?.albumTracks(local.title, local.artist)
                ?.takeIf { it.isNotEmpty() }
                ?: local.tracks
            return local.copy(tracks = tracks, trackCount = tracks.size)
        }

        if (id.startsWith("catalog:")) {
            val parts = id.removePrefix("catalog:").split(":", limit = 2)
            require(parts.size == 2 && parts.all { it.isNotBlank() }) { "álbum de catálogo inválido" }
            val album = withCatalog { CatalogClient.album(parts[0], parts[1]) }
            return album.copy(
                tracks = album.tracks.map { localizeTrack(it) },
                trackCount = album.tracks.size,
            )
        }

        val current = _state.value
        val known = current.library.albums.firstOrNull { it.id == id }
            ?: current.home.albums.firstOrNull { it.id == id }
            ?: current.search.albums.firstOrNull { it.id == id }
            ?: albumCache[id]
            ?: error("No se encontró el álbum")
        val variants = bridge?.albums()?.filter {
            normalizeName(it.album) == normalizeName(known.title) &&
                artistsMatch(it.artist, known.artist)
        }.orEmpty()
        val localTracks = variants
            .flatMap { dto -> bridge?.albumTracks(dto.album, dto.artist).orEmpty() }
            .distinctBy { it.key }
            .ifEmpty {
                bridge?.albumTracks(known.title, known.artist)
                    ?.takeIf { it.isNotEmpty() }
                    ?: known.tracks
            }
        val local = known.copy(
            tracks = localTracks,
            trackCount = localTracks.size.coerceAtLeast(known.trackCount),
        )
        val catalog = runCatching {
            withCatalog { CatalogClient.findAlbum(local.title, local.artist) }
        }.getOrNull()
        return mergeAlbum(local, catalog)
    }

    private fun artistsMatch(a: String, b: String): Boolean {
        val x = normalizeName(a)
        val y = normalizeName(b)
        return x == y || x.contains(y) || y.contains(x)
    }

    private suspend fun enrichAlbumCredits(album: Album): Album {
        if (album.tracks.isEmpty()) return album
        return kotlinx.coroutines.coroutineScope {
            val enriched = album.tracks.map { track ->
                async {
                    val providerId = track.providerId ?: return@async track
                    // Dentro de `withCatalog`: sin el mutex del catálogo se
                    // lanzaban N peticiones a la vez a Deezer y llegaba el 429.
                    val credits = runCatching {
                        withCatalog {
                            CatalogClient.trackCredits(track.provider ?: "deezer", providerId)
                        }
                    }.getOrNull().orEmpty()
                    if (credits.size > 1) {
                        track.copy(
                            artist = credits.joinToString(", "),
                            artists = credits,
                        )
                    } else {
                        track
                    }
                }
            }.awaitAll()
            album.copy(tracks = enriched)
        }
    }

    /** El catálogo manda en orden y metadatos; el archivo local manda al sonar. */
    private fun mergeAlbum(local: Album, catalog: Album?): Album {
        if (catalog == null) return local
        val used = mutableSetOf<String>()
        val merged = catalog.tracks.map { remote ->
            val match = local.tracks.firstOrNull { sameSong(it, remote) }
            if (match == null) {
                localizeTrack(remote)
            } else {
                used += match.key
                remote.copy(
                    key = match.key,
                    localPath = match.localPath,
                    downloaded = match.downloaded,
                    favorite = remote.favorite || match.favorite,
                    cover = match.cover.localPath?.let { match.cover } ?: remote.cover,
                )
            }
        } + local.tracks.filterNot { it.key in used }
        return catalog.copy(
            tracks = merged,
            trackCount = merged.size,
            cover = if (merged.any { it.cover.localPath != null }) {
                merged.first { it.cover.localPath != null }.cover
            } else {
                catalog.cover
            },
        )
    }

    private fun sameSong(a: Track, b: Track): Boolean {
        val titleSame = normalizeName(a.title) == normalizeName(b.title)
        val artistA = normalizeName(a.artist)
        val artistB = normalizeName(b.artist)
        val artistSame = artistA == artistB ||
            artistA.contains(artistB) ||
            artistB.contains(artistA)
        val durationSame = a.durationMs <= 0L || b.durationMs <= 0L ||
            abs(a.durationMs - b.durationMs) <= 8_000L
        return titleSame && artistSame && durationSame
    }

    private fun localizeTrack(track: Track): Track {
        if (track.localPath != null) return track
        val local = findLocalCopy(track) ?: return track
        return track.copy(
            key = local.key,
            localPath = local.localPath,
            downloaded = local.downloaded,
            favorite = track.favorite || local.favorite,
            cover = local.cover.localPath?.let { local.cover } ?: track.cover,
        )
    }

    private fun findLocalCopy(track: Track): Track? {
        val current = _state.value
        current.library.tracks.firstOrNull { it.key == track.key }?.let { return it }
        val bridge = bridge ?: return null
        return runCatching {
            bridge.findTrackByMeta(track.artist, track.title, track.durationMs)
        }.getOrNull()?.takeIf { it.localPath != null }
            ?: current.library.tracks.firstOrNull { sameSong(it, track) && it.localPath != null }
    }

    fun artistRef(name: String): Artist? {
        val key = normalizeName(name)
        val current = _state.value
        return current.search.remoteArtists.firstOrNull { normalizeName(it.name) == key }
            ?: current.artistDetails.values.firstOrNull {
                normalizeName(it.artist.name) == key
            }?.artist
            ?: current.search.remoteAlbums.firstOrNull { normalizeName(it.artist) == key }?.let {
                Artist(
                    id = "name:$key",
                    name = name,
                    imageUrl = it.cover.remoteUrl ?: it.cover.localPath,
                )
            }
            ?: current.search.remoteResults.firstOrNull { normalizeName(it.artist) == key }?.let {
                Artist(id = "name:$key", name = name, imageUrl = it.cover.remoteUrl)
            }
    }

    fun loadArtist(name: String, provider: String? = null, providerId: String? = null) {
        val key = artistKey(name, provider, providerId)
        val current = _state.value
        if (current.artistDetails.containsKey(key) || key in current.artistLoading) return
        _state.update { it.copy(artistLoading = it.artistLoading + key) }
        viewModelScope.launch {
            val result = runCatching {
                withContext(Dispatchers.IO) {
                    val profile = if (provider != null && providerId != null) {
                        try {
                            withCatalog { CatalogClient.artistById(provider, providerId) }
                        } catch (_: Exception) {
                            withCatalog { CatalogClient.artist(name) }
                        }
                    } else {
                        withCatalog { CatalogClient.artist(name) }
                    }
                    profile.copy(
                        topTracks = profile.topTracks.map { localizeTrack(it) },
                        albums = profile.albums.map { album ->
                            album.copy(tracks = album.tracks.map { localizeTrack(it) })
                        },
                    )
                }
            }
            val profile = result.getOrNull()
            ActionLog.log(
                "artist.load",
                "name" to name,
                "provider" to provider,
                "tracks" to (profile?.topTracks?.size ?: 0),
                "albums" to (profile?.albums?.size ?: 0),
                "error" to result.exceptionOrNull()?.message,
            )
            _state.update { state ->
                state.copy(
                    artistDetails = if (profile != null) {
                        state.artistDetails + (key to profile)
                    } else {
                        state.artistDetails
                    },
                    artistLoading = state.artistLoading - key,
                    artistErrors = if (profile == null) {
                        state.artistErrors + (key to (result.exceptionOrNull()?.message ?: "No se encontró el artista"))
                    } else {
                        state.artistErrors - key
                    },
                )
            }
        }
    }

    fun artistProfile(name: String, provider: String? = null, providerId: String? = null): ArtistProfile? {
        val key = artistKey(name, provider, providerId)
        _state.value.artistDetails[key]?.let { return it }
        return _state.value.artistDetails.values.firstOrNull {
            normalizeName(it.artist.name) == normalizeName(name)
        }
    }

    fun artistLoading(name: String, provider: String? = null, providerId: String? = null): Boolean =
        artistKey(name, provider, providerId) in _state.value.artistLoading

    fun artistError(name: String, provider: String? = null, providerId: String? = null): String? =
        _state.value.artistErrors[artistKey(name, provider, providerId)]

    fun albumLoading(id: String): Boolean = id in _state.value.albumLoading

    fun albumError(id: String): String? = _state.value.albumErrors[id]

    private fun artistKey(name: String, provider: String?, providerId: String?): String =
        if (provider != null && providerId != null) {
            "catalog:$provider:$providerId"
        } else {
            "name:${normalizeName(name)}"
        }

    fun cacheArtist(name: String) {
        val current = _state.value
        val key = normalizeName(name)
        artistTracksCache[key] = (
            current.library.tracks +
                current.home.recent +
                current.search.results +
                current.search.remoteResults +
                current.player.queue
            )
            .filter { normalizeName(it.artist).contains(key) }
            .distinctBy { it.key }
        artistAlbumsCache[key] = (
            current.library.albums +
                current.home.albums +
                current.search.albums +
                current.search.remoteAlbums
            )
            .filter { normalizeName(it.artist).contains(key) }
            .distinctBy { it.id }
    }

    fun albumFor(track: Track): Album? {
        val current = _state.value
        val providerId = track.albumProviderId
        if (!providerId.isNullOrBlank()) {
            val provider = track.albumProvider ?: track.provider ?: "deezer"
            val id = "catalog:$provider:$providerId"
            current.albumDetails[id]?.let { return it }
            current.search.remoteAlbums.firstOrNull {
                it.provider == provider && it.providerId == providerId
            }?.let { return it }
            val title = track.album?.trim().orEmpty()
            if (title.isNotEmpty()) {
                return Album(
                    id = id,
                    title = title,
                    artist = track.artist,
                    year = 0,
                    cover = track.cover,
                    tracks = emptyList(),
                    provider = provider,
                    providerId = providerId,
                    artistProvider = track.artistProvider,
                    artistProviderId = track.artistProviderId,
                    trackCount = 0,
                )
            }
        }
        val title = track.album?.trim().orEmpty()
        if (title.isEmpty()) return null
        val key = normalizeName(track.artist)
        val existing = (current.albumDetails.values + albumCache.values + current.library.albums +
            current.home.albums + current.search.albums + current.search.remoteAlbums +
            current.artistDetails.values.flatMap { it.albums })
            .firstOrNull {
                val albumArtist = normalizeName(it.artist)
                (albumArtist == key || albumArtist.contains(key) || key.contains(albumArtist)) &&
                    normalizeName(it.title) == normalizeName(title)
            }
        if (existing != null) return existing
        // Sin ficha en caché: se abre por nombre y el catálogo la completa.
        return Album(
            id = "lookup:${Uri.encode(title)}|${Uri.encode(track.artist)}",
            title = title,
            artist = track.artist,
            year = 0,
            cover = track.cover,
            tracks = emptyList(),
            provider = track.albumProvider ?: track.provider,
            providerId = track.albumProviderId,
            artistProvider = track.artistProvider,
            artistProviderId = track.artistProviderId,
            trackCount = 0,
        )
    }

    fun cachedArtistTracks(name: String): List<Track> =
        artistTracksCache[normalizeName(name)].orEmpty()

    fun cachedArtistAlbums(name: String): List<Album> =
        artistAlbumsCache[normalizeName(name)].orEmpty()

    private fun normalizeName(value: String): String =
        java.text.Normalizer.normalize(value, java.text.Normalizer.Form.NFD)
            .replace(DIACRITICS, "")
            .lowercase(Locale.ROOT)
            .replace(NON_ALNUM, " ")
            .trim()

    fun playlist(id: String): Playlist? {
        val current = _state.value
        return (current.library.playlists + current.home.playlists).firstOrNull { it.id == id }
    }

    fun play(track: Track) {
        ensureArtwork(track)
        reResolved.clear()
        ActionLog.log(
            "play.track",
            "key" to track.key,
            "title" to track.title,
            "artist" to track.artist,
            "remote" to (track.remoteUrl != null),
        )
        // Cancelar el intento anterior: con dos pulsaciones rápidas (A → B) la
        // resolución de A seguía viva y acababa pintando y sonando sobre B.
        playJob?.cancel()
        preResolved.clear()
        playJob = viewModelScope.launch {
            if (track.isRemote && track.localPath == null) {
                playRemote(track)
            } else {
                playLocal(track)
            }
        }
    }

    private suspend fun playLocal(track: Track) {
        // `playerFor` arma la cola con la biblioteca: SQLite, nunca en el main.
        val next = withContext(Dispatchers.IO) { repo.playerFor(track) }.copy(isPlaying = false)
        _state.update { it.copy(player = next) }
        val playable = next.queue.mapNotNull { it.toPlaybackTrack() }
        if (playable.isEmpty()) {
            _messages.emit("Esta pista no tiene archivo local todavía")
            return
        }
        val index = playable.indexOfFirst { it.key == track.key }.coerceAtLeast(0)
        requestLyrics(track)
        playback.playQueue(playable, index)
    }

    /** Reproduce un álbum entero cuando todas sus pistas están descargadas. */
    fun playAlbum(album: Album, shuffle: Boolean = false) {
        playTracks(album.tracks, shuffle)
    }

    /** Cola explícita (álbum, artista, playlist): la reproduce entera. */
    fun playTracks(tracks: List<Track>, shuffle: Boolean = false) {
        if (tracks.isEmpty()) return
        val ordered = if (shuffle) tracks.shuffled() else tracks
        val first = ordered.firstOrNull() ?: return
        if (ordered.any { it.localPath == null }) {
            play(first)
            return
        }
        val playable = ordered.mapNotNull { it.toPlaybackTrack() }
        if (playable.isEmpty()) {
            play(first)
            return
        }
        val index = playable.indexOfFirst { it.key == first.key }.coerceAtLeast(0)
        _state.update {
            it.copy(
                player = PlayerState(
                    track = first,
                    isPlaying = false,
                    positionMs = 0L,
                    durationMs = first.durationMs,
                    shuffle = shuffle,
                    repeat = it.player.repeat,
                    queue = ordered,
                    playbackSpeed = it.player.playbackSpeed,
                    skipSilence = it.player.skipSilence,
                    sleepTimerEndMs = it.player.sleepTimerEndMs,
                    lyricsOffsetMs = it.player.lyricsOffsetMs,
                    activeIndex = ordered.indexOfFirst { item -> item.key == first.key },
                ),
            )
        }
        requestLyrics(first)
        playback.playQueue(playable, index)
    }

    /**
     * Resuelve una pista de catálogo a audio real. Si viene de Deezer no hay
     * URL de audio: se busca su equivalente en YouTube y se resuelve al momento.
     */
    private suspend fun resolveRemoteAudio(track: Track): ResolvedAudio {
        track.remoteUrl?.let { return RemoteResolver.resolveUrl(it) }
        val query = track.remoteQuery ?: "${track.artist} ${track.title}"
        val candidates = RemoteResolver.search(query, 10)
        if (candidates.isEmpty()) {
            throw IllegalStateException("sin resultados para «$query»")
        }
        val best = candidates.maxByOrNull { candidate ->
            var score = 0
            val wantedTitle = track.title.lowercase(Locale.ROOT)
            val wantedArtist = track.artist.lowercase(Locale.ROOT)
            val offeredTitle = candidate.title.lowercase(Locale.ROOT)
            val offeredArtist = candidate.artist.lowercase(Locale.ROOT)
            if (offeredTitle == wantedTitle) score += 120
            else if (offeredTitle.contains(wantedTitle) || wantedTitle.contains(offeredTitle)) score += 60
            if (offeredArtist.contains(wantedArtist) || wantedArtist.contains(offeredArtist)) score += 40
            if (track.durationMs > 0L && candidate.durationMs > 0L) {
                score -= (abs(track.durationMs - candidate.durationMs) / 1000L).toInt()
            }
            score
        } ?: candidates.first()
        return RemoteResolver.resolve(best)
    }

    private suspend fun playRemote(track: Track) {
        _messages.emit("Resolviendo «${track.title}»…")
        val result = runCatching {
            withContext(Dispatchers.IO) { resolveRemoteAudio(track) }
        }
        val audio = result.getOrNull()
        if (audio == null) {
            _messages.emit(
                "No se pudo reproducir: ${result.exceptionOrNull()?.message ?: "error de red"}",
            )
            return
        }
        val resolved = track.copy(
            streamUrl = audio.url,
            streamMimeType = audio.mimeType,
            album = track.album ?: audio.album,
            durationMs = if (track.durationMs > 0L) track.durationMs else audio.durationMs,
            cover = track.cover.remoteUrl?.let { track.cover }
                ?: coverFor(audio.title, null, audio.thumbnailUrl),
            sourceLabel = track.sourceLabel ?: "YouTube",
        )
        _state.update { ui ->
            ui.copy(
                player = nextPlayerState(ui.player, resolved, playing = true, queue = listOf(resolved)),
            )
        }
        rememberInLibrary(resolved)
        enrichTrackCredits(resolved)
        requestLyrics(resolved)
        val playbackTrack = resolved.toPlaybackTrack()
        if (playbackTrack == null) {
            _messages.emit("El stream resuelto no es reproducible")
            return
        }
        playback.playQueue(listOf(playbackTrack), 0)
    }

    /** Pista nueva conservando los ajustes que el usuario ya eligió. */
    private fun nextPlayerState(
        previous: PlayerState,
        track: Track,
        playing: Boolean,
        queue: List<Track> = previous.queue,
        positionMs: Long = 0L,
    ): PlayerState = PlayerState(
        track = track,
        isPlaying = playing,
        positionMs = positionMs,
        durationMs = track.durationMs,
        shuffle = previous.shuffle,
        repeat = previous.repeat,
        queue = queue,
        playbackSpeed = previous.playbackSpeed,
        skipSilence = previous.skipSilence,
        sleepTimerEndMs = previous.sleepTimerEndMs,
        lyricsOffsetMs = previous.lyricsOffsetMs,
        activeIndex = queue.indexOfFirst { it.key == track.key },
    )

    /** Completa artistas invitados del catálogo sin bloquear la reproducción. */
    private fun enrichTrackCredits(track: Track) {
        val providerId = track.providerId ?: return
        if (track.artists.size > 1) return
        viewModelScope.launch {
            val credits = runCatching {
                CatalogClient.trackCredits(track.provider ?: "deezer", providerId)
            }.getOrNull().orEmpty()
            if (credits.size <= 1) return@launch
            val joined = credits.joinToString(", ")
            if (_state.value.library.tracks.any { it.key == track.key }) {
                withContext(Dispatchers.IO) {
                    runCatching {
                        bridge?.updateTrackMetadata(
                            key = track.key,
                            artist = joined,
                            title = track.title,
                            album = track.album,
                            durationMs = track.durationMs,
                            artUrl = track.cover.remoteUrl,
                        )
                    }
                }
            }
            _state.update { ui ->
                ui.mapTrack(track.key) { current ->
                    current.copy(artist = joined, artists = credits)
                }
            }
        }
    }

    private fun rememberInLibrary(track: Track) {        if (track.downloaded || track.localPath != null) return
        if (track.providerId.isNullOrBlank()) return
        if (_state.value.library.tracks.any { it.key == track.key }) return
        viewModelScope.launch {
            val added = withContext(Dispatchers.IO) { repo.rememberTrack(track) }
            if (added) {
                ActionLog.log(
                    "library.remember",
                    "key" to track.key,
                    "title" to track.title,
                    "artist" to track.artist,
                )
                refreshFromRepo()
            }
        }
    }

    fun removeFromLibrary(key: String) {
        viewModelScope.launch {
            val removed = withContext(Dispatchers.IO) { repo.removeFromLibrary(key) }
            if (removed) {
                ActionLog.log("library.remove", "key" to key)
                refreshFromRepo()
                _messages.emit("Quitada de la biblioteca")
            } else {
                _messages.emit("No se pudo quitar de la biblioteca")
            }
        }
    }

    private fun requestLyrics(track: Track) {
        if (track.key == lyricsKey) return
        lyricsKey = track.key
        lyricsJob?.cancel()
        _state.update { ui ->
            if (ui.player.track?.key == track.key) {
                ui.copy(
                    player = ui.player.copy(
                        lyrics = emptyList(),
                        lyricsSynced = false,
                        lyricsSource = null,
                        lyricsLoading = true,
                    ),
                )
            } else {
                ui
            }
        }
        lyricsJob = viewModelScope.launch {
            val doc = lyrics.forTrack(
                key = track.key,
                title = track.title,
                artist = track.artist,
                album = track.album,
                durationMs = track.durationMs,
            )
            // Los tiempos por palabra (LRC enriquecido) no se tiran: son lo que
            // permite el barrido karaoke de la pantalla de reproducción.
            val lines = doc?.lines.orEmpty().map { line ->
                LyricLine(
                    startMs = line.startMs,
                    text = line.text,
                    words = line.words.map { word ->
                        LyricWord(
                            startMs = word.startMs,
                            endMs = word.endMs ?: word.startMs,
                            text = word.text,
                        )
                    },
                )
            }
            _state.update { ui ->
                if (ui.player.track?.key == track.key) {
                    ui.copy(
                        player = ui.player.copy(
                            lyrics = lines,
                            lyricsSynced = doc?.synced == true,
                            lyricsSource = doc?.source,
                            lyricsLoading = false,
                        ),
                    )
                } else {
                    ui
                }
            }
        }
    }

    fun retryLyrics() {
        val track = _state.value.player.track ?: return
        lyricsKey = null
        requestLyrics(track)
    }

    fun togglePlay() {
        if (playback.connected.value) {
            playback.togglePlayPause()
        } else {
            _state.update { it.copy(player = it.player.copy(isPlaying = !it.player.isPlaying)) }
        }
    }

    fun next() {
        if (playback.connected.value) {
            playback.next()
            return
        }
        _state.update { state ->
            val player = state.player
            val queue = player.queue
            if (queue.isEmpty()) return@update state
            val index = queue.indexOfFirst { it.key == player.track?.key }
            val nextIndex = when {
                index == -1 -> 0
                index + 1 < queue.size -> index + 1
                player.repeat == RepeatMode.All -> 0
                else -> queue.lastIndex
            }
            val nextTrack = queue[nextIndex]
            state.copy(
                player = player.copy(
                    track = nextTrack,
                    positionMs = 0L,
                    durationMs = nextTrack.durationMs,
                    isPlaying = true,
                ),
            )
        }
    }

    fun previous() {
        if (playback.connected.value) {
            playback.previous()
            return
        }
        _state.update { state ->
            val player = state.player
            if (player.positionMs > 3_000L) {
                return@update state.copy(player = player.copy(positionMs = 0L))
            }
            val queue = player.queue
            if (queue.isEmpty()) return@update state
            val index = queue.indexOfFirst { it.key == player.track?.key }
            val prevIndex = if (index <= 0) queue.lastIndex else index - 1
            val prev = queue[prevIndex]
            state.copy(
                player = player.copy(
                    track = prev,
                    positionMs = 0L,
                    durationMs = prev.durationMs,
                    isPlaying = true,
                ),
            )
        }
    }

    fun seekTo(positionMs: Long) {
        _state.update { state ->
            state.copy(player = state.player.copy(positionMs = positionMs.coerceIn(0L, state.player.durationMs)))
        }
        if (playback.connected.value) playback.seekTo(positionMs)
    }

    fun toggleShuffle() {
        val next = !_state.value.player.shuffle
        _state.update { it.copy(player = it.player.copy(shuffle = next)) }
        if (playback.connected.value) playback.setShuffle(next)
    }

    fun cycleRepeat() {
        val next = when (_state.value.player.repeat) {
            RepeatMode.Off -> RepeatMode.All
            RepeatMode.All -> RepeatMode.One
            RepeatMode.One -> RepeatMode.Off
        }
        _state.update { it.copy(player = it.player.copy(repeat = next)) }
        if (playback.connected.value) playback.cycleRepeat()
    }

    /**
     * Like de álbum: si todas las pistas ya son favoritas, las quita; si no,
     * marca todas. Se usa para el corazón de la cabecera del álbum.
     */
    fun toggleAlbumFavorite(album: Album) {
        val tracks = album.tracks.distinctBy { it.key }
        if (tracks.isEmpty()) return
        val allFavorite = tracks.all { track ->
            track.favorite || FavoriteStore.isFavorite(track.key)
        }
        val target = !allFavorite
        ActionLog.log(
            "favorite.album",
            "album" to album.title,
            "artist" to album.artist,
            "favorite" to target,
            "tracks" to tracks.size,
        )
        viewModelScope.launch {
            // Antes se llamaba a `toggleFavorite` por pista: N `refreshFromRepo()`
            // en paralelo, cada uno con su lectura completa de SQLite.
            val remoteToggled = mutableListOf<String>()
            val localToggled = mutableListOf<String>()
            withContext(Dispatchers.IO) {
                tracks.forEach { track ->
                    val current = findTrack(track.key) ?: track
                    val isFavorite = current.favorite || FavoriteStore.isFavorite(track.key)
                    if (isFavorite == target) return@forEach
                    if (current.isRemote) {
                        FavoriteStore.toggle(track.key)
                        remoteToggled += track.key
                    } else {
                        localToggled += track.key
                    }
                }
                bridge?.let { engine ->
                    localToggled.forEach { key -> runCatching { engine.toggleFavorite(key) } }
                }
            }
            val changed = remoteToggled + localToggled
            if (changed.isEmpty()) return@launch
            _state.update { state ->
                changed.fold(state) { acc, key ->
                    acc.mapTrack(key) { track -> track.copy(favorite = target) }
                }
            }
            changed.forEach { key ->
                findTrack(key)?.let { knownTracks = knownTracks + (key to it) }
            }
            if (localToggled.isNotEmpty()) refreshFromRepo()
        }
    }

    fun toggleFavorite(key: String) {        val current = findTrack(key) ?: return
        val next = !current.favorite
        ActionLog.log("favorite.toggle", "track" to key, "next" to next)
        if (current.isRemote) {
            FavoriteStore.toggle(key)
            _state.update { state -> state.mapTrack(key) { it.copy(favorite = next) } }
            knownTracks = knownTracks + (key to current.copy(favorite = next))
            return
        }
        _state.update { state -> state.mapTrack(key) { it.copy(favorite = next) } }
        knownTracks = knownTracks + (key to current.copy(favorite = next))
        val engine = bridge
        if (engine != null) {
            viewModelScope.launch(Dispatchers.IO) {
                val result = runCatching { engine.toggleFavorite(key) }
                ActionLog.log(
                    "favorite.result",
                    "track" to key,
                    "ok" to result.isSuccess,
                    "stored" to result.getOrNull(),
                    "error" to result.exceptionOrNull()?.message,
                )
                refreshFromRepo()
            }
        }
    }

    fun toggleDownload(key: String) {
        val track = findTrack(key) ?: return
        if (track.isRemote) {
            if (track.downloaded) {
                viewModelScope.launch { _messages.emit("«${track.title}» ya está descargada") }
            } else {
                downloadRemote(track)
            }
            return
        }
        viewModelScope.launch {
            _messages.emit("«${track.title}» ya está en el dispositivo")
        }
    }

    /** Descarga todas las pistas remotas del álbum que aún no estén bajadas. */
    fun downloadAlbum(albumId: String) {
        val album = album(albumId) ?: return
        val pending = album.tracks.filter { it.isRemote && !it.downloaded && !downloadJobs.containsKey(it.key) }
        if (pending.isEmpty()) {
            viewModelScope.launch { _messages.emit("No queda nada por descargar en «${album.title}»") }
            return
        }
        viewModelScope.launch { _messages.emit("Descargando ${pending.size} pistas de «${album.title}»") }
        pending.forEach { toggleDownload(it.key) }
    }

    /** Descarga una pista remota, la indexa en el SQLite del core y refresca la UI. */
    private fun downloadRemote(track: Track) {
        if (downloadJobs.containsKey(track.key)) return

        fun publish(progress: Float, status: DownloadStatus, error: String? = null) {
            _state.update { current ->
                current.copy(
                    downloads = current.downloads + (
                        track.key to DownloadUi(
                            key = track.key,
                            title = track.title,
                            progress = progress.coerceIn(0f, 1f),
                            status = status,
                            error = error,
                        )
                        ),
                )
            }
        }

        val job = viewModelScope.launch {
            // Dos descargas simultáneas como mucho: descargar un álbum lanzaba
            // veinte resoluciones a la vez y NewPipe devolvía 429.
            downloadSemaphore.withPermit { runDownload(track, ::publish) }
        }
        downloadJobs[track.key] = job
        // `remove(key, job)`: con `remove(key)` el `invokeOnCompletion` de un job
        // cancelado borraba la entrada del nuevo, dejando dos descargas del
        // mismo fichero y `cancelDownload` sin efecto.
        job.invokeOnCompletion { downloadJobs.remove(track.key, job) }
    }

    /** Cuerpo de la descarga, ya con el permiso del [downloadSemaphore]. */
    private suspend fun runDownload(
        track: Track,
        publish: (Float, DownloadStatus, String?) -> Unit,
    ) {
        ActionLog.log("download.start", "key" to track.key, "title" to track.title)
        _messages.emit("Descargando «${track.title}»…")
        publish(0f, DownloadStatus.Resolving, null)
        val audio = runCatching {
            withContext(Dispatchers.IO) { resolveRemoteAudio(track) }
        }.getOrElse { error ->
            publish(0f, DownloadStatus.Failed, error.message ?: "error de red")
            return
        }
        if (audio.isHls) {
            publish(0f, DownloadStatus.Failed, "Solo está en HLS: se puede reproducir, no descargar")
            return
        }
        val artPath = withContext(Dispatchers.IO) {
            ArtworkResolver.downloadThumbnail(
                context = getApplication(),
                key = track.key,
                url = track.cover.remoteUrl ?: audio.thumbnailUrl,
            )
        }
        publish(0f, DownloadStatus.Downloading, null)
        var lastProgress = -1f
        val file = withContext(Dispatchers.IO) {
            // `mkdirs()` y la escritura del fichero no van en el main thread.
            val dir = File(getApplication<Application>().filesDir, "media").apply { mkdirs() }
            RemoteDownloader.download(audio, dir) { progress ->
                if (progress - lastProgress >= 0.01f || progress >= 1f) {
                    lastProgress = progress
                    publish(progress, DownloadStatus.Downloading, null)
                }
            }
        }.getOrElse { error ->
            publish(lastProgress.coerceAtLeast(0f), DownloadStatus.Failed, error.message ?: "error de red")
            return
        }
        val engine = bridge
        if (engine == null) {
            publish(1f, DownloadStatus.Failed, "La biblioteca local no está disponible")
            return
        }
        publish(1f, DownloadStatus.Importing, null)
        val durationMs = if (track.durationMs > 0L) track.durationMs else audio.durationMs
        val newKey = withContext(Dispatchers.IO) {
            engine.importLocalWithKey(
                key = track.key,
                path = file.absolutePath,
                title = track.title.ifBlank { audio.title },
                artist = track.artist.ifBlank { audio.artist },
                album = track.album ?: audio.album,
                durationMs = durationMs,
                artPath = artPath,
            )
        }
        val wantsFavorite = track.favorite || FavoriteStore.isFavorite(track.key)
        if (wantsFavorite) {
            // Solo si la copia nueva no lo es ya: el core devuelve `true` cuando
            // la pista ESTABA marcada, así que togglear a ciegas la desmarcaba.
            val alreadyFavorite = withContext(Dispatchers.IO) {
                runCatching {
                    engine.findTrackByMeta(
                        artist = track.artist.ifBlank { audio.artist },
                        title = track.title.ifBlank { audio.title },
                        durationMs = durationMs,
                    )?.favorite == true
                }.getOrDefault(false)
            }
            if (!alreadyFavorite) {
                withContext(Dispatchers.IO) {
                    runCatching { engine.toggleFavorite(newKey) }
                }
            }
            FavoriteStore.remove(track.key)
        }
            refreshFromRepo()
            _state.update { current ->
                current.copy(
                    downloads = current.downloads - track.key,
                    search = current.search.copy(
                        remoteResults = current.search.remoteResults.map { item ->
                            if (item.key == track.key) item.copy(downloaded = true) else item
                        },
                    ),
                )
            }
        val label = audio.title.ifBlank { track.title }
        val bytes = withContext(Dispatchers.IO) { file.length() }
        ActionLog.log(
            "download.done",
            "key" to track.key,
            "title" to label,
            "bytes" to bytes,
            "hls" to audio.isHls,
            "art" to (artPath != null),
        )
        _messages.emit("Descargada «$label»")
    }

    /** Reintenta una descarga que quedó en [DownloadStatus.Failed]. */
    fun retryDownload(key: String) {
        val failed = _state.value.downloads[key]?.takeIf {
            it.status == DownloadStatus.Failed
        } ?: _state.value.downloads[key]
        _state.update { it.copy(downloads = it.downloads - key) }
        val track = findTrack(key)
        if (track == null) {
            viewModelScope.launch {
                _messages.emit("«${failed?.title ?: key}» ya no está disponible para descargar")
            }
            return
        }
        ActionLog.log("download.retry", "key" to key)
        downloadRemote(track)
    }

    /** Fusiona duplicados del core con copia de seguridad previa. */
    fun dedupeLibrary() {
        viewModelScope.launch {
            val count = withContext(Dispatchers.IO) { repo.duplicateCount() }
            if (count <= 0L) {
                _messages.emit("No hay canciones duplicadas")
                return@launch
            }
            // `mkdirs()` y el barrido de copias viejas son disco puro: fuera del main.
            val backedUp = withContext(Dispatchers.IO) {
                val backupDir = File(getApplication<Application>().filesDir, "backups")
                backupDir.mkdirs()
                val backup = File(backupDir, "spote-before-dedupe-${System.currentTimeMillis()}.db")
                val ok = repo.backupLibrary(backup.absolutePath)
                if (ok) {
                    backupDir.listFiles()
                        ?.filter { it.name.startsWith("spote-before-dedupe-") }
                        ?.sortedByDescending { it.lastModified() }
                        ?.drop(3)
                        ?.forEach { runCatching { it.delete() } }
                }
                ok
            }
            if (!backedUp) {
                _messages.emit("No se pudo crear la copia de seguridad")
                return@launch
            }
            val merged = withContext(Dispatchers.IO) { repo.mergeDuplicates() }
            ActionLog.log(
                "library.dedupe",
                "candidates" to count,
                "merged" to merged,
                "backup" to true,
            )
            refreshFromRepo()
            _messages.emit(
                if (merged > 0) "Fusionadas $merged canciones duplicadas" else "No se pudo fusionar",
            )
        }
    }

    fun cancelDownload(key: String) {
        downloadJobs.remove(key)?.cancel()
        _state.update { it.copy(downloads = it.downloads - key) }
        viewModelScope.launch { _messages.emit("Descarga cancelada") }
    }

    fun dismissDownload(key: String) {
        _state.update { it.copy(downloads = it.downloads - key) }
    }

    /** Rellena portadas que falten desde iTunes, en background y de una en una. */
    private fun backfillArtwork(priorityKey: String? = null) {
        val engine = bridge ?: return
        if (artworkJob?.isActive == true) return
        artworkJob = viewModelScope.launch {
            val missing = withContext(Dispatchers.IO) {
                runCatching { engine.tracksWithoutArt(80) }.getOrDefault(emptyList())
            }
            val ordered = missing.sortedByDescending { it.key == priorityKey }
            var changed = 0
            for (item in ordered.take(40)) {
                if (!artworkAttempts.add(item.key)) continue
                val art = runCatching {
                    ArtworkResolver.resolve(
                        context = getApplication(),
                        key = item.key,
                        title = item.title,
                        artist = item.artist,
                        album = item.album,
                        durationMs = item.durationMs,
                    )
                }.getOrNull()
                if (art != null && (art.localPath != null || art.remoteUrl != null)) {
                    val stored = withContext(Dispatchers.IO) {
                        runCatching {
                            engine.setTrackArt(item.key, art.localPath, art.remoteUrl)
                            engine.updateTrackMetadata(
                                item.key,
                                item.artist,
                                item.title,
                                art.album,
                                item.durationMs,
                                art.remoteUrl,
                            )
                        }.isSuccess
                    }
                    if (stored) {
                        changed++
                        _state.update { current ->
                            current.mapTrack(item.key) { track ->
                                track.copy(
                                    cover = coverFor(track.title, art.localPath, art.remoteUrl),
                                )
                            }
                        }
                        ActionLog.log(
                            "artwork.done",
                            "title" to item.title,
                            "artist" to item.artist,
                            "local" to (art.localPath != null),
                        )
                    }
                } else {
                    ActionLog.log("artwork.miss", "title" to item.title, "artist" to item.artist)
                }
                delay(180)
            }
            ActionLog.log(
                "artwork.batch",
                "missing" to missing.size,
                "changed" to changed,
                "attempted" to artworkAttempts.size,
            )
            if (changed > 0) refreshFromRepo()
        }
    }

    fun refreshArtwork() {
        artworkAttempts.clear()
        backfillArtwork(priorityKey = _state.value.player.track?.key)
    }

    private fun ensureArtwork(track: Track) {
        if (track.cover.localPath != null || track.cover.remoteUrl != null) return
        val engine = bridge ?: return
        if (!artworkAttempts.add(track.key)) return
        viewModelScope.launch {
            val art = runCatching {
                ArtworkResolver.resolve(
                    context = getApplication(),
                    key = track.key,
                    title = track.title,
                    artist = track.artist,
                    album = track.album,
                    durationMs = track.durationMs,
                )
            }.getOrNull() ?: return@launch
            val stored = withContext(Dispatchers.IO) {
                runCatching {
                    engine.setTrackArt(track.key, art.localPath, art.remoteUrl)
                    engine.updateTrackMetadata(
                        track.key,
                        track.artist,
                        track.title,
                        art.album,
                        track.durationMs,
                        art.remoteUrl,
                    )
                }.isSuccess
            }
            if (!stored) return@launch
            ActionLog.log("artwork.done", "title" to track.title, "artist" to track.artist)
            _state.update { current ->
                current.mapTrack(track.key) { item ->
                    item.copy(cover = coverFor(item.title, art.localPath, art.remoteUrl))
                }
            }
            refreshFromRepo()
        }
    }

    private fun findTrack(key: String): Track? {
        val current = _state.value
        return (current.library.tracks +
            current.home.recent +
            current.search.results +
            current.search.remoteResults +
            current.player.queue +
            current.albumDetails.values.flatMap { it.tracks } +
            current.artistDetails.values.flatMap { profile ->
                profile.topTracks + profile.albums.flatMap { it.tracks }
            } +
            albumCache.values.flatMap { it.tracks } +
            listOfNotNull(current.player.track))
            .firstOrNull { it.key == key }
    }

    // ------------------------------------------------------------------ listas

    fun playlists(): List<Playlist> =
        (_state.value.library.playlists + _state.value.home.playlists).distinctBy { it.id }

    fun createPlaylist(name: String, onCreated: (String?) -> Unit = {}) {
        val trimmed = name.trim()
        if (trimmed.isEmpty()) return
        viewModelScope.launch {
            val id = withContext(Dispatchers.IO) { repo.createPlaylist(trimmed) }
            ActionLog.log("playlist.create", "name" to trimmed, "ok" to (id != null))
            if (id == null) {
                _messages.emit("Las playlists necesitan la biblioteca local")
            } else {
                refreshFromRepo()
                _messages.emit("Playlist «$trimmed» creada")
            }
            onCreated(id)
        }
    }

    fun deletePlaylist(id: String) {
        viewModelScope.launch {
            val ok = withContext(Dispatchers.IO) { repo.deletePlaylist(id) }
            if (ok) {
                refreshFromRepo()
                _messages.emit("Playlist eliminada")
            } else {
                _messages.emit("No se pudo eliminar la playlist")
            }
        }
    }

    fun addToPlaylist(id: String, key: String) {
        viewModelScope.launch {
            val ok = withContext(Dispatchers.IO) { repo.addToPlaylist(id, key) }
            refreshFromRepo()
            _messages.emit(if (ok) "Añadida a la playlist" else "No se pudo añadir")
        }
    }

    fun removeFromPlaylist(id: String, key: String) {
        viewModelScope.launch {
            val ok = withContext(Dispatchers.IO) { repo.removeFromPlaylist(id, key) }
            refreshFromRepo()
            _messages.emit(if (ok) "Quitada de la playlist" else "No se pudo quitar")
        }
    }

    // -------------------------------------------------------------------- cola

    fun playQueueItem(index: Int) {
        val queue = _state.value.player.queue
        val track = queue.getOrNull(index) ?: return
        if (playback.connected.value) {
            playback.playAt(index)
        }
        _state.update {
            it.copy(player = it.player.copy(track = track, positionMs = 0L, isPlaying = true))
        }
    }

    fun moveQueueItem(from: Int, to: Int) {
        val queue = _state.value.player.queue
        if (from !in queue.indices) return
        ActionLog.log("queue.move", "from" to from, "to" to to)
        val target = to.coerceIn(0, queue.lastIndex)
        if (from == target) return
        val moved = queue.toMutableList().apply { add(target, removeAt(from)) }
        _state.update { it.copy(player = it.player.copy(queue = moved)) }
        if (playback.connected.value) playback.moveInQueue(from, target)
    }

    fun removeQueueItem(index: Int) {
        val queue = _state.value.player.queue
        if (index !in queue.indices) return
        ActionLog.log("queue.remove", "index" to index)
        val playerState = _state.value.player
        // Comparar por clave fallaba con la misma canción repetida en la cola:
        // lo que importa es si el índice borrado era el que suena.
        val active = if (playerState.activeIndex >= 0) {
            playerState.activeIndex
        } else {
            queue.indexOfFirst { it.key == playerState.track?.key }
        }
        val remaining = queue.toMutableList().apply { removeAt(index) }
        val activeAfter = when {
            active < 0 -> -1
            index < active -> active - 1
            else -> active
        }
        _state.update { current ->
            current.copy(
                player = current.player.copy(
                    queue = remaining,
                    track = if (index == active) {
                        remaining.getOrNull(activeAfter.coerceAtLeast(0))
                    } else {
                        current.player.track
                    },
                    activeIndex = if (remaining.isEmpty()) {
                        -1
                    } else {
                        activeAfter.coerceIn(0, remaining.lastIndex)
                    },
                ),
            )
        }
        if (playback.connected.value) playback.removeAt(index)
    }

    fun enqueue(track: Track) {
        ActionLog.log("queue.add", "key" to track.key, "title" to track.title)
        if (track.isRemote && track.localPath == null) {
            viewModelScope.launch {
                _messages.emit("Resolviendo «${track.title}»…")
                val audio = runCatching { resolveRemoteAudio(track) }.getOrNull()
                if (audio == null) {
                    _messages.emit("No se pudo resolver la pista")
                    return@launch
                }
                val resolved = track.copy(
                    streamUrl = audio.url,
                    streamMimeType = audio.mimeType,
                    durationMs = if (track.durationMs > 0L) track.durationMs else audio.durationMs,
                )
                val playbackTrack = resolved.toPlaybackTrack()
                if (playbackTrack == null || !playback.addToQueue(playbackTrack)) {
                    _messages.emit("La cola no está lista todavía")
                } else {
                    _messages.emit("Añadida a la cola")
                }
            }
            return
        }
        val playbackTrack = track.toPlaybackTrack()
        if (playbackTrack == null) {
            viewModelScope.launch { _messages.emit("Esta pista no tiene archivo reproducible") }
            return
        }
        if (playback.addToQueue(playbackTrack)) {
            viewModelScope.launch { _messages.emit("Añadida a la cola") }
        } else {
            viewModelScope.launch { _messages.emit("La cola no está lista todavía") }
        }
    }

    // ------------------------------------------------------------- sala social

    /** Aplica el estado de la sala: pista, posición de servidor y play/pause. */
    fun syncWithRoom(track: Track, positionMs: Long, playing: Boolean) {
        val sameTrack = _state.value.player.track?.key == track.key
        if (sameTrack && playback.connected.value) {
            playback.seekTo(positionMs)
            playback.setPlaying(playing)
            _state.update {
                it.copy(player = it.player.copy(positionMs = positionMs, isPlaying = playing))
            }
            return
        }

        if (track.isRemote && track.localPath == null) {
            viewModelScope.launch {
                val audio = runCatching { resolveRemoteAudio(track) }.getOrNull() ?: return@launch
                val resolved = track.copy(
                    streamUrl = audio.url,
                    streamMimeType = audio.mimeType,
                    album = track.album ?: audio.album,
                    durationMs = if (track.durationMs > 0L) track.durationMs else audio.durationMs,
                    cover = track.cover.remoteUrl?.let { track.cover }
                        ?: coverFor(audio.title, null, audio.thumbnailUrl),
                )
                val playbackTrack = resolved.toPlaybackTrack() ?: return@launch
                _state.update {
                    it.copy(
                        player = PlayerState(
                            track = resolved,
                            isPlaying = playing,
                            positionMs = positionMs,
                            durationMs = resolved.durationMs,
                            queue = listOf(resolved),
                        ),
                    )
                }
                requestLyrics(resolved)
                playback.playQueue(
                    listOf(playbackTrack),
                    0,
                    positionMs,
                    autoPlay = playing,
                )
            }
            return
        }

        viewModelScope.launch {
            // `playerFor` lee SQLite: en el main thread congelaba la UI de la sala.
            val next = withContext(Dispatchers.IO) { repo.playerFor(track) }
            val playable = next.queue.mapNotNull { it.toPlaybackTrack() }
            if (playable.isEmpty()) return@launch
            val index = playable.indexOfFirst { it.key == track.key }.coerceAtLeast(0)
            _state.update {
                it.copy(
                    player = next.copy(
                        isPlaying = playing,
                        positionMs = positionMs,
                    ),
                )
            }
            requestLyrics(track)
            playback.playQueue(playable, index, positionMs, autoPlay = playing)
        }
    }

    /**
     * Importa audio del selector del sistema. Copia al almacenamiento privado,
     * lee los tags con MediaMetadataRetriever y lo indexa en el SQLite del core.
     */
    fun importUris(uris: List<Uri>) {
        if (uris.isEmpty() || bridge == null) return
        ActionLog.log("import.start", "files" to uris.size)
        viewModelScope.launch {
            _messages.emit("Importando ${uris.size} archivo(s)…")
            val result = withContext(Dispatchers.IO) { importBlocking(uris) }
            refreshFromRepo()
            backfillArtwork()
            ActionLog.log("import.done", "ok" to result.first, "failed" to result.second)
            val text = buildString {
                append("Importadas ${result.first} canciones")
                if (result.second > 0) append(" · ${result.second} con error")
            }
            _messages.emit(text)
        }
    }

    private fun importBlocking(uris: List<Uri>): Pair<Int, Int> {
        val engine = bridge ?: return 0 to uris.size
        val context = getApplication<Application>()
        val resolver = context.contentResolver
        val mediaDir = File(context.filesDir, "media").apply { mkdirs() }
        var imported = 0
        var failed = 0

        uris.forEach { uri ->
            var target: File? = null
            try {
                val displayName = resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)
                    ?.use { cursor ->
                        if (cursor.moveToFirst()) cursor.getString(0) else null
                    }
                    ?: "audio"

                val mime = resolver.getType(uri)
                val extension = MimeTypeMap.getSingleton().getExtensionFromMimeType(mime)
                    ?: displayName.substringAfterLast('.', "opus")

                val id = UUID.randomUUID().toString()
                target = File(mediaDir, "$id.$extension")
                resolver.openInputStream(uri)?.use { input ->
                    target.outputStream().use { output -> input.copyTo(output) }
                } ?: error("no se pudo abrir el archivo")

                val retriever = MediaMetadataRetriever()
                var title = displayName.substringBeforeLast('.')
                var artist = "Desconocido"
                var album: String? = null
                var durationMs = 0L
                var artPath: String? = null
                try {
                    retriever.setDataSource(context, uri)
                    retriever.extractMetadata(MediaMetadataRetriever.METADATA_KEY_TITLE)
                        ?.takeIf { it.isNotBlank() }
                        ?.let { title = it }
                    retriever.extractMetadata(MediaMetadataRetriever.METADATA_KEY_ARTIST)
                        ?.takeIf { it.isNotBlank() }
                        ?.let { artist = it }
                    retriever.extractMetadata(MediaMetadataRetriever.METADATA_KEY_ALBUM)
                        ?.takeIf { it.isNotBlank() }
                        ?.let { album = it }
                    retriever.extractMetadata(MediaMetadataRetriever.METADATA_KEY_DURATION)
                        ?.toLongOrNull()
                        ?.let { durationMs = it }
                    retriever.embeddedPicture?.let { picture ->
                        val art = File(mediaDir, "$id.jpg")
                        art.writeBytes(picture)
                        artPath = art.absolutePath
                    }
                } finally {
                    retriever.release()
                }

                engine.importLocal(
                    path = target.absolutePath,
                    title = title,
                    artist = artist,
                    album = album,
                    durationMs = durationMs,
                    artPath = artPath,
                )
                imported++
            } catch (error: Exception) {
                failed++
                target?.delete()
            }
        }
        return imported to failed
    }

    private fun PlaybackUiState.toPlayerState(existing: PlayerState): PlayerState {
        val ui = state.value
        if (
            knownLibraryRef !== ui.library.tracks ||
            knownRecentRef !== ui.home.recent ||
            knownQueueRef !== ui.player.queue
        ) {
            knownLibraryRef = ui.library.tracks
            knownRecentRef = ui.home.recent
            knownQueueRef = ui.player.queue
            knownTracks = (ui.library.tracks + ui.home.recent + ui.player.queue)
                .associateBy { it.key }
        }
        val known = knownTracks
        fun map(pb: PlaybackTrack): Track = known[pb.key] ?: Track(
            key = pb.key,
            title = pb.title,
            artist = pb.artist,
            album = pb.album,
            durationMs = pb.durationMs,
            cover = coverFor(pb.title, pb.artUri?.toFilePath()),
            downloaded = true,
            localPath = pb.uri.toFilePath(),
        )
        val mapped = current?.let(::map)
        // La cola cambia muy poco; reutilizarla evita remapear cientos de pistas
        // en cada tick de posición (500 ms).
        val sameQueue = existing.queue.size == queue.size &&
            existing.queue.indices.all { existing.queue[it].key == queue[it].key }
        if (existing.track?.key != mapped?.key) {
            ActionLog.log(
                "playback.track",
                "key" to mapped?.key,
                "title" to mapped?.title,
                "artist" to mapped?.artist,
                "playing" to isPlaying,
            )
        }
        val sameTrack = existing.track?.key == mapped?.key
        return PlayerState(
            // `positionMs` solo refleja el último evento estructural: la posición
            // viva viaja por [progress] y no invalida la composición.
            track = mapped,
            isPlaying = isPlaying,
            positionMs = positionMs,
            durationMs = if (durationMs > 0L) durationMs else mapped?.durationMs ?: 0L,
            shuffle = shuffle,
            repeat = when (repeatMode) {
                1 -> RepeatMode.All
                2 -> RepeatMode.One
                else -> RepeatMode.Off
            },
            queue = if (sameQueue) existing.queue else queue.map(::map),
            lyrics = if (sameTrack) existing.lyrics else emptyList(),
            lyricsSynced = if (sameTrack) existing.lyricsSynced else false,
            lyricsSource = if (sameTrack) existing.lyricsSource else null,
            lyricsLoading = if (sameTrack) existing.lyricsLoading else false,
            isBuffering = isBuffering,
            playbackSpeed = playbackSpeed,
            skipSilence = skipSilence,
            // Los ajustes del temporizador y la letra los gobierna el ViewModel.
            sleepTimerEndMs = existing.sleepTimerEndMs,
            lyricsOffsetMs = existing.lyricsOffsetMs,
            error = if (sameTrack) existing.error else null,
            activeIndex = currentIndex,
        )
    }

    private fun refreshFromRepo() {
        viewModelScope.launch {
            val previous = _state.value.search
            val loaded = withContext(Dispatchers.IO) {
                Loaded(
                    home = repo.home(),
                    search = repo.search(previous.query),
                    library = repo.library(),
                    player = PlayerState(),
                )
            }
            _state.update { state ->
                state.copy(
                    home = loaded.home,
                    search = loaded.search.copy(
                        remoteResults = state.search.remoteResults,
                        remoteAlbums = state.search.remoteAlbums,
                        remoteArtists = state.search.remoteArtists,
                        remoteLoading = state.search.remoteLoading,
                        remoteError = state.search.remoteError,
                        recentQueries = state.search.recentQueries,
                    ),
                    library = loaded.library,
                )
            }
        }
    }

    private companion object {
        /** Ventana (ms restantes) en la que se pre-resuelve la pista siguiente. */
        const val PRE_RESOLVE_FROM_MS = 1_000L
        const val PRE_RESOLVE_TO_MS = 18_000L

        /** Precompiladas: `normalizeName` se llama miles de veces por pantalla. */
        val DIACRITICS = Regex("\\p{M}+")
        val NON_ALNUM = Regex("[^a-z0-9]+")
    }
}

private fun AppUiState.mapTrack(key: String, transform: (Track) -> Track): AppUiState {    fun List<Track>.mapTracks() = map { if (it.key == key) transform(it) else it }
    fun List<Album>.mapAlbums() = map { album -> album.copy(tracks = album.tracks.mapTracks()) }

    return copy(
        home = home.copy(
            recent = home.recent.mapTracks(),
            albums = home.albums.mapAlbums(),
            playlists = home.playlists.map { playlist -> playlist.copy(tracks = playlist.tracks.mapTracks()) },
        ),
        search = search.copy(
            results = search.results.mapTracks(),
            albums = search.albums.mapAlbums(),
            remoteResults = search.remoteResults.mapTracks(),
            remoteAlbums = search.remoteAlbums.mapAlbums(),
        ),
        library = library.copy(
            tracks = library.tracks.mapTracks(),
            albums = library.albums.mapAlbums(),
            playlists = library.playlists.map { playlist -> playlist.copy(tracks = playlist.tracks.mapTracks()) },
        ),
        albumDetails = albumDetails.mapValues { (_, album) -> album.copy(tracks = album.tracks.mapTracks()) },
        artistDetails = artistDetails.mapValues { (_, profile) ->
            profile.copy(
                topTracks = profile.topTracks.mapTracks(),
                albums = profile.albums.mapAlbums(),
            )
        },
        player = player.copy(
            track = player.track?.let { if (it.key == key) transform(it) else it },
            queue = player.queue.mapTracks(),
        ),
    )
}

private fun Track.toPlaybackTrack(): PlaybackTrack? {
    val resolved = localPath?.let { path ->
        if (path.contains("://")) path else File(path).toURI().toString()
    } ?: streamUrl ?: return null
    return PlaybackTrack(
        key = key,
        uri = resolved,
        title = title,
        artist = artist,
        album = album,
        artUri = cover.localPath?.let { File(it).toURI().toString() } ?: cover.remoteUrl,
        durationMs = durationMs,
        mimeType = streamMimeType,
    )
}

private fun String.toFilePath(): String? = when {
    startsWith("file://") -> runCatching { URI(this).path }.getOrNull()
    startsWith("/") -> this
    else -> null
}

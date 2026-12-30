package dev.spote.app.playback

/**
 * A single playable item for the Media3 layer. [uri] may be a `file://`, `content://`
 * or `http(s)://` URI; Media3 chooses the right data source automatically.
 */
data class PlaybackTrack(
    val key: String,
    val uri: String,
    val title: String,
    val artist: String,
    val album: String? = null,
    val artUri: String? = null,
    val durationMs: Long = 0L,
    /** Necesario para HLS sin extensión `.m3u8` (SoundCloud). */
    val mimeType: String? = null,
)

/**
 * Progreso de reproducción de alta frecuencia (posición/duración).
 *
 * Viaja por [PlaybackConnection.progress], que se actualiza cada 200 ms mientras
 * suena, y está deliberadamente separado de [PlaybackUiState]: mutar el estado
 * estructural en cada tick recomponía toda la UI cinco veces por segundo.
 */
data class PlaybackProgress(
    val positionMs: Long = 0L,
    val durationMs: Long = 0L,
)

/**
 * Error de reproducción emitido por [PlaybackConnection.errors].
 *
 * [isHttpExpired] es true cuando la causa es un HTTP 403/410 o un error de E/S
 * de la fuente: los enlaces directos de streaming cadukan y hay que re-resolver
 * la pista en vez de reintentar la misma URL.
 */
data class PlaybackErrorEvent(
    val trackKey: String?,
    val message: String,
    val isHttpExpired: Boolean,
    val errorCode: Int,
)

/**
 * Snapshot of the real player state exposed to the UI.
 *
 * [repeatMode] uses the app-level mapping: 0 = off, 1 = all, 2 = one.
 *
 * Solo se muta en eventos estructurales (cambio de pista, play/pause, buffering,
 * shuffle, repeat, velocidad, edición de cola, seek); la posición de alta
 * frecuencia vive en [PlaybackProgress]. [positionMs]/[durationMs] se siguen
 * sincronizando aquí en cada evento estructural para compatibilidad.
 */
data class PlaybackUiState(
    val current: PlaybackTrack? = null,
    val isPlaying: Boolean = false,
    val positionMs: Long = 0L,
    val durationMs: Long = 0L,
    val shuffle: Boolean = false,
    val repeatMode: Int = 0,
    val queue: List<PlaybackTrack> = emptyList(),
    val isBuffering: Boolean = false,
    val playbackSpeed: Float = 1f,
    val skipSilence: Boolean = false,
    val currentIndex: Int = -1,
)

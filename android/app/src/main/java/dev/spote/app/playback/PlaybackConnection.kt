package dev.spote.app.playback

import android.content.ComponentName
import android.content.Context
import android.net.Uri
import android.os.Bundle
import android.util.Log
import androidx.core.content.ContextCompat
import androidx.media3.common.MediaItem
import androidx.media3.common.MediaMetadata
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.datasource.HttpDataSource
import androidx.media3.session.MediaController
import androidx.media3.session.SessionCommand
import androidx.media3.session.SessionToken
import com.google.common.util.concurrent.ListenableFuture
import dev.spote.app.logging.ActionLog
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asSharedFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch

/**
 * Single point of contact between the UI and [SpotePlaybackService].
 *
 * A [MediaController] is bound asynchronously; until it is ready, [playQueue] requests are kept
 * and applied on connection. All public methods, [connect] and [release] must be called from the
 * main thread, as required by Media3's `MediaController` API.
 *
 * State is split in two flows:
 * - [state]: structural snapshot (track, play/pause, buffering, shuffle, repeat, speed, queue,
 *   seek). Mutated only on structural events.
 * - [progress]: high-frequency position/duration, polled every 200 ms while playing. Mutating
 *   [state] on every position tick recomposed the whole UI five times per second.
 */
class PlaybackConnection(context: Context) {

    private val appContext: Context = context.applicationContext
    private val sessionToken = SessionToken(
        appContext,
        ComponentName(appContext, SpotePlaybackService::class.java),
    )

    private val _state = MutableStateFlow(PlaybackUiState())
    val state: StateFlow<PlaybackUiState> = _state.asStateFlow()

    /** Posición/duración de alta frecuencia; no muta [state] en cada tick. */
    private val _progress = MutableStateFlow(PlaybackProgress())
    val progress: StateFlow<PlaybackProgress> = _progress.asStateFlow()

    /**
     * Errores de reproducción. `extraBufferCapacity` permite emitir sin suspender
     * aunque no haya colectores activos en ese instante.
     */
    private val _errors = MutableSharedFlow<PlaybackErrorEvent>(extraBufferCapacity = 8)
    val errors: SharedFlow<PlaybackErrorEvent> = _errors.asSharedFlow()

    private val _connected = MutableStateFlow(false)
    val connected: StateFlow<Boolean> = _connected.asStateFlow()

    private var controller: MediaController? = null
    private var controllerFuture: ListenableFuture<MediaController>? = null
    private var scope: CoroutineScope? = null
    private var pollJob: Job? = null
    private var reconnectJob: Job? = null
    private var reconnectAttempts = 0
    private var pendingQueue: PendingQueue? = null
    private var cachedQueue: List<PlaybackTrack> = emptyList()
    private var cachedQueueDirty = true

    /**
     * `Player` no publica el "skip silence" (solo [androidx.media3.exoplayer.ExoPlayer]),
     * así que el controlador recuerda el ajuste que envió por el comando propio.
     */
    private var skipSilenceEnabled = false

    /** Incremented on release/reset so stale connection callbacks cannot publish state. */
    private var generation = 0

    private data class PendingQueue(
        val tracks: List<PlaybackTrack>,
        val startIndex: Int,
        val startPositionMs: Long = 0L,
        val autoPlay: Boolean = true,
    )

    private val controllerListener = object : MediaController.Listener {
        override fun onDisconnected(controller: MediaController) {
            if (this@PlaybackConnection.controller === controller) {
                this@PlaybackConnection.controller = null
            }
            pollJob?.cancel()
            pollJob = null
            _connected.value = false
            _state.value = _state.value.copy(isPlaying = false, isBuffering = false)
            // Reconexión automática: el servicio se vuelve a bindear solo y
            // pendingQueue se conserva para aplicarla al reconectar.
            scheduleReconnect()
        }
    }

    private val playerListener = object : Player.Listener {
        override fun onEvents(player: Player, events: Player.Events) {
            if (events.contains(Player.EVENT_TIMELINE_CHANGED)) {
                cachedQueueDirty = true
            }
            refresh()
            syncPolling()
        }

        override fun onTimelineChanged(timeline: androidx.media3.common.Timeline, reason: Int) {
            cachedQueueDirty = true
        }

        override fun onPlayerError(error: PlaybackException) {
            Log.w(TAG, "Playback error", error)
            val trackKey = controller?.currentMediaItem?.mediaId
            val isHttpExpired = isHttpExpiredError(error)
            val message = error.message ?: error.errorCodeName
            ActionLog.log(
                "player.error",
                "code" to error.errorCode,
                "message" to message,
                "httpExpired" to isHttpExpired,
                "track" to trackKey,
            )
            _errors.tryEmit(
                PlaybackErrorEvent(
                    trackKey = trackKey,
                    message = message,
                    isHttpExpired = isHttpExpired,
                    errorCode = error.errorCode,
                ),
            )
        }
    }

    /**
     * Binds the controller. Safe to call multiple times; subsequent calls are ignored while a
     * controller exists. A failed connection is logged and leaves [connected] false.
     */
    fun connect(scope: CoroutineScope) {
        this.scope = scope
        if (controller != null || controllerFuture != null) return

        val requestGeneration = ++generation
        val future = MediaController.Builder(appContext, sessionToken)
            .setListener(controllerListener)
            .buildAsync()
        controllerFuture = future

        future.addListener({
            if (controllerFuture === future) {
                controllerFuture = null
            }
            if (requestGeneration == generation) {
                try {
                    val connectedController = future.get()
                    controller = connectedController
                    connectedController.addListener(playerListener)
                    reconnectAttempts = 0
                    _connected.value = connectedController.isConnected

                    pendingQueue?.let { pending ->
                        pendingQueue = null
                        playQueue(
                            pending.tracks,
                            pending.startIndex,
                            pending.startPositionMs,
                            pending.autoPlay,
                        )
                    }
                    refresh()
                    syncPolling()
                } catch (e: Exception) {
                    Log.w(TAG, "Failed to connect to the playback service", e)
                    _connected.value = false
                    _state.value = _state.value.copy(isPlaying = false)
                    scheduleReconnect()
                }
            }
        }, ContextCompat.getMainExecutor(appContext))
    }

    /** Unbinds the controller. Service playback itself is not stopped (use [stop] for that). */
    fun release() {
        generation++
        reconnectAttempts = 0
        pollJob?.cancel()
        pollJob = null
        reconnectJob?.cancel()
        reconnectJob = null
        scope = null
        pendingQueue = null

        val current = controller
        controller = null
        val future = controllerFuture
        controllerFuture = null

        if (current != null) {
            current.removeListener(playerListener)
            current.release()
        } else if (future != null) {
            MediaController.releaseFuture(future)
        }

        _connected.value = false
        _state.value = PlaybackUiState()
        _progress.value = PlaybackProgress()
    }

    /**
     * Replaces the queue and starts playback at [startIndex]. If the controller is still
     * connecting, the request is applied as soon as it is ready.
     */
    fun playQueue(
        tracks: List<PlaybackTrack>,
        startIndex: Int,
        startPositionMs: Long = 0L,
        autoPlay: Boolean = true,
    ) {
        if (tracks.isEmpty()) {
            stop()
            return
        }

        val player = controller
        if (player == null || !player.isConnected) {
            pendingQueue = PendingQueue(tracks, startIndex, startPositionMs, autoPlay)
            ensureConnected()
            return
        }

        val mediaItems = tracks.map(::toMediaItem)
        val index = startIndex.coerceIn(0, tracks.lastIndex)
        player.setMediaItems(mediaItems, index, startPositionMs.coerceAtLeast(0L))
        player.prepare()
        player.playWhenReady = autoPlay
        cachedQueueDirty = true
        refresh()
        syncPolling()
    }

    /** Salta a la pista [index] de la cola actual. */
    fun playAt(index: Int) {
        val player = controller
        if (player == null) {
            ensureConnected()
            return
        }
        if (index !in 0 until player.mediaItemCount) return
        player.seekToDefaultPosition(index)
        player.play()
        refresh()
        syncPolling()
    }

    fun setPlaying(playing: Boolean) {
        val player = controller
        if (player == null) {
            ensureConnected()
            return
        }
        if (playing) {
            if (player.playbackState == Player.STATE_IDLE) player.prepare()
            player.play()
        } else {
            player.pause()
        }
        refresh()
        syncPolling()
    }

    fun moveInQueue(from: Int, to: Int): Boolean {
        val player = controller
        if (player == null) {
            ensureConnected()
            return false
        }
        if (from !in 0 until player.mediaItemCount) return false
        val target = to.coerceIn(0, player.mediaItemCount - 1)
        if (from == target) return false
        player.moveMediaItem(from, target)
        cachedQueueDirty = true
        refresh()
        return true
    }

    fun removeAt(index: Int): Boolean {
        val player = controller
        if (player == null) {
            ensureConnected()
            return false
        }
        if (index !in 0 until player.mediaItemCount) return false
        player.removeMediaItem(index)
        if (player.mediaItemCount == 0) player.stop()
        cachedQueueDirty = true
        refresh()
        syncPolling()
        return true
    }

    /** Añade al final de la cola; false si el player aún no está listo. */
    fun addToQueue(track: PlaybackTrack): Boolean {
        val player = controller
        if (player == null) {
            ensureConnected()
            return false
        }
        if (!player.isConnected) return false
        player.addMediaItem(toMediaItem(track))
        cachedQueueDirty = true
        refresh()
        return true
    }

    /** Inserta [track] justo después de la pista actual. */
    fun addNextInQueue(track: PlaybackTrack): Boolean {
        val player = controller
        if (player == null) {
            ensureConnected()
            return false
        }
        if (!player.isConnected) return false
        val insertAt = (player.currentMediaItemIndex + 1).coerceIn(0, player.mediaItemCount)
        player.addMediaItem(insertAt, toMediaItem(track))
        cachedQueueDirty = true
        refresh()
        return true
    }

    /**
     * Sustituye la pista en [index] por [track]; sirve para re-resolver una URL
     * caducada sin perder la posición de la cola.
     */
    fun replaceMediaItem(index: Int, track: PlaybackTrack): Boolean {
        val player = controller
        if (player == null) {
            ensureConnected()
            return false
        }
        if (index !in 0 until player.mediaItemCount) return false
        player.replaceMediaItem(index, toMediaItem(track))
        cachedQueueDirty = true
        refresh()
        return true
    }

    fun togglePlayPause() {
        val player = controller
        if (player == null) {
            ensureConnected()
            return
        }
        ActionLog.log("player.toggle", "playing" to player.isPlaying)
        if (player.isPlaying) {
            player.pause()
        } else {
            when (player.playbackState) {
                Player.STATE_IDLE -> player.prepare()
                Player.STATE_ENDED -> player.seekToDefaultPosition()
            }
            player.play()
        }
        refresh()
        syncPolling()
    }

    fun next() {
        val player = controller
        if (player == null) {
            ensureConnected()
            return
        }
        ActionLog.log("player.next", "index" to player.currentMediaItemIndex)
        if (player.hasNextMediaItem()) {
            player.seekToNextMediaItem()
        }
        refresh()
    }

    fun previous() {
        val player = controller
        if (player == null) {
            ensureConnected()
            return
        }
        ActionLog.log("player.previous", "position" to player.currentPosition)
        // Standard music-player behavior: restart the current track after 3 seconds.
        if (player.currentPosition > PREVIOUS_RESTART_MS) {
            player.seekTo(0L)
        } else if (player.hasPreviousMediaItem()) {
            player.seekToPreviousMediaItem()
        } else {
            player.seekTo(0L)
        }
        refresh()
    }

    fun seekTo(ms: Long) {
        val player = controller
        if (player == null) {
            ensureConnected()
            return
        }
        val duration = player.duration
        val target = if (duration > 0L) ms.coerceIn(0L, duration) else ms.coerceAtLeast(0L)
        ActionLog.log("player.seek", "to" to target, "duration" to duration)
        player.seekTo(target)
        refresh()
    }

    fun setShuffle(enabled: Boolean) {
        val player = controller
        if (player == null) {
            ensureConnected()
            return
        }
        player.shuffleModeEnabled = enabled
        refresh()
    }

    /** Cycles off -> all -> one -> off. */
    fun cycleRepeat() {
        val player = controller
        if (player == null) {
            ensureConnected()
            return
        }
        val next = when (player.repeatMode) {
            Player.REPEAT_MODE_OFF -> Player.REPEAT_MODE_ALL
            Player.REPEAT_MODE_ALL -> Player.REPEAT_MODE_ONE
            else -> Player.REPEAT_MODE_OFF
        }
        player.repeatMode = next
        refresh()
    }

    fun setPlaybackSpeed(speed: Float) {
        if (!speed.isFinite() || speed <= 0f) return
        val player = controller
        if (player == null) {
            ensureConnected()
            return
        }
        player.setPlaybackSpeed(speed)
        refresh()
    }

    fun setSkipSilence(enabled: Boolean) {
        skipSilenceEnabled = enabled
        val player = controller
        if (player == null) {
            ensureConnected()
            refresh()
            return
        }
        val command = SessionCommand(SpotePlaybackService.COMMAND_SET_SKIP_SILENCE, Bundle.EMPTY)
        if (player.isSessionCommandAvailable(command)) {
            val args = Bundle().apply { putBoolean(SpotePlaybackService.ARG_SKIP_SILENCE, enabled) }
            player.sendCustomCommand(command, args)
        }
        refresh()
    }

    fun stop() {
        pendingQueue = null
        val player = controller ?: return
        player.stop()
        refresh()
        syncPolling()
    }

    /**
     * Reintenta la conexión cuando no hay controller (p. ej. la acción llegó
     * tras una desconexión). [pendingQueue] no se toca: se aplicará al conectar.
     */
    private fun ensureConnected() {
        val currentScope = scope ?: return
        if (controller == null && controllerFuture == null) {
            connect(currentScope)
        }
    }

    /**
     * Programa una reconexión con backoff exponencial acotado. Los callbacks
     * viejos (generación distinta) no publican estado ni reconectan.
     */
    private fun scheduleReconnect() {
        val currentScope = scope ?: return
        if (controller != null || controllerFuture != null) return
        reconnectJob?.cancel()
        val requestGeneration = generation
        val shift = reconnectAttempts.coerceAtMost(MAX_RECONNECT_SHIFT)
        val delayMs = (RECONNECT_BASE_MS shl shift).coerceAtMost(RECONNECT_MAX_MS)
        reconnectAttempts += 1
        reconnectJob = currentScope.launch(Dispatchers.Main.immediate) {
            delay(delayMs)
            if (requestGeneration == generation &&
                controller == null &&
                controllerFuture == null
            ) {
                connect(currentScope)
            }
        }
    }

    /** Starts/stops the 200 ms progress poll based on the live controller state. */
    private fun syncPolling() {
        val player = controller
        val shouldPoll = player != null && player.isConnected && player.isPlaying
        if (!shouldPoll) {
            pollJob?.cancel()
            pollJob = null
            return
        }
        if (pollJob?.isActive == true) return

        val pollScope = scope ?: return
        pollJob = pollScope.launch(Dispatchers.Main.immediate) {
            while (isActive) {
                val activePlayer = controller
                if (activePlayer == null || !activePlayer.isConnected || !activePlayer.isPlaying) break
                updateProgress(activePlayer)
                delay(PROGRESS_POLL_MS)
            }
        }
    }

    /**
     * Solo actualiza [progress]. [state] se reserva para eventos estructurales
     * para no recomponer la UI en cada tick de posición.
     */
    private fun updateProgress(player: MediaController) {
        try {
            if (!player.isConnected) return
            _progress.value = PlaybackProgress(
                positionMs = player.currentPosition.coerceAtLeast(0L),
                durationMs = player.duration.coerceAtLeast(0L),
            )
        } catch (e: IllegalStateException) {
            // The controller was released or disconnected between calls.
        }
    }

    /** Maps Media3 state into [PlaybackUiState]. Never throws on a disconnected controller. */
    private fun refresh() {
        val player = controller
        if (player == null) {
            _connected.value = false
            return
        }

        try {
            if (!player.isConnected) {
                _connected.value = false
                _state.value = _state.value.copy(isPlaying = false, isBuffering = false)
                return
            }

            _connected.value = true
            if (cachedQueueDirty || cachedQueue.size != player.mediaItemCount) {
                cachedQueue = (0 until player.mediaItemCount).map { toTrack(player.getMediaItemAt(it)) }
                cachedQueueDirty = false
            }
            val queue = cachedQueue
            val currentIndex = player.currentMediaItemIndex
            val current = cachedQueue.getOrNull(currentIndex)
                ?: player.currentMediaItem?.let(::toTrack)
            val playerDuration = player.duration
            val duration = if (playerDuration > 0L) {
                playerDuration
            } else {
                current?.durationMs ?: 0L
            }
            val position = player.currentPosition.coerceAtLeast(0L)

            _state.value = PlaybackUiState(
                current = current,
                isPlaying = player.isPlaying,
                positionMs = position,
                durationMs = duration,
                shuffle = player.shuffleModeEnabled,
                repeatMode = repeatModeToApp(player.repeatMode),
                queue = queue,
                isBuffering = player.playbackState == Player.STATE_BUFFERING,
                playbackSpeed = player.playbackParameters.speed,
                skipSilence = skipSilenceEnabled,
                currentIndex = currentIndex,
            )
            // El progreso también se sincroniza en los eventos estructurales.
            _progress.value = PlaybackProgress(
                positionMs = position,
                durationMs = duration.coerceAtLeast(0L),
            )
        } catch (e: IllegalStateException) {
            // The controller was released or disconnected between calls.
            Log.w(TAG, "Player state is no longer available", e)
            _connected.value = false
            _state.value = _state.value.copy(isPlaying = false, isBuffering = false)
        }
    }

    /**
     * true cuando el error huele a URL caducada: HTTP 403/410 en la cadena de
     * causas o un error de E/S de la fuente (los enlaces directos de streaming
     * expiran y hay que re-resolver la pista).
     */
    private fun isHttpExpiredError(error: PlaybackException): Boolean {
        var cause: Throwable? = error
        while (cause != null) {
            if (cause is HttpDataSource.InvalidResponseCodeException) {
                val code = cause.responseCode
                return code == HTTP_FORBIDDEN || code == HTTP_GONE
            }
            cause = cause.cause
        }
        return when (error.errorCode) {
            PlaybackException.ERROR_CODE_IO_BAD_HTTP_STATUS,
            PlaybackException.ERROR_CODE_IO_UNSPECIFIED -> true
            else -> false
        }
    }

    private fun toMediaItem(track: PlaybackTrack): MediaItem {
        val uri = Uri.parse(track.uri)
        val metadata = MediaMetadata.Builder()
            .setTitle(track.title)
            .setArtist(track.artist)
            .setAlbumTitle(track.album)
            .setDurationMs(track.durationMs.coerceAtLeast(0L))
            .setArtworkUri(track.artUri?.takeIf { it.isNotBlank() }?.let(Uri::parse))
            .build()

        return MediaItem.Builder()
            .setMediaId(track.key)
            .setUri(uri)
            .setMimeType(track.mimeType)
            // RequestMetadata survives process/binder boundaries where localConfiguration may not.
            .setRequestMetadata(MediaItem.RequestMetadata.Builder().setMediaUri(uri).build())
            .setMediaMetadata(metadata)
            .build()
    }

    private fun toTrack(item: MediaItem): PlaybackTrack {
        val metadata = item.mediaMetadata
        val uri = item.localConfiguration?.uri ?: item.requestMetadata.mediaUri
        return PlaybackTrack(
            key = item.mediaId,
            uri = uri?.toString().orEmpty(),
            title = metadata.title?.toString().orEmpty(),
            artist = metadata.artist?.toString().orEmpty(),
            album = metadata.albumTitle?.toString(),
            artUri = metadata.artworkUri?.toString(),
            durationMs = metadata.durationMs ?: 0L,
        )
    }

    private fun repeatModeToApp(repeatMode: Int): Int = when (repeatMode) {
        Player.REPEAT_MODE_ALL -> REPEAT_ALL
        Player.REPEAT_MODE_ONE -> REPEAT_ONE
        else -> REPEAT_OFF
    }

    private companion object {
        private const val TAG = "PlaybackConnection"
        private const val PROGRESS_POLL_MS = 200L
        private const val PREVIOUS_RESTART_MS = 3_000L
        private const val RECONNECT_BASE_MS = 1_000L
        private const val RECONNECT_MAX_MS = 15_000L
        private const val MAX_RECONNECT_SHIFT = 4
        private const val HTTP_FORBIDDEN = 403
        private const val HTTP_GONE = 410

        // App-level repeat mapping used by PlaybackUiState.
        private const val REPEAT_OFF = 0
        private const val REPEAT_ALL = 1
        private const val REPEAT_ONE = 2
    }
}

package dev.spote.app.playback

import android.app.PendingIntent
import android.content.Intent
import android.os.Bundle
import androidx.media3.common.AudioAttributes
import androidx.media3.common.C
import androidx.media3.common.Player
import androidx.media3.datasource.DefaultHttpDataSource
import androidx.media3.datasource.cache.CacheDataSource
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory
import androidx.media3.session.MediaSession
import androidx.media3.session.MediaSessionService
import androidx.media3.session.SessionCommand
import androidx.media3.session.SessionResult
import com.google.common.util.concurrent.Futures
import com.google.common.util.concurrent.ListenableFuture
import dev.spote.app.MainActivity
import dev.spote.app.data.SpoteMediaCache

/**
 * Background playback host for the app.
 *
 * The service owns the only [ExoPlayer] instance and publishes it through a [MediaSession],
 * so playback keeps running (with the default Media3 notification) while the UI is gone.
 *
 * Streaming va cacheado en disco a través de [SpoteMediaCache] (singleton de proceso:
 * dos `SimpleCache` sobre el mismo directorio se bloquean mutuamente) y con
 * [C.WAKE_MODE_NETWORK] el Wi-Fi sigue vivo con la pantalla apagada.
 */
class SpotePlaybackService : MediaSessionService() {

    private var exoPlayer: ExoPlayer? = null
    private var mediaSession: MediaSession? = null

    override fun onCreate() {
        super.onCreate()

        val audioAttributes = AudioAttributes.Builder()
            .setUsage(C.USAGE_MEDIA)
            .setContentType(C.AUDIO_CONTENT_TYPE_MUSIC)
            .build()

        // UA de navegador limpio: algunos CDNs rechazan el UA por defecto.
        val httpDataSourceFactory = DefaultHttpDataSource.Factory()
            .setUserAgent(HTTP_USER_AGENT)
            .setAllowCrossProtocolRedirects(true)
            .setConnectTimeoutMs(HTTP_CONNECT_TIMEOUT_MS)
            .setReadTimeoutMs(HTTP_READ_TIMEOUT_MS)

        // Caché LRU de 200 MB envuelta sobre la red. FLAG_IGNORE_CACHE_ON_ERROR
        // permite seguir reproduciendo por red si la caché se limpia o corrupta.
        val cacheDataSourceFactory = CacheDataSource.Factory()
            .setCache(SpoteMediaCache.get(this))
            .setUpstreamDataSourceFactory(httpDataSourceFactory)
            .setFlags(CacheDataSource.FLAG_IGNORE_CACHE_ON_ERROR)

        val player = ExoPlayer.Builder(this)
            .setAudioAttributes(audioAttributes, /* handleAudioFocus= */ true)
            .setHandleAudioBecomingNoisy(true)
            .setWakeMode(C.WAKE_MODE_NETWORK)
            .setMediaSourceFactory(
                DefaultMediaSourceFactory(this).setDataSourceFactory(cacheDataSourceFactory),
            )
            .build()

        // Tocar la notificación de medios (lockscreen/shade) abre la app.
        val sessionActivity = PendingIntent.getActivity(
            this,
            0,
            Intent(this, MainActivity::class.java)
                .addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )

        exoPlayer = player
        mediaSession = MediaSession.Builder(this, player)
            .setSessionActivity(sessionActivity)
            .setCallback(sessionCallback)
            .build()
    }

    /**
     * `Player` no expone el "skip silence" a los controladores de sesión (solo
     * [ExoPlayer] lo tiene), así que el ajuste viaja por un comando propio.
     */
    private val sessionCallback = object : MediaSession.Callback {
        override fun onConnect(
            session: MediaSession,
            controller: MediaSession.ControllerInfo,
        ): MediaSession.ConnectionResult {
            val commands = MediaSession.ConnectionResult.DEFAULT_SESSION_AND_LIBRARY_COMMANDS
                .buildUpon()
                .add(SessionCommand(COMMAND_SET_SKIP_SILENCE, Bundle.EMPTY))
                .build()
            return MediaSession.ConnectionResult.AcceptedResultBuilder(session)
                .setAvailableSessionCommands(commands)
                .build()
        }

        override fun onCustomCommand(
            session: MediaSession,
            controller: MediaSession.ControllerInfo,
            customCommand: SessionCommand,
            args: Bundle,
        ): ListenableFuture<SessionResult> {
            if (customCommand.customAction == COMMAND_SET_SKIP_SILENCE) {
                exoPlayer?.setSkipSilenceEnabled(args.getBoolean(ARG_SKIP_SILENCE))
                return Futures.immediateFuture(SessionResult(SessionResult.RESULT_SUCCESS))
            }
            return Futures.immediateFuture(
                SessionResult(SessionResult.RESULT_ERROR_NOT_SUPPORTED),
            )
        }
    }

    override fun onGetSession(controllerInfo: MediaSession.ControllerInfo): MediaSession? = mediaSession

    /**
     * Keep the service alive while playback is ongoing; otherwise pause and stop it.
     * Using `playWhenReady` treats a buffering player as "playing", so clearing the task
     * during the initial buffer does not abort playback.
     */
    override fun onTaskRemoved(rootIntent: Intent?) {
        val player = exoPlayer
        if (player != null) {
            val ongoing = player.playWhenReady &&
                player.playbackState != Player.STATE_IDLE &&
                player.playbackState != Player.STATE_ENDED
            if (!ongoing) {
                player.pause()
                stopSelf()
            }
        }
        super.onTaskRemoved(rootIntent)
    }

    override fun onDestroy() {
        // MediaSession.release() does not release the player, so both are released here.
        mediaSession?.release()
        mediaSession = null
        exoPlayer?.release()
        exoPlayer = null
        // SpoteMediaCache NO se libera aquí: es un singleton de proceso y el
        // próximo servicio reutiliza la misma instancia (evita el lock del
        // directorio entre rearranques del servicio).
        super.onDestroy()
    }

    companion object {
        /** Comando propio: el "skip silence" solo existe en [ExoPlayer]. */
        const val COMMAND_SET_SKIP_SILENCE = "dev.spote.app.playback.SET_SKIP_SILENCE_ENABLED"
        const val ARG_SKIP_SILENCE = "enabled"
        private const val HTTP_USER_AGENT =
            "Mozilla/5.0 (Linux; Android 14) AppleWebKit/537.36 (KHTML, like Gecko) " +
                "Chrome/124.0 Mobile Safari/537.36"
        private const val HTTP_CONNECT_TIMEOUT_MS = 15_000
        private const val HTTP_READ_TIMEOUT_MS = 30_000
    }
}

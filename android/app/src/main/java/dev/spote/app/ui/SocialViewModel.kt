package dev.spote.app.ui

import android.app.Application
import android.os.Build
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import dev.spote.app.logging.ActionLog
import dev.spote.app.model.ChatMessage
import dev.spote.app.profile.ProfileStore
import dev.spote.app.rust.coverFor
import dev.spote.app.social.ChatMsg
import dev.spote.app.social.Member
import dev.spote.app.social.Presence
import dev.spote.app.social.QueueItem
import dev.spote.app.social.RoomState
import dev.spote.app.social.SocialConfig
import dev.spote.app.social.SocialEvent
import dev.spote.app.setup.SetupLink
import dev.spote.app.setup.SetupLinkBus
import dev.spote.app.social.SpoteSocialClient
import dev.spote.app.social.TrackRef
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

data class SocialUiState(
    val loggedIn: Boolean = false,
    val busy: Boolean = false,
    val connecting: Boolean = false,
    val userName: String = "",
    val serverUrl: String = "",
    val clientKey: String = "",
    val invite: String = "",
    val rooms: List<dev.spote.app.social.Room> = emptyList(),
    val activeRoomId: String? = null,
    val roomState: RoomState? = null,
    val members: List<Member> = emptyList(),
    val queue: List<QueueItem> = emptyList(),
    val chat: List<ChatMsg> = emptyList(),
    val presences: List<Presence> = emptyList(),
    val error: String? = null,
    val storageEncrypted: Boolean = true,
) {
    val activeRoom: dev.spote.app.social.Room?
        get() = rooms.firstOrNull { it.id == activeRoomId }

    val messages: List<ChatMessage>
        get() = chat.map { ChatMessage(it.userName.ifBlank { "Alguien" }, it.text) }

    val effectiveMembers: List<String>
        get() = (members.map { it.user.name.ifBlank { "Alguien" } } +
            activeRoom?.members.orEmpty().map { it.user.name })
            .filter { it.isNotBlank() }
            .distinct()

    val nowPlaying: dev.spote.app.model.Track?
        get() = roomState?.track?.toUiTrack()
}

class SocialViewModel(application: Application) : AndroidViewModel(application) {

    /**
     * [SocialConfig] abre `EncryptedSharedPreferences` (Keystore): entre 100 y
     * 400 ms de bloqueo. Se construye de forma perezosa y la primera lectura
     * ocurre en [Dispatchers.IO], nunca en el arranque de la UI.
     */
    private val configDelegate = lazy { SocialConfig(getApplication<Application>()) }
    private val config: SocialConfig by configDelegate

    private val clientDelegate = lazy {
        SpoteSocialClient(config, deviceName = Build.MODEL)
    }
    private val client: SpoteSocialClient by clientDelegate

    private var eventsJob: Job? = null
    private var roomsJob: Job? = null

    private val _state = MutableStateFlow(SocialUiState())
    val state: StateFlow<SocialUiState> = _state.asStateFlow()

    private val _notices = MutableStateFlow<String?>(null)
    val notices: StateFlow<String?> = _notices.asStateFlow()

    /**
     * Enlace `spote://setup` recibido y **sin aplicar**. Cualquier app o web
     * puede lanzar ese intent (MainActivity es exported), así que sobrescribir
     * servidor y clave sin confirmar dejaba la cuenta apuntando a un servidor
     * ajeno con un solo clic.
     */
    private val _pendingSetup = MutableStateFlow<SetupLink?>(null)
    val pendingSetup: StateFlow<SetupLink?> = _pendingSetup.asStateFlow()

    init {
        viewModelScope.launch {
            SetupLinkBus.current.collect { link ->
                if (link == null) return@collect
                _pendingSetup.value = link
                SetupLinkBus.clear()
            }
        }
        // Keystore + preferencias cifradas + primer GET de salas, fuera del main.
        viewModelScope.launch(Dispatchers.IO) { primeSession() }
    }

    /**
     * Carga la sesión guardada. Un solo `GET /api/v1/rooms` en el arranque: el
     * `Connected` del websocket ya pide su propia lista al servidor.
     */
    private suspend fun primeSession() {
        val loaded = runCatching { config }.getOrNull() ?: return
        ProfileStore.init(getApplication<Application>())
        _state.update {
            it.copy(
                loggedIn = loaded.isLoggedIn,
                userName = loaded.displayName,
                serverUrl = loaded.serverUrl,
                clientKey = loaded.clientKey,
                invite = loaded.invite,
                storageEncrypted = loaded.storageIsEncrypted,
                connecting = loaded.isLoggedIn,
            )
        }
        if (!loaded.isLoggedIn) return
        connect()
        refreshRoomsFromRest()
    }

    /** El usuario aceptó el enlace pendiente: se aplica y se entra. */
    fun confirmPendingSetup() {
        val link = _pendingSetup.value ?: return
        _pendingSetup.value = null
        applySetupLink(link)
    }

    /** El usuario rechazó el enlace: no se toca nada. */
    fun dismissPendingSetup() {
        _pendingSetup.value = null
    }

    /** Aplica un enlace `spote://setup` ya confirmado por el usuario. */
    private fun applySetupLink(link: SetupLink) {
        // http:// plano solo vale en hosts locales: el servidor rechazaría el
        // handshake y el usuario vería un "no conecta" sin explicación.
        SetupLink.cleartextErrorMessage(link.serverUrl)?.let { message ->
            ActionLog.log("setup.link.rejected", "server" to link.serverUrl, "reason" to message)
            _state.update { it.copy(error = message) }
            _notices.value = message
            return
        }
        ActionLog.log("setup.link", "server" to link.serverUrl, "name" to link.name)
        eventsJob?.cancel()
        eventsJob = null
        client.disconnect()
        config.serverUrl = link.serverUrl
        config.clientKey = link.clientKey
        config.invite = link.invite
        val name = link.name?.takeIf { it.isNotBlank() }
            ?: config.displayName.takeIf { it.isNotBlank() }
            ?: "Android"
        config.displayName = name
        _state.update {
            it.copy(
                loggedIn = false,
                serverUrl = link.serverUrl,
                clientKey = link.clientKey,
                invite = link.invite,
                userName = name,
            )
        }
        _notices.value = "Configuración recibida; conectando…"
        login(link.serverUrl, link.clientKey, name, link.invite)
    }

    override fun onCleared() {
        eventsJob?.cancel()
        roomsJob?.cancel()
        if (clientDelegate.isInitialized()) client.disconnect()
        super.onCleared()
    }

    fun login(serverUrl: String, clientKey: String, name: String, invite: String) {
        if (_state.value.busy) return
        SetupLink.cleartextErrorMessage(serverUrl)?.let { message ->
            ActionLog.log("social.login.rejected", "server" to serverUrl, "reason" to message)
            _state.update { it.copy(busy = false, error = message) }
            _notices.value = message
            return
        }
        viewModelScope.launch {
            _state.update { it.copy(busy = true, error = null) }
            val result = client.login(serverUrl, clientKey, name, invite)
            ActionLog.log(
                "social.login",
                "server" to serverUrl,
                "user" to name,
                "ok" to result.isSuccess,
                "error" to result.exceptionOrNull()?.message,
            )
            result.onSuccess { response ->
                _state.update {
                    it.copy(
                        busy = false,
                        loggedIn = true,
                        userName = response.user.name,
                        serverUrl = config.serverUrl,
                        clientKey = config.clientKey,
                        invite = config.invite,
                        connecting = true,
                        error = null,
                    )
                }
                connect()
                refreshRoomsFromRest()
                ProfileStore.avatarDataUrl()?.let { dataUrl -> updateAvatar(dataUrl) }
                _notices.value = "Sesión iniciada como ${response.user.name}"
            }.onFailure { error ->
                _state.update {
                    it.copy(busy = false, error = error.message ?: "No se pudo iniciar sesión")
                }
            }
        }
    }

    fun logout() {
        ActionLog.log("social.logout")
        viewModelScope.launch {
            eventsJob?.cancel()
            eventsJob = null
            if (clientDelegate.isInitialized()) {
                client.disconnect()
                client.logout()
            } else {
                withContext(Dispatchers.IO) { runCatching { client.logout() } }
            }
            _state.value = SocialUiState(
                storageEncrypted = config.storageIsEncrypted,
                serverUrl = config.serverUrl,
                clientKey = config.clientKey,
                invite = config.invite,
            )
            _notices.value = "Sesión cerrada"
        }
    }

    fun refreshRooms() {
        refreshRoomsFromRest()
    }

    private fun refreshRoomsFromRest() {
        // Una sola petición en vuelo: el arranque lanzaba tres GET seguidos
        // (init + Connected del socket + login).
        if (roomsJob?.isActive == true) return
        roomsJob = viewModelScope.launch {
            if (!config.isLoggedIn) return@launch
            client.listRooms().onSuccess { rooms ->
                _state.update { it.copy(rooms = rooms, error = null) }
            }.onFailure { error ->
                _state.update { it.copy(error = error.message ?: "No se pudo leer la lista de salas") }
            }
        }
    }

    fun join(roomId: String) {
        if (!config.isLoggedIn) return
        ActionLog.log("social.join", "room" to roomId)
        _state.update {
            it.copy(
                activeRoomId = roomId,
                chat = emptyList(),
                queue = emptyList(),
                roomState = null,
                members = emptyList(),
            )
        }
        if (eventsJob == null) connect()
        client.join(roomId)
    }

    fun leave() {
        client.leave()
        _state.update {
            it.copy(
                activeRoomId = null,
                chat = emptyList(),
                queue = emptyList(),
                roomState = null,
                members = emptyList(),
            )
        }
    }

    fun sendChat(text: String) {
        val trimmed = text.trim()
        if (trimmed.isEmpty()) return
        ActionLog.log("social.chat", "chars" to trimmed.length)
        if (!client.sendChat(trimmed)) {
            _notices.value = "Sin conexión con la sala"
        }
    }

    fun control(action: dev.spote.app.social.ControlAction, positionMs: Long? = null) {
        if (!client.control(action, positionMs)) {
            _notices.value = "Sin conexión con la sala"
        }
    }

    fun clearNotice() {
        _notices.value = null
    }

    fun serverNowMs(): Long = if (clientDelegate.isInitialized()) {
        client.serverNowMs()
    } else {
        System.currentTimeMillis()
    }

    fun updateAvatar(dataUrl: String?) {
        if (!config.isLoggedIn) return
        viewModelScope.launch {
            client.updateAvatar(dataUrl).onFailure { error ->
                _notices.value = "No se pudo subir el avatar: ${error.message ?: "error"}"
            }
        }
    }

    private fun connect() {
        if (eventsJob != null) return
        _state.update { it.copy(connecting = true, error = null) }
        eventsJob = viewModelScope.launch {
            try {
                client.connect(viewModelScope).collect { event -> onEvent(event) }
            } finally {
                eventsJob = null
            }
        }
    }

    private fun onEvent(event: SocialEvent) {
        when (event) {
            is SocialEvent.Connected -> {
                _state.update {
                    it.copy(
                        connecting = false,
                        loggedIn = true,
                        userName = event.user.name.ifBlank { it.userName },
                        error = null,
                    )
                }
                client.refreshRooms()
                _state.value.activeRoomId?.let(client::join)
            }

            is SocialEvent.Rooms -> _state.update { it.copy(rooms = event.rooms) }

            is SocialEvent.RoomState -> _state.update {
                it.copy(roomState = event.state, members = event.members)
            }

            is SocialEvent.Queue -> _state.update { it.copy(queue = event.items) }

            is SocialEvent.Chat -> _state.update { current ->
                if (current.chat.any { it.id == event.message.id }) {
                    current
                } else {
                    current.copy(chat = (current.chat + event.message).takeLast(200))
                }
            }

            is SocialEvent.Presence -> _state.update { it.copy(presences = event.presences) }

            is SocialEvent.StartAt -> _state.update { current ->
                val state = current.roomState
                if (state == null) {
                    current
                } else {
                    current.copy(
                        roomState = state.copy(
                            track = event.track,
                            playing = true,
                            positionMs = 0L,
                            anchorMs = event.atMs,
                            startAtMs = event.atMs,
                        ),
                    )
                }
            }

            is SocialEvent.ClockOffset -> Unit

            is SocialEvent.Error -> _state.update {
                it.copy(error = event.message)
            }

            is SocialEvent.Disconnected -> {
                if (!event.willRetry) eventsJob = null
                _state.update {
                    it.copy(
                        connecting = event.willRetry,
                        loggedIn = if (event.willRetry) it.loggedIn else false,
                        error = if (event.willRetry) {
                            it.error
                        } else {
                            event.reason ?: "Desconectado de la sala"
                        },
                    )
                }
            }
        }
    }
}

fun TrackRef.toUiTrack(): dev.spote.app.model.Track {
    val provider = sourceHint?.provider
    val remoteUrl = when (provider) {
        "youtube" -> sourceHint.id
            .takeIf { it.isNotBlank() }
            ?.let { "https://www.youtube.com/watch?v=$it" }

        else -> null
    }
    return dev.spote.app.model.Track(
        key = key,
        title = title,
        artist = artist,
        album = album,
        durationMs = durationMs,
        cover = coverFor(title, null, artUrl),
        remoteUrl = remoteUrl,
        sourceLabel = provider?.replaceFirstChar { it.uppercase() },
    )
}

fun dev.spote.app.social.Room.toUiRoom(): dev.spote.app.model.Room {
    val playing = state.track?.toUiTrack()
    val names = members.map { it.user.name }.filter { it.isNotBlank() }
    val avatars = members.mapNotNull { member ->
        member.user.avatar?.takeIf { it.isNotBlank() }?.let { member.user.name to it }
    }.toMap()
    return dev.spote.app.model.Room(
        id = id,
        name = name,
        members = names,
        live = state.playing || members.any { it.ready },
        nowPlaying = playing,
        memberAvatars = avatars,
    )
}

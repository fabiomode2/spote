package dev.spote.app.ui.screens

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.KeyboardArrowDown
import androidx.compose.material.icons.rounded.Send
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.zIndex
import dev.spote.app.model.ChatMessage
import dev.spote.app.model.Room
import dev.spote.app.model.Track
import dev.spote.app.ui.components.AppBackground
import dev.spote.app.ui.components.Avatar
import dev.spote.app.ui.components.CircleIconButton
import dev.spote.app.ui.components.CoverArt
import dev.spote.app.ui.components.LiveDot
import dev.spote.app.ui.components.PlayButton
import dev.spote.app.ui.components.PlayingEqualizerBars
import dev.spote.app.ui.components.TrackRow
import dev.spote.app.ui.theme.LocalSpoteColors

@Composable
fun RoomScreen(
    room: Room,
    queue: List<Track>,
    onBack: () -> Unit,
    onPlayTrack: (Track) -> Unit,
    onMore: (Track) -> Unit,
    messages: List<ChatMessage> = emptyList(),
    connected: Boolean = false,
    playing: Boolean = true,
    onTogglePlay: () -> Unit = {},
    onSendChat: (String) -> Unit = {},
    modifier: Modifier = Modifier,
) {
    val colors = LocalSpoteColors.current
    var draft by remember { mutableStateOf("") }

    AppBackground(
        accentStart = room.nowPlaying?.cover?.start ?: colors.coverStart,
        cover = room.nowPlaying?.cover,
    ) {
        Column(modifier = modifier.fillMaxSize()) {
            RoomHeader(room = room, connected = connected, onBack = onBack)

            LazyColumn(
                modifier = Modifier.weight(1f),
                contentPadding = PaddingValues(bottom = 12.dp),
            ) {
                room.nowPlaying?.let { track ->
                    item(key = "now", contentType = "now") {
                        NowPlayingCard(
                            track = track,
                            playing = playing,
                            onTogglePlay = onTogglePlay,
                        )
                    }
                }

                item(key = "queue-title", contentType = "label") {
                    RoomSectionLabel(text = "COLA COMPARTIDA")
                }
                if (queue.isEmpty()) {
                    item(key = "queue-empty", contentType = "note") {
                        Text(
                            text = "La cola está vacía. Cualquiera de la sala puede añadir.",
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            modifier = Modifier.padding(horizontal = 20.dp, vertical = 6.dp),
                        )
                    }
                }
                itemsIndexed(
                    items = queue.take(4),
                    key = { index, track -> "${index}_${track.key}" },
                    contentType = { _, _ -> "track" },
                ) { _, track ->
                    TrackRow(
                        track = track,
                        onClick = { onPlayTrack(track) },
                        onMore = { onMore(track) },
                    )
                }

                item(key = "chat-title", contentType = "label") {
                    RoomSectionLabel(text = "CHAT")
                }
                if (messages.isEmpty()) {
                    item(key = "chat-empty", contentType = "note") {
                        Text(
                            text = if (connected) {
                                "Aún no hay mensajes. Rompe el hielo."
                            } else {
                                "Conecta para ver el chat de la sala."
                            },
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            modifier = Modifier.padding(horizontal = 20.dp, vertical = 6.dp),
                        )
                    }
                }
                itemsIndexed(
                    items = messages,
                    key = { index, message -> "$index-${message.author}" },
                    contentType = { _, _ -> "chat" },
                ) { _, message ->
                    ChatRow(message = message)
                }
            }

            ChatComposer(
                draft = draft,
                onDraftChange = { draft = it },
                onSend = {
                    if (draft.isNotBlank()) {
                        onSendChat(draft)
                        draft = ""
                    }
                },
            )
        }
    }
}

/** Cabecera viva: punto en directo, nombre, contador y avatares solapados. */
@Composable
private fun RoomHeader(room: Room, connected: Boolean, onBack: () -> Unit) {
    val colors = LocalSpoteColors.current
    val members = room.members
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .statusBarsPadding()
            .padding(start = 12.dp, end = 16.dp, top = 8.dp, bottom = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        CircleIconButton(
            icon = Icons.Rounded.KeyboardArrowDown,
            contentDescription = "Cerrar sala",
            onClick = onBack,
            tint = MaterialTheme.colorScheme.onBackground,
        )
        Column(
            modifier = Modifier.weight(1f),
            verticalArrangement = Arrangement.spacedBy(2.dp),
        ) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(7.dp),
            ) {
                LiveDot(pulse = room.live || connected)
                Text(
                    text = room.name,
                    style = MaterialTheme.typography.titleLarge,
                    color = MaterialTheme.colorScheme.onBackground,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f, fill = false),
                )
                if (connected) {
                    Text(
                        text = "${members.size}",
                        style = MaterialTheme.typography.labelMedium,
                        color = colors.accent,
                    )
                }
            }
            Text(
                text = if (connected) {
                    "${members.size} escuchando juntos"
                } else {
                    "Conectando con la sala…"
                },
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        if (members.isNotEmpty()) {
            AvatarStack(
                members = members,
                avatars = room.memberAvatars,
            )
        }
    }
}

@Composable
private fun AvatarStack(members: List<String>, avatars: Map<String, String>) {
    val colors = LocalSpoteColors.current
    val shown = members.take(4)
    val avatarSize = 28.dp
    val overlap = 10.dp
    Row(
        modifier = Modifier
            .clip(RoundedCornerShape(50))
            .background(colors.surface.copy(alpha = 0.5f))
            .padding(horizontal = 6.dp, vertical = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        Box(
            modifier = Modifier.width(
                avatarSize + overlap * (shown.size - 1).coerceAtLeast(0),
            ),
        ) {
            shown.forEachIndexed { index, member ->
                Avatar(
                    name = member,
                    size = avatarSize,
                    imageUri = avatars[member],
                    modifier = Modifier
                        .zIndex((shown.size - index).toFloat())
                        .offset(x = overlap * index)
                        .border(2.dp, colors.background, CircleShape),
                )
            }
        }
        val extra = members.size - shown.size
        if (extra > 0) {
            Text(
                text = "+$extra",
                style = MaterialTheme.typography.labelSmall,
                color = colors.onSurfaceVariant,
            )
        }
    }
}

/** Tarjeta "en la sala": portada, barras vivas y un control de play nítido. */
@Composable
private fun NowPlayingCard(track: Track, playing: Boolean, onTogglePlay: () -> Unit) {
    val colors = LocalSpoteColors.current
    Surface(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 20.dp, vertical = 8.dp),
        color = colors.surface,
        shape = RoundedCornerShape(18.dp),
        border = BorderStroke(1.dp, colors.hairline),
        shadowElevation = 12.dp,
    ) {
        Column(
            modifier = Modifier.padding(16.dp),
            verticalArrangement = Arrangement.spacedBy(14.dp),
        ) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                CoverArt(
                    cover = track.cover,
                    size = 64.dp,
                    corner = 11.dp,
                    labelSize = 17.sp,
                    shadowElevation = 8.dp,
                )
                Column(
                    modifier = Modifier.weight(1f),
                    verticalArrangement = Arrangement.spacedBy(2.dp),
                ) {
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                    ) {
                        Text(
                            text = "EN LA SALA",
                            style = MaterialTheme.typography.labelSmall,
                            color = colors.accent,
                        )
                        PlayingEqualizerBars(
                            isPlaying = playing,
                            color = colors.accent,
                            height = 11.dp,
                        )
                    }
                    Text(
                        text = track.title,
                        style = MaterialTheme.typography.titleLarge,
                        color = MaterialTheme.colorScheme.onBackground,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                    Text(
                        text = track.artist,
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
                PlayButton(isPlaying = playing, onClick = onTogglePlay, size = 46.dp)
            }
            Text(
                text = "El tiempo lo manda el servidor · cada uno suena su copia local",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                maxLines = 2,
            )
        }
    }
}

/** Fila de chat: badge de autor con color estable por nombre y el mensaje al lado. */
@Composable
private fun ChatRow(message: ChatMessage) {
    val colors = LocalSpoteColors.current
    val tint = remember(message.author, colors.accent) { authorTint(message.author, colors) }
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 20.dp, vertical = 4.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        verticalAlignment = Alignment.Top,
    ) {
        Box(
            modifier = Modifier
                .clip(RoundedCornerShape(50))
                .background(tint.copy(alpha = 0.16f))
                .padding(horizontal = 8.dp, vertical = 3.dp),
        ) {
            Text(
                text = message.author,
                style = MaterialTheme.typography.labelSmall.copy(fontWeight = FontWeight.SemiBold),
                color = tint,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
        Text(
            text = message.text,
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onBackground,
            modifier = Modifier.weight(1f),
        )
    }
}

private fun authorTint(name: String, colors: dev.spote.app.ui.theme.SpoteColors): Color {
    val palette = listOf(
        colors.accent,
        colors.success,
        colors.danger,
        lerp(colors.accent, colors.onBackground, 0.45f),
    )
    return palette[(name.hashCode() and 0x7fffffff) % palette.size]
}

/** Compositor pegado al borde inferior, con el teclado empujándolo hacia arriba. */
@Composable
private fun ChatComposer(
    draft: String,
    onDraftChange: (String) -> Unit,
    onSend: () -> Unit,
) {
    val colors = LocalSpoteColors.current
    val shape = RoundedCornerShape(50)
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .background(colors.background.copy(alpha = 0.92f))
            .navigationBarsPadding()
            .imePadding()
            .padding(horizontal = 20.dp, vertical = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Row(
            modifier = Modifier
                .weight(1f)
                .height(46.dp)
                .clip(shape)
                .background(colors.surfaceHigh)
                .border(1.dp, colors.hairline, shape)
                .padding(start = 16.dp, end = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            BasicTextField(
                value = draft,
                onValueChange = onDraftChange,
                singleLine = true,
                textStyle = MaterialTheme.typography.bodyMedium.copy(
                    color = MaterialTheme.colorScheme.onBackground,
                ),
                cursorBrush = SolidColor(colors.accent),
                modifier = Modifier.weight(1f),
                decorationBox = { inner ->
                    if (draft.isEmpty()) {
                        Text(
                            text = "Escribe a la sala…",
                            style = MaterialTheme.typography.bodyMedium,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                    inner()
                },
            )
            CircleIconButton(
                icon = Icons.Rounded.Send,
                contentDescription = "Enviar",
                onClick = onSend,
                size = 36.dp,
                iconSize = 17.dp,
                tint = if (draft.isBlank()) colors.onSurfaceVariant else colors.accent,
            )
        }
    }
}

@Composable
private fun RoomSectionLabel(text: String) {
    Text(
        text = text,
        style = MaterialTheme.typography.labelSmall,
        color = LocalSpoteColors.current.accent,
        modifier = Modifier.padding(start = 20.dp, top = 18.dp, bottom = 4.dp),
    )
}

package dev.spote.app.ui.screens

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Intent
import android.net.Uri
import android.os.StatFs
import android.widget.Toast
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Check
import androidx.compose.material.icons.rounded.ChevronRight
import androidx.compose.material.icons.rounded.CloudDownload
import androidx.compose.material.icons.rounded.Code
import androidx.compose.material.icons.rounded.DeleteSweep
import androidx.compose.material.icons.rounded.DownloadDone
import androidx.compose.material.icons.rounded.Group
import androidx.compose.material.icons.rounded.Info
import androidx.compose.material.icons.rounded.Palette
import androidx.compose.material.icons.rounded.Security
import androidx.compose.material.icons.rounded.Storage
import androidx.compose.material.icons.rounded.VolumeUp
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.spote.app.BuildConfig
import dev.spote.app.logging.ActionLog
import dev.spote.app.setup.QrCodeImage
import dev.spote.app.setup.SetupLink
import dev.spote.app.setup.SetupLinkBus
import dev.spote.app.setup.rememberQrScanner
import dev.spote.app.ui.components.AppBackground
import dev.spote.app.ui.components.Avatar
import dev.spote.app.ui.components.Hairline
import dev.spote.app.ui.components.SpoteChip
import dev.spote.app.ui.components.TopBar
import dev.spote.app.ui.theme.LocalSpoteColors
import dev.spote.app.ui.theme.SpoteThemeMode
import dev.spote.app.ui.theme.SpoteUiStyle
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlin.math.abs

private val SpeedOptions = listOf(0.75f, 1f, 1.25f, 1.5f, 2f)

@Composable
fun SettingsScreen(
    onBack: () -> Unit,
    onOpenDownloads: () -> Unit,
    updateContent: @Composable () -> Unit,
    themeMode: SpoteThemeMode = SpoteThemeMode.Midnight,
    onThemeModeChange: (SpoteThemeMode) -> Unit = {},
    uiStyle: SpoteUiStyle = SpoteUiStyle.Medium,
    onUiStyleChange: (SpoteUiStyle) -> Unit = {},
    downloadedCount: Int = 0,
    storageLabel: String = "—",
    profileName: String = "",
    avatarPath: String? = null,
    onProfileNameChange: (String) -> Unit = {},
    onAvatarSelected: (Uri) -> Unit = {},
    onDedupe: () -> Unit = {},
    onRefreshArtwork: () -> Unit = {},
    socialLoggedIn: Boolean = false,
    socialBusy: Boolean = false,
    socialConnecting: Boolean = false,
    socialUser: String = "",
    socialServer: String = "",
    socialClientKey: String = "",
    socialInvite: String = "",
    socialError: String? = null,
    socialStorageEncrypted: Boolean = true,
    onSocialLogin: (url: String, key: String, name: String, invite: String) -> Unit = { _, _, _, _ -> },
    onSocialLogout: () -> Unit = {},
    modifier: Modifier = Modifier,
    cacheSizeBytes: Long? = null,
    onClearCache: (() -> Unit)? = null,
    playbackSpeed: Float = 1f,
    onSpeedChange: (Float) -> Unit = {},
    skipSilence: Boolean = false,
    onSkipSilenceChange: (Boolean) -> Unit = {},
    onExportLog: (() -> Unit)? = null,
) {
    val colors = LocalSpoteColors.current
    val uriHandler = LocalUriHandler.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var showThemePicker by remember { mutableStateOf(false) }
    var showStylePicker by remember { mutableStateOf(false) }
    var showSocialDialog by remember { mutableStateOf(false) }
    var showProfileDialog by remember { mutableStateOf(false) }
    var showDedupeDialog by remember { mutableStateOf(false) }
    var draftName by remember { mutableStateOf(profileName) }
    var qrLink by remember { mutableStateOf<SetupLink?>(null) }
    var measuredCache by remember { mutableLongStateOf(0L) }
    val scanQr = rememberQrScanner(
        onResult = { raw ->
            if (!SetupLinkBus.publish(raw)) {
                Toast.makeText(context, "Ese QR no es de Spote", Toast.LENGTH_SHORT).show()
            }
        },
    )
    fun currentSetupLink(): SetupLink? = if (
        socialServer.isNotBlank() &&
        socialClientKey.isNotBlank() &&
        socialInvite.isNotBlank()
    ) {
        SetupLink(
            serverUrl = socialServer,
            clientKey = socialClientKey,
            invite = socialInvite,
            name = socialUser.takeIf { it.isNotBlank() },
        )
    } else {
        null
    }
    val avatarLauncher = rememberLauncherForActivityResult(
        contract = ActivityResultContracts.GetContent(),
    ) { uri -> uri?.let(onAvatarSelected) }

    // Medir el árbol de caché y el espacio libre es IO: nunca en composición.
    LaunchedEffect(cacheSizeBytes) {
        if (cacheSizeBytes == null) {
            measuredCache = withContext(Dispatchers.IO) { dirSize(context.cacheDir) }
        }
    }
    val freeSpace by produceState(initialValue = 0L) {
        value = withContext(Dispatchers.IO) {
            runCatching { StatFs(context.filesDir.path).availableBytes }.getOrDefault(0L)
        }
    }
    val cacheLabel = formatBytes(cacheSizeBytes ?: measuredCache)

    AppBackground {
        LazyColumn(
            modifier = modifier.fillMaxSize(),
            contentPadding = PaddingValues(bottom = 32.dp),
        ) {
            item(key = "topbar", contentType = "bar") {
                TopBar(title = "Ajustes", onBack = onBack)
            }

            item(key = "profile", contentType = "card") {
                SettingsCard(modifier = Modifier.padding(vertical = 6.dp)) {
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .clickable {
                                draftName = profileName
                                showProfileDialog = true
                            }
                            .padding(16.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(14.dp),
                    ) {
                        Avatar(
                            name = socialUser.ifBlank { profileName.ifBlank { "Tú" } },
                            size = 54.dp,
                            imageUri = avatarPath,
                        )
                        Column(
                            modifier = Modifier.weight(1f),
                            verticalArrangement = Arrangement.spacedBy(4.dp),
                        ) {
                            Text(
                                text = socialUser.ifBlank { profileName.ifBlank { "Tú" } },
                                style = MaterialTheme.typography.titleLarge,
                                color = MaterialTheme.colorScheme.onBackground,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                            StatusPill(
                                text = when {
                                    socialLoggedIn && socialConnecting -> "Conectando…"
                                    socialLoggedIn -> "Sala social"
                                    else -> "Sesión local"
                                },
                                tint = if (socialLoggedIn) colors.accent else colors.onSurfaceVariant,
                                live = socialLoggedIn && !socialConnecting,
                            )
                        }
                        Icon(
                            imageVector = Icons.Rounded.ChevronRight,
                            contentDescription = null,
                            tint = MaterialTheme.colorScheme.onSurfaceVariant,
                            modifier = Modifier.size(20.dp),
                        )
                    }
                }
            }

            item(key = "appearance-group", contentType = "label") {
                SettingsGroup("Apariencia")
            }
            item(key = "appearance", contentType = "card") {
                SettingsCard {
                    CardRow(
                        title = "Tema",
                        subtitle = themeMode.subtitle,
                        icon = Icons.Rounded.Palette,
                        onClick = { showThemePicker = true },
                        trailing = themeMode.label,
                    )
                    Hairline(modifier = Modifier.padding(horizontal = 16.dp))
                    CardRow(
                        title = "Estilo TUI",
                        subtitle = uiStyle.subtitle,
                        icon = Icons.Rounded.Code,
                        onClick = { showStylePicker = true },
                        trailing = uiStyle.label,
                    )
                }
            }

            item(key = "audio-group", contentType = "label") {
                SettingsGroup("Audio y reproducción")
            }
            item(key = "audio", contentType = "card") {
                SettingsCard {
                    Column(
                        modifier = Modifier.padding(horizontal = 16.dp, vertical = 14.dp),
                        verticalArrangement = Arrangement.spacedBy(10.dp),
                    ) {
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(8.dp),
                        ) {
                            Text(
                                text = "Velocidad por defecto",
                                style = MaterialTheme.typography.titleMedium,
                                color = MaterialTheme.colorScheme.onBackground,
                                modifier = Modifier.weight(1f),
                            )
                            Text(
                                text = formatSpeed(playbackSpeed),
                                style = MaterialTheme.typography.labelLarge,
                                color = colors.accent,
                            )
                        }
                        Row(horizontalArrangement = Arrangement.spacedBy(7.dp)) {
                            SpeedOptions.forEach { speed ->
                                SpoteChip(
                                    text = formatSpeed(speed),
                                    selected = abs(playbackSpeed - speed) < 0.01f,
                                    onClick = { onSpeedChange(speed) },
                                )
                            }
                        }
                    }
                    Hairline(modifier = Modifier.padding(horizontal = 16.dp))
                    CardRow(
                        title = "Saltar silencios",
                        subtitle = "Recorta los pasajes en silencio al reproducir",
                        icon = Icons.Rounded.VolumeUp,
                        onClick = { onSkipSilenceChange(!skipSilence) },
                        trailingContent = {
                            Switch(
                                checked = skipSilence,
                                onCheckedChange = onSkipSilenceChange,
                            )
                        },
                    )
                }
            }

            item(key = "library-group", contentType = "label") {
                SettingsGroup("Biblioteca")
            }
            item(key = "library", contentType = "card") {
                SettingsCard {
                    CardRow(
                        title = "Fusionar duplicados",
                        subtitle = "Mismo título, artista y duración · con copia de seguridad",
                        icon = Icons.Rounded.DeleteSweep,
                        onClick = { showDedupeDialog = true },
                    )
                    Hairline(modifier = Modifier.padding(horizontal = 16.dp))
                    CardRow(
                        title = "Actualizar portadas",
                        subtitle = "Busca arte que falte en segundo plano",
                        icon = Icons.Rounded.Palette,
                        onClick = onRefreshArtwork,
                    )
                }
            }

            item(key = "storage-group", contentType = "label") {
                SettingsGroup("Almacenamiento")
            }
            item(key = "storage", contentType = "card") {
                SettingsCard {
                    CardRow(
                        title = "Descargas",
                        subtitle = "$storageLabel · $downloadedCount canciones",
                        icon = Icons.Rounded.DownloadDone,
                        onClick = onOpenDownloads,
                    )
                    Hairline(modifier = Modifier.padding(horizontal = 16.dp))
                    CardRow(
                        title = "Borrar caché",
                        subtitle = "Portadas, letras y previsualizaciones · $cacheLabel",
                        icon = Icons.Rounded.DeleteSweep,
                        onClick = {
                            val external = onClearCache
                            if (external != null) {
                                external()
                            } else {
                                scope.launch {
                                    withContext(Dispatchers.IO) {
                                        context.cacheDir.listFiles()?.forEach { it.deleteRecursively() }
                                    }
                                    measuredCache = 0L
                                }
                            }
                        },
                    )
                    Hairline(modifier = Modifier.padding(horizontal = 16.dp))
                    CardRow(
                        title = "Espacio libre",
                        subtitle = "${formatBytes(freeSpace)} disponibles",
                        icon = Icons.Rounded.Storage,
                    )
                }
            }

            item(key = "social-group", contentType = "label") {
                SettingsGroup("Salas y servidor")
            }
            item(key = "social", contentType = "card") {
                SettingsCard {
                    CardRow(
                        title = "Escanear QR",
                        subtitle = "Abre la app con el servidor ya configurado",
                        icon = Icons.Rounded.Group,
                        onClick = scanQr,
                    )
                    if (currentSetupLink() != null) {
                        Hairline(modifier = Modifier.padding(horizontal = 16.dp))
                        CardRow(
                            title = "Mostrar QR y enlace",
                            subtitle = "Para configurar otro móvil o el desktop",
                            icon = Icons.Rounded.Code,
                            onClick = { qrLink = currentSetupLink() },
                        )
                    }
                    if (socialLoggedIn) {
                        Hairline(modifier = Modifier.padding(horizontal = 16.dp))
                        CardRow(
                            title = "Sala social",
                            subtitle = "${socialUser.ifBlank { "Tú" }} · $socialServer",
                            icon = Icons.Rounded.Group,
                        )
                        Hairline(modifier = Modifier.padding(horizontal = 16.dp))
                        CardRow(
                            title = "Cerrar sesión",
                            subtitle = "Revoca el token y lo borra del dispositivo",
                            icon = Icons.Rounded.Security,
                            onClick = onSocialLogout,
                        )
                    } else {
                        Hairline(modifier = Modifier.padding(horizontal = 16.dp))
                        CardRow(
                            title = "Conectar sala",
                            subtitle = "Servidor, clave de cliente e invitación",
                            icon = Icons.Rounded.Group,
                            onClick = { showSocialDialog = true },
                        )
                    }
                }
                if (!socialStorageEncrypted) {
                    SettingsNote(
                        text = "El token se guarda en almacenamiento privado sin cifrar: " +
                            "el Keystore no está disponible.",
                        danger = true,
                    )
                }
                if (socialError != null) {
                    SettingsNote(text = socialError, danger = true)
                }
            }

            item(key = "system-group", contentType = "label") {
                SettingsGroup("Sistema")
            }
            item(key = "updates", contentType = "slot") { updateContent() }
            item(key = "logs", contentType = "card") {
                SettingsCard(modifier = Modifier.padding(top = 10.dp)) {
                    CardRow(
                        title = "Compartir registro",
                        subtitle = "Acciones, navegación, errores y tiempos",
                        icon = Icons.Rounded.Info,
                        onClick = {
                            val external = onExportLog
                            if (external != null) {
                                external()
                            } else {
                                scope.launch {
                                    val intent = withContext(Dispatchers.IO) {
                                        ActionLog.log("log.share")
                                        ActionLog.shareIntent()
                                    }
                                    if (intent != null) {
                                        context.startActivity(
                                            Intent.createChooser(
                                                intent,
                                                "Compartir registro de Spote",
                                            ),
                                        )
                                    } else {
                                        Toast.makeText(
                                            context,
                                            "Todavía no hay registro",
                                            Toast.LENGTH_SHORT,
                                        ).show()
                                    }
                                }
                            }
                        },
                    )
                    Hairline(modifier = Modifier.padding(horizontal = 16.dp))
                    CardRow(
                        title = "Borrar registro",
                        subtitle = "Elimina los logs locales",
                        icon = Icons.Rounded.DeleteSweep,
                        onClick = {
                            ActionLog.clear()
                            Toast.makeText(context, "Registro borrado", Toast.LENGTH_SHORT).show()
                        },
                    )
                }
            }

            item(key = "about-group", contentType = "label") {
                SettingsGroup("Acerca de")
            }
            item(key = "about", contentType = "card") {
                SettingsCard {
                    CardRow(
                        title = "Versión",
                        subtitle = BuildConfig.VERSION_NAME,
                        icon = Icons.Rounded.Info,
                    )
                    Hairline(modifier = Modifier.padding(horizontal = 16.dp))
                    CardRow(
                        title = "GitHub",
                        subtitle = BuildConfig.GITHUB_REPO,
                        icon = Icons.Rounded.CloudDownload,
                        onClick = {
                            uriHandler.openUri("https://github.com/${BuildConfig.GITHUB_REPO}")
                        },
                    )
                    Hairline(modifier = Modifier.padding(horizontal = 16.dp))
                    CardRow(
                        title = "Licencias",
                        subtitle = "Rust core MIT · app GPL-3.0",
                        icon = Icons.Rounded.Info,
                    )
                }
            }
        }

        if (showThemePicker) {
            ThemePickerDialog(
                current = themeMode,
                onSelect = { mode ->
                    onThemeModeChange(mode)
                    showThemePicker = false
                },
                onDismiss = { showThemePicker = false },
            )
        }

        qrLink?.let { link ->
            val encoded = link.encode()
            AlertDialog(
                onDismissRequest = { qrLink = null },
                title = { Text("Configurar Spote") },
                text = {
                    Column(
                        horizontalAlignment = Alignment.CenterHorizontally,
                        verticalArrangement = Arrangement.spacedBy(10.dp),
                    ) {
                        QrCodeImage(text = encoded, size = 240.dp)
                        Text(
                            text = "El QR contiene la clave de cliente y la invitación. " +
                                "Compártelo solo con quien deba entrar.",
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                        Text(
                            text = encoded,
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            maxLines = 3,
                        )
                    }
                },
                confirmButton = {
                    TextButton(
                        onClick = {
                            val share = Intent(Intent.ACTION_SEND).apply {
                                type = "text/plain"
                                putExtra(Intent.EXTRA_SUBJECT, "Spote")
                                putExtra(Intent.EXTRA_TEXT, encoded)
                            }
                            context.startActivity(
                                Intent.createChooser(share, "Compartir configuración"),
                            )
                        },
                    ) { Text("Compartir") }
                },
                dismissButton = {
                    TextButton(
                        onClick = {
                            val clipboard = context.getSystemService(ClipboardManager::class.java)
                            clipboard?.setPrimaryClip(
                                ClipData.newPlainText("Spote", encoded),
                            )
                            Toast.makeText(context, "Enlace copiado", Toast.LENGTH_SHORT).show()
                        },
                    ) { Text("Copiar enlace") }
                },
                containerColor = MaterialTheme.colorScheme.surface,
            )
        }

        if (showDedupeDialog) {
            AlertDialog(
                onDismissRequest = { showDedupeDialog = false },
                title = { Text("Fusionar duplicados") },
                text = {
                    Text(
                        "Se fusionarán las pistas con el mismo título, artista y duración similar. " +
                            "Antes se guarda una copia de la base de datos en el almacenamiento privado.",
                    )
                },
                confirmButton = {
                    TextButton(
                        onClick = {
                            showDedupeDialog = false
                            onDedupe()
                        },
                    ) { Text("Fusionar") }
                },
                dismissButton = {
                    TextButton(onClick = { showDedupeDialog = false }) { Text("Cancelar") }
                },
                containerColor = MaterialTheme.colorScheme.surface,
            )
        }

        if (showProfileDialog) {
            AlertDialog(
                onDismissRequest = { showProfileDialog = false },
                title = { Text("Tu perfil") },
                text = {
                    Column(
                        verticalArrangement = Arrangement.spacedBy(14.dp),
                        horizontalAlignment = Alignment.CenterHorizontally,
                    ) {
                        Avatar(
                            name = draftName.ifBlank { "Tú" },
                            size = 88.dp,
                            imageUri = avatarPath,
                        )
                        TextButton(onClick = { avatarLauncher.launch("image/*") }) {
                            Text("Cambiar foto")
                        }
                        OutlinedTextField(
                            value = draftName,
                            onValueChange = { draftName = it.take(32) },
                            label = { Text("Nombre") },
                            singleLine = true,
                            modifier = Modifier.fillMaxWidth(),
                        )
                    }
                },
                confirmButton = {
                    TextButton(
                        onClick = {
                            onProfileNameChange(draftName.trim())
                            showProfileDialog = false
                        },
                    ) { Text("Guardar") }
                },
                dismissButton = {
                    TextButton(onClick = { showProfileDialog = false }) { Text("Cancelar") }
                },
                containerColor = MaterialTheme.colorScheme.surface,
            )
        }

        if (showStylePicker) {
            StylePickerDialog(
                current = uiStyle,
                onSelect = { style ->
                    onUiStyleChange(style)
                    showStylePicker = false
                },
                onDismiss = { showStylePicker = false },
            )
        }

        if (showSocialDialog) {
            SocialLoginDialog(
                initialServer = socialServer,
                initialName = socialUser,
                busy = socialBusy,
                error = socialError,
                onDismiss = { showSocialDialog = false },
                onSubmit = { url, key, name, invite ->
                    onSocialLogin(url, key, name, invite)
                    showSocialDialog = false
                },
            )
        }
    }
}

/** Tarjeta agrupada: una superficie, un borde fino y filas separadas por hairline. */
@Composable
private fun SettingsCard(
    modifier: Modifier = Modifier,
    content: @Composable ColumnScope.() -> Unit,
) {
    val colors = LocalSpoteColors.current
    Surface(
        modifier = modifier
            .fillMaxWidth()
            .padding(horizontal = 16.dp),
        color = colors.surface,
        shape = RoundedCornerShape(18.dp),
        border = BorderStroke(1.dp, colors.hairline),
    ) {
        Column(content = content)
    }
}

@Composable
private fun CardRow(
    title: String,
    icon: ImageVector? = null,
    subtitle: String? = null,
    onClick: (() -> Unit)? = null,
    trailing: String? = null,
    trailingContent: (@Composable () -> Unit)? = null,
) {
    val colors = LocalSpoteColors.current
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .then(if (onClick != null) Modifier.clickable(onClick = onClick) else Modifier)
            .padding(horizontal = 16.dp, vertical = 13.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        if (icon != null) {
            Box(
                modifier = Modifier
                    .size(34.dp)
                    .clip(RoundedCornerShape(10.dp))
                    .background(colors.surfaceHigh),
                contentAlignment = Alignment.Center,
            ) {
                Icon(
                    imageVector = icon,
                    contentDescription = null,
                    tint = colors.onSurfaceVariant,
                    modifier = Modifier.size(18.dp),
                )
            }
        }
        Column(
            modifier = Modifier.weight(1f),
            verticalArrangement = Arrangement.spacedBy(1.dp),
        ) {
            Text(
                text = title,
                style = MaterialTheme.typography.titleMedium,
                color = MaterialTheme.colorScheme.onBackground,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            if (subtitle != null) {
                Text(
                    text = subtitle,
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
        when {
            trailingContent != null -> trailingContent()
            trailing != null -> Text(
                text = trailing,
                style = MaterialTheme.typography.labelLarge,
                color = colors.accent,
                maxLines = 1,
            )
            onClick != null -> Icon(
                imageVector = Icons.Rounded.ChevronRight,
                contentDescription = null,
                tint = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.size(18.dp),
            )
        }
    }
}

@Composable
private fun StatusPill(text: String, tint: Color, live: Boolean = false) {
    val colors = LocalSpoteColors.current
    Row(
        modifier = Modifier
            .clip(CircleShape)
            .background(tint.copy(alpha = 0.14f))
            .padding(horizontal = 9.dp, vertical = 3.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(5.dp),
    ) {
        if (live) {
            Box(
                modifier = Modifier
                    .size(5.dp)
                    .clip(CircleShape)
                    .background(colors.success),
            )
        }
        Text(
            text = text,
            style = MaterialTheme.typography.labelSmall,
            color = tint,
            maxLines = 1,
        )
    }
}

@Composable
private fun SettingsNote(text: String, danger: Boolean = false) {
    Text(
        text = text,
        style = MaterialTheme.typography.bodySmall,
        color = if (danger) {
            LocalSpoteColors.current.danger
        } else {
            MaterialTheme.colorScheme.onSurfaceVariant
        },
        modifier = Modifier.padding(start = 32.dp, end = 32.dp, top = 6.dp),
    )
}

@Composable
private fun SocialLoginDialog(
    initialServer: String,
    initialName: String,
    busy: Boolean,
    error: String?,
    onDismiss: () -> Unit,
    onSubmit: (url: String, key: String, name: String, invite: String) -> Unit,
) {
    var server by remember { mutableStateOf(initialServer) }
    var clientKey by remember { mutableStateOf("") }
    var name by remember { mutableStateOf(initialName) }
    var invite by remember { mutableStateOf("") }
    val canSubmit = !busy &&
        server.isNotBlank() &&
        clientKey.isNotBlank() &&
        name.isNotBlank() &&
        invite.isNotBlank()

    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("Conectar sala", style = MaterialTheme.typography.headlineSmall) },
        text = {
            Column(
                modifier = Modifier.verticalScroll(rememberScrollState()),
                verticalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                Text(
                    text = "Los datos se guardan cifrados con el Keystore. Usa un servidor HTTPS " +
                        "y la clave que te haya dado el anfitrión.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                OutlinedTextField(
                    value = server,
                    onValueChange = { server = it },
                    label = { Text("Servidor") },
                    placeholder = { Text("https://spote.example.com") },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth(),
                )
                OutlinedTextField(
                    value = name,
                    onValueChange = { name = it },
                    label = { Text("Tu nombre") },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth(),
                )
                OutlinedTextField(
                    value = clientKey,
                    onValueChange = { clientKey = it },
                    label = { Text("Clave de cliente") },
                    singleLine = true,
                    visualTransformation = PasswordVisualTransformation(),
                    modifier = Modifier.fillMaxWidth(),
                )
                OutlinedTextField(
                    value = invite,
                    onValueChange = { invite = it },
                    label = { Text("Invitación") },
                    singleLine = true,
                    visualTransformation = PasswordVisualTransformation(),
                    modifier = Modifier.fillMaxWidth(),
                )
                if (error != null) {
                    Text(
                        text = error,
                        style = MaterialTheme.typography.bodySmall,
                        color = LocalSpoteColors.current.danger,
                    )
                }
            }
        },
        confirmButton = {
            TextButton(
                enabled = canSubmit,
                onClick = { onSubmit(server.trim(), clientKey.trim(), name.trim(), invite.trim()) },
            ) {
                Text(if (busy) "Entrando…" else "Entrar")
            }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) { Text("Cancelar") }
        },
        containerColor = MaterialTheme.colorScheme.surface,
    )
}

@Composable
private fun StylePickerDialog(
    current: SpoteUiStyle,
    onSelect: (SpoteUiStyle) -> Unit,
    onDismiss: () -> Unit,
) {
    val colors = LocalSpoteColors.current
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("Estilo TUI", style = MaterialTheme.typography.headlineSmall) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                SpoteUiStyle.entries.forEach { style ->
                    val selected = style == current
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .clip(RoundedCornerShape(14.dp))
                            .background(
                                if (selected) colors.surfaceHigh else Color.Transparent,
                            )
                            .clickable { onSelect(style) }
                            .padding(10.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(12.dp),
                    ) {
                        Text(
                            text = "$",
                            style = MaterialTheme.typography.titleLarge.copy(
                                fontFamily = FontFamily.Monospace,
                            ),
                            color = colors.accent,
                        )
                        Column(modifier = Modifier.weight(1f)) {
                            Text(
                                text = style.label,
                                style = MaterialTheme.typography.titleMedium,
                                color = MaterialTheme.colorScheme.onBackground,
                            )
                            Text(
                                text = style.subtitle,
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                        }
                        if (selected) {
                            Icon(
                                imageVector = Icons.Rounded.Check,
                                contentDescription = null,
                                tint = colors.accent,
                            )
                        }
                    }
                }
            }
        },
        confirmButton = {
            TextButton(onClick = onDismiss) { Text("Cerrar") }
        },
        containerColor = MaterialTheme.colorScheme.surface,
    )
}

@Composable
fun ThemePickerDialog(
    current: SpoteThemeMode,
    onSelect: (SpoteThemeMode) -> Unit,
    onDismiss: () -> Unit,
) {
    AlertDialog(
        onDismissRequest = onDismiss,
        title = {
            Text(
                text = "Elige tema",
                style = MaterialTheme.typography.headlineSmall,
            )
        },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                SpoteThemeMode.entries.forEach { mode ->
                    ThemeOption(
                        mode = mode,
                        selected = mode == current,
                        onClick = { onSelect(mode) },
                    )
                }
            }
        },
        confirmButton = {
            TextButton(onClick = onDismiss) { Text("Cerrar") }
        },
        containerColor = MaterialTheme.colorScheme.surface,
    )
}

@Composable
private fun ThemeOption(
    mode: SpoteThemeMode,
    selected: Boolean,
    onClick: () -> Unit,
) {
    val colors = LocalSpoteColors.current
    val palette = mode.colors()
    val shape = RoundedCornerShape(14.dp)
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .clip(shape)
            .background(if (selected) colors.surfaceHigh else Color.Transparent)
            .clickable(onClick = onClick)
            .padding(9.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Box(
            modifier = Modifier
                .size(46.dp)
                .clip(RoundedCornerShape(12.dp))
                .background(
                    Brush.linearGradient(
                        listOf(palette.background, palette.surfaceHigh, palette.accent),
                    ),
                ),
        )
        Column(modifier = Modifier.weight(1f)) {
            Text(
                text = mode.label,
                style = MaterialTheme.typography.titleMedium,
                color = MaterialTheme.colorScheme.onBackground,
            )
            Text(
                text = mode.subtitle,
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        if (selected) {
            Icon(
                imageVector = Icons.Rounded.Check,
                contentDescription = null,
                tint = palette.accent,
            )
        }
    }
}

private fun formatSpeed(speed: Float): String = when {
    abs(speed - speed.toInt()) < 0.01f -> "${speed.toInt()}x"
    else -> String.format(java.util.Locale.US, "%.2fx", speed).trimEnd('0')
}

private fun dirSize(file: java.io.File): Long =
    if (!file.exists()) 0L
    else file.walkTopDown().filter { it.isFile }.sumOf { it.length() }

private fun formatBytes(bytes: Long): String = when {
    bytes >= 1_000_000_000 -> String.format("%.1f GB", bytes / 1_000_000_000.0)
    bytes >= 1_000_000 -> String.format("%.0f MB", bytes / 1_000_000.0)
    bytes >= 1_000 -> String.format("%.0f KB", bytes / 1_000.0)
    else -> "$bytes B"
}

@Composable
private fun SettingsGroup(title: String) {
    Text(
        text = title,
        style = MaterialTheme.typography.labelSmall.copy(fontWeight = FontWeight.Bold),
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        modifier = Modifier.padding(start = 32.dp, end = 20.dp, top = 20.dp, bottom = 8.dp),
    )
}

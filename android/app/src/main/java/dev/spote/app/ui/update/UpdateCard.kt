package dev.spote.app.ui.update

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.CheckCircle
import androidx.compose.material.icons.rounded.Download
import androidx.compose.material.icons.rounded.Refresh
import androidx.compose.material.icons.rounded.SystemUpdate
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.spote.app.BuildConfig
import dev.spote.app.update.UpdateUiState
import dev.spote.app.update.UpdateViewModel
import dev.spote.app.ui.components.AccentPill
import dev.spote.app.ui.components.SubtlePill
import dev.spote.app.ui.components.ThinProgress
import dev.spote.app.ui.theme.LocalSpoteColors
import kotlin.math.roundToInt

/**
 * Tarjeta de actualizaciones lista para colocar en Ajustes o en la home.
 *
 * El [UpdateViewModel] se puede obtener con `viewModel()`: su constructor
 * `(Application)` lo resuelve la factory por defecto de AndroidX.
 */
@Composable
fun UpdateCard(viewModel: UpdateViewModel, modifier: Modifier = Modifier) {
    val state by viewModel.state.collectAsStateWithLifecycle()
    UpdateCardContent(
        state = state,
        onCheck = { viewModel.check(force = true) },
        onDownload = viewModel::download,
        onInstall = viewModel::install,
        onDismiss = viewModel::dismiss,
        modifier = modifier,
    )
}

@Composable
internal fun UpdateCardContent(
    state: UpdateUiState,
    onCheck: () -> Unit,
    onDownload: () -> Unit,
    onInstall: () -> Unit,
    onDismiss: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = LocalSpoteColors.current
    val currentVersion = when (state) {
        is UpdateUiState.UpToDate -> state.current
        is UpdateUiState.Available -> state.current
        else -> BuildConfig.VERSION_NAME
    }

    Surface(
        modifier = modifier.fillMaxWidth(),
        color = colors.surface,
        shape = RoundedCornerShape(18.dp),
        border = BorderStroke(1.dp, colors.hairline),
        shadowElevation = 8.dp,
    ) {
        Column(
            modifier = Modifier.padding(16.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                Box(
                    modifier = Modifier
                        .size(36.dp)
                        .clip(CircleShape)
                        .background(colors.accent.copy(alpha = 0.14f)),
                    contentAlignment = Alignment.Center,
                ) {
                    Icon(
                        imageVector = Icons.Rounded.SystemUpdate,
                        contentDescription = null,
                        tint = colors.accent,
                        modifier = Modifier.size(19.dp),
                    )
                }
                Column(
                    modifier = Modifier.weight(1f),
                    verticalArrangement = Arrangement.spacedBy(1.dp),
                ) {
                    Text(
                        text = "Actualizaciones",
                        style = MaterialTheme.typography.titleSmall.copy(
                            fontWeight = FontWeight.SemiBold,
                        ),
                        color = colors.onBackground,
                    )
                    Text(
                        text = "Versión actual $currentVersion",
                        style = MaterialTheme.typography.bodySmall,
                        color = colors.onSurfaceVariant,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
                when (state) {
                    is UpdateUiState.Checking -> CircularProgressIndicator(
                        modifier = Modifier.size(16.dp),
                        strokeWidth = 2.dp,
                        color = colors.accent,
                    )

                    is UpdateUiState.UpToDate -> Icon(
                        imageVector = Icons.Rounded.CheckCircle,
                        contentDescription = null,
                        tint = colors.accent,
                        modifier = Modifier.size(19.dp),
                    )

                    is UpdateUiState.Available -> VersionBadge(state.latest)

                    else -> Unit
                }
            }

            when (state) {
                UpdateUiState.Idle -> IdleContent(onCheck)
                UpdateUiState.Checking -> CheckingContent()
                is UpdateUiState.UpToDate -> UpToDateContent(onCheck)
                is UpdateUiState.Available -> AvailableContent(state, onDownload, onDismiss)
                is UpdateUiState.Downloading -> DownloadingContent(state, onDismiss)
                is UpdateUiState.Ready -> ReadyContent(state, onInstall)
                is UpdateUiState.Error -> ErrorContent(state, onCheck)
            }
        }
    }
}

@Composable
private fun IdleContent(onCheck: () -> Unit) {
    val colors = LocalSpoteColors.current
    Text(
        text = "Comprueba si hay una versión nueva publicada.",
        style = MaterialTheme.typography.bodySmall,
        color = colors.onSurfaceVariant,
    )
    AccentPill(text = "Buscar", icon = Icons.Rounded.Refresh, onClick = onCheck)
}

@Composable
private fun CheckingContent() {
    Text(
        text = "Buscando actualizaciones…",
        style = MaterialTheme.typography.bodySmall,
        color = LocalSpoteColors.current.onSurfaceVariant,
    )
}

@Composable
private fun UpToDateContent(onCheck: () -> Unit) {
    val colors = LocalSpoteColors.current
    Text(
        text = "Estás al día",
        style = MaterialTheme.typography.bodyMedium.copy(fontWeight = FontWeight.Medium),
        color = colors.accent,
    )
    SubtlePill(text = "Buscar de nuevo", icon = Icons.Rounded.Refresh, onClick = onCheck)
}

@Composable
private fun AvailableContent(
    state: UpdateUiState.Available,
    onDownload: () -> Unit,
    onDismiss: () -> Unit,
) {
    val colors = LocalSpoteColors.current
    if (state.notes.isNotBlank()) {
        Text(
            text = state.notes.trim(),
            style = MaterialTheme.typography.bodySmall,
            color = colors.onSurfaceVariant,
            maxLines = 3,
            overflow = TextOverflow.Ellipsis,
        )
    }
    Row(
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        AccentPill(text = "Descargar", icon = Icons.Rounded.Download, onClick = onDownload)
        SubtlePill(text = "Ahora no", onClick = onDismiss)
    }
}

@Composable
private fun DownloadingContent(
    state: UpdateUiState.Downloading,
    onDismiss: () -> Unit,
) {
    val colors = LocalSpoteColors.current
    Row(verticalAlignment = Alignment.CenterVertically) {
        Text(
            text = "Descargando ${state.latest}…",
            style = MaterialTheme.typography.bodySmall,
            color = colors.onSurfaceVariant,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.weight(1f),
        )
        Text(
            text = "${(state.progress * 100).roundToInt()}%",
            style = MaterialTheme.typography.labelSmall,
            color = colors.accent,
        )
    }
    ThinProgress(
        fraction = state.progress.coerceIn(0f, 1f),
        modifier = Modifier
            .fillMaxWidth()
            .height(4.dp),
    )
    SubtlePill(text = "Cancelar", onClick = onDismiss)
}

@Composable
private fun ReadyContent(
    state: UpdateUiState.Ready,
    onInstall: () -> Unit,
) {
    Text(
        text = "La versión ${state.latest} está descargada. El sistema pedirá confirmación " +
            "para instalarla.",
        style = MaterialTheme.typography.bodySmall,
        color = LocalSpoteColors.current.onSurfaceVariant,
    )
    AccentPill(
        text = "Instalar",
        icon = Icons.Rounded.SystemUpdate,
        onClick = onInstall,
    )
}

@Composable
private fun ErrorContent(
    state: UpdateUiState.Error,
    onCheck: () -> Unit,
) {
    val colors = LocalSpoteColors.current
    Text(
        text = state.message,
        style = MaterialTheme.typography.bodySmall,
        color = colors.danger,
    )
    AccentPill(text = "Reintentar", icon = Icons.Rounded.Refresh, onClick = onCheck)
}

@Composable
private fun VersionBadge(version: String) {
    val colors = LocalSpoteColors.current
    Surface(
        color = colors.accent.copy(alpha = 0.16f),
        contentColor = colors.accent,
        shape = RoundedCornerShape(50),
    ) {
        Text(
            text = version,
            style = MaterialTheme.typography.labelSmall.copy(fontWeight = FontWeight.SemiBold),
            maxLines = 1,
            modifier = Modifier.padding(horizontal = 8.dp, vertical = 3.dp),
        )
    }
}

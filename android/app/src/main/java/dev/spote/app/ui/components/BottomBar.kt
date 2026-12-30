package dev.spote.app.ui.components

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Home
import androidx.compose.material.icons.rounded.LibraryMusic
import androidx.compose.material.icons.rounded.Search
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import dev.spote.app.model.Tab
import dev.spote.app.ui.theme.LocalSpoteColors

/**
 * Barra de pestañas.
 *
 * Superficie profunda con degradado, hairline superior de 1px y una píldora que
 * se mueve detrás del icono activo. Nada de líneas duras ni iconos que cambian
 * de golpe: color y ancho se animan.
 */
@Composable
fun SpoteBottomBar(selected: Tab, onSelect: (Tab) -> Unit) {
    val colors = LocalSpoteColors.current
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .background(
                Brush.verticalGradient(
                    listOf(
                        colors.background.copy(alpha = 0.92f),
                        colors.background,
                    ),
                ),
            ),
    ) {
        Box(
            modifier = Modifier
                .fillMaxWidth()
                .height(1.dp)
                .background(Color.White.copy(alpha = 0.07f)),
        )
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .height(58.dp)
                .padding(horizontal = 10.dp),
            horizontalArrangement = Arrangement.spacedBy(4.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            BottomItem(
                icon = Icons.Rounded.Home,
                label = "Inicio",
                selected = selected == Tab.Home,
                onClick = { onSelect(Tab.Home) },
                modifier = Modifier.weight(1f),
            )
            BottomItem(
                icon = Icons.Rounded.Search,
                label = "Buscar",
                selected = selected == Tab.Search,
                onClick = { onSelect(Tab.Search) },
                modifier = Modifier.weight(1f),
            )
            BottomItem(
                icon = Icons.Rounded.LibraryMusic,
                label = "Biblioteca",
                selected = selected == Tab.Library,
                onClick = { onSelect(Tab.Library) },
                modifier = Modifier.weight(1f),
            )
        }
    }
}

@Composable
private fun BottomItem(
    icon: ImageVector,
    label: String,
    selected: Boolean,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = LocalSpoteColors.current
    val tint by animateColorAsState(
        targetValue = if (selected) colors.accent else colors.onSurfaceVariant,
        animationSpec = tween(durationMillis = 220),
        label = "tab-tint",
    )
    val pill by animateColorAsState(
        targetValue = if (selected) colors.accent.copy(alpha = 0.14f) else Color.Transparent,
        animationSpec = tween(durationMillis = 240),
        label = "tab-pill",
    )
    val pillWidth by animateDpAsState(
        targetValue = if (selected) 54.dp else 30.dp,
        animationSpec = spring(dampingRatio = 0.7f),
        label = "tab-pill-width",
    )
    Column(
        modifier = modifier
            .clip(RoundedCornerShape(14.dp))
            .clickable(onClick = onClick)
            .padding(vertical = 5.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(2.dp),
    ) {
        Box(
            modifier = Modifier
                .width(pillWidth)
                .height(28.dp)
                .clip(RoundedCornerShape(50))
                .background(pill),
            contentAlignment = Alignment.Center,
        ) {
            Icon(
                imageVector = icon,
                contentDescription = label,
                tint = tint,
                modifier = Modifier.size(22.dp),
            )
        }
        Text(
            text = label,
            style = MaterialTheme.typography.labelSmall.copy(
                fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Medium,
            ),
            color = tint,
            maxLines = 1,
        )
    }
}

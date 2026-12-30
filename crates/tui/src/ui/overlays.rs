//! Ayuda, efectos y formularios modales.
use super::*;

pub(super) fn draw_overlay(app: &mut App, buf: &mut Buffer, layout: &Layout, pal: &Palette) {
    let overlay = app.overlay.clone();
    // Un modal sin datos dejaría el velo negro y capturaría el teclado: si el
    // álbum/artista desapareció, se cierra solo en vez de bloquear la app.
    if matches!(overlay, Overlay::Album) && app.album_page.is_none() {
        app.overlay = Overlay::None;
        return;
    }
    if matches!(overlay, Overlay::Artist) && app.artist.is_none() && !app.artist_loading {
        app.overlay = Overlay::None;
        return;
    }
    if overlay != Overlay::None {
        // Velo configurable: oscurece lo de abajo sin ocultar el mosaico.
        let scrim = app.cfg.ui.overlay_scrim.clamp(0, 95) as f32 / 100.0;
        fill_soft(buf, layout.full, pal.bg_deep, scrim, pal.bg_deep);
        // Un modal captura todo el ratón: sin esto, un clic fuera del panel
        // podía activar la lista o el transporte que quedaban debajo.
        app.hit.clear();
    }
    match overlay {
        Overlay::None => {}
        Overlay::Help => draw_help(app, buf, layout, pal),
        Overlay::Effects => draw_effects(app, buf, layout, pal),
        Overlay::Palette => draw_palette(app, buf, layout, pal),
        Overlay::Audio => draw_audio_overlay(app, buf, layout, pal),
        Overlay::Wrapped => draw_wrapped(app, buf, layout, pal),
        Overlay::PlaylistForm => draw_playlist_form(app, buf, layout, pal),
        Overlay::ImportPlaylist => draw_import_playlist(app, buf, layout, pal),
        Overlay::ConfirmDeletePlaylist {
            name,
            tracks,
            remove_tracks,
            ..
        } => draw_confirm_delete_playlist(app, buf, layout, pal, &name, tracks, remove_tracks),
        Overlay::ConfirmDeleteAlbum {
            album,
            artist,
            tracks,
            ..
        } => draw_confirm_delete_album(app, buf, layout, pal, &album, &artist, tracks),
        Overlay::AddToPlaylist { key, selected } => {
            draw_add_to_playlist(app, buf, layout, pal, &key, selected)
        }
        Overlay::Layout => draw_layout(app, buf, layout, pal),
        Overlay::Context => draw_context(app, buf, layout, pal),
        Overlay::Artist => draw_artist(app, buf, layout, pal),
        Overlay::Album => draw_album_page(app, buf, layout, pal),
        Overlay::Trim => draw_trim(app, buf, layout, pal),
        Overlay::Update => draw_update(app, buf, layout, pal),
        Overlay::CreateRoom => draw_create_room(app, buf, layout, pal),
        Overlay::SocialPeople { mode, selected } => {
            draw_social_people(app, buf, layout, pal, mode, selected)
        }
        Overlay::Chat => draw_chat(app, buf, layout, pal),
    }
}

pub(super) fn draw_playlist_form(app: &mut App, buf: &mut Buffer, layout: &Layout, pal: &Palette) {
    let rect = overlay_frame(layout, pal, buf, 66, 14, "nueva lista");
    let inner = inset(rect, 3, 2);
    text_at(
        buf,
        Rect::new(inner.x, inner.y, inner.width, 1),
        "nombre, descripción y portada. vacío = portada automática",
        Style::new().fg(color(pal.dim)),
        Alignment::Left,
    );
    let mut y = inner.y + 2;
    for (index, (label, value)) in app.playlist_form.fields().iter().enumerate() {
        let active = app.playlist_form.field == index;
        let field = Rect::new(inner.x, y, inner.width, 1);
        if active {
            fill(buf, field, mix(pal.surface, pal.primary, 0.22));
            put(buf, field.x, y, "▍", color(pal.primary), None);
        }
        put(
            buf,
            field.x + 2,
            y,
            &format!("{label}:"),
            color(if active { pal.text } else { pal.dim }),
            None,
        );
        let text_x = field.x + 2 + label.chars().count() as u16 + 2;
        let shown = if value.is_empty() && !active {
            "—".to_string()
        } else {
            value.to_string()
        };
        put(
            buf,
            text_x,
            y,
            &shown,
            color(if active { pal.text } else { pal.muted }),
            None,
        );
        if active {
            let cursor = text_x + value.chars().count() as u16;
            if cursor < field.x + field.width {
                put(buf, cursor, y, "▌", color(pal.primary), None);
            }
        }
        y += 2;
    }
    text_at(
        buf,
        Rect::new(inner.x, rect.y + rect.height - 2, inner.width, 1),
        "tab cambia de campo · enter crea · esc cancela",
        Style::new().fg(color(pal.dim)),
        Alignment::Left,
    );
}

pub(super) fn draw_import_playlist(
    app: &mut App,
    buf: &mut Buffer,
    layout: &Layout,
    pal: &Palette,
) {
    let rect = overlay_frame(layout, pal, buf, 72, 10, "importar lista");
    let inner = inset(rect, 3, 2);
    text_at(
        buf,
        Rect::new(inner.x, inner.y, inner.width, 1),
        "pega la URL de una playlist o álbum de Spotify (o su id)",
        Style::new().fg(color(pal.dim)),
        Alignment::Left,
    );
    let field = Rect::new(inner.x, inner.y + 2, inner.width, 1);
    fill(buf, field, pal.bg_deep);
    put(buf, field.x + 1, field.y, "↳", color(pal.primary), None);
    let shown = if app.import_input.is_empty() {
        "https://open.spotify.com/playlist/…".to_string()
    } else {
        app.import_input.clone()
    };
    put(
        buf,
        field.x + 3,
        field.y,
        &shown,
        color(if app.import_input.is_empty() {
            pal.dim
        } else {
            pal.text
        }),
        None,
    );
    let cursor = field.x + 3 + app.import_input.chars().count() as u16;
    if cursor < field.x + field.width {
        put(buf, cursor, field.y, "▌", color(pal.primary), None);
    }
    text_at(
        buf,
        Rect::new(inner.x, rect.y + rect.height - 2, inner.width, 1),
        "enter importa · esc cancela",
        Style::new().fg(color(pal.dim)),
        Alignment::Left,
    );
}

pub(super) fn draw_create_room(app: &mut App, buf: &mut Buffer, layout: &Layout, pal: &Palette) {
    let rect = overlay_frame(layout, pal, buf, 70, 12, "nueva sala");
    let inner = inset(rect, 3, 2);
    text_at(
        buf,
        Rect::new(inner.x, inner.y, inner.width, 1),
        "ponle nombre y decide si es pública. Tab cambia la visibilidad",
        Style::new().fg(color(pal.dim)),
        Alignment::Left,
    );
    let field = Rect::new(inner.x, inner.y + 2, inner.width, 1);
    fill(buf, field, pal.bg_deep);
    put(buf, field.x + 1, field.y, "↳", color(pal.primary), None);
    let shown = if app.room_form.name.is_empty() {
        "nombre de la sala".to_string()
    } else {
        app.room_form.name.clone()
    };
    put(
        buf,
        field.x + 3,
        field.y,
        &shown,
        color(if app.room_form.name.is_empty() {
            pal.dim
        } else {
            pal.text
        }),
        None,
    );
    let cursor = field.x + 3 + app.room_form.name.chars().count() as u16;
    if cursor < field.x + field.width {
        put(buf, cursor, field.y, "▌", color(pal.primary), None);
    }
    let (label, detail, tone) = if app.room_form.is_public {
        (
            "pública",
            "cualquiera del servidor puede entrar",
            pal.primary,
        )
    } else {
        (
            "privada",
            "solo entra quien invites desde la sala",
            pal.secondary,
        )
    };
    let vis = Rect::new(inner.x, inner.y + 4, inner.width, 1);
    put(buf, vis.x, vis.y, "visibilidad:", color(pal.dim), None);
    put(buf, vis.x + 13, vis.y, label, color(tone), None);
    put(
        buf,
        vis.x + 13 + label.chars().count() as u16 + 2,
        vis.y,
        detail,
        color(pal.muted),
        None,
    );
    text_at(
        buf,
        Rect::new(inner.x, rect.y + rect.height - 2, inner.width, 1),
        "enter crea · tab cambia pública/privada · esc cancela",
        Style::new().fg(color(pal.dim)),
        Alignment::Left,
    );
}

pub(super) fn draw_social_people(
    app: &mut App,
    buf: &mut Buffer,
    layout: &Layout,
    pal: &Palette,
    mode: SocialPeopleMode,
    selected: usize,
) {
    let (title, subtitle) = match mode {
        SocialPeopleMode::Friend => (
            "añadir amigo",
            "elige a alguien del servidor. ★ = ya es amigo",
        ),
        SocialPeopleMode::Invite => (
            "invitar a la sala",
            "los amigos van primero; enter lo mete en la sala",
        ),
        SocialPeopleMode::Kick => (
            "expulsar de la sala",
            "elige un miembro; el host no puede expulsarse",
        ),
    };
    let rows = app.social_pick_rows(mode);
    let max_h = (rows.len() as u16 + 7).clamp(10, 24);
    let rect = overlay_frame(layout, pal, buf, 78, max_h, title);
    let inner = inset(rect, 3, 2);
    text_at(
        buf,
        Rect::new(inner.x, inner.y, inner.width, 1),
        subtitle,
        Style::new().fg(color(pal.dim)),
        Alignment::Left,
    );
    let list_top = inner.y + 2;
    let visible = inner.height.saturating_sub(4) as usize;
    if rows.is_empty() {
        text_at(
            buf,
            Rect::new(inner.x, list_top, inner.width, 1),
            match mode {
                SocialPeopleMode::Friend => "no hay nadie más en el servidor",
                SocialPeopleMode::Invite => "no queda nadie por invitar",
                SocialPeopleMode::Kick => "no hay miembros que expulsar",
            },
            Style::new().fg(color(pal.muted)),
            Alignment::Left,
        );
    } else {
        let start = super::lists::keep_visible(0, selected, visible.max(1), rows.len());
        for (offset, row) in rows.iter().enumerate().skip(start).take(visible.max(1)) {
            let y = list_top + (offset - start) as u16;
            let rect = Rect::new(inner.x, y, inner.width, 1);
            let active = offset == selected;
            if active {
                fill(buf, rect, mix(pal.surface, pal.primary, 0.22));
                put(buf, rect.x, y, "▍", color(pal.primary), None);
            }
            let dot = if row.online { "●" } else { "○" };
            put(
                buf,
                rect.x + 2,
                y,
                dot,
                color(if row.online { pal.ok } else { pal.dim }),
                None,
            );
            let mut name = row.name.clone();
            if row.friend {
                name.push_str(" ★");
            }
            let name_w = 22u16.min(rect.width.saturating_sub(6));
            truncate_chars(&mut name, name_w as usize);
            put(
                buf,
                rect.x + 4,
                y,
                &name,
                color(if active { pal.text } else { pal.muted }),
                None,
            );
            let mut detail = row.detail.clone();
            let detail_x = rect.x + 6 + name_w;
            let detail_w = rect.width.saturating_sub(8 + name_w);
            truncate_chars(&mut detail, detail_w as usize);
            if detail_w > 3 {
                put(buf, detail_x, y, &detail, color(pal.dim), None);
            }
            app.hit.add(rect, Action::SocialPick(offset));
        }
    }
    text_at(
        buf,
        Rect::new(inner.x, rect.y + rect.height - 2, inner.width, 1),
        match mode {
            SocialPeopleMode::Friend => "enter añade · ↑↓ elige · esc cancela",
            SocialPeopleMode::Invite => "enter invita · ↑↓ elige · esc cancela",
            SocialPeopleMode::Kick => "enter expulsa · ↑↓ elige · esc cancela",
        },
        Style::new().fg(color(pal.dim)),
        Alignment::Left,
    );
}

pub(super) fn draw_chat(app: &mut App, buf: &mut Buffer, layout: &Layout, pal: &Palette) {
    let room = app.room.as_ref();
    let title = room
        .map(|room| {
            if room.name.is_empty() {
                format!("chat · {}", room.id.chars().take(8).collect::<String>())
            } else {
                format!("chat · {}", room.name)
            }
        })
        .unwrap_or_else(|| "chat".into());
    let rect = overlay_frame(layout, pal, buf, 82, 20, &title);
    let inner = inset(rect, 3, 2);
    let room_id = room.map(|room| room.id.as_str()).unwrap_or_default();
    let messages: Vec<&spote_protocol::ChatMsg> = app
        .chat
        .iter()
        .filter(|message| message.room_id == room_id)
        .collect();
    let visible = inner.height.saturating_sub(3) as usize;
    let start = messages.len().saturating_sub(visible);
    let mut y = inner.y;
    if messages.is_empty() {
        text_at(
            buf,
            Rect::new(inner.x, y, inner.width, 1),
            "todavía no hay mensajes. escribe el primero.",
            Style::new().fg(color(pal.muted)),
            Alignment::Left,
        );
    }
    for message in messages.iter().skip(start) {
        let mut line = format!("{}: {}", message.user_name, message.text);
        truncate_chars(&mut line, inner.width as usize);
        text_at(
            buf,
            Rect::new(inner.x, y, inner.width, 1),
            line,
            Style::new().fg(color(if message.user_id == app.social_user_id {
                pal.text
            } else {
                pal.muted
            })),
            Alignment::Left,
        );
        y += 1;
    }
    let field = Rect::new(inner.x, rect.y + rect.height - 3, inner.width, 1);
    fill(buf, field, pal.bg_deep);
    put(buf, field.x + 1, field.y, "›", color(pal.primary), None);
    let shown = if app.chat_input.is_empty() {
        "escribe un mensaje".to_string()
    } else {
        app.chat_input.clone()
    };
    put(
        buf,
        field.x + 3,
        field.y,
        &shown,
        color(if app.chat_input.is_empty() {
            pal.dim
        } else {
            pal.text
        }),
        None,
    );
    let cursor = field.x + 3 + app.chat_input.chars().count() as u16;
    if cursor < field.x + field.width {
        put(buf, cursor, field.y, "▌", color(pal.primary), None);
    }
    text_at(
        buf,
        Rect::new(inner.x, rect.y + rect.height - 2, inner.width, 1),
        "enter envía · esc cierra",
        Style::new().fg(color(pal.dim)),
        Alignment::Left,
    );
}

pub(super) fn draw_confirm_delete_playlist(
    _app: &mut App,
    buf: &mut Buffer,
    layout: &Layout,
    pal: &Palette,
    name: &str,
    tracks: usize,
    remove_tracks: bool,
) {
    let rect = overlay_frame(layout, pal, buf, 68, 10, "borrar lista");
    let inner = inset(rect, 3, 2);
    let songs = if tracks == 1 {
        "1 canción".to_string()
    } else {
        format!("{tracks} canciones")
    };
    text_at(
        buf,
        Rect::new(inner.x, inner.y + 1, inner.width, 1),
        format!("¿borrar '{name}'?"),
        Style::new()
            .fg(color(pal.text))
            .add_modifier(Modifier::BOLD),
        Alignment::Left,
    );
    text_at(
        buf,
        Rect::new(inner.x, inner.y + 3, inner.width, 1),
        if remove_tracks {
            format!(
                "{songs} {} también de la biblioteca.",
                if tracks == 1 {
                    "se quitará"
                } else {
                    "se quitarán"
                }
            )
        } else {
            format!(
                "{songs} {} en la biblioteca.",
                if tracks == 1 {
                    "se quedará"
                } else {
                    "se quedarán"
                }
            )
        },
        Style::new().fg(color(if remove_tracks { pal.warn } else { pal.muted })),
        Alignment::Left,
    );
    text_at(
        buf,
        Rect::new(inner.x, inner.y + 4, inner.width, 1),
        "El audio no se borra del disco.",
        Style::new().fg(color(pal.dim)),
        Alignment::Left,
    );
    text_at(
        buf,
        Rect::new(inner.x, inner.y + 6, inner.width, 1),
        format!(
            "enter borrar · t canciones: {} · esc",
            if remove_tracks { "sí" } else { "no" }
        ),
        Style::new().fg(color(pal.muted)),
        Alignment::Left,
    );
}

pub(super) fn draw_confirm_delete_album(
    _app: &mut App,
    buf: &mut Buffer,
    layout: &Layout,
    pal: &Palette,
    album: &str,
    artist: &str,
    tracks: usize,
) {
    let rect = overlay_frame(layout, pal, buf, 68, 9, "quitar disco");
    let inner = inset(rect, 3, 2);
    let songs = if tracks == 1 {
        "1 canción".to_string()
    } else {
        format!("{tracks} canciones")
    };
    text_at(
        buf,
        Rect::new(inner.x, inner.y + 1, inner.width, 1),
        format!("¿quitar '{album}' de {artist}?"),
        Style::new()
            .fg(color(pal.text))
            .add_modifier(Modifier::BOLD),
        Alignment::Left,
    );
    text_at(
        buf,
        Rect::new(inner.x, inner.y + 3, inner.width, 1),
        format!(
            "{songs} {} de la biblioteca; el audio no se borra.",
            if tracks == 1 { "saldrá" } else { "saldrán" }
        ),
        Style::new().fg(color(pal.warn)),
        Alignment::Left,
    );
    text_at(
        buf,
        Rect::new(inner.x, inner.y + 5, inner.width, 1),
        "enter quitar · esc cancelar",
        Style::new().fg(color(pal.muted)),
        Alignment::Left,
    );
}

pub(super) fn draw_add_to_playlist(
    app: &mut App,
    buf: &mut Buffer,
    layout: &Layout,
    pal: &Palette,
    key: &str,
    selected: usize,
) {
    let lists = app.lib.playlists().unwrap_or_default();
    let height = (lists.len() as u16 + 6).clamp(8, 20);
    let rect = overlay_frame(layout, pal, buf, 58, height, "añadir a lista");
    let inner = inset(rect, 3, 2);
    let title = app.title_for_key(key);
    text_at(
        buf,
        Rect::new(inner.x, inner.y, inner.width, 1),
        title,
        Style::new().fg(color(pal.muted)),
        Alignment::Left,
    );
    let mut y = inner.y + 2;
    for (index, list) in lists.iter().enumerate() {
        let row = Rect::new(inner.x, y, inner.width, 1);
        let is_selected = index == selected;
        if is_selected {
            fill(buf, row, mix(pal.surface, pal.primary, 0.22));
            put(buf, row.x, y, "▍", color(pal.primary), None);
        }
        put(
            buf,
            row.x + 2,
            y,
            &list.name,
            color(if is_selected { pal.text } else { pal.muted }),
            None,
        );
        let count = format!("{}", list.count);
        text_at(
            buf,
            Rect::new(
                row.x + row.width - count.len() as u16,
                y,
                count.len() as u16,
                1,
            ),
            count,
            Style::new().fg(color(pal.dim)),
            Alignment::Right,
        );
        y += 1;
    }
    text_at(
        buf,
        Rect::new(inner.x, rect.y + rect.height - 2, inner.width, 1),
        "↑↓ elegir · enter añade · esc cancela",
        Style::new().fg(color(pal.dim)),
        Alignment::Left,
    );
}

pub(super) fn overlay_frame(
    layout: &Layout,
    pal: &Palette,
    buf: &mut Buffer,
    width: u16,
    height: u16,
    title: &str,
) -> Rect {
    let width = width.min(layout.full.width.saturating_sub(4));
    let height = height.min(layout.full.height.saturating_sub(2));
    let rect = Rect::new(
        layout.full.x + layout.full.width.saturating_sub(width) / 2,
        layout.full.y + layout.full.height.saturating_sub(height) / 2,
        width,
        height,
    );
    // Sombra exterior de una celda y relleno totalmente opaco. El panel se
    // pinta luego con alpha 0: solo aporta el borde, así el menú contextual no
    // se mezcla con lo que hay detrás (el bug de la captura).
    let shadow = Rect::new(
        rect.x.saturating_sub(1),
        rect.y.saturating_sub(1),
        rect.width + 2,
        rect.height + 2,
    );
    fill(buf, shadow, pal.bg_deep);
    fill(buf, rect, mix(pal.bg, pal.surface, 1.0));
    panel(None, buf, rect, pal, true, 0.0, Some(title), 0.0);
    // La capa interior vuelve a rellenarse por si el borde dejó huecos.
    let inner = Rect::new(
        rect.x + 1,
        rect.y + 1,
        rect.width.saturating_sub(2),
        rect.height.saturating_sub(2),
    );
    fill(buf, inner, mix(pal.bg, pal.surface, 1.0));
    rect
}

/// Búsqueda manual de portada: consulta, candidatas y vista previa.
pub(super) fn draw_cover_search(app: &mut App, buf: &mut Buffer, layout: &Layout, pal: &Palette) {
    let Some(state) = app.cover_search.clone() else {
        return;
    };
    let scrim = app.cfg.ui.overlay_scrim.clamp(0, 95) as f32 / 100.0;
    fill_soft(buf, layout.full, pal.bg_deep, scrim, pal.bg_deep);
    app.hit.clear();
    let rect = overlay_frame(layout, pal, buf, 82, 20, "buscar portada");
    let inner = inset(rect, 3, 2);
    // Consulta.
    let query_rect = Rect::new(inner.x, inner.y, inner.width, 1);
    fill(buf, query_rect, mix(pal.surface, pal.primary, 0.10));
    put(buf, query_rect.x + 1, inner.y, "⌕", color(pal.primary), None);
    let mut query = state.query.clone();
    truncate_chars(&mut query, inner.width.saturating_sub(6) as usize);
    put(buf, query_rect.x + 3, inner.y, &query, color(pal.text), None);
    let cursor_x = (query_rect.x + 3 + query.chars().count() as u16)
        .min(query_rect.x + query_rect.width.saturating_sub(1));
    put(buf, cursor_x, inner.y, "▏", color(pal.primary), None);
    // Estado de la búsqueda.
    if !state.status.is_empty() && inner.width > 24 {
        text_at(
            buf,
            Rect::new(inner.x, inner.y + 1, inner.width, 1),
            state.status.clone(),
            Style::new().fg(color(if state.loading || state.applying {
                pal.warn
            } else {
                pal.dim
            })),
            Alignment::Left,
        );
    }

    let body_y = inner.y + 2;
    let footer_y = inner.y + inner.height.saturating_sub(1);
    let body_h = footer_y.saturating_sub(body_y);
    let preview_w = if inner.width >= 56 && body_h >= 8 {
        (inner.width / 3).clamp(16, 30)
    } else {
        0
    };
    let list_w = inner.width.saturating_sub(preview_w + u16::from(preview_w > 0) * 2);

    if state.results.is_empty() {
        text_at(
            buf,
            Rect::new(inner.x, body_y, inner.width, 1),
            if state.loading {
                "buscando…".to_string()
            } else {
                "sin candidatas · escribe «canción artista» y pulsa intro".to_string()
            },
            Style::new().fg(color(pal.muted)),
            Alignment::Left,
        );
    }
    let rows = body_h.min(state.results.len() as u16) as usize;
    let start = crate::ui::lists::keep_visible(0, state.selected, rows.max(1), state.results.len());
    for (offset, candidate) in state.results.iter().skip(start).take(rows).enumerate() {
        let index = start + offset;
        let y = body_y + offset as u16;
        let row = Rect::new(inner.x, y, list_w, 1);
        let selected = index == state.selected;
        if selected {
            fill(buf, row, mix(pal.surface, pal.primary, 0.22));
            put(buf, row.x, y, "▍", color(pal.primary), None);
        }
        let mut label = if candidate.album.is_empty() {
            candidate.title.clone()
        } else {
            candidate.album.clone()
        };
        if !candidate.artist.is_empty() {
            label.push_str("  ·  ");
            label.push_str(&candidate.artist);
        }
        truncate_chars(&mut label, list_w.saturating_sub(3) as usize);
        put(
            buf,
            row.x + 2,
            y,
            &label,
            color(if selected { pal.text } else { pal.muted }),
            None,
        );
    }

    if preview_w > 0 {
        if let Some(candidate) = state.results.get(state.selected) {
            let preview = Rect::new(
                inner.x + inner.width - preview_w,
                body_y,
                preview_w,
                (preview_w / 2).min(body_h.max(2)),
            );
            let key = crate::fetch::cover_preview_key(&candidate.url);
            if app.thumb_for(&key, preview.width, preview.height).is_none() {
                // Una sola petición por (url, ancho, alto) y carga en vuelo:
                // antes se pedía la misma imagen 60 veces por segundo mientras
                // la anterior seguía descargándose.
                let wanted = (key.clone(), preview.width, preview.height);
                let already = state.preview_request.as_ref() == Some(&wanted);
                if !already {
                    if let Some(open) = app.cover_search.as_mut() {
                        open.preview_request = Some(wanted);
                    }
                    app.art_worker.request(crate::fetch::ArtRequest {
                        key: key.clone(),
                        url: Some(candidate.url.clone()),
                        local: None,
                        prefer_url: true,
                        w: preview.width,
                        h: preview.height,
                        mode: spote_core::artwork::ArtMode::Plain,
                        kind: crate::fetch::ArtKind::Thumb,
                    });
                }
            }
            if let Some(art) = app.thumb_any(&key).cloned() {
                blit_art(buf, preview, &art, true, pal);
            } else {
                fill(buf, preview, mix(pal.surface, pal.bg_deep, 0.5));
            }
        }
    }

    put(
        buf,
        inner.x,
        footer_y,
        "↑↓ elegir · intro aplicar · esc cerrar",
        color(pal.dim),
        None,
    );
}

pub(super) fn draw_help(app: &mut App, buf: &mut Buffer, layout: &Layout, pal: &Palette) {
    let width = layout.full.width.saturating_sub(8).min(104);
    let height = layout.full.height.saturating_sub(4).min(44);
    let rect = overlay_frame(layout, pal, buf, width, height, "ayuda · todas las teclas");
    let inner = inset(rect, 3, 2);
    // Aplanamos secciones en filas; dos columnas para que quepa todo.
    let mut rows: Vec<(Option<&'static str>, &'static str, &'static str)> = Vec::new();
    for (section, keys) in crate::app::help_sections() {
        rows.push((Some(section), "", ""));
        for (key, label) in keys {
            rows.push((None, key, label));
        }
    }
    let per_col = rows.len().div_ceil(2);
    let col_w = inner.width / 2;
    for (index, (section, key, label)) in rows.into_iter().enumerate() {
        let column = index / per_col;
        let row = index % per_col;
        let x = inner.x + column as u16 * col_w;
        let y = inner.y + row as u16;
        if y >= inner.y + inner.height.saturating_sub(1) {
            continue;
        }
        if let Some(section) = section {
            put(buf, x, y, section, color(pal.primary), None);
            continue;
        }
        let key_w = key.chars().count() as u16 + 2;
        let cap = Rect::new(x, y, key_w, 1);
        keycap(buf, cap, pal, key);
        put(buf, x + key_w + 1, y, label, color(pal.muted), None);
    }
    text_at(
        buf,
        Rect::new(inner.x, rect.y + rect.height - 2, inner.width, 1),
        "esc / ?  cerrar · E diseño · e capas",
        Style::new().fg(color(pal.dim)),
        Alignment::Left,
    );
    app.hit.add(rect, Action::CloseOverlay);
}

pub(super) fn draw_palette(app: &mut App, buf: &mut Buffer, layout: &Layout, pal: &Palette) {
    let height = (PaletteVariant::ALL.len() as u16 + 7).min(layout.full.height.saturating_sub(2));
    let rect = overlay_frame(layout, pal, buf, 64, height, "paletas de la portada");
    let inner = inset(rect, 3, 2);
    for (index, variant) in PaletteVariant::ALL.iter().enumerate() {
        let y = inner.y + 1 + index as u16;
        if y >= inner.y + inner.height.saturating_sub(2) {
            break;
        }
        let selected = index == app.palette_selected;
        let row = Rect::new(inner.x, y, inner.width, 1);
        if selected {
            fill(buf, row, mix(pal.surface, pal.primary, 0.24));
            put(buf, row.x, y, "▍", color(pal.primary), None);
        }
        let preview = app.dominant.variant(*variant);
        let marker = if *variant == app.palette_variant {
            "●"
        } else {
            " "
        };
        put(
            buf,
            row.x + 2,
            y,
            &format!("{marker} {:<15}", variant.label()),
            color(if selected { pal.text } else { pal.muted }),
            None,
        );
        let swatches = [
            preview.bg_deep,
            preview.surface,
            preview.primary,
            preview.secondary,
            preview.text,
        ];
        let mut x = row.x + 21;
        for swatch in swatches {
            if x + 1 >= row.x + row.width {
                break;
            }
            put(buf, x, y, "█", color(swatch), None);
            x += 2;
        }
        app.hit.add(row, Action::PaletteSelect(index));
    }
    let footer = if app.now.track.is_some() {
        "↑↓ previsualizar · enter aplicar · s guardar por álbum · esc cancelar"
    } else {
        "sin pista: la paleta base es la del tema"
    };
    text_at(
        buf,
        Rect::new(
            inner.x,
            rect.y + rect.height.saturating_sub(2),
            inner.width,
            1,
        ),
        footer,
        Style::new().fg(color(pal.dim)),
        Alignment::Center,
    );
}

pub(super) fn draw_effects(app: &mut App, buf: &mut Buffer, layout: &Layout, pal: &Palette) {
    let rect = overlay_frame(
        layout,
        pal,
        buf,
        74,
        22,
        "visualizaciones · capas y presets",
    );
    // El cierre se registra primero: el HitMap se queda con la última acción
    // añadida y, si fuera al final, se tragaría los clics de presets/capas.
    app.hit.add(rect, Action::CloseOverlay);
    let inner = Rect::new(
        rect.x + 2,
        rect.y + 2,
        rect.width.saturating_sub(4),
        rect.height.saturating_sub(3),
    );

    // Presets.
    let mut y = inner.y;
    text_at(
        buf,
        Rect::new(inner.x, y, inner.width, 1),
        "presets · ↑↓ elegir · espacio activar · enter usar · v cicla · V fullscreen",
        Style::new()
            .fg(color(pal.primary))
            .add_modifier(Modifier::BOLD),
        Alignment::Left,
    );
    y += 1;
    let per_row = 3usize;
    let presets = crate::viz::PRESETS;
    for (i, preset) in presets.iter().enumerate() {
        let column = i % per_row;
        let row = i / per_row;
        let x = inner.x + column as u16 * (inner.width / per_row as u16);
        let py = y + row as u16;
        let active = i == app.viz.preset_index;
        let selected = i == app.effects_selected;
        let enabled = app.effect_enabled(preset.name);
        let marker = if active {
            "▸"
        } else if enabled {
            "●"
        } else {
            "○"
        };
        let label = format!("{marker} {}", preset.name);
        let width = label.chars().count() as u16 + 2;
        let chip_rect = Rect::new(x, py, width.min(inner.width), 1);
        if active || selected {
            fill(
                buf,
                chip_rect,
                mix(pal.surface, pal.primary, if active { 0.25 } else { 0.12 }),
            );
        }
        text_at(
            buf,
            chip_rect,
            label,
            Style::new().fg(color(if active {
                pal.text
            } else if enabled {
                pal.muted
            } else {
                pal.dim
            })),
            Alignment::Left,
        );
        app.hit.add(chip_rect, Action::VizPreset(i));
        let check = Rect::new(chip_rect.x, py, 2, 1);
        app.hit.add(check, Action::VizToggleEffect(i));
    }
    y += (presets.len().div_ceil(per_row) + 1) as u16;

    // Capas.
    text_at(
        buf,
        Rect::new(inner.x, y, inner.width, 1),
        format!("capas de «{}»  ·  1-9 alterna", app.viz.preset_name()),
        Style::new()
            .fg(color(pal.primary))
            .add_modifier(Modifier::BOLD),
        Alignment::Left,
    );
    y += 1;
    for (index, layer) in app.viz.layers.iter().enumerate() {
        if y >= inner.y + inner.height {
            break;
        }
        let on = layer.enabled;
        let label = format!(
            "{} {}  ·  {}  ·  {:.0}%  ·  {}",
            if on { "●" } else { "○" },
            layer.effect.name(),
            layer.blend.label(),
            layer.opacity * 100.0,
            mask_label(layer.mask)
        );
        let row = Rect::new(inner.x, y, inner.width, 1);
        if app.hover == Some(Action::VizLayer(index)) {
            fill(buf, row, pal.surface_alt);
        }
        text_at(
            buf,
            row,
            format!("{} {label}", index + 1),
            Style::new().fg(color(if on { pal.text } else { pal.dim })),
            Alignment::Left,
        );
        app.hit.add(row, Action::VizLayer(index));
        y += 1;
    }

    // Efectos disponibles.
    y += 1;
    if y < inner.y + inner.height {
        let keys: Vec<&str> = crate::viz::EffectKind::ALL
            .iter()
            .map(|kind| kind.key())
            .collect();
        let mut available = format!("disponibles: {}", keys.join(" · "));
        truncate_chars(&mut available, inner.width.saturating_sub(2) as usize);
        text_at(
            buf,
            Rect::new(inner.x, y, inner.width, 1),
            available,
            Style::new().fg(color(pal.dim)),
            Alignment::Left,
        );
    }
}

pub(super) fn mask_label(mask: crate::viz::Mask) -> &'static str {
    match mask {
        crate::viz::Mask::Full => "full",
        crate::viz::Mask::Radial(_) => "radial",
        crate::viz::Mask::Bottom => "gradiente",
        crate::viz::Mask::Band(_, _) => "banda",
    }
}

// ---------------------------------------------------------------------------
// Editor de diseño
// ---------------------------------------------------------------------------

pub(super) fn draw_layout(app: &mut App, buf: &mut Buffer, layout: &Layout, pal: &Palette) {
    let rows = app.layout_rows();
    let height = (rows.len() as u16 + 6).min(layout.full.height.saturating_sub(2));
    let rect = overlay_frame(layout, pal, buf, 64, height, "diseño · E para cerrar");
    let inner = inset(rect, 3, 2);
    let visible = inner.height.saturating_sub(2) as usize;
    let first = app
        .layout_selected
        .saturating_sub(visible / 2)
        .min(rows.len().saturating_sub(visible));
    let mut y = inner.y;
    for (index, (label, value)) in rows.iter().enumerate().skip(first).take(visible) {
        let row = Rect::new(inner.x, y, inner.width, 1);
        let selected = index == app.layout_selected;
        if selected {
            fill(buf, row, mix(pal.surface, pal.primary, 0.24));
            put(buf, row.x, y, "▍", color(pal.primary), None);
        }
        put(
            buf,
            row.x + 2,
            y,
            label,
            color(if selected { pal.text } else { pal.muted }),
            None,
        );
        let value_w = value.chars().count() as u16;
        put(
            buf,
            row.x + row.width.saturating_sub(value_w + 2),
            y,
            value,
            color(if selected { pal.secondary } else { pal.dim }),
            None,
        );
        y += 1;
    }
    text_at(
        buf,
        Rect::new(inner.x, rect.y + rect.height - 2, inner.width, 1),
        "↑↓ elegir · ←→ tamaño · enter on/off · r restaurar · se guarda solo",
        Style::new().fg(color(pal.dim)),
        Alignment::Left,
    );
    app.hit.add(rect, Action::CloseOverlay);
}

// ---------------------------------------------------------------------------
// Menú contextual
// ---------------------------------------------------------------------------

pub(super) fn draw_context(app: &mut App, buf: &mut Buffer, layout: &Layout, pal: &Palette) {
    let Some(menu) = app.context_menu().cloned() else {
        return;
    };
    let actions = menu.actions();
    let mut headline = format!("{}  ·  {}", menu.title, menu.artist);
    truncate_chars(&mut headline, 72);
    let width = (headline.chars().count() as u16 + 10).max(58);
    let rect = overlay_frame(
        layout,
        pal,
        buf,
        width,
        actions.len() as u16 + 6,
        "acciones · clic derecho",
    );
    let inner = inset(rect, 3, 2);
    let mut title = format!("{}  ·  {}", menu.title, menu.artist);
    truncate_chars(&mut title, inner.width as usize);
    text_at(
        buf,
        Rect::new(inner.x, inner.y, inner.width, 1),
        title,
        Style::new()
            .fg(color(pal.text))
            .add_modifier(Modifier::BOLD),
        Alignment::Left,
    );
    app.hit.add(rect, Action::CloseOverlay);
    let mut y = inner.y + 2;
    for (index, action) in actions.iter().enumerate() {
        let row = Rect::new(inner.x, y, inner.width, 1);
        let selected = index == menu.selected;
        if selected {
            fill(buf, row, mix(pal.surface, pal.primary, 0.24));
            put(buf, row.x, y, "▍", color(pal.primary), None);
        }
        let danger = matches!(
            action,
            crate::app::ContextAction::RemoveLibrary
                | crate::app::ContextAction::DeleteFile
                | crate::app::ContextAction::RemoveQueue
        );
        put(
            buf,
            row.x + 2,
            y,
            context_label(*action),
            color(if danger {
                pal.error
            } else if selected {
                pal.text
            } else {
                pal.muted
            }),
            None,
        );
        app.hit.add(row, Action::ContextSelect(index));
        y += 1;
    }
    text_at(
        buf,
        Rect::new(inner.x, rect.y + rect.height - 2, inner.width, 1),
        "↑↓ elegir · enter aplicar · supr borrar · esc cerrar",
        Style::new().fg(color(pal.dim)),
        Alignment::Left,
    );
}

fn context_label(action: crate::app::ContextAction) -> &'static str {
    use crate::app::ContextAction::*;
    match action {
        Play => "reproducir ahora",
        Queue => "añadir a la cola",
        Download => "descargar audio",
        Favorite => "favorita / quitar",
        Artist => "ver artista",
        Cover => "traer portada de Spotify",
        RemoveLibrary => "quitar de la biblioteca",
        DeleteFile => "borrar audio del disco",
        RemoveQueue => "quitar de la cola",
        Status => "ver estado",
        NewPlaylist => "crear lista nueva",
        ImportPlaylist => "importar de Spotify",
        RefreshLibrary => "recargar biblioteca",
        Layout => "editar diseño (E)",
        ClearQueue => "vaciar la cola",
        Open => "abrir",
    }
}

// ---------------------------------------------------------------------------
// Recorte de intro/outro
// ---------------------------------------------------------------------------

pub(super) fn draw_trim(app: &mut App, buf: &mut Buffer, layout: &Layout, pal: &Palette) {
    let rect = overlay_frame(layout, pal, buf, 88, 12, "recorte · intro / outro");
    let inner = inset(rect, 3, 2);
    let position = app.display_position_ms();
    let start = if app.trim_start_ms > 0 {
        spote_core::util::format_ms(app.trim_start_ms)
    } else {
        "0:00".to_string()
    };
    let end = app
        .trim_end_ms
        .map(spote_core::util::format_ms)
        .unwrap_or_else(|| "fin".to_string());
    text_at(
        buf,
        Rect::new(inner.x, inner.y, inner.width, 1),
        format!(
            "posición {pos}  ·  recorte {start}–{end}",
            pos = spote_core::util::format_ms(position)
        ),
        Style::new()
            .fg(color(pal.text))
            .add_modifier(Modifier::BOLD),
        Alignment::Left,
    );
    text_at(
        buf,
        Rect::new(inner.x, inner.y + 1, inner.width, 1),
        "marca el punto actual como inicio o fin; se guarda por pista y se puede quitar",
        Style::new().fg(color(pal.dim)),
        Alignment::Left,
    );
    // Barra visual con marcas de inicio/fin y el playhead.
    let bar = Rect::new(inner.x, inner.y + 3, inner.width, 1);
    let duration = app.now.duration_ms.max(1);
    let start_pct = (app.trim_start_ms as f32 / duration as f32).clamp(0.0, 1.0);
    let end_pct = app
        .trim_end_ms
        .map(|ms| (ms as f32 / duration as f32).clamp(0.0, 1.0))
        .unwrap_or(1.0);
    let pos_pct = (position as f32 / duration as f32).clamp(0.0, 1.0);
    for x in 0..bar.width {
        let t = (x as f32 + 0.5) / bar.width.max(1) as f32;
        let inside = t >= start_pct && t <= end_pct;
        let color_fg = if inside { pal.primary } else { pal.border_dim };
        put(
            buf,
            bar.x + x,
            bar.y,
            if inside { "━" } else { "─" },
            color(color_fg),
            None,
        );
    }
    for (pct, glyph, fg) in [
        (start_pct, "┃", pal.warn),
        (end_pct, "┃", pal.warn),
        (pos_pct, "◆", pal.text),
    ] {
        let x = bar.x + (pct * bar.width.saturating_sub(1) as f32) as u16;
        put(
            buf,
            x.min(bar.x + bar.width - 1),
            bar.y,
            glyph,
            color(fg),
            None,
        );
    }
    let mut x = inner.x;
    for (label, action, fg) in [
        ("a  marcar inicio", Action::TrimStart, pal.primary),
        ("b  marcar fin", Action::TrimEnd, pal.primary),
        ("c  quitar recorte", Action::TrimClear, pal.warn),
        ("esc cerrar", Action::TrimClose, pal.dim),
    ] {
        let width = label.chars().count() as u16 + 3;
        let chip = Rect::new(x, inner.y + 6, width, 1);
        let hover = app.hover == Some(action.clone());
        fill(buf, chip, if hover { pal.surface_alt } else { pal.surface });
        text_at(
            buf,
            chip,
            label,
            Style::new().fg(color(fg)),
            Alignment::Center,
        );
        app.hit.add(chip, action);
        x += width + 2;
    }
    text_at(
        buf,
        Rect::new(inner.x, inner.y + 8, inner.width, 1),
        "atajos: home inicio · end fin · backspace quitar · esc cerrar",
        Style::new().fg(color(pal.dim)),
        Alignment::Left,
    );
}

// ---------------------------------------------------------------------------
// Perfil de artista
// ---------------------------------------------------------------------------

pub(super) fn draw_artist(app: &mut App, buf: &mut Buffer, layout: &Layout, pal: &Palette) {
    let width = layout.full.width.saturating_sub(8).min(104);
    let height = layout.full.height.saturating_sub(4).min(34);
    let rect = overlay_frame(layout, pal, buf, width, height, "artista");
    let inner = inset(rect, 3, 2);
    let Some(profile) = app.artist.clone() else {
        text_at(
            buf,
            Rect::new(inner.x, inner.y + 2, inner.width, 1),
            if app.artist_loading {
                "cargando perfil de Spotify…"
            } else {
                "sin perfil"
            },
            Style::new().fg(color(pal.dim)),
            Alignment::Left,
        );
        if !app.artist_status.is_empty() {
            let mut status = app.artist_status.clone();
            truncate_chars(&mut status, inner.width as usize);
            text_at(
                buf,
                Rect::new(inner.x, inner.y + 3, inner.width, 1),
                status,
                Style::new().fg(color(pal.warn)),
                Alignment::Left,
            );
        }
        return;
    };

    let image_w = if inner.width >= 70 { 24 } else { 0 };
    let image_h = if image_w > 0 { 12 } else { 0 };
    if image_w > 0 {
        if let Some(art) = &app.artist_art {
            blit_art(
                buf,
                Rect::new(inner.x, inner.y, image_w, image_h),
                art,
                true,
                pal,
            );
        } else {
            fill(
                buf,
                Rect::new(inner.x, inner.y, image_w, image_h),
                mix(pal.surface, pal.primary, 0.25),
            );
            text_at(
                buf,
                Rect::new(inner.x, inner.y + image_h / 2, image_w, 1),
                "♪",
                Style::new().fg(color(pal.primary)),
                Alignment::Center,
            );
        }
    }
    let text_x = inner.x + image_w + u16::from(image_w > 0) * 2;
    let text_w = (inner.x + inner.width).saturating_sub(text_x);
    let mut name = profile.name.clone();
    truncate_chars(&mut name, text_w as usize);
    put(buf, text_x, inner.y, &name, color(pal.text), None);
    let meta = format!(
        "{} · {} fans{}",
        profile.provider,
        profile.followers,
        if profile.popularity > 0 {
            format!(" · popularidad {}/100", profile.popularity)
        } else {
            String::new()
        }
    );
    let mut meta = meta;
    truncate_chars(&mut meta, text_w as usize);
    put(buf, text_x, inner.y + 1, &meta, color(pal.muted), None);
    if !profile.genres.is_empty() {
        let mut genres = profile.genres.join("  ·  ");
        truncate_chars(&mut genres, text_w as usize);
        put(
            buf,
            text_x,
            inner.y + 2,
            &genres,
            color(pal.secondary),
            None,
        );
    }
    if profile.popularity > 0 {
        let bar_w = text_w.min(30);
        let filled = (bar_w as f32 * profile.popularity as f32 / 100.0) as u16;
        for i in 0..bar_w {
            put(
                buf,
                text_x + i,
                inner.y + 3,
                if i < filled { "━" } else { "─" },
                color(if i < filled {
                    pal.primary
                } else {
                    pal.border_dim
                }),
                None,
            );
        }
    }

    let mut y = inner.y + image_h.max(5) + 1;
    // Discografía: cada álbum abre su ficha como en Spotify.
    if !profile.albums.is_empty() && y + 2 < inner.y + inner.height {
        text_at(
            buf,
            Rect::new(inner.x, y, inner.width, 1),
            "ÁLBUMES",
            Style::new()
                .fg(color(pal.primary))
                .add_modifier(Modifier::BOLD),
            Alignment::Left,
        );
        y += 1;
        for (index, album) in profile.albums.iter().take(5).enumerate() {
            if y + 1 >= inner.y + inner.height {
                break;
            }
            let row = Rect::new(inner.x, y, inner.width, 1);
            let hover = app.hover == Some(Action::ArtistAlbum(index));
            if hover {
                fill(buf, row, pal.surface_alt);
            }
            let mut label = format!(
                "▸ {}  ·  {}",
                album.title,
                album
                    .release_year
                    .map(|year| year.to_string())
                    .unwrap_or_else(|| "—".into())
            );
            truncate_chars(&mut label, row.width.saturating_sub(4) as usize);
            put(buf, row.x + 2, y, &label, color(pal.muted), None);
            app.hit.add(row, Action::ArtistAlbum(index));
            y += 1;
        }
        y += 1;
    }
    text_at(
        buf,
        Rect::new(inner.x, y, inner.width, 1),
        "TOP · enter descarga y reproduce · a encola",
        Style::new()
            .fg(color(pal.primary))
            .add_modifier(Modifier::BOLD),
        Alignment::Left,
    );
    y += 1;
    let rows = (inner.y + inner.height).saturating_sub(y + 1) as usize;
    let start = app.artist_selected.saturating_sub(rows / 2);
    let start = start.min(
        profile
            .top_tracks
            .len()
            .saturating_sub(rows.min(profile.top_tracks.len())),
    );
    for (offset, track) in profile.top_tracks.iter().skip(start).take(rows).enumerate() {
        let index = start + offset;
        let row = Rect::new(inner.x, y + offset as u16, inner.width, 1);
        let selected = index == app.artist_selected;
        if selected {
            fill(buf, row, mix(pal.surface, pal.primary, 0.22));
            put(buf, row.x, y + offset as u16, "▍", color(pal.primary), None);
        }
        let duration = format_ms(track.duration_ms);
        let d_w = duration.chars().count() as u16;
        let mut label = format!("{:>2}  {}  ·  {}", index + 1, track.title, track.artists);
        truncate_chars(&mut label, row.width.saturating_sub(d_w + 4) as usize);
        put(
            buf,
            row.x + 2,
            y + offset as u16,
            &label,
            color(if selected { pal.text } else { pal.muted }),
            None,
        );
        put(
            buf,
            row.x + row.width - d_w,
            y + offset as u16,
            &duration,
            color(pal.dim),
            None,
        );
        app.hit.add(row, Action::ArtistTrack(index));
    }
    if !app.artist_status.is_empty() {
        let mut status = app.artist_status.clone();
        truncate_chars(&mut status, inner.width as usize);
        put(
            buf,
            inner.x,
            rect.y + rect.height - 2,
            &status,
            color(pal.dim),
            None,
        );
    }
}

/// Álbum abierto como overlay: portada, ficha y tracklist. Sustituye a la
/// pestaña independiente de álbumes, que el usuario no quería.
pub(super) fn draw_album_page(app: &mut App, buf: &mut Buffer, layout: &Layout, pal: &Palette) {
    let Some(page) = app.album_page.clone() else {
        return;
    };
    let width = layout.full.width.saturating_sub(8).min(106);
    let height = layout.full.height.saturating_sub(4).min(36);
    let rect = overlay_frame(layout, pal, buf, width, height, "álbum");
    let inner = inset(rect, 3, 2);
    if app.album_page_loading {
        text_at(
            buf,
            Rect::new(inner.x, inner.y + 2, inner.width, 1),
            app.album_page_status.clone(),
            Style::new().fg(color(pal.warn)),
            Alignment::Left,
        );
        app.hit.add(rect, Action::AlbumPageClose);
        return;
    }
    let cover_w = 18u16.min(inner.width / 3);
    let cover_h = 9u16.min(inner.height.saturating_sub(2));
    let cover = Rect::new(inner.x, inner.y, cover_w, cover_h);
    app.request_album_page_art(&page, cover.width, cover.height);
    let thumb_track = spote_protocol::TrackRef {
        key: format!("albumpage:{}:{}", page.provider, page.id),
        title: page.title.clone(),
        artist: page.artist.clone(),
        album: Some(page.title.clone()),
        duration_ms: 0,
        art_url: page.cover_url.clone(),
        source_hint: None,
    };
    draw_thumb(app, buf, cover, &thumb_track, pal);
    let text_x = cover.x + cover.width + 2;
    let text_w = (inner.x + inner.width).saturating_sub(text_x);
    let mut title = page.title.clone();
    truncate_chars(&mut title, text_w as usize);
    put(buf, text_x, inner.y, &title, color(pal.text), None);
    let mut artist = page.artist.clone();
    truncate_chars(&mut artist, text_w as usize);
    let artist_w = artist.chars().count() as u16;
    if artist_w > 0 {
        let hover = app.hover == Some(Action::OpenArtist(page.artist.clone()));
        link_at(
            buf,
            text_x,
            inner.y + 1,
            artist_w,
            &artist,
            pal,
            pal.secondary,
            hover,
            app.ui_time(),
        );
        app.hit.add(
            Rect::new(text_x, inner.y + 1, artist_w, 1),
            Action::OpenArtist(page.artist.clone()),
        );
    }
    let meta = format!(
        "{} · {} pistas{}",
        page.release_date
            .clone()
            .unwrap_or_else(|| "fecha desconocida".into()),
        page.tracks.len(),
        if page.provider == "local" {
            " · en biblioteca"
        } else {
            ""
        }
    );
    put(buf, text_x, inner.y + 2, &meta, color(pal.dim), None);
    let mut x = text_x;
    for (label, action) in [
        ("d bajar", Action::AlbumPageDownload),
        ("s guardar lista", Action::AlbumPageSave),
        ("esc cerrar", Action::AlbumPageClose),
    ] {
        let w = label.chars().count() as u16 + 2;
        if x + w > inner.x + inner.width {
            break;
        }
        let chip = Rect::new(x, inner.y + 4, w, 1);
        let hover = app.hover == Some(action.clone());
        fill(buf, chip, if hover { pal.surface_alt } else { pal.surface });
        text_at(
            buf,
            chip,
            label,
            Style::new().fg(color(if matches!(action, Action::AlbumPageDownload) {
                pal.warn
            } else {
                pal.muted
            })),
            Alignment::Center,
        );
        app.hit.add(chip, action);
        x += w + 1;
    }
    let list_y = inner.y + cover_h + 2;
    let rows = (inner.y + inner.height).saturating_sub(list_y + 1) as usize;
    if page.tracks.is_empty() {
        text_at(
            buf,
            Rect::new(inner.x, list_y, inner.width, 1),
            "este álbum no tiene pistas",
            Style::new().fg(color(pal.dim)),
            Alignment::Left,
        );
        return;
    }
    let start = page.selected.saturating_sub(rows / 2).min(
        page.tracks
            .len()
            .saturating_sub(rows.min(page.tracks.len())),
    );
    for offset in 0..rows {
        let index = start + offset;
        let Some(track) = page.tracks.get(index) else {
            break;
        };
        let y = list_y + offset as u16;
        let row = Rect::new(inner.x, y, inner.width, 1);
        let selected = index == page.selected;
        if selected {
            fill(buf, row, mix(pal.surface, pal.primary, 0.22));
            put(buf, row.x, y, "▍", color(pal.primary), None);
        }
        let duration = format_ms(track.duration_ms);
        let d_w = duration.chars().count() as u16;
        // El conjunto de pistas con fichero local se refresca con la
        // biblioteca: nada de consulta + `stat` por pista y por frame.
        let ready = app.local_ready.contains(&track.key);
        put(
            buf,
            row.x + 2,
            y,
            if ready { "·" } else { "↓" },
            color(if ready { pal.dim } else { pal.warn }),
            None,
        );
        put(
            buf,
            row.x + 4,
            y,
            &format!("{:>2}", index + 1),
            color(pal.dim),
            None,
        );
        let mut title = track.title.clone();
        truncate_chars(&mut title, row.width.saturating_sub(10 + d_w) as usize);
        put(
            buf,
            row.x + 7,
            y,
            &title,
            color(if selected { pal.text } else { pal.muted }),
            None,
        );
        put(
            buf,
            row.x + row.width - d_w,
            y,
            &duration,
            color(pal.dim),
            None,
        );
        app.hit.add(row, Action::AlbumTrackPlay(index));
    }
    text_at(
        buf,
        Rect::new(inner.x, rect.y + rect.height - 2, inner.width, 1),
        "enter reproduce · a encola · d baja · s guarda lista · esc cierra",
        Style::new().fg(color(pal.dim)),
        Alignment::Left,
    );
}

/// Aviso de versión nueva. Si el usuario acepta, el actualizador corre en
/// segundo plano; aquí solo se explica qué va a pasar.
fn draw_update(app: &mut App, buf: &mut Buffer, layout: &Layout, pal: &Palette) {
    let rect = overlay_frame(layout, pal, buf, 68, 12, "actualización");
    let inner = inset(rect, 3, 2);
    let local = crate::version::local_label();
    let download = app
        .update_info
        .as_ref()
        .is_some_and(|info| info.is_download());
    let latest = app
        .update_info
        .as_ref()
        .map(|info| info.latest.chars().take(12).collect::<String>())
        .unwrap_or_default();
    let running = app.update_run.is_some();
    let failed = app.update_finished == Some(false);
    let title = if running {
        "actualizando spote…"
    } else if failed {
        "la actualización falló"
    } else {
        "hay una versión nueva en github"
    };
    text_at(
        buf,
        Rect::new(inner.x, inner.y, inner.width, 1),
        title,
        Style::new()
            .fg(color(if failed { pal.error } else { pal.text }))
            .add_modifier(Modifier::BOLD),
        Alignment::Left,
    );
    text_at(
        buf,
        Rect::new(inner.x, inner.y + 2, inner.width, 1),
        format!("instalada  {local}"),
        Style::new().fg(color(pal.dim)),
        Alignment::Left,
    );
    text_at(
        buf,
        Rect::new(inner.x, inner.y + 3, inner.width, 1),
        format!("en github  {latest}"),
        Style::new().fg(color(pal.text)),
        Alignment::Left,
    );
    if running {
        let secs = app
            .update_started
            .map(|start| start.elapsed().as_secs())
            .unwrap_or(0);
        let frames = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧"];
        let spin = frames[(app.viz.time * 10.0) as usize % frames.len()];
        let stage = if download {
            "descargando el binario nuevo"
        } else {
            "descargando, compilando e instalando"
        };
        text_at(
            buf,
            Rect::new(inner.x, inner.y + 5, inner.width, 1),
            format!("{spin} {stage}… {secs}s"),
            Style::new().fg(color(pal.warn)),
            Alignment::Left,
        );
        text_at(
            buf,
            Rect::new(inner.x, inner.y + 6, inner.width, 1),
            "puedes seguir usando spote; se cerrará solo al terminar",
            Style::new().fg(color(pal.dim)),
            Alignment::Left,
        );
    } else if failed {
        text_at(
            buf,
            Rect::new(inner.x, inner.y + 5, inner.width, 1),
            "revisa ~/.cache/spote/update.log",
            Style::new().fg(color(pal.error)),
            Alignment::Left,
        );
        text_at(
            buf,
            Rect::new(inner.x, inner.y + 6, inner.width, 1),
            "enter reintentar  ·  esc cerrar",
            Style::new().fg(color(pal.primary)),
            Alignment::Left,
        );
    } else {
        text_at(
            buf,
            Rect::new(inner.x, inner.y + 6, inner.width, 1),
            "enter actualizar  ·  esc luego",
            Style::new().fg(color(pal.primary)),
            Alignment::Left,
        );
    }
}

#[cfg(test)]
mod tests {
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;

    use super::*;

    /// Dibuja un frame entero con el App real (HOME temporal) y devuelve el
    /// texto de la pantalla.
    fn frame(app: &mut App) -> String {
        let mut terminal = Terminal::new(TestBackend::new(120, 40)).unwrap();
        terminal
            .draw(|f| {
                let area = f.area();
                let buffer = f.buffer_mut();
                draw(app, buffer, area);
            })
            .unwrap();
        terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect()
    }

    #[test]
    fn cover_search_draws_over_the_shell() {
        // Turno sobre SPOTE_HOME: los demás tests construyen sus App igual.
        let _lock = crate::test_support::home_lock();
        // HOME temporal: App::new abre la base de datos y crea carpetas.
        let home = std::env::temp_dir().join(format!("spote-cover-test-{}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        std::env::set_var("SPOTE_HOME", &home);
        // Los workers crean clientes HTTP y sin proveedor de cripto panican.
        spote_core::crypto::install();
        let mut cfg = spote_core::config::Config::default();
        cfg.server.url.clear();
        let mut app = App::new(cfg).unwrap();
        app.cover_search = Some(crate::app::cover_search::CoverSearchState {
            query: "cancion artista".into(),
            status: "3 portadas".into(),
            ..crate::app::cover_search::CoverSearchState::default()
        });
        let text = frame(&mut app).to_lowercase();
        assert!(text.contains("buscar portada"), "sin modal de portada");
        assert!(text.contains("cancion artista"), "sin la consulta");
        assert!(text.contains("intro aplicar"), "sin el pie del modal");
    }
}

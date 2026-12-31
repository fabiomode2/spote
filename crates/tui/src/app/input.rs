//! Teclado y ratón.
use super::*;

impl App {
    /// Entrar en una pestaña con Tab es equivalente a pulsarla en la barra:
    /// la biblioteca siempre arranca en «todo», no en el filtro que quedó.
    fn enter_tab(&mut self) {
        if self.tab == Tab::Library {
            self.lib_filter = LibFilter::All;
            self.selected = 0;
        }
        self.refresh_view();
    }

    pub fn on_key(&mut self, key: KeyEvent) {
        // Salida de emergencia: aunque un overlay se atasque o falte su
        // contenido, ctrl-c siempre cierra la app.
        if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
            self.persist_volume();
            self.should_quit = true;
            return;
        }
        if self.game.is_active() {
            let revision = self.game.config_revision();
            self.game.input(key);
            // Fulfill inmediato de peticiones del juego hacia mpv: Retry debe
            // sentirse instantáneo, sin esperar al siguiente tick.
            if let Some(ms) = self.game.take_restart_request() {
                if !self.now.playing {
                    if let Some(player) = &self.player {
                        player.pause(false);
                    }
                    self.now.playing = true;
                }
                self.seek_to(ms);
            }
            if revision != self.game.config_revision() {
                self.game.write_config(&mut self.cfg.game);
                self.save_config();
            }
            if !self.game.is_active() {
                self.hard_clear = true;
                self.needs_seal = true;
            }
            return;
        }
        if self.overlay != Overlay::None {
            self.handle_overlay_key(key);
            return;
        }
        // Buscador inline de la biblioteca: captura el teclado mientras tiene
        // el foco para no disparar atajos globales al escribir.
        if self.lib_search_focus {
            match key.code {
                KeyCode::Esc => {
                    if self.lib_query.is_empty() {
                        self.lib_search_focus = false;
                    } else {
                        self.lib_query.clear();
                        self.selected = 0;
                        self.refresh_view();
                    }
                }
                KeyCode::Enter => {
                    self.lib_search_focus = false;
                    if self.selected_row().is_some() {
                        self.play_row(self.selected);
                    }
                }
                KeyCode::Backspace => {
                    self.lib_query.pop();
                    self.selected = 0;
                    self.refresh_view();
                }
                KeyCode::Tab => {
                    self.lib_search_focus = false;
                    self.tab = self.tab.next();
                    self.enter_tab();
                }
                KeyCode::BackTab => {
                    self.lib_search_focus = false;
                    self.tab = self.tab.prev();
                    self.enter_tab();
                }
                KeyCode::Up => {
                    self.selected = self.selected.saturating_sub(1);
                }
                KeyCode::Down => {
                    if !self.view.is_empty() {
                        self.selected = (self.selected + 1).min(self.view.len() - 1);
                    }
                }
                KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                    self.lib_query.clear();
                    self.selected = 0;
                    self.refresh_view();
                }
                KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                    self.persist_volume();
                    self.should_quit = true;
                }
                KeyCode::Char(c)
                    if !key.modifiers.contains(KeyModifiers::CONTROL)
                        && !key.modifiers.contains(KeyModifiers::ALT) =>
                {
                    self.lib_query.push(c);
                    self.selected = 0;
                    self.refresh_view();
                }
                _ => {}
            }
            return;
        }
        // Buscador de discos guardados.
        if self.tab == Tab::Albums && self.album_search_focus {
            match key.code {
                KeyCode::Esc => {
                    if self.album_query.is_empty() {
                        self.album_search_focus = false;
                    } else {
                        self.album_query.clear();
                        self.album_selected = 0;
                        self.refresh_view();
                    }
                }
                KeyCode::Enter => {
                    self.album_search_focus = false;
                    self.open_album_selected();
                }
                KeyCode::Backspace => {
                    self.album_query.pop();
                    self.album_selected = 0;
                    self.refresh_view();
                }
                KeyCode::Tab => {
                    self.album_search_focus = false;
                    self.tab = self.tab.next();
                    self.enter_tab();
                }
                KeyCode::BackTab => {
                    self.album_search_focus = false;
                    self.tab = self.tab.prev();
                    self.enter_tab();
                }
                KeyCode::Up => {
                    self.album_selected = self.album_selected.saturating_sub(1);
                }
                KeyCode::Down => {
                    if !self.albums.is_empty() {
                        self.album_selected = (self.album_selected + 1).min(self.albums.len() - 1);
                    }
                }
                KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                    self.album_query.clear();
                    self.album_selected = 0;
                    self.refresh_view();
                }
                KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                    self.persist_volume();
                    self.should_quit = true;
                }
                KeyCode::Char(c)
                    if !key.modifiers.contains(KeyModifiers::CONTROL)
                        && !key.modifiers.contains(KeyModifiers::ALT) =>
                {
                    self.album_query.push(c);
                    self.album_selected = 0;
                    self.refresh_view();
                }
                _ => {}
            }
            return;
        }
        // Buscador inline de ajustes: mismo patrón que discos/biblioteca.
        if self.tab == Tab::Settings && self.settings_search_focus {
            match key.code {
                KeyCode::Esc => {
                    if self.settings_query.is_empty() {
                        self.settings_search_focus = false;
                    } else {
                        self.settings_query.clear();
                        self.settings_clamp_selection();
                    }
                }
                KeyCode::Enter => self.settings_search_focus = false,
                KeyCode::Backspace => {
                    self.settings_query.pop();
                    self.settings_clamp_selection();
                }
                KeyCode::Tab => {
                    self.settings_search_focus = false;
                    self.tab = self.tab.next();
                    self.enter_tab();
                }
                KeyCode::BackTab => {
                    self.settings_search_focus = false;
                    self.tab = self.tab.prev();
                    self.enter_tab();
                }
                KeyCode::Up => self.settings_move(-1),
                KeyCode::Down => self.settings_move(1),
                KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                    self.settings_query.clear();
                    self.settings_clamp_selection();
                }
                KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                    self.persist_volume();
                    self.should_quit = true;
                }
                KeyCode::Char(c)
                    if !key.modifiers.contains(KeyModifiers::CONTROL)
                        && !key.modifiers.contains(KeyModifiers::ALT) =>
                {
                    self.settings_query.push(c);
                    self.settings_clamp_selection();
                }
                _ => {}
            }
            return;
        }
        // En la vista de búsqueda se escribe directamente: no hace falta "/".
        if self.tab == Tab::Search {
            match key.code {
                KeyCode::Esc => {
                    if self.search.query.is_empty() {
                        self.tab = Tab::Now;
                    } else {
                        self.search.query.clear();
                        self.search.results.clear();
                        self.search.albums.clear();
                        self.search.artists.clear();
                        self.search.last_query_id = self.search.last_query_id.wrapping_add(1);
                        self.search.loading = false;
                    }
                    return;
                }
                KeyCode::Enter => {
                    if self.search_len() == 0 {
                        self.submit_search();
                    } else if self.search.last_query == self.search.query.trim()
                        && (self.search.last_query_id > 0)
                    {
                        self.activate_search_selection();
                    } else {
                        self.submit_search();
                    }
                    return;
                }
                KeyCode::Backspace => {
                    self.search.query.pop();
                    self.search.last_query_id = self.search.last_query_id.wrapping_add(1);
                    self.search.loading = false;
                    self.search.results.clear();
                    self.search.albums.clear();
                    self.search.artists.clear();
                    return;
                }
                KeyCode::Up => {
                    self.search.selected = self.search.selected.saturating_sub(1);
                    return;
                }
                KeyCode::Down => {
                    let len = self.search_len();
                    if len > 0 {
                        self.search.selected = (self.search.selected + 1).min(len - 1);
                    }
                    return;
                }
                KeyCode::Tab => {
                    self.tab = self.tab.next();
                    self.enter_tab();
                    return;
                }
                KeyCode::BackTab => {
                    self.tab = self.tab.prev();
                    self.enter_tab();
                    return;
                }
                KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                    self.persist_volume();
                    self.should_quit = true;
                    return;
                }
                KeyCode::Char(c)
                    if !key.modifiers.contains(KeyModifiers::CONTROL)
                        && !key.modifiers.contains(KeyModifiers::ALT) =>
                {
                    self.search.query.push(c);
                    self.search.results.clear();
                    self.search.albums.clear();
                    self.search.artists.clear();
                    self.search.selected = 0;
                    self.search.message.clear();
                    self.search.last_query_id = self.search.last_query_id.wrapping_add(1);
                    self.search.loading = false;
                    return;
                }
                _ => {}
            }
        }

        // Búsqueda manual de portada: captura todo mientras está abierta.
        if self.cover_search.is_some() {
            self.handle_cover_search_key(key);
            return;
        }

        // Búsqueda manual de letras: captura todo mientras está abierta.
        if self.lyrics_search.is_some() {
            self.handle_lyrics_search_key(key);
            return;
        }

        // La pestaña de audio tiene su propio teclado (bandas, preamp,
        // normalización). Las teclas globales que no consuma siguen abajo.
        if self.tab == Tab::Audio && self.handle_audio_tab_key(key) {
            return;
        }

        // Panel de artista/álbum: captura sus teclas, pero deja pasar las
        // globales (espacio, tab, q…).
        if self.detail.is_some() && self.handle_detail_key(key) {
            return;
        }

        // Salas: n/a/i/x/t abren creación, amigos, invitación, expulsión y
        // chat. El resto (↑↓, enter, L, s) sigue en el teclado global.
        if self.tab == Tab::Room && self.handle_room_key(key) {
            return;
        }

        let upper = key.modifiers.contains(KeyModifiers::SHIFT)
            || matches!(key.code, KeyCode::Char(c) if c.is_ascii_uppercase());
        match key.code {
            KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.persist_volume();
                self.should_quit = true
            }
            KeyCode::Char('q') if key.modifiers.is_empty() => {
                self.persist_volume();
                self.should_quit = true;
            }
            KeyCode::Char(' ') => self.toggle_play(),
            KeyCode::Char(c)
                if key.modifiers.contains(KeyModifiers::CONTROL) && c.is_ascii_digit() =>
            {
                if let Some(digit) = c.to_digit(10) {
                    if digit > 0 {
                        self.activate_doc(digit as usize - 1);
                    }
                }
            }
            KeyCode::Enter if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.duplicate_doc();
            }
            KeyCode::Char('w') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.close_active_doc();
            }
            KeyCode::Tab if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.cycle_doc(!key.modifiers.contains(KeyModifiers::SHIFT));
            }
            KeyCode::BackTab if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.cycle_doc(false);
            }
            KeyCode::Left if key.modifiers.contains(KeyModifiers::ALT) => {
                self.nav_back();
            }
            KeyCode::Right if key.modifiers.contains(KeyModifiers::ALT) => {
                self.nav_forward();
            }
            KeyCode::Esc => {
                if self.nav_back() {
                    self.fullscreen = Fullscreen::None;
                    self.center_focus = CenterFocus::Normal;
                    self.focus = Pane::Center;
                    return;
                }
                if self.tab == Tab::Albums && self.album_open.is_some() {
                    self.close_album();
                } else if self.tab == Tab::Albums {
                    self.goto_section(Tab::Library);
                }
                self.fullscreen = Fullscreen::None;
                self.overlay = Overlay::None;
                self.center_focus = CenterFocus::Normal;
                self.focus = Pane::Center;
            }
            KeyCode::Tab => {
                self.goto_section(self.tab.next());
            }
            KeyCode::BackTab => {
                self.goto_section(self.tab.prev());
            }
            KeyCode::Char('/') => {
                if self.tab == Tab::Library {
                    self.lib_search_focus = true;
                } else if self.tab == Tab::Albums {
                    self.album_search_focus = true;
                } else if self.tab == Tab::Settings {
                    self.settings_search_focus = true;
                } else {
                    self.goto_section(Tab::Search);
                }
            }
            KeyCode::Char('?') => self.overlay = Overlay::Help,
            KeyCode::Char('P') => {
                self.palette_original = self.palette_variant;
                self.palette_selected = PaletteVariant::ALL
                    .iter()
                    .position(|variant| *variant == self.palette_variant)
                    .unwrap_or(0);
                self.overlay = Overlay::Palette;
            }
            KeyCode::Char('e') if !upper => self.overlay = Overlay::Effects,
            KeyCode::Char('A') => self.open_audio(),
            KeyCode::Char('H') => self.open_game(),
            KeyCode::Char('w') if !upper => self.open_mini(),
            KeyCode::Char('W') => self.open_wrapped(),
            KeyCode::Char('E') => self.overlay = Overlay::Layout,
            KeyCode::Char('g') if !upper => self.open_artist(),
            KeyCode::Delete => {
                if matches!(self.tab, Tab::Library | Tab::Now | Tab::Albums)
                    && self.selected_row().is_some()
                {
                    self.open_context(&Action::SelectRow(self.selected));
                }
            }
            KeyCode::Char('R') => {
                self.refresh_library();
                self.toast("biblioteca actualizada", ToastKind::Info);
            }
            KeyCode::Char('y') => self.copy_lyrics(),
            KeyCode::Char('l') if !upper => {
                if matches!(self.tab, Tab::Library | Tab::Search | Tab::Albums) {
                    self.open_add_to_playlist();
                } else {
                    self.focus = Pane::Center;
                    self.tab = Tab::Now;
                    self.center_focus = if self.center_focus == CenterFocus::Lyrics {
                        CenterFocus::Normal
                    } else {
                        CenterFocus::Lyrics
                    };
                }
            }
            KeyCode::Char('s') if !upper => {
                if self.tab == Tab::Albums {
                    self.save_album_playlist();
                } else {
                    self.tab = Tab::Room;
                    if let Some(social) = &self.social {
                        social.send(SocialCmd::Refresh);
                    }
                }
            }
            // `L` de letra: la búsqueda manual con candidatos vivía en `b`,
            // que ahora es el fondo del visualizador. Solo en «ahora», que es
            // donde la letra existe; en la sala sigue siendo «salir».
            KeyCode::Char('L') if self.tab == Tab::Now => self.open_lyrics_search(),
            KeyCode::Char('L') => self.leave_room(),
            KeyCode::Char('c') if !upper => {
                self.center_focus = if self.center_focus == CenterFocus::Art {
                    CenterFocus::Normal
                } else {
                    CenterFocus::Art
                };
            }
            KeyCode::Char('C') => {
                self.center_focus = if self.center_focus == CenterFocus::Lyrics {
                    CenterFocus::Normal
                } else {
                    CenterFocus::Lyrics
                };
            }
            KeyCode::Char('G')
                if self.tab == Tab::Now && self.center_focus == CenterFocus::Lyrics =>
            {
                self.toggle_generated_lyrics()
            }
            KeyCode::Char('D') => {
                self.lyrics_debug = !self.lyrics_debug;
                self.lyrics_debug_last = None;
                self.toast(
                    if self.lyrics_debug {
                        "debug de letra: on"
                    } else {
                        "debug de letra: off"
                    },
                    ToastKind::Info,
                );
            }
            KeyCode::Right => {
                if self.tab == Tab::Settings {
                    self.adjust_setting(self.settings_selected, 1);
                    return;
                }
                let step = if upper { 30_000 } else { 5_000 };
                self.seek_relative(step);
            }
            KeyCode::Left => {
                if self.tab == Tab::Settings {
                    self.adjust_setting(self.settings_selected, -1);
                    return;
                }
                let step = if upper { 30_000 } else { 5_000 };
                self.seek_relative(-step);
            }
            KeyCode::Up => {
                if self.tab == Tab::Settings {
                    self.settings_move(-1);
                    return;
                }
                if self.tab == Tab::Now && self.center_focus == CenterFocus::Lyrics {
                    self.scroll_lyrics(-1);
                    return;
                }
                if upper {
                    self.move_queue(-1);
                } else if self.focus == Pane::Side {
                    self.move_queue_selection(-1);
                } else if self.tab == Tab::Now || self.focus == Pane::Transport {
                    self.set_volume(self.now.volume + 0.05);
                } else if self.tab == Tab::Albums {
                    self.move_album_selection(-1);
                } else {
                    self.move_selection(-1);
                }
            }
            KeyCode::Down => {
                if self.tab == Tab::Settings {
                    self.settings_move(1);
                    return;
                }
                if self.tab == Tab::Now && self.center_focus == CenterFocus::Lyrics {
                    self.scroll_lyrics(1);
                    return;
                }
                if upper {
                    self.move_queue(1);
                } else if self.focus == Pane::Side {
                    self.move_queue_selection(1);
                } else if self.tab == Tab::Now || self.focus == Pane::Transport {
                    self.set_volume(self.now.volume - 0.05);
                } else if self.tab == Tab::Albums {
                    self.move_album_selection(1);
                } else {
                    self.move_selection(1);
                }
            }
            KeyCode::PageUp => {
                if self.tab == Tab::Now && self.center_focus == CenterFocus::Lyrics {
                    self.scroll_lyrics(-6);
                } else {
                    self.move_selection(-8);
                }
            }
            KeyCode::PageDown => {
                if self.tab == Tab::Now && self.center_focus == CenterFocus::Lyrics {
                    self.scroll_lyrics(6);
                } else {
                    self.move_selection(8);
                }
            }
            KeyCode::Home if self.tab == Tab::Now && self.center_focus == CenterFocus::Lyrics => {
                self.follow_current_lyric()
            }
            KeyCode::Enter => {
                if self.tab == Tab::Settings {
                    self.toggle_setting(self.settings_selected);
                } else if self.tab == Tab::Room {
                    self.join_room(self.room_selected);
                } else if self.focus == Pane::Side {
                    self.play_queue_selected();
                } else if self.tab == Tab::Albums {
                    self.album_enter();
                } else if matches!(self.tab, Tab::Library | Tab::Now) {
                    // `play_row` crea el contexto para que next/prev/repeat
                    // funcionen también desde listas.
                    self.play_row(self.selected);
                }
            }
            KeyCode::Char('a') if !upper => match self.tab {
                Tab::Search => {
                    if let Some(SearchEntry::Track(index)) = self.search_entry(self.search.selected)
                    {
                        if let Some(item) = self.search.results.get(index).cloned() {
                            self.queue_track(item.to_track(), None);
                        }
                    }
                }
                Tab::Library | Tab::Now | Tab::Albums => {
                    if let Some(row) = self.selected_row().cloned() {
                        self.queue_track(row.track, None);
                    }
                }
                _ => {}
            },
            KeyCode::Char('M') => {
                self.cycle_art_mode();
            }
            KeyCode::Char('f') if !upper => self.toggle_favorite(),
            KeyCode::Char('f') | KeyCode::Char('F') => {
                self.fullscreen = if self.fullscreen == Fullscreen::Art {
                    Fullscreen::None
                } else {
                    Fullscreen::Art
                };
            }
            KeyCode::Char('v') if !upper => {
                if self.show_viz {
                    self.cycle_viz(1);
                } else {
                    self.show_viz = true;
                }
            }
            KeyCode::Char('v') | KeyCode::Char('V') => {
                self.fullscreen = if self.fullscreen == Fullscreen::Viz {
                    Fullscreen::None
                } else {
                    Fullscreen::Viz
                };
                if self.fullscreen == Fullscreen::Viz {
                    // V siempre enseña el efecto, aunque estuviera apagado.
                    self.show_viz = true;
                    self.viz.paused = false;
                }
            }
            KeyCode::Char('u') if !upper => self.toggle_loop(),
            KeyCode::Char('i') => self.set_zen(!self.zen),
            KeyCode::Char('T') if self.tab == Tab::Now => self.overlay = Overlay::Trim,
            KeyCode::Char('t')
                if self.tab == Tab::Now && key.modifiers.contains(KeyModifiers::SHIFT) =>
            {
                self.overlay = Overlay::Trim
            }
            KeyCode::Char('N') => self.open_playlist_form(),
            KeyCode::Char('[') => self.cycle_filter(-1),
            KeyCode::Char(']') => self.cycle_filter(1),
            KeyCode::Char('I') => self.open_import_playlist(),
            KeyCode::Char('d') if !upper => {
                if self.tab == Tab::Albums {
                    self.download_album();
                } else {
                    self.open_delete_playlist();
                }
            }
            KeyCode::Char('X' | 'x') if self.tab == Tab::Albums => {
                // La lista de discos no tiene pista seleccionable: `x` solo
                // avisa y `X` pide confirmación para quitar el disco entero.
                if upper {
                    self.open_delete_album();
                } else {
                    self.toast(
                        "abre el disco para quitar una pista (enter)",
                        ToastKind::Warn,
                    );
                }
            }
            KeyCode::Char('x' | 'X') if upper && self.tab == Tab::Library => {
                self.remove_library_selected()
            }
            KeyCode::Char('x') if !upper => self.remove_queue_selected(),
            KeyCode::Char('z') => {
                let on = !self.list_cards;
                self.set_list_cards(on);
                self.save_config();
            }
            KeyCode::Char('b') => {
                // Una tecla, un significado: el fondo del visualizador. Antes
                // `b` abría el buscador de letra o de portada según el foco
                // del panel central, así que dejaba de funcionar en cuanto
                // tocabas `l` o `c` (y el cambio ni se guardaba).
                let on = !self.viz_background;
                self.set_viz_background(on);
                self.save_config();
                self.toast(
                    if on {
                        "visualizador de fondo"
                    } else {
                        "visualizador en su franja"
                    },
                    ToastKind::Info,
                );
            }
            KeyCode::Char('B') => self.open_cover_search(),
            KeyCode::Char('r') => {
                self.art_rotate = !self.art_rotate;
                self.cfg.ui.art_rotate = self.art_rotate;
                self.save_config();
                self.toast(
                    if self.art_rotate {
                        "rotación de arte activada"
                    } else {
                        "rotación de arte desactivada"
                    },
                    ToastKind::Info,
                );
            }
            KeyCode::Char('t') => self.toggle_spotify(),
            KeyCode::Char('+') | KeyCode::Char('=') => {
                if self.tab == Tab::Now && self.center_focus == CenterFocus::Lyrics {
                    self.adjust_lyrics_size(1);
                } else {
                    let volume = (self.now.volume + 0.05).min(1.0);
                    self.set_volume(volume);
                }
            }
            KeyCode::Char('-') => {
                if self.tab == Tab::Now && self.center_focus == CenterFocus::Lyrics {
                    self.adjust_lyrics_size(-1);
                } else {
                    let volume = (self.now.volume - 0.05).max(0.0);
                    self.set_volume(volume);
                }
            }
            KeyCode::Char('n') => self.next_track(),
            KeyCode::Char('p') => self.prev_track(),
            KeyCode::Char('S') => self.toggle_shuffle(),
            KeyCode::Char('o') if !upper => self.cycle_repeat(),
            KeyCode::Char('O') => self.open_album_from_selection(),
            KeyCode::Char('.') => {
                if self.center_focus == CenterFocus::Lyrics {
                    self.nudge_lyrics_offset(100);
                } else {
                    self.move_queue(1);
                }
            }
            KeyCode::Char(',') => {
                if self.center_focus == CenterFocus::Lyrics {
                    self.nudge_lyrics_offset(-100);
                } else {
                    self.move_queue(-1);
                }
            }
            KeyCode::Char('J') => self.move_selection(1),
            KeyCode::Char('K') => self.move_selection(-1),
            KeyCode::Char('m') => self.toggle_mute(),
            KeyCode::F(1) => self.overlay = Overlay::Help,
            KeyCode::F(2) => self.start_harvest(),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    fn press(app: &mut App, code: KeyCode) {
        app.on_key(KeyEvent::new(code, KeyModifiers::NONE));
    }

    /// `b` es el fondo del visualizador y solo eso: antes abría el buscador de
    /// letra o de portada según el foco del panel central, así que dejaba de
    /// alternar el fondo en cuanto tocabas `l` o `c`, y el cambio no se
    /// guardaba en la config.
    #[test]
    fn b_alterna_el_fondo_y_lo_guarda_con_cualquier_foco() {
        let (mut app, _lock) = crate::test_support::app("tecla-b");
        app.tab = Tab::Now;
        app.now.track = Some(spote_protocol::TrackRef::new("isrc:B", "Tema", "Artista"));
        for focus in [CenterFocus::Normal, CenterFocus::Art, CenterFocus::Lyrics] {
            app.center_focus = focus;
            let before = app.viz_background;
            press(&mut app, KeyCode::Char('b'));
            assert_ne!(
                app.viz_background, before,
                "b no alternó el fondo: {focus:?}"
            );
            assert_eq!(
                app.cfg.ui.viz_background, app.viz_background,
                "el cambio no llegó a la config: {focus:?}"
            );
            assert!(
                app.lyrics_search.is_none() && app.cover_search.is_none(),
                "b abrió un buscador en vez de tocar el fondo: {focus:?}"
            );
        }
    }

    /// La búsqueda manual de letra se muda a `⇧L`, que en «ahora» no pisa nada.
    #[test]
    fn shift_l_abre_la_busqueda_manual_de_letra() {
        let (mut app, _lock) = crate::test_support::app("tecla-shift-l");
        app.tab = Tab::Now;
        app.now.track = Some(spote_protocol::TrackRef::new("isrc:L", "Tema", "Artista"));
        press(&mut app, KeyCode::Char('L'));
        assert!(
            app.lyrics_search.is_some(),
            "⇧L no abrió la búsqueda manual de letra"
        );
    }
}

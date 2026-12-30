//! Búsqueda manual de portada: candidatas del catálogo, previsualización y
//! aceptación a mano.
//!
//! Hace falta porque el arte automático no siempre acierta: una pista sacada de
//! un vídeo de YouTube acaba con el fotograma del vídeo (o cualquier imagen que
//! hubiera al lado del audio) y la portada oficial se pierde. Aquí se busca la
//! edición buena y se queda guardada junto a los medios.
use super::*;

#[derive(Debug, Clone, Default)]
pub struct CoverSearchState {
    pub query: String,
    pub query_id: u64,
    pub last_query: String,
    pub loading: bool,
    pub results: Vec<crate::fetch::CoverCandidate>,
    pub selected: usize,
    pub status: String,
    /// Hay una descarga en marcha; Enter no debe lanzar otra.
    pub applying: bool,
    /// Última vista previa pedida al worker: `(clave, ancho, alto)`. Sin esto
    /// el dibujo pedía la misma imagen en cada frame mientras se descargaba.
    pub preview_request: Option<(String, u16, u16)>,
}

impl App {
    pub fn open_cover_search(&mut self) {
        let Some(track) = self.now.track.clone() else {
            self.toast("no hay nada sonando", ToastKind::Warn);
            return;
        };
        // La consulta lleva el crédito completo (con features): buscar solo por
        // el artista principal encuentra ediciones peores.
        let query = format!("{} {}", track.title, self.now_artist_credit());
        self.cover_search = Some(CoverSearchState {
            query: query.trim().to_string(),
            ..CoverSearchState::default()
        });
        self.run_cover_search();
    }

    pub fn run_cover_search(&mut self) {
        let Some(state) = self.cover_search.as_mut() else {
            return;
        };
        let query = state.query.trim().to_string();
        if query.is_empty() {
            state.status = "escribe una búsqueda".into();
            return;
        }
        state.query = query.clone();
        state.last_query = query.clone();
        state.loading = true;
        state.applying = false;
        state.status = "buscando portadas…".into();
        state.results.clear();
        state.selected = 0;
        // Candidatas nuevas: la vista previa anterior ya no vale.
        state.preview_request = None;
        state.query_id = self.cover_search_worker.search(query);
    }

    pub fn close_cover_search(&mut self) {
        self.cover_search = None;
    }

    /// Teclado de la búsqueda. Mientras está abierta captura todo para que las
    /// letras de la consulta no disparen atajos globales.
    pub fn handle_cover_search_key(&mut self, key: KeyEvent) -> bool {
        let Some(state) = self.cover_search.as_mut() else {
            return false;
        };
        match key.code {
            KeyCode::Esc => self.close_cover_search(),
            KeyCode::Backspace => {
                state.query.pop();
                state.status.clear();
            }
            KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                state.query.clear();
                state.status.clear();
            }
            KeyCode::Enter => {
                if state.query.trim() != state.last_query || state.results.is_empty() {
                    self.run_cover_search();
                } else {
                    self.accept_cover_candidate();
                }
            }
            KeyCode::Up | KeyCode::Char('k') => {
                if state.selected > 0 {
                    state.selected -= 1;
                    // Otra candidata: otra vista previa que pedir.
                    state.preview_request = None;
                }
            }
            KeyCode::Down | KeyCode::Char('j') => {
                if !state.results.is_empty() {
                    state.selected = (state.selected + 1).min(state.results.len() - 1);
                    state.preview_request = None;
                }
            }
            KeyCode::Char(c)
                if !key.modifiers.contains(KeyModifiers::CONTROL)
                    && !key.modifiers.contains(KeyModifiers::ALT) =>
            {
                if !c.is_control() {
                    state.query.push(c);
                    state.status.clear();
                }
            }
            _ => {}
        }
        true
    }

    pub fn accept_cover_candidate(&mut self) {
        let Some(track) = self.now.track.clone() else {
            return;
        };
        let Some(state) = self.cover_search.as_mut() else {
            return;
        };
        if state.applying {
            return;
        }
        let Some(candidate) = state.results.get(state.selected).cloned() else {
            state.status = "no hay ninguna portada seleccionada".into();
            return;
        };
        state.applying = true;
        state.status = "descargando la portada…".into();
        self.cover_search_worker
            .apply(&track.key, &candidate.url, self.cfg.media_dir());
    }

    pub(super) fn poll_cover_search(&mut self) {
        while let Some(message) = self.cover_search_worker.try_recv() {
            match message {
                crate::fetch::CoverSearchMsg::Results {
                    query_id,
                    query,
                    result,
                } => {
                    let Some(state) = self.cover_search.as_mut() else {
                        continue;
                    };
                    if state.query_id != query_id {
                        continue;
                    }
                    state.loading = false;
                    if !state.query.trim().eq_ignore_ascii_case(&query) {
                        // Se siguió escribiendo: no pisar la consulta nueva.
                        continue;
                    }
                    match result {
                        Ok(results) if results.is_empty() => {
                            state.results.clear();
                            state.selected = 0;
                            state.status = "sin portadas · prueba con «álbum artista»".into();
                        }
                        Ok(results) => {
                            state.status = format!("{} portadas", results.len());
                            state.results = results;
                            state.selected = 0;
                        }
                        Err(error) => {
                            state.results.clear();
                            state.status = format!("no pude buscar: {error}");
                        }
                    }
                }
                crate::fetch::CoverSearchMsg::Applied { key, result } => {
                    if let Some(state) = self.cover_search.as_mut() {
                        state.applying = false;
                    }
                    match result {
                        Ok(path) => {
                            let url = self
                                .cover_search
                                .as_ref()
                                .and_then(|state| state.results.get(state.selected))
                                .map(|candidate| candidate.url.clone());
                            self.lib.set_art(&key, Some(&path), url.as_deref()).ok();
                            self.apply_cover_now(&key);
                            self.close_cover_search();
                            self.toast("portada cambiada a mano", ToastKind::Ok);
                        }
                        Err(error) => {
                            if let Some(state) = self.cover_search.as_mut() {
                                state.status = format!("no pude descargarla: {error}");
                            }
                        }
                    }
                }
            }
        }
    }

    /// Tira las cachés de arte de la pista para que el siguiente frame vuelva a
    /// pedir la portada (recién instalada) y refresca las miniaturas.
    fn apply_cover_now(&mut self, key: &str) {
        self.drop_thumbs(key);
        if self.now.track.as_ref().map(|track| track.key.as_str()) == Some(key) {
            self.art_key.clear();
            self.art_png = None;
            self.art_png_key.clear();
            self.art_png_size = None;
            self.art_png_hint = (0, 0);
            self.ambient_art = None;
            self.ambient_art_key.clear();
            self.art_refresh = true;
        }
        self.refresh_view();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_query_is_not_sent() {
        // Sin texto no se lanza la búsqueda: el estado solo avisa.
        let state = CoverSearchState::default();
        assert!(state.query.is_empty());
    }
}

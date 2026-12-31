//! Modo ritmo: reloj, chart, juicio y efectos que consume el render.

use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind};
use spote_core::audio::AudioFrame;
use spote_core::audio_map::{SongMap, SongOnset};
use spote_core::config::GameCfg;
use spote_core::lyrics::LyricsDoc;

use self::beat::{BeatGrid, BeatPll, Probe, SongClock};
use self::chart::{OnsetChart, PhraseComposer};
use self::note::{normalize_lanes, Event, Judgement, Note, NoteKind, LANES};
use self::particle::Particles;
use self::state::{PlayState, PRESS_LOCKOUT_MS};

pub use self::chart::{track_seed, ChartParams};
pub use self::note::Difficulty;

mod beat;
mod chart;
mod motif;
mod note;
mod particle;
pub mod render;
mod state;

pub(crate) const LOOKAHEAD_MS: f64 = 3_200.0;
const POPUP_LIFE: f32 = 0.85;
const BANNER_LIFE: f32 = 1.35;
const NO_PRESS: f64 = -1_000_000.0;
const TIMING_LIFE: f32 = 0.7;
const COMBO_PULSE_DECAY: f32 = 4.0;
const SHAKE_LIFE: f32 = 0.075;
const HIT_WAVE_LIFE: f32 = 0.140;
const SHAKE_SPEED: f32 = 95.0;

/// Teclas reservadas que no se pueden asignar a un carril desde el menú.
/// `v` alterna la barra de vida en caliente y no debe pisar ningún carril.
const RESERVED_KEYS: &[u8] = b"\t\r \x1btrq123,.v";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Phase {
    #[default]
    Idle,
    Playing,
    Paused,
    Results,
}

/// Fuente del chart: onsets reales del análisis de audio o compositor
/// imaginario (demo / mapa aún no disponible).
enum ChartSource {
    Real(OnsetChart),
    Imaginary(PhraseComposer),
}

/// Estado del menú de personalización de teclas.
#[derive(Debug, Clone)]
pub struct KeysMenu {
    pub cursor: usize,
    pub capturing: bool,
    pub edit_lanes: u8,
    pub notice: Option<String>,
}

#[derive(Debug, Clone, Copy)]
struct Popup {
    judgement: Judgement,
    lane: u8,
    life: f32,
}

#[derive(Debug, Clone)]
struct Banner {
    text: String,
    life: f32,
    max_life: f32,
    fever: bool,
}

pub struct Game {
    phase: Phase,
    params: ChartParams,
    seed: u64,
    restart_ms: f64,
    duration_ms: u64,
    demo: bool,
    clock: SongClock,
    pll: BeatPll,
    source: ChartSource,
    /// Onsets del mapa actual, guardados para reconstruir el chart Real al
    /// cambiar dificultad o carriles a mitad de canción.
    onsets: Vec<SongOnset>,
    /// Última letra vista por el juego. Se clona solo cuando cambia su
    /// revisión; el chart Real la consume al construirse o reconectarse.
    lyrics: Option<LyricsDoc>,
    lyrics_rev: u64,
    /// Indica si la revisión actual ya está incorporada al chart Real.
    lyrics_bound: bool,
    /// Rejilla visual de beats (líneas de fondo y BPM del HUD). Se ajusta una
    /// vez contra el `SongMap` y no depende de la fuente del chart.
    grid: BeatGrid,
    state: PlayState,
    particles: Particles,
    probe: Probe,
    pulse: f32,
    time: f32,
    flash: [f32; LANES],
    popups: Vec<Popup>,
    banner: Option<Banner>,
    best_scores: HashMap<String, u64>,
    best_score: u64,
    health_enabled: bool,
    last_press: [f64; LANES],
    last_reported_ms: u64,
    fever_announced: bool,
    config_revision: u64,
    grid_fitted: bool,
    /// Petición de reinicio del reproductor (seek a 0 + reanudar). La app la
    /// recoge con `take_restart_request`.
    restart_request: Option<u64>,
    /// `(offset_ms, vida)` del último golpe, para la barra EARLY/LATE.
    pub last_timing: Option<(f32, f32)>,
    /// Pulso de combo: 1.0 al acertar, decae en ~0.25 s.
    pub combo_pulse: f32,
    /// Micro-temblor de impacto y onda luminosa de la línea de golpe.
    shake_amp: f32,
    shake_dir_x: f32,
    shake_dir_y: f32,
    shake_phase: f32,
    hit_wave: f32,
    /// Menú de teclas abierto (None = cerrado).
    keys_menu: Option<KeysMenu>,
    /// `true` si el menú se abrió desde Playing (para reanudar al cerrar).
    keys_menu_was_playing: bool,
    /// Mapas de teclas por modo: `[0]`=2L, `[1]`=4L, `[2]`=6L. Solo se usan
    /// las primeras `lanes` entradas de cada fila.
    key_maps: [[u8; 6]; 3],
}

impl Game {
    pub fn new() -> Self {
        let params = ChartParams::default();
        Self {
            phase: Phase::Idle,
            params,
            seed: 0,
            restart_ms: 0.0,
            duration_ms: 0,
            demo: false,
            clock: SongClock::new(0.0),
            pll: BeatPll::new(),
            source: ChartSource::Imaginary(PhraseComposer::new(0, params)),
            onsets: Vec::new(),
            lyrics: None,
            lyrics_rev: 0,
            lyrics_bound: false,
            grid: BeatGrid::fixed(grid_bpm(params.bpm_hint)),
            state: PlayState::new(params.lanes),
            particles: Particles::new(),
            probe: Probe::default(),
            pulse: 0.0,
            time: 0.0,
            flash: [0.0; LANES],
            popups: Vec::new(),
            banner: None,
            best_scores: HashMap::new(),
            best_score: 0,
            health_enabled: false,
            last_press: [NO_PRESS; LANES],
            last_reported_ms: 0,
            fever_announced: false,
            config_revision: 0,
            grid_fitted: false,
            restart_request: None,
            last_timing: None,
            combo_pulse: 0.0,
            shake_amp: 0.0,
            shake_dir_x: 0.0,
            shake_dir_y: 0.0,
            shake_phase: 0.0,
            hit_wave: 0.0,
            keys_menu: None,
            keys_menu_was_playing: false,
            key_maps: default_key_maps(),
        }
    }

    pub fn is_active(&self) -> bool {
        self.phase != Phase::Idle
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    /// Conecta la letra con el chart sin añadir otro parámetro a `update`.
    /// La revisión evita clonar y reconstruir en cada frame; solo se vuelve a
    /// anclar el estado cuando el documento realmente cambia.
    pub fn sync_lyrics(&mut self, lyrics: Option<&LyricsDoc>) {
        let revision = lyrics_revision(lyrics);
        let same_presence = self.lyrics.is_some() == lyrics.is_some();
        if self.lyrics_rev == revision
            && same_presence
            && (self.lyrics_bound || !matches!(self.source, ChartSource::Real(_)))
        {
            return;
        }
        self.lyrics_rev = revision;
        self.lyrics = lyrics.cloned();
        self.lyrics_bound = false;
        self.rebuild_real_chart();
    }

    /// Desplazamiento entero de cámara: como mucho una celda por eje.
    pub fn shake_offset(&self) -> (i16, i16) {
        if !self.shake_amp.is_finite() || self.shake_amp <= 0.001 {
            return (0, 0);
        }
        let x = (self.shake_dir_x * self.shake_amp * self.shake_phase.cos()).round() as i16;
        let y =
            (self.shake_dir_y * self.shake_amp * (self.shake_phase + 0.65).cos()).round() as i16;
        (x.clamp(-1, 1), y.clamp(-1, 1))
    }

    pub fn hit_wave(&self) -> f32 {
        self.hit_wave.clamp(0.0, 1.0)
    }

    pub fn open(&mut self, params: ChartParams, seed: u64, start_ms: f64) {
        let offset = self.clock.offset_ms();
        self.params = sanitized_params(params);
        self.seed = seed;
        self.demo = false;
        self.duration_ms = 0;
        self.clock = SongClock::new(safe_ms(start_ms));
        self.clock.set_offset_ms(offset);
        self.pll.reset();
        self.grid = BeatGrid::fixed(grid_bpm(self.params.bpm_hint));
        self.source = ChartSource::Imaginary(PhraseComposer::new(seed, self.params));
        if let ChartSource::Imaginary(composer) = &mut self.source {
            composer.set_grid(self.grid);
        }
        self.onsets.clear();
        self.lyrics = None;
        self.lyrics_rev = 0;
        self.lyrics_bound = false;
        self.state = PlayState::new(self.params.lanes);
        self.state.set_health_enabled(self.health_enabled);
        self.particles.clear();
        self.popups.clear();
        self.banner = None;
        self.last_press = [NO_PRESS; LANES];
        self.fever_announced = false;
        self.grid_fitted = false;
        self.last_timing = None;
        self.combo_pulse = 0.0;
        self.reset_hit_feedback();
        self.keys_menu = None;
        self.restart_at(start_ms);
    }

    pub fn close(&mut self) {
        self.phase = Phase::Idle;
        self.clock.set_playing(false);
        self.particles.clear();
        self.popups.clear();
        self.banner = None;
        self.keys_menu = None;
        self.reset_hit_feedback();
    }

    pub fn update(
        &mut self,
        dt: f32,
        audio: &AudioFrame,
        reported_ms: u64,
        playing: bool,
        song_map: Option<&SongMap>,
    ) {
        if !self.is_active() {
            return;
        }
        let dt = if dt.is_finite() {
            dt.clamp(0.0, 0.1)
        } else {
            0.0
        };
        self.time += dt;
        self.last_reported_ms = reported_ms;
        self.probe = Probe::from_frame(audio);
        self.pll.update(&self.probe, dt);
        self.pulse = audio
            .beat_pulse
            .max(audio.kick_pulse)
            .max(self.pll.pulse())
            .clamp(0.0, 1.0);

        if self.phase != Phase::Playing {
            self.clock.set_playing(false);
            self.update_effects(dt);
            return;
        }

        self.clock.set_playing(playing || self.demo);
        self.clock.advance(dt);
        if !self.demo {
            self.clock.reconcile(reported_ms);
        }
        let now = self.clock.now_ms();

        // Ajusta la rejilla visual contra el mapa de la canción una sola vez.
        if !self.grid_fitted {
            if let Some(map) = song_map {
                self.grid_fitted = true;
                let fitted = BeatGrid::fit(map, self.params.bpm_hint);
                self.grid = fitted;
                if fitted.known() && self.state.stats().total == 0 {
                    if let ChartSource::Imaginary(composer) = &mut self.source {
                        composer.set_grid(fitted);
                        composer.reset(now);
                    }
                }
            }
        }

        // Mejora Imaginary → Real cuando llegan onsets reales del análisis.
        if !self.demo {
            if let Some(map) = song_map {
                if !map.onsets.is_empty() && matches!(self.source, ChartSource::Imaginary(_)) {
                    self.onsets = map.onsets.clone();
                    let mut chart = OnsetChart::build_with_lyrics(
                        &self.onsets,
                        self.lyrics.as_ref(),
                        self.params,
                    );
                    chart.seek(now);
                    self.source = ChartSource::Real(chart);
                    // Conserva score, combo, salud y fiebre de la partida.
                    self.state.reanchor();
                    self.lyrics_bound = true;
                }
            }
        }

        // Duración de respaldo: si el metadata no la trae, usa la del mapa.
        if self.duration_ms == 0 {
            if let Some(map) = song_map {
                if map.duration_ms > 0 {
                    self.duration_ms = map.duration_ms;
                }
            }
        }

        let notes: Vec<Note> = match &mut self.source {
            ChartSource::Real(chart) => chart.advance(now + LOOKAHEAD_MS).to_vec(),
            ChartSource::Imaginary(composer) => composer.advance(now + LOOKAHEAD_MS, song_map),
        };
        self.state.push(&notes);
        self.state.advance(now);
        self.drain_events();
        self.update_effects(dt);
        self.flash = self.state.flash();

        let finished = self.duration_ms > 0 && self.clock.at() >= self.duration_ms as f64;
        let failed = !self.demo
            && self.health_enabled
            && self.state.stats().judged > 0
            && self.state.health() <= f32::EPSILON;
        if finished || failed {
            self.finish();
        }
    }

    /// Devuelve `true` para toda tecla mientras el juego está activo: la app no
    /// debe dejar escapar atajos globales ni autorepetición de controles.
    pub fn input(&mut self, key: KeyEvent) -> bool {
        if !self.is_active() {
            return false;
        }

        // El menú de teclas captura todo mientras está abierto.
        if self.keys_menu.is_some() {
            if key.kind == KeyEventKind::Press {
                self.keys_menu_input(key.code);
            }
            return true;
        }

        // `T` (o `K` fuera de Playing) abre el menú de teclas. Se comprueba
        // ANTES de los carriles para no colliding con `fj`/`dfjk`/`sdfjkl`.
        if key.kind == KeyEventKind::Press {
            let wants_menu = matches!(key.code, KeyCode::Char('t') | KeyCode::Char('T'))
                || (matches!(key.code, KeyCode::Char('k') | KeyCode::Char('K'))
                    && self.phase != Phase::Playing);
            if wants_menu {
                self.open_keys_menu();
                return true;
            }
        }

        if key.kind == KeyEventKind::Release {
            if self.phase == Phase::Playing {
                if let Some(lane) = self.lane_for_key(key.code) {
                    let now = self.clock.now_ms();
                    self.state.release(lane, now);
                    self.drain_events();
                }
            }
            return true;
        }
        if key.kind == KeyEventKind::Repeat {
            // Repeat solo alimenta holds; nunca crea un golpe ni consume una nota.
            if self.phase == Phase::Playing {
                if let Some(lane) = self.lane_for_key(key.code) {
                    let now = self.clock.now_ms();
                    self.state.repeat(lane, now);
                    self.drain_events();
                }
            }
            return true;
        }
        if key.kind != KeyEventKind::Press {
            return true;
        }

        if let Some(lane) = self.lane_for_key(key.code) {
            if self.phase == Phase::Playing {
                let now = self.clock.now_ms();
                let index = (lane as usize).min(LANES.saturating_sub(1));
                let previous = self.last_press.get(index).copied().unwrap_or(NO_PRESS);
                if let Some(slot) = self.last_press.get_mut(index) {
                    *slot = now;
                }
                if now >= previous && now - previous < PRESS_LOCKOUT_MS {
                    // Muchos terminales repiten `Press` en vez de mandar `Repeat`.
                    self.state.repeat(lane, now);
                } else {
                    self.state.press(lane, now);
                }
                self.drain_events();
                self.flash = self.state.flash();
            }
            return true;
        }

        match key.code {
            KeyCode::Char('1') => self.set_difficulty(Difficulty::Chill),
            KeyCode::Char('2') => self.set_difficulty(Difficulty::Normal),
            KeyCode::Char('3') => self.set_difficulty(Difficulty::Hyper),
            KeyCode::Tab => self.cycle_lanes(1),
            KeyCode::BackTab => self.cycle_lanes(-1),
            KeyCode::Char(',') => self.nudge_offset(-10),
            KeyCode::Char('.') => self.nudge_offset(10),
            KeyCode::Char(' ') => match self.phase {
                Phase::Playing => {
                    self.phase = Phase::Paused;
                    self.clock.set_playing(false);
                }
                Phase::Paused => {
                    // Al reanudar se reancla al transporte real y se deja la
                    // gracia inicial del composer; no se juzgan notas viejas.
                    let reported = self.last_reported_ms;
                    self.resume_at(reported as f64);
                }
                Phase::Idle | Phase::Results => {}
            },
            KeyCode::Esc => match self.phase {
                Phase::Playing => {
                    self.phase = Phase::Paused;
                    self.clock.set_playing(false);
                }
                Phase::Paused | Phase::Results => self.close(),
                Phase::Idle => {}
            },
            KeyCode::Char('R' | 'r') => {
                if !self.demo {
                    // La app hace seek de mpv a 0 y reanuda la reproducción.
                    self.restart_request = Some(0);
                }
                self.restart_at(0.0);
            }
            // `V` alterna la barra de vida (hardcore). Está en RESERVED_KEYS,
            // así que nunca collide con un carril asignable.
            KeyCode::Char('V' | 'v') => self.toggle_health(),
            KeyCode::Char('Q' | 'q') => self.close(),
            _ => {}
        }
        true
    }

    pub fn on_seek(&mut self, ms: u64) {
        if self.is_active() {
            self.restart_at(ms as f64);
        }
    }

    pub fn on_track_change(&mut self) {
        if self.is_active() {
            self.demo = false;
            self.duration_ms = 0;
            self.lyrics = None;
            self.lyrics_rev = 0;
            self.lyrics_bound = false;
            self.restart_at(0.0);
        }
    }

    pub fn set_params(&mut self, params: ChartParams) {
        let params = sanitized_params(params);
        let lanes_changed = params.lanes != self.params.lanes;
        self.params = params;
        match &mut self.source {
            ChartSource::Real(chart) => {
                if !self.onsets.is_empty() {
                    let now = self.clock.at();
                    chart.set_params_with_lyrics(params, &self.onsets, self.lyrics.as_ref(), now);
                    self.lyrics_bound = true;
                }
            }
            ChartSource::Imaginary(composer) => composer.set_params(params),
        }
        if lanes_changed && self.is_active() {
            self.state = PlayState::new(params.lanes);
            self.state.set_health_enabled(self.health_enabled);
            self.last_press = [NO_PRESS; LANES];
            self.particles.clear();
            self.popups.clear();
            let now = self.clock.at();
            match &mut self.source {
                ChartSource::Real(chart) => chart.seek(now),
                ChartSource::Imaginary(composer) => composer.reset(now),
            }
        }
        self.best_score = self.best_scores.get(&self.best_key()).copied().unwrap_or(0);
        self.config_revision = self.config_revision.wrapping_add(1);
    }

    pub fn params(&self) -> ChartParams {
        self.params
    }

    pub(crate) fn seed(&self) -> u64 {
        self.seed
    }

    /// Rejilla visual de beats para el render (líneas de fondo y BPM del HUD).
    pub(crate) fn grid(&self) -> BeatGrid {
        self.grid
    }

    pub(crate) fn configure(&mut self, cfg: &GameCfg) {
        self.health_enabled = cfg.health;
        self.state.set_health_enabled(cfg.health);
        self.clock.set_offset_ms(cfg.offset_ms.clamp(-250, 250));
        self.key_maps = key_maps_from_config(cfg);
    }

    pub(crate) fn set_demo(&mut self, demo: bool) {
        self.demo = demo;
        if demo {
            self.duration_ms = 0;
        }
    }

    pub(crate) fn set_duration_ms(&mut self, duration_ms: u64) {
        self.duration_ms = duration_ms;
    }

    pub(crate) fn config_revision(&self) -> u64 {
        self.config_revision
    }

    pub(crate) fn write_config(&self, cfg: &mut GameCfg) {
        cfg.difficulty = self.params.difficulty.config_value().to_string();
        cfg.lanes = self.params.lanes;
        cfg.offset_ms = self.clock.offset_ms();
        cfg.health = self.health_enabled;
        cfg.keys_2l = keys_to_string(&self.key_maps[0], 2);
        cfg.keys_4l = keys_to_string(&self.key_maps[1], 4);
        cfg.keys_6l = keys_to_string(&self.key_maps[2], 6);
    }

    /// Compensación de latencia de audio medida por la app.
    pub fn set_base_offset_ms(&mut self, ms: i32) {
        self.clock.set_base_offset_ms(ms);
    }

    /// Recoge la petición de reinicio del reproductor (seek + reanudar).
    pub fn take_restart_request(&mut self) -> Option<u64> {
        self.restart_request.take()
    }

    /// Barra de vida activa (modo hardcore). Apagada por defecto: fallar no
    /// detiene la canción.
    pub(crate) fn health_enabled(&self) -> bool {
        self.health_enabled
    }

    /// Menú de teclas abierto, si lo hay.
    pub fn keys_menu(&self) -> Option<&KeysMenu> {
        self.keys_menu.as_ref()
    }

    /// Teclas activas para el número de carriles actual.
    pub fn active_lane_keys(&self) -> &[u8] {
        self.lane_keys_for(self.params.lanes)
    }

    /// Teclas para un número de carriles concreto (2, 4 o 6).
    pub fn lane_keys_for(&self, lanes: u8) -> &[u8] {
        let index = match normalize_lanes(lanes) {
            2 => 0,
            4 => 1,
            _ => 2,
        };
        let count = normalize_lanes(lanes) as usize;
        &self.key_maps[index][..count.min(6)]
    }

    fn restart_at(&mut self, ms: f64) {
        let ms = safe_ms(ms);
        self.restart_ms = ms;
        self.clock.reset(ms);
        self.clock.set_playing(self.demo);
        match &mut self.source {
            ChartSource::Real(chart) => chart.seek(ms),
            ChartSource::Imaginary(composer) => composer.reset(ms),
        }
        self.state = PlayState::new(self.params.lanes);
        self.state.set_health_enabled(self.health_enabled);
        self.particles.clear();
        self.popups.clear();
        self.banner = None;
        self.flash = [0.0; LANES];
        self.last_press = [NO_PRESS; LANES];
        self.fever_announced = false;
        self.grid_fitted = false;
        self.last_timing = None;
        self.combo_pulse = 0.0;
        self.reset_hit_feedback();
        self.best_score = self.best_scores.get(&self.best_key()).copied().unwrap_or(0);
        self.phase = Phase::Playing;
    }

    /// Reanuda tras una pausa: reancla reloj y chart al transporte real y
    /// conserva stats, score, combo, health y fever de la partida en curso.
    fn resume_at(&mut self, ms: f64) {
        let ms = safe_ms(ms);
        self.clock.reset(ms);
        self.clock.set_playing(self.demo);
        match &mut self.source {
            ChartSource::Real(chart) => chart.seek(ms),
            ChartSource::Imaginary(composer) => composer.reset(ms),
        }
        self.state.reanchor();
        self.particles.clear();
        self.popups.clear();
        self.banner = None;
        self.flash = [0.0; LANES];
        self.last_press = [NO_PRESS; LANES];
        self.reset_hit_feedback();
        self.phase = Phase::Playing;
    }

    fn finish(&mut self) {
        let score = self.state.stats().score;
        self.best_score = self.best_score.max(score);
        let key = self.best_key();
        self.best_scores.insert(key, self.best_score);
        self.phase = Phase::Results;
        self.clock.set_playing(false);
        self.banner = None;
        // La canción sigue sonando: nunca se pausa mpv al terminar o fallar.
    }

    fn drain_events(&mut self) {
        let events = self.state.events().to_vec();
        self.state.clear_events();
        for event in events {
            let lane = (event.lane as usize).min(LANES.saturating_sub(1));
            let lanes = f32::from(self.params.lanes.max(1));
            let x = (lane as f32 + 0.5) / lanes;
            let tone = (lane % 5) as u8;
            self.popups.push(Popup {
                judgement: event.judgement,
                lane: lane as u8,
                life: POPUP_LIFE,
            });
            self.trigger_hit_feedback(&event);
            if event.judgement.hit() {
                let count = match event.judgement {
                    Judgement::Perfect => 10,
                    Judgement::Great => 7,
                    Judgement::Good => 4,
                    Judgement::Miss | Judgement::Empty => 0,
                };
                if event.fever {
                    self.particles.burst(x, 0.76, count + 5, tone);
                } else {
                    self.particles.spark(x, 0.76, count, tone);
                }
                self.combo_pulse = 1.0;
                self.last_timing = Some((event.offset_ms, TIMING_LIFE));
                if event.combo == 10 || (event.combo > 0 && event.combo % 25 == 0) {
                    self.banner = Some(Banner {
                        text: format!("✦ {} COMBO  ×{}", event.combo, self.state.multiplier()),
                        life: BANNER_LIFE,
                        max_life: BANNER_LIFE,
                        fever: false,
                    });
                }
            }
        }
        if self.popups.len() > 16 {
            let excess = self.popups.len().saturating_sub(16);
            self.popups.drain(0..excess);
        }
        self.flash = self.state.flash();
    }

    fn trigger_hit_feedback(&mut self, event: &Event) {
        match event.judgement {
            Judgement::Perfect => {
                self.shake_dir_x = 0.0;
                self.shake_dir_y = 1.0;
                self.shake_amp = 1.0;
                self.hit_wave = 1.0;
                if event.kind == NoteKind::Chord
                    || event.fever
                    || (event.combo > 0 && event.combo.is_multiple_of(25))
                {
                    self.shake_dir_x = if event.lane.is_multiple_of(2) {
                        -1.0
                    } else {
                        1.0
                    };
                }
                self.shake_phase = 0.0;
            }
            Judgement::Great => {
                self.shake_dir_x = 0.0;
                self.shake_dir_y = 0.7;
                self.shake_amp = 0.65;
                self.hit_wave = 0.65;
                self.shake_phase = 0.0;
            }
            Judgement::Good => {
                self.hit_wave = 0.35;
            }
            Judgement::Miss | Judgement::Empty => {
                self.shake_dir_x = 1.0;
                self.shake_dir_y = 0.0;
                self.shake_amp = 0.9;
                self.hit_wave = 0.0;
                self.shake_phase = 0.0;
            }
        }
    }

    fn reset_hit_feedback(&mut self) {
        self.shake_amp = 0.0;
        self.shake_dir_x = 0.0;
        self.shake_dir_y = 0.0;
        self.shake_phase = 0.0;
        self.hit_wave = 0.0;
    }

    fn rebuild_real_chart(&mut self) {
        if self.onsets.is_empty() || !matches!(self.source, ChartSource::Real(_)) {
            return;
        }
        let now = self.clock.now_ms();
        let mut chart =
            OnsetChart::build_with_lyrics(&self.onsets, self.lyrics.as_ref(), self.params);
        chart.seek(now);
        self.source = ChartSource::Real(chart);
        self.state.reanchor();
        self.lyrics_bound = true;
    }

    fn update_effects(&mut self, dt: f32) {
        self.shake_phase += dt * SHAKE_SPEED;
        self.shake_amp = (self.shake_amp - dt / SHAKE_LIFE).max(0.0);
        self.hit_wave = (self.hit_wave - dt / HIT_WAVE_LIFE).max(0.0);
        if self.shake_amp <= 0.0 {
            self.shake_dir_x = 0.0;
            self.shake_dir_y = 0.0;
        }
        self.particles.step(dt);
        for popup in &mut self.popups {
            popup.life -= dt;
        }
        self.popups.retain(|popup| popup.life > 0.0);
        if let Some(banner) = &mut self.banner {
            banner.life -= dt;
        }
        if self
            .banner
            .as_ref()
            .is_some_and(|banner| banner.life <= 0.0)
        {
            self.banner = None;
        }
        if let Some((_, life)) = &mut self.last_timing {
            *life -= dt;
            if *life <= 0.0 {
                self.last_timing = None;
            }
        }
        self.combo_pulse = (self.combo_pulse - dt * COMBO_PULSE_DECAY).max(0.0);

        let fever = self.phase == Phase::Playing && self.state.fever_active();
        if fever && !self.fever_announced {
            self.banner = Some(Banner {
                text: "✦ FEVER · OVERDRIVE".to_string(),
                life: BANNER_LIFE,
                max_life: BANNER_LIFE,
                fever: true,
            });
        }
        self.fever_announced = fever;
    }

    fn set_difficulty(&mut self, difficulty: Difficulty) {
        let mut params = self.params;
        params.difficulty = difficulty;
        self.set_params(params);
    }

    fn cycle_lanes(&mut self, delta: i32) {
        const OPTIONS: [u8; 3] = [2, 4, 6];
        let current = OPTIONS
            .iter()
            .position(|lanes| *lanes == self.params.lanes)
            .unwrap_or(1) as i32;
        let next = (current + delta).rem_euclid(OPTIONS.len() as i32) as usize;
        let mut params = self.params;
        params.lanes = OPTIONS[next];
        self.set_params(params);
    }

    fn nudge_offset(&mut self, delta: i32) {
        let offset = self
            .clock
            .offset_ms()
            .saturating_add(delta)
            .clamp(-250, 250);
        self.clock.set_offset_ms(offset);
        self.config_revision = self.config_revision.wrapping_add(1);
    }

    /// Alterna la barra de vida (modo hardcore) y lo persiste vía
    /// `config_revision`. Con la vida agotada se muestran los resultados,
    /// pero la música nunca se detiene.
    fn toggle_health(&mut self) {
        self.health_enabled = !self.health_enabled;
        self.state.set_health_enabled(self.health_enabled);
        self.banner = Some(Banner {
            text: if self.health_enabled {
                "✦ VIDA · hardcore".to_string()
            } else {
                "✦ NO-FAIL · la música sigue".to_string()
            },
            life: BANNER_LIFE,
            max_life: BANNER_LIFE,
            fever: false,
        });
        self.config_revision = self.config_revision.wrapping_add(1);
    }

    fn lane_for_key(&self, code: KeyCode) -> Option<u8> {
        let KeyCode::Char(c) = code else {
            return None;
        };
        if !c.is_ascii() {
            return None;
        }
        let c = c.to_ascii_lowercase() as u8;
        self.active_lane_keys()
            .iter()
            .position(|candidate| *candidate == c)
            .map(|index| index as u8)
    }

    fn best_key(&self) -> String {
        format!(
            "{}:{}:{}",
            self.seed,
            self.params.difficulty.config_value(),
            self.params.lanes
        )
    }

    // ---------------------------------------------------------- menú de teclas

    fn open_keys_menu(&mut self) {
        self.keys_menu_was_playing = self.phase == Phase::Playing;
        if self.keys_menu_was_playing {
            self.phase = Phase::Paused;
            self.clock.set_playing(false);
        }
        self.keys_menu = Some(KeysMenu {
            cursor: 0,
            capturing: false,
            edit_lanes: self.params.lanes,
            notice: None,
        });
    }

    fn close_keys_menu(&mut self) {
        self.keys_menu = None;
        self.config_revision = self.config_revision.wrapping_add(1);
        if self.keys_menu_was_playing {
            self.keys_menu_was_playing = false;
            let reported = self.last_reported_ms;
            self.resume_at(reported as f64);
        }
    }

    fn keys_menu_input(&mut self, code: KeyCode) {
        let (capturing, edit_lanes, cursor) = match &self.keys_menu {
            Some(m) => (m.capturing, m.edit_lanes, m.cursor),
            None => return,
        };

        // Mientras se captura una tecla, casi todo va al carril.
        if capturing {
            match code {
                KeyCode::Esc => {
                    if let Some(m) = &mut self.keys_menu {
                        m.capturing = false;
                        m.notice = None;
                    }
                }
                KeyCode::Char(c) if c.is_ascii() && !c.is_ascii_control() => {
                    let lower = c.to_ascii_lowercase() as u8;
                    if RESERVED_KEYS.contains(&lower) {
                        if let Some(m) = &mut self.keys_menu {
                            m.notice = Some(format!("«{}» está reservada", c));
                        }
                        return;
                    }
                    self.assign_key(edit_lanes, cursor, lower);
                    if let Some(m) = &mut self.keys_menu {
                        m.capturing = false;
                    }
                }
                _ => {}
            }
            return;
        }

        match code {
            KeyCode::Esc => self.close_keys_menu(),
            KeyCode::Up | KeyCode::Char('k') => {
                if let Some(m) = &mut self.keys_menu {
                    m.cursor = m.cursor.saturating_sub(1);
                    m.notice = None;
                }
            }
            KeyCode::Down | KeyCode::Char('j') => {
                if let Some(m) = &mut self.keys_menu {
                    let max = usize::from(m.edit_lanes).saturating_sub(1);
                    m.cursor = (m.cursor + 1).min(max);
                    m.notice = None;
                }
            }
            KeyCode::Tab | KeyCode::Left | KeyCode::Right | KeyCode::BackTab => {
                const OPTIONS: [u8; 3] = [2, 4, 6];
                let current = OPTIONS
                    .iter()
                    .position(|lanes| *lanes == edit_lanes)
                    .unwrap_or(1);
                let delta: i32 = match code {
                    KeyCode::Left | KeyCode::BackTab => -1,
                    _ => 1,
                };
                let next = (current as i32 + delta).rem_euclid(OPTIONS.len() as i32) as usize;
                let new_lanes = OPTIONS[next];
                if let Some(m) = &mut self.keys_menu {
                    m.edit_lanes = new_lanes;
                    m.cursor = m.cursor.min(usize::from(new_lanes).saturating_sub(1));
                    m.notice = None;
                }
                // También cambia los carriles activos del juego.
                let mut params = self.params;
                params.lanes = new_lanes;
                self.set_params(params);
            }
            KeyCode::Enter => {
                if let Some(m) = &mut self.keys_menu {
                    m.capturing = true;
                    m.notice = Some(format!("Pulsa una tecla para carril {}", m.cursor + 1));
                }
            }
            KeyCode::Char('r') | KeyCode::Char('R') => {
                let index = match normalize_lanes(edit_lanes) {
                    2 => 0,
                    4 => 1,
                    _ => 2,
                };
                self.key_maps[index] = default_key_maps()[index];
                if let Some(m) = &mut self.keys_menu {
                    m.notice = Some(format!("{}L restaurado", edit_lanes));
                }
                self.config_revision = self.config_revision.wrapping_add(1);
            }
            _ => {}
        }
    }

    /// Asigna `key` al carril `lane` del modo `lanes`. Si otro carril ya la
    /// usa, intercambian las teclas.
    fn assign_key(&mut self, lanes: u8, lane: usize, key: u8) {
        let index = match normalize_lanes(lanes) {
            2 => 0,
            4 => 1,
            _ => 2,
        };
        let count = normalize_lanes(lanes) as usize;
        let lane = lane.min(count.saturating_sub(1));
        let mut swap_notice: Option<String> = None;
        {
            let map = &mut self.key_maps[index];
            // ¿Otro carril ya tiene esta tecla?
            let conflict = map[..count].iter().position(|k| *k == key);
            if let Some(other) = conflict {
                if other != lane {
                    let previous = map[lane];
                    map[other] = previous;
                    swap_notice = Some(format!("intercambiado con carril {}", other + 1));
                }
            }
            map[lane] = key;
        }
        if let Some(notice) = swap_notice {
            if let Some(m) = &mut self.keys_menu {
                m.notice = Some(notice);
            }
        }
        self.config_revision = self.config_revision.wrapping_add(1);
    }
}

/// Huella del documento para detectar una letra nueva o un offset editado
/// sin clonar el texto ni reconstruir el chart en cada tick.
fn lyrics_revision(lyrics: Option<&LyricsDoc>) -> u64 {
    let Some(doc) = lyrics else {
        return 0;
    };
    let mut hasher = DefaultHasher::new();
    doc.synced.hash(&mut hasher);
    doc.instrumental.hash(&mut hasher);
    doc.offset_ms.hash(&mut hasher);
    doc.aligned.hash(&mut hasher);
    doc.captions_timed.hash(&mut hasher);
    doc.lines.len().hash(&mut hasher);
    for line in &doc.lines {
        line.start_ms.hash(&mut hasher);
        line.end_ms.hash(&mut hasher);
        line.text.hash(&mut hasher);
        line.words_exact.hash(&mut hasher);
        line.words.len().hash(&mut hasher);
        for word in &line.words {
            word.start_ms.hash(&mut hasher);
            word.end_ms.hash(&mut hasher);
            word.text.hash(&mut hasher);
            word.optional.hash(&mut hasher);
        }
    }
    hasher.finish()
}

impl Default for Game {
    fn default() -> Self {
        Self::new()
    }
}

/// Mapas de teclas por defecto: `[0]`=2L `fj`, `[1]`=4L `dfjk`, `[2]`=6L `sdfjkl`.
fn default_key_maps() -> [[u8; 6]; 3] {
    [
        [b'f', b'j', 0, 0, 0, 0],
        [b'd', b'f', b'j', b'k', 0, 0],
        [b's', b'd', b'f', b'j', b'k', b'l'],
    ]
}

/// Lee los mapas de teclas de la config, validando longitud y caracteres.
fn key_maps_from_config(cfg: &GameCfg) -> [[u8; 6]; 3] {
    let mut maps = default_key_maps();
    for (index, (text, count)) in [
        (&cfg.keys_2l, 2usize),
        (&cfg.keys_4l, 4usize),
        (&cfg.keys_6l, 6usize),
    ]
    .into_iter()
    .enumerate()
    {
        let bytes: Vec<u8> = text
            .bytes()
            .map(|b| b.to_ascii_lowercase())
            .filter(|b| b.is_ascii_graphic() && !RESERVED_KEYS.contains(b))
            .collect();
        if bytes.len() >= count {
            // Sin duplicados: si los hay, se cae al default del modo.
            let unique: std::collections::HashSet<u8> = bytes[..count].iter().copied().collect();
            if unique.len() == count {
                maps[index][..count].copy_from_slice(&bytes[..count]);
            }
        }
    }
    maps
}

/// Serializa un mapa de teclas a String para la config.
fn keys_to_string(map: &[u8; 6], count: usize) -> String {
    map[..count.min(6)].iter().map(|b| char::from(*b)).collect()
}

pub(crate) fn lane_keys(lanes: u8) -> &'static [u8] {
    match normalize_lanes(lanes) {
        2 => b"fj",
        4 => b"dfjk",
        _ => b"sdfjkl",
    }
}

fn sanitized_params(mut params: ChartParams) -> ChartParams {
    params.lanes = normalize_lanes(params.lanes);
    if !params.bpm_hint.is_finite() || params.bpm_hint <= 0.0 {
        params.bpm_hint = 0.0;
    }
    params
}

fn grid_bpm(hint: f32) -> f32 {
    let mut bpm = if hint.is_finite() && hint > 0.0 {
        hint
    } else {
        BeatGrid::DEFAULT_BPM
    };
    for _ in 0..4 {
        if bpm > 160.0 {
            bpm *= 0.5;
        } else if bpm < 70.0 {
            bpm *= 2.0;
        } else {
            break;
        }
    }
    bpm.clamp(70.0, 160.0)
}

fn safe_ms(ms: f64) -> f64 {
    if ms.is_finite() {
        ms.max(0.0)
    } else {
        0.0
    }
}

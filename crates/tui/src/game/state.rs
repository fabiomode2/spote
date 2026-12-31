//! Estado de una partida: notas vivas, juicios, combo, fiebre y salud.
//!
//! Tres decisiones que hacen que tocar en una terminal no sea hostil:
//!
//! - **Autorepeat.** La terminal manda `Press` repetidos mientras la tecla está
//!   abajo (y `crossterm` casi nunca distingue el `Repeat`). Cualquier `Down` a
//!   menos de `PRESS_LOCKOUT_MS` del anterior es la misma pulsación: se ignora y
//!   no consume la nota siguiente.
//! - **Acordes.** Dos carriles de un acorde pulsados con uno o dos frames de
//!   diferencia son un acorde. El grupo queda abierto `CHORD_GROUP_MS` y sus notas
//!   mandan sobre cualquier otra que ronde por el carril.
//! - **Holds.** Se tocan una vez y se completan solas en `end_ms()`. Soltar antes
//!   no rompe el combo: solo paga menos. Un hold no falla nunca.
//! - **Toques en vacío.** Un carril sin nota dentro de la ventana `Good` ya no
//!   regala un destello: cuenta como `Judgement::Empty`, corta el combo y araña
//!   salud (ver `ghost_tap`). La gracia de `POST_HIT_GRACE_MS`, el cooldown de
//!   `GHOST_COOLDOWN_MS` y los holds vivos evitan que el castigo se dispare por
//!   un dedo que rebota.

use super::note::{normalize_lanes, Event, Judgement, Note, NoteKind, LANES};

/// Ventana de `Perfect`, en ms.
pub const WINDOW_PERFECT_MS: f32 = 45.0;
/// Ventana de `Great`, en ms.
pub const WINDOW_GREAT_MS: f32 = 85.0;
/// Todo lo que caiga aquí dentro se puede tocar.
pub const WINDOW_GOOD_MS: f32 = 125.0;
/// Margen extra antes de dar una nota por perdida.
///
/// Tiene que cubrir la ventana `Good` entera (más un frame): entre el dibujo
/// que late y el `advance()` que entierra la nota hay un `on_key` que puede
/// llegar tarde, y con un margen corto el fallo se cobraría antes que el
/// acierto de una nota que aún se podía tocar.
pub const MISS_GRACE_MS: f64 = WINDOW_GOOD_MS as f64 + 20.0;
/// Dos `Down` del mismo carril más juntos que esto son autorepeat, no dos toques.
pub const PRESS_LOCKOUT_MS: f64 = 45.0;
/// Gracia tras un acierto: el dedo que rebota en la tecla no es spam.
pub const POST_HIT_GRACE_MS: f64 = 80.0;
/// Cooldown entre avisos del mismo carril. Martillear una tecla no paga dos
/// veces el mismo castigo, y así el aviso se ve en pantalla en vez de parpadear.
pub const GHOST_COOLDOWN_MS: f64 = 120.0;
/// Lo que sigue abierto un acorde para admitir sus otros carriles.
pub const CHORD_GROUP_MS: f64 = 90.0;
/// Techo del multiplicador de combo.
pub const MAX_MULTIPLIER: u32 = 8;

/// Combo que hay que llevar para subir el multiplicador.
const COMBO_PER_STEP: u32 = 10;
/// Fiebre que hace falta para encender el overdrive.
const FEVER_ON: f32 = 0.50;
/// Fiebre por debajo de la cual se apaga.
const FEVER_OFF: f32 = 0.20;

/// Calificación final de la partida.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Grade {
    S,
    A,
    B,
    C,
    D,
}

impl Grade {
    pub fn label(self) -> &'static str {
        match self {
            Self::S => "S",
            Self::A => "A",
            Self::B => "B",
            Self::C => "C",
            Self::D => "D",
        }
    }
}

/// Contadores de la partida.
#[derive(Debug, Clone, Copy, Default)]
pub struct Stats {
    pub perfect: u32,
    pub great: u32,
    pub good: u32,
    pub miss: u32,
    pub combo: u32,
    pub max_combo: u32,
    pub score: u64,
    /// Notas ya juzgadas (aciertos más fallos).
    pub judged: u32,
    /// Notas que han pasado por el estado, bien o mal.
    pub total: u32,
    /// Toques en un carril **sin nota** que sí han contado como aviso. No entra
    /// en `judged`: la precisión mide notas del chart, no dedos inquietos.
    pub ghost: u32,
}

impl Stats {
    /// Precisión 0..1 ponderada por ventana. Sin notas juzgadas vale 1.
    pub fn accuracy(&self) -> f32 {
        if self.judged == 0 {
            return 1.0;
        }
        let weighted = self.perfect as f32 + self.great as f32 * 0.7 + self.good as f32 * 0.4;
        (weighted / self.judged as f32).clamp(0.0, 1.0)
    }

    /// Nota final. La `S` exige colar todas: una sola perdida la deja en `A`.
    pub fn grade(&self) -> Grade {
        if self.judged == 0 {
            return Grade::D;
        }
        let accuracy = self.accuracy();
        if accuracy >= 0.96 && self.miss == 0 {
            Grade::S
        } else if accuracy >= 0.90 {
            Grade::A
        } else if accuracy >= 0.80 {
            Grade::B
        } else if accuracy >= 0.66 {
            Grade::C
        } else {
            Grade::D
        }
    }
}

/// Nota en curso (hold). `progress` en 0..1.
#[derive(Debug, Clone, Copy)]
pub struct Holding {
    pub note: Note,
    pub progress: f32,
}

/// Progreso de un hold, 0..1, medido contra el chart.
///
/// Se cuenta desde `note.at_ms` y no desde la pulsación: coger el hold 110 ms
/// tarde ya no regala esos 110, pero tampoco los resta del bonus — llegar a
/// `end_ms()` con el dedo puesto sigue pagando la cola entera. El tramo previo
/// a la pulsación no suma porque el `clamp` lo deja en 0.
fn hold_progress(note: &Note, t_ms: f64) -> f32 {
    let length = f64::from(note.length_ms.max(1.0));
    ((t_ms - note.at_ms) / length).clamp(0.0, 1.0) as f32
}

/// Todo lo que cambia mientras suena la canción.
#[derive(Debug)]
pub struct PlayState {
    lanes: u8,
    notes: Vec<Note>,
    holds: Vec<Holding>,
    events: Vec<Event>,
    stats: Stats,
    fever: f32,
    fever_live: bool,
    flash: [f32; LANES],
    /// Brillo rojo por carril tras un toque en vacío. Separado de `flash` porque
    /// el render los pinta distintos (acierto en el color del carril, aviso en
    /// rojo) y porque uno se limpia al acertar y el otro no.
    error_flash: [f32; LANES],
    health: f32,
    health_enabled: bool,
    /// Último `Down` visto por carril, aceptado o no: la puerta del autorepeat.
    last_press: [f64; LANES],
    /// Último acierto por carril: la gracia del rebote del dedo.
    last_hit: [f64; LANES],
    /// Último aviso por carril: el cooldown del spam.
    last_ghost: [f64; LANES],
    repeats: [u16; LANES],
    /// Último acorde que admitió una pulsación y cuándo, para `CHORD_GROUP_MS`.
    last_chord: u16,
    last_chord_ms: f64,
    last_tick: f64,
}

impl PlayState {
    pub fn new(lanes: u8) -> Self {
        Self {
            lanes: normalize_lanes(lanes),
            notes: Vec::new(),
            holds: Vec::new(),
            events: Vec::new(),
            stats: Stats::default(),
            fever: 0.0,
            fever_live: false,
            flash: [0.0; LANES],
            error_flash: [0.0; LANES],
            health: 1.0,
            health_enabled: true,
            last_press: [f64::NEG_INFINITY; LANES],
            last_hit: [f64::NEG_INFINITY; LANES],
            last_ghost: [f64::NEG_INFINITY; LANES],
            repeats: [0; LANES],
            last_chord: 0,
            last_chord_ms: f64::NEG_INFINITY,
            last_tick: 0.0,
        }
    }

    pub fn lanes(&self) -> u8 {
        self.lanes
    }

    /// Añade las notas nuevas de un compás. Solo se reordena si llegan fuera de
    /// tiempo: el compositor ya las entrega ordenadas.
    pub fn push(&mut self, notes: &[Note]) {
        let before = self.notes.len();
        let lanes = self.lanes;
        self.notes
            .extend(notes.iter().filter(|note| note.lane < lanes).copied());
        if self.notes.len() == before {
            return;
        }
        let added = (self.notes.len() - before) as u32;
        self.stats.total = self.stats.total.saturating_add(added);
        if !self
            .notes
            .windows(2)
            .all(|pair| pair[0].at_ms <= pair[1].at_ms)
        {
            self.notes
                .sort_by(|a, b| a.at_ms.total_cmp(&b.at_ms).then(a.lane.cmp(&b.lane)));
        }
    }

    /// Notas cuyo **inicio** cae en `from_ms..=to_ms`. Búsqueda binaria, sin
    /// alloc: el render la llama cada frame.
    ///
    /// Es una ventana estricta por `at_ms` a propósito: los holds ya pulsados
    /// salen en `holds()`, con su `progress`, y esos son los que hay que pintar
    /// como cola en curso.
    pub fn visible(&self, from_ms: f64, to_ms: f64) -> &[Note] {
        if to_ms < from_ms || self.notes.is_empty() {
            return &self.notes[0..0];
        }
        let start = self.notes.partition_point(|note| note.at_ms < from_ms);
        let end = self
            .notes
            .partition_point(|note| note.at_ms <= to_ms)
            .max(start);
        &self.notes[start..end]
    }

    pub fn holds(&self) -> &[Holding] {
        &self.holds
    }

    pub fn pending(&self) -> usize {
        self.notes.len()
    }

    /// Un frame de partida: decae lo que brilla, avanza los holds y entierra lo
    /// que ya no se puede tocar.
    pub fn advance(&mut self, t_ms: f64) {
        if !t_ms.is_finite() {
            return;
        }
        let dt = if t_ms >= self.last_tick {
            ((t_ms - self.last_tick) / 1000.0).clamp(0.0, 0.1) as f32
        } else {
            0.0
        };
        self.last_tick = t_ms;
        for value in &mut self.flash {
            *value = (*value - dt * 3.2).max(0.0);
        }
        for value in &mut self.error_flash {
            *value = (*value - dt * 3.2).max(0.0);
        }
        let decay = if self.fever_live { 0.05 } else { 0.09 };
        self.fever = (self.fever - dt * decay).clamp(0.0, 1.0);
        self.update_fever();
        self.complete_holds(t_ms);
        self.expire(t_ms);
    }

    /// `true` si la pulsación se ha aceptado como un `Down` nuevo. `false` es
    /// "esto era un autorepeat o un carril que no existe": ni juicio ni consumo.
    pub fn press(&mut self, lane: u8, t_ms: f64) -> bool {
        if lane >= self.lanes || !t_ms.is_finite() {
            return false;
        }
        let index = usize::from(lane);
        // El sello se mueve **siempre**, también cuando la pulsación se
        // rechaza: un autorepeat cada 30 ms contra un lockout de 45 pasaría la
        // mitad de las veces si la puerta se quedara en el último `Down` bueno.
        let too_soon = t_ms - self.last_press[index] < PRESS_LOCKOUT_MS;
        self.last_press[index] = t_ms;
        if too_soon {
            return false;
        }
        self.repeats[index] = 0;

        let Some(position) = self.pick(lane, t_ms) else {
            // Toque en vacío: se acepta (no es autorepeat) pero no juzga nota.
            self.ghost_tap(index, lane, t_ms);
            return true;
        };
        // El destello es del acierto, no del `Down`: pulsar al aire ya no
        // enciende el carril ni parece que "ha pasado algo".
        self.flash[index] = 1.0;
        self.last_hit[index] = t_ms;
        let note = self.notes.remove(position);
        let offset = (t_ms - note.at_ms) as f32;
        let judgement = classify(offset.abs());

        self.stats.judged = self.stats.judged.saturating_add(1);
        match judgement {
            Judgement::Perfect => self.stats.perfect = self.stats.perfect.saturating_add(1),
            Judgement::Great => self.stats.great = self.stats.great.saturating_add(1),
            Judgement::Good => self.stats.good = self.stats.good.saturating_add(1),
            Judgement::Miss | Judgement::Empty => {}
        }
        self.stats.combo = self.stats.combo.saturating_add(1);
        self.stats.max_combo = self.stats.max_combo.max(self.stats.combo);
        let overdrive: u32 = if self.fever_live { 2 } else { 1 };
        let points =
            u64::from(judgement.points()) * u64::from(self.multiplier()) * u64::from(overdrive);
        self.stats.score = self.stats.score.saturating_add(points);

        // La fiebre sube más cuanto más centrado y mucho más con nota dorada.
        let gain = if note.fever {
            0.22
        } else {
            let tightness = (1.0 - offset.abs() / WINDOW_GOOD_MS).max(0.0);
            0.05 + 0.05 * tightness
        };
        self.fever = (self.fever + gain).clamp(0.0, 1.0);
        self.update_fever();
        if self.health_enabled {
            self.health = (self.health + 0.015).clamp(0.0, 1.0);
        }
        if note.group > 0 {
            self.last_chord = note.group;
            self.last_chord_ms = t_ms;
        }
        if note.kind == NoteKind::Hold {
            let progress = hold_progress(&note, t_ms);
            self.holds.push(Holding { note, progress });
        }
        self.events.push(Event {
            note_id: note.id,
            lane,
            at_ms: note.at_ms,
            offset_ms: offset,
            judgement,
            kind: note.kind,
            fever: note.fever,
            combo: self.stats.combo,
        });
        true
    }

    /// Toque en un carril **sin nota**. Castiga solo cuando es spam de verdad.
    ///
    /// Un `Down` al aire es la mitad de las pulsaciones de quien está
    /// aprendiendo: cobrarlo siempre era tan injusto como no cobrarlo nunca (que
    /// era lo que pasaba antes, con destello de acierto incluido). Se dejan
    /// fuera los tres casos en los que no hay spam posible:
    ///
    /// - `POST_HIT_GRACE_MS` desde el último acierto del carril: es el mismo
    ///   dedo rebotando en la tecla con la nota ya cobrada.
    /// - `GHOST_COOLDOWN_MS` desde el último aviso: martillear no multiplica el
    ///   castigo ni borra el aviso de la pantalla antes de que se lea.
    /// - un hold vivo en ese carril: la nota ya está pulsada y la cola sigue
    ///   corriendo; sus repeticiones no son toques al aire.
    fn ghost_tap(&mut self, index: usize, lane: u8, t_ms: f64) {
        if t_ms - self.last_hit[index] < POST_HIT_GRACE_MS
            || t_ms - self.last_ghost[index] < GHOST_COOLDOWN_MS
            || self.holds.iter().any(|holding| holding.note.lane == lane)
        {
            return;
        }
        self.last_ghost[index] = t_ms;
        self.stats.ghost = self.stats.ghost.saturating_add(1);
        self.stats.combo = 0;
        self.fever = (self.fever - 0.08).max(0.0);
        self.update_fever();
        if self.health_enabled {
            self.health = (self.health - 0.025).max(0.0);
        }
        self.error_flash[index] = 1.0;
        // `note_id: u32::MAX` es la marca de "esto no era una nota": el render
        // lo pinta como aviso y nada lo cuenta como juicio del chart.
        self.events.push(Event {
            note_id: u32::MAX,
            lane,
            at_ms: t_ms,
            offset_ms: 0.0,
            judgement: Judgement::Empty,
            kind: NoteKind::Tap,
            fever: false,
            combo: 0,
        });
    }

    /// Autorepeat: no juzga, no consume. Solo mantiene vivo el carril y el hold
    /// que estuviera en curso.
    pub fn repeat(&mut self, lane: u8, t_ms: f64) {
        if lane >= self.lanes {
            return;
        }
        let index = usize::from(lane);
        self.flash[index] = self.flash[index].max(0.5);
        self.repeats[index] = self.repeats[index].saturating_add(1);
        if let Some(holding) = self.holds.iter_mut().find(|h| h.note.lane == lane) {
            let progress = hold_progress(&holding.note, t_ms);
            holding.progress = progress;
        }
    }

    /// Soltar. Nunca falla una nota: el hold se cobra con lo que lleve hecho.
    pub fn release(&mut self, lane: u8, t_ms: f64) {
        if lane >= self.lanes {
            return;
        }
        let index = usize::from(lane);
        self.repeats[index] = 0;
        self.flash[index] = self.flash[index].max(0.35);
        if let Some(position) = self.holds.iter().position(|h| h.note.lane == lane) {
            let holding = self.holds.remove(position);
            let progress = hold_progress(&holding.note, t_ms);
            self.award_hold(&holding.note, progress);
        }
    }

    pub fn events(&self) -> &[Event] {
        &self.events
    }

    pub fn clear_events(&mut self) {
        self.events.clear();
    }

    pub fn stats(&self) -> Stats {
        self.stats
    }

    pub fn combo(&self) -> u32 {
        self.stats.combo
    }

    pub fn multiplier(&self) -> u32 {
        (1 + self.stats.combo / COMBO_PER_STEP).min(MAX_MULTIPLIER)
    }

    pub fn fever(&self) -> f32 {
        self.fever.clamp(0.0, 1.0)
    }

    pub fn fever_active(&self) -> bool {
        self.fever_live
    }

    pub fn flash(&self) -> [f32; LANES] {
        self.flash
    }

    /// Brillo rojo por carril tras un toque en vacío (0..1). `flash` es el pulso
    /// del acierto; esto es el aviso del spam, y se apaga solo en `advance`.
    pub fn error_flash(&self) -> [f32; LANES] {
        self.error_flash
    }

    pub fn health(&self) -> f32 {
        self.health.clamp(0.0, 1.0)
    }

    pub fn set_health_enabled(&mut self, enabled: bool) {
        self.health_enabled = enabled;
        if !enabled {
            self.health = 1.0;
        }
    }

    /// Vuelta a cero sin perder carriles ni la preferencia de salud.
    pub fn clear(&mut self) {
        self.notes.clear();
        self.holds.clear();
        self.events.clear();
        self.stats = Stats::default();
        self.fever = 0.0;
        self.fever_live = false;
        self.flash = [0.0; LANES];
        self.error_flash = [0.0; LANES];
        self.health = 1.0;
        self.last_press = [f64::NEG_INFINITY; LANES];
        self.last_hit = [f64::NEG_INFINITY; LANES];
        self.last_ghost = [f64::NEG_INFINITY; LANES];
        self.repeats = [0; LANES];
        self.last_chord = 0;
        self.last_chord_ms = f64::NEG_INFINITY;
        self.last_tick = 0.0;
    }

    /// Pausa → reanudar **sin perder la partida**.
    ///
    /// Se tiran las notas vivas, los holds en curso y los eventos pendientes
    /// (después de una pausa no puede caer encima lo que se quedó a medias) y
    /// se suelta el sello de los carriles, para que el primer toque al volver
    /// cuente en vez de caer dentro del lockout de antes de pausar. Lo que el
    /// jugador lleva hecho —combo, puntos, salud, fiebre— se queda.
    pub fn reanchor(&mut self) {
        self.notes.clear();
        self.holds.clear();
        self.events.clear();
        self.flash = [0.0; LANES];
        self.error_flash = [0.0; LANES];
        self.last_press = [f64::NEG_INFINITY; LANES];
        // La gracia y el cooldown son del tramo anterior: después de una pausa
        // no puede haber un "acabo de acertar" que no ha pasado.
        self.last_hit = [f64::NEG_INFINITY; LANES];
        self.last_ghost = [f64::NEG_INFINITY; LANES];
        self.repeats = [0; LANES];
        self.last_chord = 0;
        self.last_chord_ms = f64::NEG_INFINITY;
    }

    /// La nota que corresponde a una pulsación en ese carril, si hay alguna
    /// dentro de la ventana `Good`. Un acorde abierto gana siempre.
    fn pick(&self, lane: u8, t_ms: f64) -> Option<usize> {
        let mut best = f64::INFINITY;
        let mut found = None;
        let window = f64::from(WINDOW_GOOD_MS);
        for (index, note) in self.notes.iter().enumerate() {
            if note.lane != lane {
                continue;
            }
            let distance = (note.at_ms - t_ms).abs();
            if distance > window {
                continue;
            }
            let opened = note.group != 0 && self.chord_open(note.group, t_ms);
            let score = if opened { distance - window } else { distance };
            if score < best {
                best = score;
                found = Some(index);
            }
        }
        found
    }

    fn chord_open(&self, group: u16, t_ms: f64) -> bool {
        group == self.last_chord && t_ms - self.last_chord_ms <= CHORD_GROUP_MS
    }

    fn update_fever(&mut self) {
        self.fever_live = if self.fever_live {
            self.fever >= FEVER_OFF
        } else {
            self.fever >= FEVER_ON
        };
    }

    /// Los holds se completan solos: llegar a `end_ms()` cobra el bonus entero.
    fn complete_holds(&mut self, t_ms: f64) {
        if self.holds.is_empty() {
            return;
        }
        let mut finished: Vec<(usize, Note, f32)> = Vec::new();
        for (index, holding) in self.holds.iter_mut().enumerate() {
            holding.progress = hold_progress(&holding.note, t_ms);
            if t_ms >= holding.note.end_ms() {
                finished.push((index, holding.note, holding.progress));
            }
        }
        for (index, note, progress) in finished.into_iter().rev() {
            if index < self.holds.len() {
                self.holds.remove(index);
            }
            self.award_hold(&note, progress);
        }
    }

    /// Bonus de un hold: completo, a medias o suelto muy pronto. Nunca resta.
    fn award_hold(&mut self, note: &Note, progress: f32) {
        let base: u32 = if progress >= 0.99 {
            140
        } else if progress >= 0.6 {
            80
        } else {
            30
        };
        let doubled: u32 = if note.fever { 2 } else { 1 };
        let points = u64::from(base) * u64::from(self.multiplier()) * u64::from(doubled);
        self.stats.score = self.stats.score.saturating_add(points);
        self.fever = (self.fever + 0.05).clamp(0.0, 1.0);
        self.update_fever();
        if self.health_enabled {
            self.health = (self.health + 0.02).clamp(0.0, 1.0);
        }
        let lane = usize::from(note.lane);
        if lane < LANES {
            self.flash[lane] = self.flash[lane].max(0.5);
        }
    }

    /// Todas las notas que ya no se pueden tocar pasan a `Miss`.
    fn expire(&mut self, t_ms: f64) {
        let dead = self
            .notes
            .partition_point(|note| note.at_ms + MISS_GRACE_MS < t_ms);
        if dead == 0 {
            return;
        }
        let missed: Vec<Note> = self.notes.drain(..dead).collect();
        for note in missed {
            self.note_missed(note);
        }
    }

    fn note_missed(&mut self, note: Note) {
        self.stats.miss = self.stats.miss.saturating_add(1);
        self.stats.judged = self.stats.judged.saturating_add(1);
        self.stats.combo = 0;
        self.fever = (self.fever - 0.16).max(0.0);
        self.update_fever();
        if self.health_enabled {
            self.health = (self.health - 0.05).max(0.0);
        }
        let lane = usize::from(note.lane);
        if lane < LANES {
            self.flash[lane] = 0.0;
        }
        self.events.push(Event {
            note_id: note.id,
            lane: note.lane,
            at_ms: note.at_ms,
            offset_ms: MISS_GRACE_MS as f32,
            judgement: Judgement::Miss,
            kind: note.kind,
            fever: note.fever,
            combo: 0,
        });
    }
}

/// Ventana de juicio para un desfase absoluto en ms.
fn classify(offset_ms: f32) -> Judgement {
    if offset_ms <= WINDOW_PERFECT_MS {
        Judgement::Perfect
    } else if offset_ms <= WINDOW_GREAT_MS {
        Judgement::Great
    } else {
        Judgement::Good
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tap(id: u32, lane: u8, at_ms: f64) -> Note {
        Note {
            id,
            lane,
            kind: NoteKind::Tap,
            at_ms,
            length_ms: 0.0,
            fever: false,
            group: 0,
        }
    }

    fn hold(id: u32, lane: u8, at_ms: f64, length_ms: f32) -> Note {
        Note {
            id,
            lane,
            kind: NoteKind::Hold,
            at_ms,
            length_ms,
            fever: false,
            group: 0,
        }
    }

    fn chord(id: u32, lane: u8, at_ms: f64, group: u16) -> Note {
        Note {
            id,
            lane,
            kind: NoteKind::Chord,
            at_ms,
            length_ms: 0.0,
            fever: false,
            group,
        }
    }

    #[test]
    fn press_hits_windows_and_builds_combo() {
        let mut state = PlayState::new(4);
        state.push(&[tap(1, 0, 1000.0)]);
        assert_eq!(state.pending(), 1);
        assert_eq!(state.stats().total, 1);
        assert!(state.press(0, 1008.0), "un Down nuevo se acepta siempre");
        assert_eq!(state.pending(), 0);
        assert_eq!(state.stats().perfect, 1);
        assert_eq!(state.combo(), 1);
        assert_eq!(state.multiplier(), 1);
        assert!(state.stats().score >= 300);
        assert_eq!(state.events().len(), 1);
        assert_eq!(state.events()[0].judgement, Judgement::Perfect);
        assert!((state.events()[0].offset_ms - 8.0).abs() < 0.01);
        // Ventanas: 80 ms tarde es Great, 120 ms tarde es Good.
        state.push(&[tap(2, 0, 3000.0), tap(3, 0, 5000.0)]);
        assert!(state.press(0, 3080.0));
        assert_eq!(state.events()[1].judgement, Judgement::Great);
        assert!(state.press(0, 5120.0));
        assert_eq!(state.events()[2].judgement, Judgement::Good);
        assert_eq!(state.combo(), 3);
        state.clear_events();
        assert!(state.events().is_empty());
    }

    #[test]
    fn press_out_of_window_does_not_consume() {
        let mut state = PlayState::new(4);
        state.push(&[tap(1, 1, 1000.0)]);
        // 200 ms: fuera de la ventana `Good`. El Down se acepta, pero no toca
        // la nota (que sigue esperando).
        assert!(state.press(1, 1200.0));
        assert_eq!(state.pending(), 1);
        assert_eq!(state.stats().judged, 0);
        // Un carril que no existe ni se acepta.
        assert!(!state.press(9, 1200.0));
        assert!(!state.press(1, f64::NAN));
    }

    #[test]
    fn a_late_press_still_reaches_the_note() {
        let mut state = PlayState::new(4);
        state.push(&[tap(1, 0, 1000.0)]);
        // El bucle avanza antes de que llegue la tecla: con un margen de fallo
        // corto la nota se enterraba a los 60 ms y el `on_key` de +110 se
        // encontraba el carril vacío.
        state.advance(1040.0);
        state.advance(1090.0);
        state.advance(1110.0);
        assert_eq!(state.stats().miss, 0, "el margen se ha comido la nota");
        assert_eq!(state.pending(), 1);
        assert!(state.press(0, 1110.0));
        assert_eq!(state.events()[0].judgement, Judgement::Good);
        assert!((state.events()[0].offset_ms - 110.0).abs() < 0.01);
        assert_eq!(state.stats().judged, 1);
        assert_eq!(state.stats().miss, 0);
    }

    #[test]
    fn autorepeat_is_never_a_second_hit() {
        let mut state = PlayState::new(4);
        state.push(&[tap(1, 0, 1000.0), tap(2, 0, 1080.0)]);
        assert!(state.press(0, 1000.0));
        // 30 ms más tarde: la terminal repitiendo la misma tecla.
        assert!(!state.press(0, 1030.0));
        assert_eq!(state.combo(), 1);
        assert_eq!(state.pending(), 1);
        // `repeat` tampoco juzga ni consume.
        state.repeat(0, 1040.0);
        state.repeat(0, 1050.0);
        assert_eq!(state.pending(), 1);
        assert_eq!(state.stats().judged, 1);
        // Soltar y volver a pulsar sí cuenta.
        state.release(0, 1060.0);
        assert!(state.press(0, 1085.0));
        assert_eq!(state.combo(), 2);
    }

    #[test]
    fn autorepeat_never_slips_through_the_lockout() {
        let mut state = PlayState::new(4);
        state.push(&[tap(1, 0, 500.0), tap(2, 0, 620.0), tap(3, 0, 760.0)]);
        assert!(state.press(0, 500.0));
        assert_eq!(state.stats().judged, 1);
        // La terminal repitiendo la misma tecla cada 30 ms durante un segundo:
        // ni una repetición puede pasar por un `Down` nuevo y comerse de rebote
        // la nota siguiente del carril.
        let mut t = 530.0;
        while t <= 1500.0 {
            assert!(!state.press(0, t), "autorepeat aceptado a {t} ms");
            t += 30.0;
        }
        assert_eq!(
            state.stats().judged,
            1,
            "solo cuenta la pulsación de verdad"
        );
        assert_eq!(state.combo(), 1);
        assert_eq!(state.pending(), 2, "las notas siguientes siguen esperando");
    }

    #[test]
    fn holds_complete_by_themselves_and_never_miss() {
        let mut state = PlayState::new(4);
        state.push(&[hold(1, 2, 1000.0, 400.0)]);
        assert!(state.press(2, 1000.0));
        assert_eq!(state.holds().len(), 1);
        assert_eq!(state.combo(), 1);
        let after_press = state.stats().score;
        // Nadie suelta: el hold se cierra solo en `end_ms()`.
        for t in [1050.0, 1100.0, 1300.0] {
            state.advance(t);
            assert_eq!(state.stats().miss, 0);
            assert_eq!(state.holds().len(), 1);
        }
        state.advance(1460.0);
        assert!(state.holds().is_empty());
        assert_eq!(state.stats().miss, 0, "un hold no puede fallar");
        assert_eq!(state.combo(), 1);
        assert!(state.stats().score > after_press, "llegar al final paga");
    }

    #[test]
    fn releasing_early_pays_less_but_never_misses() {
        let mut state = PlayState::new(4);
        state.push(&[hold(1, 3, 1000.0, 1000.0)]);
        assert!(state.press(3, 1000.0));
        let after_press = state.stats().score;
        state.release(3, 1200.0);
        assert!(state.holds().is_empty());
        assert_eq!(state.stats().miss, 0);
        assert_eq!(state.combo(), 1);
        let early = state.stats().score - after_press;
        assert!(early > 0);
        // El mismo hold but llegando al final paga más.
        let mut full = PlayState::new(4);
        full.push(&[hold(1, 3, 1000.0, 1000.0)]);
        assert!(full.press(3, 1000.0));
        let before = full.stats().score;
        full.advance(2100.0);
        assert!(full.stats().score - before > early);
    }

    #[test]
    fn a_late_hold_still_pays_the_full_completion_bonus() {
        let mut state = PlayState::new(4);
        state.push(&[hold(1, 1, 1000.0, 600.0)]);
        // 110 ms tarde: el dedo llega con la cola ya empezada.
        assert!(state.press(1, 1110.0));
        let after_press = state.stats().score;
        state.advance(1300.0);
        assert_eq!(state.holds().len(), 1);
        // Medio hold, medido contra el chart y no contra el dedo.
        assert!((state.holds()[0].progress - 0.5).abs() < 0.001);
        state.advance(1700.0);
        assert!(state.holds().is_empty());
        assert_eq!(state.stats().miss, 0);
        // Llegar a `end_ms()` con el dedo puesto paga la cola entera (140), no
        // el tramo a medias (80).
        assert!(
            state.stats().score - after_press >= 140,
            "bonus recortado a {}",
            state.stats().score - after_press
        );
    }

    #[test]
    fn reanchor_keeps_the_run_but_drops_the_live_notes() {
        let mut state = PlayState::new(4);
        let mut golden = tap(1, 0, 1000.0);
        golden.fever = true;
        state.push(&[golden, tap(2, 1, 5000.0), hold(3, 2, 5100.0, 400.0)]);
        assert!(state.press(0, 1000.0));
        assert!(state.press(2, 5100.0));
        let before = state.stats();
        let fever = state.fever();
        let health = state.health();
        assert!(!state.holds().is_empty());
        assert!(!state.events().is_empty());
        state.reanchor();
        // Nada de lo que estaba vivo sobrevive a la pausa.
        assert_eq!(state.pending(), 0);
        assert!(state.holds().is_empty());
        assert!(state.events().is_empty());
        assert!(state.flash().iter().all(|value| *value < f32::EPSILON));
        // Y la partida del jugador sigue donde estaba.
        assert_eq!(state.stats().score, before.score);
        assert_eq!(state.stats().judged, before.judged);
        assert_eq!(state.stats().total, before.total);
        assert_eq!(state.combo(), before.combo);
        assert!((state.fever() - fever).abs() < f32::EPSILON);
        assert!((state.health() - health).abs() < f32::EPSILON);
        // El sello del carril también se suelta: el primer toque al volver
        // cuenta aunque caiga 30 ms después del último de antes de pausar.
        state.push(&[tap(9, 0, 1030.0)]);
        assert!(state.press(0, 1030.0), "el lockout no se ha limpiado");
    }

    #[test]
    fn expiry_misses_and_breaks_the_combo() {
        let mut state = PlayState::new(4);
        state.push(&[tap(1, 0, 1000.0), tap(2, 1, 2000.0)]);
        assert!(state.press(0, 1000.0));
        assert_eq!(state.combo(), 1);
        // 2000 + el margen de gracia: la segunda ya no se puede tocar.
        state.advance(2000.0 + MISS_GRACE_MS + 5.0);
        assert_eq!(state.stats().miss, 1);
        assert_eq!(state.combo(), 0);
        assert_eq!(state.stats().judged, 2);
        assert!(state.health() < 1.0);
        let last = state.events().last().copied().expect("hay un evento");
        assert_eq!(last.judgement, Judgement::Miss);
        assert_eq!(last.combo, 0);
        // Sin salud activada, fallar no resta nada.
        let mut calm = PlayState::new(4);
        calm.set_health_enabled(false);
        calm.push(&[tap(1, 0, 1000.0)]);
        calm.advance(2000.0);
        assert_eq!(calm.stats().miss, 1);
        assert!((calm.health() - 1.0).abs() < f32::EPSILON);
    }

    #[test]
    fn chord_lanes_join_within_the_group_window() {
        let mut state = PlayState::new(4);
        // Acorde (grupo 7) en el carril 2 a 1000, y una nota suelta del mismo
        // carril a 1060: al pulsar 90 ms tarde, el acorde tiene que ganar.
        state.push(&[
            chord(1, 0, 1000.0, 7),
            chord(2, 2, 1000.0, 7),
            tap(3, 2, 1060.0),
        ]);
        assert!(state.press(0, 1000.0));
        assert!(state.press(2, 1090.0));
        assert_eq!(state.events().len(), 2);
        assert_eq!(state.events()[1].note_id, 2, "tenía que caer el acorde");
        assert!((state.events()[1].offset_ms - 90.0).abs() < 0.01);
        assert_eq!(state.combo(), 2);
        // La nota suelta sigue viva para su propia pulsación.
        assert_eq!(state.pending(), 1);
        assert_eq!(state.stats().miss, 0);
        // Pasado el grupo, ya no hay preferencia: manda la más cercana.
        let mut plain = PlayState::new(4);
        plain.push(&[chord(1, 2, 1000.0, 9), tap(2, 2, 1060.0)]);
        assert!(plain.press(2, 1060.0));
        assert_eq!(plain.events()[0].note_id, 2);
    }

    #[test]
    fn multiplier_caps_and_accuracy_grades() {
        let mut state = PlayState::new(6);
        assert_eq!(state.multiplier(), 1);
        assert_eq!(state.lanes(), 6);
        assert_eq!(PlayState::new(3).lanes(), 4);
        assert_eq!(PlayState::new(1).lanes(), 2);
        for _ in 0..9 {
            state.stats.combo += 1;
        }
        assert_eq!(state.multiplier(), 1);
        state.stats.combo = 10;
        assert_eq!(state.multiplier(), 2);
        state.stats.combo = 70;
        assert_eq!(state.multiplier(), MAX_MULTIPLIER);
        state.stats.combo = 5_000;
        assert_eq!(state.multiplier(), MAX_MULTIPLIER);

        let clean = Stats {
            perfect: 97,
            great: 3,
            judged: 100,
            ..Stats::default()
        };
        assert!((clean.accuracy() - 0.991).abs() < 0.001);
        assert_eq!(clean.grade(), Grade::S);
        let nearly = Stats {
            perfect: 97,
            great: 3,
            miss: 3,
            judged: 100,
            ..Stats::default()
        };
        assert_eq!(nearly.grade(), Grade::A);
        let mid = Stats {
            great: 100,
            judged: 100,
            ..Stats::default()
        };
        assert!((mid.accuracy() - 0.7).abs() < 0.001);
        assert_eq!(mid.grade(), Grade::C);
        let bad = Stats {
            good: 100,
            judged: 100,
            ..Stats::default()
        };
        assert_eq!(bad.grade(), Grade::D);
        assert_eq!(Stats::default().accuracy(), 1.0);
        assert_eq!(Stats::default().grade(), Grade::D);
        assert_eq!(Grade::S.label(), "S");
    }

    #[test]
    fn visible_window_is_tight_and_sorted() {
        let mut state = PlayState::new(4);
        state.push(&[
            tap(1, 0, 0.0),
            tap(2, 1, 100.0),
            tap(3, 2, 200.0),
            tap(4, 3, 300.0),
            tap(5, 0, 400.0),
        ]);
        assert_eq!(state.visible(100.0, 300.0).len(), 3);
        assert_eq!(state.visible(-10.0, 0.0).len(), 1);
        assert!(state.visible(500.0, 600.0).is_empty());
        assert!(state.visible(300.0, 100.0).is_empty());
        // Con el mapa vacío no se rompe nada.
        assert!(PlayState::new(4).visible(0.0, 1000.0).is_empty());
        // Un hold ya pulsado sale por `holds()`, no por la ventana: la ventana
        // es por instante de inicio, sin miradas atrás.
        let mut tail = PlayState::new(4);
        tail.push(&[hold(1, 2, 1500.0, 800.0)]);
        assert_eq!(tail.visible(1400.0, 3000.0).len(), 1);
        assert!(tail.visible(1600.0, 3000.0).is_empty());
        assert!(tail.press(2, 1500.0));
        assert_eq!(tail.holds().len(), 1);
        // Llegan desordenadas y se ordenan solas.
        let mut messy = PlayState::new(4);
        messy.push(&[tap(1, 0, 500.0), tap(2, 0, 100.0), tap(3, 0, 300.0)]);
        let times: Vec<f64> = messy.visible(0.0, 1000.0).iter().map(|n| n.at_ms).collect();
        assert_eq!(times, vec![100.0, 300.0, 500.0]);
    }

    #[test]
    fn fever_lights_on_drops_notes_and_switches_the_score() {
        let mut state = PlayState::new(4);
        let mut golden = tap(1, 0, 1000.0);
        golden.fever = true;
        state.push(&[golden]);
        assert!(!state.fever_active());
        assert!(state.press(0, 1000.0));
        assert!(state.fever() > 0.2, "una dorada llena la fiebre muy rápido");
        // Tres doradas más y el overdrive está encendido.
        for id in 2..6u32 {
            let mut note = tap(id, 1, 1000.0 + f64::from(id) * 400.0);
            note.fever = true;
            state.push(&[note]);
            assert!(state.press(1, 1000.0 + f64::from(id) * 400.0));
        }
        assert!(state.fever_active());
        assert!((state.fever() - 1.0).abs() < 0.001);
        let before = state.stats().score;
        let mut golden2 = tap(20, 2, 6000.0);
        golden2.fever = true;
        state.push(&[golden2]);
        assert!(state.press(2, 6000.0));
        // Con overdrive encendido, la dorada paga el doble que un toque normal.
        assert!(state.stats().score - before >= 600);
        // `clear` deja la partida a cero.
        state.clear();
        assert_eq!(state.combo(), 0);
        assert!(state.fever().abs() < f32::EPSILON);
        assert!(!state.fever_active());
        assert!(state.flash().iter().sum::<f32>().abs() < f32::EPSILON);
        assert!(state.error_flash().iter().sum::<f32>().abs() < f32::EPSILON);
    }

    #[test]
    fn spamming_an_empty_lane_breaks_the_combo_and_drains_health() {
        let mut state = PlayState::new(4);
        state.push(&[tap(1, 0, 1000.0)]);
        assert!(state.press(0, 1000.0));
        assert_eq!(state.combo(), 1);
        let health = state.health();
        assert_eq!(state.stats().ghost, 0);

        // Martilleo del carril 3, que no tiene nada, a 130 ms por toque: fuera
        // de la gracia (80) y del cooldown de aviso (120).
        let mut t = 1_200.0;
        for _ in 0..3 {
            assert!(state.press(3, t), "un Down nuevo se acepta siempre");
            t += 130.0;
        }
        assert_eq!(state.stats().ghost, 3);
        assert_eq!(state.combo(), 0, "el spam tiene que cortar el combo");
        assert!(
            state.health() < health,
            "y doler: {} contra {health}",
            state.health()
        );
        // El aviso se ve donde se pulsó y en ningún otro carril.
        assert!(state.error_flash()[3] > 0.99);
        assert!(state.error_flash()[0] < f32::EPSILON);
        // No ensucia la precisión: no había nota que fallar.
        assert_eq!(state.stats().judged, 1);
        assert_eq!(state.stats().miss, 0);
        let last = state.events().last().copied().expect("hay un evento");
        assert_eq!(last.judgement, Judgement::Empty);
        assert_eq!(last.note_id, u32::MAX);
        assert_eq!(last.combo, 0);
        assert!(!last.judgement.hit());
        assert_eq!(last.judgement.points(), 0);
        // El brillo se apaga solo con el reloj.
        state.advance(t);
        assert!(state.error_flash()[3] < 0.99);
    }

    #[test]
    fn a_fast_double_tap_after_a_hit_is_not_a_ghost() {
        let mut state = PlayState::new(4);
        state.push(&[tap(1, 0, 1000.0)]);
        assert!(state.press(0, 1000.0));
        assert_eq!(state.combo(), 1);
        // 50 ms después: el dedo rebota con la nota ya cobrada.
        assert!(state.press(0, 1050.0));
        assert_eq!(state.stats().ghost, 0, "el rebote del dedo no es spam");
        assert_eq!(state.combo(), 1);
        assert!((state.health() - 1.0).abs() < f32::EPSILON);
        assert_eq!(state.events().len(), 1);
        assert!(state.error_flash().iter().all(|v| *v < f32::EPSILON));

        // El cooldown: dos toques en vacío a 60 ms cuentan como uno.
        let mut spam = PlayState::new(4);
        assert!(spam.press(1, 500.0));
        assert!(spam.press(1, 560.0));
        assert_eq!(spam.stats().ghost, 1, "60 ms < {GHOST_COOLDOWN_MS} ms");

        // Un hold vivo protege su carril: la cola sigue corriendo.
        let mut held = PlayState::new(4);
        held.push(&[hold(1, 2, 1000.0, 800.0)]);
        assert!(held.press(2, 1000.0));
        assert!(held.press(2, 1_500.0));
        assert_eq!(held.stats().ghost, 0, "un hold vivo no es un toque al aire");
        assert_eq!(held.combo(), 1);

        // Sin salud activada el combo se cae igual, pero no resta salud.
        let mut calm = PlayState::new(4);
        calm.set_health_enabled(false);
        assert!(calm.press(0, 400.0));
        assert_eq!(calm.stats().ghost, 1);
        assert!((calm.health() - 1.0).abs() < f32::EPSILON);
    }
}

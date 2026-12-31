//! Vocabulario del juego de ritmo: carriles, notas, juicios y dificultad.
//!
//! Todo lo de aquí es dato puro: ni relojes, ni audio, ni terminal. El resto del
//! juego (`chart`, `state`, `render`) habla con estos tipos y nada más.

/// Carriles que dibuja y juzga el juego en su modo ancho.
pub const LANES: usize = 6;
/// Tope de carriles, en el tipo que usa `Note::lane`.
pub const MAX_LANES: u8 = LANES as u8;

/// Qué hay que hacer con la nota.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NoteKind {
    /// Un toque normal.
    #[default]
    Tap,
    /// Se toca al empezar y **siempre** se completa sola en `end_ms()`: soltar
    /// pronto nunca la falla, solo resta bonus.
    Hold,
    /// Varios carriles del mismo grupo (`group`) que caen a la vez.
    Chord,
    /// Una nota de ráfaga: corta, rápida, de un trino o una cascada.
    Burst,
}

impl NoteKind {
    /// Solo los `Hold` llevan cola que mantener.
    pub fn is_hold(self) -> bool {
        matches!(self, Self::Hold)
    }
}

/// Una nota del chart. Tiempos en milisegundos absolutos de canción.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Note {
    /// Identificador único dentro de la partida; el render lo usa como semilla.
    pub id: u32,
    /// Carril, `0..lanes`.
    pub lane: u8,
    pub kind: NoteKind,
    /// Tiempo absoluto de canción (ms) en que se toca.
    pub at_ms: f64,
    /// Duración de la cola; 0 en `Tap`/`Chord`/`Burst`.
    pub length_ms: f32,
    /// Nota dorada: paga doble de fiebre y desbloquea el overdrive antes.
    pub fever: bool,
    /// Identificador de acorde compartido; 0 si no forma parte de uno.
    pub group: u16,
}

impl Note {
    /// Instante en que la cola termina (igual a `at_ms` si no hay cola).
    pub fn end_ms(&self) -> f64 {
        self.at_ms + f64::from(self.length_ms.max(0.0))
    }
}

/// Cómo ha entrado una pulsación.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Judgement {
    Perfect,
    Great,
    Good,
    Miss,
    /// Toque en un carril **sin nota**: ni acierto ni fallo del chart. Existe
    /// para que la UI pueda castigar el spam (el carril se enciende en rojo y el
    /// combo se cae) sin contarlo como nota perdida, que ensuciaría la
    /// precisión de la partida.
    Empty,
}

impl Judgement {
    /// Puntos base del juicio, antes de combo y fiebre.
    pub fn points(self) -> u32 {
        match self {
            Self::Perfect => 300,
            Self::Great => 200,
            Self::Good => 100,
            Self::Miss | Self::Empty => 0,
        }
    }

    /// `true` solo si había una nota y se ha tocado.
    pub fn hit(self) -> bool {
        matches!(self, Self::Perfect | Self::Great | Self::Good)
    }
}

/// Un juicio ya emitido, con lo necesario para pintar el veredicto y sacar
/// partículas sin volver a tocar el estado.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Event {
    pub note_id: u32,
    pub lane: u8,
    pub at_ms: f64,
    /// `t_ms - at_ms`: negativo = pronto, positivo = tarde.
    pub offset_ms: f32,
    pub judgement: Judgement,
    pub kind: NoteKind,
    pub fever: bool,
    /// Combo resultante **después** de este evento.
    pub combo: u32,
}

/// Dificultad: cuántas notas por compás y con qué subdivisiones.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Difficulty {
    Chill,
    #[default]
    Normal,
    Hyper,
}

impl Difficulty {
    /// De más fácil a más difícil.
    pub const ALL: [Self; 3] = [Self::Chill, Self::Normal, Self::Hyper];

    /// Nombre estable para la UI y el fichero de config.
    pub fn label(self) -> &'static str {
        match self {
            Self::Chill => "chill",
            Self::Normal => "normal",
            Self::Hyper => "hyper",
        }
    }

    /// La siguiente dificultad, dando la vuelta por el final.
    pub fn next(self) -> Self {
        match self {
            Self::Chill => Self::Normal,
            Self::Normal => Self::Hyper,
            Self::Hyper => Self::Chill,
        }
    }

    /// La anterior, dando la vuelta por el principio.
    pub fn prev(self) -> Self {
        match self {
            Self::Chill => Self::Hyper,
            Self::Normal => Self::Chill,
            Self::Hyper => Self::Normal,
        }
    }

    /// Lo que se escribe en `config.toml`.
    pub fn config_value(self) -> &'static str {
        self.label()
    }

    /// Lee la config sin poder fallar: lo que no reconoce cae en `Normal`.
    pub fn from_config(text: &str) -> Self {
        match text.trim().to_ascii_lowercase().as_str() {
            "chill" => Self::Chill,
            "hyper" => Self::Hyper,
            _ => Self::Normal,
        }
    }
}

/// Carriles utilizables: 2 para pantallas estrechas, 4 en el término medio y 6
/// cuando el juego puede respirar. Nunca falla.
pub fn normalize_lanes(n: u8) -> u8 {
    match n {
        0..=2 => 2,
        3..=4 => 4,
        _ => MAX_LANES,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lanes_normalize_never_fails() {
        assert_eq!(normalize_lanes(0), 2);
        assert_eq!(normalize_lanes(2), 2);
        assert_eq!(normalize_lanes(3), 4);
        assert_eq!(normalize_lanes(4), 4);
        assert_eq!(normalize_lanes(5), 6);
        assert_eq!(normalize_lanes(90), 6);
        // El resultado siempre cabe en el array de carriles del render.
        for n in 0..=u8::MAX {
            assert!(
                normalize_lanes(n) <= MAX_LANES,
                "normalize_lanes({n}) se sale de los carriles"
            );
        }
    }

    #[test]
    fn difficulty_cycles_both_ways_and_parses_config() {
        assert_eq!(Difficulty::Normal.next(), Difficulty::Hyper);
        assert_eq!(Difficulty::Hyper.next(), Difficulty::Chill);
        assert_eq!(Difficulty::Chill.prev(), Difficulty::Hyper);
        for d in Difficulty::ALL {
            assert_eq!(d.next().prev(), d);
            assert_eq!(Difficulty::from_config(d.config_value()), d);
        }
        assert_eq!(Difficulty::from_config("  HYPER "), Difficulty::Hyper);
        assert_eq!(Difficulty::from_config("basura"), Difficulty::Normal);
        assert_eq!(Difficulty::default(), Difficulty::Normal);
        assert_eq!(Difficulty::ALL.len(), 3);
    }

    #[test]
    fn note_end_ms_and_judgement_points() {
        let tap = Note {
            id: 7,
            lane: 1,
            kind: NoteKind::Tap,
            at_ms: 1000.0,
            length_ms: 0.0,
            fever: false,
            group: 0,
        };
        assert!((tap.end_ms() - 1000.0).abs() < f64::EPSILON);
        assert!(!tap.kind.is_hold());

        let hold = Note {
            kind: NoteKind::Hold,
            length_ms: 250.0,
            ..tap
        };
        assert!(hold.kind.is_hold());
        assert!((hold.end_ms() - 1250.0).abs() < 0.001);

        assert_eq!(Judgement::Perfect.points(), 300);
        assert_eq!(Judgement::Great.points(), 200);
        assert_eq!(Judgement::Good.points(), 100);
        assert_eq!(Judgement::Miss.points(), 0);
        assert!(Judgement::Perfect.hit() && Judgement::Good.hit());
        assert!(!Judgement::Miss.hit());
        // Un toque en vacío no es un acierto ni paga: es el aviso del spam.
        assert_eq!(Judgement::Empty.points(), 0);
        assert!(!Judgement::Empty.hit());
        assert_eq!(NoteKind::default(), NoteKind::Tap);
    }
}

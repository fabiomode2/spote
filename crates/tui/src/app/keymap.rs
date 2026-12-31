//! Fuente única de leyendas y ayuda. Si una tecla no está aquí, no existe:
//! así la barra inferior no miente.

use super::{App, CenterFocus, Detail, Overlay, Pane, SocialPeopleMode, Tab};

#[derive(Debug, Clone, Copy)]
pub struct Hint {
    pub key: &'static str,
    pub label: &'static str,
}

pub fn help_sections() -> Vec<(&'static str, Vec<(&'static str, &'static str)>)> {
    vec![
        (
            "reproducción",
            vec![
                ("space", "play / pausa"),
                ("n / p", "siguiente / anterior"),
                ("S", "aleatorio on/off"),
                ("o", "bucle: off / todo / una"),
                ("O", "abrir el álbum de la fila"),
                ("u", "bucle de la pista"),
                ("← →", "seek ±5 s (shift ±30 s)"),
                ("↑ ↓", "volumen en ahora; selección en listas"),
                ("J / K", "mover selección siempre"),
                (", .", "offset de letra si estás en la letra"),
                ("m", "silenciar"),
            ],
        ),
        (
            "ahora / letra",
            vec![
                ("c", "portada a todo el centro"),
                ("C / l", "letra a todo el centro"),
                ("clic en frase", "salta a ese momento"),
                ("rueda / ↑↓", "scroll manual de la letra"),
                ("A− A+", "tamaño de la letra (clic)"),
                ("±250 / ±100", "offset de letra (clic)"),
                ("⟲", "volver a la línea actual"),
                ("G", "letras inventadas: captions/ASR on/off"),
                ("⟳", "buscar otra letra y borrar la caché"),
                ("⇧L / ⌕", "búsqueda manual con candidatos y vista previa"),
                ("B", "buscar portada a mano (candidatas con vista previa)"),
                ("M", "siguiente modo de arte"),
                ("P", "menú de paletas de la portada"),
                ("r", "rotación automática del arte"),
                ("F", "portada a pantalla completa"),
                ("i", "zen: solo efectos"),
                (
                    "T / clic ✂",
                    "editor de recorte (a inicio · b fin · c quitar)",
                ),
                ("home", "volver a la letra actual (foco letra)"),
                ("shift/alt/clic-der", "sincronizar la letra con este punto"),
            ],
        ),
        (
            "biblioteca / búsqueda",
            vec![
                ("/", "buscar en la biblioteca (inline)"),
                ("enter", "reproducir / buscar"),
                ("↑ ↓", "mover selección"),
                ("a", "añadir a la cola"),
                ("f", "favorita"),
                ("g", "perfil de artista"),
                ("clic derecho", "acciones / borrar / estado"),
                ("R", "recargar biblioteca"),
                ("X / ⇧clic ×", "quitar de la biblioteca"),
            ],
        ),
        (
            "interfaz",
            vec![
                ("E", "editor de diseño (tamaños y paneles)"),
                ("e", "editor de capas del visualizador"),
                ("v", "siguiente visualización"),
                ("V", "visualización a pantalla completa"),
                ("b", "visualizador de fondo"),
                ("z", "lista compacta / tarjetas"),
                ("t", "seguir el sistema (MPRIS)"),
                ("w", "mini reproductor de escritorio"),
                ("W", "resumen de escucha (Wrapped)"),
                ("A", "pestaña de audio: EQ y nivelación"),
                ("tab", "cambiar de sección"),
                ("ctrl+tab", "cambiar de pestaña/documento"),
                ("ctrl+w", "cerrar pestaña/documento"),
                ("alt+←/→", "atrás / adelante en el historial"),
                ("esc", "atrás"),
                ("q", "salir de spote"),
            ],
        ),
        (
            "listas / salas",
            vec![
                ("N", "crear lista"),
                ("I", "importar lista o álbum de Spotify"),
                ("l", "añadir a lista (en biblioteca)"),
                ("d", "borrar la lista abierta"),
                ("[ / ]", "ciclar filtros y listas"),
                ("n", "crear sala (Tab pública/privada)"),
                ("a", "añadir amigo"),
                ("i", "invitar a la sala (host)"),
                ("x", "expulsar de la sala (host)"),
                ("t", "chat de la sala"),
                ("enter", "unirse a sala"),
                ("L", "salir de la sala"),
                ("s", "refrescar salas, amigos y presencia"),
            ],
        ),
        (
            "ritmo",
            vec![
                ("H", "abrir el juego de ritmo"),
                ("F J / D F J K / S D F J K L", "carriles 2L / 4L / 6L"),
                ("1 / 2 / 3", "dificultad chill / normal / hyper"),
                ("tab", "cambiar número de carriles"),
                (", .", "offset de notas ±10 ms"),
                ("space", "pausa / reanudar"),
                ("R", "reiniciar la partida"),
                ("T", "personalizar teclas"),
                ("esc / Q", "pausar / salir del ritmo"),
            ],
        ),
        (
            "sistema",
            vec![
                ("x", "quitar de la cola"),
                ("y", "copiar letra"),
                ("F2", "harvest"),
                ("?", "esta ayuda"),
                ("q / ctrl-c", "salir"),
            ],
        ),
    ]
}

impl App {
    pub fn hints(&self) -> Vec<Hint> {
        if self.overlay != Overlay::None {
            return match self.overlay {
                Overlay::Context => vec![
                    Hint {
                        key: "↑↓",
                        label: "elegir",
                    },
                    Hint {
                        key: "enter",
                        label: "aplicar",
                    },
                    Hint {
                        key: "supr",
                        label: "borrar",
                    },
                    Hint {
                        key: "esc",
                        label: "cerrar",
                    },
                ],
                Overlay::Layout => vec![
                    Hint {
                        key: "↑↓",
                        label: "elegir",
                    },
                    Hint {
                        key: "←→",
                        label: "tamaño",
                    },
                    Hint {
                        key: "enter",
                        label: "on/off",
                    },
                    Hint {
                        key: "r",
                        label: "reset",
                    },
                    Hint {
                        key: "E",
                        label: "cerrar",
                    },
                ],
                Overlay::Artist => vec![
                    Hint {
                        key: "↑↓",
                        label: "elegir",
                    },
                    Hint {
                        key: "enter",
                        label: "bajar y sonar",
                    },
                    Hint {
                        key: "a",
                        label: "encolar",
                    },
                    Hint {
                        key: "esc",
                        label: "cerrar",
                    },
                ],
                Overlay::Effects => vec![
                    Hint {
                        key: "1-9",
                        label: "capas",
                    },
                    Hint {
                        key: "e",
                        label: "cerrar",
                    },
                ],
                Overlay::Update => vec![
                    Hint {
                        key: "enter",
                        label: "actualizar",
                    },
                    Hint {
                        key: "esc",
                        label: "luego",
                    },
                ],
                Overlay::Trim => vec![
                    Hint {
                        key: "a",
                        label: "marcar inicio",
                    },
                    Hint {
                        key: "b",
                        label: "marcar fin",
                    },
                    Hint {
                        key: "c",
                        label: "quitar",
                    },
                    Hint {
                        key: "esc",
                        label: "cerrar",
                    },
                ],
                Overlay::CreateRoom => vec![
                    Hint {
                        key: "enter",
                        label: "crear",
                    },
                    Hint {
                        key: "tab",
                        label: "pública/privada",
                    },
                    Hint {
                        key: "esc",
                        label: "cancelar",
                    },
                ],
                Overlay::SocialPeople { mode, .. } => vec![
                    Hint {
                        key: "↑↓",
                        label: "elegir",
                    },
                    Hint {
                        key: "enter",
                        label: match mode {
                            SocialPeopleMode::Friend => "añadir",
                            SocialPeopleMode::Invite => "invitar",
                            SocialPeopleMode::Kick => "expulsar",
                        },
                    },
                    Hint {
                        key: "esc",
                        label: "cancelar",
                    },
                ],
                Overlay::Chat => vec![
                    Hint {
                        key: "enter",
                        label: "enviar",
                    },
                    Hint {
                        key: "esc",
                        label: "cerrar",
                    },
                ],
                _ => vec![Hint {
                    key: "esc",
                    label: "cerrar",
                }],
            };
        }
        if let Some(detail) = self.detail {
            return match detail {
                crate::app::Detail::Artist => vec![
                    Hint {
                        key: "↑↓",
                        label: "elegir",
                    },
                    Hint {
                        key: "enter",
                        label: "sonar",
                    },
                    Hint {
                        key: "a",
                        label: "cola",
                    },
                    Hint {
                        key: "[ ]",
                        label: "discografía",
                    },
                    Hint {
                        key: "esc",
                        label: "volver",
                    },
                    Hint {
                        key: "?",
                        label: "ayuda",
                    },
                ],
                crate::app::Detail::Album => vec![
                    Hint {
                        key: "↑↓",
                        label: "elegir",
                    },
                    Hint {
                        key: "enter",
                        label: "sonar",
                    },
                    Hint {
                        key: "a",
                        label: "cola",
                    },
                    Hint {
                        key: "d",
                        label: "bajar",
                    },
                    Hint {
                        key: "s",
                        label: "lista",
                    },
                    Hint {
                        key: "esc",
                        label: "volver",
                    },
                ],
            };
        }
        if self.center_focus == CenterFocus::Lyrics && self.tab == Tab::Now {
            if self.lyrics_search.is_some() {
                return vec![
                    Hint {
                        key: "escribe",
                        label: "consulta",
                    },
                    Hint {
                        key: "enter",
                        label: "buscar / aceptar",
                    },
                    Hint {
                        key: "↑↓",
                        label: "elegir versión",
                    },
                    Hint {
                        key: "PgUp/Dn",
                        label: "preview",
                    },
                    Hint {
                        key: "esc",
                        label: "volver",
                    },
                ];
            }
            return vec![
                Hint {
                    key: "espacio",
                    label: "play",
                },
                Hint {
                    key: ", .",
                    label: "offset ±100 ms",
                },
                Hint {
                    key: "↑↓",
                    label: "scroll letra",
                },
                Hint {
                    key: "+ −",
                    label: "zoom letra",
                },
                Hint {
                    key: "⇧L",
                    label: "buscar letra a mano",
                },
                Hint {
                    key: "G",
                    label: "letras inv.",
                },
                Hint {
                    key: "home",
                    label: "ir a la actual",
                },
                Hint {
                    key: "rueda",
                    label: "scroll letra",
                },
                Hint {
                    key: "clic",
                    label: "salta a la frase",
                },
                Hint {
                    key: "alt/der",
                    label: "sincronizar letra",
                },
                Hint {
                    key: "D",
                    label: "debug letra",
                },
                Hint {
                    key: "esc",
                    label: "volver",
                },
            ];
        }
        // El panel lateral de álbum captura sus teclas aunque la pestaña de
        // debajo sea otra; los atajos se anuncian aquí.
        if self.detail == Some(Detail::Album) {
            return vec![
                Hint {
                    key: "enter",
                    label: "reproducir",
                },
                Hint {
                    key: "↑↓",
                    label: "mover",
                },
                Hint {
                    key: "x",
                    label: "quitar pista",
                },
                Hint {
                    key: "X",
                    label: "quitar disco",
                },
                Hint {
                    key: "s",
                    label: "guardar lista",
                },
                Hint {
                    key: "esc",
                    label: "volver",
                },
            ];
        }
        match self.tab {
            Tab::Now => {
                let mut hints = vec![
                    Hint {
                        key: "espacio",
                        label: "play",
                    },
                    Hint {
                        key: "H",
                        label: "ritmo",
                    },
                    Hint {
                        key: "←→",
                        label: "seek",
                    },
                    Hint {
                        key: "↑↓",
                        label: "volumen",
                    },
                    Hint {
                        key: "a",
                        label: "cola",
                    },
                    Hint {
                        key: "u",
                        label: "bucle",
                    },
                    Hint {
                        key: "c",
                        label: "portada",
                    },
                    Hint {
                        key: "C",
                        label: "letra",
                    },
                    Hint {
                        key: "D",
                        label: "debug letra",
                    },
                    Hint {
                        key: "M",
                        label: "arte",
                    },
                    Hint {
                        key: "B",
                        label: "portada",
                    },
                    Hint {
                        key: "T",
                        label: "recorte",
                    },
                    Hint {
                        key: "E",
                        label: "diseño",
                    },
                ];
                if self.focus == Pane::Transport {
                    hints[2] = Hint {
                        key: "↑↓",
                        label: "volumen · foco",
                    };
                }
                hints.push(Hint {
                    key: "?",
                    label: "ayuda",
                });
                hints
            }
            Tab::Library => vec![
                Hint {
                    key: "espacio",
                    label: "play",
                },
                Hint {
                    key: "↑↓",
                    label: "mover",
                },
                Hint {
                    key: "a",
                    label: "cola",
                },
                Hint {
                    key: "f",
                    label: "favorita",
                },
                Hint {
                    key: "g",
                    label: "artista",
                },
                Hint {
                    key: "clic-der",
                    label: "acciones",
                },
                Hint {
                    key: "X",
                    label: "quitar",
                },
                Hint {
                    key: "supr",
                    label: "menú",
                },
                Hint {
                    key: "M",
                    label: "arte",
                },
                Hint {
                    key: "E",
                    label: "diseño",
                },
                Hint {
                    key: "?",
                    label: "ayuda",
                },
            ],
            Tab::Albums => vec![
                Hint {
                    key: "enter",
                    label: "abrir álbum",
                },
                Hint {
                    key: "↑↓",
                    label: "mover",
                },
                Hint {
                    key: "d",
                    label: "bajar todo",
                },
                Hint {
                    key: "X",
                    label: "quitar disco",
                },
                Hint {
                    key: "s",
                    label: "guardar lista",
                },
                Hint {
                    key: "g",
                    label: "artista",
                },
                Hint {
                    key: "E",
                    label: "diseño",
                },
                Hint {
                    key: "?",
                    label: "ayuda",
                },
            ],
            Tab::Search => vec![
                Hint {
                    key: "escribe",
                    label: "buscar",
                },
                Hint {
                    key: "enter",
                    label: "buscar / bajar",
                },
                Hint {
                    key: "↑↓",
                    label: "mover",
                },
                Hint {
                    key: "a",
                    label: "cola",
                },
                Hint {
                    key: "clic-der",
                    label: "acciones",
                },
                Hint {
                    key: "esc",
                    label: "limpiar",
                },
                Hint {
                    key: "?",
                    label: "ayuda",
                },
            ],
            Tab::Audio => vec![
                Hint {
                    key: "←→",
                    label: "cambiar control",
                },
                Hint {
                    key: "↑↓",
                    label: "ajustar valor",
                },
                Hint {
                    key: "enter",
                    label: "alternar",
                },
                Hint {
                    key: "p",
                    label: "preset",
                },
                Hint {
                    key: "n",
                    label: "nivelar on/off",
                },
                Hint {
                    key: "esc",
                    label: "volver a ahora",
                },
                Hint {
                    key: "?",
                    label: "ayuda",
                },
            ],
            Tab::Room => vec![
                Hint {
                    key: "↑↓",
                    label: "mover",
                },
                Hint {
                    key: "enter",
                    label: "entrar",
                },
                Hint {
                    key: "n",
                    label: "sala",
                },
                Hint {
                    key: "a",
                    label: "amigo",
                },
                Hint {
                    key: "t",
                    label: "chat",
                },
                Hint {
                    key: "L",
                    label: "salir",
                },
                Hint {
                    key: "s",
                    label: "refrescar",
                },
            ],
            Tab::Settings => vec![
                Hint {
                    key: "↑↓",
                    label: "mover",
                },
                Hint {
                    key: "←→",
                    label: "cambiar",
                },
                Hint {
                    key: "enter",
                    label: "alternar",
                },
                Hint {
                    key: "E",
                    label: "diseño",
                },
                Hint {
                    key: "?",
                    label: "ayuda",
                },
            ],
        }
    }
}

#!/usr/bin/env bash
# Instalación y actualización de spote.
#
#   ./scripts/install.sh                  # compila, instala y prepara ASR
#   ./scripts/install.sh --prebuilt       # baja el binario de la última release
#   ./scripts/install.sh --update         # git pull + recompilar + instalar
#   ./scripts/install.sh --no-asr         # sin faster-whisper
#
# No usa sudo ni toca el sistema: binarios en ~/.local/bin y datos en
# ~/.local/share/spote (o $SPOTE_HOME/data). La TUI detecta ese venv sin
# tener que editar el config a mano.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
if [[ -n "${SPOTE_HOME:-}" ]]; then
  DATA_DIR="${SPOTE_DATA_DIR:-$SPOTE_HOME/data}"
else
  DATA_DIR="${SPOTE_DATA_DIR:-${XDG_DATA_HOME:-$HOME/.local/share}/spote}"
fi
BIN_DIR="${SPOTE_BIN_DIR:-$HOME/.local/bin}"
VENV="${SPOTE_VENV:-$DATA_DIR/venv}"
ASR=1
UPDATE=0
WITH_MINI=1
PREBUILT=0
REPO="fabiomode2/spote"

usage() {
  cat <<EOF
uso: scripts/install.sh [opciones]

  --prebuilt            descarga el binario de la última release (sin compilar)
  --update              git pull --ff-only antes de compilar
  --no-asr              no instala faster-whisper
  --no-mini             no compila/instala spote-mini (servidores sin GUI)
  --bin-dir <ruta>      destino de los binarios (defecto: ~/.local/bin)
  --venv <ruta>         venv de Python (defecto: $DATA_DIR/venv)
  -y, --yes             sin preguntas (lo usa el auto-actualizador)
  -h, --help            esta ayuda
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --prebuilt) PREBUILT=1 ;;
    --update) UPDATE=1 ;;
    --no-asr) ASR=0 ;;
    --no-mini) WITH_MINI=0 ;;
    --bin-dir)
      BIN_DIR="${2:?falta la ruta de binarios}"
      shift
      ;;
    --venv)
      VENV="${2:?falta la ruta del venv}"
      shift
      ;;
    -y|--yes) ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "opción desconocida: $1" >&2
      usage >&2
      exit 2
      ;;
  esac
  shift
done

say() { printf '· %s\n' "$*" >&2; }
warn() { printf '! %s\n' "$*" >&2; }

if [[ "$UPDATE" == 1 ]]; then
  if [[ -d "$ROOT/.git" ]]; then
    say "actualizando fuentes"
    if ! git -C "$ROOT" pull --ff-only; then
      warn "git pull falló; ¿tienes cambios locales? se instala lo que hay"
    fi
  else
    warn "esto no es un checkout git; no hay nada que actualizar"
  fi
fi

# Binario de la release: mismo sha256 publicado, sin tocar Rust.
install_prebuilt() {
  local triple version asset url tmp expected actual
  triple="$(uname -m)-unknown-linux-gnu"
  version="${SPOTE_PREBUILT_VERSION:-}"
  if [[ -z "$version" ]]; then
    # Sin API (limita por IP): el redirect de /releases/latest ya dice el tag.
    local tag_url
    tag_url="$(curl -fsS -o /dev/null -w '%{redirect_url}' \
      "https://github.com/$REPO/releases/latest" 2>/dev/null || true)"
    version="${tag_url##*/}"
    version="${version#v}"
  fi
  if [[ -z "$version" ]]; then
    warn "no pude consultar la última release"
    return 1
  fi
  say "descargando spote v$version ($triple)"
  asset="spote-${triple}"
  url="https://github.com/$REPO/releases/latest/download/${asset}"
  tmp="$(mktemp)"
  if ! curl -fsSL --retry 2 --proto '=https' --tlsv1.2 -o "$tmp" "$url"; then
    rm -f "$tmp"
    warn "no hay binario publicado para $triple en v$version"
    return 1
  fi
  # Que el `.sha256` no baje no significa «no hay nada que comprobar»: antes el
  # fallo se confundía con ausencia de hash y se instalaba el binario a ciegas.
  # Sin hash no se instala nada, salvo que se pida explícitamente el riesgo.
  if ! curl -fsSL --retry 2 --proto '=https' --tlsv1.2 -o "$tmp.sha256" "$url.sha256"; then
    if [[ "${SPOTE_SKIP_VERIFY:-0}" != 1 ]]; then
      rm -f "$tmp"
      warn "no pude descargar el sha256 de $asset: no instalo sin verificar"
      warn "para asumir el riesgo: SPOTE_SKIP_VERIFY=1 scripts/install.sh --prebuilt"
      return 1
    fi
    warn "sin sha256 para $asset; instalo sin verificar (SPOTE_SKIP_VERIFY=1)"
  else
    expected="$(tr -d '[:space:]' < "$tmp.sha256")"
    actual="$(sha256sum "$tmp" | awk '{print $1}')"
    rm -f "$tmp.sha256"
    if [[ "$expected" != "$actual" ]]; then
      warn "el sha256 no coincide ($actual != $expected)"
      rm -f "$tmp"
      return 1
    fi
  fi
  install -d "$BIN_DIR"
  install -m 755 "$tmp" "$BIN_DIR/.spote.new"
  mv -f "$BIN_DIR/.spote.new" "$BIN_DIR/spote"
  rm -f "$tmp"
  say "spote v$version instalado desde la release"
  # El servidor social no siempre hace falta: si está publicado, se instala.
  local server="spoted-${triple}"
  if curl -fsSL --retry 1 --proto '=https' --tlsv1.2 -o "$tmp" \
    "https://github.com/$REPO/releases/latest/download/${server}" 2>/dev/null; then
    install -m 755 "$tmp" "$BIN_DIR/.spoted.new"
    mv -f "$BIN_DIR/.spoted.new" "$BIN_DIR/spoted"
    rm -f "$tmp"
  fi
  return 0
}

PREBUILT_OK=0
if [[ "$PREBUILT" == 1 ]]; then
  if install_prebuilt; then
    PREBUILT_OK=1
    if [[ "$WITH_MINI" == 1 ]]; then
      warn "con --prebuilt no se compila spote-mini: sigue como estaba"
    fi
  else
    warn "sin binario precompilado; compilo desde el código"
  fi
fi

MINI_BUILT=0
if [[ "$PREBUILT_OK" == 0 ]]; then
  command -v cargo >/dev/null || {
    echo "falta cargo. Instala Rust: https://rustup.rs" >&2
    exit 1
  }
  for tool in mpv ffmpeg yt-dlp; do
    command -v "$tool" >/dev/null || warn "falta $tool en el PATH (la app funcionará a medias)"
  done

  say "compilando spote (release)"
  (cd "$ROOT" && cargo build --release --locked -p spote-tui -p spote-server)
  if [[ "$WITH_MINI" == 1 ]]; then
    say "compilando spote-mini (release)"
    if (cd "$ROOT" && cargo build --release --locked -p spote-mini); then
      MINI_BUILT=1
    else
      warn "spote-mini no compiló (¿faltan libs gráficas?); instala solo la TUI con --no-mini"
    fi
  fi

  install -d "$BIN_DIR"
  say "instalando binarios en $BIN_DIR"
  # Se escribe a un temporal y se renombra: reemplazar el binario en marcha con
  # install directo puede fallar con «text file busy».
  install -m 755 "$ROOT/target/release/spote" "$BIN_DIR/.spote.new"
  mv -f "$BIN_DIR/.spote.new" "$BIN_DIR/spote"
  if [[ "$MINI_BUILT" == 1 && -x "$ROOT/target/release/spote-mini" ]]; then
    install -m 755 "$ROOT/target/release/spote-mini" "$BIN_DIR/.spote-mini.new"
    mv -f "$BIN_DIR/.spote-mini.new" "$BIN_DIR/spote-mini"
  fi
  if [[ -x "$ROOT/target/release/spoted" ]]; then
    install -m 755 "$ROOT/target/release/spoted" "$BIN_DIR/.spoted.new"
    mv -f "$BIN_DIR/.spoted.new" "$BIN_DIR/spoted"
  fi
fi

install -d "$DATA_DIR/scripts"
install -m 755 "$ROOT/scripts/asr_words.py" "$DATA_DIR/scripts/asr_words.py"
# Restos de la versión con puente a lyricbar.
rm -f "$DATA_DIR/scripts/lyricbar_bridge.py"

if [[ "$ASR" == 1 ]]; then
  command -v python3 >/dev/null || {
    echo "falta python3 para el ASR" >&2
    exit 1
  }
  if [[ ! -x "$VENV/bin/python" ]]; then
    say "creando venv de Python en $VENV"
    python3 -m venv "$VENV"
  fi
  "$VENV/bin/python" -m pip install --quiet --upgrade pip >/dev/null
  if ! "$VENV/bin/python" -c 'import faster_whisper' 2>/dev/null; then
    say "instalando faster-whisper (puede tardar)"
    "$VENV/bin/python" -m pip install --quiet faster-whisper
  fi
fi

case ":$PATH:" in
  *":$BIN_DIR:"*) ;;
  *) warn "añade $BIN_DIR al PATH para lanzar «spote» desde cualquier sitio" ;;
esac

if [[ "$PREBUILT_OK" == 1 ]]; then
  say "listo · lanza: spote"
  say "las siguientes actualizaciones se descargan desde la TUI (sin compilar)"
elif [[ "$WITH_MINI" == 1 && "$MINI_BUILT" == 0 ]]; then
  say "listo (sin mini) · lanza: spote"
  warn "spote-mini no se instaló; usa --no-mini si no tienes libs gráficas"
else
  say "listo · lanza: spote"
fi
say "letras: LRCLIB + lrcmux + Genius + captions de YouTube"
[[ "$ASR" == 1 ]] && say "timings: ASR local con faster-whisper"

//! Comprobación de versión contra GitHub y actualización del binario.
//!
//! Hay dos caminos según cómo se compiló el binario:
//!
//! - **Release** (el workflow de GitHub compila con `SPOTE_VERSION`): se mira
//!   cuál es la última release publicada y, si es más nueva, se descarga el
//!   binario ya compilado y se sustituye el que está corriendo. No se compila
//!   nada: la actualización son unos segundos de descarga.
//! - **Checkout local** (`scripts/install.sh` sin `--prebuilt`): el binario no
//!   lleva versión de release, así que se compara el sha de `main` y se delega
//!   en `scripts/install.sh --update`, que hace `git pull` y recompila.
//!
//! Para saber la última versión no se usa la API de GitHub (limita por IP y a
//! veces contesta 5xx): basta con mirar a dónde redirige
//! `github.com/<repo>/releases/latest`, que es `…/releases/tag/vX.Y.Z`. Los
//! binarios cuelgan de `…/releases/download/vX.Y.Z/<nombre>` y llevan un
//! `.sha256` al lado.
//!
//! La comprobación es opcional y silenciosa: sin red, sin git o sin script, la
//! app arranca igual. `SPOTE_NO_UPDATE_CHECK=1` la apaga.

use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

pub const LOCAL_SHA: &str = env!("SPOTE_GIT_SHA");
/// Versión de la release con la que se compiló el binario. `None` en las
/// compilaciones desde el checkout.
pub const RELEASE_VERSION: Option<&str> = option_env!("SPOTE_VERSION");
const REPO: &str = "fabiomode2/spote";
/// Triple que publica el workflow de releases (`tui-release.yml`).
const TARGET: &str = "x86_64-unknown-linux-gnu";

#[derive(Debug, Clone)]
pub struct UpdateInfo {
    /// Lo que se enseña como «en github»: `v0.5.7` o el sha corto.
    pub latest: String,
    /// Binario precompilado de la release para esta plataforma. `None` en un
    /// checkout local: hay que compilar.
    pub asset: Option<ReleaseAsset>,
}

#[derive(Debug, Clone)]
pub struct ReleaseAsset {
    pub name: String,
    pub url: String,
}

impl UpdateInfo {
    /// La actualización se resuelve bajando un binario (rápido) en vez de
    /// compilar.
    pub fn is_download(&self) -> bool {
        self.asset.is_some()
    }
}

/// Etiqueta de la versión instalada, para el aviso.
pub fn local_label() -> String {
    match RELEASE_VERSION {
        Some(version) => format!("v{version}"),
        None if LOCAL_SHA.is_empty() => "local".to_string(),
        None => LOCAL_SHA.to_string(),
    }
}

/// Lanza la comprobación en un hilo y devuelve el receptor para el `tick`.
pub fn spawn_check() -> Option<Receiver<Option<UpdateInfo>>> {
    if std::env::var_os("SPOTE_NO_UPDATE_CHECK").is_some() || LOCAL_SHA.is_empty() {
        return None;
    }
    // Desde `cargo run` no se avisa: el binario es de desarrollo y aceptar la
    // actualización lo sustituiría por el de la release.
    if cfg!(debug_assertions) {
        return None;
    }
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("spote-update-check".into())
        .spawn(move || {
            let _ = tx.send(check());
        })
        .ok()?;
    Some(rx)
}

fn check() -> Option<UpdateInfo> {
    match RELEASE_VERSION {
        // Binario publicado: manda la última release. Sin red no se avisa.
        Some(local) => {
            let version = latest_version()?;
            if !version_newer(&version, local) {
                return None;
            }
            Some(UpdateInfo {
                latest: format!("v{version}"),
                asset: Some(asset_for()),
            })
        }
        // Checkout local: el sha de `main` dice si hay algo nuevo que compilar.
        None => {
            let latest = git_remote_sha().or_else(atom_feed_sha)?;
            if latest.starts_with(LOCAL_SHA) {
                return None;
            }
            Some(UpdateInfo {
                latest,
                asset: None,
            })
        }
    }
}

/// Última release publicada, leída del redirect de `/releases/latest`
/// (`…/releases/tag/vX.Y.Z`). Sin API: no hay límite de peticiones.
fn latest_version() -> Option<String> {
    let client = reqwest::blocking::Client::builder()
        .user_agent(concat!("spote/", env!("CARGO_PKG_VERSION")))
        .timeout(Duration::from_secs(10))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .ok()?;
    let response = client
        .get(format!("https://github.com/{REPO}/releases/latest"))
        .send()
        .ok()?;
    let location = response.headers().get("location")?.to_str().ok()?;
    parse_release_tag(location)
}

/// `https://github.com/o/r/releases/tag/v0.5.7` → `0.5.7`. Devuelve `None` si
/// el redirect no apunta a un tag (repo sin releases, `…/releases` a secas).
fn parse_release_tag(location: &str) -> Option<String> {
    let tag = location.trim_end_matches('/').rsplit('/').next()?;
    if !location.contains("/releases/tag/") {
        return None;
    }
    let version = tag.trim_start_matches('v');
    parse_version(version)?;
    Some(version.to_string())
}

/// URL del binario en la última release. El nombre no lleva versión, así que
/// `releases/latest/download/<nombre>` apunta siempre al último publicado.
fn asset_for() -> ReleaseAsset {
    let name = format!("spote-{TARGET}");
    ReleaseAsset {
        url: format!("https://github.com/{REPO}/releases/latest/download/{name}"),
        name,
    }
}

/// `git ls-remote` no pasa por la API y ya está git en cualquier máquina que
/// compile spote.
fn git_remote_sha() -> Option<String> {
    let output = Command::new("git")
        .env("GIT_TERMINAL_PROMPT", "0")
        .args([
            "-c",
            "credential.helper=",
            "ls-remote",
            &format!("https://github.com/{REPO}.git"),
            "refs/heads/main",
        ])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let sha = text.split_whitespace().next()?;
    valid_sha(sha)
}

/// Sin git: el feed Atom público de commits, sin token ni límite de API.
fn atom_feed_sha() -> Option<String> {
    let client = http_client()?;
    let text = client
        .get(format!("https://github.com/{REPO}/commits/main.atom"))
        .send()
        .ok()?
        .error_for_status()
        .ok()?
        .text()
        .ok()?;
    let marker = "Grit::Commit/";
    let start = text.find(marker)? + marker.len();
    let sha = text.get(start..start + 40)?;
    valid_sha(sha)
}

fn valid_sha(sha: &str) -> Option<String> {
    (sha.len() == 40 && sha.chars().all(|char| char.is_ascii_hexdigit()))
        .then(|| sha.to_string())
}

fn http_client() -> Option<reqwest::blocking::Client> {
    reqwest::blocking::Client::builder()
        .user_agent(concat!("spote/", env!("CARGO_PKG_VERSION")))
        .timeout(Duration::from_secs(10))
        .build()
        .ok()
}

/// ¿La release es más nueva que la instalada? Las pre-releases no se ofrecen a
/// una instalación estable.
fn version_newer(remote: &str, local: &str) -> bool {
    if remote.contains('-') {
        return false;
    }
    match (parse_version(remote), parse_version(local)) {
        (Some(remote), Some(local)) => remote > local,
        _ => false,
    }
}

fn parse_version(text: &str) -> Option<(u64, u64, u64)> {
    let core = text.trim().trim_start_matches('v');
    let core = core.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next().unwrap_or("0").parse().ok()?;
    let patch = parts.next().unwrap_or("0").parse().ok()?;
    Some((major, minor, patch))
}

/// Actualiza spote. Con binario precompilado se descarga y se sustituye el
/// ejecutable; sin él, se lanza `scripts/install.sh --update` en segundo plano.
pub fn spawn_update(info: Option<UpdateInfo>) -> Option<Receiver<bool>> {
    let asset = info.and_then(|info| info.asset);
    let log = spote_core::config::cache_dir().join("update.log");
    if asset.is_none() {
        let script = std::path::Path::new(env!("SPOTE_REPO_DIR")).join("scripts/install.sh");
        if !script.is_file() {
            return None;
        }
    }
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("spote-update".into())
        .spawn(move || {
            let _ = std::fs::create_dir_all(log.parent().unwrap_or(std::path::Path::new("/tmp")));
            let result = match asset {
                Some(asset) => install_asset(&asset, &log),
                None => run_script(&log),
            };
            let _ = tx.send(result);
        })
        .ok()?;
    Some(rx)
}

/// Descarga el binario de la release y lo deja en el sitio del ejecutable
/// actual. Se escribe a un temporal en la misma carpeta y se renombra: así el
/// binario viejo sigue vivo hasta que el proceso termina.
fn install_asset(asset: &ReleaseAsset, log: &std::path::Path) -> bool {
    match download_asset(asset) {
        Ok(()) => {
            let _ = std::fs::write(
                log,
                format!("spote: instalado {} desde la release\n", asset.name),
            );
            true
        }
        Err(err) => {
            let _ = std::fs::write(log, format!("spote: {err}\n"));
            false
        }
    }
}

fn download_asset(asset: &ReleaseAsset) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|err| format!("no sé dónde estoy: {err}"))?;
    let dir = exe
        .parent()
        .ok_or_else(|| "el ejecutable no está en una carpeta".to_string())?;
    let tmp = dir.join(format!(".spote-nuevo-{}", std::process::id()));
    let client = reqwest::blocking::Client::builder()
        .user_agent(concat!("spote/", env!("CARGO_PKG_VERSION")))
        .timeout(Duration::from_secs(180))
        .build()
        .map_err(|err| format!("sin cliente HTTP: {err}"))?;
    let mut response = client
        .get(&asset.url)
        .send()
        .and_then(|response| response.error_for_status())
        .map_err(|err| format!("falló la descarga de {}: {err}", asset.name))?;

    let write = (|| -> std::io::Result<()> {
        let mut file = std::fs::File::create(&tmp)?;
        std::io::copy(&mut response, &mut file)?;
        file.flush()?;
        Ok(())
    })();
    if let Err(err) = write {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("no pude escribir {}: {err}", tmp.display()));
    }

    // El sha256 va al lado del binario en la release; si no está (release
    // antigua) se instala igual: viene por HTTPS del propio repo.
    if let Some(expected) = fetch_digest(&client, &format!("{}.sha256", asset.url)) {
        let actual = sha256_file(&tmp)?;
        if !actual.eq_ignore_ascii_case(&expected) {
            let _ = std::fs::remove_file(&tmp);
            return Err(format!(
                "el binario no coincide con el sha256 publicado ({actual} != {expected})"
            ));
        }
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755))
            .map_err(|err| format!("no pude dar permisos a {}: {err}", tmp.display()))?;
    }

    std::fs::rename(&tmp, &exe).map_err(|err| {
        let _ = std::fs::remove_file(&tmp);
        format!(
            "no pude sustituir {}: {err} (¿instalado en una ruta de solo lectura?)",
            exe.display()
        )
    })
}

fn fetch_digest(client: &reqwest::blocking::Client, url: &str) -> Option<String> {
    let text = client.get(url).send().ok()?.error_for_status().ok()?.text().ok()?;
    let digest = text.split_whitespace().next()?.trim().to_lowercase();
    (digest.len() == 64 && digest.chars().all(|char| char.is_ascii_hexdigit())).then_some(digest)
}

fn sha256_file(path: &std::path::Path) -> Result<String, String> {
    use sha2::{Digest, Sha256};
    let mut file =
        std::fs::File::open(path).map_err(|err| format!("no pude leer el binario: {err}"))?;
    let mut hasher = Sha256::new();
    std::io::copy(&mut file, &mut hasher).map_err(|err| format!("no pude leer el binario: {err}"))?;
    Ok(format!("{:x}", hasher.finalize()))
}

/// Camino de siempre: `scripts/install.sh --update --yes` (git pull + recompilar).
fn run_script(log: &std::path::Path) -> bool {
    let script = std::path::Path::new(env!("SPOTE_REPO_DIR")).join("scripts/install.sh");
    let mut command = Command::new("bash");
    command.arg(&script).arg("--update").arg("--yes");
    match std::fs::File::create(log) {
        Ok(file) => {
            let errors = file.try_clone().ok();
            command.stdout(Stdio::from(file));
            if let Some(errors) = errors {
                command.stderr(Stdio::from(errors));
            }
            command
                .status()
                .map(|status| status.success())
                .unwrap_or(false)
        }
        Err(_) => command
            .status()
            .map(|status| status.success())
            .unwrap_or(false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_numerically() {
        assert!(version_newer("0.5.10", "0.5.9"));
        assert!(version_newer("0.6.0", "0.5.99"));
        assert!(version_newer("1.0.0", "0.99.99"));
        assert!(version_newer("v0.5.7", "0.5.6"));
        assert!(!version_newer("0.5.6", "0.5.6"));
        assert!(!version_newer("0.5.5", "0.5.6"));
        // Las pre-releases no se cuelan en una instalación estable.
        assert!(!version_newer("0.6.0-rc1", "0.5.6"));
        // Basura: no se ofrece nada.
        assert!(!version_newer("release", "0.5.6"));
    }

    #[test]
    fn release_tag_comes_from_the_redirect() {
        assert_eq!(
            parse_release_tag("https://github.com/fabiomode2/spote/releases/tag/v0.5.7"),
            Some("0.5.7".to_string())
        );
        assert_eq!(
            parse_release_tag("https://github.com/o/r/releases/tag/v1.2.3/"),
            Some("1.2.3".to_string())
        );
        // Sin releases, GitHub manda a la lista: no hay versión que ofrecer.
        assert_eq!(parse_release_tag("https://github.com/o/r/releases"), None);
        assert_eq!(parse_release_tag("https://github.com/o/r/releases/tag/nightly"), None);
    }

    #[test]
    fn asset_url_points_to_this_platform() {
        let asset = asset_for();
        assert_eq!(asset.name, format!("spote-{TARGET}"));
        assert_eq!(
            asset.url,
            format!("https://github.com/fabiomode2/spote/releases/latest/download/spote-{TARGET}")
        );
    }

    #[test]
    fn release_binaries_report_their_version() {
        // En tests no hay `SPOTE_VERSION`: la etiqueta cae al sha.
        let label = local_label();
        assert!(
            label == "local" || label.len() == LOCAL_SHA.len(),
            "etiqueta inesperada: {label}"
        );
    }
}

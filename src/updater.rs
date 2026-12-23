//! Actualizaciones de Rustify desde GitHub Releases.
//!
//! Mira la última «release» de https://github.com/Juanfranfp/Rustify; si su versión es mayor
//! que la instalada, descarga `RustifyInstalador.exe` y lo ejecuta en silencio
//! (el instalador cierra Rustify, copia los archivos y lo vuelve a abrir).

use serde_json::Value;
use std::io::Read;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const REPO_URL: &str = "https://github.com/Juanfranfp/Rustify";
const API: &str = "https://api.github.com/repos/Juanfranfp/Rustify/releases/latest";
#[cfg(not(target_os = "linux"))]
const ASSET: &str = "RustifyInstalador.exe";
#[cfg(target_os = "linux")]
const ASSET: &str = "Rustify-x86_64.AppImage";

/// Argumento con el que se reabre Rustify tras actualizarse (Linux): espera a que se cierre la anterior.
#[cfg(target_os = "linux")]
pub const AFTER_UPDATE: &str = "--tras-actualizar";

#[derive(Clone, Debug, PartialEq)]
pub struct Info {
    pub version: String,
    pub url: String,
    pub notes: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    Idle,
    Checking,
    UpToDate,
    Available(Info),
    Downloading(Info),
    Error(String),
}

enum Msg {
    Checked(Result<Option<Info>, String>, bool),
    Downloaded(Result<PathBuf, String>),
}

pub struct Updater {
    pub state: State,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
}

/// «1.3.0» → [1,3,0]; ignora una «v» inicial y sufijos como «-beta».
fn parse_version(v: &str) -> Vec<u64> {
    v.trim()
        .trim_start_matches(['v', 'V'])
        .split(['.', '-', '+'])
        .map_while(|p| p.parse::<u64>().ok())
        .collect()
}

pub fn is_newer(remote: &str, local: &str) -> bool {
    let (mut a, mut b) = (parse_version(remote), parse_version(local));
    if a.is_empty() {
        return false;
    }
    let n = a.len().max(b.len());
    a.resize(n, 0);
    b.resize(n, 0);
    a > b
}

/// Solo se descarga desde GitHub (https). Con la variable de pruebas se salta la comprobación.
fn url_allowed(url: &str) -> bool {
    if std::env::var("RUSTIFY_UPDATE_URL").is_ok() {
        return true;
    }
    let Some(rest) = url.strip_prefix("https://") else { return false };
    let host = rest.split('/').next().unwrap_or("").to_ascii_lowercase();
    host == "github.com" || host.ends_with(".githubusercontent.com")
}

/// Interpreta la respuesta de la API de GitHub.
pub fn parse_release(v: &Value, local: &str) -> Result<Option<Info>, String> {
    let tag = v["tag_name"].as_str().ok_or("Respuesta de GitHub sin versión")?;
    if !is_newer(tag, local) {
        return Ok(None);
    }
    let url = v["assets"]
        .as_array()
        .and_then(|a| a.iter().find(|x| x["name"].as_str() == Some(ASSET)))
        .and_then(|x| x["browser_download_url"].as_str())
        .ok_or("La versión nueva no trae instalador")?
        .to_string();
    if !url_allowed(&url) {
        return Err("Dirección de descarga no permitida".into());
    }
    Ok(Some(Info {
        version: tag.trim_start_matches(['v', 'V']).to_string(),
        url,
        notes: v["body"].as_str().unwrap_or("").trim().to_string(),
    }))
}

fn http_get(url: &str) -> Result<ureq::http::Response<ureq::Body>, String> {
    ureq::get(url)
        .header("User-Agent", "Rustify-updater (https://github.com/Juanfranfp/Rustify)")
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| e.to_string())
}

fn check_now() -> Result<Option<Info>, String> {
    let api = std::env::var("RUSTIFY_UPDATE_URL").unwrap_or_else(|_| API.to_string());
    let mut resp = http_get(&api)?;
    let text = resp.body_mut().read_to_string().map_err(|e| e.to_string())?;
    let v: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    parse_release(&v, VERSION)
}

fn download(info: &Info) -> Result<PathBuf, String> {
    if !url_allowed(&info.url) {
        return Err("Dirección de descarga no permitida".into());
    }
    #[cfg(not(target_os = "linux"))]
    let (path, part) = {
        let dir = std::env::temp_dir().join("Rustify-update");
        let _ = std::fs::create_dir_all(&dir);
        (dir.join(ASSET), dir.join("descarga.part"))
    };
    // En Linux se sustituye el propio AppImage: se descarga a su lado para cambiarlo de golpe
    #[cfg(target_os = "linux")]
    let (path, part) = {
        let path = crate::linux::appimage().ok_or("esta copia no es el AppImage; descarga la versión nueva desde GitHub")?;
        let part = path.with_extension("descarga");
        (path, part)
    };
    let resp = http_get(&info.url)?;
    let mut reader = resp.into_body().into_reader();
    let mut file = std::fs::File::create(&part).map_err(|e| e.to_string())?;
    let n = std::io::copy(&mut reader, &mut file).map_err(|e| e.to_string())?;
    drop(file);
    // Un instalador real pesa decenas de MB y empieza por «MZ» (ejecutable de Windows) o «\x7fELF» (Linux).
    const MAGIC: &[u8] = if cfg!(target_os = "linux") { b"\x7fELF" } else { b"MZ" };
    let mut head = [0u8; MAGIC.len()];
    let ok = std::fs::File::open(&part).and_then(|mut f| f.read_exact(&mut head)).is_ok() && head == MAGIC;
    let min = if std::env::var("RUSTIFY_UPDATE_URL").is_ok() { 1 } else { 5_000_000 };
    if !ok || n < min {
        let _ = std::fs::remove_file(&part);
        return Err("La descarga está incompleta o dañada".into());
    }
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&part, std::fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())?;
    }
    #[cfg(not(target_os = "linux"))]
    let _ = std::fs::remove_file(&path);
    std::fs::rename(&part, &path).map_err(|e| e.to_string())?;
    Ok(path)
}

/// Lanza el instalador en silencio, desacoplado de Rustify.
fn launch(path: &PathBuf) -> Result<(), String> {
    let mut c = std::process::Command::new(path);
    #[cfg(not(target_os = "linux"))]
    c.arg("/S");
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::process::CommandExt;
        // Como el instalador de Windows: la versión nueva vuelve a probar todo desde cero
        if let Some(d) = dirs::config_dir().map(|d| d.join("Rustify")) {
            let _ = std::fs::remove_file(d.join("desactivado.txt"));
            let _ = std::fs::remove_file(d.join("modo_grafico.txt"));
        }
        c.arg(AFTER_UPDATE).process_group(0).stdin(std::process::Stdio::null());
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0000_0008 | 0x0000_0200); // DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP
    }
    c.spawn().map(|_| ()).map_err(|e| format!("No se pudo abrir el instalador ({e})"))
}

impl Updater {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        Self { state: State::Idle, tx, rx }
    }

    /// `silent`: comprobación automática; si falla no molesta al usuario.
    pub fn check(&mut self, ctx: &eframe::egui::Context, silent: bool) {
        if matches!(self.state, State::Checking | State::Downloading(_)) {
            return;
        }
        self.state = State::Checking;
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(Msg::Checked(check_now(), silent));
            ctx.request_repaint();
        });
    }

    pub fn install(&mut self, ctx: &eframe::egui::Context) {
        let State::Available(info) = self.state.clone() else { return };
        self.state = State::Downloading(info.clone());
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(Msg::Downloaded(download(&info)));
            ctx.request_repaint();
        });
    }

    pub fn available(&self) -> Option<&Info> {
        match &self.state {
            State::Available(i) | State::Downloading(i) => Some(i),
            _ => None,
        }
    }

    /// Procesa mensajes de los hilos. Devuelve true si hay que cerrar Rustify
    /// porque el instalador ya se ha lanzado.
    pub fn poll(&mut self) -> bool {
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::Checked(r, silent) => {
                    self.state = match r {
                        Ok(Some(i)) => State::Available(i),
                        Ok(None) => State::UpToDate,
                        Err(e) => {
                            crate::log::log(&format!("Actualizaciones: {e}"));
                            if silent { State::Idle } else { State::Error(e) }
                        }
                    }
                }
                Msg::Downloaded(Ok(path)) => match launch(&path) {
                    Ok(()) => return true,
                    Err(e) => self.state = State::Error(e),
                },
                Msg::Downloaded(Err(e)) => {
                    crate::log::log(&format!("Descarga de actualización: {e}"));
                    self.state = State::Error(e);
                }
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn version_order() {
        assert!(is_newer("v1.3.1", "1.3.0"));
        assert!(is_newer("1.10.0", "1.9.9"));
        assert!(is_newer("2.0", "1.9.9"));
        assert!(!is_newer("1.3.0", "1.3.0"));
        assert!(!is_newer("v1.2.9", "1.3.0"));
        assert!(!is_newer("basura", "1.3.0"));
    }

    #[test]
    fn release_parsing() {
        let rel = json!({"tag_name":"v1.4.0","body":"Novedades","assets":[
            {"name":"otro.zip","browser_download_url":"https://github.com/x/otro.zip"},
            {"name":ASSET,"browser_download_url":"https://github.com/Juanfranfp/Rustify/releases/download/v1.4.0/RustifyInstalador.exe"}]});
        let i = parse_release(&rel, "1.3.0").unwrap().unwrap();
        assert_eq!(i.version, "1.4.0");
        assert!(i.url.ends_with("RustifyInstalador.exe"));
        assert_eq!(parse_release(&rel, "1.4.0").unwrap(), None);
        let sin = json!({"tag_name":"v1.4.0","assets":[]});
        assert!(parse_release(&sin, "1.3.0").is_err());
        let mala = json!({"tag_name":"v1.4.0","assets":[{"name":ASSET,"browser_download_url":"https://evil.example/RustifyInstalador.exe"}]});
        assert!(parse_release(&mala, "1.3.0").is_err());
        let http = json!({"tag_name":"v1.4.0","assets":[{"name":ASSET,"browser_download_url":"http://github.com/RustifyInstalador.exe"}]});
        assert!(parse_release(&http, "1.3.0").is_err());
    }
}

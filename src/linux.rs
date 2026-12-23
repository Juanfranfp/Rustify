//! Lo que en Linux se hace de otra forma que en Windows: bandeja, teclas multimedia (MPRIS),
//! esconder y mostrar la ventana, instancia única, inicio con la sesión y menú de aplicaciones.
//! Todo en Rust puro (sin GTK ni libdbus) y, si algo no existe en el escritorio, la app sigue sin ello.

use crate::engine::{Cmd, Shared};
use crate::log;
use eframe::egui;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

// ---------------- Rutas y procesos ----------------

fn config_dir() -> Option<PathBuf> {
    let d = dirs::config_dir()?.join("Rustify");
    let _ = std::fs::create_dir_all(&d);
    Some(d)
}

/// Carpeta privada del usuario para sockets y bloqueos (nunca /tmp, que es de todos).
pub fn runtime_dir() -> PathBuf {
    dirs::runtime_dir().filter(|d| d.is_dir()).or_else(config_dir).unwrap_or_else(|| PathBuf::from("."))
}

/// El proceso hijo recibe `signal` si el hilo que lo lanzó muere, aunque sea con «kill -9».
pub fn die_with_parent(c: &mut Command, signal: libc::c_int) {
    // SAFETY: prctl es seguro entre fork y exec y no toca memoria del proceso.
    unsafe {
        c.pre_exec(move || {
            libc::prctl(libc::PR_SET_PDEATHSIG, signal as libc::c_ulong);
            Ok(())
        });
    }
}

/// Ruta que hay que abrir para lanzar Rustify: el AppImage si lo es, o el ejecutable.
fn launch_path() -> Option<PathBuf> {
    appimage().or_else(|| std::env::current_exe().ok())
}

/// Ruta del AppImage en marcha, si Rustify se abrió desde uno.
pub fn appimage() -> Option<PathBuf> {
    // La variable se hereda: si la puso otro AppImage (p. ej. la terminal), no es la nuestra
    let mount = PathBuf::from(std::env::var_os("APPDIR")?);
    if !std::env::current_exe().ok()?.starts_with(mount.canonicalize().ok()?) {
        return None;
    }
    std::env::var_os("APPIMAGE").map(PathBuf::from).filter(|p| p.is_file())
}

/// Wayland no deja a una app esconderse, volver a mostrarse ni quedarse encima de las demás
/// (bandeja y mini-reproductor). Con XWayland sí, así que se usa si está disponible.
pub fn prefer_x11(c: &mut Command) {
    let has_x = std::env::var_os("DISPLAY").is_some_and(|d| !d.is_empty());
    if has_x && std::env::var_os("RUSTIFY_WAYLAND").is_none() {
        c.env_remove("WAYLAND_DISPLAY").env_remove("WAYLAND_SOCKET");
    }
}

// ---------------- Instancia única ----------------

fn show_socket() -> PathBuf {
    runtime_dir().join("rustify-ventana.sock")
}

/// Pide a la Rustify abierta que enseñe su ventana. Devuelve true si ha contestado.
fn ask_to_show() -> bool {
    let Ok(mut s) = UnixStream::connect(show_socket()) else { return false };
    let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
    let mut answer = [0u8; 2];
    s.write_all(b"mostrar\n").is_ok() && s.read_exact(&mut answer).is_ok() && &answer == b"ok"
}

/// `wait`: tras una actualización, la anterior aún se está cerrando y hay que esperarla.
pub fn single_instance(wait: bool) -> bool {
    let path = runtime_dir().join("rustify.lock");
    let Ok(file) = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(path) else { return true };
    for intento in 0..16 {
        match file.try_lock() {
            Ok(()) => {
                // El bloqueo dura mientras viva el proceso vigilante.
                std::mem::forget(file);
                return true;
            }
            Err(std::fs::TryLockError::Error(_)) => return true, // sistema de archivos sin bloqueos
            Err(std::fs::TryLockError::WouldBlock) => {}
        }
        if (!wait || intento >= 8) && ask_to_show() {
            log::log("Ya había otra Rustify abierta: se muestra su ventana");
            return false;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    log::log("Ya había otra Rustify abierta, pero no contesta");
    false
}

/// Atiende a las siguientes copias que se abran: enseña la ventana de esta.
pub fn listen_show_requests(window: Option<usize>, ctx: egui::Context) {
    let p = show_socket();
    let _ = std::fs::remove_file(&p);
    let Ok(l) = UnixListener::bind(&p) else { return };
    let _ = std::thread::Builder::new().name("instancia".into()).spawn(move || {
        for mut s in l.incoming().flatten() {
            let _ = s.set_read_timeout(Some(Duration::from_secs(1)));
            let mut b = [0u8; 8];
            if s.read_exact(&mut b).is_ok() && &b == b"mostrar\n" {
                show_window(window, &ctx);
                let _ = s.write_all(b"ok");
            }
        }
    });
}

// ---------------- Ventana ----------------

type XResult = Result<(), Box<dyn std::error::Error>>;

fn x_show(win: u32) -> XResult {
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{ClientMessageEvent, ConnectionExt, EventMask};
    let (c, screen) = x11rb::connect(None)?;
    let root = c.setup().roots[screen].root;
    let active = c.intern_atom(false, b"_NET_ACTIVE_WINDOW")?.reply()?.atom;
    c.map_window(win)?;
    // origen 2 = petición directa del usuario (bandeja), para que el gestor le dé el foco
    let ev = ClientMessageEvent::new(32, win, active, [2u32, 0, 0, 0, 0]);
    c.send_event(false, root, EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY, ev)?;
    c.flush()?;
    c.get_input_focus()?.reply()?; // espera a que el servidor lo haya procesado
    Ok(())
}

fn x_hide(win: u32) -> XResult {
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{ConnectionExt, EventMask, UnmapNotifyEvent, UNMAP_NOTIFY_EVENT};
    let (c, screen) = x11rb::connect(None)?;
    let root = c.setup().roots[screen].root;
    c.unmap_window(win)?;
    // ICCCM 4.1.4: avisar al gestor de ventanas de que se retira
    let ev = UnmapNotifyEvent { response_type: UNMAP_NOTIFY_EVENT, sequence: 0, event: root, window: win, from_configure: false };
    c.send_event(false, root, EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY, ev)?;
    c.flush()?;
    c.get_input_focus()?.reply()?;
    Ok(())
}

/// La ventana está escondida: no hace falta dibujarla.
static HIDDEN: AtomicBool = AtomicBool::new(false);

pub fn hidden() -> bool {
    HIDDEN.load(Ordering::Relaxed)
}

pub fn show_window(window: Option<usize>, ctx: &egui::Context) {
    HIDDEN.store(false, Ordering::Relaxed);
    match window {
        Some(w) => {
            if let Err(e) = x_show(w as u32) {
                log::log(&format!("No se pudo mostrar la ventana: {e}"));
            }
        }
        // Wayland puro: solo se puede pedir atención
        None => ctx.send_viewport_cmd(egui::ViewportCommand::Focus),
    }
    ctx.request_repaint();
}

pub fn hide_window(window: Option<usize>) {
    if let Some(w) = window {
        match x_hide(w as u32) {
            Ok(()) => HIDDEN.store(true, Ordering::Relaxed),
            Err(e) => log::log(&format!("No se pudo esconder la ventana: {e}")),
        }
    }
}

// ---------------- Bandeja (StatusNotifierItem) ----------------

pub struct TrayMenu {
    tx: Sender<Cmd>,
    window: Option<usize>,
    ctx: egui::Context,
    icon: Vec<ksni::Icon>,
}

pub type Tray = ksni::blocking::Handle<TrayMenu>;

impl ksni::Tray for TrayMenu {
    fn id(&self) -> String {
        "rustify".into()
    }
    fn title(&self) -> String {
        "Rustify".into()
    }
    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        self.icon.clone()
    }
    fn activate(&mut self, _x: i32, _y: i32) {
        show_window(self.window, &self.ctx);
    }
    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use ksni::menu::StandardItem;
        let cmd = |label: &str, make: fn() -> Cmd| -> ksni::MenuItem<Self> {
            StandardItem {
                label: label.into(),
                activate: Box::new(move |t: &mut Self| {
                    let _ = t.tx.send(make());
                }),
                ..Default::default()
            }
            .into()
        };
        vec![
            StandardItem {
                label: "Mostrar Rustify".into(),
                activate: Box::new(|t: &mut Self| show_window(t.window, &t.ctx)),
                ..Default::default()
            }
            .into(),
            ksni::MenuItem::Separator,
            cmd("Reproducir / Pausa", || Cmd::TogglePause),
            cmd("Siguiente", || Cmd::Next),
            cmd("Anterior", || Cmd::Prev),
            ksni::MenuItem::Separator,
            cmd("Salir", || Cmd::Quit),
        ]
    }
}

/// None si el escritorio no tiene bandeja (p. ej. GNOME sin la extensión AppIndicator).
/// `at_login`: al iniciar sesión el panel puede tardar en estar listo, así que se le espera.
pub fn start_tray(tx: Sender<Cmd>, window: Option<usize>, ctx: egui::Context, rgba: Vec<u8>, at_login: bool) -> Option<Tray> {
    use ksni::blocking::TrayMethods;
    // La bandeja quiere ARGB en orden de red
    let data = rgba.as_chunks::<4>().0.iter().flat_map(|&[r, g, b, a]| [a, r, g, b]).collect();
    let tray = TrayMenu { tx, window, ctx, icon: vec![ksni::Icon { width: 32, height: 32, data }] };
    match tray.assume_sni_available(at_login).spawn() {
        Ok(h) => Some(h),
        Err(e) => {
            log::log(&format!("Este escritorio no tiene bandeja ({e}): al cerrar la ventana, Rustify se cierra"));
            None
        }
    }
}

// ---------------- Teclas y controles multimedia (MPRIS) ----------------

const MPRIS_PATH: &str = "/org/mpris/MediaPlayer2";

struct MprisApp {
    tx: Mutex<Sender<Cmd>>,
    window: Arc<OnceLock<(Option<usize>, egui::Context)>>,
}

#[zbus::interface(name = "org.mpris.MediaPlayer2")]
impl MprisApp {
    fn raise(&self) {
        if let Some((w, ctx)) = self.window.get() {
            show_window(*w, ctx);
        }
    }
    fn quit(&self) {
        if let Ok(tx) = self.tx.lock() {
            let _ = tx.send(Cmd::Quit);
        }
    }
    #[zbus(property)]
    fn can_quit(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn can_raise(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn has_track_list(&self) -> bool {
        false
    }
    #[zbus(property)]
    fn identity(&self) -> &str {
        "Rustify"
    }
    #[zbus(property)]
    fn desktop_entry(&self) -> &str {
        "rustify"
    }
    #[zbus(property)]
    fn supported_uri_schemes(&self) -> Vec<String> {
        vec![]
    }
    #[zbus(property)]
    fn supported_mime_types(&self) -> Vec<String> {
        vec![]
    }
}

struct MprisPlayer {
    tx: Mutex<Sender<Cmd>>,
    shared: Arc<Mutex<Shared>>,
}

fn track_path(id: &str) -> zbus::zvariant::OwnedObjectPath {
    // los ids de YouTube llevan «-», que D-Bus no admite en una ruta
    let hex: String = id.bytes().map(|b| format!("{b:02x}")).collect();
    zbus::zvariant::ObjectPath::try_from(format!("/com/juanfran/rustify/pista/{hex}")).expect("ruta válida").into()
}

impl MprisPlayer {
    fn state(&self) -> Shared {
        self.shared.lock().map(|s| s.clone()).unwrap_or_default()
    }
    fn send(&self, c: Cmd) {
        if let Ok(tx) = self.tx.lock() {
            let _ = tx.send(c);
        }
    }
    fn seek_to(&self, st: &Shared, secs: f64) {
        if st.duration > 0.0 {
            self.send(Cmd::Seek(secs.clamp(0.0, (st.duration - 0.5).max(0.0))));
        }
    }
}

#[zbus::interface(name = "org.mpris.MediaPlayer2.Player")]
impl MprisPlayer {
    fn next(&self) {
        self.send(Cmd::Next);
    }
    fn previous(&self) {
        self.send(Cmd::Prev);
    }
    fn play_pause(&self) {
        self.send(Cmd::TogglePause);
    }
    // «Play» y «Pause» no son interruptores: repetirlos no debe cambiar nada
    fn play(&self) {
        if self.state().paused {
            self.send(Cmd::TogglePause);
        }
    }
    fn pause(&self) {
        let s = self.state();
        if s.current.is_some() && !s.paused {
            self.send(Cmd::TogglePause);
        }
    }
    fn stop(&self) {
        self.pause();
    }
    fn seek(&self, offset: i64) {
        let s = self.state();
        self.seek_to(&s, s.time + offset as f64 / 1e6);
    }
    fn set_position(&self, track: zbus::zvariant::ObjectPath<'_>, position: i64) {
        let s = self.state();
        let same = s.current.as_ref().is_some_and(|t| track_path(&t.id).as_str() == track.as_str());
        let p = position as f64 / 1e6;
        if same && p >= 0.0 && p <= s.duration {
            self.seek_to(&s, p);
        }
    }
    fn open_uri(&self, _uri: &str) {}

    #[zbus(signal)]
    async fn seeked(e: &zbus::object_server::SignalEmitter<'_>, position: i64) -> zbus::Result<()>;

    #[zbus(property)]
    fn playback_status(&self) -> &str {
        status(&self.state())
    }
    #[zbus(property)]
    fn metadata(&self) -> HashMap<String, zbus::zvariant::OwnedValue> {
        use zbus::zvariant::Value;
        let s = self.state();
        let mut m = HashMap::new();
        let mut put = |k: &str, v: Value<'_>| {
            if let Ok(v) = v.try_to_owned() {
                m.insert(k.to_string(), v);
            }
        };
        if let Some(t) = &s.current {
            put("mpris:trackid", Value::from(track_path(&t.id)));
            put("xesam:title", Value::from(t.title.as_str()));
            put("xesam:artist", Value::from(vec![t.artist.as_str()]));
            put("xesam:url", Value::from(t.url()));
            put("mpris:artUrl", Value::from(crate::integrations::cover_url(&t.id)));
            if s.duration > 0.0 {
                put("mpris:length", Value::from((s.duration * 1e6) as i64));
            }
        }
        m
    }
    #[zbus(property(emits_changed_signal = "false"))]
    fn position(&self) -> i64 {
        (self.state().time.max(0.0) * 1e6) as i64
    }
    #[zbus(property)]
    fn volume(&self) -> f64 {
        self.state().volume / 100.0
    }
    #[zbus(property)]
    fn rate(&self) -> f64 {
        self.state().speed
    }
    #[zbus(property)]
    fn minimum_rate(&self) -> f64 {
        0.5
    }
    #[zbus(property)]
    fn maximum_rate(&self) -> f64 {
        2.0
    }
    #[zbus(property)]
    fn can_go_next(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn can_go_previous(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn can_play(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn can_pause(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn can_seek(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn can_control(&self) -> bool {
        true
    }
}

fn status(s: &Shared) -> &'static str {
    match &s.current {
        None => "Stopped",
        Some(_) if s.paused => "Paused",
        Some(_) => "Playing",
    }
}

/// Controles multimedia del escritorio: teclas, auriculares, panel de GNOME y KDE.
pub struct Mpris {
    conn: zbus::blocking::Connection,
    window: Arc<OnceLock<(Option<usize>, egui::Context)>>,
    /// Lo último anunciado: (pista, duración), estado, volumen, velocidad
    shown: Option<(Option<String>, i64, &'static str, i64, i64)>,
    last_pos: f64,
    last_at: std::time::Instant,
}

impl Mpris {
    /// None si no hay D-Bus de sesión.
    pub fn new(shared: Arc<Mutex<Shared>>, tx: Sender<Cmd>) -> Option<Self> {
        let window = Arc::new(OnceLock::new());
        let build = || -> zbus::Result<zbus::blocking::Connection> {
            zbus::blocking::connection::Builder::session()?
                .serve_at(MPRIS_PATH, MprisApp { tx: Mutex::new(tx.clone()), window: window.clone() })?
                .serve_at(MPRIS_PATH, MprisPlayer { tx: Mutex::new(tx.clone()), shared })?
                .name("org.mpris.MediaPlayer2.rustify")?
                .build()
        };
        match build() {
            Ok(conn) => Some(Self { conn, window, shown: None, last_pos: 0.0, last_at: std::time::Instant::now() }),
            Err(e) => {
                log::log(&format!("Sin controles multimedia: {e}"));
                None
            }
        }
    }

    pub fn set_window(&self, window: Option<usize>, ctx: egui::Context) {
        let _ = self.window.set((window, ctx));
    }

    /// Avisa al escritorio solo de lo que ha cambiado.
    pub fn update(&mut self, s: &Shared) {
        let now = (s.current.as_ref().map(|t| t.id.clone()), s.duration as i64, status(s), s.volume.round() as i64, (s.speed * 100.0) as i64);
        let expected = if self.shown.as_ref().is_some_and(|o| o.2 == "Playing") {
            self.last_pos + self.last_at.elapsed().as_secs_f64() * s.speed
        } else {
            self.last_pos
        };
        let same_track = self.shown.as_ref().is_some_and(|o| o.0 == now.0);
        let jumped = same_track && !s.loading && (s.time - expected).abs() > 2.0;
        self.last_pos = s.time;
        self.last_at = std::time::Instant::now();
        if self.shown.as_ref() == Some(&now) && !jumped {
            return;
        }
        let Ok(r) = self.conn.object_server().interface::<_, MprisPlayer>(MPRIS_PATH) else { return };
        let e = r.signal_emitter();
        let old = self.shown.replace(now.clone());
        let old = old.as_ref();
        let p = r.get();
        zbus::block_on(async {
            if old.is_none_or(|o| (&o.0, o.1) != (&now.0, now.1)) {
                let _ = p.metadata_changed(e).await;
            }
            if old.is_none_or(|o| o.2 != now.2) {
                let _ = p.playback_status_changed(e).await;
            }
            if old.is_none_or(|o| o.3 != now.3) {
                let _ = p.volume_changed(e).await;
            }
            if old.is_none_or(|o| o.4 != now.4) {
                let _ = p.rate_changed(e).await;
            }
            if jumped {
                let _ = MprisPlayer::seeked(e, (s.time * 1e6) as i64).await;
            }
        });
    }
}

// ---------------- Inicio con la sesión y menú de aplicaciones ----------------

/// Valor de Exec= según la especificación de los archivos .desktop.
fn quote_exec(p: &std::path::Path) -> String {
    let mut out = String::from("\"");
    for c in p.to_string_lossy().chars() {
        match c {
            '"' | '`' | '$' => out.extend(['\\', '\\', c]),
            '\\' => out.push_str("\\\\\\\\"),
            '%' => out.push_str("%%"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn desktop_file(exe: &std::path::Path, args: &str) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nName=Rustify\nGenericName=Reproductor de música\nComment=Reproductor de música, hecho por Juanfran\nExec={}{args}\nIcon=rustify\nTerminal=false\nCategories=AudioVideo;Audio;Player;\nStartupWMClass=rustify\n",
        quote_exec(exe)
    )
}

fn write_if_changed(p: &std::path::Path, data: &[u8]) -> std::io::Result<()> {
    if std::fs::read(p).is_ok_and(|b| b == data) {
        return Ok(());
    }
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d)?;
    }
    std::fs::write(p, data)
}

fn autostart_file() -> Option<PathBuf> {
    Some(dirs::config_dir()?.join("autostart").join("rustify.desktop"))
}

pub fn set_autostart(on: bool) {
    let Some(p) = autostart_file() else { return };
    if !on {
        let _ = std::fs::remove_file(p);
        return;
    }
    let Some(exe) = launch_path() else { return };
    if let Err(e) = write_if_changed(&p, desktop_file(&exe, " --oculto").as_bytes()) {
        log::log(&format!("No se pudo activar el inicio automático: {e}"));
    }
}

fn menu_file() -> Option<PathBuf> {
    Some(dirs::data_dir()?.join("applications").join("rustify.desktop"))
}

pub fn in_menu() -> bool {
    menu_file().is_some_and(|p| p.exists())
}

pub fn set_in_menu(on: bool) {
    let (Some(p), Some(data)) = (menu_file(), dirs::data_dir()) else { return };
    let icon = data.join("icons/hicolor/256x256/apps/rustify.png");
    if !on {
        let _ = std::fs::remove_file(p);
        let _ = std::fs::remove_file(icon);
        return;
    }
    let Some(exe) = launch_path() else { return };
    let r = write_if_changed(&p, desktop_file(&exe, "").as_bytes()).and_then(|()| write_if_changed(&icon, include_bytes!("../assets/icon.png")));
    if let Err(e) = r {
        log::log(&format!("No se pudo añadir Rustify al menú: {e}"));
    }
}

/// Un AppImage no se instala: la primera vez se añade él mismo al menú (como hace el instalador
/// de Windows) y, si luego se mueve de carpeta, corrige las rutas.
pub fn refresh_shortcuts(autostart: bool) {
    if appimage().is_none() {
        return;
    }
    if let Some(mark) = config_dir().map(|d| d.join("menu_creado")) {
        if !mark.exists() {
            set_in_menu(true);
            let _ = std::fs::write(mark, "1");
        } else if in_menu() {
            set_in_menu(true);
        }
    }
    if autostart {
        set_autostart(true);
    }
}

// ---------------- yt-dlp propio ----------------

/// Copia de yt-dlp que Rustify mantiene al día (el AppImage es de solo lectura).
pub fn own_ytdlp() -> Option<PathBuf> {
    Some(dirs::data_dir()?.join("Rustify").join("bin").join("yt-dlp"))
}

/// Saca el yt-dlp que viene con Rustify a una carpeta donde se pueda actualizar solo.
pub fn install_own_ytdlp(bundled: &std::path::Path) -> std::io::Result<PathBuf> {
    let dest = own_ytdlp().ok_or_else(|| std::io::Error::other("sin carpeta de datos"))?;
    let mark = dest.with_extension("version");
    let current = std::fs::read_to_string(&mark).is_ok_and(|v| v == crate::updater::VERSION);
    if current && dest.exists() {
        return Ok(dest);
    }
    if let Some(d) = dest.parent() {
        std::fs::create_dir_all(d)?;
    }
    let tmp = dest.with_extension("tmp");
    std::fs::copy(bundled, &tmp)?;
    std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755))?;
    std::fs::rename(&tmp, &dest)?;
    std::fs::write(mark, crate::updater::VERSION)?;
    Ok(dest)
}

/// Distribución y escritorio, para el informe de errores.
pub fn describe() -> String {
    let os = std::fs::read_to_string("/etc/os-release").unwrap_or_default();
    let name = os.lines().find_map(|l| l.strip_prefix("PRETTY_NAME=")).unwrap_or("Linux").trim_matches('"').to_string();
    let env = |k: &str| std::env::var(k).unwrap_or_else(|_| "?".into());
    format!("{name} · {} · {}", env("XDG_CURRENT_DESKTOP"), env("XDG_SESSION_TYPE"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exec_quoting() {
        assert_eq!(quote_exec("/home/ana/Mi música/R 100%.AppImage".as_ref()), "\"/home/ana/Mi música/R 100%%.AppImage\"");
        assert_eq!(quote_exec("/a/$b".as_ref()), "\"/a/\\\\$b\"");
    }

    #[test]
    fn track_paths_are_valid() {
        assert_eq!(track_path("a-_9").as_str(), "/com/juanfran/rustify/pista/612d5f39");
    }
}

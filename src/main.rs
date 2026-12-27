#![cfg_attr(windows, windows_subsystem = "windows")]
#![allow(deprecated)]

mod artist;
mod engine;
mod integrations;
mod log;
mod lyrics;
mod spotify;
mod store;
mod suggest;
mod theme;
mod thumbs;
mod updater;
mod yt;

use eframe::egui::{self, pos2, vec2, Align, Color32, Id, Layout, Rect, Sense, UiBuilder};
use engine::{Cmd, Repeat, Shared, EQ_FREQS};
use spotify::ImportState;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use store::{Data, Playlist};
use theme::{bold, draw_icon, glass, icon_button, reg, text_trunc, thin_slider, white, Icon, TEXT, TEXT_DIM, TEXT_FAINT};
use thumbs::{Thumbs, DEFAULT_ACCENT};
use yt::{fmt_time, Track};

#[derive(PartialEq, Clone, Copy)]
enum View {
    Home,
    Playlist(usize),
    Liked,
    History,
    Stats,
    Artist,
}

/// Página de un artista. Las canciones van llegando mientras está abierta.
struct ArtistPage {
    artist: artist::Artist,
    tracks: Vec<Track>,
    /// Mientras carga; al soltarlo, la carga se detiene.
    rx: Option<Receiver<artist::Update>>,
    progress: Option<(usize, usize)>,
    missing: usize,
    error: Option<String>,
}

enum RowAction {
    Play,
    Enqueue,
    EnqueueNext,
    AddTo(usize),
    NewPlaylistWith,
    Remove,
    ToggleLike,
    MoveUp,
    MoveDown,
    Artist,
}

struct App {
    tx: Sender<Cmd>,
    shared: Arc<Mutex<Shared>>,
    data: Data,
    thumbs: Thumbs,
    view: View,
    query: String,
    last_query: String,
    results: Vec<Track>,
    search_rx: Option<Receiver<Result<Vec<Track>, String>>>,
    search_error: Option<String>,
    artist: Option<artist::Artist>,
    artist_rx: Option<Receiver<Option<artist::Artist>>>,
    artist_page: Option<ArtistPage>,
    creating_playlist: bool,
    new_pl_name: String,
    seek_val: f64,
    seeking: bool,
    show_queue: bool,
    muted_volume: Option<f64>,
    // Fondo con fundido
    bg_id: Option<String>,
    bg_prev: Option<egui::TextureId>,
    bg_fade_start: Instant,
    accent: Color32,
    // Importar Spotify
    import_open: bool,
    import_link: String,
    import_target: Option<usize>,
    sugg: Vec<String>,
    sugg_asked: String,
    sugg_rx: Option<Receiver<(String, Vec<String>)>>,
    sugg_open: bool,
    last_typed: Instant,
    report_copied: Option<Instant>,
    import: Arc<Mutex<ImportState>>,
    import_saved: bool,
    hotkey_note: Option<String>,
    open_menu: Option<(bool, usize)>,
    eq_open: bool,
    settings_open: bool,
    updater: updater::Updater,
    update_started: bool,
    lyrics: lyrics::LyricsCache,
    right_tab_lyrics: bool,
    renaming: Option<(usize, String)>,
    focus_search: bool,
    last_lyric_line: Option<(String, usize)>,
    pending_search: bool,
    plays: Vec<store::Play>,
    counted_for: Option<String>,
    offline: std::collections::HashSet<String>,
    dl: Arc<Mutex<DlState>>,
    dl_tx: Sender<Track>,
    drag_from: Option<usize>,
    frames: u64,
    stats_all_time: bool,
    mini: bool,
    discord_id: Arc<Mutex<String>>,
    hwnd: Option<usize>,
    #[cfg(windows)]
    tray: Option<tray_icon::TrayIcon>,
    #[cfg(windows)]
    _hotkeys: Option<global_hotkey::GlobalHotKeyManager>,
}

/// Modos gráficos, del mejor al más compatible.
const MODES: [&str; 4] = ["dx12", "vulkan", "gl", "compat"];

fn mode_file() -> Option<std::path::PathBuf> {
    Some(dirs::config_dir()?.join("Rustify").join("modo_grafico.txt"))
}

fn ready_file() -> Option<std::path::PathBuf> {
    Some(dirs::config_dir()?.join("Rustify").join("ui_lista"))
}

/// Arranque automático con Windows: la ventana se esconde en la bandeja.
static HIDE_AT_START: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(windows)]
fn set_autostart(on: bool) {
    use windows_sys::Win32::System::Registry::{RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegSetValueExW, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_SZ};
    let key: Vec<u16> = "Software\\Microsoft\\Windows\\CurrentVersion\\Run\0".encode_utf16().collect();
    let name: Vec<u16> = "Rustify\0".encode_utf16().collect();
    // SAFETY: cadenas terminadas en cero y tamaños en bytes correctos.
    unsafe {
        let mut h = std::ptr::null_mut();
        if RegOpenKeyExW(HKEY_CURRENT_USER, key.as_ptr(), 0, KEY_SET_VALUE, &mut h) != 0 {
            return;
        }
        if on {
            let exe = std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default();
            let val: Vec<u16> = format!("\"{exe}\" --oculto\0").encode_utf16().collect();
            RegSetValueExW(h, name.as_ptr(), 0, REG_SZ, val.as_ptr() as *const u8, (val.len() * 2) as u32);
        } else {
            RegDeleteValueW(h, name.as_ptr());
        }
        RegCloseKey(h);
    }
}

#[cfg(not(windows))]
fn set_autostart(_on: bool) {}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--oculto") {
        // lo hereda el proceso de la interfaz
        // SAFETY: aún no hay otros hilos.
        unsafe { std::env::set_var("RUSTIFY_OCULTO", "1") };
    }
    if args.iter().any(|a| a == "--ui") {
        let mode = std::env::var("RUSTIFY_MODE").unwrap_or_else(|_| "dx12".into());
        let code = match run_ui(&mode) {
            Ok(()) => 0,
            Err(_) => 3,
        };
        std::process::exit(code);
    }
    if !single_instance() {
        return;
    }
    launcher();
}

/// Solo una Rustify a la vez. Si ya hay otra abierta, trae su ventana al frente y sale.
/// Espera hasta 4 s por si la anterior se está cerrando (p. ej. durante una actualización).
#[cfg(windows)]
fn single_instance() -> bool {
    use windows_sys::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
    use windows_sys::Win32::System::Threading::CreateMutexW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, SetForegroundWindow, ShowWindow, SW_RESTORE, SW_SHOW};
    let name: Vec<u16> = "Local\\Rustify-instancia-unica\0".encode_utf16().collect();
    for intento in 0..8 {
        // SAFETY: llamadas simples a la API de Windows con cadenas terminadas en cero.
        unsafe {
            let h = CreateMutexW(std::ptr::null(), 0, name.as_ptr());
            if !h.is_null() && GetLastError() != ERROR_ALREADY_EXISTS {
                // El manejador se queda abierto mientras viva el proceso vigilante.
                std::mem::forget(h);
                return true;
            }
            if !h.is_null() {
                windows_sys::Win32::Foundation::CloseHandle(h);
            }
        }
        if intento < 7 {
            std::thread::sleep(std::time::Duration::from_millis(500));
        }
    }
    // Sigue habiendo otra: se muestra su ventana.
    let title: Vec<u16> = "Rustify\0".encode_utf16().collect();
    // SAFETY: igual que arriba.
    unsafe {
        let w = FindWindowW(std::ptr::null(), title.as_ptr());
        if !w.is_null() {
            ShowWindow(w, SW_SHOW);
            ShowWindow(w, SW_RESTORE);
            SetForegroundWindow(w);
        }
    }
    log::log("Ya había otra Rustify abierta: se muestra su ventana");
    false
}

#[cfg(not(windows))]
fn single_instance() -> bool {
    true
}

/// Proceso vigilante: abre la interfaz y, si el sistema gráfico del PC falla al arrancar,
/// la vuelve a abrir con el siguiente modo hasta dar con uno que funcione.
fn launcher() {
    let exe = std::env::current_exe().unwrap_or_else(|_| "Rustify.exe".into());
    let saved = mode_file().and_then(|p| std::fs::read_to_string(p).ok()).map(|s| s.trim().to_string());
    let mut order: Vec<String> = vec![];
    if let Some(m) = saved.filter(|m| MODES.contains(&m.as_str())) {
        order.push(m);
    }
    for m in MODES {
        if !order.iter().any(|x| x == m) {
            order.push(m.to_string());
        }
    }
    let mut i = 0;
    let mut attempts = 0;
    while i < order.len() && attempts < 8 {
        attempts += 1;
        let mode = order[i].clone();
        if let Some(r) = ready_file() {
            let _ = std::fs::remove_file(r);
        }
        // wgpu lee WGPU_BACKEND para elegir DirectX 12, Vulkan u OpenGL
        let backend = match mode.as_str() {
            "gl" => "opengl",
            "compat" => "",
            m => m,
        };
        let mut cmd = std::process::Command::new(&exe);
        cmd.arg("--ui").env("RUSTIFY_MODE", &mode);
        if backend.is_empty() {
            cmd.env_remove("WGPU_BACKEND");
        } else {
            cmd.env("WGPU_BACKEND", backend);
        }
        let status = cmd.status();
        let ready = ready_file().is_some_and(|r| r.exists());
        match status {
            Ok(s) if s.success() => return,
            _ if ready => return, // se cerró después de arrancar bien: no reintentar
            _ => {
                // ¿Falló el sistema gráfico o otra pieza? (las otras se desactivan solas)
                let step = log::last_open_step().unwrap_or_default();
                let graphics = step.is_empty() || step == "ventana" || step == "primer dibujo";
                log::log(&format!("La interfaz no arrancó en modo «{mode}» (paso: {step}); {}", if graphics { "pruebo el siguiente modo" } else { "reintento" }));
                if graphics {
                    i += 1;
                }
            }
        }
    }
    log::log("No se pudo arrancar la interfaz con ningún modo gráfico");
}

fn run_ui(mode: &str) -> eframe::Result {
    let _ = rustls::crypto::ring::default_provider().install_default();
    log::install_panic_hook();
    let disabled = log::check_previous_crash();
    log::log(&format!(
        "Rustify iniciado (versión {}, modo gráfico {mode}){}",
        env!("CARGO_PKG_VERSION"),
        if disabled.is_empty() { String::new() } else { format!(", desactivado: {}", disabled.join(", ")) }
    ));
    DISABLED.set(disabled).ok();
    MODE.set(mode.to_string()).ok();
    if std::env::var("RUSTIFY_OCULTO").is_ok() {
        HIDE_AT_START.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Rustify")
            .with_inner_size([1280.0, 780.0])
            .with_min_inner_size([900.0, 560.0]),
        renderer: if mode == "compat" { eframe::Renderer::Glow } else { eframe::Renderer::Wgpu },
        ..Default::default()
    };
    log::step("ventana");
    // Solo para pruebas: simular que el driver gráfico tumba la app en este modo
    if std::env::var("RUSTIFY_TEST_CRASH_MODE").ok().as_deref() == Some(mode) {
        std::process::abort();
    }
    let r = eframe::run_native("Rustify", options, Box::new(|cc| {
        log::ok("ventana");
        Ok(Box::new(App::new(cc)))
    }));
    if let Err(e) = &r {
        log::log(&format!("No se pudo abrir la ventana: {e}"));
    }
    engine::kill_mpv();
    r
}

static MODE: std::sync::OnceLock<String> = std::sync::OnceLock::new();

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme::setup(&cc.egui_ctx);
        // El icono se pone ya con la ventana creada (ponerlo antes tumbaba la app en algunos PC)
        if enabled("icono") {
            log::step("icono");
            cc.egui_ctx.send_viewport_cmd(egui::ViewportCommand::Icon(Some(Arc::new(window_icon()))));
            log::ok("icono");
        }
        store::backup_daily();
        let data = store::load();
        let ctx = cc.egui_ctx.clone();
        let init = engine::Init { volume: data.volume, repeat: data.repeat, shuffle: data.shuffle, eq: data.eq, normalize: data.normalize, session: store::load_session(), autoplay: data.autoplay };
        let (tx, shared) = engine::start(init, move || ctx.request_repaint());
        let _ = tx.send(Cmd::SetFade(data.fade_secs));

        let (dl_state, dl_tx) = start_downloader(cc.egui_ctx.clone());
        #[allow(unused_mut)]
        let mut app = Self {
            tx,
            shared,
            data,
            thumbs: Thumbs::new(&cc.egui_ctx),
            view: View::Home,
            query: String::new(),
            last_query: String::new(),
            results: vec![],
            search_rx: None,
            search_error: None,
            artist: None,
            artist_rx: None,
            artist_page: None,
            creating_playlist: false,
            new_pl_name: String::new(),
            seek_val: 0.0,
            seeking: false,
            show_queue: true,
            muted_volume: None,
            bg_id: None,
            bg_prev: None,
            bg_fade_start: Instant::now(),
            accent: DEFAULT_ACCENT,
            import_open: false,
            import_link: String::new(),
            import_target: None,
            sugg: Vec::new(),
            sugg_asked: String::new(),
            sugg_rx: None,
            sugg_open: false,
            last_typed: Instant::now(),
            report_copied: None,
            import: Arc::new(Mutex::new(ImportState::default())),
            import_saved: true,
            hotkey_note: None,
            open_menu: None,
            eq_open: false,
            settings_open: false,
            updater: updater::Updater::new(),
            update_started: false,
            lyrics: lyrics::LyricsCache::new(),
            right_tab_lyrics: false,
            renaming: None,
            focus_search: false,
            last_lyric_line: None,
            pending_search: false,
            plays: store::load_plays(),
            counted_for: None,
            offline: scan_offline(),
            dl: dl_state.clone(),
            dl_tx,
            drag_from: None,
            frames: 0,
            stats_all_time: false,
            mini: false,
            discord_id: Arc::new(Mutex::new(String::new())),
            hwnd: None,
            #[cfg(windows)]
            tray: None,
            #[cfg(windows)]
            _hotkeys: None,
        };
        app.hwnd = window_hwnd(cc);
        *app.discord_id.lock().unwrap() = app.data.discord_client_id.clone();
        let use_smtc = enabled("controles de Windows");
        if use_smtc {
            log::step("controles de Windows");
        }
        let smtc_ok = integrations::start(app.shared.clone(), app.tx.clone(), app.discord_id.clone(), if use_smtc { app.hwnd } else { None });
        if use_smtc {
            log::ok("controles de Windows");
            log::log(&format!("Controles de Windows: {}", if smtc_ok { "activos" } else { "no disponibles" }));
        }
        // Si los controles de Windows funcionan, ellos reciben las teclas multimedia
        if !smtc_ok && enabled("teclas multimedia") {
            log::step("teclas multimedia");
            #[cfg(windows)]
            app.setup_hotkeys();
            log::ok("teclas multimedia");
        }
        if enabled("bandeja") {
            log::step("bandeja");
            #[cfg(windows)]
            app.setup_tray(&cc.egui_ctx);
            log::ok("bandeja");
        }
        update_ytdlp_in_background();
        log::log("Arranque completo");
        app
    }

    #[cfg(windows)]
    fn setup_tray(&mut self, ctx: &egui::Context) {
        use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
        use tray_icon::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
        let menu = Menu::new();
        let play = MenuItem::new("Reproducir / Pausa", true, None);
        let next = MenuItem::new("Siguiente", true, None);
        let prev = MenuItem::new("Anterior", true, None);
        let show = MenuItem::new("Mostrar Rustify", true, None);
        let quit = MenuItem::new("Salir", true, None);
        let _ = menu.append_items(&[&show, &PredefinedMenuItem::separator(), &play, &next, &prev, &PredefinedMenuItem::separator(), &quit]);
        let Ok(icon) = tray_icon::Icon::from_rgba(tray_rgba(), 32, 32) else { return };
        let Ok(tray) = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .with_tooltip("Rustify")
            .with_icon(icon)
            .build()
        else {
            return;
        };
        let (pid, nid, rid, sid, qid) = (play.id().clone(), next.id().clone(), prev.id().clone(), show.id().clone(), quit.id().clone());
        let tx = Mutex::new(self.tx.clone());
        let hwnd = self.hwnd;
        let c1 = ctx.clone();
        MenuEvent::set_event_handler(Some(Arc::new(move |e: MenuEvent| {
            let send = |c: Cmd| {
                if let Ok(t) = tx.lock() {
                    let _ = t.send(c);
                }
            };
            if e.id == pid {
                send(Cmd::TogglePause)
            } else if e.id == nid {
                send(Cmd::Next)
            } else if e.id == rid {
                send(Cmd::Prev)
            } else if e.id == sid {
                show_window(hwnd, &c1)
            } else if e.id == qid {
                send(Cmd::Quit)
            }
        })));
        let c2 = ctx.clone();
        TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                show_window(hwnd, &c2);
            }
        }));
        self.tray = Some(tray);
    }

    fn set_mini(&mut self, ctx: &egui::Context, on: bool) {
        use egui::ViewportCommand as V;
        self.mini = on;
        if on {
            ctx.send_viewport_cmd(V::MinInnerSize(vec2(340.0, 112.0)));
            ctx.send_viewport_cmd(V::InnerSize(vec2(420.0, 124.0)));
            ctx.send_viewport_cmd(V::WindowLevel(egui::WindowLevel::AlwaysOnTop));
        } else {
            ctx.send_viewport_cmd(V::WindowLevel(egui::WindowLevel::Normal));
            ctx.send_viewport_cmd(V::MinInnerSize(vec2(900.0, 560.0)));
            ctx.send_viewport_cmd(V::InnerSize(vec2(1280.0, 780.0)));
        }
    }

    #[cfg(windows)]
    fn setup_hotkeys(&mut self) {
        use global_hotkey::hotkey::{Code, HotKey};
        use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
        let Ok(manager) = GlobalHotKeyManager::new() else {
            self.hotkey_note = Some("Teclas multimedia no disponibles".into());
            return;
        };
        let play = HotKey::new(None, Code::MediaPlayPause);
        let next = HotKey::new(None, Code::MediaTrackNext);
        let prev = HotKey::new(None, Code::MediaTrackPrevious);
        if [play, next, prev].into_iter().any(|hk| manager.register(hk).is_err()) {
            self.hotkey_note = Some("Otra app usa alguna tecla multimedia".into());
        }
        let (pid, nid, rid) = (play.id(), next.id(), prev.id());
        let tx = Mutex::new(self.tx.clone());
        GlobalHotKeyEvent::set_event_handler(Some(move |e: GlobalHotKeyEvent| {
            if e.state != HotKeyState::Pressed {
                return;
            }
            let cmd = if e.id == pid {
                Cmd::TogglePause
            } else if e.id == nid {
                Cmd::Next
            } else if e.id == rid {
                Cmd::Prev
            } else {
                return;
            };
            if let Ok(tx) = tx.lock() {
                let _ = tx.send(cmd);
            }
        }));
        self._hotkeys = Some(manager);
    }

    fn send(&self, c: Cmd) {
        let _ = self.tx.send(c);
    }

    fn persist(&self) {
        store::save(&self.data);
    }

    fn source(&self) -> yt::Source {
        yt::Source::from_str(&self.data.search_source)
    }

    fn set_source(&mut self, s: yt::Source) {
        self.data.search_source = s.as_str().to_string();
        self.persist();
    }

    fn start_search(&mut self, ctx: &egui::Context) {
        let q = self.query.trim().to_string();
        if q.is_empty() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.search_rx = Some(rx);
        self.search_error = None;
        self.results.clear();
        self.last_query = q.clone();
        self.view = View::Home;
        let ctx = ctx.clone();
        let source = self.source();
        // El artista se busca aparte, para no retrasar las canciones
        self.artist = None;
        self.artist_rx = None;
        if yt::as_youtube_url(&q).is_none() {
            let (atx, arx) = mpsc::channel();
            self.artist_rx = Some(arx);
            let (q, ctx) = (q.clone(), ctx.clone());
            std::thread::spawn(move || {
                let _ = atx.send(artist::find(&q));
                ctx.request_repaint();
            });
        }
        std::thread::spawn(move || {
            let _ = tx.send(yt::search_in(source, &q, 25));
            ctx.request_repaint();
        });
    }

    fn poll_search(&mut self) {
        if let Some(rx) = &self.search_rx {
            if let Ok(r) = rx.try_recv() {
                self.search_rx = None;
                match r {
                    Ok(list) => self.results = list,
                    Err(e) => self.search_error = Some(e),
                }
            }
        }
    }

    fn poll_artist(&mut self) {
        if let Some(rx) = &self.artist_rx {
            if let Ok(a) = rx.try_recv() {
                self.artist_rx = None;
                self.artist = a;
            }
        }
        let Some(page) = &mut self.artist_page else { return };
        while let Some(u) = page.rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            match u {
                artist::Update::Tracks(list) => page.tracks.extend(list),
                artist::Update::Progress(n, total) => page.progress = Some((n, total)),
                artist::Update::Done { missing } => {
                    page.missing = missing;
                    page.rx = None;
                }
                artist::Update::Failed(e) => {
                    page.error = Some(e);
                    page.rx = None;
                }
            }
        }
    }

    fn open_artist(&mut self, a: artist::Artist, ctx: &egui::Context) {
        self.view = View::Artist;
        // Si ya estaba cargado (o cargando) y sin fallos, vale el que hay
        if self.artist_page.as_ref().is_some_and(|p| p.artist.id == a.id && p.error.is_none() && p.missing == 0) {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.artist_page = Some(ArtistPage { artist: a.clone(), tracks: vec![], rx: Some(rx), progress: None, missing: 0, error: None });
        let ctx = ctx.clone();
        std::thread::spawn(move || artist::load(&a, &tx, || ctx.request_repaint()));
    }

    fn poll_import(&mut self) {
        if self.import_saved {
            return;
        }
        let st = self.import.lock().unwrap().clone();
        if st.finished {
            self.import_saved = true;
            let tracks: Vec<Track> = st.results.into_iter().flatten().collect();
            if !tracks.is_empty() {
                match self.import_target.filter(|&i| i < self.data.playlists.len()) {
                    Some(i) => {
                        // Juntar con una playlist que ya existe, sin repetir canciones
                        let pl = &mut self.data.playlists[i];
                        for t in tracks {
                            if !pl.tracks.iter().any(|x| x.id == t.id) {
                                pl.tracks.push(t);
                            }
                        }
                        self.view = View::Playlist(i);
                    }
                    None => {
                        self.data.playlists.push(Playlist { name: st.name, tracks });
                        self.view = View::Playlist(self.data.playlists.len() - 1);
                    }
                }
                self.persist();
            }
        }
    }

    /// Cuenta una escucha cuando una canción supera los 30 s.
    fn count_play(&mut self, st: &Shared) {
        let Some(c) = &st.current else {
            self.counted_for = None;
            return;
        };
        if self.counted_for.as_deref() == Some(c.id.as_str()) {
            return;
        }
        if st.time >= 30.0 || (st.duration > 0.0 && st.duration < 40.0 && st.time > st.duration * 0.8) {
            self.counted_for = Some(c.id.clone());
            self.plays.push(store::Play { track: c.clone(), at: now_secs() });
            store::save_plays(&self.plays);
        }
    }

    fn download_tracks(&mut self, list: &[Track]) {
        let mut n = 0;
        for t in list {
            if !self.offline.contains(&t.id) {
                let _ = self.dl_tx.send(t.clone());
                n += 1;
            }
        }
        self.dl.lock().unwrap().pending += n;
    }

    fn delete_downloads(&mut self, list: &[Track]) {
        for t in list {
            if let Some(f) = store::offline_file(&t.id) {
                let _ = std::fs::remove_file(f);
            }
            self.offline.remove(&t.id);
        }
    }

    fn poll_downloads(&mut self) {
        let mut s = self.dl.lock().unwrap();
        for id in s.done_ids.drain(..) {
            self.offline.insert(id);
        }
    }

    /// Botón de descarga de una lista (playlist o Me gusta).
    fn download_button(&mut self, ui: &mut egui::Ui, list: &[Track]) {
        let have = list.iter().filter(|t| self.offline.contains(&t.id)).count();
        let all = have == list.len() && !list.is_empty();
        let col = if all { Color32::from_rgb(30, 215, 96) } else { TEXT_DIM };
        let (rect, r) = ui.allocate_exact_size(vec2(40.0, 40.0), Sense::click());
        if r.hovered() {
            ui.painter().circle_filled(rect.center(), 20.0, white(26));
        }
        if all {
            ui.painter().circle_filled(rect.center(), 13.0, col);
            draw_icon(ui.painter(), rect.center(), 20.0, Icon::Download, Color32::BLACK);
        } else {
            ui.painter().circle_stroke(rect.center(), 13.0, egui::Stroke::new(1.6, col));
            draw_icon(ui.painter(), rect.center(), 20.0, Icon::Download, col);
        }
        let tip = if all {
            "Descargada: suena sin internet. Clic para borrar la descarga".to_string()
        } else if have > 0 {
            format!("{have}/{} descargadas. Clic para descargar el resto", list.len())
        } else {
            "Descargar para escuchar sin internet".to_string()
        };
        let r = r.on_hover_text(tip).on_hover_cursor(egui::CursorIcon::PointingHand);
        if r.clicked() {
            if all {
                self.delete_downloads(list);
            } else {
                self.download_tracks(list);
            }
        }
        let s = self.dl.lock().unwrap();
        if s.pending > 0 {
            let txt = match &s.active {
                Some(a) => format!("Descargando ({} pendientes): {a}", s.pending),
                None => format!("Descargando… {} pendientes", s.pending),
            };
            drop(s);
            ui.spinner();
            ui.label(egui::RichText::new(txt).small().color(TEXT_DIM));
        }
    }

    fn stats_view(&mut self, ui: &mut egui::Ui) {
        ui.add_space(6.0);
        ui.label(egui::RichText::new("Tu resumen").font(bold(34.0)).color(TEXT));
        ui.horizontal(|ui| {
            if ui.selectable_label(!self.stats_all_time, "Este año").clicked() {
                self.stats_all_time = false;
            }
            if ui.selectable_label(self.stats_all_time, "Desde siempre").clicked() {
                self.stats_all_time = true;
            }
        });
        ui.add_space(10.0);
        // Inicio del año actual (UTC, suficiente para esto)
        let year_start = {
            let days = now_secs() / 86400;
            let mut y = 1970u64;
            let mut d = 0u64;
            loop {
                let len = if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 { 366 } else { 365 };
                if d + len > days {
                    break;
                }
                d += len;
                y += 1;
            }
            d * 86400
        };
        let plays: Vec<&store::Play> = self.plays.iter().filter(|p| self.stats_all_time || p.at >= year_start).collect();
        if plays.is_empty() {
            ui.label(egui::RichText::new("Todavía no hay escuchas. Cuenta cada canción que oyes más de 30 segundos.").color(TEXT_FAINT));
            return;
        }
        let minutes: f64 = plays.iter().map(|p| p.track.duration.unwrap_or(180.0).min(900.0)).sum::<f64>() / 60.0;
        let mut by_track: std::collections::HashMap<&str, (usize, &Track)> = Default::default();
        let mut by_artist: std::collections::HashMap<String, usize> = Default::default();
        for p in &plays {
            by_track.entry(p.track.id.as_str()).or_insert((0, &p.track)).0 += 1;
            let (a, _) = yt::clean_title(&p.track);
            for a in a.split([',', '&']).map(|x| x.trim()).filter(|x| !x.is_empty()) {
                *by_artist.entry(a.to_string()).or_default() += 1;
            }
        }
        let card_w = ((ui.available_width() - 3.0 * ui.spacing().item_spacing.x) / 4.0).clamp(110.0, 170.0);
        ui.horizontal(|ui| {
            for (big, small) in [
                (format!("{}", plays.len()), "escuchas"),
                (format!("{:.0}", minutes), "minutos"),
                (format!("{}", by_track.len()), "canciones distintas"),
                (format!("{}", by_artist.len()), "artistas"),
            ] {
                let (r, _) = ui.allocate_exact_size(vec2(card_w, 84.0), Sense::hover());
                glass(ui.painter(), r, 14);
                ui.painter().text(r.min + vec2(16.0, 14.0), egui::Align2::LEFT_TOP, big, bold(28.0), self.accent);
                ui.painter().text(r.min + vec2(16.0, 54.0), egui::Align2::LEFT_TOP, small, reg(13.0), TEXT_DIM);
            }
        });
        ui.add_space(18.0);
        let mut arts: Vec<(String, usize)> = by_artist.into_iter().collect();
        arts.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        ui.label(egui::RichText::new("Tus artistas favoritos").font(bold(20.0)).color(TEXT));
        ui.add_space(6.0);
        let max = arts.first().map(|a| a.1).unwrap_or(1) as f32;
        let mut search_artist = None;
        for (i, (a, n)) in arts.iter().take(5).enumerate() {
            let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width().min(560.0), 34.0), Sense::click());
            let p = ui.painter();
            let bar = Rect::from_min_size(r.min + vec2(34.0, 6.0), vec2((r.width() - 120.0) * (*n as f32 / max), 22.0));
            p.rect_filled(bar, 6, self.accent.linear_multiply(if resp.hovered() { 0.65 } else { 0.45 }));
            p.text(r.min + vec2(4.0, 17.0), egui::Align2::LEFT_CENTER, format!("{}", i + 1), bold(15.0), TEXT_DIM);
            p.text(bar.min + vec2(10.0, 11.0), egui::Align2::LEFT_CENTER, a, bold(14.0), TEXT);
            p.text(r.right_center(), egui::Align2::RIGHT_CENTER, format!("{n}"), reg(13.0), TEXT_DIM);
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                search_artist = Some(a.clone());
            }
        }
        if let Some(a) = search_artist {
            self.query = a;
            self.pending_search = true;
        }
        ui.add_space(18.0);
        ui.label(egui::RichText::new("Tus canciones más escuchadas").font(bold(20.0)).color(TEXT));
        ui.add_space(6.0);
        let mut tr: Vec<(usize, Track)> = by_track.values().map(|(n, t)| (*n, (*t).clone())).collect();
        tr.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.title.cmp(&b.1.title)));
        let top: Vec<Track> = tr.iter().take(10).map(|(_, t)| t.clone()).collect();
        if icon_button(ui, 48.0, Icon::Play, Some(self.accent)).on_hover_text("Reproducir tu top").clicked() {
            self.send(Cmd::PlayList(top.clone(), 0));
        }
        let cur = self.shared.lock().ok().and_then(|s| s.current.as_ref().map(|t| t.id.clone()));
        let playing = self.shared.lock().map(|s| !s.paused).unwrap_or(false);
        self.track_rows(ui, &top, cur.as_deref(), true, playing);
    }

    fn is_liked(&self, id: &str) -> bool {
        self.data.liked.iter().any(|t| t.id == id)
    }

    fn toggle_like(&mut self, t: &Track) {
        if self.is_liked(&t.id) {
            self.data.liked.retain(|x| x.id != t.id);
        } else {
            self.data.liked.insert(0, t.clone());
        }
        self.persist();
    }

    fn search_artist(&mut self, t: &Track) {
        let (artist, _) = yt::clean_title(t);
        if artist.is_empty() {
            return;
        }
        self.query = artist;
        self.pending_search = true;
    }

    fn apply_row_action(&mut self, action: RowAction, list: &[Track], i: usize, in_playlist: bool) {
        let t = list[i].clone();
        match action {
            RowAction::Play => {
                if in_playlist {
                    self.send(Cmd::PlayList(list.to_vec(), i));
                } else {
                    self.send(Cmd::PlayNow(t));
                }
            }
            RowAction::Enqueue => self.send(Cmd::Enqueue(t)),
            RowAction::EnqueueNext => self.send(Cmd::EnqueueNext(t)),
            RowAction::AddTo(p) => {
                if let Some(pl) = self.data.playlists.get_mut(p) {
                    if !pl.tracks.iter().any(|x| x.id == t.id) {
                        pl.tracks.push(t);
                        self.persist();
                    }
                }
            }
            RowAction::NewPlaylistWith => {
                let n = self.data.playlists.len() + 1;
                self.data.playlists.push(Playlist { name: format!("Mi playlist n.º {n}"), tracks: vec![t] });
                self.persist();
            }
            RowAction::ToggleLike => self.toggle_like(&t),
            RowAction::Artist => self.search_artist(&t),
            RowAction::MoveUp | RowAction::MoveDown => {
                if let View::Playlist(p) = self.view {
                    if let Some(pl) = self.data.playlists.get_mut(p) {
                        let j = if matches!(action, RowAction::MoveUp) { i.checked_sub(1) } else { Some(i + 1) };
                        if let Some(j) = j.filter(|j| *j < pl.tracks.len()) {
                            pl.tracks.swap(i, j);
                            self.persist();
                        }
                    }
                }
            }
            RowAction::Remove if self.view == View::Liked => {
                self.data.liked.retain(|x| x.id != t.id);
                self.persist();
            }
            RowAction::Remove => {
                if let View::Playlist(p) = self.view {
                    if let Some(pl) = self.data.playlists.get_mut(p) {
                        if i < pl.tracks.len() {
                            pl.tracks.remove(i);
                            self.persist();
                        }
                    }
                }
            }
        }
    }

    // ---------------- Fondo ----------------

    fn paint_background(&mut self, ui: &egui::Ui, screen: Rect, st: &Shared) {
        let p = ui.painter();
        let cur_id = st.current.as_ref().map(|t| t.id.clone());
        let art = cur_id.as_deref().and_then(|id| self.thumbs.get(id));
        let target = art.as_ref().map(|a| a.bg.id()).unwrap_or(self.thumbs.default_bg.id());
        let target_key = art.as_ref().and(cur_id.clone());

        if target_key != self.bg_id {
            // Guardar el fondo anterior para hacer el fundido
            self.bg_prev = Some(match &self.bg_id {
                Some(id) => self.thumbs.get(id).map(|a| a.bg.id()).unwrap_or(self.thumbs.default_bg.id()),
                None => self.thumbs.default_bg.id(),
            });
            self.bg_id = target_key;
            self.bg_fade_start = Instant::now();
        }
        let accent_target = art.as_ref().map(|a| a.accent).unwrap_or(DEFAULT_ACCENT);
        self.accent = accent_target;

        let t = (self.bg_fade_start.elapsed().as_secs_f32() / 0.9).min(1.0);
        let ease = t * t * (3.0 - 2.0 * t);

        // Cubrir la ventana manteniendo proporción 16:9
        let cover_uv = {
            let ar = screen.width() / screen.height();
            let tex_ar = 16.0 / 9.0;
            if ar > tex_ar {
                let h = tex_ar / ar;
                Rect::from_min_max(pos2(0.0, 0.5 - h / 2.0), pos2(1.0, 0.5 + h / 2.0))
            } else {
                let w = ar / tex_ar;
                Rect::from_min_max(pos2(0.5 - w / 2.0, 0.0), pos2(0.5 + w / 2.0, 1.0))
            }
        };
        p.rect_filled(screen, 0.0, Color32::from_rgb(10, 10, 14));
        let tint = |a: f32| Color32::from_rgba_unmultiplied(205, 205, 205, (a * 255.0) as u8);
        if t < 1.0 {
            if let Some(prev) = self.bg_prev {
                p.image(prev, screen, cover_uv, tint(1.0));
            }
            ui.ctx().request_repaint();
        }
        p.image(target, screen, cover_uv, tint(ease));
        // Oscurecer para que el texto se lea bien
        p.rect_filled(screen, 0.0, Color32::from_black_alpha(70));
        let mut mesh = egui::Mesh::default();
        mesh.colored_vertex(screen.left_top(), Color32::TRANSPARENT);
        mesh.colored_vertex(screen.right_top(), Color32::TRANSPARENT);
        mesh.colored_vertex(screen.right_bottom(), Color32::from_black_alpha(150));
        mesh.colored_vertex(screen.left_bottom(), Color32::from_black_alpha(150));
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(0, 2, 3);
        p.add(mesh);
    }

    // ---------------- Barra superior ----------------

    fn top_bar(&mut self, ui: &mut egui::Ui, rect: Rect) {
        let ctx = ui.ctx().clone();
        let p = ui.painter().clone();
        // Logo
        p.circle_filled(pos2(rect.min.x + 14.0, rect.center().y), 7.0, self.accent);
        p.text(
            pos2(rect.min.x + 28.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            "Rustify",
            bold(20.0),
            TEXT,
        );

        // Inicio + buscador centrados
        let search_w = (rect.width() * 0.42).clamp(320.0, 560.0);
        let home_rect = Rect::from_center_size(pos2(rect.center().x - search_w / 2.0 - 30.0, rect.center().y), vec2(44.0, 44.0));
        glass(&p, home_rect, 22);
        let home = ui.interact(home_rect, Id::new("home"), Sense::click()).on_hover_text("Inicio");
        let home_col = if self.view == View::Home && self.last_query.is_empty() { Color32::WHITE } else { TEXT_DIM };
        draw_icon(&p, home_rect.center(), 22.0, Icon::Home, home_col);
        if home.clicked() {
            self.view = View::Home;
            self.query.clear();
            self.last_query.clear();
            self.results.clear();
        }

        let search_rect = Rect::from_center_size(pos2(rect.center().x + 6.0, rect.center().y), vec2(search_w, 44.0));
        glass(&p, search_rect, 22);
        draw_icon(&p, pos2(search_rect.min.x + 24.0, search_rect.center().y), 22.0, Icon::Search, TEXT_DIM);
        let edit_rect = Rect::from_min_max(
            pos2(search_rect.min.x + 44.0, search_rect.min.y + 11.0),
            pos2(search_rect.max.x - 150.0, search_rect.max.y - 9.0),
        );
        // Selector de fuente (YT Music / YouTube)
        {
            let pill = Rect::from_min_max(
                pos2(search_rect.max.x - 118.0, search_rect.center().y - 14.0),
                pos2(search_rect.max.x - 38.0, search_rect.center().y + 14.0),
            );
            let youtube = self.source() == yt::Source::YouTube;
            let r = ui
                .interact(pill, Id::new("source_pill"), Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(if youtube {
                    "Buscando en YouTube (todo, incluso lo que no está en YT Music). Clic para cambiar."
                } else {
                    "Buscando en YouTube Music. Clic para cambiar a YouTube completo."
                });
            p.rect_filled(pill, 14, if r.hovered() { white(40) } else { white(22) });
            p.circle_filled(pos2(pill.min.x + 12.0, pill.center().y), 4.0, if youtube { Color32::from_rgb(255, 60, 60) } else { self.accent });
            p.text(
                pos2(pill.min.x + 22.0, pill.center().y),
                egui::Align2::LEFT_CENTER,
                if youtube { "YouTube" } else { "YT Music" },
                bold(12.5),
                TEXT,
            );
            if r.clicked() {
                self.set_source(if youtube { yt::Source::Music } else { yt::Source::YouTube });
                if !self.query.trim().is_empty() {
                    self.start_search(&ctx);
                }
            }
        }
        let resp = ui.put(
            edit_rect,
            egui::TextEdit::singleline(&mut self.query)
                .frame(egui::Frame::NONE)
                .hint_text("Canción, artista o enlace de YouTube")
                .font(reg(15.5))
                .text_color(TEXT),
        );
        if self.focus_search {
            self.focus_search = false;
            resp.request_focus();
        }
        if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            self.sugg_open = false;
            self.start_search(&ctx);
        }
        // Sugerencias mientras se escribe
        if resp.changed() {
            self.last_typed = Instant::now();
            self.sugg_open = true;
        }
        if let Some(rx) = &self.sugg_rx {
            if let Ok((q, list)) = rx.try_recv() {
                if q == self.query.trim() {
                    self.sugg = list;
                }
                self.sugg_rx = None;
            }
        }
        let typing = self.query.trim().to_string();
        let wants = self.sugg_open && resp.has_focus() && typing.chars().count() >= 2 && yt::as_youtube_url(&typing).is_none();
        if !wants && self.query.trim().is_empty() {
            self.sugg.clear();
        }
        if wants && self.sugg_rx.is_none() && typing != self.sugg_asked {
            let wait = self.last_typed.elapsed();
            if wait >= std::time::Duration::from_millis(250) {
                self.sugg_asked = typing.clone();
                let (tx, rx) = mpsc::channel();
                self.sugg_rx = Some(rx);
                let ctx2 = ctx.clone();
                std::thread::spawn(move || {
                    let list = suggest::fetch(&typing);
                    let _ = tx.send((typing, list));
                    ctx2.request_repaint();
                });
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(260) - wait);
            }
        }
        if resp.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.sugg_open = false;
        }
        if self.sugg_open && !self.sugg.is_empty() {
            let rows = self.sugg.len() as f32;
            let area_rect = Rect::from_min_size(
                pos2(search_rect.min.x + 8.0, search_rect.max.y + 6.0),
                vec2(search_rect.width() - 16.0, rows * 34.0 + 14.0),
            );
            // Clic fuera de la barra y de la lista: se cierra
            let pressed_outside = ui.input(|i| {
                i.pointer.any_pressed()
                    && i.pointer.interact_pos().map(|p| !area_rect.contains(p) && !search_rect.contains(p)).unwrap_or(false)
            });
            if pressed_outside {
                self.sugg_open = false;
            } else {
                let mut picked: Option<String> = None;
                egui::Area::new(Id::new("sugg_area"))
                    .order(egui::Order::Foreground)
                    .fixed_pos(area_rect.min)
                    .show(&ctx, |ui| {
                        let (r, _) = ui.allocate_exact_size(area_rect.size(), Sense::hover());
                        let pp = ui.painter();
                        pp.rect_filled(r, 16, Color32::from_rgba_unmultiplied(24, 24, 32, 240));
                        pp.rect_stroke(r, 16, egui::Stroke::new(1.0, white(30)), egui::StrokeKind::Inside);
                        for (i, s) in self.sugg.iter().enumerate() {
                            let row = Rect::from_min_size(r.min + vec2(6.0, 7.0 + i as f32 * 34.0), vec2(r.width() - 12.0, 34.0));
                            let resp = ui.interact(row, Id::new(("sugg", i)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                            if resp.hovered() {
                                pp.rect_filled(row, 10, white(22));
                            }
                            pp.text(row.left_center() + vec2(12.0, 0.0), egui::Align2::LEFT_CENTER, s, reg(14.5), TEXT);
                            if resp.clicked() {
                                picked = Some(s.clone());
                            }
                        }
                    });
                if let Some(s) = picked {
                    self.query = s;
                    self.sugg_open = false;
                    self.start_search(&ctx);
                }
            }
        }
        if self.search_rx.is_some() {
            ui.put(
                Rect::from_center_size(pos2(search_rect.max.x - 22.0, search_rect.center().y), vec2(18.0, 18.0)),
                egui::Spinner::new().color(TEXT_DIM),
            );
        } else if !self.query.is_empty() {
            let r = Rect::from_center_size(pos2(search_rect.max.x - 22.0, search_rect.center().y), vec2(28.0, 28.0));
            let mut clear = false;
            ui.scope_builder(UiBuilder::new().max_rect(r), |ui| {
                clear = icon_button(ui, 28.0, Icon::Close, None).clicked();
            });
            if clear {
                self.query.clear();
            }
        }

        // Ajustes
        let gear = Rect::from_center_size(pos2(rect.max.x - 236.0, rect.center().y), vec2(40.0, 40.0));
        glass(&p, gear, 20);
        if theme::icon_button_at(ui, gear, Id::new("gear"), Icon::Gear, false)
            .on_hover_text(if self.updater.available().is_some() { "Ajustes (hay una actualización)" } else { "Ajustes" })
            .clicked()
        {
            self.settings_open = true;
        }
        if self.updater.available().is_some() {
            p.circle_filled(pos2(gear.max.x - 6.0, gear.min.y + 8.0), 5.0, Color32::from_rgb(30, 215, 96));
        }

        // Importar de Spotify (derecha)
        let btn = Rect::from_min_max(pos2(rect.max.x - 210.0, rect.center().y - 20.0), pos2(rect.max.x - 4.0, rect.center().y + 20.0));
        glass(&p, btn, 20);
        let r = ui.interact(btn, Id::new("import_btn"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        if r.hovered() {
            p.rect_filled(btn, 20, white(18));
        }
        p.circle_filled(pos2(btn.min.x + 22.0, btn.center().y), 9.0, Color32::from_rgb(30, 215, 96));
        for (i, w) in [(0, 9.0), (1, 7.0), (2, 5.0)] {
            let y = btn.center().y - 3.5 + i as f32 * 3.5;
            p.line_segment(
                [pos2(btn.min.x + 22.0 - w / 2.0, y), pos2(btn.min.x + 22.0 + w / 2.0, y)],
                egui::Stroke::new(1.4, Color32::from_rgb(10, 10, 10)),
            );
        }
        p.text(pos2(btn.min.x + 40.0, btn.center().y), egui::Align2::LEFT_CENTER, "Importar de Spotify", bold(14.0), TEXT);
        if r.clicked() {
            self.import_open = true;
        }
    }

    // ---------------- Biblioteca (izquierda) ----------------

    fn library(&mut self, ui: &mut egui::Ui, rect: Rect) {
        let p = ui.painter().clone();
        glass(&p, rect, 18);
        p.text(
            pos2(rect.center().x, rect.max.y - 14.0),
            egui::Align2::CENTER_CENTER,
            format!("Rustify {} · Hecho por Juanfran", updater::VERSION),
            reg(11.5),
            TEXT_FAINT,
        );
        let inner = rect.shrink2(vec2(12.0, 14.0));
        p.text(inner.min + vec2(4.0, 12.0), egui::Align2::LEFT_CENTER, "Tu biblioteca", bold(17.0), TEXT);
        let plus = Rect::from_center_size(pos2(inner.max.x - 14.0, inner.min.y + 12.0), vec2(32.0, 32.0));
        ui.scope_builder(UiBuilder::new().max_rect(plus), |ui| {
            if icon_button(ui, 32.0, Icon::Plus, None).on_hover_text("Crear playlist").clicked() {
                self.creating_playlist = !self.creating_playlist;
            }
        });

        let mut y = inner.min.y + 36.0;
        if self.creating_playlist {
            let r = Rect::from_min_size(pos2(inner.min.x, y), vec2(inner.width(), 36.0));
            p.rect_filled(r, 10, white(16));
            let resp = ui.put(
                r.shrink2(vec2(10.0, 8.0)),
                egui::TextEdit::singleline(&mut self.new_pl_name)
                    .frame(egui::Frame::NONE)
                    .hint_text("Nombre y Enter")
                    .text_color(TEXT),
            );
            resp.request_focus();
            if resp.lost_focus() {
                if ui.input(|i| i.key_pressed(egui::Key::Enter)) && !self.new_pl_name.trim().is_empty() {
                    self.data.playlists.push(Playlist { name: self.new_pl_name.trim().to_string(), tracks: vec![] });
                    self.view = View::Playlist(self.data.playlists.len() - 1);
                    self.persist();
                }
                self.new_pl_name.clear();
                self.creating_playlist = false;
            }
            y += 44.0;
        }

        // Estado de importación
        let imp = self.import.lock().unwrap().clone();
        if imp.running {
            let r = Rect::from_min_size(pos2(inner.min.x, y), vec2(inner.width(), 44.0));
            p.rect_filled(r, 10, white(14));
            let label = if imp.total == 0 { "Leyendo Spotify…".to_string() } else { format!("Importando {}/{}", imp.done, imp.total) };
            text_trunc(&p, r.min + vec2(10.0, 7.0), &label, reg(12.5), TEXT_DIM, r.width() - 20.0);
            let bar = Rect::from_min_size(r.min + vec2(10.0, 30.0), vec2(r.width() - 20.0, 4.0));
            p.rect_filled(bar, 2, white(40));
            if imp.total > 0 {
                let f = imp.done as f32 / imp.total as f32;
                p.rect_filled(Rect::from_min_size(bar.min, vec2(bar.width() * f, 4.0)), 2, self.accent);
            }
            y += 52.0;
        }

        let list_rect = Rect::from_min_max(pos2(rect.min.x + 6.0, y), pos2(rect.max.x - 6.0, rect.max.y - 8.0));
        let mut delete = None;
        let mut rename_req = None;
        ui.scope_builder(UiBuilder::new().max_rect(list_rect), |ui| {
            egui::ScrollArea::vertical().id_salt("lib").auto_shrink([false, false]).show(ui, |ui| {
                // Entradas fijas: Me gusta y Recientes
                for (view, name, sub) in [
                    (View::Liked, "Tus me gusta", format!("Lista · {} canciones", self.data.liked.len())),
                    (View::History, "Escuchado recientemente", "Historial".to_string()),
                    (View::Stats, "Tu resumen", format!("{} escuchas", self.plays.len())),
                ] {
                    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 60.0), Sense::click());
                    let p = ui.painter();
                    let selected = self.view == view;
                    if selected {
                        p.rect_filled(r, 10, white(26));
                    } else if resp.hovered() {
                        p.rect_filled(r, 10, white(14));
                    }
                    let ic = Rect::from_min_size(r.min + vec2(8.0, 8.0), vec2(44.0, 44.0));
                    let (c1, c2) = if view == View::Liked {
                        (Color32::from_rgb(80, 56, 230), Color32::from_rgb(160, 210, 230))
                    } else if view == View::Stats {
                        (Color32::from_rgb(230, 80, 120), Color32::from_rgb(250, 170, 60))
                    } else {
                        (Color32::from_rgb(40, 120, 90), Color32::from_rgb(30, 60, 90))
                    };
                    let mut mesh = egui::Mesh::default();
                    mesh.colored_vertex(ic.left_top(), c1);
                    mesh.colored_vertex(ic.right_top(), c1);
                    mesh.colored_vertex(ic.right_bottom(), c2);
                    mesh.colored_vertex(ic.left_bottom(), c2);
                    mesh.add_triangle(0, 1, 2);
                    mesh.add_triangle(0, 2, 3);
                    p.add(mesh);
                    if view == View::Liked {
                        theme::draw_heart(p, ic.center(), 22.0, Color32::WHITE, true);
                    } else if view == View::Stats {
                        draw_icon(p, ic.center(), 26.0, Icon::Stats, Color32::WHITE);
                    } else {
                        p.circle_stroke(ic.center(), 11.0, egui::Stroke::new(2.0, Color32::WHITE));
                        p.line_segment([ic.center(), ic.center() - vec2(0.0, 7.0)], egui::Stroke::new(2.0, Color32::WHITE));
                        p.line_segment([ic.center(), ic.center() + vec2(5.0, 3.0)], egui::Stroke::new(2.0, Color32::WHITE));
                    }
                    let name_col = if selected { self.accent } else { TEXT };
                    text_trunc(p, r.min + vec2(62.0, 12.0), name, bold(14.5), name_col, r.width() - 70.0);
                    text_trunc(p, r.min + vec2(62.0, 33.0), &sub, reg(12.5), TEXT_DIM, r.width() - 70.0);
                    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        self.view = view;
                    }
                }
                ui.add_space(4.0);
                if self.data.playlists.is_empty() {
                    ui.add_space(8.0);
                    ui.label(egui::RichText::new("Crea tu primera playlist con + o importa una de Spotify.").color(TEXT_FAINT));
                }
                for i in 0..self.data.playlists.len() {
                    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 60.0), Sense::click());
                    let selected = self.view == View::Playlist(i);
                    let p = ui.painter();
                    if selected {
                        p.rect_filled(r, 10, white(26));
                    } else if resp.hovered() {
                        p.rect_filled(r, 10, white(14));
                    }
                    let pl = &self.data.playlists[i];
                    let art_rect = Rect::from_min_size(r.min + vec2(8.0, 8.0), vec2(44.0, 44.0));
                    let art = pl.tracks.first().and_then(|t| self.thumbs.get(&t.id));
                    theme::art(ui, art_rect, art.as_ref().map(|a| &a.square), 6);
                    let name_col = if selected { self.accent } else { TEXT };
                    let tw = r.width() - 70.0;
                    let mut renamed = None;
                    if let Some((ri, buf)) = self.renaming.as_mut().filter(|(ri, _)| *ri == i) {
                        let _ = ri;
                        let ed = ui.put(
                            Rect::from_min_size(r.min + vec2(58.0, 6.0), vec2(tw, 24.0)),
                            egui::TextEdit::singleline(buf).font(bold(14.5)).text_color(TEXT),
                        );
                        ed.request_focus();
                        if ed.lost_focus() {
                            renamed = Some(buf.trim().to_string());
                        }
                    } else {
                        text_trunc(p, r.min + vec2(62.0, 12.0), &pl.name, bold(14.5), name_col, tw);
                    }
                    if let Some(n) = renamed {
                        if !n.is_empty() {
                            self.data.playlists[i].name = n;
                            self.persist();
                        }
                        self.renaming = None;
                    }
                    let pl = &self.data.playlists[i];
                    let p = ui.painter();
                    let sub = format!("Playlist · {} canciones", pl.tracks.len());
                    text_trunc(p, r.min + vec2(62.0, 33.0), &sub, reg(12.5), TEXT_DIM, tw);
                    if resp.clicked() {
                        self.view = View::Playlist(i);
                    }
                    let mut start_rename = false;
                    resp.on_hover_cursor(egui::CursorIcon::PointingHand).context_menu(|ui| {
                        if ui.button("Renombrar").clicked() {
                            start_rename = true;
                            ui.close();
                        }
                        if ui.button("Eliminar playlist").clicked() {
                            delete = Some(i);
                            ui.close();
                        }
                    });
                    if start_rename {
                        rename_req = Some(i);
                    }
                }
            });
        });
        if let Some(i) = rename_req {
            self.renaming = Some((i, self.data.playlists[i].name.clone()));
        }
        if let Some(i) = delete {
            self.data.playlists.remove(i);
            self.view = View::Home;
            self.persist();
        }
    }

    // ---------------- Filas de canciones ----------------

    fn row_menu(ui: &mut egui::Ui, names: &[String], removable: bool, liked: bool, movable: bool) -> Option<RowAction> {
        let mut a = None;
        if ui.button(if liked { "Quitar de Me gusta" } else { "Me gusta" }).clicked() {
            a = Some(RowAction::ToggleLike);
        }
        if ui.button("Ir al artista").clicked() {
            a = Some(RowAction::Artist);
        }
        ui.separator();
        if ui.button("Reproducir").clicked() {
            a = Some(RowAction::Play);
        }
        if ui.button("Añadir a la cola").clicked() {
            a = Some(RowAction::Enqueue);
        }
        if ui.button("Reproducir a continuación").clicked() {
            a = Some(RowAction::EnqueueNext);
        }
        ui.separator();
        ui.menu_button("Añadir a playlist", |ui| {
            if ui.button("+ Nueva playlist").clicked() {
                a = Some(RowAction::NewPlaylistWith);
            }
            if !names.is_empty() {
                ui.separator();
            }
            for (i, n) in names.iter().enumerate() {
                if ui.button(n).clicked() {
                    a = Some(RowAction::AddTo(i));
                }
            }
        });
        if movable {
            ui.separator();
            if ui.button("Subir").clicked() {
                a = Some(RowAction::MoveUp);
            }
            if ui.button("Bajar").clicked() {
                a = Some(RowAction::MoveDown);
            }
        }
        if removable {
            ui.separator();
            if ui.button("Quitar de esta lista").clicked() {
                a = Some(RowAction::Remove);
            }
        }
        if a.is_some() {
            ui.close();
        }
        a
    }

    fn track_rows(&mut self, ui: &mut egui::Ui, list: &[Track], current_id: Option<&str>, in_playlist: bool, playing: bool) {
        let names: Vec<String> = self.data.playlists.iter().map(|p| p.name.clone()).collect();
        let mut action: Option<(RowAction, usize)> = None;
        let mut drop_target: Option<usize> = None;
        for (i, t) in list.iter().enumerate() {
            let can_drag = in_playlist && matches!(self.view, View::Playlist(_));
            let sense = if can_drag { Sense::click_and_drag() } else { Sense::click() };
            let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 58.0), sense);
            // Arrastrar para reordenar
            if can_drag {
                if resp.drag_started() {
                    self.drag_from = Some(i);
                }
                if let (Some(_), Some(pp)) = (self.drag_from, ui.input(|i| i.pointer.interact_pos())) {
                    if pp.y >= r.min.y && pp.y < r.max.y {
                        let before = pp.y < r.center().y;
                        drop_target = Some(if before { i } else { i + 1 });
                        let y = if before { r.min.y } else { r.max.y };
                        ui.painter().line_segment([pos2(r.min.x + 8.0, y), pos2(r.max.x - 8.0, y)], egui::Stroke::new(2.0, self.accent));
                    }
                }
            }
            if !ui.is_rect_visible(r) {
                continue;
            }
            let hovered = ui.rect_contains_pointer(r);
            let hover_anim = ui.ctx().animate_bool_with_time(Id::new(("rowhov", in_playlist, &t.id, i)), hovered, 0.12);
            let is_cur = current_id == Some(t.id.as_str());
            let p = ui.painter().clone();
            if hover_anim > 0.0 {
                p.rect_filled(r, 10, white((16.0 * hover_anim) as u8));
            }
            if self.drag_from == Some(i) {
                p.rect_filled(r, 10, white(10));
            }
            let mut x = r.min.x + 10.0;
            if in_playlist {
                let num_rect = Rect::from_center_size(pos2(x + 12.0, r.center().y), vec2(24.0, 24.0));
                if is_cur && playing {
                    // Ecualizador estático (sin animación = sin repintar la ventana sin parar)
                    for (k, h) in [9.0, 14.0, 6.0].into_iter().enumerate() {
                        p.rect_filled(
                            Rect::from_center_size(pos2(num_rect.center().x - 6.0 + k as f32 * 6.0, num_rect.center().y + (14.0 - h) / 2.0), vec2(3.0, h)),
                            1.0,
                            self.accent,
                        );
                    }
                } else {
                    let col = if is_cur { self.accent } else { TEXT_DIM };
                    p.text(num_rect.center(), egui::Align2::CENTER_CENTER, (i + 1).to_string(), reg(14.0), col);
                }
                x += 34.0;
            }
            let thumb = Rect::from_min_size(pos2(x, r.min.y + 7.0), vec2(44.0, 44.0));
            let art = self.thumbs.get(&t.id);
            theme::art(ui, thumb, art.as_ref().map(|a| &a.square), 6);
            let thumb_resp = ui.interact(thumb, Id::new(("thumb", in_playlist, i)), Sense::click());
            if thumb_resp.hovered() || (hovered && !in_playlist) {
                p.rect_filled(thumb, 6, Color32::from_black_alpha(120));
                draw_icon(&p, thumb.center(), 22.0, Icon::Play, Color32::WHITE);
            }
            if thumb_resp.clicked() {
                action = Some((RowAction::Play, i));
            }
            x += 56.0;

            let right_w = if hovered || self.open_menu == Some((in_playlist, i)) { 180.0 } else { 120.0 };
            let tw = (r.max.x - right_w - x).max(40.0);
            let title_col = if is_cur { self.accent } else { TEXT };
            text_trunc(&p, pos2(x, r.min.y + 10.0), &t.title, bold(15.0), title_col, tw);
            text_trunc(&p, pos2(x, r.min.y + 32.0), &t.artist, reg(13.0), TEXT_DIM, tw);

            let dur = t.duration.map(fmt_time).unwrap_or_default();
            p.text(pos2(r.max.x - 64.0, r.center().y), egui::Align2::RIGHT_CENTER, dur, reg(13.0), TEXT_DIM);

            let liked = self.is_liked(&t.id);
            let removable = matches!(self.view, View::Playlist(_) | View::Liked) && in_playlist;
            let movable = matches!(self.view, View::Playlist(_)) && in_playlist;
            let open = hovered || self.open_menu == Some((in_playlist, i));
            if self.offline.contains(&t.id) {
                let ox = r.max.x - if open { 200.0 } else { 128.0 };
                p.circle_filled(pos2(ox, r.center().y), 8.0, Color32::from_rgb(30, 215, 96));
                draw_icon(&p, pos2(ox, r.center().y), 12.0, Icon::Download, Color32::BLACK);
            }
            // Corazón si te gusta
            if liked {
                let hx = r.max.x - if hovered || self.open_menu == Some((in_playlist, i)) { 176.0 } else { 104.0 };
                theme::draw_heart(&p, pos2(hx, r.center().y), 16.0, self.accent, true);
            }
            let key = (in_playlist, i);
            if hovered || self.open_menu == Some(key) {
                let add_rect = Rect::from_center_size(pos2(r.max.x - 140.0, r.center().y), vec2(32.0, 32.0));
                let more_rect = Rect::from_center_size(pos2(r.max.x - 30.0, r.center().y), vec2(32.0, 32.0));
                let add = theme::icon_button_at(ui, add_rect, Id::new(("add", in_playlist, &t.id, i)), Icon::Plus, false);
                if add.on_hover_text("Añadir a la cola").clicked() {
                    action = Some((RowAction::Enqueue, i));
                }
                let more = theme::icon_button_at(ui, more_rect, Id::new(("more", in_playlist, &t.id, i)), Icon::More, self.open_menu == Some(key));
                let shown = egui::Popup::menu(&more).show(|ui| {
                    if let Some(a) = Self::row_menu(ui, &names, removable, liked, movable) {
                        action = Some((a, i));
                    }
                });
                if shown.is_some() {
                    self.open_menu = Some(key);
                } else if self.open_menu == Some(key) {
                    self.open_menu = None;
                }
            }
            if resp.double_clicked() {
                action = Some((RowAction::Play, i));
            }
            // Clic en el artista = buscar sus canciones
            let artist_rect = Rect::from_min_size(pos2(x, r.min.y + 31.0), vec2(tw.min(ui.fonts_mut(|f| f.layout_no_wrap(t.artist.clone(), reg(13.0), TEXT_DIM).size().x)), 18.0));
            let ar = ui.interact(artist_rect, Id::new(("artist", in_playlist, i)), Sense::click());
            if ar.hovered() {
                p.line_segment([artist_rect.left_bottom() - vec2(0.0, 2.0), artist_rect.right_bottom() - vec2(0.0, 2.0)], egui::Stroke::new(1.0, TEXT_DIM));
            }
            if ar.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                action = Some((RowAction::Artist, i));
            }
            resp.context_menu(|ui| {
                if let Some(a) = Self::row_menu(ui, &names, removable, liked, movable) {
                    action = Some((a, i));
                }
            });
        }
        // Soltar: mover la canción
        if let Some(from) = self.drag_from {
            if !ui.input(|i| i.pointer.primary_down()) {
                self.drag_from = None;
                if let (Some(to), View::Playlist(pi)) = (drop_target, self.view) {
                    if let Some(pl) = self.data.playlists.get_mut(pi) {
                        if from < pl.tracks.len() && to != from && to != from + 1 {
                            let t = pl.tracks.remove(from);
                            let to = if to > from { to - 1 } else { to };
                            pl.tracks.insert(to.min(pl.tracks.len()), t);
                            self.persist();
                        }
                    }
                }
            } else {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            }
        }
        if let Some((a, i)) = action {
            self.apply_row_action(a, list, i, in_playlist);
        }
    }

    // ---------------- Centro ----------------

    fn center(&mut self, ui: &mut egui::Ui, rect: Rect, st: &Shared) {
        let p = ui.painter().clone();
        glass(&p, rect, 18);
        let current_id = st.current.as_ref().map(|t| t.id.clone());
        let playing = !st.paused && !st.loading;
        let inner = rect.shrink2(vec2(14.0, 14.0));
        ui.scope_builder(UiBuilder::new().max_rect(inner), |ui| {
            egui::ScrollArea::vertical()
                .id_salt(match self.view {
                    View::Home => "home".to_string(),
                    View::Playlist(i) => format!("pl{i}"),
                    View::Liked => "liked".to_string(),
                    View::History => "hist".to_string(),
                    View::Stats => "stats".to_string(),
                    View::Artist => format!("artist{}", self.artist_page.as_ref().map_or("", |p| &p.artist.id)),
                })
                .auto_shrink([false, false])
                .show(ui, |ui| match self.view {
                    View::Home => self.home_view(ui, current_id.as_deref(), playing),
                    View::Playlist(i) => self.playlist_view(ui, i, current_id.as_deref(), playing),
                    View::Liked => {
                        ui.add_space(6.0);
                        ui.label(egui::RichText::new("Tus me gusta").font(bold(34.0)).color(TEXT));
                        ui.label(egui::RichText::new(format!("{} canciones", self.data.liked.len())).color(TEXT_DIM));
                        ui.add_space(8.0);
                        let list = self.data.liked.clone();
                        if !list.is_empty() {
                            ui.horizontal(|ui| {
                                if icon_button(ui, 52.0, Icon::Play, Some(self.accent)).clicked() {
                                    let start = if self.data.shuffle { rand_index(list.len()) } else { 0 };
                                    self.send(Cmd::PlayList(list.clone(), start));
                                }
                                ui.add_space(6.0);
                                self.download_button(ui, &list);
                            });
                            ui.add_space(8.0);
                        } else {
                            ui.label(egui::RichText::new("Pulsa el corazón de una canción para guardarla aquí.").color(TEXT_FAINT));
                        }
                        self.track_rows(ui, &list, current_id.as_deref(), true, playing);
                    }
                    View::Stats => self.stats_view(ui),
                    View::Artist => self.artist_view(ui, current_id.as_deref(), playing),
                    View::History => {
                        ui.add_space(6.0);
                        ui.label(egui::RichText::new("Escuchado recientemente").font(bold(34.0)).color(TEXT));
                        ui.add_space(10.0);
                        let mut list: Vec<Track> = vec![];
                        let perm: Vec<Track> = self.plays.iter().map(|p| p.track.clone()).collect();
                        for t in st.history.iter().chain(perm.iter()).rev().take(400) {
                            if !list.iter().any(|x| x.id == t.id) {
                                list.push(t.clone());
                            }
                        }
                        if list.is_empty() {
                            ui.label(egui::RichText::new("Aún no has escuchado nada.").color(TEXT_FAINT));
                        }
                        self.track_rows(ui, &list, current_id.as_deref(), false, playing);
                    }
                });
        });
    }

    fn home_view(&mut self, ui: &mut egui::Ui, current_id: Option<&str>, playing: bool) {
        if let Some(e) = &self.search_error {
            ui.colored_label(Color32::from_rgb(255, 120, 120), e);
        }
        if !self.last_query.is_empty() {
            ui.add_space(6.0);
            ui.label(egui::RichText::new(format!("Resultados de «{}»", self.last_query)).font(bold(24.0)).color(TEXT));
            ui.add_space(8.0);
            if let Some(a) = self.artist.clone() {
                if self.artist_card(ui, &a) {
                    let ctx = ui.ctx().clone();
                    self.open_artist(a, &ctx);
                    return;
                }
                ui.add_space(10.0);
            }
            if self.search_rx.is_some() && self.results.is_empty() {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(egui::RichText::new("Buscando…").color(TEXT_DIM));
                });
            }
            let list = self.results.clone();
            self.track_rows(ui, &list, current_id, false, playing);
            if self.search_rx.is_none() && self.source() == yt::Source::Music && yt::as_youtube_url(&self.last_query).is_none() {
                ui.add_space(14.0);
                ui.label(egui::RichText::new("¿No sale la canción que buscas?").color(TEXT_DIM));
                if ui.button("Buscar también en YouTube").clicked() {
                    self.set_source(yt::Source::YouTube);
                    let ctx = ui.ctx().clone();
                    self.query = self.last_query.clone();
                    self.start_search(&ctx);
                }
            }
            return;
        }
        // Inicio
        ui.add_space(10.0);
        if let Some(info) = self.updater.available().cloned() {
            let downloading = matches!(self.updater.state, updater::State::Downloading(_));
            egui::Frame::new().fill(Color32::from_rgba_unmultiplied(30, 215, 96, 28)).corner_radius(14).inner_margin(12).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(format!("Rustify {} disponible", info.version)).font(bold(15.0)).color(TEXT));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if downloading {
                            ui.spinner();
                        } else if ui.add(egui::Button::new("Actualizar ahora").corner_radius(16)).clicked() {
                            let ctx = ui.ctx().clone();
                            self.updater.install(&ctx);
                        }
                    });
                });
            });
            ui.add_space(10.0);
        }
        let hour = hour_now();
        let greet = if hour < 6 { "Buenas noches" } else if hour < 14 { "Buenos días" } else if hour < 21 { "Buenas tardes" } else { "Buenas noches" };
        ui.label(egui::RichText::new(greet).font(bold(34.0)).color(TEXT));
        ui.label(egui::RichText::new("Busca arriba o pulsa una de tus playlists.").color(TEXT_DIM));
        ui.add_space(22.0);
        if self.data.playlists.is_empty() {
            return;
        }
        ui.label(egui::RichText::new("Tus playlists").font(bold(22.0)).color(TEXT));
        ui.add_space(10.0);
        let tile = 172.0;
        let cols = ((ui.available_width() + 16.0) / (tile + 16.0)).floor().max(1.0) as usize;
        let n = self.data.playlists.len();
        let mut open = None;
        let mut play = None;
        for row in 0..n.div_ceil(cols) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 16.0;
                for c in 0..cols {
                    let i = row * cols + c;
                    if i >= n {
                        break;
                    }
                    let (r, resp) = ui.allocate_exact_size(vec2(tile, tile + 62.0), Sense::click());
                    let p = ui.painter().clone();
                    if resp.hovered() {
                        p.rect_filled(r.expand(6.0), 12, white(16));
                    }
                    let pl = &self.data.playlists[i];
                    let art_rect = Rect::from_min_size(r.min, vec2(tile, tile));
                    let art = pl.tracks.first().and_then(|t| self.thumbs.get(&t.id));
                    theme::art(ui, art_rect, art.as_ref().map(|a| &a.square), 10);
                    text_trunc(&p, pos2(r.min.x + 2.0, r.min.y + tile + 10.0), &pl.name, bold(15.0), TEXT, tile - 4.0);
                    text_trunc(&p, pos2(r.min.x + 2.0, r.min.y + tile + 32.0), &format!("{} canciones", pl.tracks.len()), reg(13.0), TEXT_DIM, tile);
                    if resp.hovered() && !pl.tracks.is_empty() {
                        let b = Rect::from_center_size(art_rect.max - vec2(30.0, 30.0), vec2(46.0, 46.0));
                        let br = ui.interact(b, Id::new(("tileplay", i)), Sense::click());
                        p.circle_filled(b.center(), if br.hovered() { 25.0 } else { 23.0 }, self.accent);
                        draw_icon(&p, b.center(), 22.0, Icon::Play, Color32::from_rgb(12, 12, 16));
                        if br.clicked() {
                            play = Some(i);
                        }
                    }
                    if resp.clicked() && play.is_none() {
                        open = Some(i);
                    }
                }
            });
            ui.add_space(14.0);
        }
        if let Some(i) = play {
            let n = self.data.playlists[i].tracks.len();
            let start = if self.data.shuffle { rand_index(n) } else { 0 };
            self.send(Cmd::PlayList(self.data.playlists[i].tracks.clone(), start));
        } else if let Some(i) = open {
            self.view = View::Playlist(i);
        }
    }

    /// Tarjeta del artista encima de los resultados. Devuelve si se ha pulsado.
    fn artist_card(&mut self, ui: &mut egui::Ui, a: &artist::Artist) -> bool {
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 92.0), Sense::click());
        let p = ui.painter().clone();
        p.rect_filled(r, 14, white(if resp.hovered() { 30 } else { 14 }));
        let photo = Rect::from_min_size(r.min + vec2(12.0, 12.0), vec2(68.0, 68.0));
        let art = if a.photo.is_empty() { None } else { self.thumbs.get(&a.photo) };
        theme::art(ui, photo, art.as_ref().map(|x| &x.square), 34);
        let x = photo.max.x + 16.0;
        let hint_w = 150.0;
        let tw = (r.max.x - hint_w - 24.0 - x).max(60.0);
        text_trunc(&p, pos2(x, r.min.y + 20.0), &a.name, bold(22.0), TEXT, tw);
        let info = if a.info.is_empty() { "Artista".to_string() } else { format!("Artista · {}", a.info) };
        text_trunc(&p, pos2(x, r.min.y + 52.0), &info, reg(13.5), TEXT_DIM, tw);
        p.text(pos2(r.max.x - 18.0, r.center().y), egui::Align2::RIGHT_CENTER, "Todas sus canciones", bold(13.5), if resp.hovered() { TEXT } else { self.accent });
        resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
    }

    fn artist_view(&mut self, ui: &mut egui::Ui, current_id: Option<&str>, playing: bool) {
        // Se saca mientras se dibuja, para no copiar cientos de canciones en cada cuadro
        let Some(page) = self.artist_page.take() else {
            self.view = View::Home;
            return;
        };
        let mut retry = false;
        if ui.button("Volver a la búsqueda").clicked() {
            self.view = View::Home;
        }
        ui.add_space(6.0);
        let (head, _) = ui.allocate_exact_size(vec2(ui.available_width(), 150.0), Sense::hover());
        let p = ui.painter().clone();
        let photo = Rect::from_min_size(head.min + vec2(12.0, 8.0), vec2(132.0, 132.0));
        let art = if page.artist.photo.is_empty() { None } else { self.thumbs.get(&page.artist.photo) };
        theme::art(ui, photo, art.as_ref().map(|a| &a.square), 66);
        let x = photo.max.x + 24.0;
        let tw = (head.max.x - x - 10.0).max(60.0);
        p.text(pos2(x, head.min.y + 38.0), egui::Align2::LEFT_BOTTOM, "Artista", reg(13.0), TEXT_DIM);
        text_trunc(&p, pos2(x, head.min.y + 42.0), &page.artist.name, bold(42.0), TEXT, tw);
        let mut meta = page.artist.info.clone();
        if !page.tracks.is_empty() {
            let sep = if meta.is_empty() { "" } else { " · " };
            meta = format!("{} canciones{sep}{meta}", page.tracks.len());
        }
        text_trunc(&p, pos2(x, head.min.y + 102.0), &meta, reg(14.0), TEXT_DIM, tw);
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.add_space(12.0);
            if !page.tracks.is_empty() && icon_button(ui, 56.0, Icon::Play, Some(self.accent)).on_hover_text("Reproducir").clicked() {
                let start = if self.data.shuffle { rand_index(page.tracks.len()) } else { 0 };
                self.send(Cmd::PlayList(page.tracks.clone(), start));
            }
            if page.rx.is_some() {
                ui.add_space(6.0);
                ui.spinner();
                let txt = match page.progress {
                    Some((n, total)) => format!("Buscando el resto en sus discos ({n} de {total})…"),
                    None => "Buscando sus canciones…".to_string(),
                };
                ui.label(egui::RichText::new(txt).color(TEXT_DIM));
            } else if page.missing > 0 {
                ui.add_space(6.0);
                ui.label(egui::RichText::new(format!("Faltan canciones: no se han podido leer {} discos.", page.missing)).color(TEXT_DIM));
                retry = ui.button("Reintentar").clicked();
            }
        });
        ui.add_space(10.0);
        if let Some(e) = &page.error {
            ui.colored_label(Color32::from_rgb(255, 120, 120), e);
            retry |= ui.button("Reintentar").clicked();
        }
        self.track_rows(ui, &page.tracks, current_id, true, playing);
        if retry {
            let ctx = ui.ctx().clone();
            self.open_artist(page.artist, &ctx);
        } else {
            self.artist_page = Some(page);
        }
    }

    fn playlist_view(&mut self, ui: &mut egui::Ui, i: usize, current_id: Option<&str>, playing: bool) {
        let Some(pl) = self.data.playlists.get(i).cloned() else {
            self.view = View::Home;
            return;
        };
        let art = pl.tracks.first().and_then(|t| self.thumbs.get(&t.id));
        let (head, _) = ui.allocate_exact_size(vec2(ui.available_width(), 210.0), Sense::hover());
        let p = ui.painter().clone();
        // Degradado del color de la portada
        let col = art.as_ref().map(|a| a.accent).unwrap_or(self.accent);
        let mut mesh = egui::Mesh::default();
        let c1 = Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), 70);
        mesh.colored_vertex(head.left_top(), c1);
        mesh.colored_vertex(head.right_top(), Color32::TRANSPARENT);
        mesh.colored_vertex(head.right_bottom(), Color32::TRANSPARENT);
        mesh.colored_vertex(head.left_bottom(), Color32::TRANSPARENT);
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(0, 2, 3);
        p.add(mesh);
        let art_rect = Rect::from_min_size(head.min + vec2(12.0, 14.0), vec2(180.0, 180.0));
        let sh = egui::Shadow { offset: [0, 8], blur: 28, spread: 0, color: Color32::from_black_alpha(120) };
        p.add(sh.as_shape(art_rect, 10));
        theme::art(ui, art_rect, art.as_ref().map(|a| &a.square), 10);
        let x = art_rect.max.x + 24.0;
        let tw = head.max.x - x - 10.0;
        p.text(pos2(x, head.min.y + 70.0), egui::Align2::LEFT_BOTTOM, "Playlist", reg(13.0), TEXT_DIM);
        text_trunc(&p, pos2(x, head.min.y + 74.0), &pl.name, bold(46.0), TEXT, tw);
        let total: f64 = pl.tracks.iter().filter_map(|t| t.duration).sum();
        let meta = format!("{} canciones · {} min", pl.tracks.len(), (total / 60.0).round() as u64);
        p.text(pos2(x, head.min.y + 140.0), egui::Align2::LEFT_TOP, meta, reg(14.0), TEXT_DIM);

        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.add_space(12.0);
            if !pl.tracks.is_empty() {
                let r = icon_button(ui, 56.0, Icon::Play, Some(self.accent)).on_hover_text("Reproducir");
                if r.clicked() {
                    let start = if self.data.shuffle { rand_index(pl.tracks.len()) } else { 0 };
                    self.send(Cmd::PlayList(pl.tracks.clone(), start));
                }
                ui.add_space(6.0);
                let sh = icon_button(ui, 40.0, Icon::Queue, None).on_hover_text("Añadir todo a la cola");
                if sh.clicked() {
                    for t in &pl.tracks {
                        self.send(Cmd::Enqueue(t.clone()));
                    }
                }
                self.download_button(ui, &pl.tracks);
            }
        });
        ui.add_space(10.0);
        if pl.tracks.is_empty() {
            ui.label(egui::RichText::new("Está vacía. Busca canciones y pulsa ⋯ → Añadir a playlist.").color(TEXT_DIM));
            return;
        }
        self.track_rows(ui, &pl.tracks, current_id, true, playing);
    }

    // ---------------- Reproduciendo + cola (derecha) ----------------

    fn now_playing(&mut self, ui: &mut egui::Ui, rect: Rect, st: &Shared) {
        let p = ui.painter().clone();
        glass(&p, rect, 18);
        let inner = rect.shrink2(vec2(16.0, 16.0));
        let Some(cur) = &st.current else {
            p.text(inner.center(), egui::Align2::CENTER_CENTER, "Nada sonando", reg(15.0), TEXT_FAINT);
            return;
        };
        p.text(inner.min, egui::Align2::LEFT_TOP, "Reproduciendo", bold(15.0), TEXT);
        // Con la letra abierta, portada más pequeña para dejar sitio
        let side = if self.right_tab_lyrics { inner.width().min(120.0) } else { inner.width() };
        let art_rect = Rect::from_min_size(inner.min + vec2(0.0, 32.0), vec2(side, side));
        let side = inner.width();
        let sh = egui::Shadow { offset: [0, 10], blur: 30, spread: 0, color: Color32::from_black_alpha(130) };
        p.add(sh.as_shape(art_rect, 12));
        let art = self.thumbs.get(&cur.id);
        theme::art(ui, art_rect, art.as_ref().map(|a| &a.square), 12);
        if st.loading {
            p.rect_filled(art_rect, 12, Color32::from_black_alpha(110));
            ui.put(Rect::from_center_size(art_rect.center(), vec2(36.0, 36.0)), egui::Spinner::new().size(36.0).color(Color32::WHITE));
        }
        let mut y = art_rect.max.y + 14.0;
        text_trunc(&p, pos2(inner.min.x, y), &cur.title, bold(21.0), TEXT, side);
        y += 30.0;
        text_trunc(&p, pos2(inner.min.x, y), &cur.artist, reg(14.5), TEXT_DIM, side);
        y += 34.0;

        // Pestañas: Cola | Letra
        let mut tx0 = inner.min.x;
        for (is_lyr, label) in [(false, "A continuación"), (true, "Letra")] {
            let g = p.layout_no_wrap(label.to_string(), bold(15.0), TEXT);
            let r = Rect::from_min_size(pos2(tx0, y - 2.0), g.size() + vec2(0.0, 6.0));
            let resp = ui.interact(r, Id::new(("rtab", is_lyr)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            let active = self.right_tab_lyrics == is_lyr;
            let col = if active { TEXT } else if resp.hovered() { TEXT_DIM } else { TEXT_FAINT };
            p.text(pos2(tx0, y), egui::Align2::LEFT_TOP, label, bold(15.0), col);
            if active {
                p.rect_filled(Rect::from_min_size(pos2(tx0, r.max.y), vec2(g.size().x, 2.0)), 1, self.accent);
            }
            if resp.clicked() {
                self.right_tab_lyrics = is_lyr;
            }
            tx0 += g.size().x + 18.0;
        }
        if !self.right_tab_lyrics && !st.queue.is_empty() {
            let r = Rect::from_min_size(pos2(inner.max.x - 64.0, y - 4.0), vec2(64.0, 26.0));
            let resp = ui.interact(r, Id::new("clearq"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            let col = if resp.hovered() { TEXT } else { TEXT_DIM };
            p.text(r.right_center(), egui::Align2::RIGHT_CENTER, "Vaciar", reg(13.0), col);
            if resp.clicked() {
                self.send(Cmd::ClearQueue);
            }
        }
        if self.right_tab_lyrics {
            y += 32.0;
            let lr = Rect::from_min_max(pos2(rect.min.x + 12.0, y), pos2(rect.max.x - 12.0, rect.max.y - 10.0));
            let cur = cur.clone();
            self.lyrics_view(ui, lr, &cur, st);
            return;
        }
        y += 28.0;
        let list_rect = Rect::from_min_max(pos2(rect.min.x + 8.0, y), pos2(rect.max.x - 8.0, rect.max.y - 10.0));
        let mut remove = None;
        let mut play_from = None;
        ui.scope_builder(UiBuilder::new().max_rect(list_rect), |ui| {
            egui::ScrollArea::vertical().id_salt("queue").auto_shrink([false, false]).show(ui, |ui| {
                if st.queue.is_empty() {
                    ui.add_space(4.0);
                    ui.label(egui::RichText::new("  La cola está vacía").color(TEXT_FAINT));
                }
                for (i, t) in st.queue.iter().enumerate() {
                    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 50.0), Sense::click());
                    if !ui.is_rect_visible(r) {
                        continue;
                    }
                    let hovered = ui.rect_contains_pointer(r);
                    let p = ui.painter();
                    if hovered {
                        p.rect_filled(r, 8, white(16));
                    }
                    let th = Rect::from_min_size(r.min + vec2(8.0, 7.0), vec2(36.0, 36.0));
                    let art = self.thumbs.get(&t.id);
                    theme::art(ui, th, art.as_ref().map(|a| &a.square), 5);
                    let tw = r.width() - 60.0 - if hovered { 30.0 } else { 0.0 };
                    text_trunc(p, r.min + vec2(52.0, 8.0), &t.title, bold(13.5), TEXT, tw);
                    text_trunc(p, r.min + vec2(52.0, 27.0), &t.artist, reg(12.0), TEXT_DIM, tw);
                    if hovered {
                        let xr = Rect::from_center_size(pos2(r.max.x - 18.0, r.center().y), vec2(28.0, 28.0));
                        ui.scope_builder(UiBuilder::new().max_rect(xr), |ui| {
                            if icon_button(ui, 28.0, Icon::Close, None).on_hover_text("Quitar").clicked() {
                                remove = Some(i);
                            }
                        });
                    }
                    if resp.double_clicked() {
                        play_from = Some(i);
                    }
                }
            });
        });
        if let Some(i) = remove {
            self.send(Cmd::RemoveFromQueue(i));
        } else if let Some(i) = play_from {
            // Saltar a esa canción conservando el resto de la cola
            let q = st.queue.clone();
            self.send(Cmd::PlayList(q, i));
        }
    }

    fn lyrics_view(&mut self, ui: &mut egui::Ui, rect: Rect, t: &Track, st: &Shared) {
        let ctx = ui.ctx().clone();
        let l = self.lyrics.get(t, &ctx);
        ui.scope_builder(UiBuilder::new().max_rect(rect), |ui| match l {
            lyrics::Lyrics::Loading => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(egui::RichText::new("Buscando letra…").color(TEXT_DIM));
                });
            }
            lyrics::Lyrics::None => {
                ui.label(egui::RichText::new("No se ha encontrado la letra de esta canción.").color(TEXT_FAINT));
            }
            lyrics::Lyrics::Plain(text) => {
                egui::ScrollArea::vertical().id_salt("lyr").auto_shrink([false, false]).show(ui, |ui| {
                    ui.label(egui::RichText::new(text).size(15.0).color(TEXT));
                });
            }
            lyrics::Lyrics::Synced(lines) => {
                let now = st.time + 0.25;
                let cur_i = lines.iter().rposition(|(tt, _)| *tt <= now);
                let mut seek = None;
                egui::ScrollArea::vertical().id_salt(("lyr", &t.id)).auto_shrink([false, false]).show(ui, |ui| {
                    ui.add_space(rect.height() * 0.3);
                    for (i, (tt, line)) in lines.iter().enumerate() {
                        let is_cur = Some(i) == cur_i;
                        let past = cur_i.is_some_and(|c| i < c);
                        let col = if is_cur { Color32::WHITE } else if past { TEXT_FAINT } else { TEXT_DIM };
                        let txt = if line.is_empty() { "♪".to_string() } else { line.clone() };
                        let r = ui.add(
                            egui::Label::new(egui::RichText::new(txt).font(bold(if is_cur { 19.0 } else { 17.0 })).color(col))
                                .wrap()
                                .sense(Sense::click()),
                        );
                        if r.clicked() {
                            seek = Some(*tt);
                        }
                        if is_cur && self.last_lyric_line != Some((t.id.clone(), i)) {
                            r.scroll_to_me(Some(Align::Center));
                            self.last_lyric_line = Some((t.id.clone(), i));
                        }
                        ui.add_space(6.0);
                    }
                    ui.add_space(rect.height() * 0.4);
                    ui.label(egui::RichText::new("Letras de LRCLIB").small().color(TEXT_FAINT));
                });
                if let Some(tt) = seek {
                    self.send(Cmd::Seek(tt));
                }
                // Repintar a tiempo para el cambio de línea
                if let Some(next) = lines.iter().find(|(tt, _)| *tt > now).map(|(tt, _)| *tt) {
                    if !st.paused {
                        ctx.request_repaint_after(std::time::Duration::from_secs_f64((next - now).clamp(0.05, 2.0)));
                    }
                }
            }
        });
    }

    // ---------------- Reproductor (abajo) ----------------

    fn player(&mut self, ui: &mut egui::Ui, rect: Rect, st: &Shared) {
        let p = ui.painter().clone();
        glass(&p, rect, 20);
        let cy = rect.center().y;

        // Izquierda: portada + título
        let left_w = (rect.width() * 0.28).min(340.0);
        if let Some(c) = &st.current {
            let th = Rect::from_min_size(pos2(rect.min.x + 12.0, cy - 28.0), vec2(56.0, 56.0));
            let art = self.thumbs.get(&c.id);
            theme::art(ui, th, art.as_ref().map(|a| &a.square), 8);
            let tw = left_w - 120.0;
            text_trunc(&p, pos2(th.max.x + 12.0, cy - 20.0), &c.title, bold(14.5), TEXT, tw);
            let hr = Rect::from_center_size(pos2(rect.min.x + left_w - 10.0, cy), vec2(32.0, 32.0));
            let liked = self.is_liked(&c.id);
            let c2 = c.clone();
            let mut toggle = false;
            ui.scope_builder(UiBuilder::new().max_rect(hr), |ui| {
                toggle = theme::heart_button(ui, 32.0, liked, self.accent)
                    .on_hover_text(if liked { "Quitar de Me gusta" } else { "Me gusta" })
                    .clicked();
            });
            if toggle {
                self.toggle_like(&c2);
            }
            let sub = st.error.clone().unwrap_or_else(|| c.artist.clone());
            let col = if st.error.is_some() { Color32::from_rgb(255, 120, 120) } else { TEXT_DIM };
            text_trunc(&p, pos2(th.max.x + 12.0, cy + 2.0), &sub, reg(12.5), col, tw);
        } else {
            let msg = st.error.clone().unwrap_or_else(|| "Nada sonando".into());
            let col = if st.error.is_some() { Color32::from_rgb(255, 120, 120) } else { TEXT_FAINT };
            text_trunc(&p, pos2(rect.min.x + 20.0, cy - 9.0), &msg, reg(13.5), col, left_w);
        }

        // Centro: controles
        let ctrl_w = (rect.width() * 0.42).clamp(320.0, 620.0);
        let ctrl = Rect::from_center_size(pos2(rect.center().x, cy), vec2(ctrl_w, rect.height() - 16.0));
        let buttons = Rect::from_center_size(pos2(ctrl.center().x, ctrl.min.y + 22.0), vec2(236.0, 42.0));
        ui.scope_builder(UiBuilder::new().max_rect(buttons).layout(Layout::left_to_right(Align::Center)), |ui| {
            ui.spacing_mut().item_spacing.x = 13.0;
            let sh = theme::toggle_button(ui, 34.0, Icon::Shuffle, st.shuffle, self.accent)
                .on_hover_text(if st.shuffle { "Aleatorio: activado" } else { "Aleatorio" });
            if sh.clicked() {
                self.data.shuffle = !st.shuffle;
                self.send(Cmd::SetShuffle(self.data.shuffle));
                self.persist();
            }
            if icon_button(ui, 34.0, Icon::Prev, None).clicked() {
                self.send(Cmd::Prev);
            }
            let icon = if st.paused || st.current.is_none() { Icon::Play } else { Icon::Pause };
            if icon_button(ui, 42.0, icon, Some(Color32::WHITE)).clicked() {
                self.send(Cmd::TogglePause);
            }
            if icon_button(ui, 34.0, Icon::Next, None).clicked() {
                self.send(Cmd::Next);
            }
            let tip = match st.repeat {
                Repeat::Off => "Repetir",
                Repeat::All => "Repetir: lista",
                Repeat::One => "Repetir: esta canción",
            };
            let rp = theme::toggle_button(ui, 34.0, Icon::Repeat, st.repeat != Repeat::Off, self.accent).on_hover_text(tip);
            if st.repeat == Repeat::One {
                let b = rp.rect.center() + vec2(8.0, -9.0);
                ui.painter().circle_filled(b, 6.0, self.accent);
                ui.painter().text(b, egui::Align2::CENTER_CENTER, "1", bold(9.0), Color32::BLACK);
            }
            if rp.clicked() {
                let next = match st.repeat {
                    Repeat::Off => Repeat::All,
                    Repeat::All => Repeat::One,
                    Repeat::One => Repeat::Off,
                };
                self.data.repeat = next;
                self.send(Cmd::SetRepeat(next));
                self.persist();
            }
        });
        let dur = st.duration.max(0.0);
        if !self.seeking {
            self.seek_val = st.time.min(dur);
        }
        let bar_y = ctrl.max.y - 12.0;
        p.text(pos2(ctrl.min.x + 36.0, bar_y), egui::Align2::RIGHT_CENTER, fmt_time(self.seek_val), reg(12.0), TEXT_DIM);
        p.text(pos2(ctrl.max.x - 36.0, bar_y), egui::Align2::LEFT_CENTER, fmt_time(dur), reg(12.0), TEXT_DIM);
        let bar = Rect::from_center_size(pos2(ctrl.center().x, bar_y), vec2(ctrl_w - 96.0, 16.0));
        ui.scope_builder(UiBuilder::new().max_rect(bar), |ui| {
            let (resp, v) = thin_slider(ui, self.seek_val, dur, bar.width(), self.accent);
            if let Some(v) = v {
                self.seek_val = v;
                self.seeking = true;
            }
            if resp.drag_stopped() || resp.clicked() {
                self.seeking = false;
                self.send(Cmd::Seek(self.seek_val));
            }
        });

        // Derecha: cola + volumen
        let right = Rect::from_min_max(pos2(rect.max.x - 370.0, cy - 18.0), pos2(rect.max.x - 16.0, cy + 18.0));
        ui.scope_builder(UiBuilder::new().max_rect(right).layout(Layout::right_to_left(Align::Center)), |ui| {
            let mut vol = self.data.volume;
            let (resp, v) = thin_slider(ui, vol, 100.0, 110.0, self.accent);
            if let Some(v) = v {
                vol = v;
                self.muted_volume = None;
                self.data.volume = vol;
                self.send(Cmd::SetVolume(vol));
            }
            if resp.drag_stopped() || resp.clicked() {
                self.persist();
            }
            let vic = if vol < 0.5 { Icon::Mute } else { Icon::Volume };
            if icon_button(ui, 32.0, vic, None).on_hover_text("Silenciar").clicked() {
                if let Some(prev) = self.muted_volume.take() {
                    self.data.volume = prev;
                } else {
                    self.muted_volume = Some(self.data.volume.max(5.0));
                    self.data.volume = 0.0;
                }
                self.send(Cmd::SetVolume(self.data.volume));
            }
            ui.add_space(6.0);
            let timer_active = st.sleep_left.is_some() || (st.speed - 1.0).abs() > 0.01;
            let tip = match st.sleep_left {
                Some(x) if x < 0.0 => "Se pausará al acabar esta canción".to_string(),
                Some(x) => format!("Se pausará en {} min", (x / 60.0).ceil() as i64),
                None => "Temporizador y velocidad".to_string(),
            };
            let tb = theme::toggle_button(ui, 32.0, Icon::Timer, timer_active, self.accent).on_hover_text(tip);
            egui::Popup::menu(&tb).show(|ui| {
                ui.label(egui::RichText::new("Temporizador").font(bold(14.0)).color(TEXT));
                for (label, v) in [("15 min", 15u32), ("30 min", 30), ("45 min", 45), ("1 hora", 60), ("Al acabar la canción", 0)] {
                    if ui.button(label).clicked() {
                        self.send(Cmd::SleepTimer(Some(v)));
                        ui.close();
                    }
                }
                if st.sleep_left.is_some() && ui.button("Cancelar temporizador").clicked() {
                    self.send(Cmd::SleepTimer(None));
                    ui.close();
                }
                ui.separator();
                ui.label(egui::RichText::new("Velocidad").font(bold(14.0)).color(TEXT));
                ui.horizontal(|ui| {
                    for v in [0.75, 1.0, 1.25, 1.5, 2.0] {
                        let sel = (st.speed - v).abs() < 0.01;
                        let txt = egui::RichText::new(format!("{v}x")).color(if sel { Color32::BLACK } else { TEXT });
                        let mut b = egui::Button::new(txt).corner_radius(12);
                        if sel {
                            b = b.fill(self.accent);
                        }
                        if ui.add(b).clicked() {
                            self.send(Cmd::SetSpeed(v));
                        }
                    }
                });
            });
            let eq_active = self.eq_open || self.data.eq.iter().any(|g| g.abs() > 0.05) || self.data.normalize;
            if theme::toggle_button(ui, 32.0, Icon::Eq, eq_active, self.accent).on_hover_text("Ecualizador").clicked() {
                self.eq_open = !self.eq_open;
            }
            let q = icon_button(ui, 32.0, Icon::Queue, None).on_hover_text("Mostrar cola");
            if self.show_queue {
                ui.painter().circle_filled(q.rect.center_bottom() + vec2(0.0, 2.0), 2.0, self.accent);
            }
            if q.clicked() {
                self.show_queue = !self.show_queue;
            }
            if icon_button(ui, 32.0, Icon::Mini, None).on_hover_text("Mini-reproductor").clicked() {
                let ctx = ui.ctx().clone();
                self.set_mini(&ctx, true);
            }
        });
    }

    // ---------------- Ecualizador ----------------

    fn eq_panel(&mut self, ctx: &egui::Context, player: Rect) {
        if !self.eq_open {
            return;
        }
        const PRESETS: [(&str, [f32; 10]); 7] = [
            ("Plano", [0.0; 10]),
            ("Graves+", [6.0, 5.0, 4.0, 2.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]),
            ("Reggaetón", [5.0, 4.5, 2.5, 0.0, -1.0, 0.0, 1.0, 2.0, 3.0, 3.0]),
            ("Pop", [-1.0, 1.0, 3.0, 4.0, 3.0, 0.0, -1.0, -1.0, 0.0, 1.0]),
            ("Electrónica", [4.0, 3.5, 1.0, 0.0, -2.0, 1.0, 0.0, 1.0, 3.0, 4.0]),
            ("Voces", [-2.0, -1.0, 0.0, 2.0, 4.0, 4.0, 3.0, 1.0, 0.0, -1.0]),
            ("Agudos+", [0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 3.0, 4.0, 5.0, 6.0]),
        ];
        let w = 470.0;
        let h = 336.0;
        let pos = pos2(player.max.x - w - 10.0, player.min.y - h - 10.0);
        let mut apply = false;
        let mut open = true;
        egui::Area::new(Id::new("eq_area")).fixed_pos(pos).order(egui::Order::Foreground).show(ctx, |ui| {
            let frame_rect = Rect::from_min_size(pos, vec2(w, h));
            glass(ui.painter(), frame_rect, 18);
            ui.painter().rect_filled(frame_rect, 18, Color32::from_rgba_unmultiplied(20, 20, 28, 238));
            ui.scope_builder(UiBuilder::new().max_rect(frame_rect.shrink(16.0)), |ui| {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Ecualizador").font(bold(18.0)).color(TEXT));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if icon_button(ui, 28.0, Icon::Close, None).clicked() {
                            open = false;
                        }
                    });
                });
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                    for (name, vals) in PRESETS {
                        let sel = self.data.eq == vals;
                        let txt = egui::RichText::new(name).size(13.0).color(if sel { Color32::BLACK } else { TEXT });
                        let mut b = egui::Button::new(txt).corner_radius(14);
                        if sel {
                            b = b.fill(self.accent);
                        }
                        if ui.add(b).clicked() {
                            self.data.eq = vals;
                            apply = true;
                        }
                    }
                });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    ui.spacing_mut().slider_width = 110.0;
                    for (i, f) in EQ_FREQS.iter().enumerate() {
                        ui.vertical(|ui| {
                            ui.set_width(39.0);
                            ui.vertical_centered(|ui| {
                                let g = self.data.eq[i];
                                ui.label(egui::RichText::new(format!("{:+.0}", g)).size(11.0).color(TEXT_DIM));
                                let r = ui.add(egui::Slider::new(&mut self.data.eq[i], -12.0..=12.0).vertical().show_value(false).step_by(0.5));
                                if r.drag_stopped() || (r.changed() && !r.dragged()) {
                                    apply = true;
                                }
                                if r.double_clicked() {
                                    self.data.eq[i] = 0.0;
                                    apply = true;
                                }
                                let label = if *f >= 1000 { format!("{}k", f / 1000) } else { f.to_string() };
                                ui.label(egui::RichText::new(label).size(11.0).color(TEXT_FAINT));
                            });
                        });
                    }
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.checkbox(&mut self.data.normalize, egui::RichText::new("Normalizar volumen").color(TEXT)).changed() {
                        apply = true;
                    }
                    ui.label(egui::RichText::new("(todas las canciones al mismo nivel)").size(11.5).color(TEXT_FAINT));
                });
            });
        });
        if apply {
            self.send(Cmd::SetFx { eq: self.data.eq, normalize: self.data.normalize });
            self.persist();
        }
        if !open {
            self.eq_open = false;
        }
    }

    // ---------------- Ajustes ----------------

    fn settings_modal(&mut self, ctx: &egui::Context) {
        if !self.settings_open {
            return;
        }
        let modal = egui::Modal::new(Id::new("settings_modal"))
            .frame(
                egui::Frame::new()
                    .fill(Color32::from_rgba_unmultiplied(30, 30, 40, 245))
                    .stroke(egui::Stroke::new(1.0, white(40)))
                    .corner_radius(18)
                    .inner_margin(22),
            )
            .show(ctx, |ui| {
                ui.set_width(480.0);
                let max_h = (ctx.content_rect().height() - 110.0).max(240.0);
                egui::ScrollArea::vertical().max_height(max_h).auto_shrink([false, true]).show(ui, |ui| {
                ui.label(egui::RichText::new("Ajustes").font(bold(22.0)).color(TEXT));
                ui.add_space(12.0);
                ui.label(egui::RichText::new("Estado en Discord").font(bold(16.0)).color(TEXT));
                ui.label(egui::RichText::new("Pega el «Application ID» de tu app de Discord. Déjalo vacío para desactivarlo.").color(TEXT_DIM));
                let r = ui.add(
                    egui::TextEdit::singleline(&mut self.data.discord_client_id)
                        .hint_text("Ej.: 1234567890123456789")
                        .desired_width(f32::INFINITY)
                        .margin(vec2(12.0, 10.0)),
                );
                if r.changed() {
                    self.data.discord_client_id.retain(|c| c.is_ascii_digit());
                    *self.discord_id.lock().unwrap() = self.data.discord_client_id.clone();
                    self.persist();
                }
                ui.add_space(4.0);
                egui::CollapsingHeader::new(egui::RichText::new("¿Cómo lo consigo? (1 minuto)").color(TEXT_DIM)).show(ui, |ui| {
                    ui.label("1. Entra en discord.com/developers/applications e inicia sesión.");
                    ui.label("2. «New Application» → nombre: Rustify → Create.");
                    ui.label("   (El nombre es lo que verán tus amigos: «Escuchando Rustify».)");
                    ui.label("3. Copia el «Application ID» y pégalo aquí.");
                    ui.hyperlink_to("Abrir el portal de Discord", "https://discord.com/developers/applications");
                });
                ui.add_space(14.0);
                ui.label(egui::RichText::new("Ventana").font(bold(16.0)).color(TEXT));
                if ui
                    .checkbox(&mut self.data.close_to_tray, "Al cerrar, seguir sonando en la bandeja del sistema")
                    .changed()
                {
                    self.persist();
                }
                ui.label(egui::RichText::new("Para salir del todo: clic derecho en el icono de la bandeja → Salir.").small().color(TEXT_FAINT));
                if ui.checkbox(&mut self.data.autostart, "Iniciar Rustify con Windows (abre directo en la bandeja)").changed() {
                    set_autostart(self.data.autostart);
                    self.persist();
                }
                ui.add_space(14.0);
                ui.label(egui::RichText::new("Reproducción").font(bold(16.0)).color(TEXT));
                if ui.checkbox(&mut self.data.autoplay, "Radio automática: al acabar la cola, seguir con canciones parecidas").changed() {
                    self.send(Cmd::SetAutoplay(self.data.autoplay));
                    self.persist();
                }
                ui.add_space(6.0);
                let mut fade = self.data.fade_secs as f32;
                if ui.add(egui::Slider::new(&mut fade, 0.0..=10.0).step_by(1.0).text("Fundido entre canciones (s)")).changed() {
                    self.data.fade_secs = fade as f64;
                    self.send(Cmd::SetFade(self.data.fade_secs));
                    self.persist();
                }
                ui.label(egui::RichText::new("La canción baja de volumen al final y la siguiente entra suave. 0 = desactivado.").small().color(TEXT_FAINT));
                ui.add_space(14.0);
                ui.label(egui::RichText::new("Atajos de teclado").font(bold(16.0)).color(TEXT));
                for line in [
                    "Espacio: play / pausa",
                    "← / →: retroceder / avanzar 5 s",
                    "Ctrl + ← / →: canción anterior / siguiente",
                    "↑ / ↓: volumen",
                    "M: silenciar",
                    "L: me gusta · S: aleatorio · R: repetir",
                    "Ctrl + F: buscar",
                ] {
                    ui.label(egui::RichText::new(line).color(TEXT_DIM));
                }
                ui.add_space(14.0);
                ui.label(egui::RichText::new("Actualizaciones").font(bold(16.0)).color(TEXT));
                if ui.checkbox(&mut self.data.check_updates, "Buscar actualizaciones al abrir Rustify").changed() {
                    self.persist();
                }
                let ctx2 = ui.ctx().clone();
                match self.updater.state.clone() {
                    updater::State::Checking => {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(egui::RichText::new("Buscando…").color(TEXT_DIM));
                        });
                    }
                    updater::State::Downloading(i) => {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(egui::RichText::new(format!("Descargando la versión {}… Rustify se cerrará y se volverá a abrir solo.", i.version)).color(TEXT_DIM));
                        });
                    }
                    updater::State::Available(i) => {
                        ui.label(egui::RichText::new(format!("Hay una versión nueva: {} (tienes la {})", i.version, updater::VERSION)).color(Color32::from_rgb(30, 215, 96)));
                        if !i.notes.is_empty() {
                            ui.label(egui::RichText::new(i.notes.lines().take(6).collect::<Vec<_>>().join("\n")).small().color(TEXT_DIM));
                        }
                        if ui.add(egui::Button::new("Actualizar ahora").corner_radius(18).min_size(vec2(150.0, 34.0))).clicked() {
                            self.updater.install(&ctx2);
                        }
                    }
                    updater::State::UpToDate => {
                        ui.label(egui::RichText::new("Estás al día.").color(TEXT_DIM));
                    }
                    updater::State::Error(e) => {
                        ui.colored_label(Color32::from_rgb(255, 120, 120), format!("No se pudo actualizar: {e}"));
                    }
                    updater::State::Idle => {}
                }
                if !matches!(self.updater.state, updater::State::Checking | updater::State::Downloading(_) | updater::State::Available(_))
                    && ui.add(egui::Button::new("Buscar ahora").corner_radius(18).min_size(vec2(120.0, 30.0))).clicked()
                {
                    self.updater.check(&ctx2, false);
                }
                ui.add_space(14.0);
                ui.label(egui::RichText::new("Si algo falla").font(bold(16.0)).color(TEXT));
                ui.label(egui::RichText::new("Copia un informe (versión, sistema y registro de errores) para pegármelo y poder arreglarlo.").color(TEXT_DIM));
                let copied = self.report_copied.map(|t| t.elapsed().as_secs() < 3).unwrap_or(false);
                if ui.add(egui::Button::new(if copied { "¡Copiado!" } else { "Copiar informe de errores" }).corner_radius(18).min_size(vec2(200.0, 32.0))).clicked() {
                    ui.ctx().copy_text(log::report(updater::VERSION));
                    self.report_copied = Some(Instant::now());
                }
                if copied {
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
                }
                ui.add_space(14.0);
                ui.label(egui::RichText::new("Acerca de").font(bold(16.0)).color(TEXT));
                ui.label(egui::RichText::new(format!("Rustify {} · Hecho por Juanfran", updater::VERSION)).color(TEXT));
                ui.hyperlink_to("Código y descargas en GitHub", updater::REPO_URL);
                ui.add_space(16.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.add(egui::Button::new("Cerrar").corner_radius(18).min_size(vec2(90.0, 36.0))).clicked() {
                        self.settings_open = false;
                    }
                });
                });
            });
        if modal.should_close() {
            self.settings_open = false;
        }
    }

    // ---------------- Mini-reproductor ----------------

    fn mini_ui(&mut self, ui: &mut egui::Ui, screen: Rect, st: &Shared) {
        let ctx = ui.ctx().clone();
        let card = screen.shrink(6.0);
        let p = ui.painter().clone();
        glass(&p, card, 16);
        let art_side = (card.height() - 20.0).min(96.0);
        let art_rect = Rect::from_min_size(card.min + vec2(10.0, (card.height() - art_side) / 2.0), vec2(art_side, art_side));
        let art = st.current.as_ref().and_then(|c| self.thumbs.get(&c.id));
        theme::art(ui, art_rect, art.as_ref().map(|a| &a.square), 8);
        let x = art_rect.max.x + 12.0;
        let tw = card.max.x - x - 40.0;
        if let Some(c) = &st.current {
            text_trunc(&p, pos2(x, card.min.y + 12.0), &c.title, bold(14.5), TEXT, tw);
            text_trunc(&p, pos2(x, card.min.y + 32.0), &c.artist, reg(12.5), TEXT_DIM, tw);
        } else {
            text_trunc(&p, pos2(x, card.min.y + 14.0), "Nada sonando", reg(14.0), TEXT_FAINT, tw);
        }
        // Volver al tamaño normal
        let ex = Rect::from_center_size(pos2(card.max.x - 20.0, card.min.y + 20.0), vec2(28.0, 28.0));
        if theme::icon_button_at(ui, ex, Id::new("mini_expand"), Icon::Expand, false).on_hover_text("Ventana completa").clicked() {
            self.set_mini(&ctx, false);
        }
        // Controles
        let ctrl = Rect::from_min_size(pos2(x - 4.0, card.max.y - 66.0), vec2(130.0, 38.0));
        ui.scope_builder(UiBuilder::new().max_rect(ctrl).layout(Layout::left_to_right(Align::Center)), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if icon_button(ui, 30.0, Icon::Prev, None).clicked() {
                self.send(Cmd::Prev);
            }
            let icon = if st.paused || st.current.is_none() { Icon::Play } else { Icon::Pause };
            if icon_button(ui, 36.0, icon, Some(Color32::WHITE)).clicked() {
                self.send(Cmd::TogglePause);
            }
            if icon_button(ui, 30.0, Icon::Next, None).clicked() {
                self.send(Cmd::Next);
            }
        });
        // Progreso
        let bar = Rect::from_min_size(pos2(x, card.max.y - 22.0), vec2(card.max.x - x - 14.0, 16.0));
        let dur = st.duration.max(0.0);
        if !self.seeking {
            self.seek_val = st.time.min(dur);
        }
        ui.scope_builder(UiBuilder::new().max_rect(bar), |ui| {
            let (resp, v) = thin_slider(ui, self.seek_val, dur, bar.width(), self.accent);
            if let Some(v) = v {
                self.seek_val = v;
                self.seeking = true;
            }
            if resp.drag_stopped() || resp.clicked() {
                self.seeking = false;
                self.send(Cmd::Seek(self.seek_val));
            }
        });
    }

    // ---------------- Importar de Spotify ----------------

    fn import_modal(&mut self, ctx: &egui::Context) {
        if !self.import_open {
            return;
        }
        let st = self.import.lock().unwrap().clone();
        let modal = egui::Modal::new(Id::new("import_modal"))
            .frame(
                egui::Frame::new()
                    .fill(Color32::from_rgba_unmultiplied(30, 30, 40, 245))
                    .stroke(egui::Stroke::new(1.0, white(40)))
                    .corner_radius(18)
                    .inner_margin(22),
            )
            .show(ctx, |ui| {
                ui.set_width(460.0);
                // En pantallas bajas se desplaza el contenido; los botones quedan siempre a la vista
                let max_h = (ctx.content_rect().height() - 130.0).max(120.0);
                egui::ScrollArea::vertical().id_salt("import_body").max_height(max_h).auto_shrink([false, true]).show(ui, |ui| {
                ui.label(egui::RichText::new("Importar de Spotify").font(bold(22.0)).color(TEXT));
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new("Pega el enlace de una playlist o álbum público, o enlaces de canciones (uno por línea). Cada canción se buscará en YouTube.")
                        .color(TEXT_DIM),
                );
                ui.add_space(10.0);
                links_box(ui, &mut self.import_link, !st.running);
                ui.add_space(6.0);
                egui::CollapsingHeader::new(egui::RichText::new("¿Playlist de más de 100 canciones?").color(TEXT_DIM)).show(ui, |ui| {
                    ui.label("Spotify solo deja leer 100 canciones por enlace de playlist.");
                    ui.label("Para pasarlas todas: en Spotify abre la playlist, pulsa Ctrl+A y Ctrl+C,");
                    ui.label("y pega aquí con Ctrl+V. Se leerán todas, sean las que sean.");
                    ui.label("También puedes importar por partes y elegir «Añadir a» la misma playlist.");
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Guardar en:").color(TEXT_DIM));
                    let names: Vec<String> = self.data.playlists.iter().map(|p| p.name.clone()).collect();
                    let current = self.import_target.filter(|&i| i < names.len()).map(|i| format!("Añadir a «{}»", names[i])).unwrap_or_else(|| "Playlist nueva".into());
                    ui.add_enabled_ui(!st.running, |ui| {
                        egui::ComboBox::from_id_salt("import_target").selected_text(current).width(300.0).show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.import_target, None, "Playlist nueva");
                            for (i, n) in names.iter().enumerate() {
                                ui.selectable_value(&mut self.import_target, Some(i), format!("Añadir a «{n}»"));
                            }
                        });
                    });
                });
                ui.add_space(10.0);
                if st.running {
                    let label = if st.total == 0 && st.reading_total > 0 {
                        format!("Leyendo canciones de Spotify {}/{}…", st.reading, st.reading_total)
                    } else if st.total == 0 {
                        "Leyendo la playlist de Spotify…".to_string()
                    } else {
                        format!("«{}»: buscando {}/{} en YouTube…", st.name, st.done, st.total)
                    };
                    ui.label(egui::RichText::new(label).color(TEXT));
                    let f = if st.total > 0 {
                        st.done as f32 / st.total as f32
                    } else if st.reading_total > 0 {
                        st.reading as f32 / st.reading_total as f32
                    } else {
                        0.0
                    };
                    ui.add(egui::ProgressBar::new(f).fill(self.accent).desired_height(6.0));
                    ui.label(egui::RichText::new("Puedes cerrar esta ventana; sigue en segundo plano.").small().color(TEXT_FAINT));
                } else if st.finished {
                    if let Some(e) = &st.error {
                        ui.colored_label(Color32::from_rgb(255, 120, 120), e);
                    } else {
                        let found = st.results.iter().filter(|r| r.is_some()).count();
                        ui.label(
                            egui::RichText::new(format!("Listo: «{}» con {found} de {} canciones.", st.name, st.total))
                                .color(TEXT),
                        );
                        if found < st.total {
                            ui.label(egui::RichText::new("Las que faltan no se encontraron en YouTube.").small().color(TEXT_FAINT));
                        }
                        if st.unreadable > 0 {
                            ui.label(egui::RichText::new(format!("{} enlaces de canciones no se pudieron leer.", st.unreadable)).small().color(TEXT_FAINT));
                        }
                    }
                }
                });
                ui.add_space(14.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let can = !st.running && spotify::looks_importable(&self.import_link);
                    let imp = ui.add_enabled(
                        can,
                        egui::Button::new(egui::RichText::new("Importar").font(bold(14.5)).color(Color32::BLACK))
                            .fill(Color32::from_rgb(30, 215, 96))
                            .corner_radius(18)
                            .min_size(vec2(110.0, 36.0)),
                    );
                    if imp.clicked() {
                        self.import_saved = false;
                        let c = ctx.clone();
                        spotify::start_import(self.import_link.trim().to_string(), self.import.clone(), move || c.request_repaint());
                    }
                    if ui.add(egui::Button::new("Cerrar").corner_radius(18).min_size(vec2(90.0, 36.0))).clicked() {
                        self.import_open = false;
                    }
                    if !self.import_link.is_empty() && !can && !st.running {
                        ui.label(egui::RichText::new("No veo enlaces de Spotify").small().color(Color32::from_rgb(255, 150, 120)));
                    }
                });
            });
        if modal.should_close() && !st.running {
            self.import_open = false;
        }
    }
}

/// Cuadro para pegar enlaces de Spotify. Mide siempre lo mismo: si no caben, se desplaza por dentro.
fn links_box(ui: &mut egui::Ui, text: &mut String, enabled: bool) {
    const ROWS: usize = 5;
    let height = ui.text_style_height(&egui::TextStyle::Body) * ROWS as f32;
    let frame = egui::Frame::new()
        .fill(ui.visuals().text_edit_bg_color())
        .corner_radius(ui.visuals().widgets.inactive.corner_radius)
        .inner_margin(egui::Margin::symmetric(12, 10))
        .show(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("import_links")
                .min_scrolled_height(height)
                .max_height(height)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let edit = egui::TextEdit::multiline(text)
                        .hint_text("https://open.spotify.com/playlist/…")
                        .frame(egui::Frame::NONE)
                        .desired_rows(ROWS)
                        .desired_width(f32::INFINITY);
                    // Solo se desactiva el texto: la lista se puede seguir recorriendo mientras importa
                    ui.add_enabled(enabled, edit).has_focus()
                })
                .inner
        });
    if frame.inner {
        let v = ui.visuals();
        ui.painter().rect_stroke(frame.response.rect, v.widgets.inactive.corner_radius, v.selection.stroke, egui::StrokeKind::Inside);
    }
}

fn window_hwnd(cc: &eframe::CreationContext<'_>) -> Option<usize> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match cc.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(h) => Some(h.hwnd.get() as usize),
        _ => None,
    }
}

#[cfg(windows)]
fn show_window(hwnd: Option<usize>, ctx: &egui::Context) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SetForegroundWindow, ShowWindow, SW_RESTORE, SW_SHOW};
    eco_mode(false);
    if let Some(h) = hwnd {
        unsafe {
            ShowWindow(h as _, SW_SHOW);
            ShowWindow(h as _, SW_RESTORE);
            SetForegroundWindow(h as _);
        }
    }
    ctx.request_repaint();
}

/// Con la ventana en la bandeja, Windows ejecuta Rustify en modo eficiencia (menos CPU y batería).
/// El audio lo lleva mpv, que es otro proceso y no se ve afectado.
#[cfg(windows)]
fn eco_mode(on: bool) {
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, ProcessPowerThrottling, SetProcessInformation, PROCESS_POWER_THROTTLING_CURRENT_VERSION, PROCESS_POWER_THROTTLING_EXECUTION_SPEED, PROCESS_POWER_THROTTLING_STATE};
    let st = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
        StateMask: if on { PROCESS_POWER_THROTTLING_EXECUTION_SPEED } else { 0 },
    };
    // SAFETY: estructura válida y tamaño correcto.
    unsafe {
        SetProcessInformation(GetCurrentProcess(), ProcessPowerThrottling, &st as *const _ as *const _, std::mem::size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32);
    }
}

#[cfg(windows)]
fn hide_window(hwnd: Option<usize>) {
    eco_mode(true);
    use windows_sys::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_HIDE};
    if let Some(h) = hwnd {
        unsafe {
            ShowWindow(h as _, SW_HIDE);
        }
    }
}

/// Icono de la bandeja: círculo rosa con un triángulo de play.
#[cfg(windows)]
fn tray_rgba() -> Vec<u8> {
    let mut v = vec![0u8; 32 * 32 * 4];
    for y in 0..32 {
        for x in 0..32 {
            let (fx, fy) = (x as f32 + 0.5 - 16.0, y as f32 + 0.5 - 16.0);
            let d = (fx * fx + fy * fy).sqrt();
            let a = (15.5 - d).clamp(0.0, 1.0);
            let in_tri = fx > -5.0 && fx < 8.0 && fy.abs() < (8.0 - fx) * 0.62;
            let (r, g, b) = if in_tri { (255, 255, 255) } else { (255, 77, 121) };
            let i = (y * 32 + x) * 4;
            v[i..i + 4].copy_from_slice(&[r, g, b, (a * 255.0) as u8]);
        }
    }
    v
}

/// Actualiza yt-dlp.exe (si está junto a Rustify) al abrir la app, sin ventanas.
fn update_ytdlp_in_background() {
    let bin = yt::find_bin("yt-dlp");
    if !bin.is_absolute() {
        return; // instalado con Scoop/pip: que lo actualice su gestor
    }
    std::thread::spawn(move || {
        let _ = yt::quiet_command(&bin).arg("-U").output();
    });
}

#[derive(Default)]
struct DlState {
    pending: usize,
    active: Option<String>,
    done_ids: Vec<String>,
    failed: usize,
}

fn scan_offline() -> std::collections::HashSet<String> {
    let mut set = std::collections::HashSet::new();
    if let Some(d) = store::offline_dir() {
        if let Ok(rd) = std::fs::read_dir(d) {
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().to_string();
                if let Some((id, _)) = name.rsplit_once('.') {
                    if id.len() == 11 && !name.ends_with(".part") {
                        set.insert(id.to_string());
                    }
                }
            }
        }
    }
    set
}

/// Hilo que descarga canciones de una en una para escuchar sin internet.
fn start_downloader(ctx: egui::Context) -> (Arc<Mutex<DlState>>, Sender<Track>) {
    let st = Arc::new(Mutex::new(DlState::default()));
    let (tx, rx) = mpsc::channel::<Track>();
    let st2 = st.clone();
    std::thread::spawn(move || {
        while let Ok(t) = rx.recv() {
            if store::offline_file(&t.id).is_some() {
                let mut s = st2.lock().unwrap();
                s.pending = s.pending.saturating_sub(1);
                s.done_ids.push(t.id.clone());
                continue;
            }
            st2.lock().unwrap().active = Some(t.title.clone());
            ctx.request_repaint();
            let Some(dir) = store::offline_dir() else { continue };
            let r = yt::download(&t, &dir);
            let mut s = st2.lock().unwrap();
            s.pending = s.pending.saturating_sub(1);
            s.active = None;
            match r {
                Ok(_) => s.done_ids.push(t.id.clone()),
                Err(e) => {
                    s.failed += 1;
                    log::log(&format!("Descarga fallida {}: {e}", t.id));
                }
            }
            drop(s);
            ctx.request_repaint();
        }
    });
    (st, tx)
}

fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

static DISABLED: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();

fn enabled(step: &str) -> bool {
    !DISABLED.get().is_some_and(|d| d.iter().any(|x| x == step))
}

fn window_icon() -> egui::IconData {
    let img = image::load_from_memory(include_bytes!("../assets/icon.png"))
        .map(|i| i.resize(128, 128, image::imageops::FilterType::Triangle).to_rgba8())
        .ok();
    match img {
        Some(i) => egui::IconData { width: i.width(), height: i.height(), rgba: i.into_raw() },
        None => egui::IconData::default(),
    }
}

fn rand_index(n: usize) -> usize {
    if n == 0 {
        return 0;
    }
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    (t as usize ^ (t >> 17) as usize) % n
}

fn hour_now() -> u32 {
    // Hora local aproximada sin dependencias: UTC + desplazamiento de Madrid (CET/CEST simplificado)
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let day = (secs / 86400) % 365;
    let offset = if (85..300).contains(&day) { 2 } else { 1 };
    ((secs / 3600 + offset) % 24) as u32
}

impl Drop for App {
    fn drop(&mut self) {
        // El motor guarda la sesión, cierra mpv y termina el programa
        let _ = self.tx.send(Cmd::Quit);
        std::thread::sleep(std::time::Duration::from_millis(1500));
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.frames += 1;
        // Arranque con Windows: tras dibujar el primer cuadro, la ventana se esconde en la bandeja.
        #[cfg(windows)]
        if self.frames >= 3 && self.tray.is_some() && HIDE_AT_START.swap(false, std::sync::atomic::Ordering::Relaxed) {
            hide_window(self.hwnd);
        }
        if self.frames == 1 {
            log::step("primer dibujo");
        } else if self.frames == 2 {
            log::ok("primer dibujo");
            // Este modo gráfico funciona en este PC: recordarlo y avisar al vigilante
            if let (Some(m), Some(p)) = (MODE.get(), mode_file()) {
                let _ = std::fs::write(p, m);
            }
            if let Some(r) = ready_file() {
                let _ = std::fs::write(r, "1");
            }
        }
        self.thumbs.poll(&ctx);
        self.poll_search();
        self.poll_artist();
        self.poll_import();
        let st = self.shared.lock().map(|s| s.clone()).unwrap_or_default();
        self.count_play(&st);
        self.poll_downloads();
        if !self.update_started {
            self.update_started = true;
            if self.data.check_updates {
                self.updater.check(&ctx, true);
            }
        }
        if self.updater.poll() {
            // El instalador ya está en marcha: cerramos para que pueda reemplazar los archivos.
            self.send(Cmd::Quit);
            std::process::exit(0);
        }

        // Atajos de teclado (si no se está escribiendo)
        if ctx.memory(|m| m.focused().is_none()) {
            use egui::Key;
            let (space, left, right, up, down, m, ctrl) = ctx.input(|i| {
                (
                    i.key_pressed(Key::Space),
                    i.key_pressed(Key::ArrowLeft),
                    i.key_pressed(Key::ArrowRight),
                    i.key_pressed(Key::ArrowUp),
                    i.key_pressed(Key::ArrowDown),
                    i.key_pressed(Key::M),
                    i.modifiers.command,
                )
            });
            if space {
                self.send(Cmd::TogglePause);
            }
            if ctrl && right {
                self.send(Cmd::Next);
            } else if ctrl && left {
                self.send(Cmd::Prev);
            } else if right && st.duration > 0.0 {
                self.send(Cmd::Seek((st.time + 5.0).min(st.duration - 0.5)));
            } else if left {
                self.send(Cmd::Seek((st.time - 5.0).max(0.0)));
            }
            if up || down {
                let v = (self.data.volume + if up { 5.0 } else { -5.0 }).clamp(0.0, 100.0);
                self.data.volume = v;
                self.send(Cmd::SetVolume(v));
                self.persist();
            }
            let (key_l, key_s, key_r) = ctx.input(|i| (i.key_pressed(Key::L), i.key_pressed(Key::S), i.key_pressed(Key::R)));
            if key_l {
                if let Some(t) = st.current.clone() {
                    self.toggle_like(&t);
                }
            }
            if key_s {
                self.data.shuffle = !self.data.shuffle;
                self.send(Cmd::SetShuffle(self.data.shuffle));
                self.persist();
            }
            if key_r {
                self.data.repeat = match self.data.repeat {
                    Repeat::Off => Repeat::All,
                    Repeat::All => Repeat::One,
                    Repeat::One => Repeat::Off,
                };
                self.send(Cmd::SetRepeat(self.data.repeat));
                self.persist();
            }
            if m {
                if let Some(prev) = self.muted_volume.take() {
                    self.data.volume = prev;
                } else {
                    self.muted_volume = Some(self.data.volume.max(5.0));
                    self.data.volume = 0.0;
                }
                self.send(Cmd::SetVolume(self.data.volume));
            }
        }
        if ctx.input(|i| i.modifiers.command && i.key_pressed(egui::Key::F)) {
            self.focus_search = true;
        }
        if self.pending_search {
            self.pending_search = false;
            self.start_search(&ctx);
        }

        // Cerrar con la X: esconder en la bandeja y seguir sonando
        #[cfg(windows)]
        if ctx.input(|i| i.viewport().close_requested()) && self.data.close_to_tray && self.tray.is_some() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            hide_window(self.hwnd);
        }

        let screen = ui.max_rect();
        self.paint_background(ui, screen, &st);
        if self.mini {
            self.mini_ui(ui, screen, &st);
            return;
        }

        let m = 10.0;
        let top = Rect::from_min_max(screen.min + vec2(m + 4.0, m), pos2(screen.max.x - m - 4.0, screen.min.y + m + 52.0));
        let player = Rect::from_min_max(pos2(screen.min.x + m, screen.max.y - m - 86.0), screen.max - vec2(m, m));
        let mid_top = top.max.y + m;
        let mid_bot = player.min.y - m;
        let lib_w = 280.0;
        let right_on = self.show_queue && screen.width() >= 1050.0;
        let right_w = if right_on { 320.0 } else { 0.0 };
        let lib = Rect::from_min_max(pos2(screen.min.x + m, mid_top), pos2(screen.min.x + m + lib_w, mid_bot));
        let right = Rect::from_min_max(pos2(screen.max.x - m - right_w, mid_top), pos2(screen.max.x - m, mid_bot));
        let center_max_x = if right_on { right.min.x - m } else { screen.max.x - m };
        let center = Rect::from_min_max(pos2(lib.max.x + m, mid_top), pos2(center_max_x, mid_bot));

        self.top_bar(ui, top);
        self.library(ui, lib);
        self.center(ui, center, &st);
        if right_on {
            self.now_playing(ui, right, &st);
        }
        self.player(ui, player, &st);
        self.eq_panel(&ctx, player);
        self.settings_modal(&ctx);
        self.import_modal(&ctx);
        if let Some(n) = &self.hotkey_note {
            ui.painter().text(
                pos2(lib.min.x + 14.0, lib.max.y - 14.0),
                egui::Align2::LEFT_BOTTOM,
                n,
                reg(11.0),
                TEXT_FAINT,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Alto que ocupa el cuadro de enlaces tras varios fotogramas.
    fn links_box_height(links: usize, enabled: bool) -> f32 {
        let ctx = egui::Context::default();
        let mut text = "https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT?si=abcdef0123456789\n".repeat(links);
        let mut h = 0.0;
        for _ in 0..3 {
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(900.0, 560.0))), ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| {
                ui.set_width(460.0);
                h = ui.scope(|ui| links_box(ui, &mut text, enabled)).response.rect.height();
            });
            out.textures_delta.clear();
        }
        h
    }

    #[test]
    fn links_box_does_not_grow() {
        for enabled in [true, false] {
            let empty = links_box_height(0, enabled);
            assert!(empty > 60.0, "cuadro demasiado bajo: {empty}");
            for n in [1, 5, 100, 1000] {
                let h = links_box_height(n, enabled);
                assert!((h - empty).abs() < 0.5, "con {n} enlaces mide {h}, vacío {empty}");
            }
        }
    }
}

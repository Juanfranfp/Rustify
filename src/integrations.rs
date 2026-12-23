//! Integraciones en segundo plano (funcionan aunque la ventana esté oculta):
//! - Controles multimedia de Windows (SMTC): cuadro de volumen, pantalla de bloqueo, teclas multimedia.
//!   En Linux, lo mismo con MPRIS (ver linux.rs).
//! - Estado de Discord: "Escuchando canción – artista".

use crate::engine::{Cmd, Shared};
use discord_rich_presence::activity::{Activity, ActivityType, Assets, StatusDisplayType, Timestamps};
use discord_rich_presence::{DiscordIpc, DiscordIpcClient};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub fn cover_url(id: &str) -> String {
    format!("https://i.ytimg.com/vi/{id}/hqdefault.jpg")
}

/// Lanza el hilo de integraciones. `hwnd` = ventana principal (Windows).
/// Devuelve true si los controles de Windows se activaron.
pub fn start(
    shared: Arc<Mutex<Shared>>,
    tx: Sender<Cmd>,
    discord_id: Arc<Mutex<String>>,
    #[allow(unused_variables)] hwnd: Option<usize>,
    #[allow(unused_variables)] ctx: &eframe::egui::Context,
    #[allow(unused_variables)] media: bool,
) -> bool {
    #[cfg(windows)]
    let smtc = hwnd.and_then(|h| smtc::Smtc::new(h, tx.clone()));
    #[cfg(target_os = "linux")]
    let smtc = if media { crate::linux::Mpris::new(shared.clone(), tx.clone()) } else { None };
    #[cfg(target_os = "linux")]
    if let Some(m) = &smtc {
        m.set_window(hwnd, ctx.clone());
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    let smtc: Option<()> = None;
    let smtc_ok = smtc.is_some();
    let _ = &tx;

    std::thread::Builder::new()
        .name("integraciones".into())
        .spawn(move || {
            #[allow(unused_mut)]
            let mut smtc = smtc;
            let mut discord = Discord::default();
            loop {
                std::thread::sleep(Duration::from_millis(500));
                let st = match shared.lock() {
                    Ok(s) => s.clone(),
                    Err(_) => return,
                };
                #[cfg(any(windows, target_os = "linux"))]
                if let Some(s) = smtc.as_mut() {
                    s.update(&st);
                }
                #[cfg(not(any(windows, target_os = "linux")))]
                let _ = &mut smtc;
                let id = discord_id.lock().map(|s| s.trim().to_string()).unwrap_or_default();
                discord.update(&id, &st);
            }
        })
        .ok();
    smtc_ok
}

// ---------------- Discord ----------------

#[derive(Default)]
struct Discord {
    client: Option<DiscordIpcClient>,
    client_id: String,
    last_try: Option<Instant>,
    /// (id canción, en pausa, segundo de inicio aproximado)
    shown: Option<(String, bool, i64)>,
}

impl Discord {
    fn update(&mut self, client_id: &str, st: &Shared) {
        if client_id.is_empty() || !client_id.chars().all(|c| c.is_ascii_digit()) {
            self.disconnect();
            self.client_id.clear();
            return;
        }
        if client_id != self.client_id {
            self.disconnect();
            self.client_id = client_id.to_string();
            self.last_try = None;
        }
        if self.client.is_none() {
            // Discord cerrado: reintentar cada 15 s sin molestar
            if self.last_try.is_some_and(|t| t.elapsed() < Duration::from_secs(15)) {
                return;
            }
            self.last_try = Some(Instant::now());
            let mut c = DiscordIpcClient::new(client_id);
            if c.connect().is_err() {
                return;
            }
            self.client = Some(c);
            self.shown = None;
        }

        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let want = st.current.as_ref().map(|t| {
            let paused = st.paused || st.loading;
            (t.id.clone(), paused, now - st.time as i64)
        });
        // No reenviar si nada importante ha cambiado (deriva de ±2 s tolerada)
        let same = match (&want, &self.shown) {
            (Some(a), Some(b)) => a.0 == b.0 && a.1 == b.1 && (a.2 - b.2).abs() <= 2,
            (None, None) => true,
            _ => false,
        };
        if same {
            return;
        }
        let Some(client) = self.client.as_mut() else { return };
        let res = match (&st.current, &want) {
            (Some(t), Some((_, false, start))) => {
                let cover = cover_url(&t.id);
                let mut ts = Timestamps::new().start(*start);
                if st.duration > 0.0 {
                    ts = ts.end(*start + st.duration as i64);
                }
                let act = Activity::new()
                    .activity_type(ActivityType::Listening)
                    .status_display_type(StatusDisplayType::Details)
                    .details(t.title.as_str())
                    .state(t.artist.as_str())
                    .timestamps(ts)
                    .assets(Assets::new().large_image(cover.as_str()).large_text(t.title.as_str()));
                client.set_activity(act)
            }
            // En pausa o sin nada: quitar el estado (como Spotify)
            _ => client.clear_activity(),
        };
        if res.is_err() {
            self.disconnect();
            return;
        }
        self.shown = want;
    }

    fn disconnect(&mut self) {
        if let Some(mut c) = self.client.take() {
            let _ = c.clear_activity();
            let _ = c.close();
        }
        self.shown = None;
    }
}

// ---------------- Controles multimedia de Windows ----------------

#[cfg(windows)]
mod smtc {
    use super::cover_url;
    use crate::engine::{Cmd, Shared};
    use souvlaki::{MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig};
    use std::sync::mpsc::Sender;
    use std::time::Duration;

    pub struct Smtc {
        controls: MediaControls,
        meta_id: Option<String>,
        last_state: Option<(bool, i64)>,
    }

    impl Smtc {
        pub fn new(hwnd: usize, tx: Sender<Cmd>) -> Option<Self> {
            let cfg = PlatformConfig {
                display_name: "Rustify",
                dbus_name: "rustify",
                hwnd: Some(hwnd as *mut std::ffi::c_void),
            };
            let mut controls = MediaControls::new(cfg).ok()?;
            let tx = std::sync::Mutex::new(tx);
            controls
                .attach(move |e: MediaControlEvent| {
                    let cmd = match e {
                        MediaControlEvent::Play | MediaControlEvent::Pause | MediaControlEvent::Toggle => Cmd::TogglePause,
                        MediaControlEvent::Next => Cmd::Next,
                        MediaControlEvent::Previous => Cmd::Prev,
                        MediaControlEvent::SetPosition(MediaPosition(p)) => Cmd::Seek(p.as_secs_f64()),
                        _ => return,
                    };
                    if let Ok(tx) = tx.lock() {
                        let _ = tx.send(cmd);
                    }
                })
                .ok()?;
            Some(Self { controls, meta_id: None, last_state: None })
        }

        pub fn update(&mut self, st: &Shared) {
            let id = st.current.as_ref().map(|t| t.id.clone());
            if id != self.meta_id {
                if let Some(t) = &st.current {
                    let cover = cover_url(&t.id);
                    let _ = self.controls.set_metadata(MediaMetadata {
                        title: Some(&t.title),
                        artist: Some(&t.artist),
                        album: None,
                        cover_url: Some(&cover),
                        duration: (st.duration > 0.0).then(|| Duration::from_secs_f64(st.duration)),
                    });
                }
                self.meta_id = id;
                self.last_state = None;
            }
            let playing = st.current.is_some() && !st.paused && !st.loading;
            let state = (playing, st.time as i64 / 5);
            if Some(state) == self.last_state {
                return;
            }
            self.last_state = Some(state);
            let progress = Some(MediaPosition(Duration::from_secs_f64(st.time.max(0.0))));
            let pb = if st.current.is_none() {
                MediaPlayback::Stopped
            } else if playing {
                MediaPlayback::Playing { progress }
            } else {
                MediaPlayback::Paused { progress }
            };
            let _ = self.controls.set_playback(pb);
        }
    }
}

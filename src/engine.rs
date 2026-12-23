//! Motor de reproducción: controla un proceso mpv (sin vídeo) por IPC
//! y gestiona la canción actual, la cola y el historial.
//! Corre en su propio hilo, así funciona aunque la ventana esté minimizada.

use crate::yt::{self, Track};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read, Write};
use std::process::Child;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum Repeat {
    #[default]
    Off,
    All,
    One,
}

pub const EQ_FREQS: [u32; 10] = [32, 64, 125, 250, 500, 1000, 2000, 4000, 8000, 16000];

pub enum Cmd {
    PlayNow(Track),
    /// Reproduce `list[start]` y pone el resto en la cola (sustituyéndola).
    PlayList(Vec<Track>, usize),
    Enqueue(Track),
    EnqueueNext(Track),
    RemoveFromQueue(usize),
    ClearQueue,
    Next,
    Prev,
    TogglePause,
    Seek(f64),
    SetVolume(f64),
    SetRepeat(Repeat),
    SetShuffle(bool),
    SetFx { eq: [f32; 10], normalize: bool },
    /// Guarda la sesión, cierra mpv y sale del programa (Salir desde la bandeja).
    Quit,
    SetAutoplay(bool),
    /// Temporizador: Some(minutos) / None = cancelar. 0 = al acabar la canción
    SleepTimer(Option<u32>),
    SetSpeed(f64),
    /// Segundos de fundido de salida/entrada entre canciones (0 = desactivado).
    SetFade(f64),
    // interno
    Radio(String, Result<Vec<Track>, String>),
    Resolved(u64, String, Result<(String, Option<String>), String>),
    Prefetched(String, Result<(String, Option<String>), String>),
}

#[derive(Clone, Default)]
pub struct Shared {
    pub current: Option<Track>,
    pub queue: Vec<Track>,
    pub time: f64,
    pub duration: f64,
    pub paused: bool,
    pub loading: bool,
    pub volume: f64,
    pub error: Option<String>,
    pub repeat: Repeat,
    pub shuffle: bool,
    pub autoplay: bool,
    /// Segundos que faltan del temporizador (o -1 = al acabar la canción)
    pub sleep_left: Option<f64>,
    pub speed: f64,
    /// Últimas reproducidas (más reciente al final)
    pub history: Vec<Track>,
}

/// Proceso mpv global para poder matarlo al cerrar la app.
pub static MPV_CHILD: OnceLock<Mutex<Option<Child>>> = OnceLock::new();

pub fn kill_mpv() {
    if let Some(m) = MPV_CHILD.get() {
        if let Ok(mut g) = m.lock() {
            if let Some(mut c) = g.take() {
                let _ = c.kill();
                let _ = c.wait();
            }
        }
    }
}

pub struct Init {
    pub volume: f64,
    pub repeat: Repeat,
    pub shuffle: bool,
    pub eq: [f32; 10],
    pub normalize: bool,
    pub session: Option<crate::store::Session>,
    pub autoplay: bool,
}

pub fn start(init: Init, notify: impl Fn() + Send + 'static) -> (Sender<Cmd>, Arc<Mutex<Shared>>) {
    let (tx, rx) = mpsc::channel();
    let mut sh0 = Shared { volume: init.volume, repeat: init.repeat, shuffle: init.shuffle, autoplay: init.autoplay, speed: 1.0, ..Default::default() };
    if let Some(se) = &init.session {
        sh0.current = Some(se.track.clone());
        sh0.queue = se.queue.clone();
        sh0.time = se.time;
        sh0.duration = se.duration;
        sh0.paused = true;
    }
    let shared = Arc::new(Mutex::new(sh0));
    let s2 = shared.clone();
    let tx2 = tx.clone();
    std::thread::Builder::new()
        .name("engine".into())
        .spawn(move || Engine::new(rx, tx2, s2, init, Box::new(notify)).run())
        .expect("no se pudo crear el hilo del motor");
    (tx, shared)
}

// ---------- Conexión IPC con mpv ----------

trait Stream: Read + Write + Send {}
impl<T: Read + Write + Send> Stream for T {}

struct Ipc {
    reader: BufReader<Box<dyn Stream>>,
    next_id: u64,
    events: Vec<Value>,
}

impl Ipc {
    fn request(&mut self, mut cmd: Value) -> std::io::Result<Value> {
        self.next_id += 1;
        let id = self.next_id;
        cmd["request_id"] = json!(id);
        let mut line = cmd.to_string();
        line.push('\n');
        self.reader.get_mut().write_all(line.as_bytes())?;
        self.reader.get_mut().flush()?;
        loop {
            let mut buf = String::new();
            let n = self.reader.read_line(&mut buf)?;
            if n == 0 {
                return Err(std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "mpv cerrado"));
            }
            let Ok(v) = serde_json::from_str::<Value>(buf.trim()) else { continue };
            if v.get("event").is_some() {
                self.events.push(v);
            } else if v["request_id"].as_u64() == Some(id) {
                return Ok(v);
            }
        }
    }

    fn get(&mut self, prop: &str) -> std::io::Result<Value> {
        Ok(self.request(json!({"command": ["get_property", prop]}))?["data"].clone())
    }

    fn set(&mut self, prop: &str, val: Value) -> std::io::Result<()> {
        self.request(json!({"command": ["set_property", prop, val]}))?;
        Ok(())
    }
}

/// Windows: mete mpv en un "Job" que el sistema cierra cuando Rustify muere
/// (aunque sea con Finalizar tarea), y así mpv muere también.
#[cfg(windows)]
fn tie_to_app(child: &Child) {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::System::JobObjects::*;
    static JOB: OnceLock<usize> = OnceLock::new();
    let job = *JOB.get_or_init(|| unsafe {
        let h = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if h.is_null() {
            return 0;
        }
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        SetInformationJobObject(
            h,
            JobObjectExtendedLimitInformation,
            &info as *const _ as *const core::ffi::c_void,
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        );
        h as usize
    });
    if job != 0 {
        unsafe {
            AssignProcessToJobObject(job as _, child.as_raw_handle() as _);
        }
    }
}

fn ipc_path() -> String {
    let pid = std::process::id();
    if cfg!(windows) {
        format!(r"\\.\pipe\rustify-mpv-{pid}")
    } else {
        #[cfg(target_os = "linux")]
        let dir = crate::linux::runtime_dir();
        #[cfg(not(target_os = "linux"))]
        let dir = std::env::temp_dir();
        dir.join(format!("rustify-mpv-{pid}.sock")).to_string_lossy().into_owned()
    }
}

fn connect(path: &str) -> std::io::Result<Box<dyn Stream>> {
    #[cfg(windows)]
    {
        let f = std::fs::OpenOptions::new().read(true).write(true).open(path)?;
        Ok(Box::new(f))
    }
    #[cfg(unix)]
    {
        Ok(Box::new(std::os::unix::net::UnixStream::connect(path)?))
    }
}

fn spawn_mpv(volume: f64, af: &str, loop_one: bool) -> Result<Ipc, String> {
    kill_mpv();
    let path = ipc_path();
    let bin = yt::find_bin("mpv");
    let mut extra = vec![];
    if !af.is_empty() {
        extra.push(format!("--af={af}"));
    }
    if loop_one {
        extra.push("--loop-file=inf".to_string());
    }
    // Un socket viejo haría creer que mpv ya está listo
    #[cfg(unix)]
    let _ = std::fs::remove_file(&path);
    let mut cmd = yt::quiet_command(&bin);
    // Linux: si Rustify muere, aunque sea con «kill -9», mpv muere también
    #[cfg(target_os = "linux")]
    crate::linux::die_with_parent(&mut cmd, libc::SIGKILL);
    let child = cmd
        .args(extra)
        .args([
            "--idle=yes",
            "--no-video",
            "--no-terminal",
            "--force-window=no",
            "--ytdl=no",
            "--cache=yes",
            // Poco consumo: sin configuración externa, sin vídeo, buffers pequeños
            "--no-config",
            "--vo=null",
            "--no-osc",
            "--no-input-default-bindings",
            "--input-media-keys=no",
            "--demuxer-max-bytes=16MiB",
            "--demuxer-max-back-bytes=2MiB",
            "--demuxer-readahead-secs=45",
            "--audio-buffer=0.3",
            "--audio-display=no",
            &format!("--volume={volume}"),
            &format!("--input-ipc-server={path}"),
        ])
        .spawn()
        .map_err(|e| format!("No se pudo arrancar mpv ({e}). {}", yt::missing_hint("mpv")))?;
    #[cfg(windows)]
    tie_to_app(&child);
    MPV_CHILD.get_or_init(|| Mutex::new(None)).lock().unwrap().replace(child);

    let t0 = Instant::now();
    loop {
        match connect(&path) {
            Ok(s) => {
                // Ya conectados, el archivo del socket sobra: así no quedan restos al cerrar
                #[cfg(unix)]
                let _ = std::fs::remove_file(&path);
                return Ok(Ipc { reader: BufReader::new(s), next_id: 0, events: vec![] });
            }
            Err(_) if t0.elapsed() < Duration::from_secs(8) => std::thread::sleep(Duration::from_millis(100)),
            Err(e) => return Err(format!("No se pudo conectar con mpv: {e}")),
        }
    }
}

/// Orden de carga con el segundo de inicio propio de esa canción. Si se pusiera como opción
/// global, preparar la siguiente la borraría antes de que mpv abriera la actual.
fn loadfile(url: &str, flags: &str, start: &str) -> Value {
    json!({"command": {"name": "loadfile", "url": url, "flags": flags, "options": {"start": start}}})
}

// ---------- Motor ----------

/// Las URLs de audio de YouTube caducan a las ~6 h; se reutilizan 4 h.
const URL_TTL: Duration = Duration::from_secs(4 * 3600);

type Resolved = (String, Option<String>);

/// Ganancia (dB) para el fundido: baja en los últimos `fade` s y sube en los primeros `fade` s.
fn fade_gain_db(time: f64, dur: f64, fade: f64, has_next: bool) -> f64 {
    if fade <= 0.0 || dur < fade * 2.5 {
        return 0.0;
    }
    let to_amp = |x: f64| (20.0 * x.clamp(0.03, 1.0).log10()).min(0.0);
    let fin = if time < fade { to_amp(time / fade) } else { 0.0 };
    let fout = if has_next && dur - time < fade { to_amp((dur - time) / fade) } else { 0.0 };
    fin.min(fout)
}

/// Espera tras fallar `fails` + 1 veces seguidas: 30 s, 2 min, 8 min y, desde ahí, 10 min.
fn ahead_wait(fails: u32) -> Duration {
    Duration::from_secs((30 * 4u64.pow(fails.min(3))).min(600))
}

struct Engine {
    rx: Receiver<Cmd>,
    tx: Sender<Cmd>,
    shared: Arc<Mutex<Shared>>,
    notify: Box<dyn Fn() + Send>,
    ipc: Option<Ipc>,
    volume: f64,
    current: Option<Track>,
    queue: VecDeque<Track>,
    history: Vec<Track>,
    /// Sube cada vez que se pide una canción nueva; descarta resoluciones viejas.
    generation: u64,
    /// playlist_entry_id de mpv de lo que suena ahora.
    entry: Option<i64>,
    /// true mientras mpv está reproduciendo algo que hemos cargado nosotros.
    awaiting_end: bool,
    loading: bool,
    error: Option<String>,
    fails_in_row: u32,
    force_notify: bool,
    repeat: Repeat,
    shuffle: bool,
    eq: [f32; 10],
    normalize: bool,
    rng: u64,
    /// Segundo en el que retomar tras reiniciar mpv o abrir la app
    resume_at: Option<f64>,
    respawns: u32,
    /// Caché id -> (url, user-agent, cuándo)
    cache: std::collections::HashMap<String, (Resolved, Instant)>,
    prefetching: std::collections::HashSet<String>,
    /// Siguiente canción ya metida en mpv para empalmar sin silencio: (id, playlist_entry_id)
    appended: Option<(String, i64)>,
    gapless_ok: bool,
    last_session: Instant,
    saved_session: Option<(String, i64, usize)>,
    autoplay: bool,
    /// id de la canción para la que se está pidiendo la radio
    radio_for: Option<String>,
    /// La cola se acabó y esperamos la radio para seguir
    waiting_radio: bool,
    sleep_deadline: Option<Instant>,
    sleep_end_of_track: bool,
    start_paused: bool,
    speed: f64,
    fade: f64,
    last_gain: f64,
    /// Fallos seguidos al preparar la siguiente canción y cuándo se puede volver a intentar.
    ahead_fails: u32,
    ahead_after: Instant,
    /// Nada suena (pausa o sin mpv): se consulta a mpv con menos frecuencia para gastar menos.
    idle: bool,
}

impl Engine {
    fn new(rx: Receiver<Cmd>, tx: Sender<Cmd>, shared: Arc<Mutex<Shared>>, init: Init, notify: Box<dyn Fn() + Send>) -> Self {
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(42)
            | 1;
        let mut e = Self {
            rx, tx, shared, notify, ipc: None, volume: init.volume,
            current: None, queue: VecDeque::new(), history: vec![],
            generation: 0, entry: None, awaiting_end: false, loading: false, error: None,
            fails_in_row: 0, force_notify: true,
            repeat: init.repeat, shuffle: init.shuffle, eq: init.eq, normalize: init.normalize, rng: seed,
            resume_at: None, respawns: 0,
            cache: Default::default(), prefetching: Default::default(),
            appended: None, gapless_ok: true,
            last_session: Instant::now(), saved_session: None,
            autoplay: init.autoplay, radio_for: None, waiting_radio: false,
            sleep_deadline: None, sleep_end_of_track: false, start_paused: false, speed: 1.0, fade: 0.0, last_gain: 0.0, ahead_fails: 0, ahead_after: Instant::now(), idle: true,
        };
        if let Some(se) = init.session {
            // Restaurar la última canción en pausa; al dar a play sigue en ese segundo
            e.current = Some(se.track);
            e.queue = se.queue.into();
        }
        e
    }

    fn ipc(&mut self) -> Option<&mut Ipc> {
        if self.ipc.is_none() {
            let af = self.af_string();
            match spawn_mpv(self.volume, &af, self.repeat == Repeat::One) {
                Ok(i) => {
                    self.ipc = Some(i);
                    self.last_gain = 0.0;
                    self.appended = None;
                    if let Some(ipc) = self.ipc.as_mut() {
                        let _ = ipc.set("prefetch-playlist", json!(true));
                        let _ = ipc.set("gapless-audio", json!("weak"));
                    }
                }
                Err(e) => {
                    self.error = Some(e);
                    return None;
                }
            }
        }
        self.ipc.as_mut()
    }

    fn run(mut self) {
        let mut last_poll = Instant::now() - Duration::from_secs(1);
        loop {
            let period = Duration::from_millis(if self.idle { 1000 } else { 250 });
            match self.rx.recv_timeout(period) {
                Ok(Cmd::Quit) => {
                    // En los tests hay muchos motores en el mismo proceso: solo se cierra este
                    if cfg!(test) {
                        break;
                    }
                    self.save_session(true);
                    kill_mpv();
                    std::process::exit(0);
                }
                Ok(cmd) => {
                    self.handle(cmd);
                    // tras una orden, consultar enseguida para que la interfaz se actualice sin retraso
                    last_poll = Instant::now() - Duration::from_secs(1);
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
            if last_poll.elapsed() >= period {
                last_poll = Instant::now();
                self.poll();
                self.maybe_prefetch();
                self.sync_append();
                self.save_session(false);
            }
        }
        self.save_session(true);
        kill_mpv();
    }

    fn cached(&self, id: &str) -> Option<Resolved> {
        self.cache.get(id).filter(|(_, t)| t.elapsed() < URL_TTL).map(|(r, _)| r.clone())
    }

    fn shuffle_queue(&mut self) {
        let n = self.queue.len();
        for i in (1..n).rev() {
            let j = (self.rand() % (i as u64 + 1)) as usize;
            self.queue.swap(i, j);
        }
    }

    fn handle(&mut self, cmd: Cmd) {
        match cmd {
            Cmd::PlayNow(t) => {
                self.fails_in_row = 0;
                self.play(t, true);
            }
            Cmd::PlayList(list, start) => {
                self.fails_in_row = 0;
                if let Some(t) = list.get(start).cloned() {
                    self.queue = list.into_iter().skip(start + 1).collect();
                    if self.shuffle {
                        self.shuffle_queue();
                    }
                    self.play(t, true);
                }
            }
            Cmd::Enqueue(t) => {
                if self.current.is_none() && !self.loading {
                    self.play(t, false);
                } else {
                    self.queue.push_back(t);
                }
            }
            Cmd::EnqueueNext(t) => {
                if self.current.is_none() && !self.loading {
                    self.play(t, false);
                } else {
                    self.queue.push_front(t);
                }
            }
            Cmd::RemoveFromQueue(i) => {
                self.queue.remove(i);
            }
            Cmd::ClearQueue => self.queue.clear(),
            Cmd::Next => {
                self.fails_in_row = 0;
                self.next();
            }
            Cmd::Prev => self.prev(),
            Cmd::TogglePause => {
                if self.ipc.is_none() && !self.loading {
                    if let Some(c) = self.current.clone() {
                        // mpv no está (app recién abierta o lo cerraron): relanzar y seguir donde iba
                        self.respawns = 0;
                        self.resume_at = self.shared.lock().ok().map(|s| s.time).filter(|t| *t > 1.0);
                        self.play(c, false);
                        self.publish();
                        return;
                    }
                }
                if self.current.is_some() {
                    if let Some(ipc) = self.ipc.as_mut() {
                        let _ = ipc.request(json!({"command": ["cycle", "pause"]}));
                    }
                }
            }
            Cmd::Seek(s) => {
                if let Some(ipc) = self.ipc.as_mut() {
                    let _ = ipc.request(json!({"command": ["seek", s, "absolute"]}));
                } else if let Ok(mut sh) = self.shared.lock() {
                    sh.time = s; // aún no suena: se aplicará al dar a play
                }
            }
            Cmd::SetVolume(v) => {
                self.volume = v;
                let amp = 10f64.powf(self.last_gain / 20.0);
                if let Some(ipc) = self.ipc.as_mut() {
                    let _ = ipc.set("volume", json!(v * amp));
                }
            }
            Cmd::SetRepeat(r) => {
                self.repeat = r;
                let v = if r == Repeat::One { "inf" } else { "no" };
                if let Some(ipc) = self.ipc.as_mut() {
                    let _ = ipc.set("loop-file", json!(v));
                }
                self.force_notify = true;
            }
            Cmd::SetShuffle(b) => {
                self.shuffle = b;
                if b {
                    self.shuffle_queue();
                }
                self.force_notify = true;
            }
            Cmd::SetFx { eq, normalize } => {
                self.eq = eq;
                self.normalize = normalize;
                let af = self.af_string();
                if let Some(ipc) = self.ipc.as_mut() {
                    match ipc.request(json!({"command": ["set_property", "af", af]})) {
                        Ok(r) if r["error"] != "success" => {
                            self.error = Some(format!("Ecualizador: {}", r["error"].as_str().unwrap_or("error")));
                        }
                        _ => {}
                    }
                }
            }
            Cmd::Quit => {}
            Cmd::SleepTimer(t) => {
                self.sleep_deadline = None;
                self.sleep_end_of_track = false;
                match t {
                    Some(0) => self.sleep_end_of_track = true,
                    Some(m) => self.sleep_deadline = Some(Instant::now() + Duration::from_secs(m as u64 * 60)),
                    None => {}
                }
                self.force_notify = true;
            }
            Cmd::SetSpeed(v) => {
                self.speed = v.clamp(0.5, 2.0);
                if let Some(ipc) = self.ipc.as_mut() {
                    let _ = ipc.set("speed", json!(self.speed));
                }
                self.force_notify = true;
            }
            Cmd::SetFade(v) => {
                self.fade = v.clamp(0.0, 12.0);
                self.apply_fade(None);
            }
            Cmd::SetAutoplay(b) => {
                self.autoplay = b;
                self.force_notify = true;
            }
            Cmd::Radio(seed, res) => {
                if self.radio_for.as_deref() == Some(seed.as_str()) {
                    self.radio_for = None;
                }
                self.note_ahead(res.as_ref().err());
                if let Ok(list) = res {
                    // Sin repetir lo que acaba de sonar
                    let recent: std::collections::HashSet<String> = self
                        .history
                        .iter()
                        .rev()
                        .take(40)
                        .map(|t| t.id.clone())
                        .chain(self.current.iter().map(|t| t.id.clone()))
                        .collect();
                    if self.queue.is_empty() {
                        self.queue.extend(list.into_iter().filter(|t| !recent.contains(&t.id)).take(15));
                    }
                }
                if self.waiting_radio {
                    self.waiting_radio = false;
                    self.loading = false;
                    if self.queue.is_empty() {
                        self.stop_at_end();
                    } else {
                        self.next_from_queue();
                    }
                }
            }
            Cmd::Prefetched(id, res) => {
                self.prefetching.remove(&id);
                self.note_ahead(res.as_ref().err());
                if let Ok(r) = res {
                    self.cache.insert(id, (r, Instant::now()));
                }
            }
            Cmd::Resolved(generation, id, res) => {
                if let Ok(r) = &res {
                    self.cache.insert(id, (r.clone(), Instant::now()));
                }
                if generation != self.generation {
                    return; // el usuario ya pidió otra canción
                }
                self.loading = false;
                match res {
                    Ok((url, ua)) => self.load(&url, ua),
                    Err(e) => {
                        self.error = Some(e);
                        self.on_track_failed();
                    }
                }
            }
        }
        self.sync_append();
        self.publish();
    }

    /// Empieza a reproducir una canción (al instante si su URL está en caché).
    fn play(&mut self, t: Track, push_history: bool) {
        if push_history {
            if let Some(c) = self.current.take() {
                self.history.push(c);
                if self.history.len() > 200 {
                    self.history.remove(0);
                }
            }
        }
        self.waiting_radio = false;
        self.generation += 1;
        let generation = self.generation;
        self.current = Some(t.clone());
        self.error = None;
        self.entry = None;
        self.awaiting_end = false;
        self.drop_appended();
        if let Some(f) = crate::store::offline_file(&t.id) {
            // Descargada: se reproduce del disco, sin internet
            self.loading = false;
            let path = f.to_string_lossy().to_string();
            self.load(&path, None);
            self.publish();
            return;
        }
        if let Some(cached) = self.cached(&t.id) {
            self.loading = false;
            self.load(&cached.0, cached.1);
            self.publish();
            return;
        }
        self.loading = true;
        // Para lo que suene mientras se resuelve la nueva
        if let Some(ipc) = self.ipc.as_mut() {
            let _ = ipc.request(json!({"command": ["stop"]}));
        }
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(Cmd::Resolved(generation, t.id.clone(), yt::resolve(&t)));
        });
        self.publish();
    }

    fn load(&mut self, url: &str, ua: Option<String>) {
        let loop_one = self.repeat == Repeat::One;
        let resume = self.resume_at.take();
        let start_paused = std::mem::take(&mut self.start_paused);
        let speed = self.speed;
        let Some(ipc) = self.ipc() else {
            self.publish();
            return;
        };
        let res = (|| -> std::io::Result<Value> {
            if let Some(ua) = ua {
                ipc.set("user-agent", json!(ua))?;
            }
            let start = match resume {
                Some(t) => format!("{t:.1}"),
                None => "none".into(),
            };
            let r = ipc.request(loadfile(url, "replace", &start))?;
            ipc.set("loop-file", json!(if loop_one { "inf" } else { "no" }))?;
            ipc.set("pause", json!(start_paused))?;
            ipc.set("speed", json!(speed))?;
            Ok(r)
        })();
        match res {
            Ok(r) => {
                self.entry = r["data"]["playlist_entry_id"].as_i64();
                self.awaiting_end = true;
                self.appended = None;
            }
            Err(e) => {
                self.ipc = None; // mpv se cayó: se relanzará
                self.error = Some(format!("Error con mpv: {e}"));
            }
        }
    }

    /// Si preparar la siguiente falla, cada intento espera más: insistir sin pausa hace que
    /// YouTube bloquee la conexión (HTTP 429).
    fn note_ahead(&mut self, err: Option<&String>) {
        match err {
            None => self.ahead_fails = 0,
            Some(e) => {
                let wait = ahead_wait(self.ahead_fails);
                self.ahead_fails += 1;
                self.ahead_after = Instant::now() + wait;
                crate::log::log(&format!("No se pudo preparar la siguiente canción ({e}); nuevo intento en {} s", wait.as_secs()));
            }
        }
    }

    /// Mientras suena una canción, resuelve la siguiente en segundo plano.
    fn maybe_prefetch(&mut self) {
        if !self.awaiting_end || (self.ahead_fails > 0 && Instant::now() < self.ahead_after) {
            return;
        }
        if self.autoplay && self.repeat == Repeat::Off && self.queue.is_empty() && self.radio_for.is_none() {
            let (t, d) = self.shared.lock().map(|s| (s.time, s.duration)).unwrap_or((0.0, 0.0));
            if d > 0.0 && d - t < 40.0 {
                self.request_radio(); // así la siguiente ya está lista al acabar
            }
        }
        let Some(next) = self.queue.front().cloned() else { return };
        if self.cached(&next.id).is_some() || crate::store::offline_file(&next.id).is_some() || self.prefetching.contains(&next.id) || self.prefetching.len() >= 2 {
            return;
        }
        self.prefetching.insert(next.id.clone());
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let r = yt::resolve(&next);
            let _ = tx.send(Cmd::Prefetched(next.id.clone(), r));
        });
    }

    fn drop_appended(&mut self) {
        if self.appended.take().is_some() {
            if let Some(ipc) = self.ipc.as_mut() {
                let _ = ipc.request(json!({"command": ["playlist-clear"]}));
            }
        }
    }

    /// Mantiene en mpv la siguiente canción ya cargada para empalmar sin silencio.
    fn sync_append(&mut self) {
        let want = if self.awaiting_end && self.repeat != Repeat::One && self.gapless_ok && !self.sleep_end_of_track {
            self.queue.front().map(|t| t.id.clone())
        } else {
            None
        };
        let have = self.appended.as_ref().map(|(id, _)| id.clone());
        if want == have {
            return;
        }
        self.drop_appended();
        let Some(id) = want else { return };
        let url = match crate::store::offline_file(&id) {
            Some(f) => f.to_string_lossy().to_string(),
            None => match self.cached(&id) {
                Some((u, _)) => u,
                None => return,
            },
        };
        let Some(ipc) = self.ipc.as_mut() else { return };
        match ipc.request(loadfile(&url, "append", "none")) {
            Ok(r) => match r["data"]["playlist_entry_id"].as_i64() {
                Some(eid) => self.appended = Some((id, eid)),
                None => {
                    // mpv antiguo: sin ids no se puede seguir bien; se desactiva el empalme
                    let _ = ipc.request(json!({"command": ["playlist-clear"]}));
                    self.gapless_ok = false;
                }
            },
            Err(_) => self.ipc = None,
        }
    }

    fn next(&mut self) {
        if self.repeat == Repeat::All {
            if let Some(c) = self.current.clone() {
                self.queue.push_back(c);
            }
        }
        if !self.queue.is_empty() {
            self.next_from_queue();
        } else if self.autoplay && self.repeat == Repeat::Off && self.current.is_some() {
            // Radio automática: seguir con canciones parecidas
            self.waiting_radio = true;
            self.loading = true;
            self.awaiting_end = false;
            self.request_radio();
        } else {
            self.stop_at_end();
        }
    }

    fn next_from_queue(&mut self) {
        if let Some(t) = self.queue.pop_front() {
            self.play(t, true);
        }
    }

    fn request_radio(&mut self) {
        let Some(seed) = self.current.clone() else { return };
        if self.radio_for.as_deref() == Some(seed.id.as_str()) {
            return; // ya pedida
        }
        self.radio_for = Some(seed.id.clone());
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let r = yt::radio(&seed, 30);
            let _ = tx.send(Cmd::Radio(seed.id.clone(), r));
        });
    }

    fn stop_at_end(&mut self) {
        {
            // Fin de la cola
            if let Some(c) = self.current.take() {
                self.history.push(c);
            }
            self.generation += 1;
            self.loading = false;
            self.entry = None;
            self.awaiting_end = false;
            self.drop_appended();
            if let Some(ipc) = self.ipc.as_mut() {
                let _ = ipc.request(json!({"command": ["stop"]}));
            }
        }
    }

    /// mpv ya ha empezado sola la canción que le habíamos añadido: solo actualizar el estado.
    fn advance_to_appended(&mut self, eid: i64) {
        #[cfg(test)]
        eprintln!("EMPALME sin silencio -> entrada {eid}");
        if self.repeat == Repeat::All {
            if let Some(c) = self.current.clone() {
                self.queue.push_back(c);
            }
        }
        let t = self.queue.pop_front();
        if let Some(c) = self.current.take() {
            self.history.push(c);
        }
        self.current = t;
        self.generation += 1;
        self.entry = Some(eid);
        self.awaiting_end = true;
        self.appended = None;
        self.error = None;
        self.fails_in_row = 0;
        self.force_notify = true;
    }

    fn prev(&mut self) {
        let time = self.shared.lock().map(|s| s.time).unwrap_or(0.0);
        if time > 3.0 || self.history.is_empty() {
            if let Some(ipc) = self.ipc.as_mut() {
                let _ = ipc.request(json!({"command": ["seek", 0, "absolute"]}));
            }
            return;
        }
        if let Some(p) = self.history.pop() {
            if let Some(c) = self.current.take() {
                self.queue.push_front(c);
            }
            self.play(p, false);
        }
    }

    fn pause_now(&mut self) {
        if let Some(ipc) = self.ipc.as_mut() {
            let _ = ipc.set("pause", json!(true));
        }
        self.force_notify = true;
    }

    /// Fundido de salida al final de cada canción y de entrada al principio de la siguiente.
    /// Baja y sube el volumen real de mpv; el volumen elegido por el usuario se guarda aparte.
    fn apply_fade(&mut self, pos: Option<(f64, f64)>) {
        let has_next = !self.queue.is_empty() || self.appended.is_some() || self.repeat != Repeat::Off;
        let gain = match pos {
            Some((t, d)) if self.fade > 0.0 => fade_gain_db(t, d, self.fade, has_next),
            _ => 0.0,
        };
        if (gain - self.last_gain).abs() < 0.4 && !(gain == 0.0 && self.last_gain != 0.0) {
            return;
        }
        if let Some(ipc) = self.ipc.as_mut() {
            if ipc.set("volume", json!(self.volume * 10f64.powf(gain / 20.0))).is_ok() {
                self.last_gain = gain;
            }
        }
    }

    fn rand(&mut self) -> u64 {
        // xorshift64
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.rng = x;
        x
    }

    fn af_string(&self) -> String {
        let mut f: Vec<String> = vec![];
        if self.eq.iter().any(|g| g.abs() > 0.05) {
            let max = self.eq.iter().cloned().fold(0.0f32, f32::max);
            if max > 0.0 {
                f.push(format!("volume={:.1}dB", -max)); // evita saturar
            }
            for (fr, g) in EQ_FREQS.iter().zip(self.eq.iter()) {
                if g.abs() > 0.05 {
                    f.push(format!("equalizer=f={fr}:t=o:w=1:g={g:.1}"));
                }
            }
        }
        if self.normalize {
            f.push("dynaudnorm=f=250:g=15:p=0.9".into());
        }
        if f.is_empty() { String::new() } else { format!("lavfi=[{}]", f.join(",")) }
    }

    fn on_track_failed(&mut self) {
        self.fails_in_row += 1;
        if self.fails_in_row <= 3 {
            self.next();
        } else {
            self.loading = false;
        }
    }

    fn poll(&mut self) {
        if self.sleep_deadline.is_some_and(|d| Instant::now() >= d) {
            self.sleep_deadline = None;
            self.pause_now();
            crate::log::log("Temporizador: música pausada");
        }
        let Some(ipc) = self.ipc.as_mut() else {
            self.idle = true;
            self.publish();
            return;
        };
        let res = (|| -> std::io::Result<(f64, f64, bool, f64, Option<i64>)> {
            let time = ipc.get("time-pos")?.as_f64().unwrap_or(0.0);
            let dur = ipc.get("duration")?.as_f64().unwrap_or(0.0);
            let paused = ipc.get("pause")?.as_bool().unwrap_or(false);
            let vol = self.volume; // el volumen real de mpv varía con el fundido
            // id de la entrada que suena (detecta el empalme aunque se pierda el evento)
            let pos = ipc.get("playlist-playing-pos")?.as_i64();
            let eid = match pos {
                Some(p) if p >= 0 => ipc.get(&format!("playlist/{p}/id"))?.as_i64(),
                _ => None,
            };
            Ok((time, dur, paused, vol, eid))
        })();
        let events = std::mem::take(&mut ipc.events);
        match res {
            Ok((time, dur, paused, vol, eid)) => {
                // ¿mpv ya pasó a la canción añadida?
                if let (Some((_, aeid)), Some(eid)) = (self.appended.clone(), eid) {
                    if eid == aeid {
                        self.advance_to_appended(aeid);
                    }
                }
                if let Ok(mut s) = self.shared.lock() {
                    if s.time as i64 != time as i64 || s.duration as i64 != dur as i64 || s.paused != paused || s.volume as i64 != vol as i64 {
                        self.force_notify = true;
                    }
                    s.time = time;
                    s.duration = dur;
                    s.paused = paused;
                    s.volume = vol;
                }
                self.idle = paused && !self.loading;
                if !paused {
                    self.apply_fade(Some((time, dur)));
                }
            }
            Err(_) => {
                self.ipc = None;
                self.appended = None;
                kill_mpv();
                if let Some(c) = self.current.clone() {
                    self.respawns += 1;
                    if self.respawns <= 3 && !self.loading {
                        // Reabrir mpv y seguir en el mismo segundo
                        let (t, paused) = self.shared.lock().map(|s| (s.time, s.paused)).unwrap_or((0.0, false));
                        if !paused {
                            self.resume_at = Some(t).filter(|t| *t > 1.0);
                            self.play(c, false);
                        }
                    } else if self.respawns > 3 {
                        self.error = Some(format!("mpv se cierra solo. Reinstala {}", if cfg!(windows) { "mpv.exe" } else { "mpv" }));
                    }
                }
            }
        }
        for ev in events {
            if ev["event"] != "end-file" {
                continue;
            }
            let id = ev["playlist_entry_id"].as_i64();
            if !self.awaiting_end || (self.entry.is_some() && id.is_some() && id != self.entry) {
                continue; // fin de algo que ya no es lo actual
            }
            match ev["reason"].as_str() {
                Some("eof") => {
                    self.respawns = 0;
                    self.fails_in_row = 0;
                    if self.sleep_end_of_track {
                        // Temporizador "al acabar la canción": pasar a la siguiente pero en pausa
                        self.sleep_end_of_track = false;
                        self.drop_appended();
                        self.start_paused = true;
                        self.entry = None;
                        self.awaiting_end = false;
                        self.next();
                        crate::log::log("Temporizador: fin de canción, pausado");
                        continue;
                    }
                    if let Some((_, aeid)) = self.appended.clone() {
                        // mpv sigue sola con la siguiente: sin silencio
                        self.advance_to_appended(aeid);
                    } else {
                        self.entry = None;
                        self.awaiting_end = false;
                        self.next();
                    }
                }
                Some("error") => {
                    self.entry = None;
                    self.awaiting_end = false;
                    self.drop_appended();
                    self.error = Some(format!(
                        "No se pudo reproducir: {}",
                        ev["file_error"].as_str().unwrap_or("error")
                    ));
                    // La URL en caché podría haber caducado
                    if let Some(c) = &self.current {
                        self.cache.remove(&c.id);
                    }
                    self.on_track_failed();
                }
                _ => {}
            }
        }
        self.publish();
    }

    /// Guarda canción, segundo y cola en session.json (cada 3 s si cambia, y al salir).
    fn save_session(&mut self, force: bool) {
        if !force && self.last_session.elapsed() < Duration::from_secs(3) {
            return;
        }
        self.last_session = Instant::now();
        let (time, duration) = self.shared.lock().map(|s| (s.time, s.duration)).unwrap_or((0.0, 0.0));
        let key = self.current.as_ref().map(|t| (t.id.clone(), time as i64, self.queue.len()));
        if !force && key == self.saved_session {
            return;
        }
        self.saved_session = key;
        let ses = self.current.as_ref().map(|t| crate::store::Session {
            track: t.clone(),
            time,
            duration,
            queue: self.queue.iter().cloned().collect(),
        });
        crate::store::save_session(ses.as_ref());
    }

    fn publish(&mut self) {
        let mut changed = false;
        if let Ok(mut s) = self.shared.lock() {
            let before = (
                s.current.as_ref().map(|t| t.id.clone()),
                s.queue.iter().map(|t| t.id.clone()).collect::<Vec<_>>(),
                s.time as i64,
                s.duration as i64,
                s.paused,
                s.loading,
                s.error.clone(),
                s.volume as i64,
                s.repeat,
                (s.shuffle, s.autoplay, s.sleep_left.map(|x| x as i64 / 60), (s.speed * 100.0) as i64),
            );
            s.current = self.current.clone();
            s.queue = self.queue.iter().cloned().collect();
            s.loading = self.loading;
            if s.error != self.error {
                if let Some(e) = &self.error {
                    crate::log::log(&format!("Error: {e} ({})", self.current.as_ref().map(|t| t.id.as_str()).unwrap_or("-")));
                }
            }
            s.error = self.error.clone();
            s.repeat = self.repeat;
            s.shuffle = self.shuffle;
            s.autoplay = self.autoplay;
            s.speed = self.speed;
            s.sleep_left = if self.sleep_end_of_track {
                Some(-1.0)
            } else {
                self.sleep_deadline.map(|d| d.saturating_duration_since(Instant::now()).as_secs_f64())
            };
            if s.history.len() != self.history.len() || s.history.last().map(|t| &t.id) != self.history.last().map(|t| &t.id) {
                s.history = self.history.iter().rev().take(100).rev().cloned().collect();
            }
            if self.current.is_none() {
                s.time = 0.0;
                s.duration = 0.0;
            }
            let after = (
                s.current.as_ref().map(|t| t.id.clone()),
                s.queue.iter().map(|t| t.id.clone()).collect::<Vec<_>>(),
                s.time as i64,
                s.duration as i64,
                s.paused,
                s.loading,
                s.error.clone(),
                s.volume as i64,
                s.repeat,
                (s.shuffle, s.autoplay, s.sleep_left.map(|x| x as i64 / 60), (s.speed * 100.0) as i64),
            );
            changed = before != after || self.force_notify;
            self.force_notify = false;
        }
        // Solo repinta la ventana si algo visible ha cambiado
        if changed {
            (self.notify)();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fade_curve() {
        assert_eq!(fade_gain_db(60.0, 200.0, 4.0, true), 0.0);
        assert!(fade_gain_db(0.2, 200.0, 4.0, true) < -20.0);
        assert!(fade_gain_db(2.0, 200.0, 4.0, true) > -8.0);
        assert!(fade_gain_db(198.0, 200.0, 4.0, true) < -3.0);
        assert_eq!(fade_gain_db(198.0, 200.0, 4.0, false), 0.0); // sin siguiente: no baja
        assert_eq!(fade_gain_db(1.0, 5.0, 4.0, true), 0.0); // canción demasiado corta
        assert_eq!(fade_gain_db(0.1, 200.0, 0.0, true), 0.0);
    }

    /// Motor de pruebas. mpv y su conexión son únicos por proceso, así que los tests van de uno
    /// en uno, y al acabar (también si fallan) el motor se cierra: si siguiera vivo, relanzaría
    /// su mpv y mataría el del test siguiente.
    struct Rig {
        tx: Sender<Cmd>,
        sh: Arc<Mutex<Shared>>,
        done: Receiver<()>,
        _turn: std::sync::MutexGuard<'static, ()>,
    }

    impl Rig {
        fn new(session: Option<crate::store::Session>, autoplay: bool) -> Self {
            static TURN: Mutex<()> = Mutex::new(());
            let turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
            // `alive` se destruye con el motor, y eso avisa de que ya ha terminado
            let (alive, done) = mpsc::channel::<()>();
            let init = Init { volume: 50.0, repeat: Repeat::Off, shuffle: false, eq: [0.0; 10], normalize: false, session, autoplay };
            let (tx, sh) = start(init, move || {
                let _ = &alive;
            });
            Self { tx, sh, done, _turn: turn }
        }
        fn state(&self) -> Shared {
            self.sh.lock().unwrap().clone()
        }
        /// Espera a que se cumpla algo, en lugar de confiar en una pausa fija.
        fn wait(&self, secs: u64, what: &str, ok: impl Fn(&Shared) -> bool) -> Shared {
            let t0 = Instant::now();
            loop {
                let s = self.state();
                if ok(&s) {
                    return s;
                }
                assert!(t0.elapsed() < Duration::from_secs(secs), "{what}: canción {:?}, t={}, error {:?}", s.current.map(|c| c.id), s.time, s.error);
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }

    impl Drop for Rig {
        fn drop(&mut self) {
            let _ = self.tx.send(Cmd::Quit);
            let _ = self.done.recv_timeout(Duration::from_secs(5));
        }
    }

    #[test]
    fn ahead_backoff() {
        let w: Vec<u64> = (0..6).map(|n| ahead_wait(n).as_secs()).collect();
        assert_eq!(w, [30, 120, 480, 600, 600, 600]);
    }

    fn t(id: &str) -> Track {
        Track { id: id.into(), title: id.into(), artist: String::new(), duration: None }
    }
    #[test]
    fn queue_advances_and_ends() {
        let rig = Rig::new(None, false);
        let (tx, sh) = (rig.tx.clone(), rig.sh.clone());
        tx.send(Cmd::PlayList(vec![t("a"), t("b")], 0)).unwrap();
        let mut seen_b = false;
        let mut seen_playing = false;
        let t0 = Instant::now();
        while t0.elapsed() < Duration::from_secs(20) {
            std::thread::sleep(Duration::from_millis(200));
            let s = sh.lock().unwrap().clone();
            if let Some(e) = &s.error { panic!("error: {e}"); }
            if s.time > 0.5 { seen_playing = true; }
            if s.current.as_ref().map(|c| c.id.as_str()) == Some("b") { seen_b = true; }
            if seen_b && s.current.is_none() { break; }
        }
        let s = sh.lock().unwrap().clone();
        assert!(seen_playing, "nunca avanzó el tiempo");
        assert!(seen_b, "no pasó a la segunda");
        assert!(s.current.is_none(), "no terminó la cola");
        // pausa / volumen no deben romper
        tx.send(Cmd::PlayNow(t("c"))).unwrap();
        std::thread::sleep(Duration::from_millis(1500));
        tx.send(Cmd::TogglePause).unwrap();
        tx.send(Cmd::SetVolume(20.0)).unwrap();
        std::thread::sleep(Duration::from_millis(700));
        let s = sh.lock().unwrap().clone();
        assert!(s.paused, "no pausó");
        assert!((s.volume - 20.0).abs() < 0.1, "volumen {}", s.volume);
    }

    #[test]
    fn fx_repeat_shuffle() {
        let rig = Rig::new(None, false);
        let (tx, sh) = (rig.tx.clone(), rig.sh.clone());
        tx.send(Cmd::PlayList(vec![t("x1"), t("x2"), t("x3"), t("x4")], 0)).unwrap();
        std::thread::sleep(Duration::from_millis(2500));
        // EQ + normalizar en caliente
        tx.send(Cmd::SetFx { eq: [6.0, 5.0, 4.0, 2.0, 0.0, 0.0, -3.0, 0.0, 3.0, 3.0], normalize: true }).unwrap();
        std::thread::sleep(Duration::from_millis(1200));
        let s = sh.lock().unwrap().clone();
        assert!(s.error.is_none(), "error EQ: {:?}", s.error);
        assert!(s.time > 0.5 && s.current.as_ref().unwrap().id == "x1", "no sigue sonando tras EQ: {}", s.time);
        // aleatorio: siguiente no tiene por qué ser x2, pero sale de la cola
        tx.send(Cmd::SetShuffle(true)).unwrap();
        tx.send(Cmd::Next).unwrap();
        std::thread::sleep(Duration::from_millis(2500));
        let s = sh.lock().unwrap().clone();
        let cur = s.current.as_ref().unwrap().id.clone();
        assert!(["x2", "x3", "x4"].contains(&cur.as_str()));
        assert_eq!(s.queue.len(), 2);
        assert!(s.shuffle);
        // repetir una: tras el final sigue la misma
        tx.send(Cmd::SetRepeat(Repeat::One)).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        let dur = sh.lock().unwrap().duration;
        tx.send(Cmd::Seek(dur - 1.0)).unwrap();
        std::thread::sleep(Duration::from_millis(3000));
        let s = sh.lock().unwrap().clone();
        assert_eq!(s.current.as_ref().unwrap().id, cur, "repetir una no se mantuvo");
        assert_eq!(s.queue.len(), 2);
        assert!(s.time < 3.5, "no volvió a empezar: {}", s.time);
        // repetir lista: la actual vuelve al final de la cola
        tx.send(Cmd::SetRepeat(Repeat::All)).unwrap();
        tx.send(Cmd::SetShuffle(false)).unwrap();
        tx.send(Cmd::Next).unwrap();
        std::thread::sleep(Duration::from_millis(2500));
        let s = sh.lock().unwrap().clone();
        assert_eq!(s.queue.len(), 2);
        assert_eq!(s.queue.last().unwrap().id, cur);
    }

    #[test]
    fn recovers_when_mpv_killed() {
        let rig = Rig::new(None, false);
        let (tx, sh) = (rig.tx.clone(), rig.sh.clone());
        tx.send(Cmd::PlayNow(t("k1"))).unwrap();
        std::thread::sleep(Duration::from_millis(5000));
        let before = sh.lock().unwrap().time;
        assert!(before > 2.0);
        kill_mpv(); // como "Finalizar tarea"
        std::thread::sleep(Duration::from_millis(4500));
        let s = sh.lock().unwrap().clone();
        assert!(s.error.is_none(), "{:?}", s.error);
        assert_eq!(s.current.as_ref().unwrap().id, "k1");
        assert!(s.time >= before - 0.5, "no retomó en el mismo punto: {} vs {}", s.time, before);
        assert!(!s.paused);
    }

    #[test]
    fn restores_session() {
        let se = crate::store::Session { track: t("r1"), time: 20.0, duration: 60.0, queue: vec![t("r2")] };
        let rig = Rig::new(Some(se), false);
        let (tx, sh) = (rig.tx.clone(), rig.sh.clone());
        std::thread::sleep(Duration::from_millis(600));
        let s = sh.lock().unwrap().clone();
        assert_eq!(s.current.as_ref().unwrap().id, "r1");
        assert!(s.paused && (s.time - 20.0).abs() < 0.1 && s.queue.len() == 1);
        tx.send(Cmd::TogglePause).unwrap();
        std::thread::sleep(Duration::from_millis(3500));
        let s = sh.lock().unwrap().clone();
        assert!(!s.paused && s.time >= 20.0 && s.time < 24.0, "time {}", s.time);
    }

    /// Si la siguiente ya está descargada se prepara al instante, y eso no debe hacer
    /// que la canción restaurada empiece desde cero.
    #[test]
    fn resume_with_next_ready() {
        let dir = crate::store::offline_dir().unwrap();
        std::fs::create_dir_all(&dir).unwrap();
        let next = dir.join("offline00003.m4a");
        std::fs::copy(std::env::temp_dir().join("t1.m4a"), &next).unwrap();
        let se = crate::store::Session { track: t("r3"), time: 20.0, duration: 60.0, queue: vec![t("offline00003")] };
        let rig = Rig::new(Some(se), false);
        rig.tx.send(Cmd::TogglePause).unwrap();
        std::thread::sleep(Duration::from_millis(3000));
        let s = rig.state();
        let _ = std::fs::remove_file(next);
        assert!(!s.paused && s.time >= 20.0 && s.time < 24.0, "time {}", s.time);
    }

    #[test]
    fn gapless_prefetch() {
        let rig = Rig::new(None, false);
        let (tx, sh) = (rig.tx.clone(), rig.sh.clone());
        tx.send(Cmd::PlayList(vec![t("g1"), t("g2"), t("g3")], 0)).unwrap();
        let t0 = Instant::now();
        let mut saw_loading_after_first = false;
        let mut started_first = false;
        let mut got_g3 = false;
        while t0.elapsed() < Duration::from_secs(40) {
            std::thread::sleep(Duration::from_millis(100));
            let s = sh.lock().unwrap().clone();
            if s.time > 0.3 { started_first = true; }
            if started_first && s.loading { saw_loading_after_first = true; }
            if s.current.as_ref().map(|c| c.id.as_str()) == Some("g3") && s.time > 0.5 { got_g3 = true; break; }
        }
        assert!(got_g3, "no llegó a la tercera");
        assert!(!saw_loading_after_first, "hubo espera de carga entre canciones (no precargó)");
    }

    #[test]
    fn radio_autoplay() {
        let rig = Rig::new(None, true);
        let (tx, sh) = (rig.tx.clone(), rig.sh.clone());
        tx.send(Cmd::PlayNow(t("s0"))).unwrap();
        let t0 = Instant::now();
        let mut ok = false;
        while t0.elapsed() < Duration::from_secs(30) {
            std::thread::sleep(Duration::from_millis(200));
            let s = sh.lock().unwrap().clone();
            if s.current.as_ref().map(|c| c.id.as_str()) == Some("m1") && s.time > 0.3 {
                // m2 (más de 15 min) se descarta; queda m3 en cola
                assert_eq!(s.queue.iter().map(|q| q.id.as_str()).collect::<Vec<_>>(), vec!["m3"]);
                ok = true;
                break;
            }
        }
        assert!(ok, "la radio no siguió");
    }

    #[test]
    fn offline_sleep_speed() {
        // Archivo "descargado": debe sonar sin llamar a yt-dlp
        let dir = crate::store::offline_dir().unwrap();
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::copy(std::env::temp_dir().join("t1.m4a"), dir.join("offline00001.m4a")).unwrap();
        let rig = Rig::new(None, false);
        let (tx, sh) = (rig.tx.clone(), rig.sh.clone());
        tx.send(Cmd::PlayList(vec![t("offline00001"), t("offline00002")], 0)).unwrap();
        assert!(!rig.wait(5, "no sonó el archivo local", |s| s.time > 0.3).loading);
        tx.send(Cmd::SetSpeed(2.0)).unwrap();
        tx.send(Cmd::SleepTimer(Some(0))).unwrap();
        std::thread::sleep(Duration::from_millis(500));
        assert!((sh.lock().unwrap().speed - 2.0).abs() < 0.01);
        assert_eq!(sh.lock().unwrap().sleep_left, Some(-1.0));
        // A 2x, 8 s de audio duran 4 s; al acabar pasa a la siguiente en pausa
        std::thread::sleep(Duration::from_millis(6500));
        let s = sh.lock().unwrap().clone();
        assert_eq!(s.current.as_ref().unwrap().id, "offline00002");
        assert!(s.paused, "no se pausó al acabar la canción");
        assert!(s.sleep_left.is_none());
        let _ = std::fs::remove_file(dir.join("offline00001.m4a"));
    }
}

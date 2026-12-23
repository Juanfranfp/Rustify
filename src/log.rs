//! Registro de errores en %APPDATA%\\Rustify\\rustify.log (para diagnosticar fallos).

use std::io::Write;

fn path() -> Option<std::path::PathBuf> {
    Some(dirs::config_dir()?.join("Rustify").join("rustify.log"))
}

pub fn log(msg: &str) {
    let Some(p) = path() else { return };
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    // Rotar a partir de 1 MB
    if std::fs::metadata(&p).map(|m| m.len() > 1_000_000).unwrap_or(false) {
        let _ = std::fs::rename(&p, p.with_extension("log.old"));
    }
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&p) {
        let _ = writeln!(f, "[{}] {}", fmt_utc(secs), msg);
    }
}

fn fmt_utc(secs: u64) -> String {
    let (d, s) = (secs / 86400, secs % 86400);
    // días desde 1970 -> fecha (algoritmo civil de Howard Hinnant)
    let z = d as i64 + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y}-{m:02}-{day:02} {:02}:{:02}:{:02} UTC", s / 3600, (s / 60) % 60, s % 60)
}

/// Guarda también los cierres inesperados (panic) en el log.
pub fn install_panic_hook() {
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        log(&format!("FALLO GRAVE: {info}"));
        prev(info);
    }));
}

// ---------- Arranque a prueba de fallos ----------
// Antes de cada paso delicado se escribe "PASO <nombre>" y al terminar "OK <nombre>".
// Si la app se cae a mitad, al abrirla otra vez se ve el PASO sin OK y ese paso se desactiva.

fn disabled_path() -> Option<std::path::PathBuf> {
    Some(dirs::config_dir()?.join("Rustify").join("desactivado.txt"))
}

/// Mira cómo acabó el arranque anterior y devuelve los pasos desactivados.
pub fn check_previous_crash() -> Vec<String> {
    let mut disabled: Vec<String> = disabled_path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .map(|s| s.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect())
        .unwrap_or_default();
    if let Some(text) = path().and_then(|p| std::fs::read_to_string(p).ok()) {
        let mut open: Option<String> = None;
        for line in text.lines() {
            if let Some(i) = line.find("] PASO ") {
                open = Some(line[i + 7..].trim().to_string());
            } else if line.contains("] OK ") || line.contains("] Rustify iniciado") {
                open = None;
            }
        }
        // Los fallos gráficos los gestiona el vigilante cambiando de modo, no se desactivan
        if let Some(step) = open.filter(|s| s != "ventana" && s != "primer dibujo") {
            if !disabled.contains(&step) {
                log(&format!("El arranque anterior se cayó en «{step}»: se desactiva"));
                disabled.push(step);
                if let Some(p) = disabled_path() {
                    let _ = std::fs::write(p, disabled.join("\n"));
                }
            }
        }
    }
    disabled
}

pub fn step(name: &str) {
    log(&format!("PASO {name}"));
}

pub fn ok(name: &str) {
    log(&format!("OK {name}"));
}

/// Último paso que empezó y no terminó en el registro (si el proceso se cayó a mitad).
pub fn last_open_step() -> Option<String> {
    let text = std::fs::read_to_string(path()?).ok()?;
    let mut open: Option<String> = None;
    for line in text.lines() {
        if let Some(i) = line.find("] PASO ") {
            open = Some(line[i + 7..].trim().to_string());
        } else if line.contains("] OK ") || line.contains("] Rustify iniciado") {
            open = None;
        }
    }
    open
}

/// Informe listo para pegar: versión, sistema y las últimas líneas del registro.
pub fn report(version: &str) -> String {
    let mut out = format!("Rustify {version} · {} {}\n", std::env::consts::OS, std::env::consts::ARCH);
    #[cfg(target_os = "linux")]
    out.push_str(&format!("Sistema: {}\n", crate::linux::describe()));
    if let Some(dir) = dirs::config_dir().map(|d| d.join("Rustify")) {
        for (f, label) in [("modo_grafico.txt", "Modo gráfico"), ("desactivado.txt", "Pasos desactivados")] {
            if let Ok(t) = std::fs::read_to_string(dir.join(f)) {
                out.push_str(&format!("{label}: {}\n", t.trim().replace('\n', ", ")));
            }
        }
    }
    out.push_str("--- registro (últimas 80 líneas) ---\n");
    if let Some(p) = path() {
        if let Ok(t) = std::fs::read_to_string(p) {
            let lines: Vec<&str> = t.lines().collect();
            let from = lines.len().saturating_sub(80);
            out.push_str(&lines[from..].join("\n"));
        } else {
            out.push_str("(sin registro)");
        }
    }
    out
}

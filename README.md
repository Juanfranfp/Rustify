# Rustify

Reproductor de música ligero para Windows, hecho en Rust por **Juanfran**. Sin Premium, sin cuenta:
el audio sale de YouTube (yt-dlp + mpv) y la interfaz es una ventana propia con estilo «liquid glass».

## Qué hace

- Buscar en **YouTube Music** o en **YouTube completo**, o pegar un enlace de YouTube.
- Cola, playlists guardadas, Me gusta, historial y «Tu resumen».
- Importar playlists, álbumes o canciones sueltas de Spotify (sin API).
- Ecualizador, bucle, aleatorio, velocidad, temporizador, letras sincronizadas, radio automática.
- Descargas para escuchar sin internet, teclas multimedia, bandeja del sistema, mini-reproductor.
- Estado de Discord (opcional) y controles multimedia de Windows.
- Se actualiza solo desde las *releases* de este repositorio.

## Instalar

Descarga `RustifyInstalador.exe` de la última [release](../../releases/latest) y ejecútalo.
Se instala para tu usuario (no pide administrador) e incluye mpv y yt-dlp.

Requisitos: Windows 10 u 11 de 64 bits.

## Compilar

```
cargo build --release --target x86_64-pc-windows-gnu   # desde Linux con mingw
cargo build --release                                  # nativo
```

El instalador se genera con NSIS (`makensis rustify.nsi`) junto a `Rustify.exe`, `mpv.exe`,
`yt-dlp.exe` y `rustify.ico`.

## Actualizaciones

Rustify consulta la última release de este repositorio. Si su versión es mayor que la instalada,
muestra un aviso; con «Actualizar ahora» descarga `RustifyInstalador.exe` (solo desde github.com)
y lo ejecuta en silencio.

## Publicar una versión nueva

1. Cambia `version` en `Cargo.toml` (p. ej. `1.3.1`) y haz commit.
2. `git tag v1.3.1 && git push origin v1.3.1`

GitHub Actions (`.github/workflows/release.yml`) compila para Windows, descarga mpv y yt-dlp,
construye el instalador con NSIS y crea la release con `RustifyInstalador.exe` adjunto.

## Datos

Se guardan en `%APPDATA%\Rustify` (playlists, ajustes, historial, registro de errores).

## Publicar una versión (automático)

1. Sube el número de versión en `Cargo.toml` (por ejemplo `1.3.1`) y haz commit.
2. Crea y sube la etiqueta: `git tag v1.3.1 && git push origin v1.3.1`.
3. GitHub Actions (`.github/workflows/release.yml`) compila, crea `RustifyInstalador.exe` con mpv y
   yt-dlp dentro, y publica la release. La app instalada la detecta sola.

La etiqueta tiene que coincidir con la versión de `Cargo.toml`; si no, el proceso se para.

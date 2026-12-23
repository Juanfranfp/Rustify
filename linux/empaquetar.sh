#!/bin/bash
# Monta Rustify-x86_64.AppImage: un solo archivo con Rustify, mpv, yt-dlp y Deno.
# Uso: linux/empaquetar.sh <ejecutable de rustify> <carpeta de salida>
# Hace falta (Debian/Ubuntu): mpv, squashfs-tools, unzip, curl
set -euo pipefail
exe="$(realpath "$1")"
sal="$(mkdir -p "$2" && realpath "$2")"
raiz="$(cd "$(dirname "$0")/.." && pwd)"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
app="$tmp/app"
mkdir -p "$app/bin" "$app/mpv"

install -m755 "$exe" "$app/bin/rustify"
install -m644 "$raiz/assets/icon.png" "$app/rustify.png"
ln -s rustify.png "$app/.DirIcon"
cat > "$app/rustify.desktop" <<'D'
[Desktop Entry]
Type=Application
Name=Rustify
GenericName=Reproductor de música
Comment=Reproductor de música, hecho por Juanfran
Exec=rustify
Icon=rustify
Terminal=false
Categories=AudioVideo;Audio;Player;
StartupWMClass=rustify
D
cat > "$app/AppRun" <<'D'
#!/bin/sh
export APPDIR="${APPDIR:-$(dirname "$(readlink -f "$0")")}"
exec "$APPDIR/bin/rustify" "$@"
D

# mpv va con todas sus bibliotecas, glibc incluida: así no depende de la versión de la distribución.
# Solo reproduce audio, que sale por el socket de PulseAudio/PipeWire: no necesita drivers del sistema.
mpv="$(command -v mpv)"
cp "$mpv" "$app/mpv/mpv"
if ldd "$mpv" | grep 'not found'; then echo "A mpv le faltan bibliotecas"; exit 1; fi
ldd "$mpv" | awk '$2=="=>"{print $3} $1 ~ /^\//{print $1}' | sort -u | xargs -I{} cp -L {} "$app/mpv/"
cat > "$app/bin/mpv" <<'D'
#!/bin/sh
d="$(dirname "$(readlink -f "$0")")/../mpv"
# PulseAudio primero (PipeWire también lo atiende): el módulo nativo de PipeWire cargaría
# piezas del sistema que pueden no encajar con estas bibliotecas. La coma final deja probar el resto.
exec "$d/ld-linux-x86-64.so.2" --library-path "$d" "$d/mpv" --ao=pulse,alsa, "$@"
D
chmod 755 "$app/AppRun" "$app/bin/mpv" "$app/mpv/ld-linux-x86-64.so.2"

gh=https://github.com
bajar() { curl -fsSL --retry 3 "$1" -o "$2"; }
bajar $gh/yt-dlp/yt-dlp/releases/latest/download/yt-dlp_linux "$app/bin/yt-dlp"
bajar $gh/yt-dlp/yt-dlp/releases/latest/download/SHA2-256SUMS "$tmp/sumas"
echo "$(awk '$2=="yt-dlp_linux"{print $1}' "$tmp/sumas")  $app/bin/yt-dlp" | sha256sum -c -
bajar $gh/denoland/deno/releases/latest/download/deno-x86_64-unknown-linux-gnu.zip "$tmp/deno.zip"
unzip -q "$tmp/deno.zip" deno -d "$app/bin"
bajar $gh/AppImage/type2-runtime/releases/download/continuous/runtime-x86_64 "$tmp/runtime"
chmod 755 "$app/bin/yt-dlp" "$app/bin/deno"
for f in "$app/bin/yt-dlp" "$app/bin/deno" "$tmp/runtime"; do
  [ "$(head -c4 "$f" | tail -c3)" = ELF ] || { echo "Descarga dañada: $f"; exit 1; }
done

mksquashfs "$app" "$tmp/fs" -root-owned -noappend -comp zstd -Xcompression-level 19 -quiet -no-progress
cat "$tmp/runtime" "$tmp/fs" > "$sal/Rustify-x86_64.AppImage"
chmod 755 "$sal/Rustify-x86_64.AppImage"
ls -lh "$sal/Rustify-x86_64.AppImage"

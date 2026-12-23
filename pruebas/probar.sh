#!/bin/bash
# Ejecuta todos los tests en Linux, incluidos los del motor, con mpv de verdad y sin internet.
# Hace falta: mpv, ffmpeg y pulseaudio (se usa una salida de audio virtual, no suena nada).
# Uso: pruebas/probar.sh [filtro de tests]
set -euo pipefail
cd "$(dirname "$0")/.."
raiz="$PWD"
for p in mpv ffmpeg pulseaudio; do command -v $p >/dev/null || { echo "Falta $p"; exit 1; }; done
cargo test --no-run
TMPDIR="$(mktemp -d)"
export TMPDIR
export XDG_CONFIG_HOME="$TMPDIR/config" XDG_DATA_HOME="$TMPDIR/data" XDG_RUNTIME_DIR="$TMPDIR/run" PULSE_SERVER="unix:$TMPDIR/pulse"
mkdir -m 700 "$XDG_RUNTIME_DIR"
pulseaudio -n --daemonize=no --use-pid-file=no --exit-idle-time=-1 -L "module-null-sink sink_name=nulo" \
  -L "module-native-protocol-unix socket=$TMPDIR/pulse auth-anonymous=1" 2>"$TMPDIR/pulse.log" &
pulso=$!
trap 'kill $pulso 2>/dev/null || true; rm -rf "$TMPDIR"' EXIT
ffmpeg -loglevel error -f lavfi -i sine=440:d=8 -c:a aac "$TMPDIR/t1.m4a"
ffmpeg -loglevel error -f lavfi -i sine=330:d=60 -c:a aac "$TMPDIR/t60.m4a"
PATH="$raiz/pruebas/bin:$PATH" cargo test "$@"

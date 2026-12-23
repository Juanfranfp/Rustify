#!/bin/bash
# Prueba la app en el dispositivo o emulador conectado. Lo usa GitHub Actions.
set -u
P=com.juanfran.rustify
APK=app/build/outputs/apk
mal=0

echo "== 1. Pruebas internas (variante de depuración) =="
adb install -r $APK/debug/app-debug.apk || exit 1
adb install -r $APK/androidTest/debug/app-debug-androidTest.apk || exit 1
adb logcat -c
adb shell am instrument -w $P.test/androidx.test.runner.AndroidJUnitRunner | tee salida.txt
if ! grep -q "^OK (" salida.txt; then
    mal=1
    echo "== registro =="; adb logcat -d | grep -E "AndroidRuntime|FATAL|System.out" | tail -90
fi
# Qué hacía el hilo principal si la app se quedó sin responder.
hilos() {
    adb root >/dev/null; sleep 2; adb wait-for-device
    adb logcat -d | grep -E "ANR in|TestRunner|Reason:|Load:|Skipped|slow|% .*(rustify|system_server|dexopt|dex2oat)" | tail -45
    adb shell 'cat /data/anr/*' | tr -d '\r' | awk '/Cmd line:/{r=/rustify/; if(r)print} r&&/^"main"/{p=1;n=0} p{print; if(++n>45||/^$/)p=0}' | head -150
}
[ $mal = 1 ] && { echo "== hilos =="; hilos; adb shell 'rm -f /data/anr/*'; }
rm -rf capturas && mkdir -p capturas && adb pull /sdcard/Android/data/$P/files/shots capturas/interna >/dev/null 2>&1
[ -d capturas/interna ] || adb pull /data/media/0/Android/data/$P/files/shots capturas/interna  # Android 5 como root
adb uninstall $P.test >/dev/null; adb uninstall $P >/dev/null

echo "== 2. El APK final, desde fuera =="
python3 prueba_final.py $APK/release/app-release.apk || { mal=1; echo "== hilos =="; hilos; }

for f in capturas/*/*.png; do
    [ -f "$f" ] || continue
    convert "$f" -resize 480x960 -quality 60 "${f%.png}.jpg" 2>/dev/null || magick "$f" -resize 480x960 -quality 60 "${f%.png}.jpg" || continue
    echo "SHOT-BEGIN $(basename "$(dirname "$f")")-$(basename "${f%.png}")"; base64 -w 4000 "${f%.png}.jpg"; echo "SHOT-END"
done
exit $mal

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
    echo "== registro =="; adb logcat -d | grep -E "AndroidRuntime|ExoPlayerImplInternal|FATAL" | tail -60
fi
rm -rf capturas && mkdir -p capturas && adb pull /sdcard/Android/data/$P/files/shots capturas/interna >/dev/null 2>&1
adb uninstall $P.test >/dev/null; adb uninstall $P >/dev/null

echo "== 2. El APK final, desde fuera =="
python3 prueba_final.py $APK/release/app-release.apk || mal=1

for f in capturas/*/*.png; do
    [ -f "$f" ] || continue
    convert "$f" -resize 480x960 -quality 60 "${f%.png}.jpg" 2>/dev/null || magick "$f" -resize 480x960 -quality 60 "${f%.png}.jpg" || continue
    echo "SHOT-BEGIN $(basename "$(dirname "$f")")-$(basename "${f%.png}")"; base64 -w 4000 "${f%.png}.jpg"; echo "SHOT-END"
done
exit $mal

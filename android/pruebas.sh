#!/bin/bash
# Instala el APK de la variante final en el dispositivo conectado y lo prueba. Lo usa GitHub Actions.
set -u
P=com.juanfran.rustify
adb install -r app/build/outputs/apk/release/app-release.apk || exit 1
adb install -r app/build/outputs/apk/androidTest/release/app-release-androidTest.apk || exit 1
adb logcat -c
adb shell am instrument -w $P.test/androidx.test.runner.AndroidJUnitRunner | tee salida.txt
echo "== memoria =="; adb shell dumpsys meminfo $P | grep -E "TOTAL" | head -2
if ! grep -q "^OK (" salida.txt; then
    echo "== registro =="; adb logcat -d | grep -E "AndroidRuntime|rustify|ExoPlayer|MediaSession" | tail -80
fi
mkdir -p capturas && adb pull /sdcard/Android/data/$P/files/shots capturas >/dev/null 2>&1
for f in capturas/shots/*.png; do
    [ -f "$f" ] || continue
    convert "$f" -resize 480x960 -quality 60 "${f%.png}.jpg" 2>/dev/null || magick "$f" -resize 480x960 -quality 60 "${f%.png}.jpg"
    echo "SHOT-BEGIN $(basename "${f%.png}")"; base64 -w 4000 "${f%.png}.jpg"; echo "SHOT-END"
done
grep -q "^OK (" salida.txt

#!/usr/bin/env python3
"""Prueba el APK final (reducido por R8, sin ganchos de prueba) desde fuera, como lo ve el sistema.

Mete por adb una playlist con audio ya descargado, así que no necesita YouTube. Requiere un emulador con root.
"""
import json, os, re, subprocess, sys, time

P = "com.juanfran.rustify"
OUT = "capturas/final"


def adb(*a, check=False):
    r = subprocess.run(["adb", *a], capture_output=True, text=True, errors="replace", timeout=90)
    if check and r.returncode:
        raise SystemExit(f"adb {a}: {r.stdout}{r.stderr}")
    return r.stdout


def sh(c):
    return adb("shell", c)


def shot(name):
    with open(f"{OUT}/{name}.png", "wb") as f:
        f.write(subprocess.run(["adb", "exec-out", "screencap", "-p"], capture_output=True, timeout=60).stdout)


def media(key):
    """Lo mismo que envían unos auriculares."""
    if SDK == 28:  # aquí `media dispatch` no dice quién llama y eso cierra Media3; unos auriculares sí lo dicen
        # Con la pantalla apagada, las teclas simuladas de Android 9 no llegan a nadie.
        sh("input keyevent 224"); sh("input keyevent 82")
        sh("input keyevent " + {"play-pause": "85", "next": "87"}[key])
    else:
        sh(f"{'cmd media_session' if SDK >= 29 else 'media'} dispatch {key}")


def pid():
    m = re.search(r"^\S+\s+(\d+).*\b%s\s*$" % re.escape(P), sh("ps") + sh("ps -A"), re.M)
    return m and m.group(1)


def tap(text, timeout=25):
    """Pulsa lo que tenga ese texto o descripción."""
    end = time.time() + timeout
    while time.time() < end:
        out = sh("rm -f /data/local/tmp/v.xml; uiautomator dump /data/local/tmp/v.xml 2>&1")
        x = sh("cat /data/local/tmp/v.xml")
        m = re.search(r'(?:text|content-desc)="%s"[^>]*?bounds="\[(\d+),(\d+)\]\[(\d+),(\d+)\]"' % re.escape(text), x)
        if m:
            a, b, c, d = map(int, m.groups())
            sh(f"input tap {(a + c) // 2} {(b + d) // 2}")
            return
        time.sleep(0.5)
    shot("fallo")
    print("en pantalla:", re.findall(r'(?:text|content-desc)="([^"]+)"', x), out.strip()[-300:], x[:600])
    sh(f"kill -3 {pid()}"); time.sleep(3)
    print(sh("dumpsys window windows | grep -E 'mCurrentFocus|mFocusedApp'"))
    raise AssertionError(f"no aparece «{text}»")


def playing():
    """(suena, posición en segundos ahora mismo, título) según Android, no según la app."""
    s = sh("dumpsys media_session")
    i = s.find("package=" + P)
    if i < 0:
        return False, 0, ""
    s = s[i:]
    m = re.search(r"state=PlaybackState \{state=(?:\w+\()?(\d+)\)?, position=(\d+).*?speed=([\d.]+), updated=(\d+)", s)
    title = re.search(r"description=([^\n]*?), ", s)
    if not m:
        return False, 0, ""
    on = m.group(1) == "3"
    up = float(sh("cat /proc/uptime").split()[0]) * 1000  # incluye el tiempo dormido, como elapsedRealtime
    pos = int(m.group(2)) + ((up - int(m.group(4))) * float(m.group(3)) if on else 0)
    return on, pos / 1000, title.group(1) if title else ""


def wait(what, f, timeout=20):
    end = time.time() + timeout
    while time.time() < end:
        if f():
            print("  bien:", what, flush=True)
            return
        time.sleep(0.4)
    shot("fallo")
    raise AssertionError(f"no ocurrió: {what} {playing()}")


def locked_old():
    """El emulador de Android 5 deja de contestar por adb con la pantalla apagada: se apunta desde dentro."""
    with open("vigila.sh", "w") as f:
        f.write("""trap "" HUP
L=/data/local/tmp/vigila.txt
input keyevent 3; sleep 1; input keyevent 223
i=0
while [ $i -lt 16 ]; do
  echo "== $(cat /proc/uptime)" >> $L
  dumpsys power | grep -E "mWakefulness=|Display Power: state|ExoPlayer" >> $L
  dumpsys media_session | grep -E "state=PlaybackState|description=" >> $L
  sleep 5; i=$((i+1))
done
input keyevent 224; input keyevent 82
echo FIN >> $L
""")
    adb("push", "vigila.sh", "/data/local/tmp/vigila.sh", check=True)
    sh("rm -f /data/local/tmp/vigila.txt")
    # Android 5 no trae nohup: la conexión queda abierta y el guion ignora que se corte.
    subprocess.Popen(["adb", "shell", "sh /data/local/tmp/vigila.sh"], stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    time.sleep(110)
    x = ""
    for _ in range(4):
        try:
            x = sh("cat /data/local/tmp/vigila.txt")
        except subprocess.TimeoutExpired:
            print("  adb no contesta", flush=True)
        if "FIN" in x:
            break
        time.sleep(10)
    print(x)
    off = [b for b in x.split("== ")[2:] if "Awake" not in b]
    assert off and all("state=3" in b for b in off), "se paró con la pantalla apagada"
    assert any("Prueba 1" in b for b in off) and any("Prueba 2" in b for b in off), "no pasó a la segunda con la pantalla apagada"
    print("  bien: con la pantalla apagada sigue sonando y pasa sola a la segunda")
    reopen(None)


def main(apk):
    os.makedirs(OUT, exist_ok=True)
    adb("root"); time.sleep(3); adb("wait-for-device")
    adb("install", "-r", apk, check=True)
    adb("logcat", "-c")
    global SDK
    SDK = int(sh("getprop ro.build.version.sdk"))

    # Primer arranque, vacío: crea sus carpetas.
    sh(f"monkey -p {P} -c android.intent.category.LAUNCHER 1")
    tap("Biblioteca")
    shot("1-vacia")
    sh(f"am force-stop {P}")

    tracks = [{"id": f"demo{i:07d}", "title": f"Prueba {i}", "artist": f"Artista {i}", "duration": 60.0} for i in range(1, 4)]
    with open("library.json", "w") as f:
        json.dump({"playlists": [{"name": "Coche", "tracks": tracks}], "downloads": tracks}, f)
    d = f"/data/data/{P}/files"
    adb("push", "library.json", f"{d}/library.json", check=True)
    for t in tracks:
        adb("push", "app/src/androidTest/assets/demo.m4a", f"{d}/offline/{t['id']}.m4a", check=True)
    uid = sh(f"stat -c %u /data/data/{P}").strip()
    if not uid.isdigit():  # Android 5 no trae stat
        uid = str(10000 + int(re.search(r"u0_a(\d+)", sh(f"ls -ld /data/data/{P} || ls -l /data/data")).group(1)))
    sh(f"chown -R {uid}:{uid} {d} ; chown {uid}:{uid} {d}/library.json {d}/offline/*; restorecon -R {d}")

    sh(f"monkey -p {P} -c android.intent.category.LAUNCHER 1")
    tap("Biblioteca"); tap("Coche"); tap("Reproducir")
    wait("suena", lambda: playing()[0] and playing()[1] > 1)
    first = pid()
    shot("2-sonando")

    if SDK < 23:
        return locked_old()
    sh("input keyevent 3"); time.sleep(1); sh("input keyevent 223")
    a = playing()[1]
    time.sleep(20)
    on, b, _ = playing()
    assert on and b - a > 17, f"se paró con la pantalla apagada: {a} -> {b}"
    print(f"  bien: 20 s con la pantalla apagada, {a:.0f} s -> {b:.0f} s")

    wait("pasa sola a la segunda con la pantalla apagada", lambda: "Prueba 2" in playing()[2] and playing()[0], 60)
    media("play-pause"); wait("pausa desde los auriculares", lambda: not playing()[0])
    media("play-pause"); wait("sigue desde los auriculares", lambda: playing()[0])
    media("next"); wait("siguiente desde los auriculares", lambda: "Prueba 3" in playing()[2])
    media("play-pause"); wait("pausa", lambda: not playing()[0])
    assert first and pid() == first, f"la app se cerró por el camino: {first} -> {pid()}"

    print("== memoria =="); print("\n".join(l for l in sh(f"dumpsys meminfo {P}").splitlines() if "TOTAL" in l)[:300])

    reopen("Prueba 3")


def reopen(title):
    """Matar la app y volver: la cola sigue ahí."""
    title = title or playing()[2]
    sh("input keyevent 224"); sh("wm dismiss-keyguard"); sh("input keyevent 82")
    sh(f"am force-stop {P}")
    sh(f"monkey -p {P} -c android.intent.category.LAUNCHER 1")
    tap("Reproducir")
    wait("tras cerrarla del todo retoma la misma canción", lambda: playing()[0] and title in playing()[2])
    shot("3-retomada")

    # Sin YouTube accesible aquí: basta con que la búsqueda falle o responda sin cerrar la app.
    tap("Buscar"); time.sleep(1)
    tap("Canción, artista o enlace"); sh("input text queen"); sh("input keyevent 66"); time.sleep(12)
    shot("4-busqueda")
    assert pid(), "la app se ha cerrado"


try:
    main(sys.argv[1])
    print("FINAL OK")
except Exception as e:
    print("FINAL FALLA:", type(e).__name__, e)
    raise SystemExit(1)
finally:
    log = adb("logcat", "-d")
    print("\n".join(l for l in log.splitlines() if "FATAL" in l or "AndroidRuntime: " in l or "E/AndroidRuntime" in l)[-6000:])

#!/usr/bin/env bash
# Empaquetado para macOS: construye `dist/Pingushot.app` autosuficiente.
#
# Un binario compilado contra el GTK de Homebrew pide sus librerías por ruta
# absoluta (/opt/homebrew/opt/...), así que en otro Mac no arranca. Este script
# copia dentro del bundle todas las dependencias y reescribe sus rutas a
# `@executable_path`, e incluye los recursos que GTK necesita. Después
# comprueba que el bundle arranca y que no le queda ninguna dependencia fuera.
#
# Uso: macos-bundle.sh <versión>
# Compatible con el bash 3.2 de macOS.
set -euo pipefail

VERSION="${1:?uso: macos-bundle.sh <versión>}"
APP="dist/Pingushot.app"
MACOS="$APP/Contents/MacOS"
FRAMEWORKS="$APP/Contents/Frameworks"
RESOURCES="$APP/Contents/Resources"

rm -rf "$APP"
mkdir -p "$MACOS" "$FRAMEWORKS" "$RESOURCES"
cp target/release/pingushot "$MACOS/pingushot"

# ── Librerías dinámicas ──────────────────────────────────────────────────────
# Copia (una sola vez cada una) todas las dependencias que no sean del sistema
# y reescribe las referencias para que se resuelvan dentro del bundle.
#
# Las dependencias también pueden venir como @rpath/… o @loader_path/…: las
# fórmulas recientes de Homebrew se referencian entre sí así (p. ej. freetype
# → brotli). Se resuelven contra el archivo ORIGINAL (no la copia del bundle,
# donde @loader_path ya no significa lo mismo) y, si una @rpath no se
# resuelve con las LC_RPATH del archivo, se busca en las librerías de
# Homebrew antes de fallar.
bundle_dylibs() {
  local orig="$1" file="$2" dep name dest real rpath candidate
  # orig: archivo original respecto al que se resuelven @loader_path/@rpath;
  # file: copia dentro del bundle donde se reescriben las referencias.
  while read -r dep; do
    case "$dep" in
      /usr/lib/* | /System/Library/*) continue ;;
    esac
    name="$(basename "$dep")"
    dest="$FRAMEWORKS/$name"
    real="$dep"
    case "$dep" in
      @loader_path/*) real="$(dirname "$orig")/${dep#@loader_path/}" ;;
      @rpath/*)
        real=""
        while read -r rpath; do
          case "$rpath" in
            @loader_path/*) rpath="$(dirname "$orig")/${rpath#@loader_path/}" ;;
            @loader_path) rpath="$(dirname "$orig")" ;;
          esac
          candidate="$rpath/$name"
          if [ -f "$candidate" ]; then real="$candidate"; break; fi
        done < <(otool -l "$orig" | awk '/LC_RPATH/ {want = 1; next} want && / path / {print $2; want = 0}')
        if [ -z "$real" ]; then
          # Reserva: la propia fórmula «hermana» puede vivir en otro prefijo.
          for candidate in "$(brew --prefix)/lib/$name" "$(brew --prefix)/opt/"*"/lib/$name"; do
            if [ -f "$candidate" ]; then real="$candidate"; break; fi
          done
        fi
        if [ -z "$real" ]; then
          echo "ERROR: no se pudo resolver «$dep» de «$orig»" >&2
          exit 1
        fi ;;
    esac
    if [ ! -f "$dest" ]; then
      cp -L "$real" "$dest" # -L: sigue los enlaces simbólicos de Homebrew
      install_name_tool -id "@rpath/$name" "$dest"
      bundle_dylibs "$real" "$dest"
    fi
    install_name_tool -change "$dep" "@executable_path/../Frameworks/$name" "$file"
  done < <(otool -L "$orig" | tail -n +2 | awk '{print $1}')
}
bundle_dylibs "$MACOS/pingushot" "$MACOS/pingushot"

# ── Recursos ─────────────────────────────────────────────────────────────────
# Esquemas de GSettings: GTK los busca respecto a las librerías, lo que fuera
# de Homebrew no funciona; el ejecutable apunta a esta copia al arrancar
# (ver `setup_bundle_env` en src/main.rs). Se compilan a partir de los XML que
# instalan las fórmulas: Homebrew no guarda una copia compilada dentro del
# prefijo de glib, sino en el prefijo global.
SCHEMAS_SRC="$(brew --prefix)/share/glib-2.0/schemas"
SCHEMAS="$RESOURCES/share/glib-2.0/schemas"
mkdir -p "$SCHEMAS"
cp "$SCHEMAS_SRC"/*.gschema.xml "$SCHEMAS/"
glib-compile-schemas "$SCHEMAS"

if [ -f "$(brew --prefix fontconfig 2>/dev/null || true)/etc/fonts/fonts.conf" ]; then
  mkdir -p "$RESOURCES/etc"
  cp -R "$(brew --prefix fontconfig)/etc/fonts" "$RESOURCES/etc/fonts"
  # La caché de tipos de letra pasa al directorio del usuario: la ruta de
  # Homebrew no existe fuera de la máquina donde se compiló.
  sed -i '' 's|<cachedir>[^<]*</cachedir>|<cachedir prefix="xdg">fontconfig</cachedir>|g' \
    "$RESOURCES/etc/fonts/fonts.conf"
fi

# ── Icono y descriptor ───────────────────────────────────────────────────────
ICONSET="dist/pingushot.iconset"
mkdir -p "$ICONSET"
for size in 16 32 128 256 512; do
  sips -z "$size" "$size" assets/logo.png --out "$ICONSET/icon_${size}x${size}.png" >/dev/null
  sips -z "$((size * 2))" "$((size * 2))" assets/logo.png \
    --out "$ICONSET/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$ICONSET" -o "$RESOURCES/pingushot.icns"

# El número de compilación solo admite puntos y dígitos.
BUILD_NUMBER="$(printf '%s' "$VERSION" | sed 's/[^0-9.]/./g')"
cat > "$APP/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>Pingushot</string>
  <key>CFBundleDisplayName</key><string>Pingushot</string>
  <key>CFBundleIdentifier</key><string>io.github.maalfer.pingushot</string>
  <key>CFBundleVersion</key><string>${BUILD_NUMBER}</string>
  <key>CFBundleShortVersionString</key><string>${VERSION}</string>
  <key>CFBundleExecutable</key><string>pingushot</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleIconFile</key><string>pingushot</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
EOF

# Firma ad-hoc: obligatoria en Apple Silicon (las cabeceras modificadas
# invalidan la firma original). No elimina el aviso de Gatekeeper al descargar
# la app, pero da una firma consistente para el permiso de Grabación de pantalla.
# Firma. Sin certificado propio se usa ad-hoc (identidad nueva en cada
# build, y el permiso de Grabación de pantalla vuelve a pedirse tras cada
# actualización). Si en el llavero existe un certificado de firma propio
# (crea uno una sola vez con `packaging/macos-create-cert.sh`), se usa ése:
# identidad estable → el permiso concedido sobrevive a las actualizaciones.
SIGN_IDENTITY="$(security find-identity -v -p codesigning 2>/dev/null | awk -F'"' '/Pingushot/ {print $2; exit}')"
if [ -n "$SIGN_IDENTITY" ]; then
  echo ">> Firma con identidad estable: $SIGN_IDENTITY"
  codesign --force --deep --sign "$SIGN_IDENTITY" "$APP"
else
  echo ">> Sin certificado propio: firma ad-hoc (identidad nueva en cada build)"
  # Obligatoria en Apple Silicon (las cabeceras modificadas invalidan la
  # firma original). No elimina el aviso de Gatekeeper al descargar la app,
  # pero da una firma consistente para el permiso de Grabación de pantalla.
  codesign --force --deep --sign - "$APP"
fi

# ── Comprobaciones ───────────────────────────────────────────────────────────
# 1) Ninguna dependencia puede quedar fuera del bundle, salvo las del sistema.
outside="$(otool -L "$MACOS/pingushot" "$FRAMEWORKS"/*.dylib | awk '{print $1}' |
  grep -v ':$' | grep -Ev '^(@|/usr/lib/|/System/Library/)' || true)"
if [ -n "$outside" ]; then
  echo "ERROR: dependencias fuera del bundle:" >&2
  echo "$outside" >&2
  exit 1
fi

# 2) Arranca con lo que lleva dentro, con GTK, PNG y tipos de letra operativos.
LOG="$(mktemp)"
if ! "$MACOS/pingushot" doctor >"$LOG" 2>&1; then
  cat "$LOG" >&2
  echo "ERROR: el ejecutable del bundle no arranca" >&2
  exit 1
fi
cat "$LOG"
for expected in "GTK: *OK" "Cargador PNG: *OK" "Tipos de letra: *OK"; do
  if ! grep -qE "^ *${expected}" "$LOG"; then
    echo "ERROR: falta «${expected}» en el diagnóstico del bundle" >&2
    exit 1
  fi
done

echo ">> Bundle listo: $(find "$APP" -type f | wc -l | tr -d ' ') archivos, $(du -sh "$APP" | cut -f1)"

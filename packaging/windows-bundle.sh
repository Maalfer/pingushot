#!/usr/bin/env bash
# Empaquetado para Windows: reúne junto al ejecutable el runtime de GTK con el
# que se compiló (MSYS2), en una carpeta reubicable:
#
#   <destino>/bin/pingushot.exe   + todas las DLL de las que depende
#   <destino>/etc/…               configuración (tipos de letra, settings de GTK)
#   <destino>/share/…               esquemas de GSettings
#
# GTK y GLib localizan sus recursos respecto a la carpeta donde está su DLL, y
# el ejecutable fija las variables de entorno necesarias al arrancar (ver
# `setup_bundle_env` en src/main.rs). Sin esto, el ejecutable no arranca en un
# equipo que no tenga GTK instalado.
#
# Uso (desde el shell de MSYS2): windows-bundle.sh <carpeta destino> <pingushot.exe>
set -euo pipefail

DEST="${1:?uso: windows-bundle.sh <carpeta destino> <pingushot.exe>}"
EXE="${2:?uso: windows-bundle.sh <carpeta destino> <pingushot.exe>}"
PREFIX="${MINGW_PREFIX:-/mingw64}"
# El `timeout` de coreutils, capturado antes de quitar MSYS2 del PATH: Windows
# trae otro programa llamado timeout.exe, con otra sintaxis.
TIMEOUT_BIN="$(command -v timeout)"

mkdir -p "$DEST/bin"
strip "$EXE"
cp "$EXE" "$DEST/bin/pingushot.exe"

# Copia, de forma recursiva y una sola vez cada una, las DLL de MSYS2 de las
# que depende un binario. Se lee la tabla de importación (objdump) y cada DLL se
# resuelve por su nombre en bin/ del prefijo; las DLL de Windows (KERNEL32,
# api-ms-*, …) no están ahí y se omiten: las aporta el sistema.
copy_deps() {
  local file dll src seen=' ' queue=("$1")
  while [ ${#queue[@]} -gt 0 ]; do
    file="${queue[0]}"
    queue=("${queue[@]:1}")
    # objdump -p → «DLL Name: libgtk-3-0.dll»
    while read -r dll; do
      [ -n "$dll" ] || continue
      case "$seen" in *" $dll "*) continue ;; esac
      seen="$seen$dll "
      src="$PREFIX/bin/$dll"
      [ -f "$src" ] || continue
      cp -n "$src" "$DEST/bin/"
      queue+=("$src")
    done < <(objdump -p "$file" | sed -n 's/^[[:space:]]*DLL Name:[[:space:]]*//p')
  done
}
copy_deps "$DEST/bin/pingushot.exe"
echo ">> $(find "$DEST/bin" -name '*.dll' | wc -l) DLL copiadas junto al ejecutable:"
find "$DEST/bin" -name '*.dll' -printf '   %f\n' | sort

# Recursos que GTK, GLib y fontconfig buscan respecto a su DLL.
copy_if_exists() {
  local src="$1" dst="$2"
  if [ -e "$src" ]; then
    mkdir -p "$(dirname "$dst")"
    cp -R "$src" "$dst"
  fi
}
copy_if_exists "$PREFIX/etc/gtk-3.0/settings.ini" "$DEST/etc/gtk-3.0/settings.ini"
copy_if_exists "$PREFIX/etc/fonts" "$DEST/etc/fonts"
copy_if_exists "$PREFIX/share/glib-2.0/schemas/gschemas.compiled" \
  "$DEST/share/glib-2.0/schemas/gschemas.compiled"

# Comprobación: el paquete debe arrancar con sus propias DLL, sin MSYS2 en el
# PATH, y con GTK, el cargador de PNG y los tipos de letra funcionales.
echo ">> Comprobando el paquete (sin MSYS2 en el PATH)…"
LOG="$(mktemp)"
# Con límite de tiempo: si el cargador mostrara un aviso por DLL ausente, el
# trabajo quedaría colgado.
if ! PATH="$PWD/$DEST/bin:/c/Windows/System32:/c/Windows" "$TIMEOUT_BIN" 180 "$DEST/bin/pingushot.exe" doctor > "$LOG" 2>&1; then
  cat "$LOG"
  echo "ERROR: el ejecutable empaquetado no arranca (¿falta alguna DLL?)"
  exit 1
fi
cat "$LOG"
for expected in "GTK: *OK" "Cargador PNG: *OK" "Tipos de letra: *OK"; do
  if ! grep -qE "^ *${expected}" "$LOG"; then
    echo "ERROR: falta «${expected}» en el diagnóstico del paquete"
    exit 1
  fi
done

echo ">> Paquete listo: $(find "$DEST" -type f | wc -l) archivos, $(du -sh "$DEST" | cut -f1)"

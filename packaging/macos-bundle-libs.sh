#!/usr/bin/env bash
# Reúne en <Frameworks> todas las librerías dinámicas de las que depende un
# ejecutable (salvo las del sistema) y reescribe las referencias para que se
# resuelvan dentro del bundle:
#
#   - las dependencias se resuelven también cuando están escritas como
#     @rpath/… o @loader_path/… (Homebrew usa ambas formas);
#   - todas pasan a «@executable_path/../Frameworks/<nombre>».
#
# Al terminar comprueba que no queda ninguna dependencia fuera del bundle o del
# sistema. Uso: macos-bundle-libs.sh <ejecutable> <carpeta Frameworks>
# Compatible con el bash 3.2 de macOS.
set -euo pipefail

EXE="${1:?uso: macos-bundle-libs.sh <ejecutable> <carpeta Frameworks>}"
FRAMEWORKS="${2:?uso: macos-bundle-libs.sh <ejecutable> <carpeta Frameworks>}"
EXE_DIR="$(dirname "$EXE")" # @executable_path apunta al directorio del ejecutable

# Dependencias declaradas por un archivo (sin la primera línea de `otool -L`,
# que es el nombre del archivo).
deps_of() {
  otool -L "$1" | tail -n +2 | awk '{print $1}'
}

# Identificador propio de un archivo (vacío en un ejecutable): aparece en
# `otool -L` como si fuera una dependencia y hay que saltarlo.
own_id() {
  otool -D "$1" | tail -n +2
}

# Rutas de búsqueda (LC_RPATH) de un archivo, una por línea.
rpaths_of() {
  otool -l "$1" | awk '/LC_RPATH/ {want = 1; next} want && / path / {print $2; want = 0}'
}

# Resuelve una dependencia a la ruta real de su archivo.
#   /absoluta…                     se usa tal cual
#   @loader_path/…  @executable_path/…  relativas al archivo que la declara
#   @rpath/…                       se busca en las LC_RPATH de ese archivo
resolve_dep() {
  local file="$1" dep="$2" dir name rpath
  dir="$(dirname "$file")"
  case "$dep" in
    @loader_path/*) echo "$dir/${dep#@loader_path/}"; return 0 ;;
    @executable_path/*) echo "$EXE_DIR/${dep#@executable_path/}"; return 0 ;;
    @rpath/*) name="$(basename "$dep")" ;;
    *) echo "$dep"; return 0 ;;
  esac
  while read -r rpath; do
    case "$rpath" in
      @loader_path/*) rpath="$dir/${rpath#@loader_path/}" ;;
      @loader_path) rpath="$dir" ;;
      @executable_path/*) rpath="$EXE_DIR/${rpath#@executable_path/}" ;;
      @executable_path) rpath="$EXE_DIR" ;;
    esac
    if [ -f "$rpath/$name" ]; then echo "$rpath/$name"; return 0; fi
  done < <(rpaths_of "$file")
  # Si ya está en el bundle (se copió siguiendo otra referencia), vale.
  if [ -f "$FRAMEWORKS/$name" ]; then echo "$FRAMEWORKS/$name"; return 0; fi
  return 1
}

# Procesa las dependencias de una librería. `file` es la copia dentro del
# bundle, donde se reescriben las referencias; `orig` es el archivo original,
# respecto al que se resuelven @loader_path y las LC_RPATH (en la copia esas
# rutas no tienen sentido).
process_deps() {
  local file="$1" orig="$2" dep real own
  own="$(own_id "$orig")"
  while read -r dep; do
    [ -n "$dep" ] || continue
    if [ "$dep" = "$own" ]; then continue; fi
    case "$dep" in
      /usr/lib/* | /System/Library/*) continue ;; # del sistema
    esac
    real="$(resolve_dep "$orig" "$dep")" || {
      echo "ERROR: no se encuentra la dependencia «$dep» de «$orig»" >&2
      return 1
    }
    add_lib "$real"
    install_name_tool -change "$dep" \
      "@executable_path/../Frameworks/$(basename "$real")" "$file"
  done < <(deps_of "$orig")
}

# Copia una librería en el bundle (una sola vez) y procesa sus dependencias.
add_lib() {
  local real="$1" dest
  dest="$FRAMEWORKS/$(basename "$real")"
  [ -f "$dest" ] && return 0
  cp -L "$real" "$dest" # -L: sigue los enlaces simbólicos de Homebrew
  process_deps "$dest" "$real"
}

process_deps "$EXE" "$EXE"

# ── Comprobación ─────────────────────────────────────────────────────────────
# Ninguna dependencia puede quedar fuera del bundle, salvo las del sistema.
missing="$(
  for file in "$EXE" "$FRAMEWORKS"/*.dylib; do
    own="$(own_id "$file")"
    deps_of "$file" | while read -r dep; do
      if [ "$dep" = "$own" ]; then continue; fi
      case "$dep" in
        /usr/lib/* | /System/Library/*) continue ;;
      esac
      name="$(basename "$dep")"
      [ -f "$FRAMEWORKS/$name" ] || echo "$file -> $dep"
    done
  done
)"
if [ -n "$missing" ]; then
  echo "ERROR: dependencias que no están dentro del bundle:" >&2
  echo "$missing" >&2
  exit 1
fi

echo ">> $(find "$FRAMEWORKS" -name '*.dylib' | wc -l | tr -d ' ') librerías dentro del bundle"

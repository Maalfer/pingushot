#!/usr/bin/env bash
# Release rápido de pingushot.
#
# Uso:
#   ./release.sh           → versión 0.2.<unix-timestamp> (p. ej. 0.2.1765123456)
#   ./release.sh 0.3       → versión 0.3.<unix-timestamp>
#
# Actualiza Cargo.toml/Cargo.lock, commitea, crea el tag v* y hace push.
# Los workflows de GitHub Actions construyen .deb, .exe, .dmg y el repo APT.
set -euo pipefail
cd "$(dirname "$0")"

BASE="${1:-0.2}"
PATCH="$(date +%s)"
VERSION="${BASE}.${PATCH}"
TAG="v${VERSION}"

echo "==> Nueva versión: ${VERSION}"

# Actualiza la versión en Cargo.toml (primera línea 'version = "..."').
# perl -pi es portable (el `0,/re/` de GNU sed no existe en el BSD sed de macOS).
perl -pi -E "s/^version = \".*\"/version = \"${VERSION}\"/" Cargo.toml

# Regenera Cargo.lock con la nueva versión del paquete
grep -q "^version = \"${VERSION}\"" Cargo.toml
cargo check -q

git add Cargo.toml Cargo.lock
git commit -m "Release ${TAG}"
git tag "${TAG}"
git push origin master "${TAG}"

echo "==> Release ${TAG} publicada. Los workflows de GitHub Actions empezarán a compilar."
echo "    Sigue el progreso con: gh run list"

#!/usr/bin/env bash
# Crea un certificado autofirmado de firma de código «Pingushot Developer»
# e lo importa en el llavero de sesión. Solo hace falta ejecutarlo UNA vez
# por Mac: a partir de entonces, `macos-bundle.sh` lo detecta y firma con
# él, de modo que macOS conserva el permiso de Grabación de pantalla
# concedido entre compilaciones y actualizaciones de la app.
#
# Requiere: openssl (viene con las Command Line Tools) y la contraseña del
# llavero de sesión para permitir a codesign usar la clave.
#
# Uso: bash packaging/macos-create-cert.sh
set -euo pipefail
cd "$(dirname "$0")"

CERT_NAME="Pingushot Developer"
KEYCHAIN="$(security default-keychain -d user 2>/dev/null | awk '{print $NF}' | tr -d '"')"

if security find-identity -v -p codesigning 2>/dev/null | grep -q "$CERT_NAME"; then
  echo "==> El certificado «$CERT_NAME» ya existe; nada que hacer."
  exit 0
fi

echo "==> Generando clave y certificado autofirmado «$CERT_NAME» (10 años)…"
TMP="$(mktemp -d)"
openssl req -x509 -newkey rsa:2048 -sha256 -days 3650 -nodes \
  -keyout "$TMP/key.pem" -out "$TMP/cert.pem" \
  -subj "/CN=$CERT_NAME/O=Pingushot" \
  -addext "keyUsage=digitalSignature" \
  -addext "extendedKeyUsage=codeSigning" \
  -addext "basicConstraints=critical,CA:FALSE"

echo "==> Empaquetando PKCS#12…"
# Algoritmos legacy: el «security» de macOS no acepta el PKCS12 moderno
# (AES-256/SHA-256) que OpenSSL 3 genera por defecto.
openssl pkcs12 -export -out "$TMP/pingushot-dev.p12" \
  -inkey "$TMP/key.pem" -in "$TMP/cert.pem" \
  -password pass:pingushot \
  -macalg sha1 -certpbe PBE-SHA1-3DES -keypbe PBE-SHA1-3DES

echo "==> Importando en el llavero de sesión…"
security import "$TMP/pingushot-dev.p12" -k "$KEYCHAIN" -P pingushot -T /usr/bin/codesign

# Permite a codesign (y a todo lo firmado por Apple) usar la clave sin
# preguntar cada vez. Este paso pide la contraseña del llavero de sesión.
echo -n "==> Contraseña del llavero de sesión (para habilitar el uso de la clave): "
read -rs KC_PASS
echo
security set-key-partition-list -S apple-tool:,apple: -k "$KC_PASS" "$KEYCHAIN" > /dev/null

rm -rf "$TMP"

echo
echo "==> Hecho. Identidad disponible:"
security find-identity -v -p codesigning | grep "$CERT_NAME" || true
echo
echo "A partir de ahora, `bash packaging/macos-bundle.sh <versión>` firma con"
echo "esta identidad y macOS recordará el permiso de Grabación de pantalla"
echo "entre compilaciones."
echo
echo "NOTA: si al firmar codesign pregunta por el acceso a la clave, pulsa"
echo "«Permitir siempre» una vez."

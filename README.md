<p align="center">
  <img src="assets/logo.png" alt="Pingushot" width="160" />
</p>

# Pingushot

Capturador de pantalla para Wayland (GNOME, COSMIC, KDE Plasma), estilo Flameshot.

- Captura vía `xdg-desktop-portal`
- Selector de región propio
- Editor de anotaciones (flecha, rectángulo, elipse, línea, lápiz, marcador, texto, pixelado), accesible desde el teclado y con lectores de pantalla
- Bandeja del sistema, guardar/copiar al portapapeles

> **Dependencias en tiempo de ejecución:** `xdg-desktop-portal` (viene con el escritorio) y, para copiar al portapapeles, `wl-clipboard` (`wl-copy`/`wl-paste`). Sin `wl-clipboard` la app funciona igual —capturas, editor y guardado— pero la copia al portapapeles usa un fallback GTK que solo es fiable en algunos compositores. En Debian/Ubuntu: `sudo apt install wl-clipboard`.

## Instalación

### Debian / Ubuntu (.deb)

Descarga el `.deb` desde [Releases](https://github.com/Maalfer/pingushot/releases) e instala:

```bash
sudo apt install ./pingushot_*_amd64.deb
```

### Repositorio APT

El repositorio está firmado con GPG. Importa la clave una vez y añade la fuente:

```bash
wget -qO- https://maalfer.github.io/pingushot/pingushot.asc | gpg --dearmor | sudo tee /usr/share/keyrings/pingushot-archive-keyring.gpg > /dev/null

sudo tee /etc/apt/sources.list.d/pingushot.sources <<'EOF' > /dev/null
Types: deb
URIs: https://maalfer.github.io/pingushot
Suites: stable
Components: main
Architectures: amd64
Signed-By: /usr/share/keyrings/pingushot-archive-keyring.gpg
EOF
sudo apt update
sudo apt install pingushot wl-clipboard
```

> La huella de la clave de firma es `AD7E2BD9F92C3709569BE22868F766C47E81F09E`. El formato deb822 (`.sources`) es el que recomienda apt, y `Architectures: amd64` evita el aviso «Omitiendo el uso del fichero … binary-i386/Packages» en equipos con multiarch (i386) activado.

> Si ya tenías el repositorio configurado con el fichero antiguo `pingushot.list` o con una entrada `Trusted: yes`, borra ese fichero para no duplicar la fuente.

> `wl-clipboard` es la dependencia externa para copiar capturas al portapapeles en Wayland (ver nota de dependencias arriba).

> Nota: el repositorio APT se publica automáticamente desde GitHub Actions (workflow `Publish APT Repository`) con cada tag `v*`, en la rama `gh-pages`. El histórico de versiones se conserva en `pool/`; `apt` siempre ofrece la más reciente.

### macOS (Homebrew)

```bash
brew install maalfer/pingushot/pingushot
```

Para actualizar a la última release:

```bash
brew upgrade maalfer/pingushot/pingushot
```

El cask instala `Pingushot.app` en Aplicaciones a partir del `.dmg` de Releases (incluye sus propias librerías de GTK) y le quita la cuarentena automáticamente. Aún pedirá el permiso de *Grabación de pantalla* la primera vez que capture (Ajustes del Sistema → Privacidad y seguridad → Grabación de pantalla).

Al abrir la app, el icono queda en la **barra de menús**: clic para capturar, clic derecho para el menú (captura completa, carpeta de capturas, salir).

### macOS (.dmg)

Descarga el `.dmg` desde [Releases](https://github.com/Maalfer/pingushot/releases), ábrelo y arrastra Pingushot a Aplicaciones. La app incluye sus propias librerías (GTK): no hace falta instalar nada más.

> La app no está firmada con una cuenta de desarrollador de Apple. La primera vez, ábrela con clic derecho → **Abrir** (o ejecuta `xattr -d com.apple.quarantine /Applications/Pingushot.app`). Pedirá el permiso de *Grabación de pantalla*.

### Windows (.zip)

Descarga el `.zip` desde [Releases](https://github.com/Maalfer/pingushot/releases), **extrae todo su contenido en una carpeta** (el ejecutable necesita las DLL de GTK que van a su lado) y ejecuta `pingushot.exe`.

> Nota: Pingushot está diseñado principalmente para Linux Wayland. En macOS y Windows se puede usar el editor sobre imágenes existentes (`pingushot edit imagen.png`); la captura de pantalla solo está disponible en Linux y macOS. Los paquetes se generan automáticamente por CI.

## Desde código fuente

Dependencias (Debian/Ubuntu):

```bash
sudo apt install libgtk-3-dev libcairo2-dev libgdk-pixbuf2.0-dev libdbus-1-dev pkg-config wl-clipboard
```

Compilar y ejecutar:

```bash
cargo build --release
./target/release/pingushot
```

### macOS: permiso de Grabación de pantalla estable (mantenimiento)

Las builds de macOS van firmadas ad-hoc: cada compilación tiene una firma
distinta y macOS vuelve a pedir el permiso de Grabación de pantalla. Para
que el permiso sobreviva a las actualizaciones, crea una vez un certificado
propio en cada Mac de desarrollo:

```bash
bash packaging/macos-create-cert.sh
```

(pide la contraseña del llavero). A partir de entonces `macos-bundle.sh`
detecta el certificado «Pingushot Developer» y firma con él. Los usuarios
finales que instalen un build ad-hoc (CI) verán el diálogo de permiso
guiado al arrancar la app.

## Uso rápido

```bash
pingushot                 # residente en la bandeja del sistema (Linux, macOS y Windows)
pingushot capture         # captura con selector de región + editor
pingushot capture --mode fullscreen
pingushot edit imagen.png
pingushot doctor          # diagnóstico del entorno (portal, portapapeles, GTK…)
pingushot tray            # igual que `pingushot`
```

Al abrir la app queda residente en la bandeja: **clic izquierdo** en el icono lanza la captura de región al instante y el **clic derecho** abre el menú (captura completa, carpeta de capturas, salir). Cerrar la ventana del editor no cierra la app: sigue en la bandeja hasta que elijas *Salir*.

**Atajos globales de teclado**: menú de la bandeja → *Atajos de teclado…* → pulsa un campo y teclea la combinación (p. ej. `Ctrl+Alt+P`) → *Guardar*. A partir de ese momento el atajo lanza la captura aunque la app no tenga el foco. En macOS y Windows se aplican al instante; en Linux (Wayland) usan el portal GlobalShortcuts del escritorio (GNOME 48+, KDE Plasma 6+, COSMIC) y se aplican al reiniciar la app. La configuración se guarda en:
- Linux: `~/.config/pingushot/atajos.conf`
- macOS: `~/Library/Application Support/pingushot/atajos.conf`
- Windows: `%APPDATA%\pingushot\atajos.conf`

## Editor: teclado y accesibilidad

| Tecla | Acción |
| --- | --- |
| `1`–`9` | Elegir herramienta |
| `Tab` / `Shift+Tab` | Con *Seleccionar y mover*: recorrer las anotaciones (el lienzo debe tener el foco) |
| `Flechas` / `Shift+Flechas` | Mover la anotación seleccionada 1 px / 10 px |
| `Supr` | Eliminar la anotación seleccionada (se puede deshacer) |
| `Ctrl+Z` / `Ctrl+Shift+Z` o `Ctrl+Y` | Deshacer / rehacer |
| `Ctrl+C`, `Ctrl+S`, `Esc` | Copiar, guardar, cancelar |
| `Alt` + letra subrayada | Activar botones de la barra de título |

Todos los botones llevan nombre accesible, la herramienta activa se anuncia como seleccionada y los iconos siguen el color del tema (claro u oscuro). Mientras se escribe en un campo (grosor o texto), las teclas van al campo, como en cualquier aplicación.

## Licencia

GPL-3.0-or-later

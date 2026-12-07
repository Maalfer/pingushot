# Pingushot

Capturador de pantalla para Wayland (GNOME, COSMIC, KDE Plasma), estilo Flameshot.

- Captura vía `xdg-desktop-portal`
- Selector de región propio
- Editor de anotaciones (flecha, rectángulo, elipse, línea, lápiz, texto, blur)
- Bandeja del sistema, guardar/copiar al portapapeles

## Instalación

### Debian / Ubuntu (.deb)

Descarga el `.deb` desde [Releases](https://github.com/Maalfer/pingushot/releases) e instala:

```bash
sudo apt install ./pingushot_*_amd64.deb
```

### Repositorio APT

```bash
echo "deb [trusted=yes] https://maalfer.github.io/pingushot stable main" | sudo tee /etc/apt/sources.list.d/pingushot.list
sudo apt update
sudo apt install pingushot
```

> Nota: el repositorio APT se publica desde GitHub Actions (workflow `Publish APT Repository`) en la rama `gh-pages`.

### macOS (.dmg)

Descarga el `.dmg` desde [Releases](https://github.com/Maalfer/pingushot/releases), ábrelo y arrastra Pingushot a Aplicaciones.

### Windows (.exe / .zip)

Descarga el `.zip` desde [Releases](https://github.com/Maalfer/pingushot/releases), extráelo y ejecuta `pingushot.exe`.

> Nota: Pingushot está diseñado principalmente para Linux Wayland. Los paquetes de macOS/Windows se generan automáticamente por CI.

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

## Uso rápido

```bash
pingushot                 # modo bandeja
pingushot capture         # captura con selector de región + editor
pingushot capture --mode fullscreen
pingushot edit imagen.png
pingushot doctor
```

## Licencia

GPL-3.0-or-later

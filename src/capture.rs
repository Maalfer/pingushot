use anyhow::{anyhow, Context, Result};
#[cfg(all(unix, not(target_os = "macos")))]
use ashpd::desktop::screenshot::Screenshot;
use chrono::Local;
use gdk_pixbuf::Pixbuf;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[cfg(all(unix, not(target_os = "macos")))]
async fn request_uri(interactive: bool) -> Result<String> {
    // Usa xdg-desktop-portal (funciona bien en GNOME, KDE Plasma y COSMIC)
    let response = Screenshot::request()
        .interactive(interactive)
        .modal(true)
        .send()
        .await
        .context("Falló la solicitud al portal de capturas (xdg-desktop-portal)")?
        .response()
        .context("El portal no devolvió una respuesta válida (¿se canceló la captura?)")?;

    Ok(response.uri().as_str().to_string())
}

/// Copia el resultado del portal (file:// o clipboard://) a `dest_path`.
#[cfg(all(unix, not(target_os = "macos")))]
fn materialize_capture(uri: &str, dest_path: &Path) -> Result<()> {
    if let Some(src_path) = uri_to_path(uri) {
        // El portal devolvió un archivo temporal; lo copiamos a destino.
        fs::copy(&src_path, dest_path).with_context(|| {
            format!(
                "No se pudo copiar la captura de {} a {}",
                src_path.display(),
                dest_path.display()
            )
        })?;
    } else if uri.starts_with("clipboard://") {
        // Algunos portales (p. ej. COSMIC) dejan la captura en el portapapeles.
        save_from_clipboard(dest_path)
            .context("El portal dejó la captura en el portapapeles, pero no se pudo leer")?;
    } else {
        return Err(anyhow!("URI de captura no soportada: {uri}"));
    }
    Ok(())
}

#[cfg(unix)]
fn temp_path(prefix: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "pingushot-{}-{}-{}.png",
        prefix,
        std::process::id(),
        Local::now().format("%Y%m%d-%H%M%S")
    ))
}

#[cfg_attr(target_os = "macos", allow(dead_code))] // macOS usa `screencapture -i`
/// Captura de pantalla completa SIN selector del portal.
/// Devuelve la ruta de un archivo temporal con la captura cruda
/// (todas las pantallas según lo que devuelva el portal).
pub async fn capture_raw_fullscreen() -> Result<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        let dest_path = temp_path("raw");
        screencapture(&["-x"], &dest_path)?;
        Ok(dest_path)
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let uri = request_uri(false).await?;
        let dest_path = temp_path("raw");
        materialize_capture(&uri, &dest_path)?;
        Ok(dest_path)
    }
    #[cfg(windows)]
    {
        Err(anyhow!(
            "La captura de pantalla no está soportada en Windows (solo Linux Wayland y macOS)"
        ))
    }
}

/// En macOS no existe xdg-desktop-portal: se usa `screencapture`.
/// `-i` activa el selector interactivo nativo de macOS.
#[cfg(target_os = "macos")]
fn screencapture(extra_args: &[&str], dest: &Path) -> Result<()> {
    let status = Command::new("screencapture")
        .args(extra_args)
        .arg("-x")
        .arg(dest)
        .status()
        .context("No se pudo ejecutar 'screencapture'")?;
    let nonempty = dest.metadata().map(|m| m.len() > 0).unwrap_or(false);
    if !status.success() || !nonempty {
        let _ = fs::remove_file(dest);
        return Err(anyhow!(
            "screencapture no produjo imagen (¿captura cancelada o falta el permiso de Grabación de Pantalla en Ajustes del Sistema?)"
        ));
    }
    Ok(())
}

/// Copia un archivo temporal (p. ej. la selección del selector) al
/// directorio de salida con nombre timestamped. Devuelve la ruta final.
pub fn save_temp_as(src: &Path, output_dir: Option<&Path>) -> Result<PathBuf> {
    let dest_dir = resolve_output_dir(output_dir)?;
    fs::create_dir_all(&dest_dir)
        .with_context(|| format!("No se pudo crear el directorio: {}", dest_dir.display()))?;

    let filename = format!("pingushot-{}.png", Local::now().format("%Y-%m-%d_%H-%M-%S"));
    let dest_path = dest_dir.join(filename);
    fs::copy(src, &dest_path).with_context(|| {
        format!(
            "No se pudo copiar {} a {}",
            src.display(),
            dest_path.display()
        )
    })?;
    Ok(dest_path)
}

#[cfg_attr(windows, allow(unused_variables))] // en Windows solo se devuelve el error
pub async fn capture_screenshot(interactive: bool, output_dir: Option<&Path>) -> Result<PathBuf> {
    let dest_dir = resolve_output_dir(output_dir)?;
    fs::create_dir_all(&dest_dir)
        .with_context(|| format!("No se pudo crear el directorio: {}", dest_dir.display()))?;

    let filename = format!("pingushot-{}.png", Local::now().format("%Y-%m-%d_%H-%M-%S"));
    let dest_path = dest_dir.join(filename);

    #[cfg(target_os = "macos")]
    {
        let args: &[&str] = if interactive { &["-i"] } else { &[] };
        screencapture(args, &dest_path)?;
        Ok(dest_path)
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let uri = request_uri(interactive).await?;
        materialize_capture(&uri, &dest_path)?;
        Ok(dest_path)
    }
    #[cfg(windows)]
    {
        Err(anyhow!(
            "La captura de pantalla no está soportada en Windows (solo Linux Wayland y macOS)"
        ))
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
fn save_from_clipboard(dest_path: &Path) -> Result<()> {
    // Intento 1: wl-paste (Wayland)
    let wl = Command::new("wl-paste")
        .arg("--type")
        .arg("image/png")
        .output();
    if let Ok(out) = wl {
        if out.status.success() && !out.stdout.is_empty() {
            fs::write(dest_path, &out.stdout)
                .with_context(|| format!("No se pudo escribir {}", dest_path.display()))?;
            return Ok(());
        }
    }

    // Intento 2: python3 + GI (GTK3) como fallback cuando no hay wl-paste.
    // Se usa un proceso separado para no inicializar GTK en este proceso.
    let py = "import gi,sys\n\
         gi.require_version('Gtk','3.0')\n\
         gi.require_version('Gdk','3.0')\n\
         from gi.repository import Gtk, Gdk\n\
         cb = Gtk.Clipboard.get(Gdk.SELECTION_CLIPBOARD)\n\
         img = cb.wait_for_image()\n\
         if img is None:\n\
         \t sys.exit(2)\n\
         img.savev(sys.argv[1], 'png', [], [])\n"
        .to_string();
    let py_out = Command::new("python3")
        .arg("-c")
        .arg(&py)
        .arg(dest_path)
        .output();
    if let Ok(out) = py_out {
        if out.status.success() && dest_path.exists() {
            return Ok(());
        }
    }

    Err(anyhow!(
        "El portal dejó la captura en el portapapeles, pero no se pudo leer la imagen. Instala 'wl-clipboard' (wl-paste) o verifica el portal."
    ))
}

#[cfg(all(unix, not(target_os = "macos")))]
fn uri_to_path(uri: &str) -> Option<PathBuf> {
    let raw = uri.strip_prefix("file://")?;
    // Decodificación mínima de percent-encoding para rutas comunes.
    let decoded = percent_decode(raw);
    Some(PathBuf::from(decoded))
}

#[cfg(all(unix, not(target_os = "macos")))]
fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(h), Some(l)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push((h << 4) | l);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(all(unix, not(target_os = "macos")))]
fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

pub fn resolve_output_dir(output_dir: Option<&Path>) -> Result<PathBuf> {
    if let Some(dir) = output_dir {
        return Ok(dir.to_path_buf());
    }
    let pictures = dirs::picture_dir().unwrap_or_else(|| {
        dirs::home_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("Pictures")
    });
    Ok(pictures.join("Screenshots"))
}

pub fn copy_to_clipboard(path: &Path, delete_after_load: bool) -> Result<()> {
    // En macOS el portapapeles nativo se accede vía osascript + NSPasteboard.
    #[cfg(target_os = "macos")]
    {
        let escaped = path.display().to_string().replace('"', "\\\"");
        let script = format!(
            "set png_data to read (POSIX file \"{escaped}\") as «class PNGf»\nset the clipboard to png_data"
        );
        if Command::new("osascript")
            .arg("-e")
            .arg(&script)
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
        {
            if delete_after_load {
                let _ = fs::remove_file(path);
            }
            return Ok(());
        }
    }

    // En Wayland, wl-copy es la opción más fiable y ampliamente disponible.
    // Copiamos tanto la imagen (para pegar en apps) como texto con la ruta como fallback.
    let status = Command::new("wl-copy")
        .arg("--type")
        .arg("image/png")
        .stdin(std::fs::File::open(path).context("No se pudo abrir la imagen para copiarla")?)
        .status();

    match status {
        Ok(s) if s.success() => {
            if delete_after_load {
                let _ = fs::remove_file(path);
            }
            Ok(())
        }
        Ok(s) => Err(anyhow!("wl-copy salió con estado: {s}")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            // Sin wl-copy: usamos nuestro propio servidor de portapapeles.
            spawn_clipboard_server(path, delete_after_load);
            Ok(())
        }
        Err(e) => Err(e.into()),
    }
}

fn clipboard_pid_file() -> PathBuf {
    std::env::temp_dir().join("pingushot-clipboard.pid")
}

/// Lanza el subproceso `clipboard-serve` que mantiene la imagen en el
/// portapapeles de forma persistente (sobrevive al cierre de esta app).
/// Solo puede haber un servidor activo: se mata el anterior si existe.
pub fn spawn_clipboard_server(path: &Path, delete_after_load: bool) {
    // Mata al servidor de portapapeles anterior (si sigue vivo).
    #[cfg(unix)]
    if let Ok(pid_str) = fs::read_to_string(clipboard_pid_file()) {
        if let Ok(pid) = pid_str.trim().parse::<u32>() {
            unsafe {
                libc::kill(pid as i32, libc::SIGTERM);
            }
        }
    }

    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let mut cmd = Command::new(exe);
    cmd.arg("clipboard-serve").arg(path);
    if delete_after_load {
        cmd.arg("--delete");
    }
    let _ = cmd
        .arg("--pid-file")
        .arg(clipboard_pid_file())
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
}

/// Bucle GTK que sirve una imagen como portapapeles. Se ejecuta en un
/// subproceso dedicado (ver `spawn_clipboard_server`) y permanece
/// activo mientras el proceso viva: en Wayland la selección muere con
/// el cliente, así que el servidor debe seguir corriendo para que la
/// copia sobreviva al cierre de la app principal. Termina cuando otro
/// proceso toma la selección o al recibir SIGTERM.
pub fn serve_clipboard(
    path: &Path,
    delete_after_load: bool,
    pid_file: Option<&Path>,
) -> Result<()> {
    gtk::init()?;
    let pix = Pixbuf::from_file(path)
        .with_context(|| format!("No se pudo cargar la imagen {}", path.display()))?;
    if delete_after_load {
        let _ = fs::remove_file(path);
    }
    if let Some(pf) = pid_file {
        let _ = fs::write(pf, std::process::id().to_string());
    }
    let display = gdk::Display::default().context("No hay display disponible")?;
    let clipboard =
        gtk::Clipboard::default(&display).context("No se pudo obtener el portapapeles")?;
    clipboard.set_image(&pix);
    clipboard.store();
    gtk::main();
    if let Some(pf) = pid_file {
        let _ = fs::remove_file(pf);
    }
    Ok(())
}

pub fn doctor() {
    println!("pingushot doctor");
    println!("================");
    println!(
        "Sesión: {}",
        std::env::var("XDG_SESSION_TYPE").unwrap_or_else(|_| "(desconocido)".into())
    );
    println!(
        "Escritorio: {}",
        std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_else(|_| "(desconocido)".into())
    );
    println!(
        "Wayland display: {}",
        std::env::var("WAYLAND_DISPLAY").unwrap_or_else(|_| "(no definido)".into())
    );
    println!("Portal (xdg-desktop-portal): requerido para captura en Wayland");

    let has_wl_copy = Command::new("sh")
        .arg("-c")
        .arg("command -v wl-copy >/dev/null 2>&1")
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    println!(
        "wl-copy: {}",
        if has_wl_copy {
            "OK"
        } else {
            "NO ENCONTRADO (instala wl-clipboard)"
        }
    );

    let out_dir = resolve_output_dir(None).unwrap_or_else(|_| PathBuf::from("(error)"));
    println!("Directorio de salida por defecto: {}", out_dir.display());

    gui_report();
}

/// Diagnóstico de la interfaz gráfica: GTK debe poder iniciarse, cargar PNG
/// (cargadores de gdk-pixbuf) y medir texto (tipos de letra del sistema).
/// Es lo que falla en un paquete incompleto (librerías o recursos ausentes).
fn gui_report() {
    println!("Interfaz gráfica");
    match gtk::init() {
        Ok(()) => println!(
            "  GTK:            OK ({}.{}.{})",
            gtk::major_version(),
            gtk::minor_version(),
            gtk::micro_version()
        ),
        Err(e) => println!("  GTK:            ERROR ({e})"),
    }
    let png_ok = crate::logo::load_logo().is_some();
    println!(
        "  Cargador PNG:   {}",
        if png_ok {
            "OK"
        } else {
            "ERROR (gdk-pixbuf no puede leer PNG)"
        }
    );
    println!(
        "  Tipos de letra: {}",
        if can_measure_text() {
            "OK"
        } else {
            "ERROR (no se pueden medir textos; revisa fontconfig)"
        }
    );
}

/// ¿Hay un motor de tipos de letra utilizable? Se mide un texto cualquiera
/// sin mostrar nada en pantalla.
fn can_measure_text() -> bool {
    let Ok(surface) = cairo::ImageSurface::create(cairo::Format::ARgb32, 8, 8) else {
        return false;
    };
    let Ok(cr) = cairo::Context::new(&surface) else {
        return false;
    };
    cr.select_font_face("Sans", cairo::FontSlant::Normal, cairo::FontWeight::Normal);
    cr.set_font_size(12.0);
    cr.text_extents("Pingushot")
        .map(|extents| extents.width() > 1.0 && extents.height() > 1.0)
        .unwrap_or(false)
}

#[cfg(all(test, unix, not(target_os = "macos")))]
mod tests {
    use super::*;

    #[test]
    fn percent_decode_basico() {
        assert_eq!(percent_decode("hola%20mundo"), "hola mundo");
        assert_eq!(percent_decode("100%25"), "100%");
        assert_eq!(percent_decode("sin%20codificar"), "sin codificar");
    }

    #[test]
    fn percent_decode_utf8() {
        // "á" en UTF-8 es 0xC3 0xA1
        assert_eq!(percent_decode("%C3%A1"), "á");
        assert_eq!(
            percent_decode("captura%20%F0%9F%96%BC%EF%B8%8F.png"),
            "captura 🖼️.png"
        );
    }

    #[test]
    fn percent_decode_invalido() {
        // Secuencias incompletas o no hex se dejan tal cual
        assert_eq!(percent_decode("%"), "%");
        assert_eq!(percent_decode("%2"), "%2");
        assert_eq!(percent_decode("%zz"), "%zz");
        assert_eq!(percent_decode("abc%20def%"), "abc def%");
    }

    #[test]
    fn hex_val_valido() {
        assert_eq!(hex_val(b'0'), Some(0));
        assert_eq!(hex_val(b'9'), Some(9));
        assert_eq!(hex_val(b'a'), Some(10));
        assert_eq!(hex_val(b'F'), Some(15));
        assert_eq!(hex_val(b'g'), None);
        assert_eq!(hex_val(b' '), None);
    }

    #[test]
    fn uri_to_path_file() {
        assert_eq!(
            uri_to_path("file:///tmp/captura%20final.png"),
            Some(PathBuf::from("/tmp/captura final.png"))
        );
    }

    #[test]
    fn uri_to_path_no_file() {
        assert_eq!(uri_to_path("https://example.com/x.png"), None);
        assert_eq!(uri_to_path("clipboard://abc"), None);
    }

    #[test]
    fn temp_path_nombre() {
        let p = temp_path("test");
        let name = p.file_name().unwrap().to_str().unwrap();
        assert!(name.starts_with("pingushot-test-"));
        assert!(name.ends_with(".png"));
    }
}

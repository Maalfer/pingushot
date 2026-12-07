use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

#[cfg(not(target_os = "macos"))]
use crate::selector;
use crate::{capture, editor};

/// Modo `region`: captura completa y recorte con selector.
///
/// - Linux/Wayland: portal captura todo + overlay propio estilo Flameshot.
/// - macOS: `screencapture -i` (selector nativo de macOS).
///
/// Devuelve None si el usuario cancela la selección.
pub async fn capture_region(output_dir: Option<&Path>) -> Result<Option<PathBuf>> {
    #[cfg(target_os = "macos")]
    {
        return capture_region_macos(output_dir);
    }
    #[cfg(not(target_os = "macos"))]
    {
        let raw_path = capture::capture_raw_fullscreen()
            .await
            .context("No se pudo capturar la pantalla completa")?;

        let sel_path = std::env::temp_dir().join(format!(
            "pingushot-sel-{}-{}.png",
            std::process::id(),
            chrono::Local::now().format("%Y%m%d-%H%M%S")
        ));

        let accepted = selector::run_selector(&raw_path, &sel_path)
            .context("No se pudo ejecutar el selector de región")?;

        let _ = std::fs::remove_file(&raw_path);

        if !accepted {
            let _ = std::fs::remove_file(&sel_path);
            return Ok(None);
        }

        let final_path = capture::save_temp_as(&sel_path, output_dir)?;
        let _ = std::fs::remove_file(&sel_path);
        Ok(Some(final_path))
    }
}

/// macOS: `screencapture -i` muestra el selector nativo (región, ventana
/// con barra espaciadora, pantalla completa con Ctrl). Devuelve None si
/// el usuario cancela.
#[cfg(target_os = "macos")]
fn capture_region_macos(output_dir: Option<&Path>) -> Result<Option<PathBuf>> {
    use std::process::Command;

    let tmp = std::env::temp_dir().join(format!(
        "pingushot-sel-{}-{}.png",
        std::process::id(),
        chrono::Local::now().format("%Y%m%d-%H%M%S")
    ));

    let status = Command::new("screencapture")
        .args(["-i", "-x"])
        .arg(&tmp)
        .status();

    let ok = matches!(status, Ok(s) if s.success())
        && tmp.metadata().map(|m| m.len() > 0).unwrap_or(false);

    if !ok {
        let _ = std::fs::remove_file(&tmp);
        return Ok(None);
    }

    let final_path = capture::save_temp_as(&tmp, output_dir)?;
    let _ = std::fs::remove_file(&tmp);
    Ok(Some(final_path))
}

/// Captura con el selector nativo del portal (interactiva o fullscreen).
pub async fn capture_portal(interactive: bool, output_dir: Option<&Path>) -> Result<PathBuf> {
    capture::capture_screenshot(interactive, output_dir)
        .await
        .context("No se pudo capturar la pantalla")
}

/// Tras obtener la captura: abre el editor de anotaciones (salvo `no_editor`)
/// y copia al portapapeles (salvo `no_clipboard`). Devuelve la ruta final.
pub fn finish_capture(path: &Path, no_editor: bool, no_clipboard: bool) -> PathBuf {
    let mut final_path = path.to_path_buf();

    if !no_editor {
        let cfg = editor::EditorConfig {
            input_path: path.to_path_buf(),
            output_path: path.to_path_buf(),
        };
        match editor::run_editor(cfg) {
            Ok(Some(saved)) => final_path = saved,
            Ok(None) => {
                // Usuario canceló: conservamos la captura original
                println!(
                    "Edición cancelada. Captura original conservada en: {}",
                    path.display()
                );
            }
            Err(e) => {
                eprintln!("No se pudo abrir el editor: {e}");
                eprintln!("Se conserva la captura original.");
            }
        }
    }

    if !no_clipboard {
        if let Err(e) = capture::copy_to_clipboard(&final_path, false) {
            eprintln!("Aviso: no se pudo copiar al portapapeles: {e}");
        }
    }

    final_path
}

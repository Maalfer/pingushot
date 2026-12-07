use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

use crate::{capture, editor, selector};

/// Modo `region`: captura completa vía portal y recorte con el selector propio.
/// Devuelve None si el usuario cancela la selección.
pub async fn capture_region(output_dir: Option<&Path>) -> Result<Option<PathBuf>> {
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

mod about;
mod atajos;
mod capture;
mod editor;
mod flow;
mod icons;
mod logo;
mod selector;
// Bandeja del sistema: ksni (SNI/D-Bus) en Linux; bandeja nativa
// (NSStatusItem / Shell_NotifyIcon) en macOS y Windows. Ambas exponen
// `run_tray()`, que ejecuta la app residente.
#[cfg(all(unix, not(target_os = "macos")))]
mod tray;
#[cfg(any(target_os = "macos", windows))]
#[path = "tray_native.rs"]
mod tray;

use anyhow::Result;
use clap::{Parser, ValueEnum};
use std::path::PathBuf;

/// Windows y macOS: la app se distribuye con sus propias librerías y recursos
/// (GTK, esquemas, configuración de tipos de letra). Se localizan respecto al
/// ejecutable y se indican por variables de entorno antes de iniciar GTK.
/// En Linux se usan los del sistema y no hay nada que hacer.
#[cfg(any(windows, target_os = "macos"))]
fn setup_bundle_env() {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let Some(exe_dir) = exe.parent() else {
        return;
    };
    // Windows: <paquete>/bin/pingushot.exe → recursos en <paquete>/
    // macOS:   Pingushot.app/Contents/MacOS/pingushot → recursos en Contents/Resources
    let mac_resources = exe_dir.parent().map(|p| p.join("Resources"));
    let root = [Some(exe_dir.to_path_buf()), mac_resources]
        .into_iter()
        .flatten()
        .find(|dir| {
            dir.join("share/glib-2.0/schemas/gschemas.compiled")
                .is_file()
        });

    let Some(root) = root else {
        return;
    };
    for (var, relative) in [
        ("FONTCONFIG_PATH", "etc/fonts"),
        ("GSETTINGS_SCHEMA_DIR", "share/glib-2.0/schemas"),
        ("XDG_DATA_DIRS", "share"),
        ("GTK_DATA_DIRS", "share"),
        ("GTK_EXE_PREFIX", ""),
    ] {
        let path = root.join(relative);
        if path.is_dir() && std::env::var_os(var).is_none() {
            std::env::set_var(var, path);
        }
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
fn setup_bundle_env() {}

#[derive(Parser, Debug)]
#[command(
    name = "pingushot",
    version,
    about = "Capturador de pantalla para Wayland (GNOME, COSMIC, KDE Plasma)"
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(clap::Subcommand, Debug)]
enum Command {
    /// Captura la pantalla usando el portal del escritorio
    Capture {
        /// Modo de captura
        #[arg(short, long, value_enum, default_value = "region")]
        mode: CaptureMode,

        /// Directorio de salida (por defecto: ~/Pictures/Screenshots)
        #[arg(short, long)]
        output: Option<PathBuf>,

        /// No abrir el editor de anotaciones
        #[arg(long)]
        no_editor: bool,

        /// No copiar la imagen al portapapeles al terminar
        #[arg(long)]
        no_clipboard: bool,

        /// Imprimir solo la ruta del archivo resultante
        #[arg(long)]
        print_path: bool,

        /// Esperar N segundos antes de capturar (para menús/desplegables)
        #[arg(short, long, default_value_t = 0)]
        delay: u64,
    },

    /// Abre el editor de anotaciones sobre una imagen existente
    Edit {
        /// Ruta de la imagen a editar
        input: PathBuf,

        /// Ruta de salida (por defecto sobrescribe con sufijo -edited)
        #[arg(short, long)]
        output: Option<PathBuf>,
    },

    /// Muestra información de diagnóstico del entorno
    Doctor,

    /// Ejecuta la app residente con icono en la bandeja del sistema
    Tray,

    /// Selector interno de región (no usar directamente)
    #[command(hide = true)]
    Select {
        /// Captura completa de pantalla
        input: PathBuf,
        /// Salida del recorte
        output: PathBuf,
    },

    /// Sirve una imagen en el portapapeles de forma persistente (proceso auxiliar interno)
    #[command(hide = true)]
    ClipboardServe {
        /// Imagen a copiar
        path: PathBuf,
        /// Borrar el archivo tras cargarlo en memoria
        #[arg(long)]
        delete: bool,
        /// Archivo donde registrar el PID del servidor
        #[arg(long)]
        pid_file: Option<PathBuf>,
    },

    /// Escenario de vida del editor para el test de regresión (uso interno de tests/)
    #[command(hide = true)]
    VidaEditor,

    /// Muestra el diálogo Acerca de (uso interno para probar el diseño)
    #[command(hide = true)]
    AcercaDe,

    /// Muestra la configuración de atajos (uso interno para probar el diseño)
    #[command(hide = true)]
    AtajosDialog,
}

#[derive(Debug, Clone, ValueEnum)]
enum CaptureMode {
    /// Selector propio estilo Flameshot (portal captura todo, overlay recorta)
    Region,
    /// El portal muestra el selector nativo (región/ventana/pantalla según el escritorio)
    Interactive,
    /// Captura directa de pantalla completa (según soporte del portal)
    Fullscreen,
}

#[tokio::main]
async fn main() -> Result<()> {
    setup_bundle_env();
    let cli = Cli::parse();

    // Sin subcomando (o `tray`): la app queda residente en la bandeja del
    // sistema en las tres plataformas. En Linux el icono es SNI (D-Bus) y
    // ksni usa su propio hilo; en macOS/Windows la bandeja nativa exige el
    // hilo principal, así que el bucle GTK corre directamente aquí y tokio
    // queda a la espera.
    let command = match cli.command {
        #[cfg(all(unix, not(target_os = "macos")))]
        None | Some(Command::Tray) => {
            return tokio::task::spawn_blocking(tray::run_tray).await?;
        }
        #[cfg(any(target_os = "macos", windows))]
        None | Some(Command::Tray) => {
            return tray::run_tray();
        }
        Some(cmd) => cmd,
    };

    match command {
        Command::Capture {
            mode,
            output,
            no_editor,
            no_clipboard,
            print_path,
            delay,
        } => {
            if delay > 0 {
                eprintln!("Captura en {delay}s… (tienes tiempo de abrir menús o tooltips)");
                tokio::time::sleep(std::time::Duration::from_secs(delay)).await;
            }
            let path = match mode {
                CaptureMode::Region => match flow::capture_region(output.as_deref()).await? {
                    Some(p) => p,
                    None => {
                        println!("Captura cancelada.");
                        return Ok(());
                    }
                },
                CaptureMode::Interactive => flow::capture_portal(true, output.as_deref()).await?,
                CaptureMode::Fullscreen => flow::capture_portal(false, output.as_deref()).await?,
            };

            let final_path = flow::finish_capture(&path, no_editor, no_clipboard);

            if print_path {
                println!("{}", final_path.display());
            }
        }
        Command::Edit { input, output } => {
            let out = output.unwrap_or_else(|| default_edited_path(&input));
            let cfg = editor::EditorConfig {
                input_path: input,
                output_path: out,
            };
            match editor::run_editor(cfg)? {
                Some(saved) => println!("Imagen guardada en: {}", saved.display()),
                None => println!("Edición cancelada."),
            }
        }
        Command::Doctor => {
            capture::doctor();
        }
        Command::Select { input, output } => match selector::select_region(&input, &output) {
            Ok(true) => std::process::exit(0),
            Ok(false) => std::process::exit(2),
            Err(e) => {
                eprintln!("Error en el selector: {e}");
                std::process::exit(1);
            }
        },
        Command::ClipboardServe {
            path,
            delete,
            pid_file,
        } => {
            tokio::task::spawn_blocking(move || {
                capture::serve_clipboard(&path, delete, pid_file.as_deref())
            })
            .await??;
        }
        Command::VidaEditor => std::process::exit(editor::test_vida_del_editor()),
        Command::AcercaDe => about::show_about()?,
        Command::AtajosDialog => {
            atajos::mostrar_dialogo()?;
        }
        Command::Tray => unreachable!("el modo bandeja se gestiona antes del match"),
    }

    Ok(())
}

/// En SO sin bandeja, arrancar la app equivale a "tomar captura".
fn default_edited_path(input: &std::path::Path) -> std::path::PathBuf {
    let stem = input
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("image");
    let ext = input.extension().and_then(|s| s.to_str()).unwrap_or("png");
    input.with_file_name(format!("{stem}-edited.{ext}"))
}

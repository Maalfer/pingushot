use anyhow::{Context, Result};
use gdk_pixbuf::prelude::*;
use gdk_pixbuf::Pixbuf;
use gtk::prelude::*;
use ksni::blocking::TrayMethods as _;
use ksni::menu::{MenuItem, StandardItem};
use ksni::{Icon, ToolTip, Tray};
use std::sync::mpsc::{channel, Sender};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    CaptureRegion,
    CaptureFullscreen,
    OpenFolder,
    About,
    Quit,
}

pub struct PingushotTray {
    tx: Sender<TrayAction>,
}

impl Tray for PingushotTray {
    // Clic izquierdo abre directamente el menú (como en Flameshot/Telegram).
    const MENU_ON_ACTIVATE: bool = true;

    fn id(&self) -> String {
        "io.github.pingushot".into()
    }

    fn title(&self) -> String {
        "Pingushot".into()
    }

    fn icon_pixmap(&self) -> Vec<Icon> {
        icon_pixmaps()
    }

    fn tool_tip(&self) -> ToolTip {
        ToolTip {
            title: "Pingushot".into(),
            description: "Capturador de pantalla estilo Flameshot para Wayland".into(),
            ..Default::default()
        }
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let tx1 = self.tx.clone();
        let tx2 = self.tx.clone();
        let tx3 = self.tx.clone();
        let tx4 = self.tx.clone();
        let tx5 = self.tx.clone();
        vec![
            StandardItem {
                label: "Tomar captura de pantalla".into(),
                icon_name: "camera-photo".into(),
                activate: Box::new(move |_| {
                    let _ = tx1.send(TrayAction::CaptureRegion);
                }),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "Captura de pantalla completa".into(),
                icon_name: "video-display".into(),
                activate: Box::new(move |_| {
                    let _ = tx2.send(TrayAction::CaptureFullscreen);
                }),
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            StandardItem {
                label: "Abrir carpeta de capturas".into(),
                icon_name: "folder-open".into(),
                activate: Box::new(move |_| {
                    let _ = tx3.send(TrayAction::OpenFolder);
                }),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "Acerca de Pingushot".into(),
                icon_name: "help-about".into(),
                activate: Box::new(move |_| {
                    let _ = tx4.send(TrayAction::About);
                }),
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            StandardItem {
                label: "Salir".into(),
                icon_name: "application-exit".into(),
                activate: Box::new(move |_| {
                    let _ = tx5.send(TrayAction::Quit);
                }),
                ..Default::default()
            }
            .into(),
        ]
    }
}

/// Ejecuta la app residente: registra el icono SNI y atiende las acciones
/// del menú hasta que el usuario elige "Salir".
pub fn run_tray() -> Result<()> {
    let (tx, rx) = channel::<TrayAction>();

    // Runtime tokio reutilizable para las peticiones al portal (ashpd).
    let rt = tokio::runtime::Runtime::new().context("No se pudo crear el runtime async")?;

    let tray = PingushotTray { tx };
    let _handle = tray
        .disable_dbus_name(rt.block_on(ashpd::is_sandboxed()))
        .spawn()
        .context(
            "No se pudo registrar el icono en la bandeja del sistema. \
             ¿Tu escritorio soporta StatusNotifierItem? (KDE, COSMIC sí; \
             en GNOME necesitas la extensión AppIndicator)",
        )?;

    while let Ok(action) = rx.recv() {
        match action {
            TrayAction::Quit => break,
            TrayAction::CaptureRegion => match rt.block_on(crate::flow::capture_region(None)) {
                Ok(Some(path)) => {
                    crate::flow::finish_capture(&path, false, false);
                }
                Ok(None) => {}
                Err(e) => eprintln!("Error al capturar: {e}"),
            },
            TrayAction::CaptureFullscreen => {
                match rt.block_on(crate::flow::capture_portal(false, None)) {
                    Ok(path) => {
                        crate::flow::finish_capture(&path, false, false);
                    }
                    Err(e) => eprintln!("Error al capturar: {e}"),
                }
            }
            TrayAction::OpenFolder => {
                if let Ok(dir) = crate::capture::resolve_output_dir(None) {
                    let _ = std::process::Command::new("xdg-open").arg(dir).spawn();
                }
            }
            TrayAction::About => {
                if let Err(e) = show_about() {
                    eprintln!("No se pudo mostrar Acerca de: {e}");
                }
            }
        }
    }

    Ok(())
}

fn show_about() -> Result<()> {
    let app = gtk::Application::builder()
        .application_id("io.github.pingushot.About")
        .build();

    app.connect_activate(|app| {
        let about = gtk::AboutDialog::new();
        about.set_program_name("Pingushot");
        about.set_version(Some(env!("CARGO_PKG_VERSION")));
        about.set_authors(&["Mario Álvarez"]);
        about.set_comments(Some(
            "Capturador de pantalla estilo Flameshot para GNOME, COSMIC, KDE Plasma (Wayland) y macOS.\n\
             Captura regiones o pantallas completas, anota con flechas, formas, texto,\n\
             resaltador y desenfoque, y copia o guarda al instante.\n\n\
             Desarrollado con Rust y GTK3. Inspirado en Flameshot.",
        ));
        about.set_copyright(Some("© 2026 Mario Álvarez — GPL-3.0-or-later"));
        about.set_website(Some("https://es.linkedin.com/in/maalfer1"));
        about.set_website_label(Some("LinkedIn — Mario Álvarez"));
        if let Some(logo) = crate::logo::logo_scaled(256) {
            about.set_logo(Some(&logo));
        }
        // Al responder (incluido cerrar), salir de la aplicación del diálogo.
        let app_c = app.clone();
        about.connect_response(move |_, _| app_c.quit());
        about.show_all();
    });

    let args: Vec<String> = vec![];
    app.run_with_args(&args);
    Ok(())
}

// ---------- Icono ----------

fn to_ksni_icon(pb: &Pixbuf, size: i32) -> Icon {
    let scaled = if pb.width() == size && pb.height() == size {
        pb.clone()
    } else {
        pb.scale_simple(size, size, gdk_pixbuf::InterpType::Bilinear)
            .unwrap_or_else(|| pb.clone())
    };
    let w = scaled.width();
    let h = scaled.height();
    let n_ch = scaled.n_channels() as usize;
    let rowstride = scaled.rowstride() as usize;
    let pixels = unsafe { scaled.pixels() };

    let mut data = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let idx = y as usize * rowstride + x as usize * n_ch;
            let (r, g, b, a) = if n_ch == 4 {
                (
                    pixels[idx],
                    pixels[idx + 1],
                    pixels[idx + 2],
                    pixels[idx + 3],
                )
            } else {
                (pixels[idx], pixels[idx + 1], pixels[idx + 2], 255)
            };
            // ksni::Icon espera ARGB32 en orden de red (bytes A,R,G,B).
            data.extend_from_slice(&[a, r, g, b]);
        }
    }

    Icon {
        width: w,
        height: h,
        data,
    }
}

fn icon_pixmaps() -> Vec<Icon> {
    let Some(pb) = crate::logo::load_logo() else {
        return Vec::new();
    };
    vec![to_ksni_icon(&pb, 48), to_ksni_icon(&pb, 24)]
}

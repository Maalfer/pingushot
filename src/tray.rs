use anyhow::{Context, Result};
use gdk_pixbuf::Pixbuf;
use ksni::blocking::TrayMethods as _;
use ksni::menu::{MenuItem, StandardItem};
use ksni::{Icon, ToolTip, Tray};
use std::sync::mpsc::{channel, Sender};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    CaptureRegion,
    CaptureFullscreen,
    OpenFolder,
    Atajos,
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
        let tx6 = self.tx.clone();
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
            MenuItem::Separator,
            StandardItem {
                label: "Atajos de teclado…".into(),
                icon_name: "preferences-desktop-keyboard-shortcuts".into(),
                activate: Box::new(move |_| {
                    let _ = tx4.send(TrayAction::Atajos);
                }),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "Acerca de Pingushot".into(),
                icon_name: "help-about".into(),
                activate: Box::new(move |_| {
                    let _ = tx5.send(TrayAction::About);
                }),
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            StandardItem {
                label: "Salir".into(),
                icon_name: "application-exit".into(),
                activate: Box::new(move |_| {
                    let _ = tx6.send(TrayAction::Quit);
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

    // Atajos globales vía el portal GlobalShortcuts del escritorio
    // (Wayland): el portal registra las combinaciones configuradas y avisa
    // cuando se pulsan. En escritorios sin soporte, avisa y continúa.
    let atajos_cfg = crate::atajos::cargar();
    if atajos_cfg.region.is_some() || atajos_cfg.fullscreen.is_some() {
        let tx_atajos = tx.clone();
        let rt_atajos =
            tokio::runtime::Runtime::new().context("No se pudo crear el runtime async")?;
        std::thread::spawn(move || {
            if let Err(e) = rt_atajos.block_on(portal_atajos(atajos_cfg, tx_atajos)) {
                eprintln!(
                    "Atajos globales no disponibles (¿tu escritorio soporta el \
                     portal GlobalShortcuts? GNOME 48+, KDE Plasma 6+, COSMIC): {e:#}"
                );
            }
        });
    }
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
            TrayAction::Atajos => {
                match crate::atajos::mostrar_dialogo() {
                    Ok(Some(nuevos)) => {
                        // Los nuevos atajos del portal se aplican al reiniciar
                        // la app (la sesión del portal se reabre entonces).
                        let _ = nuevos;
                    }
                    Ok(None) => {}
                    Err(e) => eprintln!("No se pudo abrir la configuración de atajos: {e}"),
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
    crate::about::show_about()
}

/// Convierte «Ctrl+Alt+P» al formato de acelerador GTK de GNOME
/// («<Ctrl><Alt>p»), que es el que espera el portal GlobalShortcuts.
fn accel_a_gtk(accel: &str) -> String {
    let mut out = String::new();
    let mut tecla = String::new();
    for parte in accel.split('+') {
        match parte.to_uppercase().as_str() {
            "CTRL" | "CONTROL" => out += "<Ctrl>",
            "ALT" => out += "<Alt>",
            "SHIFT" => out += "<Shift>",
            "SUPER" | "CMD" | "META" => out += "<Super>",
            k => tecla = k.to_string(),
        }
    }
    if tecla.len() == 1 {
        tecla = tecla.to_lowercase();
    }
    out + &tecla
}

/// Registra los atajos configurados en el portal GlobalShortcuts del
/// escritorio y reenvía las pulsaciones como acciones de la bandeja.
async fn portal_atajos(atajos: crate::atajos::Atajos, tx: Sender<TrayAction>) -> Result<()> {
    use ashpd::desktop::global_shortcuts::{GlobalShortcuts, NewShortcut};
    use futures_util::StreamExt;

    let proxy = GlobalShortcuts::new().await?;
    let session = proxy.create_session().await?;

    let mut nuevos = Vec::new();
    let mut acciones = std::collections::HashMap::new();
    if let Some(a) = &atajos.region {
        nuevos.push(
            NewShortcut::new(crate::atajos::ACCION_REGION, "Capturar región")
                .preferred_trigger(accel_a_gtk(a).as_str()),
        );
        acciones.insert(
            crate::atajos::ACCION_REGION.to_string(),
            TrayAction::CaptureRegion,
        );
    }
    if let Some(a) = &atajos.fullscreen {
        nuevos.push(
            NewShortcut::new(
                crate::atajos::ACCION_FULLSCREEN,
                "Captura de pantalla completa",
            )
            .preferred_trigger(accel_a_gtk(a).as_str()),
        );
        acciones.insert(
            crate::atajos::ACCION_FULLSCREEN.to_string(),
            TrayAction::CaptureFullscreen,
        );
    }
    proxy.bind_shortcuts(&session, &nuevos, None).await?;

    let mut stream = proxy.receive_activated().await?;
    while let Some(ev) = stream.next().await {
        let id = ev.shortcut_id().to_string();
        if let Some(accion) = acciones.get(&id) {
            let _ = tx.send(*accion);
        }
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accel_a_formato_gtk() {
        assert_eq!(accel_a_gtk("Ctrl+Alt+P"), "<Ctrl><Alt>p");
        assert_eq!(accel_a_gtk("Super+F5"), "<Super>F5");
        assert_eq!(accel_a_gtk("Ctrl+Shift+1"), "<Ctrl><Shift>1");
    }
}

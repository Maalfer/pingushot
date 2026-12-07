//! Bandeja del sistema nativa para macOS (NSStatusItem) y Windows
//! (Shell_NotifyIcon), vía el crate `tray-icon`: no necesita dependencias
//! del sistema y comparte el bucle de GTK ya existente.
//!
//! En Linux la bandeja es ksni (SNI sobre D-Bus): ver `tray.rs`.
//!
//! El clic izquierdo en el icono lanza la captura de región directamente
//! (como Shottr); el clic derecho abre el menú con las mismas acciones que
//! la bandeja de Linux. Cada captura se lanza como subproceso
//! `pingushot capture` para no bloquear el bucle de eventos mientras el
//! usuario elige la región o edita la anotación.

use anyhow::{Context, Result};
use global_hotkey::hotkey::HotKey;
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager};
use std::process::Command;
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{TrayIconBuilder, TrayIconEvent};

const ID_CAPTURE: &str = "pingushot-capture";
const ID_FULLSCREEN: &str = "pingushot-fullscreen";
const ID_FOLDER: &str = "pingushot-folder";
const ID_ATAJOS: &str = "pingushot-atajos";
const ID_ABOUT: &str = "pingushot-about";
const ID_QUIT: &str = "pingushot-quit";

/// En macOS, garantiza que la app tenga el permiso de Grabación de pantalla:
/// si no lo tiene, dispara el diálogo nativo del sistema en el arranque (en
/// vez de descubrirlo a mitad de la primera captura). Tras concederlo en
/// Ajustes del Sistema hay que reiniciar la app para que surta efecto.
#[cfg(target_os = "macos")]
fn ensure_screen_capture_permission() {
    extern "C" {
        fn CGPreflightScreenCaptureAccess() -> bool;
        fn CGRequestScreenCaptureAccess() -> bool;
    }
    unsafe {
        if !CGPreflightScreenCaptureAccess() {
            eprintln!("Pidiendo el permiso de Grabación de pantalla…");
            CGRequestScreenCaptureAccess();
        }
    }
}

/// En Windows la captura de pantalla no está soportada: nada que pedir.
#[cfg(windows)]
fn ensure_screen_capture_permission() {}

/// Registra en el gestor los atajos configurados. Devuelve la lista de
/// (hotkey, es_fullscreen) activos. Los atajos anteriores deben
/// desregistrarse antes de llamar aquí.
fn registrar_atajos(
    manager: &GlobalHotKeyManager,
    atajos: &crate::atajos::Atajos,
) -> Result<Vec<(HotKey, bool)>> {
    let mut activos = Vec::new();
    let mut alta = |accel: Option<&String>, es_fullscreen: bool| -> Result<()> {
        let Some(accel) = accel else { return Ok(()) };
        let hotkey = accel
            .parse::<HotKey>()
            .map_err(|e| anyhow::anyhow!("Atajo «{accel}» no válido: {e:?}"))?;
        manager
            .register(hotkey)
            .with_context(|| format!("No se pudo registrar el atajo {accel}"))?;
        activos.push((hotkey, es_fullscreen));
        Ok(())
    };
    alta(atajos.region.as_ref(), false)?;
    alta(atajos.fullscreen.as_ref(), true)?;
    Ok(activos)
}

/// Ejecuta la app residente: crea el icono en la bandeja y atiende los
/// clics, el menú y los atajos globales hasta que el usuario elige "Salir".
///
/// Debe llamarse desde el hilo principal: NSStatusItem (macOS) y
/// Shell_NotifyIcon (Windows) lo exigen.
pub fn run_tray() -> Result<()> {
    gtk::init().context("No se pudo iniciar GTK")?;
    ensure_screen_capture_permission();

    // Gestor de atajos globales: debe crearse en el hilo principal (macOS)
    // y en el mismo hilo que el bucle de eventos (Windows).
    let manager = match GlobalHotKeyManager::new() {
        Ok(m) => Some(m),
        Err(e) => {
            eprintln!("Atajos globales no disponibles: {e}");
            None
        }
    };
    let mut hotkeys_activos = Vec::new();
    if let Some(m) = manager.as_ref() {
        match registrar_atajos(m, &crate::atajos::cargar()) {
            Ok(list) => hotkeys_activos = list,
            Err(e) => eprintln!("No se pudieron registrar los atajos: {e}"),
        }
    }

    let menu = Menu::new();
    menu.append(&MenuItem::with_id(
        ID_CAPTURE,
        "Tomar captura de pantalla",
        true,
        None,
    ))?;
    menu.append(&MenuItem::with_id(
        ID_FULLSCREEN,
        "Captura de pantalla completa",
        true,
        None,
    ))?;
    menu.append(&PredefinedMenuItem::separator())?;
    menu.append(&MenuItem::with_id(
        ID_FOLDER,
        "Abrir carpeta de capturas",
        true,
        None,
    ))?;
    menu.append(&MenuItem::with_id(
        ID_ATAJOS,
        "Atajos de teclado…",
        true,
        None,
    ))?;
    menu.append(&MenuItem::with_id(
        ID_ABOUT,
        "Acerca de Pingushot",
        true,
        None,
    ))?;
    menu.append(&PredefinedMenuItem::separator())?;
    menu.append(&MenuItem::with_id(ID_QUIT, "Salir", true, None))?;

    let (quit_tx, quit_rx) = std::sync::mpsc::channel::<()>();

    // El TrayIcon debe vivir mientras la app esté residente: lo mantenemos
    // en este scope durante todo el bucle.
    let _tray = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .with_tooltip("Pingushot — clic para capturar, clic derecho para el menú")
        .with_icon(tray_image())
        .build()
        .context("No se pudo crear el icono de la bandeja")?;

    let menu_rx = MenuEvent::receiver();
    let click_rx = TrayIconEvent::receiver();
    let hotkey_rx = GlobalHotKeyEvent::receiver();

    loop {
        // Drenar los eventos acumulados mientras el bucle de GTK estaba
        // procesando otro evento.
        for ev in menu_rx.try_iter() {
            match ev.id.0.as_str() {
                ID_CAPTURE => spawn_capture(&[]),
                ID_FULLSCREEN => spawn_capture(&["--mode", "fullscreen"]),
                ID_FOLDER => open_folder(),
                ID_ATAJOS => {
                    match crate::atajos::mostrar_dialogo() {
                        Ok(Some(nuevos)) => {
                            // Re-registrar con los atajos actualizados.
                            if let Some(m) = manager.as_ref() {
                                for (hk, _) in hotkeys_activos.drain(..) {
                                    let _ = m.unregister(hk);
                                }
                                match registrar_atajos(m, &nuevos) {
                                    Ok(list) => hotkeys_activos = list,
                                    Err(e) => eprintln!("No se pudieron registrar los atajos: {e}"),
                                }
                            }
                        }
                        Ok(None) => {}
                        Err(e) => eprintln!("No se pudo abrir la configuración de atajos: {e}"),
                    }
                }
                ID_ABOUT => {
                    if let Err(e) = crate::about::show_about() {
                        eprintln!("No se pudo mostrar Acerca de: {e}");
                    }
                }
                ID_QUIT => {
                    let _ = quit_tx.send(());
                }
                _ => {}
            }
        }
        for ev in hotkey_rx.try_iter() {
            if ev.state == global_hotkey::HotKeyState::Pressed {
                for (hk, es_fullscreen) in &hotkeys_activos {
                    if hk.id() == ev.id {
                        if *es_fullscreen {
                            spawn_capture(&["--mode", "fullscreen"]);
                        } else {
                            spawn_capture(&[]);
                        }
                    }
                }
            }
        }
        for ev in click_rx.try_iter() {
            if let TrayIconEvent::Click {
                button: tray_icon::MouseButton::Left,
                button_state: tray_icon::MouseButtonState::Up,
                ..
            } = ev
            {
                // Clic izquierdo: captura de región al instante.
                spawn_capture(&[]);
            }
        }
        if quit_rx.try_recv().is_ok() {
            break;
        }
        // Bombear la cola de eventos (NSApplication en macOS, mensajes de
        // Win32 en Windows) para que el icono y el menú respondan.
        gtk::main_iteration();
    }

    Ok(())
}

/// Lanza `pingushot capture [--mode fullscreen]` como subproceso: el bucle
/// de la bandeja sigue vivo mientras el usuario elige región y edita.
fn spawn_capture(args: &[&str]) {
    let exe = match std::env::current_exe() {
        Ok(e) => e,
        Err(e) => {
            eprintln!("No se encontró el ejecutable para capturar: {e}");
            return;
        }
    };
    let mut cmd = Command::new(exe);
    cmd.arg("capture");
    for a in args {
        cmd.arg(a);
    }
    if let Err(e) = cmd.spawn() {
        eprintln!("No se pudo lanzar la captura: {e}");
    }
}

fn open_folder() {
    let Ok(dir) = crate::capture::resolve_output_dir(None) else {
        return;
    };
    #[cfg(target_os = "macos")]
    let opener = "open";
    #[cfg(windows)]
    let opener = "explorer";
    if let Err(e) = Command::new(opener).arg(dir).spawn() {
        eprintln!("No se pudo abrir la carpeta: {e}");
    }
}

/// Icono de la bandeja: el logo embebido convertido a RGBA y escalado a 32
/// px (la barra de menús escala al tamaño y densidad nativos). Si el logo
/// no estuviera disponible, un icono sólido de reserva para no fallar.
fn tray_image() -> tray_icon::Icon {
    const SIZE: i32 = 32;
    let pb = crate::logo::load_logo().and_then(|logo| {
        if logo.width() == SIZE && logo.height() == SIZE {
            Some(logo)
        } else {
            logo.scale_simple(SIZE, SIZE, gdk_pixbuf::InterpType::Bilinear)
        }
    });

    let (w, h, rgba) = match pb {
        Some(scaled) => {
            let w = scaled.width();
            let h = scaled.height();
            let n_ch = scaled.n_channels() as usize;
            let rowstride = scaled.rowstride() as usize;
            let pixels = unsafe { scaled.pixels() };
            let mut rgba = Vec::with_capacity((w * h * 4) as usize);
            for y in 0..h as usize {
                for x in 0..w as usize {
                    let idx = y * rowstride + x * n_ch;
                    let (r, g, b, a) = if n_ch >= 4 {
                        (
                            pixels[idx],
                            pixels[idx + 1],
                            pixels[idx + 2],
                            pixels[idx + 3],
                        )
                    } else {
                        (pixels[idx], pixels[idx + 1], pixels[idx + 2], 255)
                    };
                    rgba.extend_from_slice(&[r, g, b, a]);
                }
            }
            (w, h, rgba)
        }
        None => {
            let pattern = [0x2bu8, 0x7d, 0xd8, 0xff];
            let mut rgba = Vec::with_capacity((SIZE * SIZE * 4) as usize);
            for _ in 0..(SIZE * SIZE) {
                rgba.extend_from_slice(&pattern);
            }
            (SIZE, SIZE, rgba)
        }
    };

    tray_icon::Icon::from_rgba(rgba, w as u32, h as u32).unwrap_or_else(|_| {
        // Reserva final: un píxel azul consistente si el logo no valida.
        tray_icon::Icon::from_rgba(vec![0x2b, 0x7d, 0xd8, 0xff], 1, 1)
            .expect("icono de reserva inválido")
    })
}

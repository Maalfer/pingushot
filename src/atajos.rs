//! Atajos de teclado globales configurables.
//!
//! Persistencia (`~/.config/pingushot/atajos.conf`) y ventana de
//! configuración compartidas por las bandejas de todas las plataformas.
//!
//! El motor que escucha las teclas es específico por plataforma:
//! - macOS/Windows: crate `global-hotkey` (Carbon / RegisterHotKey).
//! - Linux (Wayland): portal `GlobalShortcuts` de xdg-desktop-portal (ashpd).
//!
//! Formato canónico de un atajo: «Ctrl+Alt+P» (Ctrl, Alt, Shift, Super
//! + tecla: letra, dígito, F1…F12, Space, Enter, Tab).

use anyhow::{Context, Result};
use gdk::prelude::*;
use gtk::prelude::*;
use gtk::{Align, Orientation};
use std::cell::Cell;
use std::path::PathBuf;

pub const ACCION_REGION: &str = "region";
pub const ACCION_FULLSCREEN: &str = "fullscreen";

/// Atajos configurados (None = sin atajo asignado).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Atajos {
    pub region: Option<String>,
    pub fullscreen: Option<String>,
}

/// Ruta del fichero de configuración de atajos.
pub fn ruta_config() -> Option<PathBuf> {
    dirs::config_dir().map(|d| d.join("pingushot").join("atajos.conf"))
}

/// Parsea el contenido de un fichero de atajos (KEY=VALOR por línea).
pub fn parsear(txt: &str) -> Atajos {
    let mut atajos = Atajos::default();
    for line in txt.lines() {
        let Some((clave, valor)) = line.split_once('=') else {
            continue;
        };
        let valor = valor.trim();
        if valor.is_empty() {
            continue;
        }
        match clave.trim() {
            ACCION_REGION => atajos.region = Some(valor.to_string()),
            ACCION_FULLSCREEN => atajos.fullscreen = Some(valor.to_string()),
            _ => {}
        }
    }
    atajos
}

pub fn cargar() -> Atajos {
    let Some(path) = ruta_config() else {
        return Atajos::default();
    };
    let Ok(txt) = std::fs::read_to_string(path) else {
        return Atajos::default();
    };
    parsear(&txt)
}

/// Guarda en una ruta concreta (separable para tests).
pub fn guardar_en(path: &PathBuf, atajos: &Atajos) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let txt = format!(
        "{}={}\n{}={}\n",
        ACCION_REGION,
        atajos.region.as_deref().unwrap_or(""),
        ACCION_FULLSCREEN,
        atajos.fullscreen.as_deref().unwrap_or("")
    );
    std::fs::write(path, txt)?;
    Ok(())
}

pub fn guardar(atajos: &Atajos) -> Result<()> {
    let path = ruta_config().context("No se pudo determinar el directorio de configuración")?;
    guardar_en(&path, atajos)
}

// ── Ventana de configuración ────────────────────────────────────────────────

const ATAJOS_CSS: &str = "\
.atajos-hint { color: alpha(@theme_fg_color, 0.6); font-size: 12px; } \
.atajos-entry entry { font-weight: bold; } \
";

thread_local! {
    static CSS_ATAJOS: Cell<bool> = const { Cell::new(false) };
}

fn install_css_atajos() -> Result<()> {
    if CSS_ATAJOS.with(Cell::get) {
        return Ok(());
    }
    let screen = gdk::Screen::default().context("No hay pantalla para los estilos")?;
    let provider = gtk::CssProvider::new();
    provider.load_from_data(ATAJOS_CSS.as_bytes())?;
    gtk::StyleContext::add_provider_for_screen(
        &screen,
        &provider,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
    CSS_ATAJOS.with(|c| c.set(true));
    Ok(())
}

/// Nombre de tecla de GDK → texto canónico del atajo (o None si la tecla
/// es solo un modificador o no exige modificador la combinación).
fn accel_de_evento(key: &gdk::EventKey) -> Option<String> {
    let mods = key.state();
    let name = key.keyval().name()?.to_string();
    const MODIFICADORAS: [&str; 12] = [
        "Shift_L",
        "Shift_R",
        "Alt_L",
        "Alt_R",
        "Control_L",
        "Control_R",
        "Super_L",
        "Super_R",
        "Meta_L",
        "Meta_R",
        "Hyper_L",
        "Hyper_R",
    ];
    if MODIFICADORAS.contains(&name.as_str()) {
        return None; // aún solo se pulsó un modificador
    }
    let mut partes: Vec<&str> = Vec::new();
    if mods.contains(gdk::ModifierType::CONTROL_MASK) {
        partes.push("Ctrl");
    }
    if mods.contains(gdk::ModifierType::MOD1_MASK) {
        partes.push("Alt");
    }
    if mods.contains(gdk::ModifierType::SHIFT_MASK) {
        partes.push("Shift");
    }
    if mods.contains(gdk::ModifierType::SUPER_MASK) {
        partes.push("Super");
    }
    if partes.is_empty() {
        return None; // sin modificador no se registra (evitar robar teclas sueltas)
    }
    let tecla = if name.len() == 1 {
        name.to_uppercase()
    } else {
        name.to_string()
    };
    Some(format!("{}+{}", partes.join("+"), tecla))
}

/// Campo que captura la siguiente combinación de teclas pulsada.
fn entry_captura(actual: Option<String>) -> gtk::Entry {
    let entry = gtk::Entry::new();
    entry.set_width_chars(16);
    entry.set_text(actual.as_deref().unwrap_or("— sin atajo —"));
    entry.style_context().add_class("atajos-entry");
    entry.set_tooltip_text(Some(
        "Pulsa aquí y después teclea la combinación (con Ctrl/Alt/Shift). Esc la borra.",
    ));
    let capturando = std::rc::Rc::new(std::cell::Cell::new(false));
    let capt = capturando.clone();
    let entry_c = entry.clone();
    entry.connect_button_press_event(move |_e, _ev| {
        capt.set(true);
        entry_c.set_text("Pulsa la combinación…");
        glib::Propagation::Proceed // deja que el entry tome el foco
    });
    let capt = capturando.clone();
    let entry_e = entry.clone();
    entry.connect_key_press_event(move |_e, key| {
        if !capt.get() {
            return glib::Propagation::Proceed;
        }
        if key.keyval() == gdk::keys::constants::Escape {
            entry_e.set_text("— sin atajo —");
            capt.set(false);
            return glib::Propagation::Stop;
        }
        if let Some(accel) = accel_de_evento(key) {
            entry_e.set_text(&accel);
            capt.set(false);
            return glib::Propagation::Stop; // no dejar que la tecla se edite a sí misma
        }
        glib::Propagation::Stop // modificadores sueltos: no mostrar basura
    });
    entry
}

/// Ventana de configuración de atajos. Devuelve los atajos guardados si el
/// usuario pulsó «Guardar» (ya persistidos en disco); None si cerró sin
/// guardar. El caller re-registra los hotkeys de la plataforma cuando procede.
pub fn mostrar_dialogo() -> Result<Option<Atajos>> {
    gtk::init().context("No se pudo iniciar GTK")?;
    install_css_atajos()?;

    let actuales = cargar();
    let resultado: std::rc::Rc<std::cell::RefCell<Option<Atajos>>> =
        std::rc::Rc::new(std::cell::RefCell::new(None));
    let resultado_exterior = resultado.clone();

    let app = gtk::Application::builder()
        .application_id("io.github.pingushot.Atajos")
        .build();

    app.connect_activate(move |app| {
        let win = gtk::Window::new(gtk::WindowType::Toplevel);
        win.set_application(Some(app));
        win.set_title("Atajos de teclado — Pingushot");
        win.set_resizable(false);
        win.set_default_size(520, -1);

        let root = gtk::Box::new(Orientation::Vertical, 14);
        root.set_margin_top(24);
        root.set_margin_bottom(20);
        root.set_margin_start(26);
        root.set_margin_end(26);
        win.add(&root);

        let titulo = gtk::Label::new(Some("Atajos de teclado"));
        titulo.style_context().add_class("about-name");
        titulo.set_halign(Align::Start);
        root.add(&titulo);

        let hint = gtk::Label::new(Some(
            "Pulsa un campo y teclea la combinación. Los atajos lanzan la \
             captura aunque la app no tenga el foco.",
        ));
        hint.style_context().add_class("atajos-hint");
        hint.set_halign(Align::Start);
        hint.set_line_wrap(true);
        root.add(&hint);

        let grid = gtk::Grid::new();
        grid.set_row_spacing(10);
        grid.set_column_spacing(14);
        root.add(&grid);

        let fila = |grid: &gtk::Grid,
                    fila_n: i32,
                    _accion: &str,
                    etiqueta: &str,
                    actual: Option<String>|
         -> gtk::Entry {
            let lbl = gtk::Label::new(Some(etiqueta));
            lbl.set_halign(Align::Start);
            lbl.set_hexpand(true);
            grid.attach(&lbl, 0, fila_n, 1, 1);
            let entry = entry_captura(actual);
            grid.attach(&entry, 1, fila_n, 1, 1);
            entry
        };
        let entry_region = fila(
            &grid,
            0,
            ACCION_REGION,
            "Capturar región",
            actuales.region.clone(),
        );
        let entry_full = fila(
            &grid,
            1,
            ACCION_FULLSCREEN,
            "Captura completa",
            actuales.fullscreen.clone(),
        );

        let nota = gtk::Label::new(Some(if cfg!(all(unix, not(target_os = "macos"))) {
            "En Wayland los atajos globales usan el portal del escritorio \
             (GNOME 48+, KDE Plasma 6+, COSMIC). Los cambios se aplican al \
             reiniciar la app."
        } else {
            "Los cambios se aplican al instante en esta sesión de la app."
        }));
        nota.style_context().add_class("atajos-hint");
        nota.set_halign(Align::Start);
        nota.set_line_wrap(true);
        root.add(&nota);

        let fila_botones = gtk::Box::new(Orientation::Horizontal, 10);
        fila_botones.set_halign(Align::End);
        root.add(&fila_botones);

        let btn_guardar = gtk::Button::with_label("Guardar");
        btn_guardar.style_context().add_class("suggested-action");
        let app_guardar = app.clone();
        let resultado_guardar = resultado.clone();
        btn_guardar.connect_clicked(move |_| {
            let valor = |e: &gtk::Entry| -> Option<String> {
                let t = e.text().trim().to_string();
                if t.is_empty() || t == "— sin atajo —" || t == "Pulsa la combinación…" {
                    None
                } else {
                    Some(t)
                }
            };
            let nuevos = Atajos {
                region: valor(&entry_region),
                fullscreen: valor(&entry_full),
            };
            if let Err(e) = guardar(&nuevos) {
                eprintln!("No se pudieron guardar los atajos: {e}");
            }
            *resultado_guardar.borrow_mut() = Some(nuevos);
            app_guardar.quit();
        });
        fila_botones.add(&btn_guardar);

        let btn_cerrar = gtk::Button::with_label("Cerrar");
        let app_cerrar = app.clone();
        btn_cerrar.connect_clicked(move |_| app_cerrar.quit());
        fila_botones.add(&btn_cerrar);

        let app_destroy = app.clone();
        win.connect_destroy(move |_| app_destroy.quit());
        win.show_all();
    });

    let args: Vec<String> = vec![];
    app.run_with_args(&args);
    let salida = (*resultado_exterior.borrow()).clone();
    Ok(salida)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parsea_y_redondea() {
        let a = parsear("region=Ctrl+Alt+P\nfullscreen=\nbasura=x\n");
        assert_eq!(a.region.as_deref(), Some("Ctrl+Alt+P"));
        assert_eq!(a.fullscreen, None);
    }

    #[test]
    fn guarda_y_carga_redondo() {
        let path =
            std::env::temp_dir().join(format!("pingushot-atajos-test-{}.conf", std::process::id()));
        let original = Atajos {
            region: Some("Ctrl+Alt+P".into()),
            fullscreen: Some("Ctrl+Shift+O".into()),
        };
        guardar_en(&path, &original).unwrap();
        let leido = parsear(&std::fs::read_to_string(&path).unwrap());
        assert_eq!(original, leido);
        std::fs::remove_file(&path).ok();
    }
}

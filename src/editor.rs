//! Editor de anotaciones.
//!
//! Disposición de la ventana, de arriba abajo:
//!
//! ```text
//! [Deshacer] [Rehacer]     Pingushot — Editor     [Cancelar] [Copiar] [Guardar]
//! [Seleccionar] [Flecha] [Rectángulo] [Elipse] [Línea] [Lápiz] [Marcador] [Texto] [Pixelado]
//! Color [■]   Grosor [3]   ☐ Relleno
//!                                lienzo
//! Indicación de la herramienta activa           atajos de teclado
//! ```
//!
//! Todos los controles son accesibles desde el teclado y los botones de solo
//! icono llevan nombre accesible para los lectores de pantalla.

use anyhow::{Context, Result};
use atk::prelude::AtkObjectExt;
use cairo::Context as CairoContext;
use gdk::keys::{constants as keys, Key};
use gdk::prelude::*;
use gdk_pixbuf::Pixbuf;
use gtk::prelude::*;
use gtk::{ApplicationWindow, Button, DrawingArea, Entry, Orientation, Overlay, RadioButton};
use std::cell::{Cell, RefCell};
use std::f64::consts::PI;
use std::path::PathBuf;
use std::rc::Rc;

use crate::icons::{self, Icon};

/// Resultado del editor (ruta guardada), compartido con el proceso llamador.
type SharedOutput = Rc<RefCell<Option<PathBuf>>>;

/// Color inicial de las anotaciones (rojo).
fn default_color() -> gdk::RGBA {
    gdk::RGBA::new(0.9, 0.2, 0.2, 1.0)
}
const DEFAULT_SIZE: f64 = 3.0;

/// Atajos de teclado que se muestran en la barra de estado.
const SHORTCUT_HINTS: &str = "1–9 herramientas · Ctrl+Z deshacer · Ctrl+Y rehacer · \
     Ctrl+C copiar · Ctrl+S guardar · Esc cancelar";

/// Hoja de estilos del editor. Se apoya en los colores del tema para
/// integrarse con temas claros, oscuros y de alto contraste.
const CSS: &str = "\
/* Barras de herramientas y de estado */\n\
.toolbar { padding: 6px 10px; }\n\
.statusbar { padding: 4px 10px 5px; }\n\
label.secondary { opacity: 0.7; }\n\
\n\
/* Botones de herramienta: grupo exclusivo de botones de radio.
 * Sin indicador, GTK les da el nombre de nodo «button» (con la clase «radio»). */\n\
button.tool, radiobutton.tool { min-height: 24px; min-width: 24px; padding: 6px; margin: 0 2px; \
border: 1px solid transparent; border-radius: 6px; \
background-color: transparent; background-image: none; box-shadow: none; \
color: @theme_fg_color; \
outline-offset: -3px; outline-color: @theme_selected_bg_color; \
transition: background-color 150ms ease, color 150ms ease; }\n\
button.tool:hover, radiobutton.tool:hover { background-color: alpha(@theme_fg_color, 0.10); }\n\
button.tool:active, radiobutton.tool:active { background-color: alpha(@theme_fg_color, 0.20); }\n\
button.tool:checked, radiobutton.tool:checked { background-color: @theme_selected_bg_color; \
color: @theme_selected_fg_color; outline-color: @theme_selected_fg_color; }\n\
button.tool:checked:hover, radiobutton.tool:checked:hover { background-color: shade(@theme_selected_bg_color, 1.08); }\n\
button.tool:first-child { margin-left: 0; }\n\
button.tool:first-child:dir(rtl) { margin-left: 2px; margin-right: 0; }\n\
\n\
/* Botones de la barra de título */\n\
button.icon-button { min-height: 16px; min-width: 16px; padding: 9px; }\n\
button.labeled-button { padding-left: 10px; padding-right: 14px; }\n\
\n\
/* Lienzo */\n\
scrolledwindow.canvas-area, scrolledwindow.canvas-area viewport { \
background-color: mix(@theme_bg_color, @theme_fg_color, 0.06); }\n\
frame.canvas-frame > border { border: 1px solid @borders; }\n\
";

/// Espacio que ocupa la interfaz alrededor de la imagen al abrir la ventana
/// (barras de título, herramientas, opciones y estado, más márgenes del lienzo).
/// Incluye un pequeño margen para que no aparezcan barras de desplazamiento.
const CHROME_WIDTH: i32 = 32;
const CHROME_HEIGHT: i32 = 208;
/// Tamaño mínimo de la ventana, para que las barras se vean completas.
/// Lo marca la barra de título (604 px medidos) con la tipografía por defecto.
const MIN_WIDTH: i32 = 610;
const MIN_HEIGHT: i32 = 420;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Select,
    Arrow,
    Rect,
    Ellipse,
    Line,
    Pencil,
    Highlight,
    Text,
    Blur,
}

impl Tool {
    /// Herramientas en el orden en que se muestran. La posición más uno es
    /// su atajo de teclado (1–9).
    const ALL: [Tool; 9] = [
        Tool::Select,
        Tool::Arrow,
        Tool::Rect,
        Tool::Ellipse,
        Tool::Line,
        Tool::Pencil,
        Tool::Highlight,
        Tool::Text,
        Tool::Blur,
    ];

    /// Herramienta cuyo atajo es el dígito `digit` (1–9).
    fn from_digit(digit: u32) -> Option<Tool> {
        let index = usize::try_from(digit).ok()?.checked_sub(1)?;
        Tool::ALL.get(index).copied()
    }

    fn index(self) -> usize {
        self as usize
    }

    fn icon(self) -> Icon {
        match self {
            Tool::Select => Icon::Select,
            Tool::Arrow => Icon::Arrow,
            Tool::Rect => Icon::Rect,
            Tool::Ellipse => Icon::Ellipse,
            Tool::Line => Icon::Line,
            Tool::Pencil => Icon::Pencil,
            Tool::Highlight => Icon::Marker,
            Tool::Text => Icon::Text,
            Tool::Blur => Icon::Pixelate,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Tool::Select => "Seleccionar y mover",
            Tool::Arrow => "Flecha",
            Tool::Rect => "Rectángulo",
            Tool::Ellipse => "Círculo o elipse",
            Tool::Line => "Línea",
            Tool::Pencil => "Lápiz",
            Tool::Highlight => "Marcador",
            Tool::Text => "Texto",
            Tool::Blur => "Pixelado",
        }
    }

    /// Indicación breve de cómo se usa la herramienta.
    fn hint(self) -> &'static str {
        match self {
            Tool::Select => {
                "Haz clic en una anotación para seleccionarla; arrástrala o muévela con \
                 las flechas. Supr la elimina."
            }
            Tool::Arrow => "Arrastra desde el origen hasta la punta de la flecha.",
            Tool::Rect => "Arrastra para dibujar un rectángulo.",
            Tool::Ellipse => "Arrastra para dibujar una elipse.",
            Tool::Line => "Arrastra para trazar una línea.",
            Tool::Pencil => "Arrastra para dibujar a mano alzada.",
            Tool::Highlight => "Arrastra para resaltar una zona con el marcador.",
            Tool::Text => "Haz clic donde quieras escribir y pulsa Intro.",
            Tool::Blur => "Arrastra sobre la zona que quieras pixelar.",
        }
    }

    fn uses_color(self) -> bool {
        !matches!(self, Tool::Select | Tool::Blur)
    }

    fn uses_size(self) -> bool {
        !matches!(self, Tool::Select | Tool::Blur)
    }

    fn uses_fill(self) -> bool {
        matches!(self, Tool::Rect | Tool::Ellipse)
    }
}

/// Acción asociada a una tecla en toda la ventana.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Command {
    Tool(Tool),
    Undo,
    Redo,
    Save,
    Copy,
    Cancel,
    Delete,
}

/// Atajo de teclado correspondiente a una tecla, si lo hay.
fn command_for_key(key: Key, state: gdk::ModifierType) -> Option<Command> {
    let key = key.to_lower();
    let ctrl = state.contains(gdk::ModifierType::CONTROL_MASK);
    let shift = state.contains(gdk::ModifierType::SHIFT_MASK);
    let alt = state.contains(gdk::ModifierType::MOD1_MASK)
        || state.contains(gdk::ModifierType::MOD4_MASK)
        || state.contains(gdk::ModifierType::MOD5_MASK);
    if alt {
        return None;
    }
    if ctrl {
        return match key {
            keys::z => Some(if shift { Command::Redo } else { Command::Undo }),
            keys::y if !shift => Some(Command::Redo),
            keys::s if !shift => Some(Command::Save),
            keys::c if !shift => Some(Command::Copy),
            _ => None,
        };
    }
    if shift {
        return None;
    }
    // Dígitos (fila superior y teclado numérico): elegir herramienta.
    if let Some(digit) = key.to_unicode().and_then(|c| c.to_digit(10)) {
        return Tool::from_digit(digit).map(Command::Tool);
    }
    match key {
        keys::Escape => Some(Command::Cancel),
        keys::Delete | keys::BackSpace => Some(Command::Delete),
        _ => None,
    }
}

/// Desplazamiento de la anotación seleccionada con las flechas, si la tecla
/// es una de ellas. `Shift` multiplica el paso por diez.
fn nudge_for_key(key: Key, state: gdk::ModifierType) -> Option<(f64, f64)> {
    if has_modifier(state) {
        return None;
    }
    let step = if state.contains(gdk::ModifierType::SHIFT_MASK) {
        10.0
    } else {
        1.0
    };
    match key.to_lower() {
        keys::Left => Some((-step, 0.0)),
        keys::Right => Some((step, 0.0)),
        keys::Up => Some((0.0, -step)),
        keys::Down => Some((0.0, step)),
        _ => None,
    }
}

// Bloque pre-renderizado del efecto pixelado: (x, y, w, h, r, g, b)
type PixelBlocks = Vec<(i32, i32, i32, i32, u8, u8, u8)>;

#[derive(Clone, Debug)]
struct Annotation {
    tool: Tool,
    color: (f64, f64, f64),
    size: f64,
    points: Vec<(f64, f64)>,
    text: String,
    filled: bool,
    // Caché del pixelado (se invalida al mover la anotación)
    pixel_cache: std::cell::RefCell<Option<PixelBlocks>>,
}

impl Annotation {
    fn new(tool: Tool, color: (f64, f64, f64), size: f64) -> Self {
        Self {
            tool,
            color,
            size,
            points: Vec::new(),
            text: String::new(),
            filled: false,
            pixel_cache: std::cell::RefCell::new(None),
        }
    }
}

/// Cambio hecho por el usuario, que puede deshacerse y rehacerse.
#[derive(Clone, Debug)]
enum Action {
    /// Añadir una anotación al final de la lista.
    Add(Annotation),
    /// Quitar la anotación que ocupa `index`.
    Remove(Annotation, usize),
}

impl Action {
    fn apply(&self, st: &mut State) {
        match self {
            Action::Add(ann) => st.annotations.push(ann.clone()),
            Action::Remove(_, index) => {
                if *index < st.annotations.len() {
                    st.annotations.remove(*index);
                }
            }
        }
    }

    fn revert(&self, st: &mut State) {
        match self {
            Action::Add(_) => {
                st.annotations.pop();
            }
            Action::Remove(ann, index) => {
                let index = (*index).min(st.annotations.len());
                st.annotations.insert(index, ann.clone());
            }
        }
    }
}

struct State {
    base: Pixbuf,
    annotations: Vec<Annotation>,
    done: Vec<Action>,
    undone: Vec<Action>,
    current: Option<Annotation>,
    tool: Tool,
    color: (f64, f64, f64),
    size: f64,
    drawing: bool,
    fill: bool,
    selected: Option<usize>,
    moving: bool,
    move_last: (f64, f64),
    output_path: PathBuf,
    text_entry: Option<(f64, f64)>,
    /// Escala del lienzo respecto a la imagen: <1 en pantallas pequeñas
    /// para que la captura entera sea visible (zoom-para-caber). Las
    /// anotaciones se guardan en coordenadas de imagen; el dibujo y los
    /// eventos las convierten.
    zoom: f64,
}

impl State {
    fn new(base: Pixbuf, output_path: PathBuf) -> Self {
        Self {
            base,
            annotations: Vec::new(),
            done: Vec::new(),
            undone: Vec::new(),
            current: None,
            tool: Tool::Arrow,
            color: rgb(default_color()),
            size: DEFAULT_SIZE,
            drawing: false,
            fill: false,
            selected: None,
            moving: false,
            move_last: (0.0, 0.0),
            output_path,
            text_entry: None,
            zoom: 1.0,
        }
    }

    /// Añade una anotación terminada. Deshacer la quita.
    fn add(&mut self, ann: Annotation) {
        let action = Action::Add(ann);
        action.apply(self);
        self.done.push(action);
        self.undone.clear();
    }

    /// Elimina la anotación seleccionada. Deshacer la devuelve a su sitio.
    fn delete_selected(&mut self) -> bool {
        let Some(index) = self.selected else {
            return false;
        };
        let Some(ann) = self.annotations.get(index).cloned() else {
            return false;
        };
        let action = Action::Remove(ann, index);
        action.apply(self);
        self.done.push(action);
        self.undone.clear();
        self.selected = None;
        true
    }

    fn undo(&mut self) {
        if let Some(action) = self.done.pop() {
            action.revert(self);
            self.undone.push(action);
            self.selected = None;
        }
    }

    fn redo(&mut self) {
        if let Some(action) = self.undone.pop() {
            action.apply(self);
            self.done.push(action);
            self.selected = None;
        }
    }

    /// Mueve la anotación seleccionada. Devuelve false si no hay selección.
    fn nudge_selected(&mut self, dx: f64, dy: f64) -> bool {
        let Some(ann) = self.selected.and_then(|i| self.annotations.get_mut(i)) else {
            return false;
        };
        for p in ann.points.iter_mut() {
            p.0 += dx;
            p.1 += dy;
        }
        *ann.pixel_cache.borrow_mut() = None;
        true
    }

    /// Anotación que se selecciona al pulsar Tab (o Shift+Tab) en el lienzo.
    /// `None` cuando se llega al final (o al principio): el foco debe salir.
    fn adjacent(&self, forward: bool) -> Option<usize> {
        let last = self.annotations.len();
        match self.selected {
            None if forward && last > 0 => Some(0),
            None => None,
            Some(i) if forward => (i + 1 < last).then_some(i + 1),
            // `then` (perezoso): con i == 0, `i - 1` desbordaría.
            Some(i) => (i > 0).then(|| i - 1),
        }
    }
}

/// Componentes RGB de un color (sin alfa).
fn rgb(color: gdk::RGBA) -> (f64, f64, f64) {
    (color.red(), color.green(), color.blue())
}

pub struct EditorConfig {
    pub input_path: PathBuf,
    pub output_path: PathBuf,
}

pub fn run_editor(config: EditorConfig) -> Result<Option<PathBuf>> {
    let base = Pixbuf::from_file(&config.input_path).with_context(|| {
        format!(
            "No se pudo abrir la imagen: {}",
            config.input_path.display()
        )
    })?;

    let app = gtk::Application::builder()
        .application_id("io.github.pingushot.Editor")
        .build();

    let output: SharedOutput = Rc::new(RefCell::new(None));
    let output_clone = output.clone();
    let cfg = Rc::new(config);

    app.connect_activate(move |app| {
        let window = ApplicationWindow::builder()
            .application(app)
            .title("Pingushot — Editor")
            .build();
        if let Some(logo) = crate::logo::logo_scaled(64) {
            window.set_icon(Some(&logo));
        }
        let editor_window = window.upcast_ref::<gtk::Window>();
        if let Err(e) = build_editor(editor_window, base.clone(), &cfg, output_clone.clone()) {
            eprintln!("Error al iniciar editor: {e}");
        }
    });

    // Ejecutar sin argumentos extra de GTK.
    let args: Vec<String> = vec![];
    app.run_with_args(&args);

    let result = output.borrow().clone();
    Ok(result)
}

/// Widgets que las acciones del editor actualizan o consultan.
struct Widgets {
    window: gtk::Window,
    canvas: DrawingArea,
    scrolled: gtk::ScrolledWindow,
    text_entry: Entry,
    tool_radios: Vec<(RadioButton, Tool)>,
    color_label: gtk::Label,
    color_btn: gtk::ColorButton,
    size_label: gtk::Label,
    size_spin: gtk::SpinButton,
    fill_btn: gtk::CheckButton,
    btn_undo: Button,
    btn_redo: Button,
    status_hint: gtk::Label,
}

/// Estado del documento junto con la interfaz que lo muestra.
struct Editor {
    state: RefCell<State>,
    output: SharedOutput,
    ui: Widgets,
}

/// Construye la interfaz del editor dentro de `window` y la muestra.
///
/// El editor se ancla a la vida de la ventana: los callbacks solo retienen
/// referencias débiles, de modo que al cerrarse la ventana se libera todo
/// (también cuando se abre desde la bandeja). El `Rc` devuelto es opcional:
/// si el caller lo descarta, el ancla mantiene el editor vivo igualmente.
fn build_editor(
    window: &gtk::Window,
    base: Pixbuf,
    config: &EditorConfig,
    output: SharedOutput,
) -> Result<Rc<Editor>> {
    install_css();

    // Tamaño inicial: ~3/4 del escritorio (o el de la imagen si es menor).
    // La imagen viene en píxeles físicos y la pantalla se mide en puntos
    // lógicos: en HiDPI (Retina) los píxeles de la imagen son el doble de
    // los puntos, y pedirlos tal cual abría una ventana del doble de la
    // pantalla. Se divide por el factor de escala del monitor.
    let (scr_w, scr_h, scale) = screen_size();
    let img_w = ((base.width() as f64) / scale.max(1.0)).round() as i32;
    let img_h = ((base.height() as f64) / scale.max(1.0)).round() as i32;
    let default_w = (img_w + CHROME_WIDTH).clamp(MIN_WIDTH, (scr_w * 3 / 4 - 24).max(MIN_WIDTH));
    let default_h =
        (img_h + CHROME_HEIGHT).clamp(MIN_HEIGHT, (scr_h * 3 / 4 - 24).max(MIN_HEIGHT));
    window.set_default_size(default_w, default_h);

    // ── Barra de título: historial a la izquierda, acciones a la derecha ──
    let header = gtk::HeaderBar::new();
    header.set_title(Some("Pingushot — Editor"));
    header.set_subtitle(Some(&subtitle(&base, config)));
    // Botones de ventana dibujados por la app solo en Linux: Wayland no dibuja
    // decoraciones. En Windows y macOS se usan las nativas del sistema (y así
    // no se depende de un tema de iconos que ahí no existe).
    if cfg!(all(unix, not(target_os = "macos"))) {
        header.set_show_close_button(true);
    }

    let btn_undo = icon_button(Icon::Undo, "Deshacer", "Deshacer el último cambio (Ctrl+Z)");
    let btn_redo = icon_button(
        Icon::Redo,
        "Rehacer",
        "Rehacer el cambio deshecho (Ctrl+Mayús+Z o Ctrl+Y)",
    );
    let btn_save = action_button(
        Icon::Save,
        "_Guardar",
        "Guardar la imagen y cerrar (Ctrl+S)",
    );
    btn_save.style_context().add_class("suggested-action");
    let btn_copy = action_button(
        Icon::Copy,
        "Cop_iar",
        "Copiar la imagen al portapapeles y cerrar (Ctrl+C)",
    );
    let btn_cancel = action_button(
        Icon::Cancel,
        "_Cancelar",
        "Cerrar sin guardar los cambios (Esc)",
    );
    header.pack_start(&btn_undo);
    header.pack_start(&btn_redo);
    // Se empaquetan de derecha a izquierda: la acción principal queda al final.
    header.pack_end(&btn_save);
    header.pack_end(&btn_copy);
    header.pack_end(&btn_cancel);
    window.set_titlebar(Some(&header));

    let root = gtk::Box::new(Orientation::Vertical, 0);

    // ── Herramientas: grupo exclusivo, una sola activa ──
    let tools = gtk::Box::new(Orientation::Horizontal, 4);
    tools.style_context().add_class("toolbar");
    let mut tool_radios: Vec<(RadioButton, Tool)> = Vec::new();
    for &tool in Tool::ALL.iter() {
        let radio = tool_button(tool_radios.first().map(|(r, _)| r), tool);
        tools.pack_start(&radio, false, false, 0);
        tool_radios.push((radio, tool));
    }
    let dims = gtk::Label::new(Some(&format!("{} × {} px", base.width(), base.height())));
    dims.set_valign(gtk::Align::Center);
    dims.style_context().add_class("secondary");
    tools.pack_end(&dims, false, false, 4);

    // ── Opciones de la herramienta activa ──
    // Los controles no cambian de sitio: los que no se aplican se desactivan.
    let options = gtk::Box::new(Orientation::Horizontal, 18);
    options.style_context().add_class("toolbar");

    let color_btn = gtk::ColorButton::new();
    color_btn.set_use_alpha(false);
    color_btn.set_title("Elegir color de la anotación");
    color_btn.set_rgba(&default_color());
    color_btn.set_tooltip_text(Some("Color de las anotaciones nuevas"));
    set_accessible(&color_btn, "Color", "Color de las anotaciones nuevas");
    let color_label = gtk::Label::with_mnemonic("Co_lor");
    color_label.set_mnemonic_widget(Some(&color_btn));
    let color_group = gtk::Box::new(Orientation::Horizontal, 6);
    color_group.pack_start(&color_label, false, false, 0);
    color_group.pack_start(&color_btn, false, false, 0);
    options.pack_start(&color_group, false, false, 0);

    let size_adj = gtk::Adjustment::new(DEFAULT_SIZE, 1.0, 20.0, 1.0, 2.0, 0.0);
    let size_spin = gtk::SpinButton::new(Some(&size_adj), 1.0, 0);
    size_spin.set_width_chars(3);
    size_spin.set_tooltip_text(Some(
        "Grosor del trazo (también ajusta el tamaño del texto)",
    ));
    set_accessible(
        &size_spin,
        "Grosor",
        "Grosor del trazo (también ajusta el tamaño del texto)",
    );
    let size_label = gtk::Label::with_mnemonic("Gro_sor");
    size_label.set_mnemonic_widget(Some(&size_spin));
    let size_group = gtk::Box::new(Orientation::Horizontal, 6);
    size_group.pack_start(&size_label, false, false, 0);
    size_group.pack_start(&size_spin, false, false, 0);
    options.pack_start(&size_group, false, false, 0);

    let fill_btn = gtk::CheckButton::with_mnemonic("Rele_no");
    fill_btn.set_tooltip_text(Some("Rellenar rectángulos y elipses con el color actual"));
    fill_btn.set_valign(gtk::Align::Center);
    options.pack_start(&fill_btn, false, false, 0);

    // ── Lienzo ──
    let canvas = DrawingArea::new();
    // El lienzo se ajusta para que la captura ENTERA sea visible: si la
    // imagen no cabe en el área de la ventana, se escala hacia abajo
    // (zoom-para-caber, como Shottr) en vez de dejarla cortada tras las
    // barras de scroll. Imágenes pequeñas quedan a tamaño natural (1:1).
    let zoom = (((default_w - 24) as f64) / (img_w as f64))
        .min(((default_h - 24) as f64) / (img_h as f64))
        .min(1.0);
    canvas.set_size_request(
        ((img_w as f64) * zoom).round() as i32,
        ((img_h as f64) * zoom).round() as i32,
    );
    canvas.set_can_focus(true);
    canvas.add_events(
        gdk::EventMask::BUTTON_PRESS_MASK
            | gdk::EventMask::BUTTON_RELEASE_MASK
            | gdk::EventMask::POINTER_MOTION_MASK,
    );
    set_accessible(
        &canvas,
        "Lienzo",
        "Captura con las anotaciones. Dibuja con la herramienta activa. Con la herramienta \
         Seleccionar y mover, Tab recorre las anotaciones, las flechas las mueven y Supr \
         las elimina.",
    );

    let text_entry = Entry::new();
    text_entry.set_placeholder_text(Some("Escribe y pulsa Intro"));
    text_entry.set_tooltip_text(Some("Intro para añadir el texto · Esc para cancelar"));
    text_entry.set_width_chars(20);
    text_entry.set_visible(false);
    text_entry.set_halign(gtk::Align::Start);
    text_entry.set_valign(gtk::Align::Start);
    set_accessible(
        &text_entry,
        "Texto de la anotación",
        "Escribe el texto y pulsa Intro para añadirlo a la imagen",
    );

    // Centrar la imagen cuando la ventana es más grande que la captura.
    let overlay = Overlay::new();
    overlay.add(&canvas);
    overlay.add_overlay(&text_entry);
    let frame = gtk::Frame::new(None);
    frame.style_context().add_class("canvas-frame");
    frame.set_shadow_type(gtk::ShadowType::In);
    frame.set_halign(gtk::Align::Center);
    frame.set_valign(gtk::Align::Center);
    frame.add(&overlay);

    let scrolled = gtk::ScrolledWindow::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
    scrolled.style_context().add_class("canvas-area");
    scrolled.set_hexpand(true);
    scrolled.set_vexpand(true);
    scrolled.set_policy(gtk::PolicyType::Automatic, gtk::PolicyType::Automatic);
    scrolled.set_margin_start(12);
    scrolled.set_margin_end(12);
    scrolled.set_margin_top(12);
    scrolled.set_margin_bottom(12);
    scrolled.add(&frame);

    // ── Barra de estado ──
    let status = gtk::Box::new(Orientation::Horizontal, 12);
    status.style_context().add_class("statusbar");
    let status_hint = gtk::Label::new(None);
    status_hint.set_halign(gtk::Align::Start);
    status_hint.set_hexpand(true);
    status_hint.set_ellipsize(gtk::pango::EllipsizeMode::End);
    let keys = gtk::Label::new(Some(SHORTCUT_HINTS));
    keys.set_ellipsize(gtk::pango::EllipsizeMode::End);
    keys.style_context().add_class("secondary");
    status.pack_start(&status_hint, true, true, 0);
    status.pack_end(&keys, false, false, 0);

    for bar in [&tools, &options] {
        root.pack_start(bar, false, false, 0);
        root.pack_start(
            &gtk::Separator::new(Orientation::Horizontal),
            false,
            false,
            0,
        );
    }
    root.pack_start(&scrolled, true, true, 0);
    root.pack_start(
        &gtk::Separator::new(Orientation::Horizontal),
        false,
        false,
        0,
    );
    root.pack_start(&status, false, false, 0);
    window.add(&root);

    let editor = Rc::new(Editor {
        state: RefCell::new(State::new(base, config.output_path.clone())),
        output,
        ui: Widgets {
            window: window.clone(),
            canvas,
            scrolled,
            text_entry,
            tool_radios,
            color_label,
            color_btn,
            size_label,
            size_spin,
            fill_btn,
            btn_undo,
            btn_redo,
            status_hint,
        },
    });
    btn_save.connect_clicked(on_click(&editor, Editor::save));
    btn_copy.connect_clicked(on_click(&editor, Editor::copy));
    btn_cancel.connect_clicked(on_click(&editor, Editor::cancel));
    wire(&editor);
    anchor_to_window(window, &editor);
    // Escala del lienzo calculada arriba (zoom-para-caber).
    editor.state.borrow_mut().zoom = zoom;

    // Herramienta inicial. Al marcarse el botón de radio se sincroniza el
    // resto de la interfaz.
    editor.select_tool(Tool::Arrow);
    editor.refresh_history();
    window.show_all();
    editor.ui.text_entry.set_visible(false);

    Ok(editor)
}

thread_local! {
    /// La hoja de estilos se instala una sola vez por hilo (y pantalla).
    static CSS_INSTALLED: Cell<bool> = const { Cell::new(false) };
}

/// Ancla `valor` a la vida de `window`: conserva una referencia fuerte hasta
/// que la ventana se destruye, momento en el que se libera. Genérico para que
/// se pueda probar sin construir un `Editor` completo.
fn anchor_to_window<T: 'static>(window: &gtk::Window, valor: &Rc<T>) {
    let ancla = valor.clone();
    window.connect_destroy(move |_| {
        let _: &Rc<T> = &ancla;
    });
}

/// Tamaño útil del monitor principal en puntos lógicos (los que GTK usa
/// para ventanas), dejando aire para la barra de menús y el dock. En
/// pantallas HiDPI difiere de los píxeles físicos de la captura.
fn screen_size() -> (i32, i32, f64) {
    let display = gdk::Display::default();
    let monitor = display
        .as_ref()
        .and_then(|d| d.primary_monitor())
        .or_else(|| display.as_ref().and_then(|d| d.monitor(0)));
    if let Some(m) = monitor.as_ref() {
        let g = m.geometry();
        return (g.width(), g.height(), m.scale_factor() as f64);
    }
    (1280, 800, 1.0)
}

/// Escenario del test de regresión de vida del editor (subcomando interno
/// `vida-editor`, invocado por `tests/vida_editor.rs`).
///
/// Regresión que cubre: el caller descartaba el `Rc<Editor>` devuelto por
/// `build_editor` y, como todos los callbacks solo guardan referencias
/// débiles, el editor moría nada más construirse (ventana «zombi»: lienzo en
/// blanco y botones sin efecto). El escenario reproduce ese patrón y exige
/// que el ancla de `build_editor` mantenga al editor vivo hasta que la
/// ventana se destruye.
///
/// GTK exige el hilo principal y libtest corre las pruebas en hilos
/// secundarios, así que el escenario vive en el `main` de este binario y
/// comunica el resultado por marcadores en stdout y el código de salida:
/// - `VIDA_EDITOR_OK`:   sobrevivió al descarte del `Rc` y se liberó al
///   destruirse la ventana.
/// - `VIDA_EDITOR_SKIP`: sin pantalla disponible; no se puede probar (p. ej.
///   CI sin X/Wayland).
pub fn test_vida_del_editor() -> i32 {
    if gtk::init().is_err() {
        println!("VIDA_EDITOR_SKIP");
        return 0;
    }

    let escenario = || -> Result<()> {
        let base = Pixbuf::new(gdk_pixbuf::Colorspace::Rgb, false, 8, 40, 30)
            .ok_or_else(|| anyhow::anyhow!("Pixbuf::new devolvió None"))?;
        // Las rutas no se tocan aquí: el Pixbuf ya viene listo y State solo
        // guarda el destino.
        let config = EditorConfig {
            input_path: PathBuf::from("inexistente.png"),
            output_path: PathBuf::from("salida.png"),
        };
        let output: SharedOutput = Rc::new(RefCell::new(None));

        let win = gtk::Window::new(gtk::WindowType::Toplevel);
        let editor = build_editor(&win, base, &config, output).context("build_editor")?;
        let debil = Rc::downgrade(&editor);

        // El patrón del bug: el caller suelta el Rc devuelto de inmediato.
        drop(editor);
        if debil.upgrade().is_none() {
            anyhow::bail!("el editor murió con la ventana abierta: falta el ancla en build_editor");
        }

        unsafe { win.destroy() };
        if debil.upgrade().is_some() {
            anyhow::bail!("el editor no se libera al destruirse la ventana");
        }
        Ok(())
    };

    match escenario() {
        Ok(()) => {
            println!("VIDA_EDITOR_OK");
            0
        }
        Err(e) => {
            eprintln!("VIDA_EDITOR_ERROR: {e:#}");
            1
        }
    }
}

/// Instala la hoja de estilos del editor en la pantalla por defecto.
fn install_css() {
    let Some(screen) = gdk::Screen::default() else {
        return;
    };
    if CSS_INSTALLED.with(|installed| installed.replace(true)) {
        return;
    }
    let provider = gtk::CssProvider::new();
    match provider.load_from_data(CSS.as_bytes()) {
        Ok(()) => gtk::StyleContext::add_provider_for_screen(
            &screen,
            &provider,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        ),
        Err(e) => eprintln!("Aviso: hoja de estilos del editor no válida: {e}"),
    }
}

/// Segundo título de la ventana: el nombre del archivo que se edita.
fn subtitle(base: &Pixbuf, config: &EditorConfig) -> String {
    config
        .input_path
        .file_name()
        .and_then(|n| n.to_str())
        .map(str::to_owned)
        .unwrap_or_else(|| format!("{} × {} px", base.width(), base.height()))
}

/// Botón de solo icono de la barra de título.
fn icon_button(icon: Icon, name: &str, tooltip: &str) -> Button {
    let btn = Button::new();
    btn.style_context().add_class("icon-button");
    btn.add(&icons::icon_widget(icon, 16));
    btn.set_tooltip_text(Some(tooltip));
    set_accessible(&btn, name, tooltip);
    btn
}

/// Botón con icono y etiqueta con mnemónico (Alt + letra).
fn action_button(icon: Icon, mnemonic: &str, tooltip: &str) -> Button {
    let btn = Button::new();
    btn.style_context().add_class("labeled-button");
    let row = gtk::Box::new(Orientation::Horizontal, 6);
    let label = gtk::Label::with_mnemonic(mnemonic);
    label.set_mnemonic_widget(Some(&btn));
    row.pack_start(&icons::icon_widget(icon, 16), false, false, 0);
    row.pack_start(&label, false, false, 0);
    btn.add(&row);
    btn.set_tooltip_text(Some(tooltip));
    set_accessible(&btn, &mnemonic.replace('_', ""), tooltip);
    btn
}

/// Botón de herramienta. Forma parte de un grupo de botones de radio: la
/// herramienta activa queda marcada como seleccionada (también para los
/// lectores de pantalla) y las flechas del teclado recorren el grupo.
fn tool_button(group: Option<&RadioButton>, tool: Tool) -> RadioButton {
    let radio = RadioButton::builder().draw_indicator(false).build();
    if let Some(first) = group {
        radio.join_group(Some(first));
    }
    radio.style_context().add_class("tool");
    radio.add(&icons::icon_widget(tool.icon(), 24));
    let tooltip = format!("{} ({})", tool.label(), tool.index() + 1);
    radio.set_tooltip_text(Some(&tooltip));
    set_accessible(
        &radio,
        tool.label(),
        &format!("{}. Atajo: tecla {}", tool.hint(), tool.index() + 1),
    );
    radio
}

/// Nombre y descripción para lectores de pantalla. Imprescindible en los
/// botones de solo icono, que no tienen etiqueta de la que derivarlos.
fn set_accessible(widget: &impl IsA<gtk::Widget>, name: &str, description: &str) {
    if let Some(accessible) = widget.accessible() {
        accessible.set_name(name);
        accessible.set_description(description);
    }
}

/// Conecta un botón con un método del editor. El closure solo retiene una
/// referencia débil, así la interfaz no se referencia a sí misma.
fn on_click(editor: &Rc<Editor>, action: fn(&Editor)) -> impl Fn(&Button) + 'static {
    let weak = Rc::downgrade(editor);
    move |_| {
        if let Some(editor) = weak.upgrade() {
            action(&editor);
        }
    }
}

impl Editor {
    /// Marca `tool` como herramienta activa. El cambio de estado del botón
    /// de radio dispara [`Editor::apply_tool`], que sincroniza el resto.
    fn select_tool(&self, tool: Tool) {
        let radio = &self.ui.tool_radios[tool.index()].0;
        if !radio.is_active() {
            radio.set_active(true);
        }
    }

    /// Aplica la herramienta activa: estado, opciones disponibles e
    /// indicaciones de uso.
    fn apply_tool(&self, tool: Tool) {
        {
            let mut st = self.state.borrow_mut();
            st.tool = tool;
            // Cambiar de herramienta cancela cualquier gesto o texto a medias.
            st.current = None;
            st.drawing = false;
            st.moving = false;
            st.selected = None;
            st.text_entry = None;
        }
        self.hide_text_entry();

        // Los controles que no se aplican quedan desactivados, sin moverse.
        let ui = &self.ui;
        let color = tool.uses_color();
        ui.color_btn.set_sensitive(color);
        ui.color_label.set_sensitive(color);
        let size = tool.uses_size();
        ui.size_spin.set_sensitive(size);
        ui.size_label.set_sensitive(size);
        ui.fill_btn.set_sensitive(tool.uses_fill());
        ui.status_hint.set_text(tool.hint());
        ui.canvas.queue_draw();
    }

    fn run_command(&self, command: Command) {
        match command {
            Command::Tool(tool) => self.select_tool(tool),
            Command::Undo => self.undo(),
            Command::Redo => self.redo(),
            Command::Save => self.save(),
            Command::Copy => self.copy(),
            Command::Cancel => self.cancel(),
            Command::Delete => self.delete_selected(),
        }
    }

    fn undo(&self) {
        self.state.borrow_mut().undo();
        self.after_change();
    }

    fn redo(&self) {
        self.state.borrow_mut().redo();
        self.after_change();
    }

    fn delete_selected(&self) {
        self.state.borrow_mut().delete_selected();
        self.after_change();
    }

    /// Redibuja el lienzo y actualiza los botones de historial.
    fn after_change(&self) {
        self.refresh_history();
        self.ui.canvas.queue_draw();
    }

    fn refresh_history(&self) {
        let st = self.state.borrow();
        self.ui.btn_undo.set_sensitive(!st.done.is_empty());
        self.ui.btn_redo.set_sensitive(!st.undone.is_empty());
    }

    fn save(&self) {
        let saved = {
            let st = self.state.borrow();
            match render_to_pixbuf(&st) {
                Ok(pix) => {
                    if let Some(parent) = st.output_path.parent() {
                        let _ = std::fs::create_dir_all(parent);
                    }
                    match pix.savev(&st.output_path, "png", &[]) {
                        Ok(()) => {
                            println!("Captura guardada en: {}", st.output_path.display());
                            Some(st.output_path.clone())
                        }
                        Err(e) => {
                            eprintln!("Error al guardar: {e}");
                            None
                        }
                    }
                }
                Err(e) => {
                    eprintln!("Error al renderizar: {e}");
                    None
                }
            }
        };
        if let Some(path) = saved {
            *self.output.borrow_mut() = Some(path);
            self.ui.window.close();
        }
    }

    fn copy(&self) {
        let rendered = {
            let st = self.state.borrow();
            render_to_pixbuf(&st).map(|pix| (pix, st.output_path.clone()))
        };
        let (pix, path) = match rendered {
            Ok(rendered) => rendered,
            Err(e) => {
                eprintln!("Error al renderizar: {e}");
                return;
            }
        };

        // Guardar también para tener archivo
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = pix.savev(&path, "png", &[]);

        let Some(display) = gdk::Display::default() else {
            eprintln!("No se pudo acceder al display para copiar.");
            return;
        };
        let Some(clipboard) = gtk::Clipboard::default(&display) else {
            eprintln!("No se pudo obtener el portapapeles.");
            return;
        };
        clipboard.set_image(&pix);
        clipboard.store();
        println!(
            "Imagen copiada al portapapeles (y guardada en: {})",
            path.display()
        );
        self.ui.status_hint.set_text("Copiado al portapapeles");
        *self.output.borrow_mut() = Some(path);

        // Portapapeles persistente: wl-copy (vía copy_to_clipboard) o servidor
        // GTK de respaldo. Sobrevive al cierre del editor y de la app.
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let tmp =
            std::env::temp_dir().join(format!("pingushot-clip-{}-{stamp}.png", std::process::id()));
        if pix.savev(&tmp, "png", &[]).is_ok() {
            let _ = crate::capture::copy_to_clipboard(&tmp, true);
        }
        // Dar tiempo al clipboard manager antes de cerrar
        let window = self.ui.window.clone();
        glib::timeout_add_local_once(std::time::Duration::from_millis(200), move || {
            window.close()
        });
    }

    fn cancel(&self) {
        self.ui.window.close();
    }

    /// Pulsación sobre el lienzo.
    fn on_canvas_press(&self, x: f64, y: f64) -> glib::Propagation {
        let text_tool = {
            let mut st = self.state.borrow_mut();
            match st.tool {
                Tool::Text => {
                    st.text_entry = Some((x, y));
                    true
                }
                Tool::Select => {
                    if let Some(idx) = hit_test(&st.annotations, x, y) {
                        st.selected = Some(idx);
                        st.moving = true;
                        st.move_last = (x, y);
                    } else {
                        st.selected = None;
                    }
                    false
                }
                tool => {
                    let mut ann = Annotation::new(tool, st.color, st.size);
                    ann.filled = st.fill;
                    ann.points.push((x, y));
                    st.current = Some(ann);
                    st.drawing = true;
                    false
                }
            }
        };
        if text_tool {
            self.show_text_entry(x, y);
        } else if self.ui.canvas.gets_focus_on_click() {
            // GtkDrawingArea no toma el foco al hacer clic por sí solo; sin el
            // foco en el lienzo no funcionarían Tab, las flechas ni Supr.
            self.ui.canvas.grab_focus();
        }
        self.ui.canvas.queue_draw();
        if text_tool {
            // Que el clic no le quite el foco al campo de texto.
            glib::Propagation::Stop
        } else {
            glib::Propagation::Proceed
        }
    }

    /// Movimiento del ratón sobre el lienzo, arrastrando.
    fn on_canvas_motion(&self, x: f64, y: f64) {
        let changed = {
            let mut st = self.state.borrow_mut();
            if st.moving {
                let (dx, dy) = (x - st.move_last.0, y - st.move_last.1);
                if let Some(ann) = st.selected.and_then(|i| st.annotations.get_mut(i)) {
                    for p in ann.points.iter_mut() {
                        p.0 += dx;
                        p.1 += dy;
                    }
                    *ann.pixel_cache.borrow_mut() = None;
                }
                st.move_last = (x, y);
                true
            } else if st.drawing {
                if let Some(cur) = st.current.as_mut() {
                    extend_stroke(cur, x, y);
                }
                true
            } else {
                false
            }
        };
        if changed {
            self.ui.canvas.queue_draw();
        }
    }

    /// Soltar el botón sobre el lienzo: termina el gesto en curso.
    fn on_canvas_release(&self, x: f64, y: f64) {
        let changed = {
            let mut st = self.state.borrow_mut();
            if st.moving {
                st.moving = false;
                true
            } else if st.drawing {
                st.drawing = false;
                if let Some(mut cur) = st.current.take() {
                    extend_stroke(&mut cur, x, y);
                    if is_meaningful(&cur) {
                        st.add(cur);
                    }
                }
                true
            } else {
                false
            }
        };
        if changed {
            self.after_change();
        }
    }

    /// Muestra el campo de texto en el punto pulsado.
    fn show_text_entry(&self, x: f64, y: f64) {
        let entry = &self.ui.text_entry;
        // x, y llegan en coordenadas de imagen; el campo vive en el overlay
        // del lienzo (coordenadas de lienzo): escalar y limitar al lienzo.
        let (zoom, canvas_w, canvas_h) = {
            let st = self.state.borrow();
            (
                st.zoom,
                f64::from(self.ui.canvas.allocated_width()),
                f64::from(self.ui.canvas.allocated_height()),
            )
        };
        let entry_w = f64::from(entry.allocated_width()).max(180.0).min(canvas_w);
        let entry_h = f64::from(entry.allocated_height()).max(34.0).min(canvas_h);
        let left = (x * zoom).min((canvas_w - entry_w - 4.0).max(0.0));
        let top = (y * zoom).min((canvas_h - entry_h - 4.0).max(0.0));
        entry.set_text("");
        entry.set_margin_start(left as i32);
        entry.set_margin_top(top as i32);
        entry.set_visible(true);
        entry.grab_focus();
    }

    fn hide_text_entry(&self) {
        self.ui.text_entry.set_text("");
        self.ui.text_entry.set_visible(false);
    }

    /// Intro en el campo de texto: añade la anotación de texto.
    fn commit_text(&self) {
        let text = self.ui.text_entry.text().to_string();
        let added = {
            let mut st = self.state.borrow_mut();
            match st.text_entry.take() {
                Some((x, y)) if !text.trim().is_empty() => {
                    let mut ann = Annotation::new(Tool::Text, st.color, st.size);
                    ann.points.push((x, y));
                    ann.text = text;
                    st.add(ann);
                    true
                }
                _ => false,
            }
        };
        self.hide_text_entry();
        if added {
            self.after_change();
        } else {
            self.ui.canvas.queue_draw();
        }
    }

    /// Esc en el campo de texto: lo cierra sin añadir nada.
    fn cancel_text(&self) {
        self.state.borrow_mut().text_entry = None;
        self.hide_text_entry();
        self.ui.canvas.queue_draw();
    }

    /// Teclado con el foco en el lienzo: Tab recorre las anotaciones (con la
    /// herramienta Seleccionar y mover) y las flechas mueven la seleccionada.
    /// Si la tecla no se usa aquí, el foco o el desplazamiento siguen su curso.
    fn on_canvas_key(&self, key: Key, state: gdk::ModifierType) -> glib::Propagation {
        if self.has_key_focus(&self.ui.text_entry) {
            return glib::Propagation::Proceed;
        }
        if !has_modifier(state)
            && matches!(
                key.to_lower(),
                keys::Tab | keys::ISO_Left_Tab | keys::KP_Tab
            )
        {
            return self.cycle_selection(!state.contains(gdk::ModifierType::SHIFT_MASK));
        }
        if let Some((dx, dy)) = nudge_for_key(key, state) {
            if self.state.borrow_mut().nudge_selected(dx, dy) {
                self.ui.canvas.queue_draw();
                return glib::Propagation::Stop;
            }
        }
        glib::Propagation::Proceed
    }

    /// Tab / Shift+Tab con el foco en el lienzo: recorre las anotaciones.
    /// Al llegar al final (o al principio) devuelve el foco al recorrido
    /// normal de la ventana, para no atraparlo.
    fn cycle_selection(&self, forward: bool) -> glib::Propagation {
        let next = {
            let st = self.state.borrow();
            (st.tool == Tool::Select)
                .then(|| st.adjacent(forward))
                .flatten()
        };
        let Some(index) = next else {
            // Fin del recorrido: la selección hecha con el teclado se retira.
            if self.state.borrow_mut().selected.take().is_some() {
                self.ui.canvas.queue_draw();
            }
            return glib::Propagation::Proceed;
        };
        let bounds = {
            let mut st = self.state.borrow_mut();
            st.selected = Some(index);
            st.annotations.get(index).and_then(ann_bounds)
        };
        self.ui.canvas.queue_draw();
        if let Some(bounds) = bounds {
            self.reveal(bounds);
        }
        glib::Propagation::Stop
    }

    /// ¿Recibe `widget` las teclas? Se mira el foco de la ventana (no
    /// `has_focus`, que además exige que la ventana esté activa).
    fn has_key_focus<W: IsA<gtk::Widget> + IsA<glib::Object>>(&self, widget: &W) -> bool {
        self.ui
            .window
            .focused_widget()
            .is_some_and(|w| w.upcast_ref::<glib::Object>() == widget.upcast_ref::<glib::Object>())
    }

    /// Desplaza el lienzo para que la anotación seleccionada quede a la vista.
    fn reveal(&self, bounds: (f64, f64, f64, f64)) {
        let canvas = &self.ui.canvas;
        let scrolled = &self.ui.scrolled;
        let Some((x0, y0)) =
            canvas.translate_coordinates(scrolled, bounds.0 as i32, bounds.1 as i32)
        else {
            return;
        };
        let Some((x1, y1)) =
            canvas.translate_coordinates(scrolled, bounds.2 as i32, bounds.3 as i32)
        else {
            return;
        };
        for (adjustment, start, end) in [
            (scrolled.hadjustment(), x0, x1),
            (scrolled.vadjustment(), y0, y1),
        ] {
            let margin = 8.0;
            if f64::from(start) < adjustment.value() {
                adjustment.set_value((f64::from(start) - margin).max(adjustment.lower()));
            } else if f64::from(end) > adjustment.value() + adjustment.page_size() {
                adjustment.set_value(f64::from(end) + margin - adjustment.page_size());
            }
        }
    }

    /// Atajos válidos en toda la ventana.
    ///
    /// GTK entrega las teclas primero a la ventana y luego al control con el
    /// foco, así que aquí hay que dejar pasar lo que sea escribir.
    fn on_window_key(&self, key: Key, state: gdk::ModifierType) -> glib::Propagation {
        // El campo de texto de la herramienta Texto gestiona todas sus teclas:
        // Esc cancela el texto, no la edición.
        if self.has_key_focus(&self.ui.text_entry) {
            return glib::Propagation::Proceed;
        }
        // Escribir un grosor a mano no debe cambiar de herramienta.
        let typing_in_spin = self
            .ui
            .window
            .focused_widget()
            .is_some_and(|w| w.is::<gtk::SpinButton>())
            && !state.contains(gdk::ModifierType::CONTROL_MASK)
            && key != keys::Escape;
        if typing_in_spin {
            return glib::Propagation::Proceed;
        }
        match command_for_key(key, state) {
            Some(command) => {
                self.run_command(command);
                glib::Propagation::Stop
            }
            None => glib::Propagation::Proceed,
        }
    }
}

/// Conecta las señales de la interfaz con el editor.
fn wire(editor: &Rc<Editor>) {
    let ui = &editor.ui;

    ui.btn_undo.connect_clicked(on_click(editor, Editor::undo));
    ui.btn_redo.connect_clicked(on_click(editor, Editor::redo));

    // Herramientas: el grupo de radio notifica cuál queda activa.
    for (radio, tool) in &ui.tool_radios {
        let weak = Rc::downgrade(editor);
        let tool = *tool;
        radio.connect_toggled(move |btn| {
            if btn.is_active() {
                if let Some(editor) = weak.upgrade() {
                    editor.apply_tool(tool);
                }
            }
        });
    }

    {
        let weak = Rc::downgrade(editor);
        ui.color_btn.connect_color_set(move |btn| {
            if let Some(editor) = weak.upgrade() {
                let rgba = btn.rgba();
                editor.state.borrow_mut().color = rgb(rgba);
            }
        });
    }
    {
        let weak = Rc::downgrade(editor);
        ui.size_spin.connect_value_changed(move |spin| {
            if let Some(editor) = weak.upgrade() {
                editor.state.borrow_mut().size = spin.value();
            }
        });
    }
    {
        let weak = Rc::downgrade(editor);
        ui.fill_btn.connect_toggled(move |btn| {
            if let Some(editor) = weak.upgrade() {
                editor.state.borrow_mut().fill = btn.is_active();
            }
        });
    }

    // Lienzo
    {
        let weak = Rc::downgrade(editor);
        ui.canvas.connect_draw(move |widget, cr| {
            if let Some(editor) = weak.upgrade() {
                {
                    let st = editor.state.borrow();
                    draw_all(cr, &st, st.zoom);
                }
                // Anillo de foco cuando se navega con el teclado.
                if widget.has_visible_focus() {
                    gtk::render_focus(
                        &widget.style_context(),
                        cr,
                        2.0,
                        2.0,
                        f64::from(widget.allocated_width()) - 4.0,
                        f64::from(widget.allocated_height()) - 4.0,
                    );
                }
            }
            glib::Propagation::Proceed
        });
    }
    {
        let weak = Rc::downgrade(editor);
        ui.canvas
            .connect_button_press_event(move |_, ev| match weak.upgrade() {
                Some(editor) => {
                    let (x, y) = ev.position();
                    let z = editor.state.borrow().zoom;
                    editor.on_canvas_press(x / z, y / z)
                }
                None => glib::Propagation::Proceed,
            });
    }
    {
        let weak = Rc::downgrade(editor);
        ui.canvas.connect_motion_notify_event(move |_, ev| {
            if let Some(editor) = weak.upgrade() {
                let (x, y) = ev.position();
                let z = editor.state.borrow().zoom;
                editor.on_canvas_motion(x / z, y / z);
            }
            glib::Propagation::Proceed
        });
    }
    {
        let weak = Rc::downgrade(editor);
        ui.canvas.connect_button_release_event(move |_, ev| {
            if let Some(editor) = weak.upgrade() {
                let (x, y) = ev.position();
                let z = editor.state.borrow().zoom;
                editor.on_canvas_release(x / z, y / z);
            }
            glib::Propagation::Proceed
        });
    }
    {
        let weak = Rc::downgrade(editor);
        ui.canvas
            .connect_key_press_event(move |_, ev| match weak.upgrade() {
                Some(editor) => editor.on_canvas_key(ev.keyval(), ev.state()),
                None => glib::Propagation::Proceed,
            });
    }

    // Campo de texto de la herramienta Texto
    {
        let weak = Rc::downgrade(editor);
        ui.text_entry.connect_activate(move |_| {
            if let Some(editor) = weak.upgrade() {
                editor.commit_text();
            }
        });
    }
    {
        let weak = Rc::downgrade(editor);
        ui.text_entry.connect_key_press_event(move |_, ev| {
            // Esc dentro del campo: cancelar sin añadir la anotación.
            if ev.keyval() == keys::Escape {
                if let Some(editor) = weak.upgrade() {
                    editor.cancel_text();
                }
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        });
    }

    // Atajos de la ventana: reciben las teclas que ningún control haya usado.
    {
        let weak = Rc::downgrade(editor);
        ui.window.add_events(gdk::EventMask::KEY_PRESS_MASK);
        ui.window
            .connect_key_press_event(move |_, ev| match weak.upgrade() {
                Some(editor) => editor.on_window_key(ev.keyval(), ev.state()),
                None => glib::Propagation::Proceed,
            });
    }
}

/// Ctrl, Alt o Super pulsados.
fn has_modifier(state: gdk::ModifierType) -> bool {
    [
        gdk::ModifierType::CONTROL_MASK,
        gdk::ModifierType::MOD1_MASK,
        gdk::ModifierType::MOD4_MASK,
        gdk::ModifierType::MOD5_MASK,
    ]
    .iter()
    .any(|m| state.contains(*m))
}

/// Prolonga el trazo en curso hasta `(x, y)`.
fn extend_stroke(ann: &mut Annotation, x: f64, y: f64) {
    match ann.tool {
        Tool::Pencil | Tool::Highlight => ann.points.push((x, y)),
        _ => {
            if ann.points.len() == 1 {
                ann.points.push((x, y));
            } else if let Some(end) = ann.points.get_mut(1) {
                *end = (x, y);
            }
        }
    }
    *ann.pixel_cache.borrow_mut() = None;
}

/// Descarta trazos de tamaño nulo (un simple clic).
fn is_meaningful(ann: &Annotation) -> bool {
    match ann.tool {
        Tool::Pencil | Tool::Highlight => ann.points.len() > 1,
        _ => match (ann.points.first(), ann.points.get(1)) {
            (Some(&(x1, y1)), Some(&(x2, y2))) => (x2 - x1).abs() > 1.0 || (y2 - y1).abs() > 1.0,
            _ => false,
        },
    }
}

fn draw_all(cr: &CairoContext, st: &State, zoom: f64) {
    // Todo se dibuja en coordenadas de imagen bajo la escala del lienzo:
    // con zoom < 1 la captura entera cabe en el área visible.
    cr.save().ok();
    cr.scale(zoom, zoom);
    // Fondo/imagen base
    cr.set_source_pixbuf(&st.base, 0.0, 0.0);
    let _ = cr.paint();

    for ann in &st.annotations {
        draw_annotation(cr, ann, &st.base);
    }
    if let Some(cur) = &st.current {
        draw_annotation(cr, cur, &st.base);
    }
    if let Some(idx) = st.selected {
        if let Some(ann) = st.annotations.get(idx) {
            draw_selection_box(cr, ann);
        }
    }
    cr.restore().ok();
}

// Caja discontinua alrededor de la anotación seleccionada
fn draw_selection_box(cr: &CairoContext, ann: &Annotation) {
    let Some((x0, y0, x1, y1)) = ann_bounds(ann) else {
        return;
    };
    cr.save().ok();
    cr.set_source_rgb(0.15, 0.5, 0.95);
    cr.set_line_width(1.5);
    cr.set_dash(&[6.0, 4.0], 0.0);
    cr.rectangle(x0 - 5.0, y0 - 5.0, (x1 - x0) + 10.0, (y1 - y0) + 10.0);
    let _ = cr.stroke();
    cr.restore().ok();
}

// Límites aproximados de una anotación (para selección y caja visible)
fn ann_bounds(ann: &Annotation) -> Option<(f64, f64, f64, f64)> {
    if ann.tool == Tool::Text {
        let &(x, y) = ann.points.first()?;
        let fs = (ann.size * 4.0).max(14.0);
        let w = ann.text.chars().count() as f64 * fs * 0.55;
        return Some((x - 4.0, y - fs * 1.3, x + w + 4.0, y + fs * 0.3));
    }
    let mut it = ann.points.iter();
    let first = *it.next()?;
    let (mut x0, mut y0, mut x1, mut y1) = (first.0, first.1, first.0, first.1);
    for p in it {
        x0 = x0.min(p.0);
        y0 = y0.min(p.1);
        x1 = x1.max(p.0);
        y1 = y1.max(p.1);
    }
    Some((x0, y0, x1, y1))
}

fn dist(x1: f64, y1: f64, x2: f64, y2: f64) -> f64 {
    ((x2 - x1).powi(2) + (y2 - y1).powi(2)).sqrt()
}

// Distancia punto-segmento
fn dist_seg(px: f64, py: f64, x1: f64, y1: f64, x2: f64, y2: f64) -> f64 {
    let dx = x2 - x1;
    let dy = y2 - y1;
    let len2 = dx * dx + dy * dy;
    if len2 == 0.0 {
        return dist(px, py, x1, y1);
    }
    let t = (((px - x1) * dx + (py - y1) * dy) / len2).clamp(0.0, 1.0);
    dist(px, py, x1 + t * dx, y1 + t * dy)
}

// Devuelve la anotación superior bajo el cursor (de atrás hacia delante)
fn hit_test(anns: &[Annotation], x: f64, y: f64) -> Option<usize> {
    for (i, ann) in anns.iter().enumerate().rev() {
        if ann_hit(ann, x, y) {
            return Some(i);
        }
    }
    None
}

fn ann_hit(ann: &Annotation, x: f64, y: f64) -> bool {
    let tol = 14.0 + ann.size;
    match ann.tool {
        Tool::Select => false,
        Tool::Text => {
            let Some(&(tx, ty)) = ann.points.first() else {
                return false;
            };
            let fs = (ann.size * 4.0).max(14.0);
            let w = ann.text.chars().count() as f64 * fs * 0.55;
            x >= tx - tol && x <= tx + w + tol && y >= ty - fs * 1.3 - tol && y <= ty + tol
        }
        Tool::Rect => {
            let (Some(&(x1, y1)), Some(&(x2, y2))) = (ann.points.first(), ann.points.get(1)) else {
                return false;
            };
            let (rx0, ry0, rx1, ry1) = (x1.min(x2), y1.min(y2), x1.max(x2), y1.max(y2));
            let inside = x >= rx0 - tol && x <= rx1 + tol && y >= ry0 - tol && y <= ry1 + tol;
            if !inside {
                return false;
            }
            if ann.filled {
                return true;
            }
            // Solo el borde cuenta como "hit"
            let inner = 6.0;
            !(x > rx0 + inner && x < rx1 - inner && y > ry0 + inner && y < ry1 - inner)
        }
        Tool::Ellipse => {
            let (Some(&(x1, y1)), Some(&(x2, y2))) = (ann.points.first(), ann.points.get(1)) else {
                return false;
            };
            let cx = (x1 + x2) / 2.0;
            let cy = (y1 + y2) / 2.0;
            let rx = ((x2 - x1).abs() / 2.0).max(1.0);
            let ry = ((y2 - y1).abs() / 2.0).max(1.0);
            let nx = (x - cx) / rx;
            let ny = (y - cy) / ry;
            let r = (nx * nx + ny * ny).sqrt();
            let band = tol / rx.min(ry);
            if ann.filled {
                r <= 1.0 + band
            } else {
                (r - 1.0).abs() <= band
            }
        }
        Tool::Blur => {
            // El blur es una zona rectangular: cualquier punto dentro cuenta
            let (Some(&(x1, y1)), Some(&(x2, y2))) = (ann.points.first(), ann.points.get(1)) else {
                return false;
            };
            let (rx0, ry0, rx1, ry1) = (
                x1.min(x2) - tol,
                y1.min(y2) - tol,
                x1.max(x2) + tol,
                y1.max(y2) + tol,
            );
            x >= rx0 && x <= rx1 && y >= ry0 && y <= ry1
        }
        Tool::Line | Tool::Arrow => {
            let (Some(&(x1, y1)), Some(&(x2, y2))) = (ann.points.first(), ann.points.get(1)) else {
                return false;
            };
            dist_seg(x, y, x1, y1, x2, y2) <= tol
        }
        Tool::Pencil | Tool::Highlight => {
            ann.points
                .windows(2)
                .any(|w| dist_seg(x, y, w[0].0, w[0].1, w[1].0, w[1].1) <= tol)
                || ann.points.iter().any(|p| dist(x, y, p.0, p.1) <= tol)
        }
    }
}

fn draw_annotation(cr: &CairoContext, ann: &Annotation, base: &Pixbuf) {
    let (r, g, b) = ann.color;
    cr.save().ok();
    cr.set_source_rgb(r, g, b);
    cr.set_line_width(ann.size);
    cr.set_line_cap(cairo::LineCap::Round);
    cr.set_line_join(cairo::LineJoin::Round);

    match ann.tool {
        Tool::Rect => {
            if let (Some((x1, y1)), Some((x2, y2))) = (ann.points.first(), ann.points.get(1)) {
                let x = x1.min(*x2);
                let y = y1.min(*y2);
                let w = (x2 - x1).abs();
                let h = (y2 - y1).abs();
                cr.rectangle(x, y, w, h);
                if ann.filled {
                    cr.save().ok();
                    cr.set_source_rgb(r, g, b);
                    let _ = cr.fill_preserve();
                    cr.restore().ok();
                }
                let _ = cr.stroke();
            }
        }
        Tool::Ellipse => {
            if let (Some((x1, y1)), Some((x2, y2))) = (ann.points.first(), ann.points.get(1)) {
                let cx = (x1 + x2) / 2.0;
                let cy = (y1 + y2) / 2.0;
                let rx = (x2 - x1).abs() / 2.0;
                let ry = (y2 - y1).abs() / 2.0;
                if rx > 0.0 && ry > 0.0 {
                    cr.save().ok();
                    cr.translate(cx, cy);
                    cr.scale(rx, ry);
                    // Sin punto actual: si se acaba de dibujar texto, arc()
                    // trazaría una línea desde el final del texto hasta la elipse.
                    cr.new_path();
                    cr.arc(0.0, 0.0, 1.0, 0.0, 2.0 * PI);
                    cr.restore().ok();
                    if ann.filled {
                        cr.save().ok();
                        cr.set_source_rgb(r, g, b);
                        let _ = cr.fill_preserve();
                        cr.restore().ok();
                    }
                    let _ = cr.stroke();
                }
            }
        }
        Tool::Line => {
            if let (Some((x1, y1)), Some((x2, y2))) = (ann.points.first(), ann.points.get(1)) {
                cr.move_to(*x1, *y1);
                cr.line_to(*x2, *y2);
                let _ = cr.stroke();
            }
        }
        Tool::Arrow => {
            if let (Some((x1, y1)), Some((x2, y2))) = (ann.points.first(), ann.points.get(1)) {
                draw_arrow(cr, *x1, *y1, *x2, *y2, ann.size);
            }
        }
        Tool::Pencil | Tool::Highlight => {
            if ann.points.len() > 1 {
                let highlight = ann.tool == Tool::Highlight;
                if highlight {
                    cr.save().ok();
                    cr.set_source_rgba(r, g, b, 0.35);
                    cr.set_line_width(ann.size * 3.0);
                }
                cr.move_to(ann.points[0].0, ann.points[0].1);
                for p in ann.points.iter().skip(1) {
                    cr.line_to(p.0, p.1);
                }
                let _ = cr.stroke();
                if highlight {
                    cr.restore().ok();
                }
            }
        }
        Tool::Text => {
            if let Some((x, y)) = ann.points.first() {
                cr.select_font_face("Sans", cairo::FontSlant::Normal, cairo::FontWeight::Bold);
                cr.set_font_size((ann.size * 4.0).max(14.0));
                cr.move_to(*x, *y);
                // Sombra simple para legibilidad
                cr.save().ok();
                cr.set_source_rgba(0.0, 0.0, 0.0, 0.6);
                cr.move_to(*x + 1.0, *y + 1.0);
                let _ = cr.show_text(&ann.text);
                cr.restore().ok();
                cr.set_source_rgb(r, g, b);
                cr.move_to(*x, *y);
                let _ = cr.show_text(&ann.text);
            }
        }
        Tool::Select => {}
        Tool::Blur => {
            if let (Some((x1, y1)), Some((x2, y2))) = (ann.points.first(), ann.points.get(1)) {
                draw_pixelate(cr, ann, base, *x1, *y1, *x2, *y2);
            }
        }
    }

    cr.restore().ok();
}

fn draw_arrow(cr: &CairoContext, x1: f64, y1: f64, x2: f64, y2: f64, size: f64) {
    let angle = (y2 - y1).atan2(x2 - x1);
    let head_len = (size * 4.0).max(12.0);
    let head_angle = 0.45; // radianes

    // Línea principal
    cr.move_to(x1, y1);
    cr.line_to(x2, y2);
    let _ = cr.stroke();

    // Cabeza
    let left_x = x2 - head_len * (angle - head_angle).cos();
    let left_y = y2 - head_len * (angle - head_angle).sin();
    let right_x = x2 - head_len * (angle + head_angle).cos();
    let right_y = y2 - head_len * (angle + head_angle).sin();

    cr.move_to(x2, y2);
    cr.line_to(left_x, left_y);
    cr.line_to(right_x, right_y);
    cr.close_path();
    let _ = cr.fill();
}

fn draw_pixelate(
    cr: &CairoContext,
    ann: &Annotation,
    base: &Pixbuf,
    x1: f64,
    y1: f64,
    x2: f64,
    y2: f64,
) {
    let x = x1.min(x2).max(0.0) as i32;
    let y = y1.min(y2).max(0.0) as i32;
    let w = ((x2 - x1).abs() as i32).min(base.width() - x);
    let h = ((y2 - y1).abs() as i32).min(base.height() - y);
    if w <= 2 || h <= 2 {
        return;
    }

    // Los bloques se calculan una sola vez por posición de la anotación;
    // el caché se invalida al moverla o redibujarla.
    let mut cache = ann.pixel_cache.borrow_mut();
    if cache.is_none() {
        *cache = Some(compute_pixel_blocks(base, x, y, w, h));
    }
    if let Some(blocks) = cache.as_ref() {
        for &(bx, by, bw, bh, r, g, b) in blocks {
            cr.set_source_rgb(r as f64 / 255.0, g as f64 / 255.0, b as f64 / 255.0);
            cr.rectangle(bx as f64, by as f64, bw as f64, bh as f64);
            let _ = cr.fill();
        }
    }
}

fn compute_pixel_blocks(base: &Pixbuf, x: i32, y: i32, w: i32, h: i32) -> PixelBlocks {
    let mut blocks = Vec::new();
    let block: i32 = 10;
    let mut by = y;
    while by < y + h {
        let mut bx = x;
        while bx < x + w {
            let bw = block.min(x + w - bx);
            let bh = block.min(y + h - by);
            if let Some((r, g, b)) = average_color_rgb(base, bx, by, bw, bh) {
                blocks.push((bx, by, bw, bh, r, g, b));
            }
            bx += block;
        }
        by += block;
    }
    blocks
}

fn average_color_rgb(base: &Pixbuf, x: i32, y: i32, w: i32, h: i32) -> Option<(u8, u8, u8)> {
    if x < 0 || y < 0 || w <= 0 || h <= 0 {
        return None;
    }
    if x + w > base.width() || y + h > base.height() {
        return None;
    }
    let n_channels = base.n_channels() as usize;
    let rowstride = base.rowstride() as usize;
    let pixels = unsafe { base.pixels() };
    let mut r: u64 = 0;
    let mut g: u64 = 0;
    let mut b: u64 = 0;
    let mut count: u64 = 0;

    let step_x = (w / 4).max(1) as usize;
    let step_y = (h / 4).max(1) as usize;
    let mut py = 0i32;
    while py < h {
        let mut px = 0i32;
        while px < w {
            let idx = ((y + py) as usize) * rowstride + ((x + px) as usize) * n_channels;
            if idx + 2 < pixels.len() {
                r += pixels[idx] as u64;
                g += pixels[idx + 1] as u64;
                b += pixels[idx + 2] as u64;
                count += 1;
            }
            px += step_x as i32;
        }
        py += step_y as i32;
    }
    if count == 0 {
        return None;
    }
    Some(((r / count) as u8, (g / count) as u8, (b / count) as u8))
}

fn render_to_pixbuf(st: &State) -> Result<Pixbuf> {
    let width = st.base.width();
    let height = st.base.height();
    let surface = cairo::ImageSurface::create(cairo::Format::ARgb32, width, height)
        .context("No se pudo crear la superficie de renderizado")?;
    let cr = CairoContext::new(&surface).context("No se pudo crear el contexto de Cairo")?;
    // Render a resolución completa: ignorar el zoom del lienzo.
    draw_all(&cr, st, 1.0);
    drop(cr);

    Ok(surface_to_pixbuf(surface))
}

// Convierte una superficie ARgb32 de Cairo en un Pixbuf RGBA.
fn surface_to_pixbuf(surface: cairo::ImageSurface) -> Pixbuf {
    let width = surface.width();
    let height = surface.height();
    let stride = surface.stride();
    let mut bytes = surface
        .take_data()
        .map(|d| d.to_vec())
        .unwrap_or_else(|_| vec![0u8; (stride * height) as usize]);

    // Cairo ARgb32 es BGRA premultiplicado en little-endian; Pixbuf espera
    // RGBA no premultiplicado. Preservamos el alfa para que el fondo
    // transparente de los iconos no se vuelva negro.
    for chunk in bytes.as_chunks_mut::<4>().0 {
        let a = chunk[3] as u32;
        if a == 0 {
            chunk[0] = 0;
            chunk[1] = 0;
            chunk[2] = 0;
            continue;
        }
        let b = chunk[0] as u32;
        let g = chunk[1] as u32;
        let r = chunk[2] as u32;
        chunk[0] = ((r * 255 + a / 2) / a).min(255) as u8;
        chunk[1] = ((g * 255 + a / 2) / a).min(255) as u8;
        chunk[2] = ((b * 255 + a / 2) / a).min(255) as u8;
    }

    Pixbuf::from_mut_slice(
        bytes,
        gdk_pixbuf::Colorspace::Rgb,
        true,
        8,
        width,
        height,
        width * 4,
    )
}
#[cfg(test)]
mod tests {
    use super::*;

    fn ann(tool: Tool, pts: &[(f64, f64)]) -> Annotation {
        let mut a = Annotation::new(tool, (1.0, 0.0, 0.0), 4.0);
        a.points = pts.to_vec();
        a
    }

    #[test]
    fn dist_seg_basico() {
        // Punto sobre el segmento
        assert!((dist_seg(5.0, 0.0, 0.0, 0.0, 10.0, 0.0) - 0.0).abs() < 0.001);
        // Punto a distancia 3 del segmento
        assert!((dist_seg(5.0, 3.0, 0.0, 0.0, 10.0, 0.0) - 3.0).abs() < 0.001);
        // Fuera del rango: distancia al extremo más cercano
        assert!((dist_seg(-5.0, 0.0, 0.0, 0.0, 10.0, 0.0) - 5.0).abs() < 0.001);
        assert!((dist_seg(15.0, 4.0, 0.0, 0.0, 10.0, 0.0) - (41f64).sqrt()).abs() < 0.001);
    }

    #[test]
    fn hit_test_linea() {
        let anns = vec![ann(Tool::Line, &[(0.0, 0.0), (100.0, 0.0)])];
        // Sobre la línea
        assert_eq!(hit_test(&anns, 50.0, 2.0), Some(0));
        // Lejos de la línea
        assert_eq!(hit_test(&anns, 50.0, 50.0), None);
    }

    #[test]
    fn hit_test_rect_sin_relleno_solo_borde() {
        let a = ann(Tool::Rect, &[(0.0, 0.0), (100.0, 100.0)]);
        // Dentro del rectángulo sin relleno → NO es hit (solo el borde)
        assert!(!ann_hit(&a, 50.0, 50.0));
        // Sobre el borde → hit
        assert!(ann_hit(&a, 2.0, 50.0));
    }

    #[test]
    fn hit_test_rect_con_relleno() {
        let mut a = ann(Tool::Rect, &[(0.0, 0.0), (100.0, 100.0)]);
        a.filled = true;
        // Interior cuenta como hit cuando está relleno
        assert!(ann_hit(&a, 50.0, 50.0));
    }

    #[test]
    fn hit_test_dibujo_sobre_otro() {
        // La anotación superior en la lista gana
        let anns = vec![
            ann(Tool::Line, &[(0.0, 0.0), (100.0, 0.0)]),
            ann(Tool::Line, &[(0.0, 0.0), (100.0, 0.0)]),
        ];
        assert_eq!(hit_test(&anns, 50.0, 1.0), Some(1));
    }

    #[test]
    fn ann_bounds_texto() {
        let mut a = ann(Tool::Text, &[(10.0, 20.0)]);
        a.text = "Hola".into();
        let (x0, y0, x1, y1) = ann_bounds(&a).unwrap();
        assert!(x1 > x0 && y1 > y0);
    }

    #[test]
    fn ann_bounds_vacio() {
        let a = ann(Tool::Line, &[]);
        assert!(ann_bounds(&a).is_none());
    }

    // ─── Herramientas y atajos ───

    fn state() -> State {
        let base = Pixbuf::new(gdk_pixbuf::Colorspace::Rgb, false, 8, 40, 30).unwrap();
        State::new(base, PathBuf::from("out.png"))
    }

    fn line(x1: f64, y1: f64, x2: f64, y2: f64) -> Annotation {
        ann(Tool::Line, &[(x1, y1), (x2, y2)])
    }

    #[test]
    fn herramientas_en_orden_y_con_atajo() {
        assert_eq!(Tool::ALL.len(), 9);
        for (i, &tool) in Tool::ALL.iter().enumerate() {
            assert_eq!(tool.index(), i);
            // La posición más uno es el atajo, y solo hay nueve herramientas.
            assert_eq!(Tool::from_digit(i as u32 + 1), Some(tool));
            assert!(!tool.label().is_empty());
            assert!(!tool.hint().is_empty());
        }
        assert_eq!(Tool::from_digit(0), None);
        assert_eq!(Tool::from_digit(10), None);
    }

    #[test]
    fn opciones_segun_herramienta() {
        assert!(Tool::Rect.uses_color() && Tool::Rect.uses_size() && Tool::Rect.uses_fill());
        assert!(Tool::Ellipse.uses_fill());
        assert!(!Tool::Arrow.uses_fill());
        assert!(Tool::Text.uses_color() && Tool::Text.uses_size());
        for tool in [Tool::Select, Tool::Blur] {
            assert!(
                !tool.uses_color() && !tool.uses_size() && !tool.uses_fill(),
                "{tool:?} no tiene opciones"
            );
        }
    }

    #[test]
    fn atajos_de_teclado() {
        use gdk::keys::constants as keys;
        use gdk::ModifierType as M;
        let (plain, ctrl, shift) = (M::empty(), M::CONTROL_MASK, M::SHIFT_MASK);

        assert_eq!(
            command_for_key(keys::_3, plain),
            Some(Command::Tool(Tool::Rect))
        );
        // Teclado numérico
        assert_eq!(
            command_for_key(keys::KP_9, plain),
            Some(Command::Tool(Tool::Blur))
        );
        assert_eq!(
            command_for_key(keys::_1, ctrl),
            None,
            "Ctrl+1 no elige herramienta"
        );
        assert_eq!(
            command_for_key(keys::_1, M::MOD1_MASK),
            None,
            "Alt+1 no elige herramienta"
        );
        assert_eq!(
            command_for_key(keys::_3, shift),
            None,
            "# no elige herramienta"
        );

        assert_eq!(command_for_key(keys::z, ctrl), Some(Command::Undo));
        // Con Mayús, el servidor gráfico entrega la mayúscula.
        assert_eq!(command_for_key(keys::Z, ctrl | shift), Some(Command::Redo));
        assert_eq!(command_for_key(keys::y, ctrl), Some(Command::Redo));
        assert_eq!(command_for_key(keys::s, ctrl), Some(Command::Save));
        assert_eq!(command_for_key(keys::c, ctrl), Some(Command::Copy));
        assert_eq!(command_for_key(keys::Escape, plain), Some(Command::Cancel));
        assert_eq!(command_for_key(keys::Delete, plain), Some(Command::Delete));
        assert_eq!(
            command_for_key(keys::BackSpace, plain),
            Some(Command::Delete)
        );
        assert_eq!(command_for_key(keys::a, plain), None);
        assert_eq!(command_for_key(keys::s, ctrl | shift), None);
    }

    #[test]
    fn flechas_mueven_la_seleccion() {
        use gdk::keys::constants as keys;
        use gdk::ModifierType as M;
        assert_eq!(nudge_for_key(keys::Left, M::empty()), Some((-1.0, 0.0)));
        assert_eq!(nudge_for_key(keys::Up, M::empty()), Some((0.0, -1.0)));
        assert_eq!(nudge_for_key(keys::Down, M::SHIFT_MASK), Some((0.0, 10.0)));
        assert_eq!(nudge_for_key(keys::Right, M::SHIFT_MASK), Some((10.0, 0.0)));
        assert_eq!(nudge_for_key(keys::Down, M::CONTROL_MASK), None);
        assert_eq!(nudge_for_key(keys::a, M::empty()), None);
    }

    #[test]
    fn trazos_nulos_se_descartan() {
        assert!(is_meaningful(&line(0.0, 0.0, 10.0, 0.0)));
        assert!(
            !is_meaningful(&line(5.0, 5.0, 5.0, 6.0)),
            "un clic no es una línea"
        );
        assert!(is_meaningful(&ann(Tool::Pencil, &[(1.0, 1.0), (2.0, 2.0)])));
        assert!(!is_meaningful(&ann(Tool::Pencil, &[(1.0, 1.0)])));
    }

    #[test]
    fn extender_trazo_segun_herramienta() {
        let mut straight = ann(Tool::Arrow, &[(0.0, 0.0)]);
        extend_stroke(&mut straight, 10.0, 4.0);
        extend_stroke(&mut straight, 20.0, 8.0);
        assert_eq!(straight.points, vec![(0.0, 0.0), (20.0, 8.0)]);

        let mut freehand = ann(Tool::Pencil, &[(0.0, 0.0)]);
        extend_stroke(&mut freehand, 10.0, 4.0);
        extend_stroke(&mut freehand, 20.0, 8.0);
        assert_eq!(freehand.points, vec![(0.0, 0.0), (10.0, 4.0), (20.0, 8.0)]);
    }

    #[test]
    fn elipse_tras_texto_no_traza_linea() {
        // Regresión: tras dibujar texto, cairo conserva el punto actual y el
        // arco trazaba una línea desde el final del texto hasta la elipse.
        let base = Pixbuf::new(gdk_pixbuf::Colorspace::Rgb, false, 8, 200, 100).unwrap();
        let mut st = State::new(base, PathBuf::from("out.png"));
        let mut text = ann(Tool::Text, &[(10.0, 50.0)]);
        text.text = "Hola".into();
        st.annotations.push(text);
        st.annotations
            .push(ann(Tool::Ellipse, &[(150.0, 10.0), (190.0, 50.0)]));

        let pix = render_to_pixbuf(&st).unwrap();
        let pixel = |x: usize, y: usize| -> [u8; 3] {
            let i = y * pix.rowstride() as usize + x * pix.n_channels() as usize;
            let bytes = pix.pixel_bytes().unwrap();
            [bytes[i], bytes[i + 1], bytes[i + 2]]
        };
        // Punto medio del segmento entre el final del texto y el inicio del arco.
        assert_eq!(pixel(118, 40), [0, 0, 0], "no debe quedar trazo alguno");
        // Y la elipse sí está dibujada (rojo) en su borde superior.
        assert_eq!(pixel(170, 11), [255, 0, 0]);
    }

    // ─── Historial ───

    #[test]
    fn deshacer_y_rehacer_anotaciones() {
        let mut st = state();
        assert!(!st.delete_selected(), "no hay nada seleccionado");
        st.add(line(0.0, 0.0, 10.0, 0.0));
        st.add(line(0.0, 5.0, 10.0, 5.0));
        assert_eq!(st.annotations.len(), 2);
        assert!(!st.done.is_empty());

        st.undo();
        assert_eq!(st.annotations.len(), 1);
        assert_eq!(st.undone.len(), 1);
        st.redo();
        assert_eq!(st.annotations.len(), 2);

        // Deshacer dos veces deja la lista vacía; una tercera no hace nada.
        st.undo();
        st.undo();
        st.undo();
        assert!(st.annotations.is_empty());
        st.redo();
        st.redo();
        assert_eq!(st.annotations.len(), 2);
    }

    #[test]
    fn eliminar_es_deshacible_y_vuelve_a_su_sitio() {
        let mut st = state();
        st.add(line(0.0, 0.0, 1.0, 0.0));
        st.add(line(0.0, 5.0, 1.0, 5.0));
        st.add(line(0.0, 9.0, 1.0, 9.0));
        st.selected = Some(1);

        assert!(st.delete_selected());
        assert_eq!(st.annotations.len(), 2);
        assert_eq!(st.selected, None);
        // Al borrar se pierde la selección: no se borra nada más.
        assert!(!st.delete_selected());
        assert_eq!(st.annotations.len(), 2);

        st.undo();
        assert_eq!(st.annotations.len(), 3);
        assert_eq!(
            st.annotations[1].points[0],
            (0.0, 5.0),
            "vuelve a su posición"
        );

        st.redo();
        assert_eq!(st.annotations.len(), 2);
        assert_eq!(st.annotations[1].points[0], (0.0, 9.0));
    }

    #[test]
    fn accion_nueva_vacia_el_rehacer() {
        let mut st = state();
        st.add(line(0.0, 0.0, 1.0, 0.0));
        st.undo();
        assert_eq!(st.undone.len(), 1);
        st.add(line(0.0, 3.0, 1.0, 3.0));
        assert!(st.undone.is_empty());
        st.redo();
        assert_eq!(st.annotations.len(), 1);
    }

    #[test]
    fn mover_seleccionada_desplaza_todos_los_puntos() {
        let mut st = state();
        st.add(ann(Tool::Pencil, &[(5.0, 5.0), (6.0, 8.0), (9.0, 9.0)]));
        assert!(
            !st.nudge_selected(3.0, -2.0),
            "sin selección no hay nada que mover"
        );
        st.selected = Some(0);
        assert!(st.nudge_selected(3.0, -2.0));
        assert_eq!(
            st.annotations[0].points,
            vec![(8.0, 3.0), (9.0, 6.0), (12.0, 7.0)]
        );
    }

    #[test]
    fn tab_recorre_las_anotaciones_y_al_acabar_deja_salir() {
        let mut st = state();
        assert_eq!(st.adjacent(true), None, "sin anotaciones no hay recorrido");
        for i in 0..3 {
            st.add(line(0.0, i as f64, 1.0, i as f64));
        }
        assert_eq!(st.adjacent(false), None, "hacia atrás sin selección: salir");
        for i in 0..3 {
            assert_eq!(st.adjacent(true), Some(i));
            st.selected = Some(i);
        }
        assert_eq!(st.adjacent(true), None, "al final del recorrido: salir");
        assert_eq!(st.adjacent(false), Some(1));
        st.selected = Some(0);
        assert_eq!(st.adjacent(false), None, "al principio, hacia atrás: salir");
    }

    // Regresión del ciclo de vida del editor: `build_editor` debe anclar el
    // editor a la ventana para que sobreviva al descarte del `Rc` devuelto
    // (ventana «zombi»: lienzo en blanco, botones sin efecto). El escenario
    // GTK vive en el subcomando interno `vida-editor`, que corre en el hilo
    // principal del binario; ver `tests/vida_editor.rs`.
}

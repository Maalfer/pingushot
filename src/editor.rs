use anyhow::{Context, Result};
use cairo::Context as CairoContext;
use gdk::prelude::*;
use gdk_pixbuf::Pixbuf;
use gtk::prelude::*;
use gtk::{ApplicationWindow, Button, DrawingArea, Entry, Orientation, Overlay};
use std::cell::RefCell;
use std::f64::consts::PI;
use std::path::PathBuf;
use std::rc::Rc;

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

pub struct EditorConfig {
    pub input_path: PathBuf,
    pub output_path: PathBuf,
}

struct State {
    base: Pixbuf,
    annotations: Vec<Annotation>,
    redo: Vec<Annotation>,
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

    let output = Rc::new(RefCell::new(None::<PathBuf>));
    let output_clone = output.clone();
    let cfg = Rc::new(config);

    app.connect_activate(move |app| {
        if let Err(e) = build_ui(app, base.clone(), cfg.clone(), output_clone.clone()) {
            eprintln!("Error al iniciar editor: {e}");
        }
    });

    // Ejecutar sin argumentos extra de GTK.
    let args: Vec<String> = vec![];
    app.run_with_args(&args);

    let result = output.borrow().clone();
    Ok(result)
}

fn build_ui(
    app: &gtk::Application,
    base: Pixbuf,
    config: Rc<EditorConfig>,
    output: Rc<RefCell<Option<PathBuf>>>,
) -> Result<()> {
    let state = Rc::new(RefCell::new(State {
        base: base.clone(),
        annotations: Vec::new(),
        redo: Vec::new(),
        current: None,
        tool: Tool::Arrow,
        color: (1.0, 0.2, 0.2),
        size: 3.0,
        drawing: false,
        fill: false,
        selected: None,
        moving: false,
        move_last: (0.0, 0.0),
        output_path: config.output_path.clone(),
        text_entry: None,
    }));

    // Tamaño de ventana ajustado a la imagen y a la pantalla disponible,
    // para evitar espacio vacío innecesario.
    let (scr_w, scr_h) = gdk::Display::default()
        .and_then(|d| d.primary_monitor())
        .map(|m| {
            let g = m.geometry();
            (g.width(), g.height())
        })
        .unwrap_or((1920, 1080));
    let win_w = (base.width() + 48).clamp(480, (scr_w - 32).max(480));
    let win_h = (base.height() + 190).clamp(400, (scr_h - 32).max(400));

    let window = ApplicationWindow::builder()
        .application(app)
        .title("Pingushot - Editor")
        .default_width(win_w)
        .default_height(win_h)
        .build();

    // CSS: resalta la herramienta activa
    if let Some(screen) = gdk::Screen::default() {
        let provider = gtk::CssProvider::new();
        let css = "\
button { padding: 5px 12px; }\n\
.tool-btn { padding: 4px 7px; min-width: 36px; }\n\
.tool-active { background-color: #3584e6; color: #ffffff; }\n";
        if provider.load_from_data(css.as_bytes()).is_ok() {
            gtk::StyleContext::add_provider_for_screen(
                &screen,
                &provider,
                gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
            );
        }
    }

    let root = gtk::Box::new(Orientation::Vertical, 0);

    // Header bar nativa: título + acciones principales a la derecha
    let header = gtk::HeaderBar::new();
    header.set_title(Some("Pingushot — Editor"));
    if let Some(name) = config.input_path.file_name().and_then(|n| n.to_str()) {
        header.set_subtitle(Some(name));
    }
    header.set_show_close_button(true);

    let btn_copy = Button::with_label("Copiar");
    let btn_save = Button::with_label("Guardar");
    btn_save.style_context().add_class("suggested-action");
    let btn_cancel = Button::with_label("Cancelar");
    btn_cancel.set_tooltip_text(Some("Cerrar sin guardar (Esc)"));
    header.pack_end(&btn_copy);
    header.pack_end(&btn_save);
    header.pack_end(&btn_cancel);
    window.set_titlebar(Some(&header));
    if let Some(logo) = crate::logo::logo_scaled(64) {
        window.set_icon(Some(&logo));
    }

    // Fila 1: herramientas de dibujo
    let tools_bar = gtk::Box::new(Orientation::Horizontal, 4);
    tools_bar.set_margin_start(8);
    tools_bar.set_margin_end(8);
    tools_bar.set_margin_top(6);
    tools_bar.set_margin_bottom(2);

    let btn_select = icon_button(Tool::Select);
    let btn_arrow = icon_button(Tool::Arrow);
    let btn_rect = icon_button(Tool::Rect);
    let btn_ellipse = icon_button(Tool::Ellipse);
    let btn_line = icon_button(Tool::Line);
    let btn_pencil = icon_button(Tool::Pencil);
    let btn_highlight = icon_button(Tool::Highlight);
    let btn_text = icon_button(Tool::Text);
    let btn_blur = icon_button(Tool::Blur);

    for b in [
        &btn_select,
        &btn_arrow,
        &btn_rect,
        &btn_ellipse,
        &btn_line,
        &btn_pencil,
        &btn_highlight,
        &btn_text,
        &btn_blur,
    ] {
        tools_bar.pack_start(b, false, false, 0);
    }
    root.pack_start(&tools_bar, false, false, 0);

    // Fila 2: opciones de trazo + deshacer/rehacer
    let opts_bar = gtk::Box::new(Orientation::Horizontal, 6);
    opts_bar.set_margin_start(8);
    opts_bar.set_margin_end(8);
    opts_bar.set_margin_top(2);
    opts_bar.set_margin_bottom(6);

    // Selector de color completo
    let color_label = gtk::Label::new(Some("Color:"));
    opts_bar.pack_start(&color_label, false, false, 0);
    let color_btn = gtk::ColorButton::new();
    color_btn.set_use_alpha(false);
    color_btn.set_title("Elegir color de trazo");
    color_btn.set_rgba(&gdk::RGBA::new(0.9, 0.2, 0.2, 1.0));
    {
        let st = state.clone();
        color_btn.connect_color_set(move |b| {
            let rgba = b.rgba();
            st.borrow_mut().color = (rgba.red(), rgba.green(), rgba.blue());
        });
    }
    opts_bar.pack_start(&color_btn, false, false, 0);

    opts_bar.pack_start(&gtk::Separator::new(Orientation::Vertical), false, false, 4);

    let size_label = gtk::Label::new(Some("Grosor:"));
    opts_bar.pack_start(&size_label, false, false, 0);
    let size_adj = gtk::Adjustment::new(3.0, 1.0, 20.0, 1.0, 2.0, 0.0);
    let size_spin = gtk::SpinButton::new(Some(&size_adj), 1.0, 0);
    size_spin.set_tooltip_text(Some(
        "Grosor del trazo (también ajusta el tamaño del texto)",
    ));
    let st_size = state.clone();
    size_spin.connect_value_changed(move |s| {
        st_size.borrow_mut().size = s.value();
    });
    opts_bar.pack_start(&size_spin, false, false, 0);

    opts_bar.pack_start(&gtk::Separator::new(Orientation::Vertical), false, false, 4);

    // Relleno para rectángulo/elipse
    let fill_btn = gtk::CheckButton::with_label("Relleno");
    fill_btn.set_tooltip_text(Some("Rellenar rectángulos y elipses con el color actual"));
    {
        let st = state.clone();
        fill_btn.connect_toggled(move |b| {
            st.borrow_mut().fill = b.is_active();
        });
    }
    opts_bar.pack_start(&fill_btn, false, false, 0);

    opts_bar.pack_start(&gtk::Separator::new(Orientation::Vertical), false, false, 4);

    let btn_undo = Button::with_label("Deshacer");
    btn_undo.set_tooltip_text(Some("Deshacer (Ctrl+Z)"));
    let btn_redo = Button::with_label("Rehacer");
    btn_redo.set_tooltip_text(Some("Rehacer (Ctrl+Shift+Z)"));
    opts_bar.pack_start(&btn_undo, false, false, 0);
    opts_bar.pack_start(&btn_redo, false, false, 0);

    // Espaciador para empujar opciones a la izquierda
    let spacer = gtk::Label::new(None);
    opts_bar.pack_start(&spacer, true, true, 0);

    root.pack_start(&opts_bar, false, false, 0);

    // Drawing area inside scrolled window
    let drawing = DrawingArea::new();
    drawing.set_size_request(base.width(), base.height());
    drawing.add_events(
        gdk::EventMask::BUTTON_PRESS_MASK
            | gdk::EventMask::BUTTON_RELEASE_MASK
            | gdk::EventMask::POINTER_MOTION_MASK,
    );

    let scrolled = gtk::ScrolledWindow::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
    scrolled.set_hexpand(true);
    scrolled.set_vexpand(true);

    let overlay = Overlay::new();
    // Centrar la imagen cuando la ventana es más grande que la captura
    overlay.set_halign(gtk::Align::Center);
    overlay.set_valign(gtk::Align::Center);
    overlay.add(&drawing);

    // Text entry overlay (hidden by default)
    let text_entry = Entry::new();
    text_entry.set_placeholder_text(Some("Escribe y presiona Enter"));
    text_entry.set_visible(false);
    text_entry.set_halign(gtk::Align::Start);
    text_entry.set_valign(gtk::Align::Start);
    overlay.add_overlay(&text_entry);

    scrolled.add(&overlay);
    root.pack_start(&scrolled, true, true, 0);

    // Status bar
    let status = gtk::Label::new(Some(
        "Herramienta: Seleccionar | 1-9 herramientas · Ctrl+Z · Ctrl+S · Ctrl+C · Esc",
    ));
    status.set_halign(gtk::Align::Start);
    status.set_margin_start(8);
    status.set_margin_bottom(4);
    root.pack_start(&status, false, false, 0);

    window.add(&root);

    // Tool button wiring: una sola rutina marca la herramienta activa
    let tool_btns: Vec<(Button, Tool, &'static str)> = vec![
        (btn_select.clone(), Tool::Select, "Seleccionar/Mover"),
        (btn_arrow.clone(), Tool::Arrow, "Flecha"),
        (btn_rect.clone(), Tool::Rect, "Rectángulo"),
        (btn_ellipse.clone(), Tool::Ellipse, "Círculo/Elipse"),
        (btn_line.clone(), Tool::Line, "Línea"),
        (btn_pencil.clone(), Tool::Pencil, "Lápiz"),
        (btn_highlight.clone(), Tool::Highlight, "Marcador"),
        (btn_text.clone(), Tool::Text, "Texto"),
        (btn_blur.clone(), Tool::Blur, "Blur/Pixelado"),
    ];
    let select_tool = {
        let st = state.clone();
        let status = status.clone();
        let tb = tool_btns.clone();
        let te = text_entry.clone();
        let fb = fill_btn.clone();
        Rc::new(move |tool: Tool, label: &'static str| {
            let mut st = st.borrow_mut();
            st.tool = tool;
            // Cancelar cualquier entrada de texto en curso
            st.text_entry = None;
            te.set_text("");
            te.set_visible(false);
            // El relleno solo tiene sentido en rectángulo y elipse
            fb.set_sensitive(matches!(tool, Tool::Rect | Tool::Ellipse));
            for (b, t, _) in &tb {
                if *t == tool {
                    b.style_context().add_class("tool-active");
                } else {
                    b.style_context().remove_class("tool-active");
                }
            }
            status.set_text(&format!("Herramienta: {label}"));
        })
    };
    for (b, t, label) in &tool_btns {
        b.set_tooltip_text(Some(*label));
        let f = select_tool.clone();
        let (t, label) = (*t, *label);
        b.connect_clicked(move |_| f(t, label));
    }
    select_tool(Tool::Arrow, "Flecha");

    // Draw
    {
        let st = state.clone();
        drawing.connect_draw(move |_, cr| {
            let st = st.borrow();
            draw_all(cr, &st);
            glib::Propagation::Proceed
        });
    }

    // Mouse events
    {
        let st = state.clone();
        let da = drawing.clone();
        let text_entry_c = text_entry.clone();
        drawing.connect_button_press_event(move |_, ev| {
            let (x, y) = ev.position();
            let mut st = st.borrow_mut();
            if st.tool == Tool::Text {
                st.text_entry = Some((x, y));
                drop(st);
                text_entry_c.set_visible(true);
                text_entry_c.set_margin_start(x as i32);
                text_entry_c.set_margin_top(y as i32);
                text_entry_c.grab_focus();
                return glib::Propagation::Proceed;
            }
            if st.tool == Tool::Select {
                if let Some(idx) = hit_test(&st.annotations, x, y) {
                    st.selected = Some(idx);
                    st.moving = true;
                    st.move_last = (x, y);
                } else {
                    st.selected = None;
                }
                drop(st);
                da.queue_draw();
                return glib::Propagation::Proceed;
            }
            let tool = st.tool;
            let color = st.color;
            let size = st.size;
            let fill = st.fill;
            let mut ann = Annotation::new(tool, color, size);
            ann.filled = fill;
            ann.points.push((x, y));
            st.current = Some(ann);
            st.drawing = true;
            da.queue_draw();
            glib::Propagation::Proceed
        });
    }
    {
        let st = state.clone();
        let da = drawing.clone();
        drawing.connect_motion_notify_event(move |_, ev| {
            let (x, y) = ev.position();
            let mut st = st.borrow_mut();
            if st.moving {
                // Arrastrar la anotación seleccionada
                if let Some(idx) = st.selected {
                    if idx < st.annotations.len() {
                        let (lx, ly) = st.move_last;
                        let dx = x - lx;
                        let dy = y - ly;
                        for p in st.annotations[idx].points.iter_mut() {
                            p.0 += dx;
                            p.1 += dy;
                        }
                        *st.annotations[idx].pixel_cache.borrow_mut() = None;
                        st.move_last = (x, y);
                    }
                }
                drop(st);
                da.queue_draw();
                return glib::Propagation::Proceed;
            }
            if !st.drawing {
                return glib::Propagation::Proceed;
            }
            if let Some(cur) = st.current.as_mut() {
                match cur.tool {
                    Tool::Pencil | Tool::Highlight => cur.points.push((x, y)),
                    _ => {
                        if cur.points.len() == 1 {
                            cur.points.push((x, y));
                        } else {
                            cur.points[1] = (x, y);
                        }
                    }
                }
                *cur.pixel_cache.borrow_mut() = None;
            }
            drop(st);
            da.queue_draw();
            glib::Propagation::Proceed
        });
    }
    {
        let st = state.clone();
        let da = drawing.clone();
        drawing.connect_button_release_event(move |_, ev| {
            let (x, y) = ev.position();
            let mut st = st.borrow_mut();
            if st.moving {
                st.moving = false;
                drop(st);
                da.queue_draw();
                return glib::Propagation::Proceed;
            }
            if !st.drawing {
                return glib::Propagation::Proceed;
            }
            st.drawing = false;
            if let Some(mut cur) = st.current.take() {
                match cur.tool {
                    Tool::Pencil | Tool::Highlight => cur.points.push((x, y)),
                    _ => {
                        if cur.points.len() == 1 {
                            cur.points.push((x, y));
                        } else {
                            cur.points[1] = (x, y);
                        }
                    }
                }
                // Avoid zero-size annotations
                let valid = match cur.tool {
                    Tool::Pencil | Tool::Highlight => cur.points.len() > 1,
                    _ => {
                        let (x1, y1) = cur.points[0];
                        let (x2, y2) = cur.points.get(1).copied().unwrap_or((x1, y1));
                        (x2 - x1).abs() > 1.0 || (y2 - y1).abs() > 1.0
                    }
                };
                if valid {
                    st.annotations.push(cur);
                    st.redo.clear();
                }
            }
            drop(st);
            da.queue_draw();
            glib::Propagation::Proceed
        });
    }

    // Text entry commit
    {
        let st = state.clone();
        let da = drawing.clone();
        text_entry.connect_activate(move |e| {
            let txt = e.text().to_string();
            let mut st = st.borrow_mut();
            if let Some((x, y)) = st.text_entry.take() {
                if !txt.trim().is_empty() {
                    let color = st.color;
                    let size = st.size;
                    let mut ann = Annotation::new(Tool::Text, color, size);
                    ann.points.push((x, y));
                    ann.text = txt;
                    st.annotations.push(ann);
                    st.redo.clear();
                }
            }
            e.set_text("");
            e.set_visible(false);
            drop(st);
            da.queue_draw();
        });
    }

    // Esc dentro del campo de texto: cancelar sin añadir la anotación
    {
        let st = state.clone();
        text_entry.connect_key_press_event(move |e, ev| {
            if ev.keyval() == gdk::keys::constants::Escape {
                st.borrow_mut().text_entry = None;
                e.set_text("");
                e.set_visible(false);
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
    }

    // Acciones compartidas entre botones y atajos de teclado
    let do_undo = Rc::new({
        let st = state.clone();
        let da = drawing.clone();
        move || {
            let mut st = st.borrow_mut();
            if let Some(a) = st.annotations.pop() {
                st.redo.push(a);
            }
            st.selected = None;
            drop(st);
            da.queue_draw();
        }
    });
    let do_redo = Rc::new({
        let st = state.clone();
        let da = drawing.clone();
        move || {
            let mut st = st.borrow_mut();
            if let Some(a) = st.redo.pop() {
                st.annotations.push(a);
            }
            st.selected = None;
            drop(st);
            da.queue_draw();
        }
    });
    let do_save = Rc::new({
        let st = state.clone();
        let window_c = window.clone();
        let output_c = output.clone();
        let status_c = status.clone();
        move || {
            let st = st.borrow();
            match render_to_pixbuf(&st) {
                Ok(pix) => {
                    if let Some(parent) = st.output_path.parent() {
                        let _ = std::fs::create_dir_all(parent);
                    }
                    if let Err(e) = pix.savev(&st.output_path, "png", &[]) {
                        eprintln!("Error al guardar: {e}");
                    } else {
                        println!("Captura guardada en: {}", st.output_path.display());
                        status_c.set_text(&format!("Guardado en {}", st.output_path.display()));
                        *output_c.borrow_mut() = Some(st.output_path.clone());
                        window_c.close();
                    }
                }
                Err(e) => eprintln!("Error al renderizar: {e}"),
            }
        }
    });
    let do_copy = Rc::new({
        let st = state.clone();
        let window_c = window.clone();
        let output_c = output.clone();
        let status_c = status.clone();
        move || {
            let st = st.borrow();
            match render_to_pixbuf(&st) {
                Ok(pix) => {
                    // Guardar también para tener archivo
                    if let Some(parent) = st.output_path.parent() {
                        let _ = std::fs::create_dir_all(parent);
                    }
                    let _ = pix.savev(&st.output_path, "png", &[]);

                    if let Some(display) = gdk::Display::default() {
                        let clipboard = gtk::Clipboard::default(&display).unwrap();
                        clipboard.set_image(&pix);
                        clipboard.store();
                        println!(
                            "Imagen copiada al portapapeles (y guardada en: {})",
                            st.output_path.display()
                        );
                        status_c.set_text("Copiado al portapapeles");
                        *output_c.borrow_mut() = Some(st.output_path.clone());
                        // Portapapeles persistente: wl-copy (vía
                        // copy_to_clipboard) o servidor GTK de respaldo.
                        // Sobrevive al cierre del editor y de la app.
                        let tmp = std::env::temp_dir().join(format!(
                            "pingushot-clip-{}-{}.png",
                            std::process::id(),
                            std::time::SystemTime::now()
                                .duration_since(std::time::UNIX_EPOCH)
                                .map(|d| d.as_nanos())
                                .unwrap_or(0)
                        ));
                        if pix.savev(&tmp, "png", &[]).is_ok() {
                            let _ = crate::capture::copy_to_clipboard(&tmp, true);
                        }
                        // Dar tiempo al clipboard manager antes de cerrar
                        let win = window_c.clone();
                        glib::timeout_add_local_once(
                            std::time::Duration::from_millis(200),
                            move || {
                                win.close();
                            },
                        );
                    } else {
                        eprintln!("No se pudo acceder al display para copiar.");
                    }
                }
                Err(e) => eprintln!("Error al renderizar: {e}"),
            }
        }
    });
    let do_cancel = {
        let window_c = window.clone();
        Rc::new(move || window_c.close())
    };

    // Undo/Redo
    {
        let f = do_undo.clone();
        btn_undo.connect_clicked(move |_| f());
    }
    {
        let f = do_redo.clone();
        btn_redo.connect_clicked(move |_| f());
    }

    // Save
    {
        let f = do_save.clone();
        btn_save.connect_clicked(move |_| f());
    }

    // Copy
    {
        let f = do_copy.clone();
        btn_copy.connect_clicked(move |_| f());
    }

    // Cancel
    {
        let f = do_cancel.clone();
        btn_cancel.connect_clicked(move |_| f());
    }

    // Atajos de teclado
    {
        let kb_tools: Vec<(Tool, &'static str)> =
            tool_btns.iter().map(|(_, t, l)| (*t, *l)).collect();
        let select_tool_k = select_tool.clone();
        window.add_events(gdk::EventMask::KEY_PRESS_MASK);
        window.connect_key_press_event(move |_, ev| {
            let state_mask = ev.state();
            let ctrl = state_mask.contains(gdk::ModifierType::CONTROL_MASK);
            let shift = state_mask.contains(gdk::ModifierType::SHIFT_MASK);
            let key = ev.keyval();

            // Teclas 1-8: seleccionar herramienta directamente
            if !ctrl {
                let idx = match key {
                    gdk::keys::constants::_1 => Some(0),
                    gdk::keys::constants::_2 => Some(1),
                    gdk::keys::constants::_3 => Some(2),
                    gdk::keys::constants::_4 => Some(3),
                    gdk::keys::constants::_5 => Some(4),
                    gdk::keys::constants::_6 => Some(5),
                    gdk::keys::constants::_7 => Some(6),
                    gdk::keys::constants::_8 => Some(7),
                    gdk::keys::constants::_9 => Some(8),
                    _ => None,
                };
                if let Some(i) = idx {
                    if let Some((t, l)) = kb_tools.get(i) {
                        select_tool_k(*t, l);
                        return glib::Propagation::Stop;
                    }
                }
            }

            if ctrl && !shift {
                match key {
                    gdk::keys::constants::z => {
                        do_undo();
                        return glib::Propagation::Stop;
                    }
                    gdk::keys::constants::s => {
                        do_save();
                        return glib::Propagation::Stop;
                    }
                    gdk::keys::constants::c => {
                        do_copy();
                        return glib::Propagation::Stop;
                    }
                    gdk::keys::constants::y => {
                        do_redo();
                        return glib::Propagation::Stop;
                    }
                    _ => {}
                }
            }
            if ctrl && shift && key == gdk::keys::constants::z {
                do_redo();
                return glib::Propagation::Stop;
            }
            if key == gdk::keys::constants::Escape {
                do_cancel();
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
    }

    window.show_all();
    text_entry.set_visible(false);
    Ok(())
}

fn draw_all(cr: &CairoContext, st: &State) {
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
    draw_all(&cr, st);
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

// ---------- Iconos de herramientas (dibujados con Cairo) ----------

fn icon_color() -> (f64, f64, f64) {
    // Blanco: contrasta bien con las barras de herramientas oscuras
    // (COSMIC/GNOME en tema oscuro). gtk-application-prefer-dark-theme
    // no es fiable en todos los compositores.
    (0.95, 0.95, 0.95)
}

fn icon_button(tool: Tool) -> Button {
    let b = Button::new();
    b.set_image(Some(&gtk::Image::from_pixbuf(Some(&tool_icon(tool)))));
    b.style_context().add_class("tool-btn");
    b
}

fn tool_icon(tool: Tool) -> Pixbuf {
    let size = 32;
    let surface = cairo::ImageSurface::create(cairo::Format::ARgb32, size, size)
        .expect("No se pudo crear la superficie del icono");
    let cr = CairoContext::new(&surface).expect("No se pudo crear el contexto del icono");
    let (r, g, b) = icon_color();
    cr.set_source_rgb(r, g, b);
    cr.set_line_width(2.2);
    cr.set_line_cap(cairo::LineCap::Round);
    cr.set_line_join(cairo::LineJoin::Round);

    match tool {
        Tool::Select => {
            // Cursor de selección
            cr.move_to(9.0, 3.0);
            cr.line_to(24.0, 17.0);
            cr.line_to(19.0, 19.0);
            cr.line_to(23.5, 24.5);
            cr.line_to(21.0, 27.0);
            cr.line_to(16.5, 22.5);
            cr.line_to(11.0, 27.5);
            cr.close_path();
            let _ = cr.fill();
        }
        Tool::Arrow => {
            cr.move_to(6.0, 26.0);
            cr.line_to(26.0, 6.0);
            let _ = cr.stroke();
            cr.move_to(26.0, 6.0);
            cr.line_to(16.5, 8.5);
            cr.move_to(26.0, 6.0);
            cr.line_to(23.5, 16.0);
            let _ = cr.stroke();
        }
        Tool::Rect => {
            cr.rectangle(6.0, 9.0, 20.0, 15.0);
            let _ = cr.stroke();
        }
        Tool::Ellipse => {
            cr.save().ok();
            cr.translate(16.0, 16.0);
            cr.scale(10.0, 7.0);
            cr.arc(0.0, 0.0, 1.0, 0.0, 2.0 * PI);
            cr.restore().ok();
            let _ = cr.stroke();
        }
        Tool::Line => {
            cr.set_line_width(2.6);
            cr.move_to(5.0, 27.0);
            cr.line_to(27.0, 5.0);
            let _ = cr.stroke();
        }
        Tool::Pencil => {
            cr.set_line_width(3.4);
            cr.move_to(9.0, 24.0);
            cr.line_to(22.0, 11.0);
            let _ = cr.stroke();
            // Punta del lápiz
            cr.move_to(23.5, 9.5);
            cr.line_to(27.5, 7.0);
            cr.line_to(24.5, 13.0);
            cr.close_path();
            let _ = cr.fill();
        }
        Tool::Highlight => {
            cr.set_line_width(7.0);
            cr.move_to(7.0, 21.0);
            cr.line_to(25.0, 11.0);
            let _ = cr.stroke();
        }
        Tool::Text => {
            cr.select_font_face("Sans", cairo::FontSlant::Normal, cairo::FontWeight::Bold);
            cr.set_font_size(20.0);
            cr.move_to(6.0, 24.0);
            let _ = cr.show_text("T");
        }
        Tool::Blur => {
            for (bx, by) in [(8.0, 8.0), (18.0, 8.0), (8.0, 18.0), (18.0, 18.0)] {
                cr.rectangle(bx, by, 6.0, 6.0);
            }
            let _ = cr.fill();
        }
    }
    drop(cr);

    surface_to_pixbuf(surface)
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
}

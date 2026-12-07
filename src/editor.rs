use anyhow::{Context, Result};
use cairo::Context as CairoContext;
use gdk::prelude::*;
use gdk_pixbuf::Pixbuf;
use gtk::prelude::*;
use gtk::{
    ApplicationWindow, Button, DrawingArea, Entry, Orientation, Overlay,
};
use std::cell::RefCell;
use std::f64::consts::PI;
use std::path::PathBuf;
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Arrow,
    Rect,
    Ellipse,
    Line,
    Pencil,
    Highlight,
    Text,
    Blur,
}

#[derive(Clone, Debug)]
struct Annotation {
    tool: Tool,
    color: (f64, f64, f64),
    size: f64,
    points: Vec<(f64, f64)>,
    text: String,
}

impl Annotation {
    fn new(tool: Tool, color: (f64, f64, f64), size: f64) -> Self {
        Self {
            tool,
            color,
            size,
            points: Vec::new(),
            text: String::new(),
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
    output_path: PathBuf,
    text_entry: Option<(f64, f64)>,
}

pub fn run_editor(config: EditorConfig) -> Result<Option<PathBuf>> {
    let base = Pixbuf::from_file(&config.input_path)
        .with_context(|| format!("No se pudo abrir la imagen: {}", config.input_path.display()))?;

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
    let win_w = ((base.width() + 48) as i32).clamp(480, (scr_w - 32).max(480));
    let win_h = ((base.height() + 150) as i32).clamp(360, (scr_h - 32).max(360));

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

    // Toolbar
    let toolbar = gtk::Box::new(Orientation::Horizontal, 6);
    toolbar.set_margin_start(8);
    toolbar.set_margin_end(8);
    toolbar.set_margin_top(6);
    toolbar.set_margin_bottom(6);

    let btn_arrow = Button::with_label("Flecha");
    let btn_rect = Button::with_label("Rect");
    let btn_ellipse = Button::with_label("Círculo");
    let btn_line = Button::with_label("Línea");
    let btn_pencil = Button::with_label("Lápiz");
    let btn_highlight = Button::with_label("Marcador");
    let btn_text = Button::with_label("Texto");
    let btn_blur = Button::with_label("Blur");

    for b in [
        &btn_arrow,
        &btn_rect,
        &btn_ellipse,
        &btn_line,
        &btn_pencil,
        &btn_highlight,
        &btn_text,
        &btn_blur,
    ] {
        toolbar.pack_start(b, false, false, 0);
    }

    toolbar.pack_start(&gtk::Separator::new(Orientation::Vertical), false, false, 4);

    // Selector de color completo
    let color_label = gtk::Label::new(Some("Color:"));
    toolbar.pack_start(&color_label, false, false, 0);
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
    toolbar.pack_start(&color_btn, false, false, 0);

    toolbar.pack_start(&gtk::Separator::new(Orientation::Vertical), false, false, 4);

    let size_label = gtk::Label::new(Some("Grosor:"));
    toolbar.pack_start(&size_label, false, false, 0);
    let size_adj = gtk::Adjustment::new(3.0, 1.0, 20.0, 1.0, 2.0, 0.0);
    let size_spin = gtk::SpinButton::new(Some(&size_adj), 1.0, 0);
    let st_size = state.clone();
    size_spin.connect_value_changed(move |s| {
        st_size.borrow_mut().size = s.value();
    });
    toolbar.pack_start(&size_spin, false, false, 0);

    toolbar.pack_start(&gtk::Separator::new(Orientation::Vertical), false, false, 4);

    let btn_undo = Button::with_label("Deshacer");
    let btn_redo = Button::with_label("Rehacer");
    toolbar.pack_start(&btn_undo, false, false, 0);
    toolbar.pack_start(&btn_redo, false, false, 0);

    // Spacer
    let spacer = gtk::Label::new(None);
    toolbar.pack_start(&spacer, true, true, 0);

    let btn_copy = Button::with_label("Copiar");
    let btn_save = Button::with_label("Guardar");
    let btn_cancel = Button::with_label("Cancelar");
    toolbar.pack_start(&btn_copy, false, false, 0);
    toolbar.pack_start(&btn_save, false, false, 0);
    toolbar.pack_start(&btn_cancel, false, false, 0);

    root.pack_start(&toolbar, false, false, 0);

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
        "Herramienta: Flecha | Arrastra para dibujar | Ctrl+Z deshacer · Ctrl+S guardar · Ctrl+C copiar · Esc cerrar",
    ));
    status.set_halign(gtk::Align::Start);
    status.set_margin_start(8);
    status.set_margin_bottom(4);
    root.pack_start(&status, false, false, 0);

    window.add(&root);

    // Tool button wiring: una sola rutina marca la herramienta activa
    let tool_btns: Vec<(Button, Tool, &'static str)> = vec![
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
        Rc::new(move |tool: Tool, label: &'static str| {
            st.borrow_mut().tool = tool;
            te.set_visible(false);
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
            let tool = st.tool;
            let color = st.color;
            let size = st.size;
            let mut ann = Annotation::new(tool, color, size);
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

    // Acciones compartidas entre botones y atajos de teclado
    let do_undo = Rc::new({
        let st = state.clone();
        let da = drawing.clone();
        move || {
            let mut st = st.borrow_mut();
            if let Some(a) = st.annotations.pop() {
                st.redo.push(a);
            }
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
            drop(st);
            da.queue_draw();
        }
    });
    let do_save = Rc::new({
        let st = state.clone();
        let window_c = window.clone();
        let output_c = output.clone();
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
                        println!("Imagen copiada al portapapeles (y guardada en: {})", st.output_path.display());
                        *output_c.borrow_mut() = Some(st.output_path.clone());
                        // Dar tiempo al clipboard manager antes de cerrar
                        let win = window_c.clone();
                        glib::timeout_add_local_once(std::time::Duration::from_millis(200), move || {
                            win.close();
                        });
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
        window.add_events(gdk::EventMask::KEY_PRESS_MASK);
        window.connect_key_press_event(move |_, ev| {
            let state_mask = ev.state();
            let ctrl = state_mask.contains(gdk::ModifierType::CONTROL_MASK);
            let shift = state_mask.contains(gdk::ModifierType::SHIFT_MASK);
            let key = ev.keyval();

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
            if let (Some((x1, y1)), Some((x2, y2))) = (ann.points.get(0), ann.points.get(1)) {
                let x = x1.min(*x2);
                let y = y1.min(*y2);
                let w = (x2 - x1).abs();
                let h = (y2 - y1).abs();
                cr.rectangle(x, y, w, h);
                let _ = cr.stroke();
            }
        }
        Tool::Ellipse => {
            if let (Some((x1, y1)), Some((x2, y2))) = (ann.points.get(0), ann.points.get(1)) {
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
                    let _ = cr.stroke();
                }
            }
        }
        Tool::Line => {
            if let (Some((x1, y1)), Some((x2, y2))) = (ann.points.get(0), ann.points.get(1)) {
                cr.move_to(*x1, *y1);
                cr.line_to(*x2, *y2);
                let _ = cr.stroke();
            }
        }
        Tool::Arrow => {
            if let (Some((x1, y1)), Some((x2, y2))) = (ann.points.get(0), ann.points.get(1)) {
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
            if let Some((x, y)) = ann.points.get(0) {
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
        Tool::Blur => {
            if let (Some((x1, y1)), Some((x2, y2))) = (ann.points.get(0), ann.points.get(1)) {
                draw_pixelate(cr, base, *x1, *y1, *x2, *y2);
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

fn draw_pixelate(cr: &CairoContext, base: &Pixbuf, x1: f64, y1: f64, x2: f64, y2: f64) {
    let x = x1.min(x2).max(0.0) as i32;
    let y = y1.min(y2).max(0.0) as i32;
    let w = ((x2 - x1).abs() as i32).min(base.width() - x);
    let h = ((y2 - y1).abs() as i32).min(base.height() - y);
    if w <= 2 || h <= 2 {
        return;
    }

    let block: i32 = 10;
    let mut by = y;
    while by < y + h {
        let mut bx = x;
        while bx < x + w {
            let bw = block.min(x + w - bx);
            let bh = block.min(y + h - by);
            if let Some(color) = average_color(base, bx, by, bw, bh) {
                cr.set_source_rgb(color.0, color.1, color.2);
                cr.rectangle(bx as f64, by as f64, bw as f64, bh as f64);
                let _ = cr.fill();
            }
            bx += block;
        }
        by += block;
    }
}

fn average_color(base: &Pixbuf, x: i32, y: i32, w: i32, h: i32) -> Option<(f64, f64, f64)> {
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
    Some((
        (r / count) as f64 / 255.0,
        (g / count) as f64 / 255.0,
        (b / count) as f64 / 255.0,
    ))
}

fn render_to_pixbuf(st: &State) -> Result<Pixbuf> {
    let width = st.base.width();
    let height = st.base.height();
    let surface = cairo::ImageSurface::create(cairo::Format::ARgb32, width, height)
        .context("No se pudo crear la superficie de renderizado")?;
    let cr = CairoContext::new(&surface).context("No se pudo crear el contexto de Cairo")?;
    draw_all(&cr, st);
    drop(cr);

    let mut bytes = surface
        .take_data()
        .map_err(|_| anyhow::anyhow!("No se pudo leer los datos renderizados"))?
        .to_vec();

    // Cairo ARgb32 es BGRA en little-endian; Pixbuf espera RGBA.
    for chunk in bytes.chunks_exact_mut(4) {
        let b = chunk[0];
        let r = chunk[2];
        chunk[0] = r;
        chunk[2] = b;
        chunk[3] = 255;
    }

    let pixbuf = Pixbuf::from_mut_slice(
        bytes,
        gdk_pixbuf::Colorspace::Rgb,
        true,
        8,
        width,
        height,
        width * 4,
    );
    Ok(pixbuf)
}

use anyhow::{Context, Result};
use cairo::Context as CairoContext;
use gdk::prelude::*;
use gdk::WindowTypeHint;
use gdk_pixbuf::Pixbuf;
use gtk::prelude::*;
use gtk::{ApplicationWindow, Button, DrawingArea};
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

// Geometría en coordenadas globales del escritorio (unidades lógicas).
#[derive(Clone, Copy, Debug)]
struct Geom {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

impl Geom {
    fn right(&self) -> f64 {
        self.x + self.w
    }
    fn bottom(&self) -> f64 {
        self.y + self.h
    }
}

struct Shared {
    pixbuf: Pixbuf,
    bbox: Geom,              // región del escritorio cubierta por la captura
    scale: (f64, f64),       // píxeles del pixbuf por unidad global
    selection: Option<Geom>, // selección en coordenadas globales
    dragging: bool,
    start: (f64, f64),
}

struct View {
    window: ApplicationWindow,
    geom: Geom, // origen/tamaño de esta vista en coordenadas globales
}

/// Ejecuta el selector sobre una captura ya guardada en `input`.
/// Si el usuario acepta, guarda el recorte en `output` y devuelve true.
/// Si cancela, devuelve false.
pub fn select_region(input: &Path, output: &Path) -> Result<bool> {
    let pixbuf = Pixbuf::from_file(input)
        .with_context(|| format!("No se pudo abrir la captura: {}", input.display()))?;

    let cropped = run_selector_ui(pixbuf)?;
    match cropped {
        Some(pix) => {
            if let Some(parent) = output.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            pix.savev(output, "png", &[]).with_context(|| {
                format!("No se pudo guardar la selección en {}", output.display())
            })?;
            Ok(true)
        }
        None => Ok(false),
    }
}

/// Decide cómo lanzar el selector:
/// - En sesión Wayland con XWayland disponible, re-ejecuta este binario con
///   GDK_BACKEND=x11 para poder crear una ventana que cubra TODOS los monitores
///   (en Wayland nativo el compositor no permite posicionar ventanas).
/// - En cualquier otro caso (X11 nativo, o Wayland sin XWayland), ejecuta el
///   selector en este mismo proceso.
pub fn run_selector(input: &Path, output: &Path) -> Result<bool> {
    let session = std::env::var("XDG_SESSION_TYPE").unwrap_or_default();
    let has_x11 = std::env::var("DISPLAY")
        .map(|d| !d.is_empty())
        .unwrap_or(false);

    if session == "wayland" && has_x11 {
        let exe = std::env::current_exe().context("No se pudo obtener la ruta del ejecutable")?;
        let status = std::process::Command::new(exe)
            .arg("select")
            .arg(input)
            .arg(output)
            .env("GDK_BACKEND", "x11")
            .env("GDK_SCALE", "1")
            .status()
            .context("No se pudo lanzar el selector en modo X11")?;
        Ok(status.success())
    } else {
        select_region(input, output)
    }
}

fn run_selector_ui(pixbuf: Pixbuf) -> Result<Option<Pixbuf>> {
    let app = gtk::Application::builder()
        .application_id("io.github.pingushot.Selector")
        .build();

    let result = Rc::new(RefCell::new(None::<Pixbuf>));
    let result_clone = result.clone();

    app.connect_activate(move |app| {
        if let Err(e) = build_ui(app, pixbuf.clone(), result_clone.clone()) {
            eprintln!("Error al iniciar el selector: {e}");
        }
    });

    let args: Vec<String> = vec![];
    app.run_with_args(&args);

    let out = result.borrow().clone();
    Ok(out)
}

struct MonitorInfo {
    geom: Geom,
    label: String,
    primary: bool,
}

fn monitor_infos() -> Vec<MonitorInfo> {
    let mut infos = Vec::new();
    if let Some(display) = gdk::Display::default() {
        let n = display.n_monitors();
        for i in 0..n {
            if let Some(m) = display.monitor(i) {
                let g = m.geometry();
                let geom = Geom {
                    x: g.x() as f64,
                    y: g.y() as f64,
                    w: g.width() as f64,
                    h: g.height() as f64,
                };
                let mut label = format!("{}×{}", geom.w as i32, geom.h as i32);
                if let Some(model) = m.model().filter(|s| !s.is_empty()) {
                    label = format!("{model} — {label}");
                } else if let Some(mfr) = m.manufacturer().filter(|s| !s.is_empty()) {
                    label = format!("{mfr} — {label}");
                }
                infos.push(MonitorInfo {
                    geom,
                    label,
                    primary: m.is_primary(),
                });
            }
        }
    }
    infos
}

fn union_geom(geoms: &[Geom]) -> Geom {
    let mut x0 = f64::INFINITY;
    let mut y0 = f64::INFINITY;
    let mut x1 = f64::NEG_INFINITY;
    let mut y1 = f64::NEG_INFINITY;
    for g in geoms {
        x0 = x0.min(g.x);
        y0 = y0.min(g.y);
        x1 = x1.max(g.right());
        y1 = y1.max(g.bottom());
    }
    Geom {
        x: x0,
        y: y0,
        w: (x1 - x0).max(1.0),
        h: (y1 - y0).max(1.0),
    }
}

// Decide qué región del escritorio cubre el pixbuf de la captura.
// Los portales a veces devuelven solo el monitor principal y a veces todos.
fn compute_layout(pixbuf: &Pixbuf, geoms: &[Geom]) -> (Geom, (f64, f64)) {
    let pw = pixbuf.width() as f64;
    let ph = pixbuf.height() as f64;

    // Buscar la geometría (monitor individual o unión de todos) cuyas
    // dimensiones coincidan con las del pixbuf.
    let mut candidates: Vec<Geom> = geoms.to_vec();
    if geoms.len() > 1 {
        candidates.push(union_geom(geoms));
    }

    let mut best = union_geom(geoms);
    let mut best_err = f64::INFINITY;
    for g in &candidates {
        let err = ((g.w - pw).abs() + (g.h - ph).abs()) / (pw + ph);
        if err < best_err {
            best_err = err;
            best = *g;
        }
    }

    let scale = (pw / best.w.max(1.0), ph / best.h.max(1.0));
    (best, scale)
}

/// ¿La geometría del monitor está cubierta por la imagen capturada?
fn geom_covered(bbox: &Geom, g: &Geom) -> bool {
    g.x >= bbox.x - 1.0
        && g.y >= bbox.y - 1.0
        && g.right() <= bbox.right() + 1.0
        && g.bottom() <= bbox.bottom() + 1.0
}

fn build_ui(
    app: &gtk::Application,
    pixbuf: Pixbuf,
    result: Rc<RefCell<Option<Pixbuf>>>,
) -> Result<()> {
    let infos = monitor_infos();
    let geoms: Vec<Geom> = infos.iter().map(|i| i.geom).collect();
    let (bbox, scale) = compute_layout(&pixbuf, &geoms);

    // ¿Estamos en X11 (re-ejecutados o sesión X11)? Entonces una sola ventana
    // grande que cubre todo el escritorio virtual.
    // En Wayland nativo (sin XWayland) creamos una ventana fullscreen por monitor.
    let backend_x11 = std::env::var("GDK_BACKEND")
        .map(|b| b.eq_ignore_ascii_case("x11"))
        .unwrap_or(false)
        || std::env::var("XDG_SESSION_TYPE")
            .map(|s| s == "x11")
            .unwrap_or(false);

    // CSS para los botones flotantes del selector
    if let Some(screen) = gdk::Screen::default() {
        let provider = gtk::CssProvider::new();
        let css = "\
.sel-btn { border-radius: 20px; padding: 9px 22px; font-weight: bold; font-size: 15px; }\n\
.sel-accept { background: #2ecc71; color: #ffffff; }\n\
.sel-accept:hover { background: #27ae60; }\n\
.sel-cancel { background: #e74c3c; color: #ffffff; }\n\
.sel-cancel:hover { background: #c0392b; }\n\
.sel-btn:disabled { opacity: 0.45; }\n\
.sel-area { cursor: crosshair; }\n\
.mon-preview { border: 1px solid #888; border-radius: 6px; }\n\
.dim-label { opacity: 0.65; font-size: 12px; }";
        if provider.load_from_data(css.as_bytes()).is_ok() {
            gtk::StyleContext::add_provider_for_screen(
                &screen,
                &provider,
                gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
            );
        }
    }

    // Con varios monitores y backend X11, una única ventana no puede cubrir
    // todas las salidas de forma fiable: primero se pregunta qué monitor usar
    // y luego el overlay se limita a ese monitor.
    if backend_x11 && infos.len() > 1 {
        let infos_rc = Rc::new(infos);
        let geoms_c = geoms.clone();
        let pixbuf_c = pixbuf.clone();
        let pixbuf_prev = pixbuf.clone();
        let result_c = result.clone();
        let app_c = app.clone();
        let on_pick: Rc<dyn Fn(Option<usize>)> = Rc::new(move |chosen| {
            match chosen {
                Some(idx) => create_views(
                    &app_c,
                    pixbuf_c.clone(),
                    bbox,
                    scale,
                    &geoms_c,
                    Some(idx),
                    true,
                    result_c.clone(),
                ),
                None => app_c.quit(),
            }
        });
        show_monitor_chooser(
            app,
            infos_rc,
            Rc::new(bbox),
            scale,
            pixbuf_prev,
            on_pick,
        );
    } else {
        create_views(app, pixbuf, bbox, scale, &geoms, None, backend_x11, result);
    }

    Ok(())
}

/// Recorta del pixbuf de la captura la zona que corresponde a un monitor
/// y la escala a una miniatura para la vista previa del selector.
fn monitor_preview(
    pixbuf: &Pixbuf,
    bbox: &Geom,
    scale: (f64, f64),
    geom: &Geom,
    max_w: i32,
) -> Option<Pixbuf> {
    let pw = pixbuf.width();
    let ph = pixbuf.height();

    let x = ((geom.x - bbox.x) * scale.0).round() as i32;
    let y = ((geom.y - bbox.y) * scale.1).round() as i32;
    let w = (geom.w * scale.0).round() as i32;
    let h = (geom.h * scale.1).round() as i32;

    let cx = x.clamp(0, pw);
    let cy = y.clamp(0, ph);
    let cw = (x + w).clamp(0, pw) - cx;
    let ch = (y + h).clamp(0, ph) - cy;
    if cw <= 0 || ch <= 0 {
        return None;
    }

    let sub = pixbuf.new_subpixbuf(cx, cy, cw, ch);
    if sub.width() <= max_w {
        return Some(sub);
    }
    let nh = (sub.height() as f64 * max_w as f64 / sub.width() as f64).round() as i32;
    Some(
        sub.scale_simple(max_w, nh, gdk_pixbuf::InterpType::Bilinear)
            .unwrap_or(sub),
    )
}

/// Diálogo para elegir el monitor sobre el que seleccionar la región.
/// `on_pick` recibe el índice del monitor elegido, o None si se cancela.
fn show_monitor_chooser(
    app: &gtk::Application,
    infos: Rc<Vec<MonitorInfo>>,
    bbox: Rc<Geom>,
    scale: (f64, f64),
    pixbuf: Pixbuf,
    on_pick: Rc<dyn Fn(Option<usize>)>,
) {
    let window = ApplicationWindow::builder()
        .application(app)
        .title("Pingushot — Selecciona el monitor")
        .modal(true)
        .build();
    window.set_default_size(680, 0);
    if let Some(logo) = crate::logo::logo_scaled(48) {
        window.set_icon(Some(&logo));
    }

    let vbox = gtk::Box::new(gtk::Orientation::Vertical, 10);
    vbox.set_margin_top(18);
    vbox.set_margin_bottom(18);
    vbox.set_margin_start(20);
    vbox.set_margin_end(20);

    let title = gtk::Label::new(Some("¿En qué monitor quieres tomar la captura?"));
    title.set_halign(gtk::Align::Start);
    vbox.pack_start(&title, false, false, 4);

    let picked = Rc::new(std::cell::Cell::new(false));

    for (i, info) in infos.iter().enumerate() {
        let covered = geom_covered(&bbox, &info.geom);
        let mut text = format!("{}  {}", i + 1, info.label);
        if info.primary {
            text.push_str("   ·   Principal");
        }
        if !covered {
            text.push_str("   ·   (la captura no cubre este monitor)");
        }
        // Botón con vista previa del monitor + etiqueta.
        let btn = gtk::Button::new();
        btn.set_halign(gtk::Align::Fill);
        btn.set_sensitive(covered);
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        row.set_margin_top(6);
        row.set_margin_bottom(6);
        row.set_margin_start(6);
        row.set_margin_end(6);

        if let Some(prev) = monitor_preview(&pixbuf, &bbox, scale, &info.geom, 300) {
            let img = gtk::Image::from_pixbuf(Some(&prev));
            img.style_context().add_class("mon-preview");
            row.pack_start(&img, false, false, 0);
        }

        let labels = gtk::Box::new(gtk::Orientation::Vertical, 2);
        labels.set_halign(gtk::Align::Start);
        labels.set_valign(gtk::Align::Center);
        let l1 = gtk::Label::new(Some(&text));
        l1.set_halign(gtk::Align::Start);
        l1.set_xalign(0.0);
        labels.pack_start(&l1, false, false, 0);
        let l2 = gtk::Label::new(Some(&format!(
            "{}×{} px · pulsa {} para elegirlo",
            info.geom.w as i32, info.geom.h as i32, i + 1
        )));
        l2.set_halign(gtk::Align::Start);
        l2.set_xalign(0.0);
        l2.style_context().add_class("dim-label");
        labels.pack_start(&l2, false, false, 0);
        row.pack_start(&labels, true, true, 0);
        btn.add(&row);

        let on_pick_c = on_pick.clone();
        let picked_c = picked.clone();
        let win_c = window.clone();
        btn.connect_clicked(move |_| {
            if !picked_c.replace(true) {
                on_pick_c(Some(i));
                win_c.close();
            }
        });
        vbox.pack_start(&btn, false, false, 2);
    }

    let cancel = gtk::Button::with_label("Cancelar");
    cancel.style_context().add_class("sel-cancel");
    cancel.set_halign(gtk::Align::End);
    {
        let on_pick_c = on_pick.clone();
        let picked_c = picked.clone();
        let win_c = window.clone();
        cancel.connect_clicked(move |_| {
            if !picked_c.replace(true) {
                on_pick_c(None);
                win_c.close();
            }
        });
    }
    vbox.pack_start(&cancel, false, false, 8);

    // Atajos: número de monitor o Esc para cancelar.
    {
        let infos_c = infos.clone();
        let bbox_c = bbox.clone();
        let on_pick_k = on_pick.clone();
        let win_k = window.clone();
        window.add_events(gdk::EventMask::KEY_PRESS_MASK);
        window.connect_key_press_event(move |_, ev| {
            if ev.keyval() == gdk::keys::constants::Escape {
                on_pick_k(None);
                win_k.close();
                return glib::Propagation::Stop;
            }
            // Teclas 1-9 (incluye teclado numérico) eligen monitor.
            if let Some(c) = ev.keyval().to_unicode() {
                if let Some(d) = c.to_digit(10) {
                    if d >= 1 {
                        let i = (d - 1) as usize;
                        if i < infos_c.len() && geom_covered(&bbox_c, &infos_c[i].geom) {
                            on_pick_k(Some(i));
                            win_k.close();
                            return glib::Propagation::Stop;
                        }
                    }
                    return glib::Propagation::Stop;
                }
            }
            glib::Propagation::Proceed
        });
    }

    window.add(&vbox);
    window.show_all();
}

#[allow(clippy::too_many_arguments)]
fn create_views(
    app: &gtk::Application,
    pixbuf: Pixbuf,
    bbox: Geom,
    scale: (f64, f64),
    geoms: &[Geom],
    chosen: Option<usize>,
    backend_x11: bool,
    result: Rc<RefCell<Option<Pixbuf>>>,
) {
    let shared = Rc::new(RefCell::new(Shared {
        pixbuf,
        bbox,
        scale,
        selection: None,
        dragging: false,
        start: (0.0, 0.0),
    }));

    let views: Rc<RefCell<Vec<View>>> = Rc::new(RefCell::new(Vec::new()));

    // En X11 se limita a una ventana sobre el monitor elegido (o el bbox si no
    // hubo elección). En Wayland nativo una ventana fullscreen por monitor,
    // ya que el compositor decide la salida de cada superficie.
    let view_geoms: Vec<Geom> = if backend_x11 {
        match chosen {
            Some(i) => vec![geoms[i]],
            None => vec![bbox],
        }
    } else {
        geoms.to_vec()
    };

    for vg in &view_geoms {
        let window = ApplicationWindow::builder()
            .application(app)
            .title("pingushot")
            .decorated(false)
            .type_hint(WindowTypeHint::Normal)
            .build();
        window.set_keep_above(true);
        window.set_skip_taskbar_hint(true);
        window.set_skip_pager_hint(true);
        window.set_accept_focus(true);
        window.set_resizable(false);
        if let Some(logo) = crate::logo::logo_scaled(64) {
            window.set_icon(Some(&logo));
        }

        let area = DrawingArea::new();
        area.style_context().add_class("sel-area");
        area.set_size_request(vg.w as i32, vg.h as i32);
        area.add_events(
            gdk::EventMask::BUTTON_PRESS_MASK
                | gdk::EventMask::BUTTON_RELEASE_MASK
                | gdk::EventMask::POINTER_MOTION_MASK,
        );

        // Overlay: área de dibujo + botones flotantes de confirmar/cancelar
        let overlay = gtk::Overlay::new();
        overlay.add(&area);

        let accept_btn = selector_button("✓  Confirmar", "sel-accept", false);
        let cancel_btn = selector_button("✕  Cancelar", "sel-cancel", true);
        let btn_box = gtk::Box::new(gtk::Orientation::Horizontal, 14);
        btn_box.set_halign(gtk::Align::Center);
        btn_box.set_valign(gtk::Align::End);
        btn_box.set_margin_bottom(36);
        btn_box.pack_start(&accept_btn, false, false, 0);
        btn_box.pack_start(&cancel_btn, false, false, 0);
        overlay.add_overlay(&btn_box);

        window.add(&overlay);

        let view = View {
            window: window.clone(),
            geom: *vg,
        };
        views.borrow_mut().push(view);

        wire_view(
            &window,
            &area,
            *vg,
            shared.clone(),
            views.clone(),
            result.clone(),
            accept_btn,
            cancel_btn,
        );
    }

    for v in views.borrow().iter() {
        if backend_x11 || view_geoms.len() == 1 {
            // Posición y tamaño explícitos (funciona en X11/XWayland).
            v.window.move_(v.geom.x as i32, v.geom.y as i32);
            v.window.resize(v.geom.w as i32, v.geom.h as i32);
            v.window.show_all();
        } else {
            // Wayland: fullscreen (el compositor decide el monitor).
            v.window.show_all();
            v.window.fullscreen();
        }
    }
}

fn selector_button(label: &str, class: &str, sensitive: bool) -> Button {
    let b = Button::with_label(label);
    b.style_context().add_class("sel-btn");
    b.style_context().add_class(class);
    b.set_sensitive(sensitive);
    b
}

fn sync_accept_btn(shared: &Rc<RefCell<Shared>>, btn: &Button) {
    let ok = shared
        .borrow()
        .selection
        .map(|s| s.w >= 3.0 && s.h >= 3.0)
        .unwrap_or(false);
    btn.set_sensitive(ok);
}

#[allow(clippy::too_many_arguments)]
fn wire_view(
    window: &ApplicationWindow,
    area: &DrawingArea,
    geom: Geom,
    shared: Rc<RefCell<Shared>>,
    views: Rc<RefCell<Vec<View>>>,
    result: Rc<RefCell<Option<Pixbuf>>>,
    accept_btn: Button,
    cancel_btn: Button,
) {
    // ---- Dibujo ----
    {
        let sh = shared.clone();
        let vg = geom;
        area.connect_draw(move |_, cr| {
            let st = sh.borrow();
            draw_view(cr, &st, vg);
            glib::Propagation::Proceed
        });
    }

    // ---- Ratón ----
    {
        let sh = shared.clone();
        let da = area.clone();
        let vg = geom;
        let views_c = views.clone();
        let result_c = result.clone();
        let ab = accept_btn.clone();
        area.connect_button_press_event(move |_, ev| {
            if ev.button() == 3 {
                // Clic derecho: cancelar
                accept_or_cancel(&views_c, &result_c, None);
                return glib::Propagation::Stop;
            }
            if ev.button() != 1 {
                return glib::Propagation::Proceed;
            }
            let (lx, ly) = ev.position();
            let gx = vg.x + lx;
            let gy = vg.y + ly;
            {
                let mut st = sh.borrow_mut();
                st.dragging = true;
                st.start = (gx, gy);
                st.selection = Some(Geom {
                    x: gx,
                    y: gy,
                    w: 0.0,
                    h: 0.0,
                });
            }
            sync_accept_btn(&sh, &ab);
            da.queue_draw();
            glib::Propagation::Proceed
        });
    }
    {
        let sh = shared.clone();
        let da = area.clone();
        let vg = geom;
        let ab = accept_btn.clone();
        area.connect_motion_notify_event(move |_, ev| {
            let mut st = sh.borrow_mut();
            if !st.dragging {
                return glib::Propagation::Proceed;
            }
            let (lx, ly) = ev.position();
            let gx = vg.x + lx;
            let gy = vg.y + ly;
            let (sx0, sy0) = st.start;
            st.selection = Some(Geom {
                x: sx0.min(gx),
                y: sy0.min(gy),
                w: (gx - sx0).abs(),
                h: (gy - sy0).abs(),
            });
            drop(st);
            sync_accept_btn(&sh, &ab);
            da.queue_draw();
            glib::Propagation::Proceed
        });
    }
    {
        let sh = shared.clone();
        let da = area.clone();
        let ab = accept_btn.clone();
        area.connect_button_release_event(move |_, _ev| {
            {
                let mut st = sh.borrow_mut();
                if !st.dragging {
                    return glib::Propagation::Proceed;
                }
                st.dragging = false;
                // Descartar selecciones microscópicas
                if let Some(sel) = st.selection {
                    if sel.w < 3.0 || sel.h < 3.0 {
                        st.selection = None;
                    }
                }
            }
            sync_accept_btn(&sh, &ab);
            da.queue_draw();
            glib::Propagation::Proceed
        });
    }

    // ---- Botones flotantes ----
    {
        let sh = shared.clone();
        let views_c = views.clone();
        let result_c = result.clone();
        accept_btn.connect_clicked(move |_| {
            let pix = {
                let st = sh.borrow();
                st.selection.and_then(|sel| {
                    if sel.w >= 3.0 && sel.h >= 3.0 {
                        crop_selection(&st, sel)
                    } else {
                        None
                    }
                })
            };
            if let Some(p) = pix {
                accept_or_cancel(&views_c, &result_c, Some(p));
            }
        });
    }
    {
        let views_c = views.clone();
        let result_c = result.clone();
        cancel_btn.connect_clicked(move |_| {
            accept_or_cancel(&views_c, &result_c, None);
        });
    }

    // ---- Teclado ----
    {
        let sh = shared.clone();
        let views_c = views.clone();
        let result_c = result.clone();
        window.add_events(gdk::EventMask::KEY_PRESS_MASK);
        window.connect_key_press_event(move |_, ev| {
            let st = sh.borrow();
            match ev.keyval() {
                gdk::keys::constants::Escape => {
                    drop(st);
                    accept_or_cancel(&views_c, &result_c, None);
                    glib::Propagation::Stop
                }
                gdk::keys::constants::Return | gdk::keys::constants::KP_Enter => {
                    if let Some(sel) = st.selection {
                        let pix = crop_selection(&st, sel);
                        drop(st);
                        accept_or_cancel(&views_c, &result_c, pix);
                        glib::Propagation::Stop
                    } else {
                        glib::Propagation::Proceed
                    }
                }
                _ => glib::Propagation::Proceed,
            }
        });
    }
}

fn draw_view(cr: &CairoContext, st: &Shared, vg: Geom) {
    let pix = &st.pixbuf;
    let (sx, sy) = st.scale;
    let bbox = st.bbox;

    // 1) Dibujar la captura completa, desplazada para que la región de este
    //    monitor quede alineada con la ventana.
    cr.save().ok();
    cr.translate(-(vg.x - bbox.x), -(vg.y - bbox.y));
    cr.scale(1.0 / sx, 1.0 / sy);
    cr.set_source_pixbuf(pix, 0.0, 0.0);
    let _ = cr.paint();
    cr.restore().ok();

    // 2) Oscurecer todo menos la selección (4 rectángulos alrededor).
    let dim = |cr: &CairoContext, x: f64, y: f64, w: f64, h: f64| {
        if w > 0.0 && h > 0.0 {
            cr.rectangle(x, y, w, h);
        }
    };

    cr.save().ok();
    cr.set_source_rgba(0.0, 0.0, 0.0, 0.55);

    let (sx0, sy0, sx1, sy1) = match st.selection {
        Some(sel) => {
            // Selección en coordenadas locales de esta vista, recortada a la vista.
            let lx0 = (sel.x - vg.x).max(0.0);
            let ly0 = (sel.y - vg.y).max(0.0);
            let lx1 = (sel.right() - vg.x).min(vg.w);
            let ly1 = (sel.bottom() - vg.y).min(vg.h);
            (lx0, ly0, lx1, ly1)
        }
        None => (0.0, 0.0, 0.0, 0.0),
    };

    // Área oscurecida = vista completa menos el rectángulo de selección.
    dim(cr, 0.0, 0.0, vg.w, sy0);
    dim(cr, 0.0, sy1, vg.w, vg.h - sy1);
    dim(cr, 0.0, sy0, sx0, sy1 - sy0);
    dim(cr, sx1, sy0, vg.w - sx1, sy1 - sy0);
    let _ = cr.fill();
    cr.restore().ok();

    // 3) Borde y etiqueta de la selección.
    if let Some(sel) = st.selection {
        if sel.w >= 3.0 && sel.h >= 3.0 {
            let lx = (sel.x - vg.x).max(0.0);
            let ly = (sel.y - vg.y).max(0.0);
            let lw = (sel.right() - vg.x).min(vg.w) - lx;
            let lh = (sel.bottom() - vg.y).min(vg.h) - ly;
            if lw > 1.0 && lh > 1.0 {
                cr.save().ok();
                cr.set_source_rgb(1.0, 1.0, 1.0);
                cr.set_line_width(2.0);
                cr.rectangle(lx, ly, lw, lh);
                let _ = cr.stroke();

                let label = format!("{} × {}", sel.w.round() as i32, sel.h.round() as i32);
                cr.select_font_face("Sans", cairo::FontSlant::Normal, cairo::FontWeight::Bold);
                cr.set_font_size(14.0);
                let tw = cr.text_extents(&label).map(|t| t.width()).unwrap_or(0.0);
                let bx = (lx + 6.0).min(vg.w - tw - 12.0).max(4.0);
                let by = (ly - 8.0).max(18.0);
                cr.set_source_rgba(0.0, 0.0, 0.0, 0.7);
                cr.rectangle(bx - 4.0, by - 14.0, tw + 8.0, 20.0);
                let _ = cr.fill();
                cr.set_source_rgb(1.0, 1.0, 1.0);
                cr.move_to(bx, by);
                let _ = cr.show_text(&label);
                cr.restore().ok();
            }
        }
    }

    // 4) Ayuda en la esquina inferior.
    cr.save().ok();
    cr.select_font_face("Sans", cairo::FontSlant::Normal, cairo::FontWeight::Normal);
    cr.set_font_size(13.0);
    cr.set_source_rgba(1.0, 1.0, 1.0, 0.75);
    let hint = "Arrastra para seleccionar · Enter: aceptar · Esc / clic derecho: cancelar";
    let tw = cr.text_extents(hint).map(|t| t.width()).unwrap_or(0.0);
    cr.move_to((vg.w - tw - 16.0).max(8.0), vg.h - 14.0);
    let _ = cr.show_text(hint);
    cr.restore().ok();
}

fn crop_selection(st: &Shared, sel: Geom) -> Option<Pixbuf> {
    let (sx, sy) = st.scale;
    let bbox = st.bbox;
    let pw = st.pixbuf.width();
    let ph = st.pixbuf.height();

    let x0 = ((sel.x - bbox.x) * sx).round() as i32;
    let y0 = ((sel.y - bbox.y) * sy).round() as i32;
    let x1 = ((sel.right() - bbox.x) * sx).round() as i32;
    let y1 = ((sel.bottom() - bbox.y) * sy).round() as i32;

    let cx = x0.clamp(0, pw);
    let cy = y0.clamp(0, ph);
    let cw = (x1.clamp(0, pw) - cx).max(0);
    let ch = (y1.clamp(0, ph) - cy).max(0);
    if cw <= 0 || ch <= 0 {
        return None;
    }
    Some(st.pixbuf.new_subpixbuf(cx, cy, cw, ch))
}

fn accept_or_cancel(
    views: &Rc<RefCell<Vec<View>>>,
    result: &Rc<RefCell<Option<Pixbuf>>>,
    pix: Option<Pixbuf>,
) {
    if let Some(p) = pix {
        *result.borrow_mut() = Some(p);
    }
    for v in views.borrow().iter() {
        v.window.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn geom(x: f64, y: f64, w: f64, h: f64) -> Geom {
        Geom { x, y, w, h }
    }

    #[test]
    fn union_geom_single() {
        let u = union_geom(&[geom(0.0, 0.0, 1920.0, 1080.0)]);
        assert_eq!((u.x, u.y, u.w, u.h), (0.0, 0.0, 1920.0, 1080.0));
    }

    #[test]
    fn union_geom_dos_monitores() {
        // Monitor principal + secundario a la derecha
        let u = union_geom(&[
            geom(0.0, 0.0, 1920.0, 1080.0),
            geom(1920.0, 0.0, 2560.0, 1440.0),
        ]);
        assert_eq!(u.x, 0.0);
        assert_eq!(u.y, 0.0);
        assert_eq!(u.w, 4480.0);
        assert_eq!(u.h, 1440.0);
    }

    #[test]
    fn union_geom_offset_negativo() {
        // Monitores con origen negativo (arriba/izquierda del principal)
        let u = union_geom(&[
            geom(-1920.0, -200.0, 1920.0, 1080.0),
            geom(0.0, 0.0, 1920.0, 1080.0),
        ]);
        assert_eq!(u.x, -1920.0);
        assert_eq!(u.y, -200.0);
        assert_eq!(u.w, 3840.0);
        assert_eq!(u.h, 1280.0);
    }

    #[test]
    fn compute_layout_pixbuf_que_cubre_todo() {
        // Captura que cubre los dos monitores (unión)
        let pix = Pixbuf::new(gdk_pixbuf::Colorspace::Rgb, false, 8, 4480, 1440).unwrap();
        let geoms = vec![
            geom(0.0, 0.0, 1920.0, 1080.0),
            geom(1920.0, 0.0, 2560.0, 1440.0),
        ];
        let (bbox, scale) = compute_layout(&pix, &geoms);
        // Debe elegir la unión, no un monitor individual
        assert_eq!(bbox.w, 4480.0);
        assert!((scale.0 - 1.0).abs() < 0.01);
        assert!((scale.1 - 1.0).abs() < 0.01);
    }

    #[test]
    fn compute_layout_pixbuf_un_solo_monitor() {
        // Captura que solo cubre el monitor principal
        let pix = Pixbuf::new(gdk_pixbuf::Colorspace::Rgb, false, 8, 1920, 1080).unwrap();
        let geoms = vec![
            geom(0.0, 0.0, 1920.0, 1080.0),
            geom(1920.0, 0.0, 2560.0, 1440.0),
        ];
        let (bbox, scale) = compute_layout(&pix, &geoms);
        assert_eq!(bbox.w, 1920.0);
        assert_eq!(bbox.h, 1080.0);
        assert!((scale.0 - 1.0).abs() < 0.01);
    }

    #[test]
    fn crop_selection_coordenadas() {
        // Pixbuf 100x100 que representa un monitor en (0,0); escala 1:1
        let pix = Pixbuf::new(gdk_pixbuf::Colorspace::Rgb, false, 8, 100, 100).unwrap();
        let st = Shared {
            pixbuf: pix,
            bbox: geom(0.0, 0.0, 100.0, 100.0),
            scale: (1.0, 1.0),
            selection: None,
            dragging: false,
            start: (0.0, 0.0),
        };
        let cropped = crop_selection(&st, geom(10.0, 20.0, 30.0, 40.0)).unwrap();
        assert_eq!(cropped.width(), 30);
        assert_eq!(cropped.height(), 40);
    }

    #[test]
    fn crop_selection_fuera_de_rango() {
        let pix = Pixbuf::new(gdk_pixbuf::Colorspace::Rgb, false, 8, 100, 100).unwrap();
        let st = Shared {
            pixbuf: pix,
            bbox: geom(0.0, 0.0, 100.0, 100.0),
            scale: (1.0, 1.0),
            selection: None,
            dragging: false,
            start: (0.0, 0.0),
        };
        // Selección completamente fuera del pixbuf
        assert!(crop_selection(&st, geom(200.0, 200.0, 50.0, 50.0)).is_none());
        // Selección parcialmente fuera: se recorta a los límites
        let c = crop_selection(&st, geom(90.0, 90.0, 50.0, 50.0)).unwrap();
        assert_eq!(c.width(), 10);
        assert_eq!(c.height(), 10);
    }

    #[test]
    fn geom_covered_completo() {
        // Captura que cubre los dos monitores
        let bbox = geom(0.0, 0.0, 3840.0, 1080.0);
        assert!(geom_covered(&bbox, &geom(0.0, 0.0, 1920.0, 1080.0)));
        assert!(geom_covered(&bbox, &geom(1920.0, 0.0, 1920.0, 1080.0)));
    }

    #[test]
    fn geom_covered_parcial() {
        // Captura que solo cubre el monitor principal: el segundo queda fuera
        let bbox = geom(0.0, 0.0, 1920.0, 1080.0);
        assert!(geom_covered(&bbox, &geom(0.0, 0.0, 1920.0, 1080.0)));
        assert!(!geom_covered(&bbox, &geom(1920.0, 0.0, 1920.0, 1080.0)));
    }
}

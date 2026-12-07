//! Iconos vectoriales de la interfaz.
//!
//! Cada icono se dibuja en el momento del repintado con el color de primer
//! plano del tema, de modo que se adapta solos a temas claros y oscuros, al
//! estado del botón que lo contiene (hover, activo, seleccionado) y a
//! pantallas de alta densidad, sin depender de temas de iconos externos.

use atk::prelude::AtkObjectExt;
use cairo::Context as CairoContext;
use gtk::prelude::*;
use gtk::DrawingArea;
use std::f64::consts::PI;

/// Retícula (en unidades) sobre la que están diseñados los iconos.
const GRID: f64 = 24.0;

/// Dibuja un icono sobre la retícula. Recibe el color de primer plano actual
/// para poder aplicarle transparencias.
pub type Painter = fn(&CairoContext, &gdk::RGBA);

/// Iconos de la interfaz.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    /// Puntero de selección.
    Select,
    /// Flecha de anotación.
    Arrow,
    Rect,
    Ellipse,
    Line,
    Pencil,
    /// Marcador (resaltador).
    Marker,
    Text,
    /// Pixelado (desenfoque).
    Pixelate,
    Undo,
    Redo,
    Copy,
    Save,
    Cancel,
}

impl Icon {
    /// Pintor correspondiente al icono.
    pub fn painter(self) -> Painter {
        match self {
            Icon::Select => p_select,
            Icon::Arrow => p_arrow,
            Icon::Rect => p_rect,
            Icon::Ellipse => p_ellipse,
            Icon::Line => p_line,
            Icon::Pencil => p_pencil,
            Icon::Marker => p_marker,
            Icon::Text => p_text,
            Icon::Pixelate => p_pixelate,
            Icon::Undo => p_undo,
            Icon::Redo => p_redo,
            Icon::Copy => p_copy,
            Icon::Save => p_save,
            Icon::Cancel => p_cancel,
        }
    }
}

/// Crea un icono de `size`×`size` px lógicos que sigue el color del tema.
///
/// El color se consulta en cada repintado, así que el icono reacciona a
/// cambios de tema y al estado (hover, activo, seleccionado) del botón padre.
pub fn icon_widget(icon: Icon, size: i32) -> DrawingArea {
    let area = DrawingArea::new();
    area.set_size_request(size, size);
    area.set_halign(gtk::Align::Center);
    area.set_valign(gtk::Align::Center);
    let paint = icon.painter();

    area.connect_draw(move |widget, cr| {
        let context = widget.style_context();
        let color = context.color(widget.state_flags());
        let width = f64::from(widget.allocated_width());
        let height = f64::from(widget.allocated_height());
        let side = width.min(height);

        let _ = cr.save();
        cr.translate((width - side) / 2.0, (height - side) / 2.0);
        let scale = side / GRID;
        cr.scale(scale, scale);
        // A tamaños pequeños el trazo se refuerza para que no se afine.
        cr.set_line_width(if scale < 0.8 { 2.5 } else { 2.0 });
        cr.set_line_cap(cairo::LineCap::Round);
        cr.set_line_join(cairo::LineJoin::Round);
        paint(cr, &color);
        let _ = cr.restore();

        glib::Propagation::Proceed
    });

    // El icono es decorativo: el nombre accesible lo aporta el botón padre.
    if let Some(accessible) = area.accessible() {
        accessible.set_role(atk::Role::Icon);
    }
    area
}

// ---------- Ayudas de dibujo ----------

fn source(cr: &CairoContext, color: &gdk::RGBA) {
    cr.set_source_rgba(color.red(), color.green(), color.blue(), color.alpha());
}

/// Mismo color con otra opacidad (relativa a la actual).
fn translucent(color: &gdk::RGBA, alpha: f64) -> gdk::RGBA {
    gdk::RGBA::new(
        color.red(),
        color.green(),
        color.blue(),
        color.alpha() * alpha,
    )
}

fn stroke(cr: &CairoContext, color: &gdk::RGBA) {
    source(cr, color);
    let _ = cr.stroke();
}

fn line(cr: &CairoContext, color: &gdk::RGBA, x1: f64, y1: f64, x2: f64, y2: f64) {
    cr.move_to(x1, y1);
    cr.line_to(x2, y2);
    stroke(cr, color);
}

/// Rectángulo de esquinas redondeadas (deja el trazado listo para pintar).
fn round_rect(cr: &CairoContext, x: f64, y: f64, w: f64, h: f64, r: f64) {
    cr.arc(x + w - r, y + r, r, -PI / 2.0, 0.0);
    cr.arc(x + w - r, y + h - r, r, 0.0, PI / 2.0);
    cr.arc(x + r, y + h - r, r, PI / 2.0, PI);
    cr.arc(x + r, y + r, r, PI, 3.0 * PI / 2.0);
    cr.close_path();
}

// ---------- Iconos ----------

fn p_select(cr: &CairoContext, color: &gdk::RGBA) {
    // Puntero de flecha, con un relleno suave para darle cuerpo.
    cr.move_to(6.0, 3.5);
    cr.line_to(6.0, 17.8);
    cr.line_to(9.9, 14.3);
    cr.line_to(12.5, 20.2);
    cr.line_to(15.1, 19.1);
    cr.line_to(12.5, 13.4);
    cr.line_to(17.5, 13.1);
    cr.close_path();
    source(cr, &translucent(color, 0.2));
    let _ = cr.fill_preserve();
    stroke(cr, color);
}

fn p_arrow(cr: &CairoContext, color: &gdk::RGBA) {
    line(cr, color, 4.5, 19.5, 18.0, 6.0);
    // Punta sólida, simétrica respecto al eje de la flecha.
    cr.move_to(20.0, 4.0);
    cr.line_to(16.5, 13.5);
    cr.line_to(10.5, 7.5);
    cr.close_path();
    source(cr, color);
    let _ = cr.fill();
}

fn p_rect(cr: &CairoContext, color: &gdk::RGBA) {
    round_rect(cr, 4.0, 5.5, 16.0, 13.0, 2.0);
    stroke(cr, color);
}

fn p_ellipse(cr: &CairoContext, color: &gdk::RGBA) {
    cr.save().ok();
    cr.translate(12.0, 12.0);
    cr.scale(8.0, 6.5);
    cr.arc(0.0, 0.0, 1.0, 0.0, 2.0 * PI);
    cr.restore().ok();
    stroke(cr, color);
}

fn p_line(cr: &CairoContext, color: &gdk::RGBA) {
    line(cr, color, 5.0, 19.0, 19.0, 5.0);
}

fn p_pencil(cr: &CairoContext, color: &gdk::RGBA) {
    // Cuerpo con cabeza redondeada y punta afilada hacia abajo-izquierda.
    cr.move_to(16.8, 3.6);
    cr.curve_to(18.6, 1.8, 22.2, 5.4, 20.4, 7.2);
    cr.line_to(7.6, 20.0);
    cr.line_to(3.2, 20.8);
    cr.line_to(4.0, 16.4);
    cr.close_path();
    stroke(cr, color);
    // Separación entre la mina y la madera.
    line(cr, color, 14.6, 5.8, 18.2, 9.4);
}

fn p_marker(cr: &CairoContext, color: &gdk::RGBA) {
    // Franja resaltada bajo el rotulador.
    cr.set_line_width(5.0);
    line(cr, &translucent(color, 0.4), 4.5, 19.5, 19.5, 19.5);
    cr.set_line_width(2.0);

    // Rotulador inclinado 45°.
    cr.save().ok();
    cr.translate(13.5, 9.0);
    cr.rotate(PI / 4.0);
    cr.move_to(-3.25, -5.25);
    cr.arc(0.0, -5.25, 3.25, PI, 2.0 * PI); // extremo redondeado
    cr.line_to(3.25, 3.25);
    cr.line_to(-3.25, 3.25);
    cr.close_path();
    stroke(cr, color);
    // Punta biselada.
    cr.move_to(-3.25, 3.25);
    cr.line_to(3.25, 3.25);
    cr.line_to(1.6, 7.0);
    cr.line_to(-1.6, 7.0);
    cr.close_path();
    stroke(cr, color);
    cr.restore().ok();
}

fn p_text(cr: &CairoContext, color: &gdk::RGBA) {
    // "T" tipográfica con remates.
    cr.move_to(4.0, 7.5);
    cr.line_to(4.0, 4.5);
    cr.line_to(20.0, 4.5);
    cr.line_to(20.0, 7.5);
    stroke(cr, color);
    line(cr, color, 12.0, 4.5, 12.0, 19.5);
    line(cr, color, 8.5, 19.5, 15.5, 19.5);
}

fn p_pixelate(cr: &CairoContext, color: &gdk::RGBA) {
    // Mosaico de píxeles con opacidad decreciente.
    for (x, y, alpha) in [
        (4.0, 4.0, 1.0),
        (13.0, 4.0, 0.62),
        (4.0, 13.0, 0.62),
        (13.0, 13.0, 0.26),
    ] {
        source(cr, &translucent(color, alpha));
        cr.rectangle(x, y, 7.0, 7.0);
        let _ = cr.fill();
    }
}

/// Flecha curva que gira en sentido antihorario, con la punta a la izquierda.
fn p_undo(cr: &CairoContext, color: &gdk::RGBA) {
    cr.arc_negative(12.5, 12.5, 7.5, 0.6, PI);
    stroke(cr, color);
    cr.move_to(5.0, 7.5);
    cr.line_to(5.0, 12.5);
    cr.line_to(10.0, 12.5);
    stroke(cr, color);
}

fn p_redo(cr: &CairoContext, color: &gdk::RGBA) {
    // Imagen especular de «deshacer».
    cr.save().ok();
    cr.translate(GRID, 0.0);
    cr.scale(-1.0, 1.0);
    p_undo(cr, color);
    cr.restore().ok();
}

fn p_copy(cr: &CairoContext, color: &gdk::RGBA) {
    // Hoja trasera y hoja delantera, abierta donde se cruzan.
    round_rect(cr, 9.5, 9.5, 11.0, 11.0, 2.0);
    stroke(cr, color);
    cr.move_to(4.5, 6.5);
    cr.arc(6.5, 6.5, 2.0, PI, 1.5 * PI);
    cr.line_to(12.5, 4.5);
    cr.arc(12.5, 6.5, 2.0, 1.5 * PI, 2.0 * PI);
    cr.line_to(14.5, 7.3);
    cr.move_to(7.3, 14.5);
    cr.line_to(6.5, 14.5);
    cr.arc(6.5, 12.5, 2.0, 0.5 * PI, PI);
    cr.line_to(4.5, 6.5);
    stroke(cr, color);
}

fn p_save(cr: &CairoContext, color: &gdk::RGBA) {
    // Disquete.
    cr.move_to(19.0, 21.0);
    cr.line_to(5.0, 21.0);
    cr.arc(5.0, 19.0, 2.0, 0.5 * PI, PI);
    cr.line_to(3.0, 5.0);
    cr.arc(5.0, 5.0, 2.0, PI, 1.5 * PI);
    cr.line_to(16.0, 3.0);
    cr.line_to(21.0, 8.0);
    cr.line_to(21.0, 19.0);
    cr.arc(19.0, 19.0, 2.0, 0.0, 0.5 * PI);
    cr.close_path();
    stroke(cr, color);
    // Etiqueta inferior.
    cr.move_to(17.0, 21.0);
    cr.line_to(17.0, 13.0);
    cr.line_to(7.0, 13.0);
    cr.line_to(7.0, 21.0);
    stroke(cr, color);
    // Persiana superior.
    cr.move_to(7.0, 3.0);
    cr.line_to(7.0, 8.0);
    cr.line_to(15.0, 8.0);
    stroke(cr, color);
}

fn p_cancel(cr: &CairoContext, color: &gdk::RGBA) {
    line(cr, color, 6.0, 6.0, 18.0, 18.0);
    line(cr, color, 18.0, 6.0, 6.0, 18.0);
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Icon; 14] = [
        Icon::Select,
        Icon::Arrow,
        Icon::Rect,
        Icon::Ellipse,
        Icon::Line,
        Icon::Pencil,
        Icon::Marker,
        Icon::Text,
        Icon::Pixelate,
        Icon::Undo,
        Icon::Redo,
        Icon::Copy,
        Icon::Save,
        Icon::Cancel,
    ];

    #[test]
    fn todo_icono_tiene_pintor() {
        for icon in ALL {
            let painted = std::panic::catch_unwind(|| {
                // Sin display: cairo puro basta para comprobar que el trazado
                // no entra en pánico ni deja el contexto en error.
                let surface = cairo::ImageSurface::create(cairo::Format::ARgb32, 24, 24).unwrap();
                let cr = CairoContext::new(&surface).unwrap();
                (icon.painter())(&cr, &gdk::RGBA::new(0.0, 0.0, 0.0, 1.0));
                cr
            });
            let cr = painted.expect("el icono no debe entrar en pánico");
            assert!(cr.status().is_ok(), "{icon:?} deja el contexto en error");
        }
    }

    #[test]
    fn iconos_quedan_dentro_de_la_reticula() {
        let color = gdk::RGBA::new(0.0, 0.0, 0.0, 1.0);
        for icon in ALL {
            let mut surface = cairo::ImageSurface::create(cairo::Format::A8, 48, 48).unwrap();
            let (w, h, stride) = (
                surface.width() as usize,
                surface.height() as usize,
                surface.stride() as usize,
            );
            {
                let cr = CairoContext::new(&surface).unwrap();
                // 2 px por unidad y sin margen: lo que salga de la retícula se recorta.
                cr.scale(2.0, 2.0);
                cr.set_line_cap(cairo::LineCap::Round);
                cr.set_line_join(cairo::LineJoin::Round);
                cr.set_line_width(2.0);
                (icon.painter())(&cr, &color);
            }
            let data = surface.data().unwrap();
            let column_has_ink = |column: usize| (0..h).any(|y| data[y * stride + column] > 0);
            let row_has_ink =
                |row: usize| data[row * stride..row * stride + w].iter().any(|&a| a > 0);
            // Debe quedar un margen de al menos una unidad por lado.
            assert!(
                !column_has_ink(0) && !column_has_ink(1),
                "{icon:?} roza el borde izquierdo"
            );
            assert!(
                !column_has_ink(w - 1) && !column_has_ink(w - 2),
                "{icon:?} roza el borde derecho"
            );
            assert!(
                !row_has_ink(0) && !row_has_ink(1),
                "{icon:?} roza el borde superior"
            );
            assert!(
                !row_has_ink(h - 1) && !row_has_ink(h - 2),
                "{icon:?} roza el borde inferior"
            );
            assert!(data.iter().any(|&a| a > 0), "{icon:?} no dibuja nada");
        }
    }
}

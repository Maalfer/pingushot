//! Diálogo "Acerca de Pingushot" compartido por las bandejas de todas las
//! plataformas (ksni en Linux, nativa en macOS/Windows).
//!
//! Ventana propia con CSS en vez de GtkAboutDialog: control exacto del
//! tamaño del logo (nítido, sin reescalados) y del diseño.

use anyhow::{Context, Result};
use gtk::prelude::*;
use gtk::{Align, Button, Image, Justification, Label, LinkButton, Orientation, Window};
use std::cell::Cell;

const ABOUT_CSS: &str = "\
.about-logo-box { border-radius: 28px; padding: 20px; background: alpha(@theme_fg_color, 0.06); } \
.about-name { font-size: 26px; font-weight: bold; } \
.about-version { background: alpha(@theme_selected_bg_color, 0.20); border-radius: 14px; \
  padding: 4px 14px; font-weight: bold; } \
.about-desc { color: alpha(@theme_fg_color, 0.78); } \
.about-dim { color: alpha(@theme_fg_color, 0.55); font-size: 12px; } \
";

thread_local! {
    /// El proveedor de estilos se instala una sola vez por hilo.
    static CSS_INSTALLED: Cell<bool> = const { Cell::new(false) };
}

fn install_css() -> Result<()> {
    if CSS_INSTALLED.with(Cell::get) {
        return Ok(());
    }
    let screen = gdk::Screen::default().context("No hay pantalla para los estilos")?;
    let provider = gtk::CssProvider::new();
    provider.load_from_data(ABOUT_CSS.as_bytes())?;
    gtk::StyleContext::add_provider_for_screen(
        &screen,
        &provider,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
    CSS_INSTALLED.with(|c| c.set(true));
    Ok(())
}

pub fn show_about() -> Result<()> {
    // Idempotente: la bandeja ya habrá inicializado GTK; el subcomando
    // `acerca-de` llega aquí sin inicializar.
    gtk::init().context("No se pudo iniciar GTK")?;
    install_css()?;

    let app = gtk::Application::builder()
        .application_id("io.github.pingushot.About")
        .build();

    app.connect_activate(|app| {
        let win = Window::new(gtk::WindowType::Toplevel);
        win.set_application(Some(app));
        win.set_title("Acerca de Pingushot");
        win.set_resizable(false);
        win.set_default_size(420, -1);

        let root = gtk::Box::new(Orientation::Vertical, 12);
        root.set_margin_top(30);
        root.set_margin_bottom(26);
        root.set_margin_start(30);
        root.set_margin_end(30);
        root.set_valign(Align::Center);
        win.add(&root);

        // Logo nítido: pixbuf a 128 px mostrado a 128 px, sin reescalados.
        let logo_box = gtk::Box::new(Orientation::Vertical, 0);
        logo_box.style_context().add_class("about-logo-box");
        if let Some(logo) = crate::logo::logo_scaled(128) {
            let img = Image::from_pixbuf(Some(&logo));
            img.set_pixel_size(128);
            img.set_halign(Align::Center);
            logo_box.add(&img);
        }
        logo_box.set_halign(Align::Center);
        root.add(&logo_box);

        let name = Label::new(Some("Pingushot"));
        name.style_context().add_class("about-name");
        root.add(&name);

        let version = Label::new(Some(&format!("v{}", env!("CARGO_PKG_VERSION"))));
        version.style_context().add_class("about-version");
        version.set_halign(Align::Center);
        root.add(&version);

        let desc = Label::new(Some(
            "Capturador de pantalla estilo Flameshot:\ncaptura una región o toda la pantalla, anótala\n\
             con flechas, formas, texto y desenfoque,\ny cópiala o guárdala al instante.",
        ));
        desc.style_context().add_class("about-desc");
        desc.set_justify(Justification::Center);
        desc.set_halign(Align::Center);
        root.add(&desc);

        let tech = Label::new(Some("Desarrollado con Rust y GTK3 · Inspirado en Flameshot"));
        tech.style_context().add_class("about-dim");
        tech.set_halign(Align::Center);
        root.add(&tech);

        let link = LinkButton::with_label(
            "https://es.linkedin.com/in/maalfer1",
            "LinkedIn — Mario Álvarez",
        );
        link.set_halign(Align::Center);
        root.add(&link);

        let copyright = Label::new(Some("© 2026 Mario Álvarez — GPL-3.0-or-later"));
        copyright.style_context().add_class("about-dim");
        copyright.set_halign(Align::Center);
        root.add(&copyright);

        let close = Button::with_label("Cerrar");
        close.style_context().add_class("suggested-action");
        close.set_halign(Align::Center);
        let app_close = app.clone();
        close.connect_clicked(move |_| app_close.quit());
        root.add(&close);

        // Cerrar por la decoración de la ventana también sale del diálogo.
        let app_destroy = app.clone();
        win.connect_destroy(move |_| app_destroy.quit());
        win.show_all();
    });

    let args: Vec<String> = vec![];
    app.run_with_args(&args);
    Ok(())
}

use gdk_pixbuf::prelude::*;
use gdk_pixbuf::Pixbuf;
use std::cell::RefCell;
use std::collections::HashMap;

const LOGO_PNG: &[u8] = include_bytes!("../assets/logo.png");

// El PNG pesa ~740 KB: se decodifica una sola vez por hilo y las
// versiones escaladas se reutilizan (Pixbuf no es Sync).
thread_local! {
    static LOGO: RefCell<Option<Pixbuf>> = const { RefCell::new(None) };
    static SCALED: RefCell<HashMap<i32, Pixbuf>> = RefCell::new(HashMap::new());
}

/// Logo oficial de Pingushot, decodificado del PNG embebido.
pub fn load_logo() -> Option<Pixbuf> {
    LOGO.with(|slot| {
        let mut guard = slot.borrow_mut();
        if guard.is_none() {
            let loader = gdk_pixbuf::PixbufLoader::new();
            if loader.write(LOGO_PNG).is_ok() && loader.close().is_ok() {
                *guard = loader.pixbuf();
            }
        }
        guard.clone()
    })
}

/// Logo escalado a `size`×`size` píxeles.
pub fn logo_scaled(size: i32) -> Option<Pixbuf> {
    if let Some(pb) = SCALED.with(|m| m.borrow().get(&size).cloned()) {
        return Some(pb);
    }
    let pb = load_logo()?;
    let scaled = if pb.width() == size && pb.height() == size {
        pb
    } else {
        pb.scale_simple(size, size, gdk_pixbuf::InterpType::Bilinear)
            .unwrap_or(pb)
    };
    SCALED.with(|m| m.borrow_mut().insert(size, scaled.clone()));
    Some(scaled)
}

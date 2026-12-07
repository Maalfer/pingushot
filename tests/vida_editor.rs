//! Test de regresión del ciclo de vida del editor.
//!
//! Regresión que cubre: el caller descartaba el `Rc<Editor>` que devuelve
//! `build_editor` y, como todos los callbacks solo guardan referencias
//! débiles, el editor moría nada más construirse y la ventana quedaba
//! «zombi» (lienzo en blanco, botones sin efecto). Ahora `build_editor` ancla
//! el editor a la ventana y este test lo verifica de extremo a extremo.
//!
//! GTK exige el hilo principal y libtest corre las pruebas en hilos
//! secundarios (también con `--test-threads=1`), así que el escenario real
//! vive en el subcomando interno `vida-editor` del propio binario, que corre
//! en el hilo `main`. Este test lo invoca y comprueba el resultado:
//! - `VIDA_EDITOR_OK`:   el editor sobrevivió al descarte del `Rc` y se
//!   liberó al destruirse la ventana.
//! - `VIDA_EDITOR_SKIP`: sin pantalla disponible (p. ej. CI sin X/Wayland);
//!   se omite sin fallar.

use std::process::Command;

#[test]
fn la_ventana_mantiene_vivo_al_editor() {
    let salida = Command::new(env!("CARGO_BIN_EXE_pingushot"))
        .arg("vida-editor")
        .output()
        .expect("ejecutar pingushot vida-editor");
    let stdout = String::from_utf8_lossy(&salida.stdout);
    let stderr = String::from_utf8_lossy(&salida.stderr);

    assert!(
        stdout.contains("VIDA_EDITOR_OK") || stdout.contains("VIDA_EDITOR_SKIP"),
        "el escenario no llegó a ejecutarse (¿binario desactualizado?):\n{stdout}{stderr}"
    );
    assert!(
        salida.status.success(),
        "el editor murió con la ventana abierta o no se libera al cerrar:\n{stdout}{stderr}"
    );

    // Visibilidad en la salida de `cargo test`: distinguir prueba real de omisión.
    if stdout.contains("VIDA_EDITOR_SKIP") {
        eprintln!("vida-editor: se omite (sin pantalla disponible)");
    } else {
        eprintln!("vida-editor: escenario ejecutado correctamente");
    }
}

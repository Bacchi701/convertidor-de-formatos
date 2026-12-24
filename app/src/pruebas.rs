//! Piezas compartidas por las pruebas, y la prueba del recorrido completo por la pantalla.
use crate::{app::Aplicacion, tema, vista::Accion};
use eframe::egui;
use egui_kittest::{
    Harness,
    kittest::{NodeT, Queryable},
};
use nucleo::{Contexto, Conversor, Error, Formato, Motor, Result, Trabajo};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

/// Carpeta temporal que se borra sola.
pub struct Carpeta(PathBuf);

impl Carpeta {
    pub fn nueva() -> Self {
        static N: AtomicUsize = AtomicUsize::new(0);
        let nombre = format!("convertidor-prueba-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed));
        let ruta = std::env::temp_dir().join(nombre);
        fs::create_dir_all(&ruta).unwrap();
        Self(ruta)
    }

    pub fn ruta(&self) -> &Path {
        &self.0
    }

    pub fn archivo(&self, nombre: &str, contenido: &str) -> PathBuf {
        let p = self.0.join(nombre);
        fs::write(&p, contenido).unwrap();
        p
    }
}

impl Drop for Carpeta {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// De texto a DOCX o PDF. El nombre del archivo decide si falla, revienta o tarda.
struct Falso;

impl Motor for Falso {
    fn convierte(&self, de: &Formato, a: &Formato) -> bool {
        de.id == "txt" && ["docx", "pdf"].contains(&a.id)
    }

    fn convertir(&self, t: &Trabajo, ctx: &Contexto) -> Result<()> {
        let nombre = t.origen.file_name().unwrap_or_default().to_string_lossy().into_owned();
        if nombre.starts_with("falla") {
            return Err(Error::motor("El archivo parece dañado.", "detalle falso"));
        }
        assert!(!nombre.starts_with("panico"), "motor roto");
        if nombre.starts_with("lento") {
            (ctx.progreso)(Some(0.45));
            let limite = Instant::now() + Duration::from_secs(20);
            while Instant::now() < limite {
                ctx.comprobar_cancelacion()?;
                thread::sleep(Duration::from_millis(10));
            }
        }
        fs::write(t.archivo_salida(), "listo")?;
        Ok(())
    }
}

pub fn conversor_falso() -> Conversor {
    Conversor::con_motores(vec![Box::new(Falso)])
}

struct Mundo {
    app: Aplicacion,
    instalado: bool,
    externas: Vec<Accion>,
}

fn pantalla(tamano: [f32; 2]) -> Harness<'static, Mundo> {
    pantalla_con(tamano, Aplicacion::nueva(conversor_falso(), "motores".into(), Arc::new(|| {})))
}

fn pantalla_con(tamano: [f32; 2], app: Aplicacion) -> Harness<'static, Mundo> {
    Harness::builder().with_size(egui::vec2(tamano[0], tamano[1])).build_ui_state(
        |ui, m: &mut Mundo| {
            if !m.instalado {
                tema::instalar(ui.ctx());
                m.instalado = true;
            }
            m.app.logica(ui.ctx());
            let externas = m.app.ui(ui);
            m.externas.extend(externas);
        },
        Mundo { app, instalado: false, externas: Vec::new() },
    )
}

/// Avanza cuadros hasta que se cumpla la condición; el trabajo real va en otro hilo.
fn esperar(h: &mut Harness<'_, Mundo>, listo: impl Fn(&Harness<'_, Mundo>) -> bool) {
    let limite = Instant::now() + Duration::from_secs(10);
    loop {
        h.step();
        if listo(h) {
            h.step();
            return;
        }
        assert!(Instant::now() < limite, "no llegó el estado esperado");
        thread::sleep(Duration::from_millis(5));
    }
}

fn pulsar(h: &mut Harness<'_, Mundo>, etiqueta: &str) {
    h.get_by_label(etiqueta).click();
    h.run_steps(3);
}

fn activo(h: &Harness<'_, Mundo>, etiqueta: &str) -> bool {
    !h.get_by_label(etiqueta).accesskit_node().is_disabled()
}

#[test]
fn recorrido_completo_por_etiquetas() {
    let c = Carpeta::nueva();
    let bien = c.archivo("informe.txt", "hola");
    let mal = c.archivo("falla.txt", "hola");
    let vacio = c.archivo("vacio.txt", "");
    let mut h = pantalla([900.0, 700.0]);

    h.get_by_label("Arrastra aquí tus archivos");
    pulsar(&mut h, "Elegir archivos");
    assert_eq!(h.state().externas, [Accion::ElegirArchivos]);

    h.state_mut().app.agregar(vec![bien, mal, vacio]);
    esperar(&mut h, |h| !h.state().app.estado.revisando());
    h.get_by_label("2 documentos Texto (TXT)");
    h.get_by_label("El archivo está vacío.");
    h.get_by_label("Elige a qué formato convertir los 2 documentos Texto (TXT)");
    assert!(!activo(&h, "Convertir 2 archivos"));

    pulsar(&mut h, "Elegir formato para los 2 documentos Texto (TXT)");
    pulsar(&mut h, "PDF: Documento listo para enviar o imprimir");
    assert!(activo(&h, "Convertir 2 archivos"));

    pulsar(&mut h, "Convertir 2 archivos");
    esperar(&mut h, |h| h.state().app.estado.fase() == crate::estado::Fase::Terminado);
    h.get_by_label("Listo: 1 archivo convertido. 1 no se pudo.");
    h.get_by_label("No se pudo. El archivo parece dañado.");
    h.get_by_label("Abrir el resultado de informe.txt");
    pulsar(&mut h, "Mostrar en la carpeta el resultado de informe.txt");
    assert_eq!(h.state().externas.last(), Some(&Accion::Mostrar(c.ruta().join("informe.pdf"))));
    h.get_by_label("Reintentar los que fallaron");
    pulsar(&mut h, "Convertir más archivos");
    h.get_by_label("Arrastra aquí tus archivos");
}

#[test]
fn quitar_con_su_boton_y_cancelar_una_conversion() {
    let c = Carpeta::nueva();
    let lento = c.archivo("lento.txt", "a");
    let sobra = c.archivo("sobra.txt", "a");
    let mut h = pantalla([720.0, 560.0]);
    h.state_mut().app.agregar(vec![lento, sobra]);
    esperar(&mut h, |h| !h.state().app.estado.revisando());

    pulsar(&mut h, "Quitar sobra.txt");
    pulsar(&mut h, "Elegir formato para el documento Texto (TXT)");
    pulsar(&mut h, "Word (DOCX): Documento editable de Word");
    pulsar(&mut h, "Convertir 1 archivo");
    esperar(&mut h, |h| h.query_by_label("Convirtiendo a Word (DOCX): 45 %").is_some());
    assert!(h.query_by_label_contains("Quitar").is_none(), "no se edita mientras convierte");

    h.get_by_label("Cancelar").click();
    esperar(&mut h, |h| h.state().app.estado.fase() == crate::estado::Fase::Terminado);
    h.get_by_label("Cancelaste la conversión. No se creó ningún archivo.");
    h.get_by_label("Convertir los que faltan");
}

#[test]
fn ctrl_o_pide_archivos() {
    let mut h = pantalla([900.0, 700.0]);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::O);
    h.run_steps(2);
    assert_eq!(h.state().externas, [Accion::ElegirArchivos]);
}

#[test]
fn se_puede_empezar_solo_con_el_teclado() {
    let mut h = pantalla([900.0, 700.0]);
    h.key_press(egui::Key::Tab);
    h.run_steps(2);
    h.key_press(egui::Key::Enter);
    h.run_steps(2);
    assert_eq!(h.state().externas, [Accion::ElegirArchivos]);
}

#[test]
fn cerrar_mientras_convierte_pide_confirmacion() {
    let c = Carpeta::nueva();
    let mut h = pantalla([900.0, 700.0]);
    h.state_mut().app.agregar(vec![c.archivo("lento.txt", "a")]);
    esperar(&mut h, |h| !h.state().app.estado.revisando());
    pulsar(&mut h, "Elegir formato para el documento Texto (TXT)");
    pulsar(&mut h, "PDF: Documento listo para enviar o imprimir");
    pulsar(&mut h, "Convertir 1 archivo");

    let ventana = h.input_mut().viewports.get_mut(&egui::ViewportId::ROOT).unwrap();
    ventana.events.push(egui::ViewportEvent::Close);
    h.step();
    h.input_mut().viewports.get_mut(&egui::ViewportId::ROOT).unwrap().events.clear();
    h.run_steps(2);
    h.get_by_label("¿Detener la conversión y salir?");

    h.get_by_label("Detener y salir").click();
    esperar(&mut h, |h| h.state().app.estado.fase() == crate::estado::Fase::Terminado);
    assert_eq!(h.state().app.estado.cancelados(), 1);
    assert!(!c.ruta().join("lento.pdf").exists());
}

mod capturas;
mod reales;

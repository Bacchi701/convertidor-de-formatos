//! Piezas compartidas por las pruebas, y la prueba del recorrido completo por la pantalla.
use crate::{
    app::Aplicacion,
    bordado::{Cambio, Vista},
    tema,
    vista::Accion,
};
use eframe::egui;
use egui_kittest::{
    Harness,
    kittest::{NodeT, Queryable},
};
use nucleo::{Contexto, Conversor, Error, Familia, Formato, Motor, OpcionesBordado, Result, Trabajo, formato::pide_medida, por_id};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc,
        Mutex,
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

/// Las opciones con las que se llamó al motor falso de bordado.
pub type Recibidas = Arc<Mutex<Vec<OpcionesBordado>>>;

/// Crea un "bordado" o un corte desde una imagen o un dibujo y lo dibuja como un rectángulo de 200 × 148.
struct Bordador(Recibidas);

impl Motor for Bordador {
    fn convierte(&self, de: &Formato, a: &Formato) -> bool {
        if de.familia == Familia::Bordado || de.id == "dxf" {
            a.id == "png"
        } else {
            ["pes", "dst", "jpg", "dxf", "plt"].contains(&a.id)
        }
    }

    fn convertir(&self, t: &Trabajo, ctx: &Contexto) -> Result<()> {
        let nombre = t.origen.file_name().unwrap_or_default().to_string_lossy().into_owned();
        if t.a.id == "dxf" {
            if pide_medida(t.de, t.a) {
                self.0.lock().unwrap().push(ctx.bordado);
            }
            fs::write(t.archivo_salida(), "0\nSECTION\n2\nENTITIES\n0\nENDSEC\n0\nEOF\n")?;
        } else if t.a.familia == Familia::Bordado {
            self.0.lock().unwrap().push(ctx.bordado);
            if nombre.starts_with("falla") {
                return Err(Error::motor("La imagen no tiene nada que bordar.", "detalle falso"));
            }
            if nombre.starts_with("lento") {
                (ctx.progreso)(Some(0.3));
                let limite = Instant::now() + Duration::from_secs(20);
                while Instant::now() < limite {
                    ctx.comprobar_cancelacion()?;
                    thread::sleep(Duration::from_millis(10));
                }
            }
            fs::write(t.archivo_salida(), "#PES0001 falso")?;
        } else if t.a.id == "png" {
            let mut imagen = image::RgbaImage::new(240, 188);
            for (x, y, p) in imagen.enumerate_pixels_mut() {
                if (20..220).contains(&x) && (20..168).contains(&y) {
                    *p = image::Rgba([200, 30, 40, 255]);
                }
            }
            imagen.save(t.archivo_salida()).unwrap();
        } else {
            fs::write(t.archivo_salida(), "otra cosa")?;
        }
        Ok(())
    }
}

fn bordador() -> (Conversor, Recibidas) {
    let recibidas = Recibidas::default();
    (Conversor::con_motores(vec![Box::new(Bordador(Arc::clone(&recibidas)))]), recibidas)
}

/// Un PNG mínimo: basta con que se reconozca por su contenido.
fn png(c: &Carpeta, nombre: &str) -> PathBuf {
    let ruta = c.ruta().join(nombre);
    image::RgbaImage::new(2, 2).save_with_format(&ruta, image::ImageFormat::Png).unwrap();
    ruta
}

fn con_imagenes(c: &Carpeta, nombres: &[&str]) -> (Harness<'static, Mundo>, Recibidas) {
    let (conversor, recibidas) = bordador();
    let mut h = pantalla_con([900.0, 700.0], Aplicacion::nueva(conversor, "motores".into(), Arc::new(|| {})));
    h.state_mut().app.agregar(nombres.iter().map(|n| png(c, n)).collect());
    esperar(&mut h, |h| !h.state().app.estado.revisando());
    (h, recibidas)
}

/// Otra prueba del mismo proceso puede tener su vista en marcha: esa carpeta desaparece sola,
/// mientras que una olvidada se queda para siempre.
fn exigir_sin_temporales() {
    let limite = Instant::now() + Duration::from_secs(45);
    while !temporales_de_vista().is_empty() {
        assert!(Instant::now() < limite, "quedaron {:?}", temporales_de_vista());
        thread::sleep(Duration::from_millis(50));
    }
}

fn temporales_de_vista() -> Vec<PathBuf> {
    let prefijo = format!("convertidor-vista-{}-", std::process::id());
    fs::read_dir(std::env::temp_dir())
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with(&prefijo))
        .map(|e| e.path())
        .collect()
}

fn vista_lista(h: &Harness<'_, Mundo>) -> bool {
    h.state().app.estado.previa().is_some_and(|p| matches!(p.vista, Vista::Lista(_)))
}

const PARA: &str = ", para la imagen PNG";

#[test]
fn opciones_de_bordado_solo_cuando_se_crean_puntadas() {
    let c = Carpeta::nueva();
    let (mut h, _) = con_imagenes(&c, &["logo.png"]);
    let ver = format!("Ver cómo quedará{PARA}");
    assert!(h.query_by_label(&ver).is_none(), "todavía no se eligió formato");
    h.state_mut().app.estado.elegir("png", "jpg");
    h.run_steps(2);
    assert!(h.query_by_label(&ver).is_none());
    h.state_mut().app.estado.elegir("png", "pes");
    h.run_steps(2);
    h.get_by_label(&ver);

    // De un bordado a otro las puntadas ya existen: no hay nada que decidir.
    let mut h = pantalla_con([900.0, 700.0], Aplicacion::nueva(bordador().0, "motores".into(), Arc::new(|| {})));
    let pes = c.archivo("flor.pes", "#PES0001 falso");
    h.state_mut().app.agregar(vec![pes]);
    esperar(&mut h, |h| !h.state().app.estado.revisando());
    let e = &h.state().app.estado;
    assert_eq!(e.grupos().len(), 1);
    assert!(e.grupos()[0].bordado.is_none());
}

#[test]
fn las_opciones_de_cada_grupo_llegan_al_motor_y_se_mantienen_al_reintentar() {
    let c = Carpeta::nueva();
    let (conversor, recibidas) = bordador();
    let mut h = pantalla_con([900.0, 700.0], Aplicacion::nueva(conversor, "motores".into(), Arc::new(|| {})));
    let jpg = c.ruta().join("falla.jpg");
    fs::write(&jpg, [0xFF, 0xD8, 0xFF, 0xE0, 0, 16, b'J', b'F', b'I', b'F', 0]).unwrap();
    h.state_mut().app.agregar(vec![png(&c, "logo.png"), jpg]);
    esperar(&mut h, |h| !h.state().app.estado.revisando());
    h.state_mut().app.estado.elegir("png", "pes");
    h.state_mut().app.estado.elegir("jpg", "pes");
    h.run_steps(2);

    pulsar(&mut h, &format!("Más ancho{PARA}"));
    pulsar(&mut h, &format!("Menos colores{PARA}"));
    pulsar(&mut h, &format!("No bordar el fondo{PARA}"));
    let campo = h.get_by_label("Ancho del bordado en centímetros, para la imagen JPG");
    campo.focus();
    h.run_steps(2);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    h.run_steps(2);
    h.get_by_label("Ancho del bordado en centímetros, para la imagen JPG").type_text("7,5");
    h.run_steps(3);

    pulsar(&mut h, "Convertir 2 archivos");
    esperar(&mut h, |h| h.state().app.estado.fase() == crate::estado::Fase::Terminado);
    let png_o = OpcionesBordado { ancho_mm: 105.0, colores: 5, quitar_fondo: false };
    let jpg_o = OpcionesBordado { ancho_mm: 75.0, ..Default::default() };
    {
        let r = recibidas.lock().unwrap();
        assert_eq!(r.len(), 2);
        assert!(r.contains(&png_o) && r.contains(&jpg_o), "{r:?}");
    }
    pulsar(&mut h, "Reintentar los que fallaron");
    esperar(&mut h, |h| h.state().app.estado.fase() == crate::estado::Fase::Terminado);
    assert_eq!(recibidas.lock().unwrap().last(), Some(&jpg_o));
}

#[test]
fn un_ancho_que_no_sirve_se_explica_y_no_deja_convertir() {
    let c = Carpeta::nueva();
    let (mut h, _) = con_imagenes(&c, &["logo.png"]);
    h.state_mut().app.estado.elegir("png", "pes");
    h.state_mut().app.estado.ajustar_bordado("png", Cambio::Escribir("80".into()));
    h.run_steps(2);
    h.get_by_label("Escribe un número entre 1 y 40. Por ejemplo: 7,5");
    h.get_by_label("Revisa el ancho del bordado para la imagen PNG");
    assert!(!activo(&h, "Convertir 1 archivo"));
    assert!(!activo(&h, &format!("Ver cómo quedará{PARA}")));
}

#[test]
fn vista_previa_lista_desactualizada_y_sin_temporales() {
    let c = Carpeta::nueva();
    let (mut h, recibidas) = con_imagenes(&c, &["uno.png", "dos.png"]);
    h.state_mut().app.estado.elegir("png", "pes");
    h.run_steps(2);
    let ver = "Ver cómo quedará, para las 2 imágenes PNG";
    pulsar(&mut h, ver);
    esperar(&mut h, vista_lista);
    // 200 × 148 puntos a 10 cm de ancho.
    h.get_by_label("10 × 7,4 cm");
    h.get_by_label("Archivo 1 de 2");
    h.get_by_label("Dibujo de cómo quedará bordado uno.png");
    pulsar(&mut h, "Siguiente");
    esperar(&mut h, vista_lista);
    h.get_by_label("Archivo 2 de 2");
    pulsar(&mut h, "Cerrar");
    assert!(!h.state().app.estado.previa_abierta());

    // Sin cambios, la misma vista se vuelve a mostrar sin calcular de nuevo.
    let antes = recibidas.lock().unwrap().len();
    pulsar(&mut h, ver);
    esperar(&mut h, vista_lista);
    assert_eq!(recibidas.lock().unwrap().len(), antes + 1, "se calcula el primer archivo, no el último visto");
    pulsar(&mut h, "Cerrar");
    pulsar(&mut h, ver);
    assert_eq!(recibidas.lock().unwrap().len(), antes + 1);
    pulsar(&mut h, "Cerrar");

    let aviso = "Cambiaste las opciones. La vista que viste ya no vale.";
    assert!(h.query_by_label(aviso).is_none());
    pulsar(&mut h, "Más colores, para las 2 imágenes PNG");
    h.get_by_label(aviso);
    exigir_sin_temporales();
    assert_eq!(fs::read_dir(c.ruta()).unwrap().count(), 2, "la vista no deja nada junto al original");
    assert!(activo(&h, "Convertir 2 archivos"));
}

#[test]
fn vista_previa_que_falla_o_se_cancela() {
    let c = Carpeta::nueva();
    let (mut h, _) = con_imagenes(&c, &["falla.png"]);
    h.state_mut().app.estado.elegir("png", "dst");
    h.run_steps(2);
    pulsar(&mut h, &format!("Ver cómo quedará{PARA}"));
    esperar(&mut h, |h| h.query_by_label("La imagen no tiene nada que bordar.").is_some());
    pulsar(&mut h, "Cerrar");
    assert!(activo(&h, "Convertir 1 archivo"), "la vista previa nunca bloquea");

    let (mut h, _) = con_imagenes(&c, &["lento.png"]);
    h.state_mut().app.estado.elegir("png", "pes");
    h.run_steps(2);
    pulsar(&mut h, &format!("Ver cómo quedará{PARA}"));
    esperar(&mut h, |h| h.query_by_label("Creando las puntadas: 30 %").is_some());
    let t = Instant::now();
    pulsar(&mut h, "Cancelar");
    assert!(h.state().app.estado.previa().is_none());
    // El mismo trabajador debe quedar libre enseguida para convertir.
    h.state_mut().app.estado.elegir("png", "jpg");
    h.run_steps(2);
    pulsar(&mut h, "Convertir 1 archivo");
    esperar(&mut h, |h| h.state().app.estado.fase() == crate::estado::Fase::Terminado);
    assert!(t.elapsed() < Duration::from_secs(5));
}

#[test]
fn cerrar_la_ventana_durante_la_vista_previa_la_detiene() {
    let c = Carpeta::nueva();
    let (mut h, _) = con_imagenes(&c, &["lento.png"]);
    h.state_mut().app.estado.elegir("png", "pes");
    h.run_steps(2);
    pulsar(&mut h, &format!("Ver cómo quedará{PARA}"));
    let ventana = h.input_mut().viewports.get_mut(&egui::ViewportId::ROOT).unwrap();
    ventana.events.push(egui::ViewportEvent::Close);
    h.step();
    h.input_mut().viewports.get_mut(&egui::ViewportId::ROOT).unwrap().events.clear();
    esperar(&mut h, |h| !h.state().app.ocupada());
}

#[test]
fn para_cortar_las_opciones_hablan_de_vinil_y_la_vista_se_hace_en_dxf() {
    let c = Carpeta::nueva();
    let (mut h, recibidas) = con_imagenes(&c, &["logo.png"]);
    h.state_mut().app.estado.elegir("png", "plt");
    h.run_steps(2);
    h.get_by_label("Ancho del corte en centímetros, para la imagen PNG");
    h.get_by_label("Colores de vinil, para la imagen PNG: 6");
    h.get_by_label("No cortar el fondo, para la imagen PNG");
    assert!(h.query_by_label_contains("bord").is_none());

    h.state_mut().app.estado.ajustar_bordado("png", Cambio::Escribir("80".into()));
    h.run_steps(2);
    h.get_by_label("Revisa el ancho del corte para la imagen PNG");
    h.state_mut().app.estado.ajustar_bordado("png", Cambio::Escribir("20".into()));
    h.run_steps(2);

    // El motor falso no sabe dibujar un PLT: si la vista sale, es que se pidió DXF.
    pulsar(&mut h, &format!("Ver cómo quedará{PARA}"));
    esperar(&mut h, vista_lista);
    h.get_by_label("Así quedará el corte");
    h.get_by_label("Dibujo de cómo quedará el corte de logo.png");
    assert_eq!(recibidas.lock().unwrap().last().map(|o| o.ancho_mm), Some(200.0));
    pulsar(&mut h, "Cerrar");
    exigir_sin_temporales();

    // Al volver a bordar, las palabras vuelven a ser las del bordado.
    h.state_mut().app.estado.elegir("png", "pes");
    h.run_steps(2);
    h.get_by_label("Ancho del bordado en centímetros, para la imagen PNG");
    h.get_by_label("Colores de hilo, para la imagen PNG: 6");
    h.get_by_label("No bordar el fondo, para la imagen PNG");
}

#[test]
fn un_dibujo_svg_se_corta_sin_preguntar_la_medida() {
    let c = Carpeta::nueva();
    let svg = c.archivo("logo.svg", r#"<svg xmlns="http://www.w3.org/2000/svg" width="1" height="1"/>"#);
    let mut h = pantalla_con([900.0, 700.0], Aplicacion::nueva(bordador().0, "motores".into(), Arc::new(|| {})));
    h.state_mut().app.agregar(vec![svg]);
    esperar(&mut h, |h| !h.state().app.estado.revisando());
    h.state_mut().app.estado.elegir("svg", "dxf");
    h.run_steps(2);
    assert_eq!(h.state().app.estado.grupos()[0].elegida.map(|o| o.formato.id), Some("dxf"));
    assert!(h.query_by_label_contains("Ver cómo quedará").is_none());
    assert!(h.query_by_label_contains("vinil,").is_none());
}

#[test]
fn saltar_a_los_bordados_en_el_selector() {
    let c = Carpeta::nueva();
    let ruta = png(&c, "logo.png");
    let mut h = pantalla([720.0, 560.0]);
    let de = por_id("png").unwrap();
    let opciones = ["jpg", "webp", "bmp", "tiff", "gif", "ico", "avif", "jxl", "psd", "tga", "jp2", "qoi", "pes", "dst"]
        .iter()
        .map(|id| crate::estado::Opcion { formato: por_id(id).unwrap(), avisos: vec![] })
        .collect();
    let e = &mut h.state_mut().app.estado;
    e.empezar_revision();
    e.agregar(crate::estado::Detectado { ruta, tamano: 1, formato: Ok(de), opciones });
    e.terminar_revision(vec![]);
    h.run_steps(2);
    pulsar(&mut h, "Elegir formato para la imagen PNG");
    pulsar(&mut h, "Ir a Bordados");
    // El desplazamiento es animado.
    h.run_steps(30);
    let pes = h.get_by_label("PES: Bordado para máquinas Brother, Babylock y Bernina");
    assert!(pes.is_focused());
    pes.click();
    h.run_steps(3);
    h.get_by_label("Ancho del bordado en centímetros, para la imagen PNG");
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

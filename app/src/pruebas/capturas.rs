//! Dibuja la pantalla real a PNG, sin abrir ventanas:
//! `CONVERTIDOR_CAPTURA=carpeta cargo test -p convertidor capturas -- --ignored`
use crate::{
    app::Aplicacion,
    bordado::Cambio,
    estado::{Detectado, Estado, Opcion, Situacion},
    tema,
    trabajador::preparar_imagen,
    vista,
};
use eframe::egui;
use egui_kittest::{Harness, kittest::Queryable};
use nucleo::{Conversor, Resultado, por_id};
use std::{path::PathBuf, sync::Arc};

fn det(nombre: &str, id: &str, tamano: u64, destinos: &[&str]) -> Detectado {
    let de = por_id(id).unwrap();
    let conversor = Conversor::con_motores(vec![]);
    Detectado {
        ruta: PathBuf::from("C:\\Usuarios\\Ana\\Imágenes").join(nombre),
        tamano,
        formato: Ok(de),
        opciones: destinos
            .iter()
            .map(|d| {
                let a = por_id(d).unwrap();
                Opcion { formato: a, avisos: conversor.avisos(de, a) }
            })
            .collect(),
    }
}

fn con_archivos() -> Estado {
    let img = [
        "jpg", "pdf", "webp", "bmp", "tiff", "gif", "ico", "avif", "jxl", "psd", "tga", "jp2", "qoi", "dtf", "svg", "eps", "emf", "dxf", "plt", "pes", "dst",
        "jef", "exp", "vp3", "xxx", "sew", "pec", "u01", "tbf", "docx",
    ];
    let mut e = Estado::default();
    e.empezar_revision();
    e.agregar(det("Cumpleaños de la abuela.png", "png", 2_400_000, &img));
    e.agregar(det("foto de las vacaciones en la montaña con toda la familia reunida, versión final definitiva.jpg", "png", 5_900_000, &img));
    e.agregar(det("plano.png", "png", 340_000, &img));
    e.agregar(det("canción.wav", "wav", 41_000_000, &["mp3", "flac", "m4a"]));
    let mut roto = det("contrato.pdf", "pdf", 0, &[]);
    roto.formato = Err("El archivo está vacío.".into());
    e.agregar(roto);
    e.terminar_revision(vec![]);
    e
}

fn capturar(nombre: &str, tamano: [f32; 2], escala: f32, estado: Estado, preparar: impl Fn(&mut Harness<'_, (Aplicacion, bool)>)) {
    let carpeta = PathBuf::from(std::env::var_os("CONVERTIDOR_CAPTURA").expect("define CONVERTIDOR_CAPTURA"));
    std::fs::create_dir_all(&carpeta).unwrap();
    for (tema_egui, sufijo) in [(egui::Theme::Light, "claro"), (egui::Theme::Dark, "oscuro")] {
        let mut app = Aplicacion::nueva(Conversor::con_motores(vec![]), "motores".into(), Arc::new(|| {}));
        app.estado = estado.clone();
        let mut h = Harness::builder()
            .with_size(egui::vec2(tamano[0], tamano[1]))
            .with_pixels_per_point(escala)
            .with_theme(tema_egui)
            .wgpu()
            .with_render_cursor(false)
            .build_ui_state(
                |ui, (app, instalado): &mut (Aplicacion, bool)| {
                    if !*instalado {
                        tema::instalar(ui.ctx());
                        *instalado = true;
                    }
                    vista::mostrar(ui, &app.estado, &mut app.local, false);
                },
                (app, false),
            );
        h.run_steps(3);
        preparar(&mut h);
        h.run_steps(3);
        h.render().expect("dibujar").save(carpeta.join(format!("{nombre}-{sufijo}.png"))).unwrap();
    }
}


/// Una flor de puntadas de relleno, con hilo blanco para ver que se distingue de la tela.
fn bordado_inventado() -> image::RgbaImage {
    image::RgbaImage::from_fn(900, 700, |x, y| {
        let (dx, dy) = (x as f32 - 450.0, y as f32 - 350.0);
        let r = dx.hypot(dy);
        let petalo = 230.0 + 90.0 * (dy.atan2(dx) * 6.0).cos();
        let color: [u8; 3] = if r < 80.0 {
            [240, 180, 20]
        } else if r < 110.0 {
            [255, 255, 255]
        } else if r < petalo {
            [190, 30, 70]
        } else if (dy - 0.0).abs() < 330.0 && dx.abs() > 340.0 && dx.abs() < 420.0 && dy.abs() < 60.0 {
            [30, 120, 60]
        } else {
            return image::Rgba([0, 0, 0, 0]);
        };
        // Rayas diagonales, como las hileras de puntadas.
        let luz = if (x + y) % 14 < 9 { 1.0 } else { 0.72 };
        image::Rgba([(f32::from(color[0]) * luz) as u8, (f32::from(color[1]) * luz) as u8, (f32::from(color[2]) * luz) as u8, 255])
    })
}

/// Contornos finos, como los de un corte, con los colores que peor se ven sobre la tela.
fn contornos_inventados() -> image::RgbaImage {
    image::RgbaImage::from_fn(1200, 800, |x, y| {
        let (x, y) = (x as f32, y as f32);
        for (cx, cy, r, color) in [
            (330.0, 400.0, 260.0, [0, 0, 0]),
            (330.0, 400.0, 170.0, [255, 255, 255]),
            (330.0, 400.0, 80.0, [255, 255, 0]),
            (870.0, 400.0, 260.0, [200, 30, 40]),
            (870.0, 400.0, 170.0, [214, 210, 201]),
            (870.0, 400.0, 80.0, [30, 70, 180]),
        ] {
            if ((x - cx).hypot(y - cy) - r).abs() < 1.5 {
                return image::Rgba([color[0], color[1], color[2], 255]);
            }
        }
        image::Rgba([0, 0, 0, 0])
    })
}

#[test]
#[ignore = "solo para revisar el diseño a ojo"]
fn capturas() {
    let nada = |_: &mut Harness<'_, (Aplicacion, bool)>| {};
    let t = [900.0, 700.0];
    capturar("01-vacio", t, 1.0, Estado::default(), nada);

    capturar("01b-vacio-minimo", [720.0, 560.0], 1.0, Estado::default(), nada);

    let mut elegido = con_archivos();
    elegido.elegir("png", "jpg");
    capturar("02-opciones", t, 1.0, elegido.clone(), nada);
    capturar("02b-opciones-minimo-x15", [720.0, 560.0], 1.5, con_archivos(), nada);
    // Ventana mínima (720 × 560) con el zoom al doble, más el margen de la prueba.
    capturar("02c-zoom-x2", [376.0, 296.0], 2.0, elegido.clone(), nada);

    let mut convirtiendo = elegido.clone();
    convirtiendo.elegir("wav", "mp3");
    let tareas = convirtiendo.iniciar();
    let listo = |n: &str| Situacion::Listo(Resultado { ruta: PathBuf::from("C:\\x").join(n), archivos: 1 });
    convirtiendo.terminar(tareas[0].id, listo("Cumpleaños de la abuela.jpg"));
    convirtiendo.progreso(tareas[1].id, Some(0.45));
    capturar("03-convirtiendo", t, 1.0, convirtiendo.clone(), nada);

    let mut fin = convirtiendo;
    fin.terminar(tareas[1].id, listo("foto de las vacaciones.jpg"));
    fin.terminar(
        tareas[2].id,
        Situacion::Fallo { mensaje: "El archivo parece dañado.".into(), detalle: Some("magick: corrupt image".into()) },
    );
    fin.terminar(tareas[3].id, listo("canción.mp3"));
    fin.fin_tanda();
    capturar("04-terminado", t, 1.0, fin.clone(), nada);
    capturar("04b-terminado-zoom-x2", [376.0, 296.0], 2.0, fin, nada);
    capturar("06-teclado", t, 1.0, con_archivos(), |h| {
        for _ in 0..2 {
            h.key_press(egui::Key::Tab);
            h.run_steps(2);
        }
    });

    capturar("05-selector", [720.0, 560.0], 1.0, con_archivos(), |h| {
        h.get_by_label("Elegir formato para las 3 imágenes PNG").click();
        h.run_steps(4);
    });

    let abrir = |h: &mut Harness<'_, (Aplicacion, bool)>| {
        h.get_by_label("Elegir formato para las 3 imágenes PNG").click();
        h.run_steps(4);
    };
    capturar("05b-selector-grande", t, 1.0, con_archivos(), abrir);
    capturar("05c-selector-saltar", [720.0, 560.0], 1.0, con_archivos(), |h| {
        abrir(h);
        h.get_by_label("Ir a Para estampar").click();
        h.run_steps(30);
    });
    capturar("05d-selector-buscar", [720.0, 560.0], 1.0, con_archivos(), |h| {
        abrir(h);
        h.get_by_label("Buscar formato").focus();
        h.run_steps(2);
        h.get_by_label("Buscar formato").type_text("vinilo");
        h.run_steps(4);
    });

    let mut cortar = con_archivos();
    cortar.elegir("png", "plt");
    cortar.elegir("wav", "mp3");
    capturar("11-corte", t, 1.0, cortar.clone(), nada);
    capturar("11b-corte-minimo", [720.0, 560.0], 1.0, cortar.clone(), nada);
    capturar("11c-corte-x2", [376.0, 296.0], 2.0, cortar.clone(), nada);
    let pedido = cortar.pedir_previa("png", 0).unwrap();
    cortar.previa_terminada(pedido.num, preparar_imagen(contornos_inventados(), true));
    capturar("11d-corte-previa", t, 1.0, cortar.clone(), nada);
    capturar("11e-corte-previa-minimo", [720.0, 560.0], 1.0, cortar, nada);

    let mut bordar = con_archivos();
    bordar.elegir("png", "pes");
    bordar.elegir("wav", "mp3");
    capturar("07-bordado", t, 1.0, bordar.clone(), nada);
    capturar("07b-bordado-minimo", [720.0, 560.0], 1.0, bordar.clone(), nada);
    capturar("07c-bordado-x15", [480.0, 373.0], 1.5, bordar.clone(), nada);
    capturar("07d-bordado-x2", [376.0, 296.0], 2.0, bordar.clone(), nada);
    let mut mal = bordar.clone();
    mal.ajustar_bordado("png", Cambio::Escribir("55".into()));
    // Con poca altura las opciones quedan más abajo: se comprueba que se llega a ellas.
    for (nombre, tamano, escala, vueltas) in [("07f-bordado-x2-bajado", [376.0, 296.0], 2.0, 240.0), ("07g-bordado-x15-bajado", [480.0, 373.0], 1.5, 200.0)] {
        capturar(nombre, tamano, escala, bordar.clone(), |h| {
            h.hover_at(egui::pos2(tamano[0] / 2.0, tamano[1] / 3.0));
            h.event(egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, -vueltas),
                phase: egui::TouchPhase::Move,
                modifiers: egui::Modifiers::NONE,
                source: egui::MouseWheelSource::Wheel,
            });
            h.run_steps(30);
        });
    }
    capturar("07e-bordado-ancho-mal", [720.0, 560.0], 1.0, mal, nada);

    let mut calculando = bordar.clone();
    let pedido = calculando.pedir_previa("png", 0).unwrap();
    calculando.previa_progreso(pedido.num, Some(0.4));
    capturar("08-previa-calculando", t, 1.0, calculando.clone(), nada);
    let mut fallo = calculando.clone();
    fallo.previa_terminada(pedido.num, Err("No encontré nada que bordar. Prueba sin marcar «No bordar el fondo».".into()));
    capturar("08b-previa-fallo", [720.0, 560.0], 1.0, fallo, nada);
    let mut lista = calculando;
    lista.previa_terminada(pedido.num, preparar_imagen(bordado_inventado(), false));
    capturar("09-previa", t, 1.0, lista.clone(), nada);
    capturar("09b-previa-minimo", [720.0, 560.0], 1.0, lista.clone(), nada);
    capturar("09c-previa-x15", [480.0, 373.0], 1.5, lista.clone(), nada);
    capturar("09d-previa-x2", [376.0, 296.0], 2.0, lista.clone(), nada);
    capturar("10-despues-de-la-previa", t, 1.0, {
        lista.cerrar_previa();
        lista.ajustar_bordado("png", Cambio::PasoDeColores(1));
        lista
    }, nada);
}

//! Conversiones de imagen con el ImageMagick real.
mod comun;

use comun::{convertir, ctx};
use nucleo::{Conversor, Error, por_id};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    thread,
};

const SALIDAS: &[&str] = &["png", "jpg", "webp", "tiff", "bmp", "gif", "ico", "avif", "jxl", "psd", "tga", "jp2", "qoi", "pdf"];

fn magick(args: &[&str]) -> String {
    comun::motor("imagemagick/magick.exe", args)
}

fn s(p: &Path) -> String {
    p.to_str().unwrap().to_string()
}

/// Crea `dir/nombre` con magick; `args` va antes del nombre de salida.
fn crear(dir: &Path, nombre: &str, args: &[&str]) -> PathBuf {
    let p = dir.join(nombre);
    let destino = s(&p);
    let mut v = args.to_vec();
    v.push(&destino);
    magick(&v);
    p
}

fn png_con_alfa(dir: &Path, bits: &str) -> PathBuf {
    crear(
        dir,
        &format!("alfa{bits}.png"),
        &["-size", "40x30", "plasma:red-blue", "(", "-size", "30x40", "gradient:white-black", "-rotate", "90", ")",
          "-alpha", "off", "-compose", "CopyOpacity", "-composite", "-depth", bits, "-define", &format!("png:bit-depth={bits}")],
    )
}

/// Cantidad de píxeles distintos.
fn diferencia(a: &str, b: &str) -> f64 {
    let o = Command::new(comun::motores().join("imagemagick/magick.exe"))
        .args(["compare", "-metric", "AE", a, b, "null:"])
        .output()
        .unwrap();
    let e = String::from_utf8_lossy(&o.stderr);
    e.split_whitespace().next().and_then(|x| x.parse().ok()).unwrap_or_else(|| panic!("{a} / {b}: {e}"))
}

fn medidas(p: &Path) -> String {
    magick(&["identify", "-format", "%wx%h;", &s(p)])
}

fn vacia(dir: &Path) -> bool {
    fs::read_dir(dir).unwrap().next().is_none()
}

#[test]
fn desde_png_con_transparencia_a_todas_las_salidas() {
    let d = tempfile::tempdir().unwrap();
    let origen = png_con_alfa(d.path(), "8");
    let antes = fs::read(&origen).unwrap();
    thread::scope(|h| {
        for a in SALIDAS.iter().filter(|a| **a != "png") {
            let (origen, d) = (&origen, d.path());
            h.spawn(move || {
                let r = convertir(origen, a, &d.join(a));
                assert_eq!(r.archivos, 1, "{a}");
                if *a != "pdf" {
                    assert_eq!(medidas(&r.ruta).split(';').next().unwrap(), "40x30", "{a}");
                }
            });
        }
    });
    assert_eq!(fs::read(&origen).unwrap(), antes);
}

#[test]
fn todo_formato_legible_vuelve_a_png() {
    let d = tempfile::tempdir().unwrap();
    let base = png_con_alfa(d.path(), "8");
    let svg = d.path().join("dibujo.svg");
    fs::write(&svg, r#"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="30"><circle cx="20" cy="15" r="10" fill="red"/></svg>"#).unwrap();
    thread::scope(|h| {
        for f in ["jpg", "webp", "tiff", "bmp", "gif", "ico", "avif", "jxl", "psd", "tga", "jp2", "qoi"] {
            let (base, d) = (&base, d.path());
            h.spawn(move || {
                let origen = crear(d, &format!("e.{f}"), &[&s(base), "-type", "TrueColorAlpha"]);
                let r = convertir(&origen, "png", &d.join(format!("de-{f}")));
                assert_eq!(medidas(&r.ruta), "40x30;", "{f}");
            });
        }
        h.spawn(|| {
            let r = convertir(&svg, "png", &d.path().join("de-svg"));
            assert_eq!(medidas(&r.ruta), "2000x1500;");
            // Fuera del círculo sigue transparente.
            assert_eq!(magick(&[&s(&r.ruta), "-format", "%[fx:p{5,5}.a]", "info:"]), "0");
        });
    });
}

#[test]
fn sin_perdida_es_exacto_en_8_y_16_bits() {
    let d = tempfile::tempdir().unwrap();
    thread::scope(|h| {
        for bits in ["8", "16"] {
            let origen = png_con_alfa(d.path(), bits);
            for a in ["tiff", "webp", "bmp", "qoi", "tga", "jxl", "jp2", "psd"] {
                let d = d.path();
                let origen = origen.clone();
                h.spawn(move || {
                    let r = convertir(&origen, a, &d.join(format!("{a}{bits}")));
                    let de_8 = matches!(a, "webp" | "bmp" | "qoi" | "tga");
                    let referencia = d.join(format!("ref-{a}{bits}.miff"));
                    if de_8 {
                        magick(&[&s(&origen), "-depth", "8", &s(&referencia)]);
                    } else {
                        magick(&[&s(&origen), &s(&referencia)]);
                    }
                    // Vuelta a PNG con el propio conversor: el viaje completo no pierde nada.
                    let vuelta = convertir(&r.ruta, "png", &d.join(format!("v-{a}{bits}")));
                    assert_eq!(diferencia(&s(&referencia), &s(&vuelta.ruta)), 0.0, "{a} {bits}");
                });
            }
        }
    });
}

#[test]
fn a_jpg_la_transparencia_queda_blanca() {
    let d = tempfile::tempdir().unwrap();
    let origen = crear(d.path(), "t.png", &["-size", "20x20", "xc:none"]);
    let r = convertir(&origen, "jpg", d.path());
    assert_eq!(magick(&[&s(&r.ruta), "-format", "%[fx:p{5,5}.r] %[fx:p{5,5}.g] %[fx:p{5,5}.b]", "info:"]), "1 1 1");
}

#[test]
fn icono_grande_se_reduce_guardando_la_proporcion() {
    let d = tempfile::tempdir().unwrap();
    let origen = crear(d.path(), "g.png", &["-size", "1000x500", "gradient:red-blue"]);
    let r = convertir(&origen, "ico", d.path());
    assert_eq!(medidas(&r.ruta), "256x128;");
}

#[test]
fn animacion_conserva_cuadros_o_crea_un_archivo_por_cuadro() {
    let d = tempfile::tempdir().unwrap();
    let origen = crear(d.path(), "anim.gif", &["-delay", "10", "-size", "30x20", "xc:red", "xc:blue", "xc:lime", "-loop", "0"]);
    let cuadros = |p: &Path| magick(&["identify", "-format", "x", &s(p)]).len();
    for a in ["webp", "tiff", "pdf"] {
        let r = convertir(&origen, a, &d.path().join(a));
        assert_eq!(r.archivos, 1);
        if a != "pdf" {
            assert_eq!(cuadros(&r.ruta), 3, "{a}");
        }
    }
    let webp = d.path().join("webp").join("anim.webp");
    assert_eq!(cuadros(&convertir(&webp, "gif", &d.path().join("g")).ruta), 3);
    let r = convertir(&origen, "png", &d.path().join("png"));
    assert_eq!(r.archivos, 3);
    let mut v: Vec<_> = fs::read_dir(&r.ruta).unwrap().map(|e| e.unwrap().path()).collect();
    v.sort();
    let colores: Vec<_> = v.iter().map(|p| magick(&[&s(p), "-format", "%[fx:p{1,1}.r]%[fx:p{1,1}.g]%[fx:p{1,1}.b]", "info:"])).collect();
    assert_eq!(colores, ["100", "001", "010"]);

    // Cuadros repetidos: WebP puede unirlos, pero no es un fallo.
    let repetido = crear(d.path(), "rep.gif", &["-delay", "10", "-size", "30x20", "xc:red", "xc:red", "xc:blue"]);
    convertir(&repetido, "webp", &d.path().join("rep"));
}

#[test]
fn nombres_con_signos_raros() {
    let d = tempfile::tempdir().unwrap();
    let origen = d.path().join("foto [1] 100% ñ.png");
    fs::rename(png_con_alfa(d.path(), "8"), &origen).unwrap();
    let r = convertir(&origen, "webp", &d.path().join("sal [2] %d"));
    assert_eq!(r.ruta.file_name().unwrap(), "foto [1] 100% ñ.webp");
}

#[test]
fn archivos_cortados_se_rechazan_sin_dejar_rastro() {
    let d = tempfile::tempdir().unwrap();
    let salida = d.path().join("salida");
    thread::scope(|h| {
        for f in ["png", "jpg", "psd", "webp", "gif"] {
            let (d, salida) = (d.path(), &salida);
            h.spawn(move || {
                let entero = crear(d, &format!("c.{f}"), &["-size", "200x150", "plasma:fractal", "-depth", "8"]);
                let datos = fs::read(&entero).unwrap();
                fs::write(&entero, &datos[..datos.len() * 6 / 10]).unwrap();
                let destinos: &[&str] = if f == "jpg" { &["png", "pdf"] } else { &["tiff"] };
                for a in destinos {
                    let e = Conversor::default().convertir(&entero, por_id(a).unwrap(), salida, &ctx()).unwrap_err();
                    assert!(matches!(e, Error::Motor { .. }), "{f}: {e:?}");
                    assert!(e.to_string().contains("dañada"), "{f}: {e}");
                }
            });
        }
    });
    assert!(vacia(&salida));
}

#[test]
fn jpg_a_pdf_guarda_los_bytes_originales_y_gira_segun_exif() {
    let d = tempfile::tempdir().unwrap();
    // Guardada apaisada, con la izquierda roja; la orientación 6 la pone de pie, rojo arriba.
    let plano = crear(d.path(), "p.jpg", &["-size", "30x40", "xc:red", "xc:blue", "+append", "-quality", "92"]);
    let datos = fs::read(&plano).unwrap();
    let mut exif = b"\xFF\xE1\x00\x22Exif\0\0II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0".to_vec();
    let mut girado = datos[..2].to_vec();
    girado.append(&mut exif);
    girado.extend_from_slice(&datos[2..]);
    let origen = d.path().join("girada.jpg");
    fs::write(&origen, &girado).unwrap();

    let r = convertir(&origen, "pdf", &d.path().join("pdf"));
    let pdf = fs::read(&r.ruta).unwrap();
    assert!(pdf.windows(girado.len()).any(|w| w == girado), "el JPG no está tal cual");

    let png = convertir(&r.ruta, "png", &d.path().join("png")).ruta;
    let dims = medidas(&png);
    let (w, h) = dims.trim_end_matches(';').split_once('x').unwrap();
    let (w, h): (u32, u32) = (w.parse().unwrap(), h.parse().unwrap());
    assert!(h > w, "debe quedar de pie: {dims}");
    let punto = |y: u32| magick(&[&s(&png), "-format", &format!("%[fx:p{{{},{y}}}.r>0.8] %[fx:p{{{},{y}}}.b>0.8]", w / 2, w / 2), "info:"]);
    assert_eq!((punto(h / 4), punto(h * 3 / 4)), ("1 0".into(), "0 1".into()));

    // Ese mismo JPG a PNG también sale de pie.
    let directo = convertir(&origen, "png", &d.path().join("directo")).ruta;
    assert_eq!(medidas(&directo), "40x60;");
    assert_eq!(fs::read(&origen).unwrap(), girado);
}

#[test]
fn jpg_en_gris_y_cmyk_a_pdf_y_cmyk_a_png() {
    let d = tempfile::tempdir().unwrap();
    let gris = crear(d.path(), "g.jpg", &["-size", "20x20", "gradient:", "-colorspace", "Gray"]);
    convertir(&gris, "pdf", &d.path().join("g"));
    let cmyk = crear(d.path(), "k.jpg", &["-size", "20x20", "xc:red", "-colorspace", "CMYK"]);
    let pdf = convertir(&cmyk, "pdf", &d.path().join("k")).ruta;
    for r in [convertir(&pdf, "png", &d.path().join("kr")).ruta, convertir(&cmyk, "png", &d.path().join("kp")).ruta] {
        let rojo = magick(&[&s(&r), "-format", "%[fx:p{5,5}.r>0.8] %[fx:p{5,5}.g<0.3] %[fx:p{5,5}.b<0.3]", "info:"]);
        assert_eq!(rojo, "1 1 1", "{}", r.display());
    }
}

#[test]
fn grises_paleta_y_blanco_y_negro_a_todas_las_salidas() {
    let d = tempfile::tempdir().unwrap();
    let casos: [(&str, &[&str]); 4] = [
        ("gris", &["-size", "33x17", "gradient:", "-depth", "16", "-define", "png:color-type=0"]),
        ("grisalfa", &["-size", "33x17", "gradient:none-gray40", "-define", "png:color-type=4"]),
        ("paleta", &["-size", "33x17", "xc:red", "xc:blue", "+append", "-resize", "33x17!", "-colors", "2", "-type", "Palette"]),
        ("bn", &["-size", "33x17", "pattern:checkerboard", "-monochrome", "-type", "Bilevel"]),
    ];
    thread::scope(|h| {
        for (nombre, args) in casos {
            let origen = crear(d.path(), &format!("{nombre}.png"), args);
            let d = d.path();
            h.spawn(move || {
                for a in SALIDAS.iter().filter(|a| **a != "png") {
                    convertir(&origen, a, &d.join(format!("{nombre}-{a}")));
                }
            });
        }
    });
}

#[test]
fn tiff_de_varias_paginas_e_icono_de_varios_tamanos() {
    let d = tempfile::tempdir().unwrap();
    let tiff = crear(d.path(), "p.tiff", &["-size", "30x20", "xc:red", "-size", "20x40", "xc:blue"]);
    for a in ["gif", "webp", "pdf"] {
        assert_eq!(convertir(&tiff, a, &d.path().join(a)).archivos, 1, "{a}");
    }
    assert_eq!(convertir(&tiff, "jpg", &d.path().join("jpg")).archivos, 2);
    let ico = crear(d.path(), "i.ico", &["-size", "16x16", "xc:red", "-size", "48x48", "xc:blue", "-size", "32x32", "xc:lime"]);
    assert_eq!(medidas(&convertir(&ico, "png", &d.path().join("ico")).ruta), "48x48;");
}

#[test]
fn animacion_con_transparencia_no_deja_estela() {
    let d = tempfile::tempdir().unwrap();
    // Un cuadrado que se mueve sobre fondo transparente.
    let origen = crear(
        d.path(),
        "mueve.gif",
        &["-delay", "10", "-dispose", "Background", "-size", "30x20", "xc:none", "-fill", "red", "-draw", "rectangle 0,0 5,5",
          "(", "-size", "30x20", "xc:none", "-fill", "red", "-draw", "rectangle 20,10 25,15", ")"],
    );
    for a in ["webp", "tiff"] {
        let r = convertir(&origen, a, &d.path().join(a));
        let vuelta = convertir(&r.ruta, "png", &d.path().join(format!("de-{a}")));
        let segundo = vuelta.ruta.join("mueve - 2.png");
        assert_eq!(magick(&[&s(&segundo), "-format", "%[fx:p{2,2}.a] %[fx:p{22,12}.a]", "info:"]), "0 1", "{a}");
    }
}

/// Líneas diagonales suavizadas y transparencias: RSVG las calcula con decimales.
const SVG_SUAVE: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"40mm\" height=\"30mm\" viewBox=\"0 0 40 30\">\
    <path d=\"M1 1L39 28M3 29L20 2\" stroke=\"#c33\" stroke-width=\"0.7\" fill=\"none\" stroke-opacity=\"0.8\"/>\
    <circle cx=\"20\" cy=\"15\" r=\"9\" fill=\"#27a\" fill-opacity=\"0.4\"/></svg>";

#[test]
fn svg_con_bordes_suaves_pasa_la_comprobacion_exacta() {
    let d = tempfile::tempdir().unwrap();
    let origen = d.path().join("suave.svg");
    fs::write(&origen, SVG_SUAVE).unwrap();
    for a in ["png", "webp", "tiff", "dtf"] {
        convertir(&origen, a, &d.path().join(a));
    }
}

/// «densidad en x, densidad en y, unidad»
fn densidad(p: &Path) -> (f64, String) {
    let t = magick(&["identify", "-format", "%x %y %U", &s(p)]);
    let v: Vec<&str> = t.split_whitespace().collect();
    assert_eq!(v[0], v[1], "{t}");
    (v[0].parse().unwrap(), v[2].to_string())
}

fn ppp(p: &Path) -> f64 {
    let (d, unidad) = densidad(p);
    if unidad == "PixelsPerCentimeter" { d * 2.54 } else { d }
}

fn es_de_300_ppp(p: &Path) {
    let ppp = ppp(p);
    assert!((ppp - 300.0).abs() < 0.1, "{ppp}");
    let bytes = fs::read(p).unwrap();
    assert!(bytes.windows(4).any(|w| w == b"pHYs") && bytes.windows(4).any(|w| w == b"iCCP" || w == b"sRGB"));
    assert_eq!(magick(&["identify", "-format", "%[colorspace] %z", &s(p)]), "sRGB 8");
}

#[test]
fn dtf_conserva_pixeles_y_transparencia_a_300_ppp() {
    let d = tempfile::tempdir().unwrap();
    let origen = png_con_alfa(d.path(), "8");
    let r = convertir(&origen, "dtf", &d.path().join("dtf"));
    assert_eq!(r.ruta.file_name().unwrap(), "alfa8.png");
    assert_eq!(medidas(&r.ruta), "40x30;");
    assert_eq!(diferencia(&s(&origen), &s(&r.ruta)), 0.0);
    es_de_300_ppp(&r.ruta);

    // Un JPG en CMYK sale en RGB sin perder el color.
    let cmyk = crear(d.path(), "k.jpg", &["-size", "20x20", "xc:red", "-colorspace", "CMYK"]);
    let r = convertir(&cmyk, "dtf", &d.path().join("cmyk")).ruta;
    es_de_300_ppp(&r);
    let rojo = magick(&[&s(&r), "-format", "%[fx:p{5,5}.r>0.8] %[fx:p{5,5}.g<0.3] %[fx:p{5,5}.b<0.3]", "info:"]);
    assert_eq!(rojo, "1 1 1");

    // Los grises también salen en RGB.
    let gris = crear(d.path(), "g.png", &["-size", "20x20", "gradient:", "-colorspace", "Gray"]);
    let r = convertir(&gris, "dtf", &d.path().join("gris")).ruta;
    es_de_300_ppp(&r);

    // Cada cuadro, un archivo.
    let tiff = crear(d.path(), "p.tiff", &["-size", "30x20", "xc:red", "-size", "20x40", "xc:blue"]);
    let r = convertir(&tiff, "dtf", &d.path().join("tiff"));
    assert_eq!(r.archivos, 2);
    assert!(r.ruta.join("p - 2.png").is_file());
}

#[test]
fn dtf_desde_svg_a_su_medida_real() {
    let d = tempfile::tempdir().unwrap();
    // Grande: manda la medida real, 300 mm a 300 ppp son 3543 píxeles.
    // Pequeño: al menos 3000 píxeles en el lado largo, con más resolución y no más tamaño.
    for (mm, px) in [(300, 3543.0), (40, 3000.0)] {
        let origen = d.path().join(format!("d{mm}.svg"));
        fs::write(&origen, SVG_SUAVE.replace("width=\"40mm\" height=\"30mm\"", &format!("width=\"{mm}mm\" height=\"{}mm\"", mm * 3 / 4))).unwrap();
        let r = convertir(&origen, "dtf", &d.path().join(format!("de{mm}"))).ruta;
        let dims = medidas(&r);
        let w: f64 = dims.split('x').next().unwrap().parse().unwrap();
        assert!((w - px).abs() < 40.0, "{mm} mm: {dims}");
        let impreso = w / ppp(&r) * 25.4;
        assert!((impreso - f64::from(mm)).abs() < 0.3, "{mm} mm se imprimirían como {impreso}");
        assert_eq!(magick(&[&s(&r), "-format", "%[fx:p{5,100}.a]", "info:"]), "0");
    }
}

//! Dibujos vectoriales con LibreOffice real. Cada arranque tarda unos segundos, así que se agrupan.
mod comun;

use comun::{convertir, ctx};
use nucleo::{Conversor, Error, por_id};
use std::{
    fs,
    path::{Path, PathBuf},
};

fn magick(args: &[&str]) -> String {
    comun::motor("imagemagick/magick.exe", args)
}

fn s(p: &Path) -> &str {
    p.to_str().unwrap()
}

fn escribir(dir: &Path, nombre: &str, datos: impl AsRef<[u8]>) -> PathBuf {
    let p = dir.join(nombre);
    fs::write(&p, datos).unwrap();
    p
}

/// 80 x 50 mm sin ninguna simetría, para notar recortes, giros y espejos.
fn dibujo(extra: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\
         <svg xmlns=\"http://www.w3.org/2000/svg\" width=\"80mm\" height=\"50mm\" viewBox=\"0 0 80 50\">\
         <defs><linearGradient id=\"g\"><stop offset=\"0\" stop-color=\"#f00\"/><stop offset=\"1\" stop-color=\"#00f\"/></linearGradient></defs>\
         <rect x=\"0\" y=\"0\" width=\"30\" height=\"20\" fill=\"url(#g)\"/>\
         <circle cx=\"65\" cy=\"35\" r=\"15\" fill=\"#0a0\" fill-opacity=\"0.5\"/>\
         <path d=\"M0 50 L30 50 L0 28 Z\" fill=\"#fc0\" stroke=\"#000\" stroke-width=\"1\"/>\
         <text x=\"35\" y=\"12\" font-family=\"Arial\" font-size=\"8\">Hola ñ</text>{extra}</svg>"
    )
}

/// Medida de cualquier imagen o dibujo que ImageMagick sepa pintar.
fn medidas(p: &Path) -> (f64, f64) {
    let t = magick(&["identify", "-format", "%w %h\n", s(p)]);
    let (w, h) = t.lines().next().unwrap().split_once(' ').unwrap();
    (w.parse().unwrap(), h.parse().unwrap())
}

/// Sobre blanco y a 5 píxeles por milímetro, para comparar dibujos de 80 x 50.
fn normalizar(origen: &str, destino: &Path) {
    magick(&[origen, "-background", "white", "-flatten", "-resize", "400x250!", "-depth", "8", &format!("png24:{}", s(destino))]);
}

fn color(png: &Path, x_mm: f64, y_mm: f64) -> [f64; 3] {
    let p = format!("p{{{},{}}}", (x_mm * 5.0) as u32, (y_mm * 5.0) as u32);
    let t = magick(&[s(png), "-format", &format!("%[fx:{p}.r] %[fx:{p}.g] %[fx:{p}.b]"), "info:"]);
    let v: Vec<f64> = t.split_whitespace().map(|x| x.parse().unwrap()).collect();
    [v[0], v[1], v[2]]
}

/// Cada figura está en su sitio y lo que era blanco sigue blanco.
fn comprobar_dibujo(png: &Path, que: &str) {
    let [r, _, b] = color(png, 4.0, 10.0);
    assert!(r > 0.6 && b < 0.4, "{que}: izquierda del degradado {r} {b}");
    let [r, _, b] = color(png, 27.0, 10.0);
    assert!(b > 0.6 && r < 0.4, "{que}: derecha del degradado {r} {b}");
    let [r, g, b] = color(png, 65.0, 35.0);
    assert!(g > r + 0.2 && g > b + 0.2, "{que}: círculo {r} {g} {b}");
    let [r, g, b] = color(png, 75.0, 40.0);
    assert!(g > r + 0.2 && g > b + 0.2, "{que}: borde derecho del círculo {r} {g} {b}");
    let [r, g, b] = color(png, 6.0, 44.0);
    assert!(r > 0.8 && g > 0.6 && b < 0.3, "{que}: triángulo {r} {g} {b}");
    for (x, y) in [(75.0, 5.0), (40.0, 40.0), (25.0, 30.0)] {
        assert_eq!(color(png, x, y), [1.0, 1.0, 1.0], "{que}: ({x},{y}) debía ser blanco");
    }
}

fn parecidos(a: &Path, b: &Path, que: &str) {
    let o = std::process::Command::new(comun::motores().join("imagemagick/magick.exe"))
        .args(["compare", "-metric", "RMSE", s(a), s(b), "null:"])
        .output()
        .unwrap();
    let t = String::from_utf8_lossy(&o.stderr);
    let n: f64 = t.split(['(', ')']).nth(1).and_then(|x| x.parse().ok()).unwrap_or_else(|| panic!("{que}: {t}"));
    assert!(n < 0.12, "{que}: diferencia {n}");
}

#[test]
fn svg_a_todas_las_salidas_y_de_vuelta() {
    let d = tempfile::tempdir().unwrap();
    let magenta = d.path().join("fuera.png");
    magick(&["-size", "50x50", "xc:magenta", s(&magenta)]);
    let url = format!("file:///{}", s(&magenta).replace('\\', "/"));
    let externo = format!("<image href=\"{url}\" x=\"40\" y=\"20\" width=\"8\" height=\"8\"/><image href=\"fuera.png\" x=\"40\" y=\"32\" width=\"8\" height=\"8\"/>");
    // Nombre con los signos que confunden a los programas.
    let origen = escribir(d.path(), "logo [1] 100% ñ.svg", dibujo(&externo));
    let antes = fs::read(&origen).unwrap();

    let referencia = d.path().join("ref.png");
    let limpio = escribir(d.path(), "limpio.svg", dibujo(""));
    normalizar(&format!("rsvg:{}", s(&limpio)), &referencia);
    comprobar_dibujo(&referencia, "referencia");

    let salida = |a: &str| convertir(&origen, a, &d.path().join(a)).ruta;
    let [pdf, eps, emf, wmf, odg] = ["pdf", "eps", "emf", "wmf", "odg"].map(salida);
    assert_eq!(pdf.file_name().unwrap(), "logo [1] 100% ñ.pdf");

    let ver = |origen: &Path, nombre: &str| {
        let p = d.path().join(format!("{nombre}.png"));
        normalizar(s(origen), &p);
        p
    };
    // PDF: se pinta con PDFium, a otra resolución que la referencia.
    let de_pdf = convertir(&pdf, "png", &d.path().join("de-pdf")).ruta;
    let (w, h) = medidas(&de_pdf);
    assert!((w - 945.0).abs() < 4.0 && (h - 591.0).abs() < 4.0, "80 x 50 mm a 300 ppp: {w}x{h}");
    let v = ver(&de_pdf, "v-pdf");
    comprobar_dibujo(&v, "pdf");
    parecidos(&referencia, &v, "pdf");
    let todo = magick(&[s(&v), "-fill", "black", "+opaque", "#ff00ff", "-fill", "white", "-opaque", "#ff00ff", "-format", "%[fx:mean]", "info:"]);
    assert_eq!(todo.trim(), "0", "se cargó una imagen de fuera");

    let texto = String::from_utf8_lossy(&fs::read(&eps).unwrap()).into_owned();
    assert!(texto.starts_with("%!PS-Adobe") && texto.trim_end().ends_with("%%EOF"));
    let caja = texto.lines().find(|l| l.starts_with("%%BoundingBox:")).unwrap();
    assert_eq!(caja, "%%BoundingBox: 0 0 227 142", "80 x 50 mm en puntos");

    // EMF y ODG vuelven a abrirse con LibreOffice y salen igual.
    for (archivo, nombre) in [(&emf, "de-emf"), (&odg, "de-odg")] {
        let p = convertir(archivo, "png", &d.path().join(nombre)).ruta;
        let (w, h) = medidas(&p);
        assert!((w / h - 1.6).abs() < 0.03, "{nombre}: {w}x{h}");
        comprobar_dibujo(&ver(&p, &format!("v-{nombre}")), nombre);
    }
    let svg = convertir(&wmf, "svg", &d.path().join("de-wmf")).ruta;
    let t = fs::read_to_string(&svg).unwrap();
    let ancho: f64 = t.split_once("width=\"").unwrap().1.split_once("mm\"").unwrap().0.parse().unwrap();
    assert!((ancho - 80.0).abs() < 1.0, "WMF de 80 mm: {ancho}");
    comprobar_dibujo(&ver(&svg, "v-wmf"), "wmf");

    assert_eq!(fs::read(&origen).unwrap(), antes);
}

/// Pares «código valor» de una entidad DXF.
fn dxf(entidades: &str, bloques: &str) -> String {
    let texto = format!(
        "0 SECTION 2 HEADER 9 $INSUNITS 70 4 0 ENDSEC 0 SECTION 2 BLOCKS {bloques} 0 ENDSEC 0 SECTION 2 ENTITIES {entidades} 0 ENDSEC 0 EOF"
    );
    texto.split_whitespace().collect::<Vec<_>>().join("\r\n") + "\r\n"
}

#[test]
fn dxf_completo_con_su_medida_real() {
    let d = tempfile::tempdir().unwrap();
    // De x=-20 a 100 y de y=-10 a 60 (mm), con parte en negativo.
    let plano = dxf(
        "0 LINE 8 0 10 -20 20 -10 11 100 21 -10 \
         0 CIRCLE 8 0 62 1 10 0 20 30 40 15 \
         0 ARC 8 0 10 60 20 20 40 20 50 0 51 90 \
         0 LWPOLYLINE 8 0 90 4 70 1 10 70 20 40 10 100 20 40 42 1.0 10 100 20 60 42 0 10 70 20 60 \
         0 TEXT 8 0 10 20 20 45 40 6 1 Pieza \
         0 INSERT 8 0 2 MARCA 10 30 20 0 50 90",
        "0 BLOCK 2 MARCA 10 0 20 0 0 LINE 8 0 10 0 20 0 11 10 21 0 0 ENDBLK",
    );
    let origen = escribir(d.path(), "plano.dxf", plano);
    let svg = convertir(&origen, "svg", &d.path().join("svg")).ruta;
    let t = fs::read_to_string(&svg).unwrap();
    let medida = |n: &str| -> f64 { t.split_once(&format!("{n}=\"")).unwrap().1.split_once("mm\"").unwrap().0.parse().unwrap() };
    // La semicircunferencia de la polilínea llega a x=110.
    let (w, h) = (medida("width"), medida("height"));
    assert!((w - 130.0).abs() < 0.8 && (h - 70.25).abs() < 0.8, "{w} x {h} mm");

    let png = convertir(&origen, "png", &d.path().join("png")).ruta;
    let pdf = convertir(&origen, "pdf", &d.path().join("pdf")).ruta;
    let de_pdf = convertir(&pdf, "png", &d.path().join("de-pdf")).ruta;
    let (w, h) = medidas(&de_pdf);
    assert!((w - 1535.0).abs() < 12.0 && (h - 830.0).abs() < 12.0, "130 x 70 mm a 300 ppp: {w}x{h}");

    for (p, que) in [(&png, "png"), (&de_pdf, "pdf")] {
        let v = d.path().join(format!("v-{que}.png"));
        // 8 píxeles por mm, con (-20, 60) del plano en la esquina.
        magick(&[s(p), "-background", "white", "-flatten", "-resize", "1040x560!", s(&v)]);
        // Lo más oscuro en un cuadro de 2 x 2 mm alrededor de un punto del plano.
        let tinta = |x: f64, y: f64| {
            let zona = format!("16x16+{}+{}", ((x + 20.0) * 8.0 - 8.0).clamp(0.0, 1024.0) as u32, ((60.0 - y) * 8.0 - 8.0).clamp(0.0, 544.0) as u32);
            let m: f64 = magick(&[s(&v), "-crop", &zona, "+repage", "-colorspace", "Gray", "-format", "%[fx:minima]", "info:"]).parse().unwrap();
            m < 0.8
        };
        for (x, y, donde) in [
            (-20.0, -10.0, "inicio de la línea"),
            (100.0, -10.0, "fin de la línea"),
            (-15.0, 30.0, "círculo"),
            (74.14, 34.14, "arco"),
            (110.0, 50.0, "curva de la polilínea"),
            (30.0, 5.0, "bloque girado"),
        ] {
            assert!(tinta(x, y), "{que}: falta {donde}");
        }
        assert!(!tinta(70.0, 30.0), "{que}: el arco se cerró con una cuerda");
        assert!(!tinta(50.0, 10.0), "{que}: hay algo donde no debía");
        assert!(tinta(23.0, 47.0) || tinta(21.0, 49.0), "{que}: falta el texto");
    }

    // Lo que no se sabe dibujar no se omite en silencio.
    let con_relleno = escribir(d.path(), "h.dxf", dxf("0 LINE 8 0 10 0 20 0 11 1 21 1 0 HATCH 8 0", ""));
    let e = Conversor::default().convertir(&con_relleno, por_id("svg").unwrap(), &d.path().join("h"), &ctx()).unwrap_err();
    assert!(e.detalle().unwrap().contains("HATCH"), "{e}");
}

#[test]
fn ai_se_trata_como_pdf() {
    let d = tempfile::tempdir().unwrap();
    let svg = escribir(d.path(), "a.svg", dibujo(""));
    let pdf = convertir(&svg, "pdf", &d.path().join("pdf")).ruta;
    let ai = d.path().join("logo.ai");
    fs::copy(&pdf, &ai).unwrap();
    let copia = convertir(&ai, "pdf", &d.path().join("copia")).ruta;
    assert_eq!(fs::read(copia).unwrap(), fs::read(&pdf).unwrap());
    let png = convertir(&ai, "png", &d.path().join("png")).ruta;
    let v = d.path().join("v.png");
    normalizar(s(&png), &v);
    comprobar_dibujo(&v, "ai");
}

#[test]
fn varias_paginas_no_se_pierden() {
    let d = tempfile::tempdir().unwrap();
    let ns = "urn:oasis:names:tc:opendocument:xmlns";
    let pagina = |n: u32, ancho: u32| {
        format!("<draw:page draw:name=\"p{n}\" draw:master-page-name=\"M\"><draw:rect svg:x=\"{n}cm\" svg:y=\"1cm\" svg:width=\"{ancho}cm\" svg:height=\"2cm\"/></draw:page>")
    };
    let fodg = escribir(
        d.path(),
        "dos.fodg",
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?><office:document xmlns:office=\"{ns}:office:1.0\" xmlns:style=\"{ns}:style:1.0\" \
             xmlns:draw=\"{ns}:drawing:1.0\" xmlns:svg=\"{ns}:svg-compatible:1.0\" office:version=\"1.3\" \
             office:mimetype=\"application/vnd.oasis.opendocument.graphics\"><office:styles/><office:master-styles>\
             <style:master-page style:name=\"M\"/></office:master-styles><office:body><office:drawing>{}{}</office:drawing>\
             </office:body></office:document>",
            pagina(1, 3),
            pagina(2, 6)
        ),
    );
    let perfil = format!("-env:UserInstallation=file:///{}", s(&d.path().join("perfil")).replace('\\', "/"));
    comun::motor("libreoffice/program/soffice.com", &["--headless", &perfil, "--convert-to", "odg", "--outdir", s(d.path()), s(&fodg)]);
    let odg = d.path().join("dos.odg");

    let r = convertir(&odg, "svg", &d.path().join("svg"));
    assert_eq!(r.archivos, 2);
    // El borde por defecto de LibreOffice suma 1,06 mm.
    let ancho = |n: u32| -> f64 {
        let t = fs::read_to_string(r.ruta.join(format!("dos - {n}.svg"))).unwrap();
        t.split_once("width=\"").unwrap().1.split_once("mm\"").unwrap().0.parse().unwrap()
    };
    assert!((ancho(1) - 31.1).abs() < 0.3 && (ancho(2) - 61.1).abs() < 0.3, "{} {}", ancho(1), ancho(2));
    let pdf = convertir(&odg, "pdf", &d.path().join("pdf")).ruta;
    assert_eq!(convertir(&pdf, "png", &d.path().join("png")).archivos, 2);
}

#[test]
fn lo_danado_o_en_blanco_se_rechaza_sin_dejar_restos() {
    let d = tempfile::tempdir().unwrap();
    let mut emf = vec![0u8; 200];
    emf[0] = 1;
    emf[4] = 108;
    emf[40..44].copy_from_slice(b" EMF");
    for (nombre, datos, a) in [
        ("basura.emf", emf, "svg"),
        ("blanco.svg", b"<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10mm\" height=\"10mm\"/>".to_vec(), "pdf"),
        ("roto.svg", b"<svg xmlns=\"http://www.w3.org/2000/svg\"><rect".to_vec(), "pdf"),
        ("cortado.dxf", b"0\nSECTION\n2\nENTITIES\n0\nLINE\n".to_vec(), "svg"),
    ] {
        let origen = escribir(d.path(), nombre, datos);
        let salida = d.path().join(format!("de-{nombre}"));
        let e = Conversor::default().convertir(&origen, por_id(a).unwrap(), &salida, &ctx()).unwrap_err();
        assert!(matches!(e, Error::Motor { .. }), "{nombre}: {e:?}");
        assert!(e.to_string().starts_with("No pude abrir este dibujo"), "{nombre}: {e}");
        assert!(fs::read_dir(&salida).unwrap().next().is_none(), "{nombre} dejó restos");
    }
}

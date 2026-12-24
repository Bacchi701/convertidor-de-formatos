//! Conversiones desde PDF con el PDFium real.
mod comun;

use comun::{convertir, ctx};
use nucleo::{Conversor, Error, por_id};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    thread,
};

/// PDF mínimo: una página por texto, cada una 36 puntos más ancha que la anterior.
fn crear_pdf(ruta: &Path, textos: &[&str], extra_trailer: &str) {
    let n = textos.len();
    let hijos: String = (0..n).map(|i| format!("{} 0 R ", 4 + 2 * i)).collect();
    let mut objetos = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        format!("<< /Type /Pages /Kids [{hijos}] /Count {n} >>").into_bytes(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".to_vec(),
    ];
    for (i, texto) in textos.iter().enumerate() {
        objetos.push(
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {} 72] /Resources << /Font << /F1 3 0 R >> >> /Contents {} 0 R >>",
                144 + 36 * i,
                5 + 2 * i
            )
            .into_bytes(),
        );
        // WinAnsi coincide con Latin-1 en las letras acentuadas.
        let mut dibujo = b"BT /F1 12 Tf 10 30 Td (".to_vec();
        dibujo.extend(texto.chars().map(|c| c as u8));
        dibujo.extend_from_slice(b") Tj ET");
        let mut o = format!("<< /Length {} >>\nstream\n", dibujo.len()).into_bytes();
        o.extend(dibujo);
        o.extend_from_slice(b"\nendstream");
        objetos.push(o);
    }
    let mut v = b"%PDF-1.7\n".to_vec();
    let mut pos = Vec::new();
    for (i, o) in objetos.iter().enumerate() {
        pos.push(v.len());
        v.extend(format!("{} 0 obj\n", i + 1).bytes());
        v.extend(o);
        v.extend_from_slice(b"\nendobj\n");
    }
    let xref = v.len();
    v.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objetos.len() + 1).bytes());
    for p in pos {
        v.extend(format!("{p:010} 00000 n \n").bytes());
    }
    v.extend(format!("trailer\n<< /Size {} /Root 1 0 R {extra_trailer} >>\nstartxref\n{xref}\n%%EOF\n", objetos.len() + 1).bytes());
    fs::write(ruta, v).unwrap();
}

fn medidas(p: &Path) -> String {
    comun::motor("imagemagick/magick.exe", &["identify", "-format", "%wx%h;", p.to_str().unwrap()])
}

fn archivos(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<_> = fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).collect();
    v.sort();
    v
}

#[test]
fn varias_paginas_salen_en_orden_y_a_300_ppp() {
    let d = tempfile::tempdir().unwrap();
    let origen = d.path().join("varias [1] 100% ñ.pdf");
    crear_pdf(&origen, &["uno", "dos", "tres"], "");
    let antes = fs::read(&origen).unwrap();
    thread::scope(|h| {
        for a in ["png", "jpg", "webp", "tiff", "bmp"] {
            let (origen, d) = (&origen, d.path());
            h.spawn(move || {
                let r = convertir(origen, a, &d.join(a));
                assert_eq!(r.archivos, 3);
                let dims: Vec<_> = archivos(&r.ruta).iter().map(|p| medidas(p)).collect();
                assert_eq!(dims, ["600x300;", "750x300;", "900x300;"], "{a}");
            });
        }
    });
    assert_eq!(fs::read(&origen).unwrap(), antes);
}

#[test]
fn una_pagina_da_un_archivo_con_fondo_blanco_y_avisa_el_avance() {
    let d = tempfile::tempdir().unwrap();
    let origen = d.path().join("una.pdf");
    crear_pdf(&origen, &["hola"], "");
    let avances = Arc::new(Mutex::new(Vec::new()));
    let copia = avances.clone();
    let mut c = ctx();
    c.progreso = Box::new(move |p| copia.lock().unwrap().push(p));
    let r = Conversor::default().convertir(&origen, por_id("png").unwrap(), &d.path().join("s"), &c).unwrap();
    assert_eq!(r.ruta.file_name().unwrap(), "una.png");
    assert_eq!(*avances.lock().unwrap(), [Some(1.0)]);
    let esquina = comun::motor("imagemagick/magick.exe", &[r.ruta.to_str().unwrap(), "-format", "%[fx:p{0,0}.r] %[fx:mean<1]", "info:"]);
    assert_eq!(esquina, "1 1");
}

#[test]
fn texto_con_acentos_y_lineas_de_windows() {
    let d = tempfile::tempdir().unwrap();
    let origen = d.path().join("t.pdf");
    crear_pdf(&origen, &["Canción número uno", "Señor: ¿qué?"], "");
    let r = convertir(&origen, "txt", &d.path().join("s"));
    assert_eq!(fs::read(&r.ruta).unwrap(), "Canción número uno\r\n\r\nSeñor: ¿qué?\r\n".as_bytes());
}

#[test]
fn errores_claros_y_sin_dejar_rastro() {
    let d = tempfile::tempdir().unwrap();
    let salida = d.path().join("salida");
    let fallo = |origen: &Path, a: &str| {
        let e = Conversor::default().convertir(origen, por_id(a).unwrap(), &salida, &ctx()).unwrap_err();
        assert!(matches!(e, Error::Motor { .. } | Error::Cancelado), "{e:?}");
        e.to_string()
    };

    let escaneado = d.path().join("escaneado.pdf");
    crear_pdf(&escaneado, &[""], "");
    assert!(fallo(&escaneado, "txt").contains("imagen escaneada"));

    // Cifrado estándar con claves que no corresponden a la contraseña vacía.
    let clave = d.path().join("clave.pdf");
    let cadena = "41".repeat(32);
    let cifrado = format!("/ID [<41414141> <41414141>] /Encrypt << /Filter /Standard /V 1 /R 2 /P -4 /O <{cadena}> /U <{cadena}> >>");
    crear_pdf(&clave, &["secreto"], &cifrado);
    assert!(fallo(&clave, "png").contains("contraseña"));
    assert!(fallo(&clave, "txt").contains("contraseña"));

    let roto = d.path().join("roto.pdf");
    crear_pdf(&roto, &["uno", "dos"], "");
    let datos = fs::read(&roto).unwrap();
    fs::write(&roto, &datos[..datos.len() / 2]).unwrap();
    assert!(fallo(&roto, "png").contains("dañado"));
    fs::write(&roto, "%PDF-1.7\nbasura").unwrap();
    assert!(fallo(&roto, "png").contains("dañado"));

    let bueno = d.path().join("bueno.pdf");
    crear_pdf(&bueno, &["uno"], "");
    let c = ctx();
    c.cancelar.store(true, std::sync::atomic::Ordering::Relaxed);
    assert!(matches!(
        Conversor::default().convertir(&bueno, por_id("png").unwrap(), &salida, &c),
        Err(Error::Cancelado)
    ));
    assert!(fs::read_dir(&salida).map_or(true, |mut x| x.next().is_none()));
}

#[test]
fn pdf_e_illustrator_a_dtf_con_fondo_transparente_y_su_tamano() {
    let d = tempfile::tempdir().unwrap();
    // A mano: 2 × 1 pulgadas, un cuadro rojo y otro blanco sobre fondo sin pintar.
    let dibujo = "1 0 0 rg 14.4 14.4 43.2 43.2 re f 1 1 1 rg 86.4 14.4 43.2 43.2 re f";
    let objetos = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 144 72] /Contents 4 0 R >>".to_string(),
        format!("<< /Length {} >>\nstream\n{dibujo}\nendstream", dibujo.len()),
    ];
    let mut texto = String::from("%PDF-1.4\n");
    let mut tabla = String::from("xref\n0 5\n0000000000 65535 f \n");
    for (i, o) in objetos.iter().enumerate() {
        tabla += &format!("{:010} 00000 n \n", texto.len());
        texto += &format!("{} 0 obj\n{o}\nendobj\n", i + 1);
    }
    let inicio = texto.len();
    texto += &format!("{tabla}trailer\n<< /Size 5 /Root 1 0 R >>\nstartxref\n{inicio}\n%%EOF\n");
    let pdf = d.path().join("logo.pdf");
    std::fs::write(&pdf, texto).unwrap();
    let ai = d.path().join("diseño.ai");
    std::fs::copy(&pdf, &ai).unwrap();
    for origen in [&pdf, &ai] {
        let r = comun::convertir(origen, "dtf", d.path()).ruta;
        assert_eq!(r.extension().unwrap(), "png");
        let datos = comun::motor("imagemagick/magick.exe", &[
            r.to_str().unwrap(), "-format",
            "%w %h %[fx:round(resolution.x*2.54)] %[fx:p{2,2}.a] %[fx:p{w*0.25,h/2}.a] %[fx:p{w*0.25,h/2}.r] %[fx:p{w*0.25,h/2}.g] %[fx:p{w*0.75,h/2}.a]", "info:",
        ]);
        let n: Vec<f64> = datos.split_whitespace().map(|x| x.parse().unwrap()).collect();
        assert!((n[0] - 600.0).abs() <= 2.0 && (n[1] - 300.0).abs() <= 2.0, "{datos}");
        assert_eq!(&n[3..], [0.0, 1.0, 1.0, 0.0, 1.0], "{datos}");
    }
}

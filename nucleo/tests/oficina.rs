//! Documentos, hojas y presentaciones con LibreOffice y Pandoc reales.
//!
//! LibreOffice tarda varios segundos en cada conversión y va de una en una, así que la tabla con
//! todas sus parejas está marcada `#[ignore]`: `cargo test -p nucleo --test oficina -- --include-ignored`.
mod comun;

use nucleo::{Conversor, Error, detectar, motores, por_id};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};

const PANDOC: &str = "pandoc/pandoc.exe";

fn probar(origen: &Path, a: &str, dir: &Path) -> PathBuf {
    let r = comun::convertir(origen, a, dir).ruta;
    if r.is_file() {
        assert_eq!(detectar(&r).unwrap().id, a, "{} -> {a}", origen.display());
    }
    r
}

fn en_paralelo<T: Sync>(casos: &[T], f: impl Fn(&T) + Sync) {
    let siguiente = AtomicUsize::new(0);
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| {
                while let Some(c) = casos.get(siguiente.fetch_add(1, Ordering::Relaxed)) {
                    f(c);
                }
            });
        }
    });
}

fn escribir(dir: &Path, nombre: &str, datos: impl AsRef<[u8]>) -> PathBuf {
    let p = dir.join(nombre);
    fs::write(&p, datos).unwrap();
    p
}

/// Fabrica con Pandoc un documento con título, tabla y acentos.
fn con_pandoc(dir: &Path, id: &str) -> PathBuf {
    let md = escribir(dir, "base.md", "# Canción\n\nUn año, una piñata.\n\n| a | b |\n|---|---|\n| 1 | dos |\n");
    let p = dir.join(format!("muestra.{id}"));
    comun::motor(PANDOC, &["-s", md.to_str().unwrap(), "-o", p.to_str().unwrap()]);
    p
}

/// Texto de un resultado, sea del tipo que sea, leyéndolo con Pandoc.
fn texto_de(p: &Path) -> String {
    let de = match detectar(p).unwrap().id {
        "tex" => "latex",
        "md" => "markdown",
        "txt" => return fs::read_to_string(p).unwrap(),
        id => id,
    };
    comun::motor(PANDOC, &["-f", de, "-t", "plain", p.to_str().unwrap()])
}

fn imagen(dir: &Path, nombre: &str) {
    let p = dir.join(nombre);
    comun::motor("ffmpeg/bin/ffmpeg.exe", &["-v", "error", "-y", "-f", "lavfi", "-i", "color=red:size=8x8", "-frames:v", "1", p.to_str().unwrap()]);
}

// ZIP sin comprimir hecho a mano, para fabricar ODS de varias hojas y archivos dañados.
fn crc32(d: &[u8]) -> u32 {
    !d.iter().fold(!0u32, |mut c, &b| {
        c ^= u32::from(b);
        for _ in 0..8 {
            c = (c >> 1) ^ (0xedb8_8320 & (c & 1).wrapping_neg());
        }
        c
    })
}

fn zip(entradas: &[(&str, &str)]) -> Vec<u8> {
    let (mut v, mut central) = (Vec::new(), Vec::new());
    for (nombre, datos) in entradas {
        let mut comun = vec![20, 0, 0, 0, 0, 0, 0, 0, 0x21, 0x50];
        comun.extend(crc32(datos.as_bytes()).to_le_bytes());
        comun.extend((datos.len() as u32).to_le_bytes());
        comun.extend((datos.len() as u32).to_le_bytes());
        comun.extend((nombre.len() as u16).to_le_bytes());
        comun.extend([0, 0]);
        central.extend(b"PK\x01\x02\x14\x00");
        central.extend(&comun);
        central.extend([0; 10]);
        central.extend((v.len() as u32).to_le_bytes());
        central.extend(nombre.as_bytes());
        v.extend(b"PK\x03\x04");
        v.extend(&comun);
        v.extend(nombre.as_bytes());
        v.extend(datos.as_bytes());
    }
    let inicio = v.len() as u32;
    let n = (entradas.len() as u16).to_le_bytes();
    v.extend(&central);
    v.extend(b"PK\x05\x06\0\0\0\0");
    v.extend(n);
    v.extend(n);
    v.extend((central.len() as u32).to_le_bytes());
    v.extend(inicio.to_le_bytes());
    v.extend([0, 0]);
    v
}

fn ods(manifiesto_extra: &str, contenido_cifrado: Option<&str>) -> Vec<u8> {
    let hoja = |nombre: &str, valor: &str| {
        format!(
            r#"<table:table table:name="{nombre}"><table:table-row><table:table-cell office:value-type="string"><text:p>{valor}</text:p></table:table-cell></table:table-row></table:table>"#
        )
    };
    let hojas = [hoja("Zeta", "primera"), hoja("Año &amp; más", "00123"), hoja("Beta", "tercera")].concat();
    let contenido = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" office:version="1.3"><office:body><office:spreadsheet>{hojas}</office:spreadsheet></office:body></office:document-content>"#
    );
    let manifiesto = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><manifest:manifest xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0" manifest:version="1.3"><manifest:file-entry manifest:full-path="/" manifest:media-type="application/vnd.oasis.opendocument.spreadsheet"/><manifest:file-entry manifest:full-path="content.xml" manifest:media-type="text/xml">{manifiesto_extra}</manifest:file-entry></manifest:manifest>"#
    );
    zip(&[
        ("mimetype", "application/vnd.oasis.opendocument.spreadsheet"),
        ("content.xml", contenido_cifrado.unwrap_or(&contenido)),
        ("META-INF/manifest.xml", &manifiesto),
    ])
}

/// Las parejas que hace Pandoc (no usan LibreOffice).
#[test]
fn texto_todas_las_parejas_de_pandoc() {
    let d = tempfile::tempdir().unwrap();
    let mut muestras: Vec<PathBuf> = ["md", "html", "epub", "docx", "odt", "rtf", "tex"].iter().map(|id| con_pandoc(d.path(), id)).collect();
    muestras[0] = escribir(d.path(), "muestra.md", "# Canción\n\nUn año, una piñata.\n");
    let motores = motores::todos();
    let mut casos = Vec::new();
    for o in &muestras {
        let de = detectar(o).unwrap();
        for a in ["md", "html", "epub", "docx", "odt", "rtf", "tex", "txt"] {
            let a = por_id(a).unwrap();
            // Las que se queda Pandoc: las que no son de LibreOffice.
            let oficina = matches!((de.id, a.id), ("docx" | "odt" | "rtf", "docx" | "odt" | "rtf") | ("rtf", "html" | "txt") | ("odt", "txt"));
            if de != a && !oficina {
                assert!(motores.iter().any(|m| m.convierte(de, a)), "{} -> {}", de.id, a.id);
                casos.push((o, a.id));
            }
        }
    }
    en_paralelo(&casos, |(o, a)| {
        let de = detectar(o).unwrap().id;
        let r = probar(o, a, &d.path().join(format!("{de}-{a}")));
        let texto = texto_de(&r);
        assert!(texto.contains("piñata"), "{de} -> {a}: {texto}");
    });
}

#[test]
fn imagenes_locales_dentro_y_remotas_o_ajenas_fuera() {
    let d = tempfile::tempdir().unwrap();
    let c = d.path().join("carpeta ñ");
    fs::create_dir_all(c.join("fotos")).unwrap();
    imagen(&c.join("fotos"), "uno dos.png");
    imagen(d.path(), "ajena.png");
    let md = escribir(
        &c,
        "mi [1] 100% ñ.md",
        "![a](<fotos/uno dos.png>)\n\n![fuera](../ajena.png)\n\n![red](http://example.invalid/x.png)\n",
    );
    for (a, parte) in [("docx", "word/media/"), ("epub", "EPUB/media/"), ("odt", "Pictures/")] {
        let r = probar(&md, a, d.path());
        let dentro = String::from_utf8_lossy(&fs::read(&r).unwrap()).into_owned();
        assert!(dentro.contains(parte), "{a}");
    }
    let html = fs::read_to_string(probar(&md, "html", d.path())).unwrap();
    assert_eq!(html.matches("data:image/png").count(), 1, "{html}");
    assert!(html.contains("[Imagen: fuera]"));
    // De vuelta: la imagen que va dentro del DOCX se conserva en HTML y Markdown.
    let docx = d.path().join("mi [1] 100% ñ.docx");
    for a in ["html", "md"] {
        let s = fs::read_to_string(probar(&docx, a, &d.path().join("vuelta"))).unwrap();
        assert!(s.contains("data:image/png;base64,"), "{a}: {s}");
    }
}

#[test]
fn documentos_con_libreoffice() {
    let d = tempfile::tempdir().unwrap();
    // Windows-1252 de entrada; los acentos deben sobrevivir a la ida y la vuelta.
    let txt = escribir(d.path(), "mi [1] 100% ñ.txt", b"A\xf1o nuevo: canci\xf3n \x80\r\nsegunda l\xednea\r\n");
    let docx = probar(&txt, "docx", d.path());
    assert_eq!(docx.file_stem(), txt.file_stem());
    let pdf = probar(&con_pandoc(d.path(), "docx"), "pdf", d.path());
    let editable = probar(&pdf, "docx", &d.path().join("vuelta"));
    assert!(fs::metadata(&editable).unwrap().len() > 2000);
    let texto = texto_de(&docx);
    assert!(texto.contains("Año nuevo: canción €"), "{texto}");
    let html = escribir(d.path(), "t.html", "<html><head><meta charset=utf-8></head><body><table border=1><tr><td>celda ñ</td></tr></table><img src=\"foto.png\"></body></html>");
    imagen(d.path(), "foto.png");
    let con_foto = fs::read(probar(&html, "pdf", d.path())).unwrap();
    assert!(con_foto.windows(6).any(|v| v == b"/Image"), "se perdió la imagen del HTML");
    let md = escribir(d.path(), "n.md", "# Título\n\ntexto\n");
    probar(&md, "pdf", d.path());
    let pptx = con_pandoc(d.path(), "pptx");
    probar(&pptx, "pdf", &d.path().join("p"));
}

#[test]
fn csv_no_cambia_ceros_codigos_ni_acentos() {
    let d = tempfile::tempdir().unwrap();
    let csv = escribir(
        d.path(),
        "datos ñ.csv",
        b"c\xf3digo;precio;rango;largo;formula\r\n00123;1,5;1-2;1234567890123456789;=1+1\r\n7;20;3/4;0009;\"a;b\"\r\n",
    );
    let xlsx = probar(&csv, "xlsx", d.path());
    let vuelta = probar(&xlsx, "csv", &d.path().join("vuelta"));
    let s = fs::read_to_string(vuelta).unwrap().replace('\r', "");
    let esperado = "\u{feff}código,precio,rango,largo,formula\n00123,\"1,5\",1-2,1234567890123456789,=1+1\n7,20,3/4,0009,a;b\n";
    assert_eq!(s, esperado);
}

#[test]
fn varias_hojas_dan_un_csv_por_hoja_en_orden() {
    let d = tempfile::tempdir().unwrap();
    let o = escribir(d.path(), "libro.ods", ods("", None));
    let r = comun::convertir(&o, "csv", d.path());
    assert_eq!(r.archivos, 3);
    for (i, valor) in ["primera", "00123", "tercera"].iter().enumerate() {
        let s = fs::read_to_string(r.ruta.join(format!("libro - {}.csv", i + 1))).unwrap();
        assert_eq!(s.trim_start_matches('\u{feff}').trim(), *valor);
    }
}

#[test]
fn danados_y_con_contrasena_no_dejan_nada() {
    let d = tempfile::tempdir().unwrap();
    let docx = escribir(
        d.path(),
        "roto.docx",
        zip(&[("[Content_Types].xml", "<Types"), ("word/document.xml", "<w:document><esto no es xml")]),
    );
    let cifrado = escribir(d.path(), "clave.ods", ods("<manifest:encryption-data/>", Some("bytes cifrados de mentira")));
    let cortado = escribir(d.path(), "cortado.epub", &fs::read(con_pandoc(d.path(), "epub")).unwrap()[..900]);
    let salida = d.path().join("salida");
    for (o, a, frase) in [(&docx, "pdf", "dañado"), (&cifrado, "xlsx", "contraseña"), (&cortado, "html", "dañado")] {
        let e = Conversor::default().convertir(o, por_id(a).unwrap(), &salida, &comun::ctx()).unwrap_err();
        assert!(matches!(e, Error::Motor { .. }), "{}: {e:?}", o.display());
        assert!(e.to_string().contains(frase), "{}: {e}", o.display());
        assert_eq!(fs::read_dir(&salida).unwrap().count(), 0);
    }
}

#[test]
#[ignore = "varios minutos: unas 60 conversiones de LibreOffice"]
fn libreoffice_todas_las_parejas() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path();
    let texto = "Un año, una piñata.";
    let mut documentos = vec![
        con_pandoc(p, "docx"),
        con_pandoc(p, "odt"),
        con_pandoc(p, "rtf"),
        escribir(p, "muestra.txt", texto),
        escribir(p, "muestra.html", format!("<html><head><meta charset=utf-8></head><body><p>{texto}</p></body></html>")),
    ];
    let dir = |o: &Path, a: &str| p.join(format!("{}-{a}", detectar(o).unwrap().id));
    documentos.push(probar(&documentos[0], "doc", &p.join("base")));
    let todos = ["docx", "doc", "odt", "rtf", "txt", "pdf", "html"];
    let pandoc = |de: &str, a: &str| {
        (de == "html" && ["docx", "odt", "rtf", "txt"].contains(&a))
            || (de == "docx" && ["txt", "html"].contains(&a))
            || (de == "odt" && a == "html")
    };
    let mut fallos = Vec::new();
    let mut intentar = |o: &Path, a: &str| {
        let r = Conversor::default().convertir(o, por_id(a).unwrap(), &dir(o, a), &comun::ctx());
        match r {
            Ok(r) if r.archivos > 1 || detectar(&r.ruta).unwrap().id == a => Some(r.ruta),
            Ok(r) => {
                fallos.push(format!("{} -> {a}: se detecta como otra cosa {}", o.display(), r.ruta.display()));
                None
            }
            Err(e) => {
                fallos.push(format!("{} -> {a}: {e} {}", o.display(), e.detalle().unwrap_or_default()));
                None
            }
        }
    };
    let mut pdf = None;
    for o in &documentos {
        let de = detectar(o).unwrap().id;
        for a in todos.iter().filter(|a| **a != de && !pandoc(de, a)) {
            let r = intentar(o, a);
            if let Some(r) = r {
                if ["txt", "docx", "odt", "rtf", "html"].contains(a) {
                    let t = texto_de(&r);
                    assert!(t.contains("piñata"), "{de} -> {a}: {t}");
                }
                if *a == "pdf" && de == "docx" {
                    pdf = Some(r);
                }
            }
        }
    }
    let pdf = pdf.expect("docx -> pdf");
    for a in ["docx", "odt", "rtf"] {
        // El motor ya comprueba que haya texto; Pandoc no lee los cuadros donde queda.
        if let Some(r) = intentar(&pdf, a).filter(|_| a == "rtf") {
            assert!(fs::read_to_string(r).unwrap().contains("shptxt"), "pdf -> rtf sin cuadros de texto");
        }
    }

    let csv = escribir(p, "tabla.csv", "nombre,código\nJosé,00123\n");
    let ods = probar(&csv, "ods", &p.join("base"));
    let mut hojas = vec![csv, ods];
    hojas.push(probar(&hojas[0], "xlsx", &p.join("base")));
    hojas.push(probar(&hojas[0], "xls", &p.join("base")));
    for o in &hojas {
        let de = detectar(o).unwrap().id;
        for a in ["xlsx", "xls", "ods", "csv", "pdf"].into_iter().filter(|a| *a != de) {
            if let Some(r) = intentar(o, a).filter(|_| a == "csv") {
                assert!(fs::read_to_string(r).unwrap().contains("José,00123"), "{de} -> csv");
            }
        }
    }
    let libro = escribir(p, "libro.ods", self::ods("", None));
    let xls = probar(&libro, "xls", &p.join("base"));
    assert_eq!(comun::convertir(&xls, "csv", &p.join("libro-csv")).archivos, 3);

    let pptx = con_pandoc(p, "pptx");
    let presentaciones = [probar(&pptx, "ppt", &p.join("base")), probar(&pptx, "odp", &p.join("base")), pptx];
    for o in &presentaciones {
        let de = detectar(o).unwrap().id;
        for a in ["pptx", "ppt", "odp", "pdf"].into_iter().filter(|a| *a != de) {
            intentar(o, a);
        }
    }
    assert!(fallos.is_empty(), "{}", fallos.join("\n"));
}

#[test]
fn una_hoja_que_no_cabe_en_xls_se_rechaza_en_vez_de_recortarse() {
    let d = tempfile::tempdir().unwrap();
    let datos: String = (0..70_000).map(|i| format!("{i},a\n")).collect();
    let csv = escribir(d.path(), "larga.csv", datos);
    let xlsx = comun::convertir(&csv, "xlsx", d.path()).ruta;
    let r = Conversor::default().convertir(&xlsx, por_id("xls").unwrap(), d.path(), &comun::ctx());
    assert!(r.unwrap_err().to_string().contains("demasiado grande"));
    assert!(!d.path().join("larga.xls").exists());
}

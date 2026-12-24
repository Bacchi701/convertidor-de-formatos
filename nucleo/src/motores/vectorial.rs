//! LibreOffice Draw: dibujos vectoriales.
//!
//! Todo dibujo se convierte primero en un SVG recortado a su contenido y con su medida real; desde
//! ahí LibreOffice crea los demás formatos. Exportar la página tal cual recorta o deja en blanco los
//! dibujos que caen fuera de ella, y los márgenes se comen los bordes en EMF, WMF y EPS.
//! El DXF se lee aquí: el filtro de LibreOffice cierra los arcos con una cuerda, ignora las curvas
//! de las polilíneas y pierde la escala.
use super::{comprimidos, oficina, texto};
use crate::{Contexto, Error, Formato, Motor, Result, Trabajo, proceso};
use pdfium_render::prelude::*;
use std::{fs, path::Path, process::Command};

const MAGICK: &str = "imagemagick/magick.exe";
const M_ABRIR: &str = "No pude abrir este dibujo. Puede que esté dañado o que sea de una versión muy nueva.";
const M_CREAR: &str = "No pude crear el dibujo en ese formato.";

const ENTRADAS: &[&str] = &["svg", "emf", "wmf", "odg", "cdr", "cmx", "dxf", "vsdx", "vsd", "pub", "cgm", "wpg", "fh"];
const SALIDAS: &[&str] = &["svg", "eps", "emf", "wmf", "odg", "pdf"];

pub struct Vectorial;

/// Una página ya recortada: SVG y medida real en milímetros.
struct Hoja {
    svg: String,
    ancho: f64,
    alto: f64,
}

impl Motor for Vectorial {
    fn convierte(&self, de: &Formato, a: &Formato) -> bool {
        // Un AI es un PDF por dentro. Para lo demás, abrirlo con Draw pierde transparencias y fuentes.
        if de.id == "ai" {
            return a.id == "pdf";
        }
        de.id != a.id && ENTRADAS.contains(&de.id) && SALIDAS.contains(&a.id)
    }

    fn convertir(&self, t: &Trabajo, ctx: &Contexto) -> Result<()> {
        (ctx.progreso)(None);
        if t.de.id == "ai" {
            return ai_a_pdf(t, ctx);
        }
        let hojas = leer(t, ctx)?;
        ctx.comprobar_cancelacion()?;
        escribir(t, ctx, &hojas)
    }
}

fn abrir_mal(detalle: impl Into<String>) -> Error {
    Error::motor(M_ABRIR, detalle)
}

fn mal(detalle: impl Into<String>) -> Error {
    Error::ResultadoInvalido(detalle.into())
}

fn ai_a_pdf(t: &Trabajo, ctx: &Contexto) -> Result<()> {
    let copia = t.copia_segura()?;
    super::pdf::medidas(&copia, ctx)?;
    fs::copy(&copia, t.archivo_salida())?;
    if fs::read(t.archivo_salida())? != fs::read(t.origen)? {
        return Err(mal("el PDF copiado no coincide"));
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Lectura

fn leer(t: &Trabajo, ctx: &Contexto) -> Result<Vec<Hoja>> {
    match t.de.id {
        "dxf" => {
            let datos = fs::read(t.origen)?;
            let d = dxf::leer(&datos)?;
            let mut hoja = recortar(t, ctx, &d.svg, d.marco, d.mm_por_unidad)?.ok_or_else(|| abrir_mal("plano sin nada visible"))?;
            // Un plano de varios metros no cabe en una página: se reduce a un metro de lado.
            let largo = hoja.ancho.max(hoja.alto);
            if largo > 5000.0 {
                let k = 1000.0 / largo;
                hoja = con_medida(hoja, k);
            }
            Ok(vec![hoja])
        }
        "svg" => {
            let datos = fs::read(t.origen)?;
            // SVGZ: LibreOffice lo lee directamente, sin cargar nada de fuera.
            if datos.starts_with(&[0x1f, 0x8b]) {
                desde_libreoffice(t, ctx, "svgz")
            } else {
                Ok(vec![desde_svg(t, ctx, &datos)?])
            }
        }
        otro => desde_libreoffice(t, ctx, otro),
    }
}

fn con_medida(h: Hoja, k: f64) -> Hoja {
    let (ancho, alto) = (h.ancho * k, h.alto * k);
    let vb = atributo(etiqueta_raiz(&h.svg).unwrap_or(""), "viewBox").unwrap_or_default().to_owned();
    Hoja { svg: con_marco(&h.svg, &vb, &format!("{ancho:.3}mm"), &format!("{alto:.3}mm")), ancho, alto }
}

fn desde_libreoffice(t: &Trabajo, ctx: &Contexto, ext: &str) -> Result<Vec<Hoja>> {
    let entrada = t.auxiliar.join(format!("entrada.{ext}"));
    let copia = t.copia_segura()?;
    if copia != entrada {
        fs::rename(copia, &entrada)?;
    }
    let fallo = |d: String| abrir_mal(d);
    // Con una sola página se va directo a SVG, sin el paso intermedio.
    let una_pagina = matches!(ext, "emf" | "wmf")
        || (ext == "odg"
            && comprimidos::entrada_zip(&entrada, "content.xml")?
                .is_some_and(|x| String::from_utf8_lossy(&x).matches("<draw:page ").count() == 1));
    let svgs = if una_pagina {
        vec![oficina::soffice(ctx, t, "", "svg:draw_svg_Export", &entrada, "leido", &fallo)?.remove(0)]
    } else {
        // draw_svg_Export solo saca la primera página: se separan para no perder las demás.
        let plano = oficina::soffice(ctx, t, "", "fodg:OpenDocument Drawing Flat XML", &entrada, "plano", &fallo)?.remove(0);
        let xml = fs::read_to_string(plano)?;
        let mut v = Vec::new();
        for (i, pagina) in separar_paginas(&xml).ok_or_else(|| abrir_mal("no es un dibujo"))?.iter().enumerate() {
            ctx.comprobar_cancelacion()?;
            let f = t.auxiliar.join(format!("pagina-{i:04}.fodg"));
            fs::write(&f, pagina)?;
            v.push(oficina::soffice(ctx, t, "", "svg:draw_svg_Export", &f, &format!("p{i}"), &fallo)?.remove(0));
        }
        v
    };
    let mut hojas = Vec::new();
    for ruta in svgs {
        ctx.comprobar_cancelacion()?;
        let svg = fs::read_to_string(ruta)?
            .replace(" clip-path=\"url(#presentation_clip_path)\"", "")
            .replace(" clip-path=\"url(#presentation_clip_path_shrink)\"", "");
        let marco = etiqueta_raiz(&svg).and_then(|r| numeros(atributo(r, "viewBox")?)).ok_or_else(|| abrir_mal("SVG sin medidas"))?;
        // LibreOffice exporta en centésimas de milímetro.
        hojas.extend(recortar(t, ctx, &svg, marco, 0.01)?);
    }
    if hojas.is_empty() {
        return Err(abrir_mal("el dibujo está en blanco"));
    }
    Ok(hojas)
}

/// Un documento de una página por cada `draw:page` del original.
fn separar_paginas(xml: &str) -> Option<Vec<String>> {
    let fin = xml.rfind("</office:drawing>")?;
    let inicios: Vec<usize> = xml[..fin].match_indices("<draw:page ").map(|(i, _)| i).collect();
    let primero = *inicios.first()?;
    Some(
        inicios
            .iter()
            .enumerate()
            .map(|(n, &i)| {
                let hasta = inicios.get(n + 1).copied().unwrap_or(fin);
                format!("{}{}{}", &xml[..primero], &xml[i..hasta], &xml[fin..])
            })
            .collect(),
    )
}

fn desde_svg(t: &Trabajo, ctx: &Contexto, datos: &[u8]) -> Result<Hoja> {
    let svg = limpiar_svg(&texto::decodificar(datos));
    let raiz = etiqueta_raiz(&svg).ok_or_else(|| abrir_mal("sin etiqueta svg"))?;
    let marco = atributo(raiz, "viewBox").and_then(numeros);
    let largo = |n: &str| atributo(raiz, n).and_then(en_mm);
    let medida = match (largo("width"), largo("height"), marco) {
        (Some(w), Some(h), _) => Some((w, h)),
        (Some(w), None, Some(m)) => Some((w, w * m[3] / m[2])),
        (None, Some(h), Some(m)) => Some((h * m[2] / m[3], h)),
        (_, _, Some(m)) => Some((m[2] * PX, m[3] * PX)),
        _ => None,
    };
    fs::write(t.auxiliar.join("vista.svg"), &svg)?;
    // También detecta un SVG roto o en blanco.
    let v = mirar(t.auxiliar, ctx, "vista.svg", 96)?.ok_or_else(|| abrir_mal("el dibujo está en blanco"))?;
    let (ancho, alto) = medida.unwrap_or((v.ancho * PX, v.alto * PX));
    if !(ancho > 0.0 && alto > 0.0 && ancho.is_finite() && alto.is_finite()) {
        return Err(abrir_mal(format!("medidas {ancho} x {alto}")));
    }
    Ok(Hoja { svg, ancho, alto })
}

const PX: f64 = 25.4 / 96.0;

fn en_mm(v: &str) -> Option<f64> {
    let v = v.trim();
    let fin = v.trim_end_matches(|c: char| c.is_ascii_alphabetic() || c == '%').len();
    let n: f64 = v[..fin].trim().parse().ok()?;
    let k = match v[fin..].trim() {
        "" | "px" => PX,
        "mm" => 1.0,
        "cm" => 10.0,
        "in" => 25.4,
        "pt" => 25.4 / 72.0,
        "pc" => 25.4 / 6.0,
        _ => return None,
    };
    Some(n * k)
}

/// El dibujo no es de fiar: solo se permiten referencias internas o datos incrustados.
fn limpiar_svg(svg: &str) -> String {
    let segura = |v: &str| {
        let v = v.trim().trim_matches(['"', '\'']).trim();
        v.starts_with('#') || v.to_ascii_lowercase().starts_with("data:")
    };
    let mut s = svg.trim_start_matches('\u{feff}').to_owned();
    // La declaración podría decir otra codificación que la del texto ya convertido.
    for inicio in ["<?xml ", "<?xml-stylesheet"] {
        while let Some(i) = s.find(inicio) {
            let Some(f) = s[i..].find("?>") else { break };
            s.replace_range(i..i + f + 2, "");
        }
    }
    s = s.replace("@import", "").replace("xml:base", "data-base");

    // href="..." y url(...) que apunten fuera se vacían.
    let mut i = 0;
    while let Some(p) = s[i..].find("href").map(|p| p + i) {
        i = p + 4;
        let resto = s[i..].trim_start();
        let Some(tras) = resto.strip_prefix('=').map(str::trim_start) else { continue };
        let Some(comilla) = tras.chars().next().filter(|c| matches!(c, '"' | '\'')) else { continue };
        let desde = s.len() - tras.len() + 1;
        let Some(largo) = s[desde..].find(comilla) else { break };
        if !segura(&s[desde..desde + largo]) {
            s.replace_range(desde..desde + largo, "");
        }
    }
    let mut i = 0;
    while let Some(p) = s[i..].find("url(").map(|p| p + i) {
        i = p + 4;
        let Some(largo) = s[i..].find(')') else { break };
        if !segura(&s[i..i + largo]) {
            s.replace_range(i..i + largo, "#");
        }
    }
    s
}

/// La etiqueta `<svg ...>` completa.
fn etiqueta_raiz(svg: &str) -> Option<&str> {
    let (i, f) = posicion_raiz(svg)?;
    Some(&svg[i..f])
}

fn posicion_raiz(svg: &str) -> Option<(usize, usize)> {
    let comentado = |i: usize| svg[..i].rfind("<!--").is_some_and(|c| !svg[c..i].contains("-->"));
    let i = svg
        .match_indices("<svg")
        .map(|(i, _)| i)
        .find(|&i| svg[i + 4..].starts_with(|c: char| c.is_whitespace() || c == '>') && !comentado(i))?;
    let mut comilla = None;
    for (j, c) in svg[i..].char_indices() {
        match comilla {
            Some(q) if c == q => comilla = None,
            Some(_) => {}
            None if c == '"' || c == '\'' => comilla = Some(c),
            None if c == '>' => return Some((i, i + j + 1)),
            None => {}
        }
    }
    None
}

/// Posición del atributo `nombre="valor"` dentro de una etiqueta: (inicio, fin, desde, hasta).
fn buscar_atributo(etiqueta: &str, nombre: &str) -> Option<(usize, usize, usize, usize)> {
    etiqueta.match_indices(nombre).find_map(|(i, _)| {
        if !etiqueta[..i].ends_with(char::is_whitespace) {
            return None;
        }
        let tras = etiqueta[i + nombre.len()..].trim_start().strip_prefix('=')?.trim_start();
        let comilla = tras.chars().next().filter(|c| matches!(c, '"' | '\''))?;
        let desde = etiqueta.len() - tras.len() + 1;
        let hasta = desde + etiqueta[desde..].find(comilla)?;
        Some((i, hasta + 1, desde, hasta))
    })
}

fn atributo<'a>(etiqueta: &'a str, nombre: &str) -> Option<&'a str> {
    buscar_atributo(etiqueta, nombre).map(|(.., d, h)| &etiqueta[d..h])
}

fn numeros(v: &str) -> Option<[f64; 4]> {
    let n: Vec<f64> = v.split([' ', ',']).filter(|x| !x.is_empty()).filter_map(|x| x.parse().ok()).collect();
    let n: [f64; 4] = n.try_into().ok()?;
    (n[2] > 0.0 && n[3] > 0.0).then_some(n)
}

/// El mismo SVG mostrando otra zona y con otra medida.
fn con_marco(svg: &str, marco: &str, ancho: &str, alto: &str) -> String {
    let Some((i, f)) = posicion_raiz(svg) else { return svg.to_owned() };
    let mut raiz = svg[i..f].to_owned();
    for nombre in ["width", "height", "viewBox", "preserveAspectRatio"] {
        if let Some((a, b, ..)) = buscar_atributo(&raiz, nombre) {
            raiz.replace_range(a..b, "");
        }
    }
    raiz.insert_str(4, &format!(" width=\"{ancho}\" height=\"{alto}\" viewBox=\"{marco}\""));
    format!("{}{raiz}{}", &svg[..i], &svg[f..])
}

/// Lo que ocupa lo dibujado, en píxeles de la imagen de prueba.
struct Vista {
    ancho: f64,
    alto: f64,
    caja: [f64; 4],
}

/// Pinta el SVG y mide lo que no quedó transparente. `None` si no hay nada.
fn mirar(dir: &Path, ctx: &Contexto, nombre: &str, densidad: u32) -> Result<Option<Vista>> {
    let mut cmd = Command::new(ctx.programa(MAGICK)?);
    cmd.current_dir(dir)
        .args(["-background", "none", "-density", &densidad.to_string()])
        .arg(format!("rsvg:{nombre}"))
        .args(["-alpha", "extract", "-format", "%[fx:maxima] %w %h %@", "info:"]);
    let s = proceso::ejecutar(&mut cmd, ctx)?;
    let mut p = s.stdout.split_whitespace();
    let (Some(maximo), Some(w), Some(h), Some(caja)) = (p.next(), p.next(), p.next(), p.next()) else {
        return Err(abrir_mal(s.stderr));
    };
    if maximo.parse::<f64>().map_or(true, |m| m <= 0.0) {
        return Ok(None);
    }
    // Formato de la caja: ANCHOxALTO+X+Y
    let v: Vec<f64> = caja.split(['x', '+']).filter_map(|x| x.parse().ok()).collect();
    let (Ok(ancho), Ok(alto), Ok([cw, ch, x, y])) = (w.parse(), h.parse(), <[f64; 4]>::try_from(v)) else { return Err(abrir_mal(s.stdout)) };
    Ok(Some(Vista { ancho, alto, caja: [x, y, cw, ch] }))
}

/// Ajusta el SVG a lo que tiene dibujado, aunque esté fuera de su página.
fn recortar(t: &Trabajo, ctx: &Contexto, svg: &str, marco: [f64; 4], mm: f64) -> Result<Option<Hoja>> {
    const LADO: f64 = 3000.0;
    // Devuelve la caja en unidades del dibujo, el tamaño de un píxel y si toca el borde.
    let medir = |m: [f64; 4]| -> Result<Option<([f64; 4], f64, bool)>> {
        let k = LADO / m[2].max(m[3]);
        let px = |v: f64| format!("{}", (v * k).ceil().max(1.0));
        let texto = con_marco(svg, &format!("{} {} {} {}", m[0], m[1], m[2], m[3]), &px(m[2]), &px(m[3]));
        fs::write(t.auxiliar.join("medir.svg"), texto)?;
        let Some(v) = mirar(t.auxiliar, ctx, "medir.svg", 96)? else { return Ok(None) };
        let unidad = (m[2] / v.ancho).max(m[3] / v.alto);
        // La imagen queda centrada si sus proporciones no coinciden exactamente con el marco.
        let (dx, dy) = ((v.ancho * unidad - m[2]) / 2.0, (v.alto * unidad - m[3]) / 2.0);
        let [x, y, w, h] = v.caja;
        let toca = x <= 0.0 || y <= 0.0 || x + w >= v.ancho || y + h >= v.alto;
        Ok(Some(([m[0] - dx + x * unidad, m[1] - dy + y * unidad, w * unidad, h * unidad], unidad, toca)))
    };
    let ampliar = |m: [f64; 4], k: f64| [m[0] - m[2] * k, m[1] - m[3] * k, m[2] * (2.0 * k + 1.0), m[3] * (2.0 * k + 1.0)];

    let mut amplio = ampliar(marco, 1.0);
    let mut primera = medir(amplio)?;
    for _ in 0..3 {
        if primera.as_ref().is_some_and(|p| !p.2) {
            break;
        }
        ctx.comprobar_cancelacion()?;
        amplio = ampliar(amplio, 2.0);
        primera = medir(amplio)?;
    }
    let Some((c, unidad, _)) = primera else { return Ok(None) };
    // Segunda pasada de cerca, para ajustar con precisión.
    let margen = unidad * 2.0;
    let cerca = [c[0] - margen, c[1] - margen, c[2] + 2.0 * margen, c[3] + 2.0 * margen];
    let Some((c, ..)) = medir(cerca)? else { return Ok(None) };
    let (ancho, alto) = (c[2] * mm, c[3] * mm);
    let marco = format!("{:.4} {:.4} {:.4} {:.4}", c[0], c[1], c[2], c[3]);
    Ok(Some(Hoja { svg: con_marco(svg, &marco, &format!("{ancho:.3}mm"), &format!("{alto:.3}mm")), ancho, alto }))
}

// ---------------------------------------------------------------------------------------------
// Escritura

fn base64(d: &[u8]) -> String {
    const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::with_capacity(d.len().div_ceil(3) * 4);
    for c in d.chunks(3) {
        let b = [c[0], c.get(1).copied().unwrap_or(0), c.get(2).copied().unwrap_or(0)];
        let n = u32::from_be_bytes([0, b[0], b[1], b[2]]);
        for i in 0..4 {
            s.push(if i <= c.len() { A[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    s
}

/// Medida de la página más ancha y más alta. LibreOffice usa un solo tamaño para todas las páginas.
fn pagina_comun(hojas: &[&Hoja]) -> (f64, f64) {
    hojas.iter().fold((0.0, 0.0), |(w, a), h| (f64::max(w, h.ancho), f64::max(a, h.alto)))
}

/// Documento de dibujo con cada SVG centrado en una página, a su medida y sin márgenes.
fn documento(hojas: &[&Hoja]) -> String {
    let (mut estilos, mut maestras, mut paginas) = (String::new(), String::new(), String::new());
    let (ancho, alto) = pagina_comun(hojas);
    for (i, h) in hojas.iter().enumerate() {
        let cm = |mm: f64| format!("{:.4}cm", mm / 10.0);
        let (w, al) = (cm(h.ancho), cm(h.alto));
        let (x, y) = (cm((ancho - h.ancho) / 2.0), cm((alto - h.alto) / 2.0));
        let (pw, pa) = (cm(ancho), cm(alto));
        let orientacion = if ancho > alto { "landscape" } else { "portrait" };
        estilos.push_str(&format!(
            "<style:page-layout style:name=\"PM{i}\"><style:page-layout-properties fo:margin-top=\"0cm\" fo:margin-bottom=\"0cm\" \
             fo:margin-left=\"0cm\" fo:margin-right=\"0cm\" fo:page-width=\"{pw}\" fo:page-height=\"{pa}\" \
             style:print-orientation=\"{orientacion}\"/></style:page-layout>"
        ));
        maestras.push_str(&format!("<style:master-page style:name=\"M{i}\" style:page-layout-name=\"PM{i}\"/>"));
        paginas.push_str(&format!(
            "<draw:page draw:name=\"p{i}\" draw:master-page-name=\"M{i}\"><draw:frame draw:style-name=\"g\" svg:x=\"{x}\" svg:y=\"{y}\" \
             svg:width=\"{w}\" svg:height=\"{al}\"><draw:image draw:mime-type=\"image/svg+xml\"><office:binary-data>{}\
             </office:binary-data></draw:image></draw:frame></draw:page>",
            base64(h.svg.as_bytes())
        ));
    }
    let ns = "urn:oasis:names:tc:opendocument:xmlns";
    // Sin <office:styles/> LibreOffice ignora las medidas de página.
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><office:document xmlns:office=\"{ns}:office:1.0\" xmlns:style=\"{ns}:style:1.0\" \
         xmlns:draw=\"{ns}:drawing:1.0\" xmlns:fo=\"{ns}:xsl-fo-compatible:1.0\" xmlns:svg=\"{ns}:svg-compatible:1.0\" \
         office:version=\"1.3\" office:mimetype=\"application/vnd.oasis.opendocument.graphics\"><office:styles/>\
         <office:automatic-styles>{estilos}<style:style style:name=\"g\" style:family=\"graphic\"><style:graphic-properties \
         draw:fill=\"none\" draw:stroke=\"none\"/></style:style></office:automatic-styles><office:master-styles>{maestras}\
         </office:master-styles><office:body><office:drawing>{paginas}</office:drawing></office:body></office:document>"
    )
}

fn filtro(id: &str) -> &'static str {
    match id {
        "pdf" => "pdf:draw_pdf_Export",
        "eps" => "eps:draw_eps_Export",
        "emf" => "emf:draw_emf_Export",
        "wmf" => "wmf:draw_wmf_Export",
        _ => "odg:draw8",
    }
}

fn escribir(t: &Trabajo, ctx: &Contexto, hojas: &[Hoja]) -> Result<()> {
    let a = t.a.id;
    // PDF y ODG admiten varias páginas; en los demás, un archivo por página.
    let grupos: Vec<Vec<&Hoja>> = if matches!(a, "pdf" | "odg") {
        vec![hojas.iter().collect()]
    } else {
        hojas.iter().map(|h| vec![h]).collect()
    };
    let total = grupos.len();
    for (i, grupo) in grupos.iter().enumerate() {
        ctx.comprobar_cancelacion()?;
        let destino =
            if total == 1 { t.archivo_salida() } else { t.salida.join(format!("resultado-{:05}.{a}", i + 1)) };
        if a == "svg" {
            fs::write(&destino, &grupo[0].svg)?;
        } else {
            let fodg = t.auxiliar.join(format!("hoja-{i:04}.fodg"));
            fs::write(&fodg, documento(grupo))?;
            let fallo = |d: String| Error::motor(M_CREAR, d);
            let creado = oficina::soffice(ctx, t, "", filtro(a), &fodg, &format!("s{i}"), &fallo)?.remove(0);
            if a == "eps" {
                fs::write(&destino, sin_vista_previa(&fs::read(creado)?)?)?;
            } else {
                fs::rename(creado, &destino)?;
            }
        }
        verificar(&destino, a, grupo, ctx)?;
        (ctx.progreso)(Some((i + 1) as f32 / total as f32));
    }
    Ok(())
}

/// LibreOffice envuelve el EPS en un formato de Windows con vista previa TIFF. Muchas imprentas
/// solo admiten el PostScript.
fn sin_vista_previa(d: &[u8]) -> Result<&[u8]> {
    if !d.starts_with(&[0xc5, 0xd0, 0xd3, 0xc6]) {
        return Ok(d);
    }
    let n = |i: usize| d.get(i..i + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize);
    n(4).zip(n(8)).and_then(|(i, l)| d.get(i..i.checked_add(l)?)).ok_or_else(|| mal("EPS incompleto"))
}

fn verificar(ruta: &Path, a: &str, hojas: &[&Hoja], ctx: &Contexto) -> Result<()> {
    let (ancho, alto) = pagina_comun(hojas);
    match a {
        "svg" => {
            let s = fs::read_to_string(ruta)?;
            if etiqueta_raiz(&s).is_none() || !s.trim_end().ends_with("</svg>") {
                return Err(mal("SVG incompleto"));
            }
        }
        "pdf" => verificar_pdf(ruta, hojas, ctx)?,
        "eps" => verificar_eps(&fs::read(ruta)?)?,
        "emf" => {
            let d = fs::read(ruta)?;
            let n = |i: usize| d.get(i..i + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
            let entero = n(0) == Some(1) && d.get(40..44) == Some(&b" EMF"[..]) && n(48) == u32::try_from(d.len()).ok();
            if !entero || n(52).is_none_or(|r| r < 4) {
                return Err(mal("EMF incompleto"));
            }
        }
        "wmf" => {
            let d = fs::read(ruta)?;
            let n = |i: usize| d.get(i..i + 2).map(|b| f64::from(i16::from_le_bytes([b[0], b[1]])));
            // La cabecera de WMF con medida real: caja y unidades por pulgada.
            if d.starts_with(&[0xd7, 0xcd, 0xc6, 0x9a]) {
                let medida = || Some(((n(10)? - n(6)?) / n(14)? * 25.4, (n(12)? - n(8)?) / n(14)? * 25.4));
                let (w, h) = medida().ok_or_else(|| mal("WMF sin medidas"))?;
                // WMF guarda enteros de 16 bits: en dibujos enormes la medida se desborda.
                if ancho.max(alto) < 300.0 && ((w - ancho).abs() > 1.0 + ancho * 0.02 || (h - alto).abs() > 1.0 + alto * 0.02) {
                    return Err(mal(format!("WMF de {w:.1} x {h:.1} mm en vez de {ancho:.1} x {alto:.1}")));
                }
            }
            if d.len() < 64 || !d.ends_with(&[3, 0, 0, 0, 0, 0]) {
                return Err(mal("WMF incompleto"));
            }
        }
        _ => {
            let xml = comprimidos::entrada_zip(ruta, "content.xml")?.ok_or_else(|| mal("ODG sin contenido"))?;
            let xml = String::from_utf8_lossy(&xml);
            if xml.matches("<draw:page ").count() != hojas.len() || xml.matches("<draw:image").count() < hojas.len() {
                return Err(mal("al ODG le faltan páginas o dibujos"));
            }
        }
    }
    Ok(())
}

fn verificar_pdf(ruta: &Path, hojas: &[&Hoja], ctx: &Contexto) -> Result<()> {
    let medidas = super::pdf::medidas(ruta, ctx)?;
    let puntos = |mm: f64| mm * 72.0 / 25.4;
    let (ancho, alto) = pagina_comun(hojas);
    let bien = medidas.len() == hojas.len()
        && medidas.iter().all(|m| {
            (f64::from(m.0) - puntos(ancho)).abs() < 2.0 && (f64::from(m.1) - puntos(alto)).abs() < 2.0
        });
    if !bien {
        return Err(mal(format!("PDF con páginas {medidas:?}")));
    }
    let lector = |e: PdfiumError| mal(e.to_string());
    let documento = super::pdf::pdfium(ctx)?.load_pdf_from_file(ruta, None).map_err(lector)?;
    for pagina in documento.pages().iter() {
        // Sobre gris, para que un dibujo blanco no parezca una página vacía.
        let fondo = PdfColor::new(128, 128, 128, 255);
        let ajustes = PdfRenderConfig::new().scale_page_by_factor(400.0 / pagina.width().value.max(pagina.height().value)).set_clear_color(fondo);
        let mapa = pagina.render_with_config(&ajustes).map_err(lector)?;
        if mapa.as_rgba_bytes().as_chunks::<4>().0.iter().all(|p| p[..3] == [128, 128, 128]) {
            return Err(mal("el PDF salió en blanco"));
        }
    }
    Ok(())
}

fn verificar_eps(d: &[u8]) -> Result<()> {
    let s = String::from_utf8_lossy(d);
    let caja = s
        .lines()
        .find_map(|l| l.strip_prefix("%%BoundingBox:"))
        .and_then(|l| {
            let v: Vec<f64> = l.split_whitespace().filter_map(|x| x.parse().ok()).collect();
            (v.len() == 4).then(|| v[2] > v[0] && v[3] > v[1])
        });
    let trazos = s.contains(" l ") || s.contains(" ct ") || s.lines().any(|l| l.ends_with(" l") || l.ends_with(" ct"));
    if !s.starts_with("%!PS-Adobe") || caja != Some(true) || !s.trim_end().ends_with("%%EOF") {
        return Err(mal("EPS incompleto"));
    }
    // Sin trazos, el dibujo se habría convertido en una foto.
    if !trazos {
        return Err(mal("el EPS no contiene trazos vectoriales"));
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// DXF

mod dxf {
    use super::super::texto;
    use crate::{Error, Result};
    use std::{collections::HashMap, f64::consts::TAU, fmt::Write};

    const M_BINARIO: &str = "Este DXF es binario y no puedo leerlo. Guárdalo como DXF de texto (ASCII).";
    const M_ELEMENTOS: &str =
        "Este plano usa elementos que no sé dibujar y se perderían. Expórtalo a PDF o SVG desde el programa de diseño.";
    /// Grosor de las líneas en el papel.
    const TRAZO_MM: f64 = 0.25;
    const MAX_ELEMENTOS: usize = 300_000;

    pub struct Dibujo {
        pub svg: String,
        /// Zona aproximada, en unidades del plano: el ajuste fino se hace al pintar.
        pub marco: [f64; 4],
        pub mm_por_unidad: f64,
    }

    type Par<'a> = (i32, &'a str);

    struct Entidad<'a> {
        tipo: &'a str,
        pares: &'a [Par<'a>],
        /// Vértices de POLYLINE y atributos de INSERT.
        hijas: Vec<Entidad<'a>>,
    }

    impl<'a> Entidad<'a> {
        fn texto(&self, codigo: i32) -> Option<&'a str> {
            self.pares.iter().find(|p| p.0 == codigo).map(|p| p.1)
        }
        fn num(&self, codigo: i32) -> Option<f64> {
            self.texto(codigo)?.trim().parse().ok().filter(|n: &f64| n.is_finite())
        }
        fn n(&self, codigo: i32) -> f64 {
            self.num(codigo).unwrap_or(0.0)
        }
        fn entero(&self, codigo: i32) -> i64 {
            self.n(codigo) as i64
        }
        fn todos(&self, codigo: i32) -> Vec<f64> {
            self.pares.iter().filter(|p| p.0 == codigo).filter_map(|p| p.1.trim().parse().ok()).collect()
        }
    }

    /// Transformación afín de DXF: x' = a·x + c·y + e, y' = b·x + d·y + f.
    #[derive(Clone, Copy)]
    struct Afin([f64; 6]);

    impl Afin {
        const IDENTIDAD: Afin = Afin([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
        fn punto(&self, (x, y): (f64, f64)) -> (f64, f64) {
            let [a, b, c, d, e, f] = self.0;
            (a * x + c * y + e, b * x + d * y + f)
        }
        fn por(&self, o: Afin) -> Afin {
            let [a, b, c, d, e, f] = self.0;
            let [g, h, i, j, k, l] = o.0;
            Afin([a * g + c * h, b * g + d * h, a * i + c * j, b * i + d * j, a * k + c * l + e, b * k + d * l + f])
        }
        fn escala(&self) -> f64 {
            let [a, b, c, d, ..] = self.0;
            (a * d - b * c).abs().sqrt()
        }
    }

    struct Pintor<'a> {
        bloques: HashMap<&'a str, ((f64, f64), Vec<Entidad<'a>>)>,
        /// Color de cada capa y si está oculta.
        capas: HashMap<&'a str, (String, bool)>,
        salida: String,
        /// Caja de todos los puntos: mínimo y máximo.
        caja: [f64; 4],
        cuenta: usize,
        trazo: f64,
        sin_soporte: Vec<String>,
    }

    pub fn leer(datos: &[u8]) -> Result<Dibujo> {
        if datos.starts_with(b"AutoCAD Binary DXF") {
            return Err(Error::motor(M_BINARIO, "DXF binario"));
        }
        let texto = texto::decodificar(datos);
        let mut lineas = texto.lines();
        let mut pares = Vec::new();
        while let (Some(c), Some(v)) = (lineas.next(), lineas.next()) {
            let Ok(c) = c.trim().parse::<i32>() else { return Err(super::abrir_mal("DXF con un código que no es número")) };
            pares.push((c, v.trim_end_matches('\r')));
        }
        if !pares.contains(&(0, "EOF")) {
            return Err(super::abrir_mal("DXF cortado: falta EOF"));
        }

        let mut p = Pintor {
            bloques: HashMap::new(),
            capas: HashMap::new(),
            salida: String::new(),
            caja: [f64::MAX, f64::MAX, f64::MIN, f64::MIN],
            cuenta: 0,
            trazo: 0.0,
            sin_soporte: Vec::new(),
        };
        let mut unidades = 0;
        let mut medida = 1;
        let mut modelo = Vec::new();
        let mut i = 0;
        while i < pares.len() {
            if pares[i] != (0, "SECTION") {
                i += 1;
                continue;
            }
            let nombre = pares.get(i + 1).map_or("", |p| p.1.trim());
            let desde = i + 2;
            let hasta = pares[desde..].iter().position(|p| *p == (0, "ENDSEC")).map_or(pares.len(), |n| n + desde);
            let cuerpo = &pares[desde..hasta];
            match nombre {
                "HEADER" => {
                    let valor = |v: &str| {
                        cuerpo.iter().position(|p| p.0 == 9 && p.1.trim() == v).and_then(|n| cuerpo.get(n + 1)?.1.trim().parse().ok())
                    };
                    unidades = valor("$INSUNITS").unwrap_or(0);
                    medida = valor("$MEASUREMENT").unwrap_or(1);
                }
                "TABLES" => {
                    for e in entidades(cuerpo).iter().filter(|e| e.tipo == "LAYER") {
                        let color = e.entero(62);
                        let oculta = color < 0 || e.entero(70) & 1 != 0;
                        let color = e.num(420).map_or_else(|| aci(color.abs()), |c| format!("#{:06x}", c as u32 & 0xff_ffff));
                        p.capas.insert(e.texto(2).unwrap_or(""), (color, oculta));
                    }
                }
                "BLOCKS" => {
                    let mut actual: Option<(&str, (f64, f64), Vec<Entidad>)> = None;
                    for e in entidades(cuerpo) {
                        match e.tipo {
                            "BLOCK" => actual = Some((e.texto(2).unwrap_or(""), (e.n(10), e.n(20)), Vec::new())),
                            "ENDBLK" => {
                                if let Some((n, base, v)) = actual.take() {
                                    p.bloques.insert(n, (base, v));
                                }
                            }
                            _ => {
                                if let Some((.., v)) = &mut actual {
                                    v.push(e);
                                }
                            }
                        }
                    }
                }
                "ENTITIES" => modelo = entidades(cuerpo),
                _ => {}
            }
            i = hasta + 1;
        }
        // El espacio papel solo se usa si no hay nada en el modelo.
        if modelo.iter().any(|e| e.entero(67) != 1) {
            modelo.retain(|e| e.entero(67) != 1);
        }

        // Unidades del plano a milímetros. Sin declarar, se toman milímetros (o pulgadas).
        let mm = match unidades {
            1 => 25.4,
            2 => 304.8,
            4 => 1.0,
            5 => 10.0,
            6 => 1000.0,
            _ if medida == 0 => 25.4,
            _ => 1.0,
        };
        p.trazo = TRAZO_MM / mm;
        for e in &modelo {
            p.pintar(e, Afin::IDENTIDAD, None, 0)?;
        }
        if !p.sin_soporte.is_empty() {
            p.sin_soporte.sort();
            p.sin_soporte.dedup();
            return Err(Error::motor(M_ELEMENTOS, format!("elementos sin soporte: {}", p.sin_soporte.join(", "))));
        }
        let [x0, y0, x1, y1] = p.caja;
        if x0 > x1 {
            return Err(super::abrir_mal("plano sin elementos visibles"));
        }
        let holgura = ((x1 - x0).max(y1 - y0) * 0.02).max(p.trazo);
        // En SVG el eje Y va hacia abajo.
        let marco = [x0 - holgura, -y1 - holgura, x1 - x0 + 2.0 * holgura, y1 - y0 + 2.0 * holgura];
        let svg = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?><svg xmlns=\"http://www.w3.org/2000/svg\" width=\"1\" height=\"1\" viewBox=\"0 0 1 1\" \
             fill=\"none\" stroke-linecap=\"round\" stroke-linejoin=\"round\">{}</svg>",
            p.salida
        );
        Ok(Dibujo { svg, marco, mm_por_unidad: mm })
    }

    /// Corta la lista de pares en entidades, con sus hijas.
    fn entidades<'a>(pares: &'a [Par<'a>]) -> Vec<Entidad<'a>> {
        let inicios: Vec<usize> = (0..pares.len()).filter(|&i| pares[i].0 == 0).collect();
        let mut v: Vec<Entidad> = Vec::new();
        let mut abierta = false;
        for (n, &i) in inicios.iter().enumerate() {
            let hasta = inicios.get(n + 1).copied().unwrap_or(pares.len());
            let e = Entidad { tipo: pares[i].1.trim(), pares: &pares[i + 1..hasta], hijas: Vec::new() };
            match e.tipo {
                "SEQEND" => abierta = false,
                "VERTEX" | "ATTRIB" if abierta => {
                    if let Some(madre) = v.last_mut() {
                        madre.hijas.push(e);
                    }
                }
                _ => {
                    abierta = e.tipo == "POLYLINE" || (e.tipo == "INSERT" && e.entero(66) == 1);
                    v.push(e);
                }
            }
        }
        v
    }

    /// Colores de AutoCAD. El 7 es «blanco o negro según el fondo»: sobre papel, negro.
    fn aci(n: i64) -> String {
        const BASE: [&str; 10] =
            ["#000000", "#ff0000", "#ffff00", "#00ff00", "#00ffff", "#0000ff", "#ff00ff", "#000000", "#808080", "#c0c0c0"];
        match n {
            0..=9 => BASE[n as usize].to_owned(),
            10..=249 => {
                let tono = f64::from((n as i32 / 10 - 1) * 15);
                let valor = [1.0, 0.65, 0.5, 0.3, 0.15][(n % 10 / 2) as usize];
                let saturacion = if n % 2 == 1 { 0.5 } else { 1.0 };
                let canal = |d: f64| {
                    let k = (d + tono / 60.0) % 6.0;
                    let v: f64 = valor * (1.0 - saturacion * k.min(4.0 - k).clamp(0.0, 1.0));
                    (v * 255.0).round() as u8
                };
                format!("#{:02x}{:02x}{:02x}", canal(5.0), canal(3.0), canal(1.0))
            }
            250..=254 => {
                let g = 0x33 + (n - 250) * 0x2b;
                format!("#{g:02x}{g:02x}{g:02x}")
            }
            _ => "#000000".to_owned(),
        }
    }

    fn xml(s: &str) -> String {
        s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
    }

    /// Texto de TEXT y MTEXT sin sus códigos de formato; un elemento por línea.
    fn lineas_de_texto(s: &str) -> Vec<String> {
        let s = s.replace("%%c", "Ø").replace("%%C", "Ø").replace("%%d", "°").replace("%%D", "°").replace("%%p", "±").replace("%%P", "±");
        let mut lineas = vec![String::new()];
        let mut c = s.chars().peekable();
        while let Some(x) = c.next() {
            match x {
                '\\' => match c.next() {
                    Some('P') => lineas.push(String::new()),
                    Some('U') if c.peek() == Some(&'+') => {
                        c.next();
                        let hex: String = c.by_ref().take(4).collect();
                        if let Some(u) = u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) {
                            lineas.last_mut().expect("hay una línea").push(u);
                        }
                    }
                    Some(e @ ('\\' | '{' | '}')) => lineas.last_mut().expect("hay una línea").push(e),
                    Some('~') => lineas.last_mut().expect("hay una línea").push(' '),
                    // Fuente, altura, color...: el código acaba en punto y coma.
                    Some('f' | 'F' | 'H' | 'C' | 'c' | 'W' | 'Q' | 'T' | 'A' | 'p') => {
                        c.by_ref().take_while(|&x| x != ';').count();
                    }
                    _ => {}
                },
                '{' | '}' => {}
                _ => lineas.last_mut().expect("hay una línea").push(x),
            }
        }
        lineas
    }

    /// Puntos de un arco que va en sentido antihorario desde `a0`, para medirlo.
    fn puntos_de_arco(c: (f64, f64), r: f64, a0: f64, barrido: f64) -> impl Iterator<Item = (f64, f64)> {
        (0..=16).map(move |i| {
            let a = a0 + barrido * f64::from(i) / 16.0;
            (c.0 + r * a.cos(), c.1 + r * a.sin())
        })
    }

    impl<'a> Pintor<'a> {
        fn anotar(&mut self, m: Afin, puntos: impl IntoIterator<Item = (f64, f64)>) {
            for p in puntos {
                let (x, y) = m.punto(p);
                if x.is_finite() && y.is_finite() {
                    self.caja = [self.caja[0].min(x), self.caja[1].min(y), self.caja[2].max(x), self.caja[3].max(y)];
                }
            }
        }

        /// Envuelve `forma` (ya con la Y invertida) en su transformación y estilo.
        fn poner(&mut self, m: Afin, forma: &str, color: &str, relleno: bool) {
            let [a, b, c, d, e, f] = m.0;
            let grosor = self.trazo / m.escala().max(1e-9);
            let pintura = if relleno {
                format!("fill=\"{color}\" stroke=\"none\"")
            } else {
                format!("stroke=\"{color}\" stroke-width=\"{grosor}\"")
            };
            let _ = write!(self.salida, "<g transform=\"matrix({a} {} {} {d} {e} {})\" {pintura}>{forma}</g>", -b, -c, -f);
        }

        /// Camino por vértices `(x, y, curvatura)`.
        fn polilinea(&mut self, m: Afin, v: &[(f64, f64, f64)], cerrada: bool, color: &str) {
            let Some(&(x, y, _)) = v.first() else { return };
            if v.len() < 2 {
                return;
            }
            let mut d = format!("M{x} {}", -y);
            let tramos = if cerrada { v.len() } else { v.len() - 1 };
            for i in 0..tramos {
                let (x0, y0, b) = v[i];
                let (x1, y1, _) = v[(i + 1) % v.len()];
                let cuerda = (x1 - x0).hypot(y1 - y0);
                if b.abs() < 1e-9 || cuerda < 1e-12 {
                    let _ = write!(d, "L{x1} {}", -y1);
                    self.anotar(m, [(x0, y0), (x1, y1)]);
                } else {
                    let r = cuerda * (1.0 + b * b) / (4.0 * b.abs());
                    let _ = write!(d, "A{r} {r} 0 {} {} {x1} {}", u8::from(b.abs() > 1.0), u8::from(b < 0.0), -y1);
                    // El centro está a un lado de la cuerda, según el signo de la curvatura.
                    let h = (1.0 - b * b) / (4.0 * b);
                    let c = ((x0 + x1) / 2.0 - h * (y1 - y0), (y0 + y1) / 2.0 + h * (x1 - x0));
                    let a0 = (y0 - c.1).atan2(x0 - c.0);
                    self.anotar(m, puntos_de_arco(c, r, a0, 4.0 * b.atan()));
                }
            }
            if cerrada {
                d.push('Z');
            }
            self.poner(m, &format!("<path d=\"{d}\"/>"), color, false);
        }

        #[allow(clippy::too_many_arguments)]
        fn escribir_texto(&mut self, m: Afin, (x, y): (f64, f64), alto: f64, giro: f64, lineas: &[String], ancla: (&str, f64), color: &str) {
            let alto = if alto > 0.0 { alto } else { 2.5 };
            // La altura de DXF es la de las mayúsculas, unos 0.72 del tamaño de letra.
            let tamano = alto / 0.716;
            let (s, c) = giro.to_radians().sin_cos();
            let lugar = m.por(Afin([c, s, -s, c, x, y]));
            let (ancla, desplazo) = ancla;
            for (i, linea) in lineas.iter().enumerate() {
                let base = desplazo * alto - i as f64 * alto * 5.0 / 3.0;
                let ancho = tamano * 0.6 * linea.chars().count() as f64;
                let izquierda = match ancla {
                    "middle" => -ancho / 2.0,
                    "end" => -ancho,
                    _ => 0.0,
                };
                self.anotar(lugar, [(izquierda, base - alto * 0.3), (izquierda + ancho, base + alto * 1.3)]);
                let forma = format!(
                    "<text x=\"0\" y=\"{}\" font-family=\"Arial\" font-size=\"{tamano}\" text-anchor=\"{ancla}\" xml:space=\"preserve\">{}</text>",
                    -base,
                    xml(linea)
                );
                self.poner(lugar, &forma, color, true);
            }
        }

        fn pintar(&mut self, e: &Entidad<'a>, m: Afin, heredado: Option<&str>, nivel: u32) -> Result<()> {
            self.cuenta += 1;
            if self.cuenta > MAX_ELEMENTOS || self.salida.len() > 60_000_000 {
                return Err(super::abrir_mal("plano demasiado grande"));
            }
            let (color_capa, oculta) = e.texto(8).and_then(|c| self.capas.get(c)).cloned().unwrap_or_else(|| (aci(7), false));
            // 60 = invisible.
            if oculta || e.entero(60) == 1 {
                return Ok(());
            }
            let color = match (e.num(420), e.num(62).map(|c| c as i64)) {
                (Some(c), _) => format!("#{:06x}", c as u32 & 0xff_ffff),
                (None, Some(0)) => heredado.map_or(color_capa, str::to_owned),
                (None, Some(n @ 1..=255)) => aci(n),
                _ => color_capa,
            };
            // Con la normal hacia abajo, las coordenadas propias de la entidad van en espejo.
            let espejo = e.num(230).is_some_and(|z| z < 0.0) && !matches!(e.tipo, "LINE" | "ELLIPSE" | "SPLINE" | "MTEXT" | "LEADER");
            let m = if espejo { m.por(Afin([-1.0, 0.0, 0.0, 1.0, 0.0, 0.0])) } else { m };
            let p = |x: i32| (e.n(x), e.n(x + 10));

            match e.tipo {
                "LINE" => self.polilinea(m, &[(e.n(10), e.n(20), 0.0), (e.n(11), e.n(21), 0.0)], false, &color),
                "CIRCLE" => {
                    let (c, r) = (p(10), e.n(40));
                    if r > 0.0 {
                        self.anotar(m, puntos_de_arco(c, r, 0.0, TAU));
                        self.poner(m, &format!("<circle cx=\"{}\" cy=\"{}\" r=\"{r}\"/>", c.0, -c.1), &color, false);
                    }
                }
                "ARC" => {
                    let (c, r) = (p(10), e.n(40));
                    let a0 = e.n(50).to_radians();
                    let mut barrido = (e.n(51) - e.n(50)).rem_euclid(360.0).to_radians();
                    if barrido == 0.0 {
                        barrido = TAU;
                    }
                    if r > 0.0 {
                        let (medio, fin) = (a0 + barrido / 2.0, a0 + barrido);
                        // En dos mitades: así también sirve el círculo completo.
                        let en = |a: f64| (c.0 + r * a.cos(), -(c.1 + r * a.sin()));
                        let (i, j, k) = (en(a0), en(medio), en(fin));
                        let d = format!("M{} {}A{r} {r} 0 0 0 {} {}A{r} {r} 0 0 0 {} {}", i.0, i.1, j.0, j.1, k.0, k.1);
                        self.anotar(m, puntos_de_arco(c, r, a0, barrido));
                        self.poner(m, &format!("<path d=\"{d}\"/>"), &color, false);
                    }
                }
                "ELLIPSE" => {
                    let (c, mayor, razon) = (p(10), p(11), e.n(40));
                    let (a, b) = (mayor.0.hypot(mayor.1), mayor.0.hypot(mayor.1) * razon);
                    if a > 0.0 && b > 0.0 {
                        let giro = mayor.1.atan2(mayor.0);
                        let signo = if e.num(230).is_some_and(|z| z < 0.0) { -1.0 } else { 1.0 };
                        let t0 = e.n(41);
                        let mut barrido = (e.num(42).unwrap_or(TAU) - t0).rem_euclid(TAU);
                        if barrido < 1e-9 {
                            barrido = TAU;
                        }
                        let v: Vec<(f64, f64, f64)> = (0..=180)
                            .map(|i| {
                                let t = t0 + barrido * f64::from(i) / 180.0;
                                let (u, w) = (a * t.cos(), b * t.sin() * signo);
                                (c.0 + u * giro.cos() - w * giro.sin(), c.1 + u * giro.sin() + w * giro.cos(), 0.0)
                            })
                            .collect();
                        self.polilinea(m, &v, false, &color);
                    }
                }
                "LWPOLYLINE" => {
                    let mut v: Vec<(f64, f64, f64)> = Vec::new();
                    for &(codigo, valor) in e.pares {
                        let n: f64 = valor.trim().parse().unwrap_or(0.0);
                        match (codigo, v.last_mut()) {
                            (10, _) => v.push((n, 0.0, 0.0)),
                            (20, Some(u)) => u.1 = n,
                            (42, Some(u)) => u.2 = n,
                            _ => {}
                        }
                    }
                    self.polilinea(m, &v, e.entero(70) & 1 != 0, &color);
                }
                "POLYLINE" => {
                    // Mallas y caras 3D (bits 16 y 64) no son un contorno.
                    if e.entero(70) & (16 | 64) != 0 {
                        self.sin_soporte.push("mallas 3D".into());
                        return Ok(());
                    }
                    // El bit 16 de un vértice marca los puntos de control de una curva suavizada.
                    let v: Vec<_> =
                        e.hijas.iter().filter(|h| h.entero(70) & 16 == 0).map(|h| (h.n(10), h.n(20), h.n(42))).collect();
                    self.polilinea(m, &v, e.entero(70) & 1 != 0, &color);
                }
                "SPLINE" => {
                    let v: Vec<_> = spline(e).into_iter().map(|(x, y)| (x, y, 0.0)).collect();
                    self.polilinea(m, &v, false, &color);
                }
                "LEADER" => {
                    let v: Vec<_> = e.todos(10).into_iter().zip(e.todos(20)).map(|(x, y)| (x, y, 0.0)).collect();
                    self.polilinea(m, &v, false, &color);
                }
                "SOLID" | "TRACE" | "3DFACE" => {
                    // Los puntos 3 y 4 de SOLID van cruzados.
                    let orden = if e.tipo == "3DFACE" { [10, 11, 12, 13] } else { [10, 11, 13, 12] };
                    let v: Vec<_> = orden.iter().filter(|&&c| e.num(c).is_some()).map(|&c| p(c)).collect();
                    if e.tipo == "3DFACE" {
                        let v: Vec<_> = v.iter().map(|&(x, y)| (x, y, 0.0)).collect();
                        self.polilinea(m, &v, true, &color);
                    } else {
                        let puntos: String = v.iter().map(|(x, y)| format!("{x},{} ", -y)).collect();
                        self.anotar(m, v);
                        self.poner(m, &format!("<polygon points=\"{puntos}\"/>"), &color, true);
                    }
                }
                "TEXT" | "ATTRIB" => {
                    let horizontal = e.entero(72);
                    let vertical = e.entero(if e.tipo == "TEXT" { 73 } else { 74 });
                    // Con alineación, el punto que vale es el segundo.
                    let lugar = if (horizontal != 0 || vertical != 0) && e.num(11).is_some() { p(11) } else { p(10) };
                    let ancla = match horizontal {
                        1 | 4 => "middle",
                        2 => "end",
                        _ => "start",
                    };
                    let sube = match vertical {
                        2 => -0.5,
                        3 => -1.0,
                        _ if horizontal == 4 => -0.5,
                        _ => 0.0,
                    };
                    let t = lineas_de_texto(e.texto(1).unwrap_or(""));
                    // El 70 con el bit 1 marca un atributo invisible.
                    if e.tipo != "ATTRIB" || e.entero(70) & 1 == 0 {
                        self.escribir_texto(m, lugar, e.n(40), e.n(50), &t, (ancla, sube), &color);
                    }
                }
                "MTEXT" => {
                    let todo: String = e.pares.iter().filter(|p| matches!(p.0, 1 | 3)).map(|p| p.1).collect();
                    let t = lineas_de_texto(&todo);
                    let alto = e.n(40);
                    let enganche = e.entero(71).clamp(1, 9);
                    let ancla = ["start", "middle", "end"][((enganche - 1) % 3) as usize];
                    // Desde el punto de enganche (arriba, centro o abajo) hasta la primera línea base.
                    let lineas = (t.len() - 1) as f64 * 5.0 / 3.0 + 1.0;
                    let sube = match (enganche - 1) / 3 {
                        0 => -1.0,
                        1 => lineas / 2.0 - 1.0,
                        _ => lineas - 1.0,
                    };
                    let giro = match e.num(11) {
                        Some(x) => e.n(21).atan2(x).to_degrees(),
                        None => e.n(50),
                    };
                    self.escribir_texto(m, p(10), alto, giro, &t, (ancla, sube), &color);
                }
                "INSERT" | "DIMENSION" => {
                    let nombre = e.texto(2).unwrap_or("");
                    let Some((base, partes)) = self.bloques.remove_entry(nombre) else {
                        self.sin_soporte.push(format!("bloque «{nombre}»"));
                        return Ok(());
                    };
                    let (origen, hijas) = partes;
                    let resultado = (|| -> Result<()> {
                        if nivel >= 12 {
                            return Err(super::abrir_mal("bloques anidados sin fin"));
                        }
                        if e.tipo == "DIMENSION" {
                            // El bloque de una cota ya está en coordenadas del plano.
                            for h in &hijas {
                                self.pintar(h, m, Some(&color), nivel + 1)?;
                            }
                            return Ok(());
                        }
                        let (sx, sy) = (e.num(41).unwrap_or(1.0), e.num(42).unwrap_or(1.0));
                        let (s, c) = e.n(50).to_radians().sin_cos();
                        let (columnas, filas) = (e.entero(70).clamp(1, 1000), e.entero(71).clamp(1, 1000));
                        for i in 0..columnas {
                            for j in 0..filas {
                                let (dx, dy) = (i as f64 * e.n(44), j as f64 * e.n(45));
                                let paso = Afin([c, s, -s, c, e.n(10) + c * dx - s * dy, e.n(20) + s * dx + c * dy])
                                    .por(Afin([sx, 0.0, 0.0, sy, -origen.0 * sx, -origen.1 * sy]));
                                for h in &hijas {
                                    self.pintar(h, m.por(paso), Some(&color), nivel + 1)?;
                                }
                            }
                        }
                        for h in &e.hijas {
                            self.pintar(h, m, Some(&color), nivel + 1)?;
                        }
                        Ok(())
                    })();
                    self.bloques.insert(base, (origen, hijas));
                    resultado?;
                }
                // Puntos, guías y definiciones que no se imprimen.
                "POINT" | "VIEWPORT" | "ATTDEF" | "XLINE" | "RAY" | "SEQEND" | "VERTEX" => {}
                otro => self.sin_soporte.push(otro.to_owned()),
            }
            Ok(())
        }
    }

    /// Curva NURBS como una sucesión de puntos; sin puntos de control, une los de paso.
    fn spline(e: &Entidad) -> Vec<(f64, f64)> {
        let control: Vec<_> = e.todos(10).into_iter().zip(e.todos(20)).collect();
        let nudos = e.todos(40);
        let grado = e.entero(71).clamp(1, 11) as usize;
        if control.len() <= grado || nudos.len() != control.len() + grado + 1 || control.len() > 5000 {
            return e.todos(11).into_iter().zip(e.todos(21)).collect();
        }
        let pesos = e.todos(41);
        let mut puntos = Vec::new();
        for k in grado..control.len() {
            if nudos[k + 1] <= nudos[k] {
                continue;
            }
            for paso in 0..=16 {
                let u = nudos[k] + (nudos[k + 1] - nudos[k]) * f64::from(paso) / 16.0;
                // De Boor en coordenadas homogéneas.
                let mut d: Vec<[f64; 3]> = (0..=grado)
                    .map(|j| {
                        let i = j + k - grado;
                        let w = pesos.get(i).copied().unwrap_or(1.0);
                        [control[i].0 * w, control[i].1 * w, w]
                    })
                    .collect();
                for r in 1..=grado {
                    for j in (r..=grado).rev() {
                        let i = j + k - grado;
                        let largo = nudos[i + grado + 1 - r] - nudos[i];
                        let a = if largo > 0.0 { (u - nudos[i]) / largo } else { 0.0 };
                        d[j] = std::array::from_fn(|n| (1.0 - a) * d[j - 1][n] + a * d[j][n]);
                    }
                }
                let [x, y, w] = d[grado];
                if w != 0.0 {
                    puntos.push((x / w, y / w));
                }
            }
        }
        puntos
    }

}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn las_referencias_externas_se_vacian() {
        let s = limpiar_svg(
            "<?xml version='1.0' encoding='UTF-16'?><svg><image xlink:href=\"file:///c:/x.png\"/><use href='#a'/>\
             <image href = \"http://y/z\"/><rect fill=\"url(#g)\" style=\"fill:url('http://y')\"/><style>@import url(a.css);</style></svg>",
        );
        assert!(!s.contains("file:") && !s.contains("http") && !s.contains("@import") && !s.contains("a.css"), "{s}");
        assert!(s.contains("href='#a'") && s.contains("url(#g)") && s.starts_with("<svg>"), "{s}");
    }

    #[test]
    fn cambia_el_marco_sin_tocar_lo_demas() {
        let s = con_marco("<!-- <svg --><svg width='1' stroke-width=\"2\" viewBox=\"0 0 1 1\"><g/></svg>", "1 2 3 4", "5mm", "6mm");
        assert_eq!(atributo(etiqueta_raiz(&s).unwrap(), "stroke-width"), Some("2"), "{s}");
        assert!(s.contains("viewBox=\"1 2 3 4\""), "{s}");
        assert_eq!(en_mm("2cm"), Some(20.0));
        assert_eq!(en_mm("50%"), None);
    }
}

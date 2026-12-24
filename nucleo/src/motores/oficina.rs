//! LibreOffice: documentos, hojas y presentaciones.
use super::{comprimidos, texto};
use crate::{Contexto, Error, Familia, Formato, Motor, Result, Trabajo, proceso};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Seek, SeekFrom},
    os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    process::Command,
    sync::{Mutex, TryLockError},
    thread,
    time::Duration,
};

pub struct Oficina;

pub(super) const M_CLAVE: &str = "Este archivo tiene contraseña. Quítala antes de convertirlo.";
const M_NO_CABE: &str = "Esta tabla es demasiado grande para ese formato y se perderían datos.";
const M_DANADO: &str = "No pude convertir este archivo. Puede que esté dañado.";

const ENTRADAS_DOC: [&str; 6] = ["docx", "doc", "odt", "rtf", "txt", "html"];
const SALIDAS_DOC: [&str; 7] = ["docx", "doc", "odt", "rtf", "txt", "pdf", "html"];
const ENTRADAS_HOJA: [&str; 4] = ["xlsx", "xls", "ods", "csv"];
const SALIDAS_HOJA: [&str; 5] = ["xlsx", "xls", "ods", "csv", "pdf"];
const ENTRADAS_PRES: [&str; 3] = ["pptx", "ppt", "odp"];
const SALIDAS_PRES: [&str; 4] = ["pptx", "ppt", "odp", "pdf"];

/// El contenido de un documento no es de fiar: sin macros y sin traer nada de fuera.
const AJUSTES: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<oor:items xmlns:oor="http://openoffice.org/2001/registry" xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance">
<item oor:path="/org.openoffice.Office.Common/Security/Scripting"><prop oor:name="MacroSecurityLevel" oor:op="fuse"><value>3</value></prop></item>
<item oor:path="/org.openoffice.Office.Common/Security/Scripting"><prop oor:name="DisableMacrosExecution" oor:op="fuse"><value>true</value></prop></item>
<item oor:path="/org.openoffice.Office.Common/Security/Scripting"><prop oor:name="BlockUntrustedRefererLinks" oor:op="fuse"><value>true</value></prop></item>
<item oor:path="/org.openoffice.Office.Writer/Content/Update"><prop oor:name="Link" oor:op="fuse"><value>0</value></prop></item>
<item oor:path="/org.openoffice.Office.Calc/Content/Update"><prop oor:name="Link" oor:op="fuse"><value>1</value></prop></item>
</oor:items>
"#;

impl Motor for Oficina {
    fn convierte(&self, de: &Formato, a: &Formato) -> bool {
        if de.id == a.id {
            return false;
        }
        match de.familia {
            Familia::Documento if de.id == "pdf" => ["docx", "odt", "rtf"].contains(&a.id),
            Familia::Documento => ENTRADAS_DOC.contains(&de.id) && SALIDAS_DOC.contains(&a.id),
            Familia::Hoja => ENTRADAS_HOJA.contains(&de.id) && SALIDAS_HOJA.contains(&a.id),
            Familia::Presentacion => ENTRADAS_PRES.contains(&de.id) && SALIDAS_PRES.contains(&a.id),
            _ => false,
        }
    }

    fn convertir(&self, t: &Trabajo, ctx: &Contexto) -> Result<()> {
        let mut habia_texto = false;
        let mut infiltro = filtro_de_entrada(t.de.id).to_owned();
        let mut entrada = match t.de.id {
            "txt" | "csv" => {
                let mut s = texto::decodificar(&fs::read(t.origen)?);
                habia_texto = !s.trim().is_empty();
                if t.de.id == "csv" {
                    let csv = analizar_csv(&mut s);
                    csv.caben_en(t.a.id)?;
                    infiltro = csv.filtro;
                }
                let e = t.auxiliar.join(format!("entrada.{}", t.de.id));
                fs::write(&e, s)?;
                e
            }
            "html" => {
                // La copia se aleja de sus imágenes, así que van dentro del propio HTML.
                let carpeta = std::path::absolute(t.origen)?.parent().map(Path::to_path_buf).unwrap_or_default();
                let e = t.auxiliar.join("entrada.html");
                fs::write(&e, incrustar_imagenes(&fs::read(t.origen)?, &carpeta))?;
                e
            }
            _ => t.copia_segura()?,
        };
        habia_texto |= tenia_texto(&entrada, t.de.id);

        let fallo = |detalle: String| {
            Error::motor(if protegido(t.origen, t.de.id) { M_CLAVE } else { M_DANADO }, detalle)
        };

        if t.a.id == "csv" {
            // El orden de las hojas solo se puede leer de XLSX u ODS.
            if t.de.id == "xls" {
                entrada = soffice(ctx, t, &infiltro, "ods:calc8", &entrada, "paso", &fallo)?.remove(0);
                infiltro = filtro_de_entrada("ods").into();
            }
            return a_csv(t, ctx, &infiltro, &entrada, &fallo);
        }

        if t.a.id == "xls" && t.de.id != "csv" {
            // En ODS las filas repetidas vienen resumidas; en XLSX cada celda dice dónde está.
            let xlsx = match t.de.id {
                "xlsx" => entrada.clone(),
                _ => soffice(ctx, t, &infiltro, filtro_de_salida(t.de.familia, "xlsx"), &entrada, "medir", &fallo)?.remove(0),
            };
            cabe_en_xls(&xlsx)?;
        }

        // De PDF a RTF directo, LibreOffice convierte el texto en rótulos de adorno; pasando por DOCX no.
        if t.de.id == "pdf" && t.a.id == "rtf" {
            entrada = soffice(ctx, t, &infiltro, filtro_de_salida(t.de.familia, "docx"), &entrada, "paso", &fallo)?.remove(0);
            infiltro = filtro_de_entrada("docx").into();
        }

        let salida = soffice(ctx, t, &infiltro, filtro_de_salida(t.de.familia, t.a.id), &entrada, "salida", &fallo)?;
        let creado = salida.iter().find(|p| p.extension().is_some_and(|e| e == t.a.id));
        let creado = creado.ok_or_else(|| Error::ResultadoInvalido(format!("no se creó el {}", t.a.id)))?;
        verificar(creado, t.a.id, habia_texto)?;
        fs::rename(creado, t.archivo_salida())?;
        Ok(())
    }
}

fn filtro_de_entrada(id: &str) -> &'static str {
    // Fijar el filtro evita que un archivo dañado se importe como texto lleno de basura.
    match id {
        "docx" => "MS Word 2007 XML",
        "doc" => "MS Word 97",
        "odt" => "writer8",
        "rtf" => "Rich Text Format",
        "txt" => "Text (encoded):UTF8",
        "html" => "HTML (StarWriter)",
        "pdf" => "writer_pdf_import",
        "xlsx" => "Calc MS Excel 2007 XML",
        "xls" => "MS Excel 97",
        "ods" => "calc8",
        "pptx" => "Impress MS PowerPoint 2007 XML",
        "ppt" => "MS PowerPoint 97",
        "odp" => "impress8",
        _ => "",
    }
}

fn filtro_de_salida(familia: Familia, id: &str) -> &'static str {
    match (familia, id) {
        (Familia::Hoja, "pdf") => "pdf:calc_pdf_Export",
        (Familia::Presentacion, "pdf") => "pdf:impress_pdf_Export",
        (_, "pdf") => "pdf:writer_pdf_Export",
        (_, "docx") => "docx:MS Word 2007 XML",
        (_, "doc") => "doc:MS Word 97",
        (_, "odt") => "odt:writer8",
        (_, "rtf") => "rtf:Rich Text Format",
        (_, "txt") => "txt:Text (encoded):UTF8",
        (_, "html") => "html:HTML (StarWriter):EmbedImages",
        (_, "xlsx") => "xlsx:Calc MS Excel 2007 XML",
        (_, "xls") => "xls:MS Excel 97",
        (_, "ods") => "ods:calc8",
        (_, "pptx") => "pptx:Impress MS PowerPoint 2007 XML",
        (_, "ppt") => "ppt:MS PowerPoint 97",
        _ => "odp:impress8",
    }
}

/// `file:///C:/...` con los espacios y acentos codificados.
fn como_url(p: &Path) -> String {
    let mut u = String::from("file:///");
    for b in p.to_string_lossy().replace('\\', "/").bytes() {
        if b.is_ascii_alphanumeric() || b"/:-_.~".contains(&b) {
            u.push(b as char);
        } else {
            u.push_str(&format!("%{b:02X}"));
        }
    }
    u
}

/// Ejecuta LibreOffice y devuelve los archivos creados en `auxiliar/<carpeta>`.
pub(super) fn soffice(
    ctx: &Contexto,
    t: &Trabajo,
    infiltro: &str,
    a: &str,
    entrada: &Path,
    carpeta: &str,
    fallo: &dyn Fn(String) -> Error,
) -> Result<Vec<PathBuf>> {
    let programa = ctx.programa("libreoffice/program/soffice.com")?;
    let destino = std::path::absolute(t.auxiliar.join(carpeta))?;
    fs::create_dir_all(&destino)?;

    // Dos LibreOffice no pueden compartir perfil, y crear uno nuevo tarda: se reutiliza por turnos.
    static TURNO: Mutex<()> = Mutex::new(());
    let _turno = loop {
        match TURNO.try_lock() {
            Ok(g) => break g,
            Err(TryLockError::Poisoned(g)) => break g.into_inner(),
            Err(TryLockError::WouldBlock) => {
                ctx.comprobar_cancelacion()?;
                thread::sleep(Duration::from_millis(50));
            }
        }
    };
    let compartido = std::env::temp_dir().join("convertidor-libreoffice");
    // Otra ventana del programa puede estar usándolo: el candado se suelta solo al cerrarse.
    let candado = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .share_mode(0)
        .open(compartido.with_extension("lock"));
    let perfil = if candado.is_ok() { compartido } else { std::path::absolute(t.auxiliar.join("perfil"))? };
    let ajustes = perfil.join("user/registrymodifications.xcu");
    let listos = fs::read_to_string(&ajustes)
        .is_ok_and(|s| s.contains("DisableMacrosExecution") && s.contains("BlockUntrustedRefererLinks"));
    if !listos {
        fs::create_dir_all(perfil.join("user"))?;
        fs::write(&ajustes, AJUSTES)?;
    }

    let mut cmd = Command::new(programa);
    cmd.args(["--headless", "--norestore", "--nologo", "--nodefault", "--nolockcheck"])
        .arg(format!("-env:UserInstallation={}", como_url(&perfil)));
    if !infiltro.is_empty() {
        cmd.arg(format!("--infilter={infiltro}"));
    }
    cmd.args(["--convert-to", a, "--outdir"]).arg(&destino).arg(std::path::absolute(entrada)?);
    let s = proceso::ejecutar(&mut cmd, ctx)?;

    // LibreOffice sale con 0 aunque falle: lo que cuenta es si creó el archivo.
    let ext = a.split(':').next().unwrap_or(a);
    let mut creados: Vec<PathBuf> = fs::read_dir(&destino)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == ext))
        .collect();
    creados.sort();
    if !s.bien() || creados.is_empty() {
        return Err(fallo(format!("código {:?}\n{}\n{}", s.codigo, s.stdout, s.stderr)));
    }
    Ok(creados)
}

// ---------------------------------------------------------------------------------------------
// HTML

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

/// La imagen como `data:`, solo si es un archivo de la carpeta del documento (o de una de dentro).
fn como_datos(src: &str, carpeta: &Path) -> Option<String> {
    let mut bytes = Vec::new();
    let mut resto = src.as_bytes();
    while let Some((&c, r)) = resto.split_first() {
        let hex = (c == b'%').then(|| r.get(..2)).flatten();
        match hex.and_then(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok()) {
            Some(b) => {
                bytes.push(b);
                resto = &r[2..];
            }
            None => {
                bytes.push(c);
                resto = r;
            }
        }
    }
    let ruta = texto::decodificar(&bytes).replace('\\', "/");
    if ruta.contains(':') || ruta.starts_with('/') || ruta.split('/').any(|p| p == "..") {
        return None;
    }
    let tipo = match Path::new(&ruta).extension()?.to_str()?.to_lowercase().as_str() {
        "png" => "png",
        "jpg" | "jpeg" => "jpeg",
        "gif" => "gif",
        "bmp" => "bmp",
        "webp" => "webp",
        "svg" => "svg+xml",
        _ => return None,
    };
    Some(format!("data:image/{tipo};base64,{}", base64(&fs::read(carpeta.join(ruta)).ok()?)))
}

/// Trabaja sobre los bytes para no cambiar la codificación que declare la página.
fn incrustar_imagenes(html: &[u8], carpeta: &Path) -> Vec<u8> {
    let minusculas = html.to_ascii_lowercase();
    let buscar = |desde: usize, que: &[u8]| {
        minusculas[desde..].windows(que.len()).position(|v| v == que).map(|i| i + desde)
    };
    let (mut salida, mut copiado, mut i) = (Vec::new(), 0, 0);
    while let Some(etiqueta) = buscar(i, b"<img") {
        let fin = buscar(etiqueta, b">").unwrap_or(html.len());
        i = etiqueta + 4;
        let Some(src) = buscar(i, b"src=").filter(|&p| p < fin) else { continue };
        let comilla = html.get(src + 4).copied().filter(|c| matches!(c, b'"' | b'\''));
        let Some(comilla) = comilla else { continue };
        let desde = src + 5;
        let Some(hasta) = buscar(desde, &[comilla]) else { continue };
        if let Some(datos) = como_datos(&texto::decodificar(&html[desde..hasta]), carpeta) {
            salida.extend_from_slice(&html[copiado..desde]);
            salida.extend_from_slice(datos.as_bytes());
            copiado = hasta;
        }
    }
    salida.extend_from_slice(&html[copiado..]);
    salida
}

// ---------------------------------------------------------------------------------------------
// CSV

struct Csv {
    filtro: String,
    filas: usize,
    columnas: usize,
}

impl Csv {
    /// LibreOffice recorta sin avisar lo que no cabe en una hoja.
    fn caben_en(&self, destino: &str) -> Result<()> {
        let (filas, columnas) = if destino == "xls" { (65_536, 256) } else { (1_048_576, 16_384) };
        if self.filas <= filas && self.columnas <= columnas && self.filtro.len() < 30_000 {
            return Ok(());
        }
        Err(Error::motor(M_NO_CABE, format!("{} filas, {} columnas", self.filas, self.columnas)))
    }
}

/// XLS termina en la columna IV y la fila 65 536; LibreOffice recorta el resto sin avisar.
fn cabe_en_xls(xlsx: &Path) -> Result<()> {
    for i in 1..=nombres_de_hojas(xlsx)?.len() {
        let xml = parte_zip(xlsx, &format!("xl/worksheets/sheet{i}.xml")).unwrap_or_default();
        if let Some(celda) = celda_fuera_de_xls(&xml) {
            return Err(Error::motor(M_NO_CABE, format!("hoja {i}, celda {celda}")));
        }
    }
    Ok(())
}

/// Primera celda con contenido que no cabe. Las vacías (`<c .../>`) solo llevan formato.
fn celda_fuera_de_xls(xml: &str) -> Option<&str> {
    xml.split("<c r=\"").skip(1).find_map(|r| {
        let (celda, resto) = r.split_once('"')?;
        let letras = celda.find(|c: char| c.is_ascii_digit())?;
        let columna = celda[..letras].bytes().fold(0u32, |n, b| n * 26 + u32::from(b - b'A' + 1));
        let fila: u32 = celda[letras..].parse().ok()?;
        let vacia = resto.split_once('>').is_some_and(|(e, _)| e.ends_with('/'));
        (!vacia && (columna > 256 || fila > 65_536)).then_some(celda)
    })
}

fn filas_csv(s: &str, separador: char, maximo: usize) -> Vec<Vec<String>> {
    let (mut filas, mut fila, mut campo, mut comillas) = (Vec::new(), Vec::new(), String::new(), false);
    let mut c = s.chars().peekable();
    while let Some(x) = c.next() {
        if comillas {
            match x {
                '"' if c.peek() == Some(&'"') => {
                    c.next();
                    campo.push('"');
                }
                '"' => comillas = false,
                _ => campo.push(x),
            }
        } else if x == '"' && campo.is_empty() {
            comillas = true;
        } else if x == separador {
            fila.push(std::mem::take(&mut campo));
        } else if x == '\n' {
            fila.push(std::mem::take(&mut campo));
            filas.push(std::mem::take(&mut fila));
            if filas.len() >= maximo {
                return filas;
            }
        } else if x != '\r' {
            campo.push(x);
        }
    }
    if !campo.is_empty() || !fila.is_empty() {
        fila.push(campo);
        filas.push(fila);
    }
    filas
}

/// Número que se puede guardar como tal sin que cambie al volver a escribirlo.
fn es_numero(v: &str, decimal: char) -> bool {
    let sin_signo = v.strip_prefix('-').unwrap_or(v);
    let (entero, decimales) = match sin_signo.split_once(decimal) {
        Some((e, d)) => (e, Some(d)),
        None => (sin_signo, None),
    };
    let cifras = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    cifras(entero)
        && (entero == "0" || !entero.starts_with('0'))
        && decimales.is_none_or(|d| cifras(d) && !d.ends_with('0'))
        && entero.len() + decimales.map_or(0, str::len) <= 15
        && !(v.starts_with('-') && sin_signo == "0")
}

/// Elige separador y decide qué columnas entran como texto para que nada cambie
/// (ceros a la izquierda, códigos largos, «1-2», fórmulas).
fn analizar_csv(s: &mut String) -> Csv {
    let mut elegido = None;
    if let Some(resto) = s.strip_prefix("sep=") {
        elegido = resto.chars().next();
        *s = resto.split_once('\n').map_or(String::new(), |(_, r)| r.to_owned());
    }
    let separador = elegido.unwrap_or_else(|| {
        let mut mejor = (0, 0, ',');
        for sep in [';', '\t', ','] {
            let filas = filas_csv(s, sep, 100);
            let ancho = filas.first().map_or(0, Vec::len);
            let iguales = filas.iter().filter(|f| f.len() == ancho).count();
            let puntos = if ancho > 1 { iguales * 1000 / filas.len() } else { 0 };
            if puntos > 0 && (puntos, ancho) > (mejor.0, mejor.1) {
                mejor = (puntos, ancho, sep);
            }
        }
        mejor.2
    });

    let filas = filas_csv(s, separador, usize::MAX);
    let columnas = filas.iter().map(Vec::len).max().unwrap_or(0);
    let coma = separador != ',' && filas.iter().flatten().any(|v| v.contains(',') && es_numero(v, ','));
    let decimal = if coma { ',' } else { '.' };
    let mut tipos = Vec::new();
    for i in 0..columnas {
        let mut numeros = 0;
        let de_texto = filas.iter().enumerate().any(|(n, f)| {
            let v = f.get(i).map_or("", String::as_str);
            if v.is_empty() {
                return false;
            }
            if es_numero(v, decimal) {
                numeros += 1;
                return false;
            }
            // La primera fila puede ser un título.
            !(n == 0 && v.chars().next().is_some_and(char::is_alphabetic))
        });
        if de_texto || numeros == 0 {
            tipos.push(format!("{}/2", i + 1));
        }
    }
    let idioma = if coma { 3082 } else { 1033 };
    Csv {
        filtro: format!(
            "Text - txt - csv (StarCalc):{},34,76,1,{},{idioma},false,false",
            separador as u32,
            tipos.join("/")
        ),
        filas: filas.len(),
        columnas,
    }
}

fn a_csv(t: &Trabajo, ctx: &Contexto, infiltro: &str, entrada: &Path, fallo: &dyn Fn(String) -> Error) -> Result<()> {
    // Coma, comillas, UTF-8, tal como se ve en pantalla y una hoja por archivo (-1).
    const FILTRO: &str = "csv:Text - txt - csv (StarCalc):44,34,76,1,,1033,false,true,true,false,false,-1";
    let mut creados = soffice(ctx, t, infiltro, FILTRO, entrada, "salida", fallo)?;

    let base = entrada.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let mut ordenados = Vec::new();
    for hoja in nombres_de_hojas(entrada)? {
        let nombre = format!("{base}-{hoja}.csv");
        if let Some(i) = creados.iter().position(|p| p.file_name().is_some_and(|n| n.to_string_lossy() == nombre)) {
            ordenados.push(creados.remove(i));
        }
    }
    ordenados.append(&mut creados);

    let varias = ordenados.len() > 1;
    for (i, p) in ordenados.iter().enumerate() {
        let mut datos = fs::read(p)?;
        if std::str::from_utf8(&datos).is_err() {
            return Err(Error::ResultadoInvalido("el CSV no es UTF-8".into()));
        }
        // La marca hace que Excel muestre bien los acentos.
        if !datos.starts_with(&[0xef, 0xbb, 0xbf]) {
            datos.splice(0..0, [0xef, 0xbb, 0xbf]);
        }
        let destino =
            if varias { t.salida.join(format!("hoja-{:04}.csv", i + 1)) } else { t.archivo_salida() };
        fs::write(destino, datos)?;
    }
    Ok(())
}

fn nombres_de_hojas(ruta: &Path) -> Result<Vec<String>> {
    let (parte, marca) = if ruta.extension().is_some_and(|e| e == "xlsx") {
        ("xl/workbook.xml", "<sheet name=\"")
    } else {
        ("content.xml", "<table:table table:name=\"")
    };
    let xml = comprimidos::entrada_zip(ruta, parte)?.unwrap_or_default();
    Ok(String::from_utf8_lossy(&xml)
        .split(marca)
        .skip(1)
        .filter_map(|r| r.split_once('"'))
        .map(|(n, _)| {
            n.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
        })
        .collect())
}

// ---------------------------------------------------------------------------------------------
// Comprobaciones

fn parte_zip(ruta: &Path, nombre: &str) -> Option<String> {
    let x = comprimidos::entrada_zip(ruta, nombre).ok()??;
    Some(String::from_utf8_lossy(&x).into_owned())
}

/// Texto de los `<w:t>` de un DOCX: lo demás pueden ser números de posición.
fn texto_docx(xml: &str) -> String {
    xml.split("<w:t")
        .skip(1)
        .filter(|r| r.starts_with('>') || r.starts_with(' '))
        .filter_map(|r| r.split_once('>')?.1.split_once('<'))
        .map(|(t, _)| t.trim())
        .collect()
}

fn texto_odf(xml: &str) -> String {
    let cuerpo = xml.find("<office:body").map_or("", |i| &xml[i..]);
    texto::sin_etiquetas(cuerpo)
}

/// ¿Hay letras fuera de las tablas internas del RTF?
fn rtf_con_texto(s: &str) -> bool {
    let b = s.as_bytes();
    let (mut i, mut nivel, mut omitir) = (0, 0usize, None);
    while i < b.len() {
        match b[i] {
            b'{' => {
                nivel += 1;
                let r = &s.as_bytes()[i + 1..];
                let tabla = [&b"\\*"[..], b"\\fonttbl", b"\\colortbl", b"\\stylesheet", b"\\info", b"\\pict", b"\\sp{"];
                // `\*\shpinst` es un cuadro de texto: dentro sí hay texto de la persona.
                if omitir.is_none() && tabla.iter().any(|t| r.starts_with(t)) && !r.starts_with(b"\\*\\shpinst") {
                    omitir = Some(nivel);
                }
            }
            b'}' => {
                if omitir == Some(nivel) {
                    omitir = None;
                }
                nivel = nivel.saturating_sub(1);
            }
            b'\\' => {
                if omitir.is_none() && (b[i + 1..].starts_with(b"'") || (b[i + 1..].starts_with(b"u") && b.get(i + 2).is_some_and(u8::is_ascii_digit))) {
                    return true;
                }
                i += 1;
                while i < b.len() && b[i].is_ascii_alphabetic() {
                    i += 1;
                }
                while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'-') {
                    i += 1;
                }
                // Un espacio cierra la palabra de control; cualquier otra cosa se vuelve a mirar.
                if i < b.len() && b[i] != b' ' && b[i - 1] != b'\\' {
                    continue;
                }
            }
            c if omitir.is_none() && c.is_ascii_alphanumeric() => return true,
            _ => {}
        }
        i += 1;
    }
    false
}

/// Solo responde que sí cuando es seguro que el original tiene texto.
fn tenia_texto(ruta: &Path, id: &str) -> bool {
    match id {
        "docx" => parte_zip(ruta, "word/document.xml").is_some_and(|x| !texto_docx(&x).is_empty()),
        "odt" => parte_zip(ruta, "content.xml").is_some_and(|x| !texto_odf(&x).is_empty()),
        "pdf" => fs::read(ruta).is_ok_and(|d| d.windows(5).any(|v| v == b"/Font")),
        _ => false,
    }
}

pub(super) fn protegido(ruta: &Path, id: &str) -> bool {
    let contiene = |aguja: &[u8]| fs::read(ruta).is_ok_and(|d| d.windows(aguja.len()).any(|v| v == aguja));
    // El bloque de datos de Word y Excel antiguos empieza casi siempre en el byte 512.
    let en_512 = || {
        let mut v = vec![0; 4096];
        let n = File::open(ruta).and_then(|mut f| {
            f.seek(SeekFrom::Start(512))?;
            f.read(&mut v)
        });
        v.truncate(n.unwrap_or(0));
        v
    };
    match id {
        "pdf" => contiene(b"/Encrypt"),
        "odt" | "ods" | "odp" => parte_zip(ruta, "META-INF/manifest.xml").is_some_and(|x| x.contains("encryption-data")),
        "doc" => {
            let v = en_512();
            v.starts_with(&[0xec, 0xa5]) && v.get(11).is_some_and(|b| b & 1 != 0)
        }
        // Registro FILEPASS justo después del inicio del libro.
        "xls" => en_512().windows(4).any(|v| v == [0x2f, 0, 0x36, 0] || v == [0x2f, 0, 6, 0]),
        "ppt" => contiene(b"E\0n\0c\0r\0y\0p\0t\0e\0d\0S\0u\0m\0m\0a\0r\0y\0"),
        _ => false,
    }
}

fn verificar(ruta: &Path, id: &str, habia_texto: bool) -> Result<()> {
    let mal = |d: &str| Error::ResultadoInvalido(d.to_owned());
    let xml = |nombre: &str| parte_zip(ruta, nombre).ok_or_else(|| mal(&format!("falta {nombre}")));
    let hay_texto = match id {
        "docx" => !texto_docx(&xml("word/document.xml")?).is_empty(),
        "odt" => !texto_odf(&xml("content.xml")?).is_empty(),
        "xlsx" => xml("xl/workbook.xml").map(|_| true)?,
        "pptx" => xml("ppt/presentation.xml").map(|_| true)?,
        "ods" | "odp" => xml("content.xml").map(|_| true)?,
        _ => {
            let d = fs::read(ruta)?;
            match id {
                "pdf" => {
                    let cola = &d[d.len().saturating_sub(1024)..];
                    if !d.starts_with(b"%PDF-") || !cola.windows(5).any(|v| v == b"%%EOF") {
                        return Err(mal("PDF incompleto"));
                    }
                    true
                }
                "doc" | "xls" | "ppt" => {
                    if !d.starts_with(&[0xd0, 0xcf, 0x11, 0xe0]) {
                        return Err(mal("no es un archivo de Office antiguo"));
                    }
                    true
                }
                "rtf" => {
                    let s = String::from_utf8_lossy(&d);
                    if !s.starts_with("{\\rtf") {
                        return Err(mal("RTF sin cabecera"));
                    }
                    rtf_con_texto(&s)
                }
                _ => {
                    let s = String::from_utf8(d).map_err(|_| mal("el resultado no es UTF-8"))?;
                    if id == "html" {
                        let cuerpo = s.find("<body").map_or("", |i| &s[i..]);
                        !texto::sin_etiquetas(cuerpo).is_empty()
                    } else {
                        !s.trim_start_matches('\u{feff}').trim().is_empty()
                    }
                }
            }
        }
    };
    if habia_texto && !hay_texto {
        return Err(mal("el original tenía texto y el resultado no"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn columnas_de_texto(csv: &str) -> String {
        analizar_csv(&mut csv.to_owned()).filtro.split(':').nth(1).unwrap().to_owned()
    }

    #[test]
    fn csv_elige_separador_y_protege_los_codigos() {
        let f = columnas_de_texto("codigo;precio;nota\r\n00123;1,5;\"a;b\"\r\n7;2;1-2\r\n");
        assert_eq!(f, "59,34,76,1,1/2/3/2,3082,false,false");
        let f = columnas_de_texto("n,largo,formula\n1.25,1234567890123456,=1+1\n");
        assert_eq!(f, "44,34,76,1,2/2/3/2,1033,false,false");
        assert!(es_numero("-10", '.') && !es_numero("1.50", '.') && !es_numero("007", '.'));
    }

    #[test]
    fn detecta_celdas_que_xls_recortaria() {
        let xml = |c: &str| format!("<row><c r=\"A1\"><v>1</v></c>{c}</row>");
        assert_eq!(celda_fuera_de_xls(&xml("<c r=\"IV65536\" t=\"s\"><v>2</v></c>")), None);
        assert_eq!(celda_fuera_de_xls(&xml("<c r=\"A65537\"><v>2</v></c>")), Some("A65537"));
        assert_eq!(celda_fuera_de_xls(&xml("<c r=\"IW1\"><v>2</v></c>")), Some("IW1"));
        assert_eq!(celda_fuera_de_xls(&xml("<c r=\"A70000\" s=\"3\"/>")), None);
    }

    #[test]
    fn imagenes_del_html_solo_desde_su_carpeta() {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("a b.png"), b"abcd").unwrap();
        let h = incrustar_imagenes(b"<IMG SRC='a%20b.png'><img src=\"../x.png\"><img src=\"http://y/z.png\">", d.path());
        let esperado = "<IMG SRC='data:image/png;base64,YWJjZA=='><img src=\"../x.png\"><img src=\"http://y/z.png\">";
        assert_eq!(String::from_utf8(h).unwrap(), esperado);
    }

    #[test]
    fn rtf_distingue_texto_de_tablas_internas() {
        assert!(!rtf_con_texto(r"{\rtf1{\fonttbl{\f0 Arial;}}{\*\generator x;}\pard\par }"));
        assert!(rtf_con_texto(r"{\rtf1{\fonttbl{\f0 Arial;}}\pard\loch hola\par }"));
        assert!(rtf_con_texto(&r"{@rtf1{@shp{@*@shpinst{@sp{@sn a}{@sv 0}}{@shptxt hola}}}}".replace('@', "\\")));
        assert!(!rtf_con_texto(&r"{@rtf1{@shp{@*@shpinst{@sp{@sn a}{@sv 0}}}}}".replace('@', "\\")));
    }
}

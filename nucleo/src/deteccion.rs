//! Reconoce el formato por el contenido; la extensión solo decide cuando el contenido no basta.
use crate::{Error, Result, formato::{Familia, Formato, formato_cerrado, por_id, por_nombre}};
use std::{fs::File, io::{Read, Seek, SeekFrom}, path::Path};

const CABEZA: u64 = 64 * 1024;
const COLA: u64 = 256 * 1024;

pub fn detectar(ruta: &Path) -> Result<&'static Formato> {
    let mut a = File::open(ruta)?;
    let largo = a.metadata()?.len();
    if largo == 0 {
        return Err(Error::Vacio);
    }
    let mut cabeza = Vec::new();
    (&mut a).take(CABEZA).read_to_end(&mut cabeza)?;
    let mut cola = Vec::new();
    a.seek(SeekFrom::Start(largo.saturating_sub(COLA)))?;
    a.take(COLA).read_to_end(&mut cola)?;
    if office_cifrado(&cabeza, ruta)? {
        return Err(Error::ConContrasena);
    }
    let nombre = ruta.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if cabeza.starts_with(b"%!PS") || cabeza.starts_with(&[0xc5, 0xd0, 0xd3, 0xc6]) {
        return Err(Error::FormatoCerrado(
            "Este archivo es PostScript (EPS o Illustrator antiguo) y solo puedo crearlo, no abrirlo. Guárdalo como PDF o SVG en el programa de origen.",
        ));
    }
    reconocer(&cabeza, &cola, por_nombre(&nombre))
        .ok_or_else(|| formato_cerrado(&nombre).map_or(Error::NoReconocido, Error::FormatoCerrado))
}

/// Un DOCX, XLSX o PPTX con contraseña va dentro de un contenedor antiguo (OLE), en una entrada
/// llamada `EncryptedPackage`. Los nombres están en el directorio, cuya posición da la cabecera.
fn office_cifrado(c: &[u8], ruta: &Path) -> Result<bool> {
    if !c.starts_with(&[0xd0, 0xcf, 0x11, 0xe0, 0xa1, 0xb1, 0x1a, 0xe1]) || c.len() < 52 {
        return Ok(false);
    }
    let sector = 1u64 << u16::from_le_bytes([c[30], c[31]]).clamp(9, 12);
    let directorio = u64::from(u32::from_le_bytes([c[48], c[49], c[50], c[51]]));
    let mut a = File::open(ruta)?;
    a.seek(SeekFrom::Start((directorio + 1) * sector))?;
    let mut entradas = Vec::new();
    a.take(4096).read_to_end(&mut entradas)?;
    let nombre: Vec<u8> = "EncryptedPackage".encode_utf16().flat_map(u16::to_le_bytes).collect();
    Ok(contiene(&entradas, &nombre))
}

fn contiene(datos: &[u8], aguja: &[u8]) -> bool {
    datos.windows(aguja.len()).any(|v| v == aguja)
}

fn reconocer(c: &[u8], cola: &[u8], ext: Option<&'static Formato>) -> Option<&'static Formato> {
    let ext_es = |ids: &[&str]| ext.filter(|x| ids.contains(&x.id));
    let es = |firma: &[u8]| c.starts_with(firma);
    let en = |pos: usize, firma: &[u8]| c.get(pos..).is_some_and(|r| r.starts_with(firma));

    // Firmas de dos a cuatro bytes: un bordado EXP o JEF puede empezar igual por casualidad.
    let firma_corta = es(&[0, 0, 1, 0]) || es(&[0xff, 0x0a]) || (c[0] == 0xff && c.get(1).is_some_and(|b| b & 0xe0 == 0xe0));
    if firma_corta && ext.is_some_and(|x| x.familia == Familia::Bordado) {
        return ext;
    }

    let id = if es(b"\x89PNG\r\n\x1a\n") { "png" }
    else if es(b"\xff\xd8\xff") { "jpg" }
    else if es(b"GIF8") { "gif" }
    else if es(b"RIFF") && en(8, b"WEBP") { "webp" }
    else if es(b"RIFF") && en(8, b"WAVE") { "wav" }
    else if es(b"RIFF") && en(8, b"AVI ") { "avi" }
    else if es(b"FORM") && (en(8, b"AIFF") || en(8, b"AIFC")) { "aiff" }
    // Las fotos RAW son TIFF por dentro: ahí manda la extensión.
    else if es(b"II*\0") || es(b"MM\0*") { return ext_es(&["dng", "cr2", "nef", "arw"]).or(por_id("tiff")) }
    else if es(b"BM") && en(6, &[0, 0, 0, 0]) { "bmp" }
    else if es(&[0, 0, 1, 0]) { "ico" }
    else if es(b"8BPS") { "psd" }
    else if es(b"qoif") { "qoi" }
    else if es(b"gimp xcf") { "xcf" }
    else if es(&[0xff, 0x0a]) || en(4, b"JXL \r\n") { "jxl" }
    else if en(4, b"jP  \r\n") || es(&[0xff, 0x4f, 0xff, 0x51]) { "jp2" }
    else if en(4, b"ftyp") { return iso_bmff(c, ext) }
    else if es(b"fLaC") { "flac" }
    else if es(b"OggS") {
        if contiene(&c[..c.len().min(512)], b"OpusHead") { "opus" }
        else if contiene(&c[..c.len().min(512)], b"theora") { return None }
        else { "ogg" }
    }
    else if es(&[0x1a, 0x45, 0xdf, 0xa3]) { if contiene(&c[..c.len().min(256)], b"webm") { "webm" } else { "mkv" } }
    else if es(&[0x30, 0x26, 0xb2, 0x75, 0x8e, 0x66, 0xcf, 0x11]) { return ext_es(&["wma", "wmv"]).or(por_id("wmv")) }
    else if es(b"FLV\x01") { "flv" }
    else if es(&[0, 0, 1, 0xba]) || es(&[0, 0, 1, 0xb3]) { "mpg" }
    else if en(4, b"moov") || en(4, b"mdat") || en(4, b"wide") { "mov" }
    else if contiene(&c[..c.len().min(1024)], b"%PDF-") { return ext_es(&["ai"]).or(por_id("pdf")) }
    else if es(b"#PES") { "pes" }
    else if es(b"#PEC") { "pec" }
    else if es(b"LA:") && ext.is_none_or(|x| x.id != "txt") { "dst" }
    else if es(b"%vsm%") { "vp3" }
    else if es(&[0x5b, 0xaf, 0xc8, 0x00]) || es(&[0x5d, 0xfc, 0xc8, 0x00]) { "hus" }
    else if es(&[0xd7, 0xcd, 0xc6, 0x9a]) { "wmf" }
    else if es(&[1, 0, 0, 0]) && en(40, b" EMF") { "emf" }
    else if es(&[0xff, b'W', b'P', b'C']) { return ext_es(&["wpg"]) }
    else if es(b"RIFF") && (en(8, b"CDR") || en(8, b"cdr")) { "cdr" }
    else if es(b"RIFF") && en(8, b"CMX") { "cmx" }
    else if es(b"{\\rtf") { "rtf" }
    else if es(b"PK\x03\x04") || es(b"PK\x05\x06") {
        // CorelDRAW moderno también es un ZIP por fuera.
        return zip(c, cola).filter(|x| x.id != "zip" || ext_es(&["cdr"]).is_none()).or(por_id("cdr"))
    }
    else if es(b"7z\xbc\xaf\x27\x1c") { "7z" }
    else if es(b"Rar!\x1a\x07") { "rar" }
    else if es(&[0x1f, 0x8b]) { return ext_es(&["tar.gz", "svg"]) }
    else if es(b"\xfd7zXZ\0") { return ext_es(&["tar.xz"]) }
    else if en(257, b"ustar") { "tar" }
    // Word, Excel y PowerPoint antiguos comparten contenedor.
    else if es(&[0xd0, 0xcf, 0x11, 0xe0, 0xa1, 0xb1, 0x1a, 0xe1]) { return ext_es(&["doc", "xls", "ppt", "vsd", "pub"]) }
    else if es(b"ID3") || (c.len() > 1 && c[0] == 0xff && c[1] & 0xe6 == 0xe2) { "mp3" }
    else if c.len() > 1 && c[0] == 0xff && c[1] & 0xf6 == 0xf0 { "m4a" }
    else if es_texto(c) { return texto(c, ext) }
    // Ni TGA ni la mayoría de los bordados tienen firma: el motor dirá si el contenido no cuadra.
    else { return ext.filter(|x| x.id == "tga" || x.familia == Familia::Bordado || ["cgm", "fh", "dxf"].contains(&x.id)) };
    por_id(id)
}

fn iso_bmff(c: &[u8], ext: Option<&'static Formato>) -> Option<&'static Formato> {
    let marca = c.get(8..12)?;
    let largo = u32::from_be_bytes(c.get(..4)?.try_into().ok()?) as usize;
    let caja = &c[8..largo.clamp(12, c.len())];
    let id = if marca == b"avif" || marca == b"avis" || contiene(caja, b"avif") { "avif" }
    else if [&b"heic"[..], b"heix", b"hevc", b"heim", b"mif1", b"msf1"].contains(&marca) { "heic" }
    else if marca == b"qt  " { "mov" }
    else if marca.starts_with(b"M4A") || marca.starts_with(b"M4B") { "m4a" }
    else { return ext.filter(|x| ["m4a", "mov"].contains(&x.id)).or(por_id("mp4")) };
    por_id(id)
}

fn zip(c: &[u8], cola: &[u8]) -> Option<&'static Formato> {
    let inicio = &c[..c.len().min(200)];
    let id = if contiene(inicio, b"application/epub+zip") { "epub" }
    else if contiene(inicio, b"opendocument.text") { "odt" }
    else if contiene(inicio, b"opendocument.spreadsheet") { "ods" }
    else if contiene(inicio, b"opendocument.presentation") { "odp" }
    else if contiene(inicio, b"opendocument.graphics") { "odg" }
    else if contiene(cola, b"[Content_Types].xml") || contiene(c, b"[Content_Types].xml") {
        if contiene(cola, b"word/document") { "docx" }
        else if contiene(cola, b"xl/workbook") { "xlsx" }
        else if contiene(cola, b"ppt/presentation") { "pptx" }
        else if contiene(cola, b"visio/document") { "vsdx" }
        else { "zip" }
    } else { "zip" };
    por_id(id)
}

fn es_texto(c: &[u8]) -> bool {
    // UTF-16 con marca de orden, o cualquier cosa sin bytes de control raros.
    c.starts_with(&[0xff, 0xfe]) || c.starts_with(&[0xfe, 0xff])
        || !c.iter().any(|b| *b < 9 || (14..32).contains(b) && *b != 27)
}

fn texto(c: &[u8], ext: Option<&'static Formato>) -> Option<&'static Formato> {
    let inicio = String::from_utf8_lossy(&c[..c.len().min(4096)]).to_lowercase();
    if inicio.contains("<svg") && !inicio.contains("<html") {
        return por_id("svg");
    }
    // Un texto cuya extensión dice ser otra cosa (una "foto" con texto dentro) está dañado o mal nombrado.
    match ext {
        Some(x) if ["txt", "html", "md", "tex", "csv", "dxf", "cgm", "qcc", "iqp"].contains(&x.id) => Some(x),
        Some(x) if x.familia != Familia::Documento => None,
        _ if inicio.contains("<!doctype html") || inicio.contains("<html") => por_id("html"),
        None => por_id("txt"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(c: &[u8], nombre: &str) -> Option<&'static str> {
        reconocer(c, c, por_nombre(nombre)).map(|x| x.id)
    }

    #[test]
    fn manda_el_contenido_sobre_la_extension() {
        assert_eq!(id(b"\x89PNG\r\n\x1a\n....", "foto.jpg"), Some("png"));
    }

    #[test]
    fn texto_con_extension_de_foto_no_se_acepta() {
        assert_eq!(id(b"hola", "foto.png"), None);
    }

    #[test]
    fn office_moderno_con_contrasena() {
        let d = tempfile::tempdir().unwrap();
        let mut v = vec![0u8; 2048];
        v[..8].copy_from_slice(&[0xd0, 0xcf, 0x11, 0xe0, 0xa1, 0xb1, 0x1a, 0xe1]);
        v[30] = 9;
        v[48] = 1;
        let ruta = d.path().join("secreto.docx");
        std::fs::write(&ruta, &v).unwrap();
        assert!(matches!(detectar(&ruta), Err(Error::NoReconocido)));
        let nombre: Vec<u8> = "EncryptedPackage".encode_utf16().flat_map(u16::to_le_bytes).collect();
        v[1152..1152 + nombre.len()].copy_from_slice(&nombre);
        std::fs::write(&ruta, &v).unwrap();
        assert!(matches!(detectar(&ruta), Err(Error::ConContrasena)));
    }

    #[test]
    fn distingue_contenedores() {
        assert_eq!(id(b"PK\x03\x04 [Content_Types].xml word/document.xml", "x.docx"), Some("docx"));
        assert_eq!(id(b"PK\x03\x04 cosas", "x.zip"), Some("zip"));
        assert_eq!(id(b"II*\0 algo", "x.nef"), Some("nef"));
        assert_eq!(id(b"II*\0 algo", "x.tif"), Some("tiff"));
        assert_eq!(id(b"\0\0\0\x18ftypheic\0\0\0\0", "x.jpg"), Some("heic"));
        assert_eq!(id(b"\0\0\0\x18ftypisom\0\0\0\0", "x"), Some("mp4"));
    }

    #[test]
    fn bordados_y_dibujos() {
        assert_eq!(id(b"#PES0060\0\0", "x.dst"), Some("pes"));
        assert_eq!(id(b"LA:flor \r\0\x03\xf3", "x"), Some("dst"));
        assert_eq!(id(b"\x74\0\0\0\x14", "flor.jef"), Some("jef"));
        assert_eq!(id(b"hola", "flor.jef"), None);
        assert_eq!(id(&[0, 0, 1, 0, 0x80, 4], "flor.exp"), Some("exp"));
        assert_eq!(id(&[0xff, 0xfb, 0x80, 4], "flor.exp"), Some("exp"));
        assert_eq!(id(&[0xff, 0xfb, 0x80, 4], "tema.mp3"), Some("mp3"));
        assert_eq!(id(b"%PDF-1.5", "logo.ai"), Some("ai"));
        assert_eq!(id(b"PK\x03\x04 content/riffData.cdr", "logo.cdr"), Some("cdr"));
        assert!(formato_cerrado("Flor.JEF+").is_some() && formato_cerrado("flor.jef").is_none());
    }

    #[test]
    fn textos() {
        assert_eq!(id("año;ñandú".as_bytes(), "d.csv"), Some("csv"));
        assert_eq!(id(b"a\xf1o", "notas"), Some("txt"));
        assert_eq!(id(b"<?xml version='1.0'?><svg/>", "d"), Some("svg"));
    }
}

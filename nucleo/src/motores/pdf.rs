//! PDFium: PDF a imagen y a texto.
use super::imagen;
use crate::{Contexto, Error, Formato, Motor, Result, Trabajo};
use pdfium_render::prelude::*;
use std::{
    fs::{self, File},
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock, PoisonError},
};

const DLL: &str = "pdfium/bin/pdfium.dll";
const DANADO: &str = "El PDF está dañado o incompleto y no se puede abrir.";
const CON_CLAVE: &str = "Este PDF tiene contraseña. Quítala antes de convertirlo.";
const ESCANEADO: &str = "Este PDF es una imagen escaneada y no contiene texto que copiar.";
const PPP: f32 = 300.0;
const LADO_MAXIMO: f32 = 10_000.0;
/// Una plancha de DTF de 55 × 150 cm a 300 ppp tiene unos 115 millones de píxeles.
const PIXELES_MAXIMOS_DTF: f32 = 250e6;

pub struct Pdf;

impl Motor for Pdf {
    fn convierte(&self, de: &Formato, a: &Formato) -> bool {
        de.id == "pdf" && matches!(a.id, "png" | "jpg" | "webp" | "tiff" | "bmp" | "dtf" | "txt")
    }

    fn convertir(&self, t: &Trabajo, ctx: &Contexto) -> Result<()> {
        let documento = abrir(t.origen, ctx)?;
        if t.a.id == "txt" { a_texto(&documento, t, ctx) } else { a_imagenes(&documento, t, ctx) }
    }
}

/// PDFium solo puede cargarse una vez por programa: todo el que lo use debe pedirlo aquí.
pub(super) fn pdfium(ctx: &Contexto) -> Result<&'static Pdfium> {
    static PDFIUM: OnceLock<Pdfium> = OnceLock::new();
    static CARGA: Mutex<()> = Mutex::new(());
    let _turno = CARGA.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(p) = PDFIUM.get() {
        return Ok(p);
    }
    let nuevo = match Pdfium::bind_to_library(ctx.programa(DLL)?) {
        Ok(b) => Pdfium::new(b),
        Err(PdfiumError::PdfiumLibraryBindingsAlreadyInitialized) => Pdfium::default(),
        Err(e) => return Err(Error::motor("No se pudo iniciar el lector de PDF. Vuelve a instalar el programa.", e.to_string())),
    };
    Ok(PDFIUM.get_or_init(|| nuevo))
}

fn abrir(ruta: &Path, ctx: &Contexto) -> Result<PdfDocument<'static>> {
    // PDFium guarda el motivo del último error en un sitio común: se abre de uno en uno.
    static APERTURA: Mutex<()> = Mutex::new(());
    let pdfium = pdfium(ctx)?;
    // PDFium "arregla" archivos cortados y entregaría páginas incompletas sin avisar.
    let mut f = File::open(ruta)?;
    let largo = f.metadata()?.len();
    f.seek(SeekFrom::Start(largo.saturating_sub(4096)))?;
    let mut cola = Vec::new();
    f.read_to_end(&mut cola)?;
    let entero = cola.windows(5).any(|w| w == b"%%EOF");

    let _turno = APERTURA.lock().unwrap_or_else(PoisonError::into_inner);
    match pdfium.load_pdf_from_file(ruta, None) {
        Ok(d) if entero => Ok(d),
        Ok(_) => Err(Error::motor(DANADO, "falta la marca de final %%EOF")),
        Err(e @ PdfiumError::PdfiumLibraryInternalError(PdfiumInternalError::PasswordError | PdfiumInternalError::SecurityError)) => {
            Err(Error::motor(CON_CLAVE, e.to_string()))
        }
        Err(e) => Err(Error::motor(DANADO, e.to_string())),
    }
}

/// Ancho y alto en puntos de cada página; sirve para comprobar los PDF recién creados.
pub(super) fn medidas(ruta: &Path, ctx: &Contexto) -> Result<Vec<(f32, f32)>> {
    let documento = abrir(ruta, ctx)?;
    documento.pages().iter().map(|p| Ok((p.width().value, p.height().value))).collect()
}

fn danado(e: PdfiumError) -> Error {
    Error::motor(DANADO, e.to_string())
}

fn paginas(documento: &PdfDocument) -> Result<i32> {
    match documento.pages().len() {
        n if n > 0 => Ok(n),
        _ => Err(Error::motor(DANADO, "el PDF no tiene páginas")),
    }
}

fn a_imagenes(documento: &PdfDocument, t: &Trabajo, ctx: &Contexto) -> Result<()> {
    let total = paginas(documento)?;
    let a = t.a.id;
    for i in 0..total {
        ctx.comprobar_cancelacion()?;
        let pagina = documento.pages().get(i).map_err(danado)?;
        let (w, h) = (pagina.width().value, pagina.height().value);
        // En DTF el tamaño impreso es sagrado: antes que encoger el diseño, se rechaza.
        let dtf = a == "dtf";
        let escala = if dtf { PPP / 72.0 } else { (PPP / 72.0).min(LADO_MAXIMO / w.max(h)) };
        if dtf && w * h * escala * escala > PIXELES_MAXIMOS_DTF {
            return Err(Error::motor("La página es demasiado grande para prepararla a 300 ppp. Divídela en partes.", format!("{w} x {h} puntos")));
        }
        let (ancho, alto) = (((w * escala).round() as i32).max(1), ((h * escala).round() as i32).max(1));
        let ajustes = PdfRenderConfig::new()
            .set_fixed_size(ancho, alto)
            // Un fondo blanco se imprimiría como un rectángulo de tinta sobre la tela.
            .set_clear_color(if dtf { PdfColor::new(255, 255, 255, 0) } else { PdfColor::WHITE })
            .render_form_data(true)
            .render_annotations(true);
        let mapa = pagina.render_with_config(&ajustes).map_err(danado)?;
        // PPM o PAM: píxeles tal cual, sin codificar, para que magick haga el formato final.
        let (ancho, alto) = (mapa.width(), mapa.height());
        let pixeles = mapa.as_rgba_bytes();
        let (cruda, datos) = if dtf {
            let mut pam = format!("P7\nWIDTH {ancho}\nHEIGHT {alto}\nDEPTH 4\nMAXVAL 255\nTUPLTYPE RGB_ALPHA\nENDHDR\n").into_bytes();
            pam.extend_from_slice(&pixeles);
            ("pam:pagina.pam", pam)
        } else {
            let mut ppm = format!("P6\n{ancho} {alto}\n255\n").into_bytes();
            for p in pixeles.as_chunks::<4>().0 {
                ppm.extend_from_slice(&p[..3]);
            }
            ("ppm:pagina.ppm", ppm)
        };
        fs::write(t.auxiliar.join(&cruda[4..]), datos)?;

        let nombre = format!("pagina.{a}");
        let densidad = format!("{:.2}", escala * 72.0);
        let entrada = [cruda, "-units", "PixelsPerInch", "-density", &densidad];
        imagen::codificar(ctx, t.auxiliar, &entrada, a, &nombre)?;
        let prefijo = if dtf { "png" } else { a };
        imagen::comprobar(ctx, t.auxiliar, cruda, &format!("{prefijo}:{nombre}"), a != "jpg")?;
        fs::rename(t.auxiliar.join(&nombre), nombre_pagina(t.salida, i + 1, total, a))?;
        (ctx.progreso)(Some((i + 1) as f32 / total as f32));
    }
    Ok(())
}

/// Un solo archivo sin número; varios, con ceros delante para que se ordenen bien.
fn nombre_pagina(dir: &Path, i: i32, total: i32, ext: &str) -> PathBuf {
    if total == 1 { dir.join(format!("resultado.{ext}")) } else { dir.join(format!("resultado-{i:05}.{ext}")) }
}

fn a_texto(documento: &PdfDocument, t: &Trabajo, ctx: &Contexto) -> Result<()> {
    let total = paginas(documento)?;
    let mut textos = Vec::new();
    for i in 0..total {
        ctx.comprobar_cancelacion()?;
        let pagina = documento.pages().get(i).map_err(danado)?;
        let texto = pagina.text().map_err(danado)?.all().replace("\r\n", "\n").replace(['\r', '\0'], "\n");
        let texto = texto.trim_end();
        if !texto.trim().is_empty() {
            textos.push(texto.replace('\n', "\r\n"));
        }
        (ctx.progreso)(Some((i + 1) as f32 / total as f32));
    }
    if textos.is_empty() {
        return Err(Error::motor(ESCANEADO, ""));
    }
    let todo = textos.join("\r\n\r\n") + "\r\n";
    fs::write(t.archivo_salida(), &todo)?;
    if fs::read(t.archivo_salida())? != todo.as_bytes() {
        return Err(Error::ResultadoInvalido("el texto guardado no coincide".into()));
    }
    Ok(())
}

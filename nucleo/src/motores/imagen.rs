//! ImageMagick: imágenes entre sí e imagen a PDF.
//!
//! Primero se prepara una referencia (`ref.miff`) con todos los ajustes ya aplicados; el resultado
//! solo la codifica. Así la comprobación final compara exactamente lo que se quiso guardar.
//! magick interpreta `[ ] % :` en las rutas, por eso trabaja dentro de `auxiliar` con nombres propios.
use crate::{Contexto, Error, Familia, Formato, Motor, Result, Trabajo, proceso};
use std::{
    fs,
    path::Path,
    process::Command,
};

const MAGICK: &str = "imagemagick/magick.exe";
const DANADA: &str = "La imagen está dañada o incompleta y no se puede abrir.";
const NO_CREADA: &str = "No se pudo crear la imagen en ese formato.";
/// Marca la capa de los PSD propios: al leerlos se usa esa capa, que es exacta.
const CAPA: &str = "convertidor";
const SALIDAS: &[&str] = &[
    "png", "jpg", "webp", "tiff", "bmp", "gif", "ico", "avif", "jxl", "psd", "tga", "jp2", "qoi", "pdf", "dtf",
];
const SIN_PERDIDA: &[&str] = &["png", "dtf", "tiff", "webp", "bmp", "qoi", "tga", "jxl", "jp2", "psd"];
const CON_PERFIL: &[&str] = &["png", "jpg", "webp", "tiff", "avif", "jxl", "psd"];
const CON_CMYK: &[&str] = &["jpg", "tiff", "psd", "pdf"];

pub struct Imagen;

impl Motor for Imagen {
    fn convierte(&self, de: &Formato, a: &Formato) -> bool {
        (de.familia == Familia::Imagen || de.id == "svg") && de.id != a.id && SALIDAS.contains(&a.id)
    }

    fn convertir(&self, t: &Trabajo, ctx: &Contexto) -> Result<()> {
        (ctx.progreso)(None);
        t.copia_segura()?;
        let m = Magick { ctx, dir: t.auxiliar };
        let entrada = format!("entrada.{}", t.de.id);
        if t.de.id == "jpg" && t.a.id == "pdf" && jpg_a_pdf(&m, t, &entrada)? {
            return Ok(());
        }
        let origen = preparar(&m, t, &entrada)?;
        let refs = m.identificar("miff:ref.miff", false)?;
        if t.a.id == "pdf" {
            crear_pdf(&m, t, &origen, &refs)
        } else {
            crear_imagen(&m, t, &refs)
        }
    }
}

pub(super) struct Magick<'a> {
    pub(super) ctx: &'a Contexto,
    pub(super) dir: &'a Path,
}

pub(super) struct Cuadro {
    ancho: u32,
    alto: u32,
    bits: u32,
    espacio: String,
    perfiles: String,
    alfa: bool,
    etiqueta: String,
    pub(super) dpi: (f64, f64),
}

impl Magick<'_> {
    fn correr<S: AsRef<std::ffi::OsStr>>(&self, args: &[S]) -> Result<proceso::Salida> {
        let mut cmd = Command::new(self.ctx.programa(MAGICK)?);
        cmd.current_dir(self.dir).args(args);
        proceso::ejecutar(&mut cmd, self.ctx)
    }

    /// Ejecuta leyendo un archivo de la persona: un aviso de archivo cortado también es un fallo.
    fn leer<S: AsRef<std::ffi::OsStr>>(&self, args: &[S]) -> Result<proceso::Salida> {
        let s = self.correr(args)?;
        if !matches!(s.codigo, Some(0 | 1)) || danado(&s.stderr) {
            return Err(Error::motor(DANADA, s.stderr));
        }
        Ok(s)
    }

    pub(super) fn escribir<S: AsRef<std::ffi::OsStr>>(&self, args: &[S], creado: &str) -> Result<()> {
        let s = self.correr(args)?;
        let hay = fs::metadata(self.dir.join(creado)).is_ok_and(|m| m.len() > 0);
        if !hay || !matches!(s.codigo, Some(0 | 1)) || s.stderr.contains("@ error/") {
            return Err(Error::motor(NO_CREADA, s.stderr));
        }
        Ok(())
    }

    fn identificar(&self, spec: &str, ping: bool) -> Result<Vec<Cuadro>> {
        const FORMATO: &str = "%w|%h|%z|%[colorspace]|%[profiles]|%A|%x|%y|%U|%[label]\n";
        let mut args = vec!["identify"];
        if ping {
            args.push("-ping");
        }
        args.extend(["-format", FORMATO, spec]);
        let s = self.leer(&args)?;
        let v: Vec<Cuadro> = s.stdout.lines().filter_map(cuadro).collect();
        if v.is_empty() {
            return Err(Error::motor(DANADA, s.stderr));
        }
        Ok(v)
    }

    /// Píxeles distintos entre dos imágenes: ninguno, o el resultado no vale.
    fn exigir_iguales(&self, referencia: &str, resultado: &str) -> Result<()> {
        if self.iguales(referencia, resultado)? {
            Ok(())
        } else {
            Err(Error::ResultadoInvalido(format!("{resultado} no coincide con {referencia}")))
        }
    }

    fn iguales(&self, a: &str, b: &str) -> Result<bool> {
        // compare sale con 1 si hay diferencias; la cuenta llega por stderr como "N (proporción)".
        let s = self.correr(&["compare", "-metric", "AE", a, b, "null:"])?;
        let cuenta = s.stderr.split_whitespace().next().and_then(|x| x.parse::<f64>().ok());
        match (s.codigo, cuenta) {
            (Some(0 | 1), Some(n)) => Ok(n == 0.0),
            _ => Err(Error::ResultadoInvalido(format!("no se pudo comparar {a} con {b}: {}", s.stderr))),
        }
    }
}

fn cuadro(linea: &str) -> Option<Cuadro> {
    let mut p = linea.splitn(10, '|');
    let ancho = p.next()?.parse().ok()?;
    let alto = p.next()?.parse().ok()?;
    let bits = p.next()?.parse().ok()?;
    let espacio = p.next()?.to_owned();
    let perfiles = p.next()?.to_owned();
    let alfa = !matches!(p.next()?, "Undefined" | "False" | "Off");
    let (x, y): (f64, f64) = (p.next()?.parse().unwrap_or(0.0), p.next()?.parse().unwrap_or(0.0));
    // Sin unidad declarada, el número solo es una proporción.
    let dpi = match p.next()? {
        "PixelsPerInch" => (x, y),
        "PixelsPerCentimeter" => (x * 2.54, y * 2.54),
        _ => (0.0, 0.0),
    };
    Some(Cuadro { ancho, alto, bits, espacio, perfiles, alfa, etiqueta: p.next()?.to_owned(), dpi })
}

/// magick a veces termina "bien" con un archivo cortado y solo lo dice en un aviso.
/// Los avisos sobre metadatos raros no cuentan.
fn danado(stderr: &str) -> bool {
    stderr.lines().any(|l| {
        let l = l.to_lowercase();
        ["@ error/", "@ fatal/", "premature end", "unexpected end", "truncat", "insufficient image data", "not enough", "read exception"]
            .iter()
            .any(|x| l.contains(x))
            || (l.contains("corrupt") && !l.contains("extraneous"))
    })
}

/// Crea `ref.miff` a partir del original y devuelve los datos del original.
pub(super) fn preparar(m: &Magick, t: &Trabajo, entrada: &str) -> Result<Vec<Cuadro>> {
    let de = t.de.id;
    let a = t.a.id;
    let codificador = match de {
        "jpg" => "jpeg",
        "svg" => "rsvg",
        otro => otro,
    };
    let base = format!("{codificador}:{entrada}");
    // magick no avisa si a un PSD le falta el final.
    if de == "psd" && !psd_completo(&fs::read(m.dir.join(entrada))?) {
        return Err(Error::motor(DANADA, "PSD más corto de lo que declara su cabecera"));
    }
    // La etiqueta de las capas de un PSD solo se lee sin -ping.
    let mut origen = m.identificar(&base, de != "psd")?;

    let mut args: Vec<String> = Vec::new();
    let mut ppp_dtf = 300.0;
    let mut spec = base.clone();
    match de {
        "psd" => {
            let capa = usize::from(origen.get(1).is_some_and(|c| c.etiqueta == CAPA));
            spec = format!("{base}[{capa}]");
            origen = vec![origen.swap_remove(capa)];
        }
        "ico" => {
            let i = (0..origen.len()).max_by_key(|&i| (origen[i].ancho * origen[i].alto, origen[i].bits)).unwrap_or(0);
            spec = format!("{base}[{i}]");
            origen = vec![origen.swap_remove(i)];
        }
        "dng" | "cr2" | "nef" | "arw" => {
            args.extend(["-define", "dng:use-camera-wb=true"].map(String::from));
            spec = format!("{base}[0]");
            origen.truncate(1);
        }
        "svg" => {
            // Los dibujos pequeños se rasterizan a unos 2000 px en su lado largo; para estampar,
            // al menos a 300 ppp y 3000 px. La resolución se guarda, así que se imprime a su medida real.
            let largo = f64::from(origen[0].ancho.max(origen[0].alto).max(1));
            let densidad = if a == "dtf" {
                (96.0 * 3000.0 / largo).max(300.0).min(96.0 * 14_000.0 / largo)
            } else {
                (96.0 * 2000.0 / largo).max(96.0)
            };
            ppp_dtf = densidad.ceil();
            args.extend(["-background".into(), "none".into(), "-density".into(), ppp_dtf.to_string()]);
        }
        "xcf" => args.extend(["-background", "none"].map(String::from)),
        _ => {}
    }
    args.push(spec);
    let mut op = |v: &[&str]| args.extend(v.iter().map(|s| s.to_string()));

    match de {
        "gif" | "webp" => op(&["-coalesce"]),
        "xcf" => {
            op(&["-flatten"]);
            origen.truncate(1);
        }
        _ => {}
    }
    // Al deshacer el fondo blanco de un PSD ajeno pueden salir valores fuera de rango.
    if de == "psd" {
        op(&["-clamp"]);
    }
    op(&["-auto-orient", "+repage"]);
    if a == "dtf" {
        op(&["-units", "PixelsPerInch", "-density", &ppp_dtf.to_string()]);
    }

    let c = &origen[0];
    let cmyk = c.espacio == "CMYK";
    let con_icc = c.perfiles.split(',').any(|p| p == "icc" || p == "icm");
    // Para estampar todo va en RGB con el perfil sRGB puesto.
    let convertir_color = if a == "dtf" { false } else if cmyk { !CON_CMYK.contains(&a) } else { con_icc && !CON_PERFIL.contains(&a) };
    if a == "dtf" {
        fs::copy(m.ctx.programa("imagemagick/sRGB.icc")?, m.dir.join("srgb.icc"))?;
        // Sin perfil propio se pasa primero a RGB; con perfil, la conversión la hace -profile.
        if !con_icc {
            op(&["-colorspace", "sRGB", "-type", if c.alfa { "TrueColorAlpha" } else { "TrueColor" }]);
        }
        op(&["-profile", "srgb.icc"]);
    }
    if convertir_color {
        if con_icc {
            fs::copy(m.ctx.programa("imagemagick/sRGB.icc")?, m.dir.join("srgb.icc"))?;
            op(&["-profile", "srgb.icc"]);
        } else {
            op(&["-colorspace", "sRGB"]);
        }
    }
    if a == "jpg" {
        op(&["-background", "white", "-alpha", "remove", "-alpha", "off"]);
    }
    let maximo = match a {
        "webp" | "bmp" | "qoi" | "tga" | "gif" | "ico" | "jpg" | "dtf" => 8,
        "tiff" => 64,
        _ => 16,
    };
    if c.bits > maximo {
        // HDR: lo que se sale del rango no cabe en estos formatos.
        op(&["-clamp", "-depth", &maximo.to_string()]);
    }
    if a == "ico" {
        op(&["-resize", "256x256>"]);
    }

    if origen.len() > 1 && matches!(a, "gif" | "webp") {
        let ancho = origen.iter().map(|c| c.ancho).max().unwrap_or(1);
        let alto = origen.iter().map(|c| c.alto).max().unwrap_or(1);
        // Las páginas de un TIFF pueden medir distinto y no traen duración.
        if de == "tiff" {
            if origen.iter().any(|c| (c.ancho, c.alto) != (ancho, alto)) {
                op(&["-background", "none", "-extent", &format!("{ancho}x{alto}"), "+repage"]);
            }
            op(&["-set", "delay", "100"]);
        }
        // Los cuadros ya están completos: cada uno reemplaza al anterior.
        op(&["-set", "dispose", "Background"]);
    }
    // RSVG entrega valores con decimales que ningún formato guarda; sin redondearlos en la
    // referencia, la comprobación píxel a píxel falla en los bordes suavizados.
    if de == "svg" {
        op(&["-define", "quantum:format=unsigned"]);
    }
    op(&["miff:ref.miff"]);
    let s = m.leer(&args)?;
    if !m.dir.join("ref.miff").is_file() {
        return Err(Error::motor(DANADA, s.stderr));
    }
    Ok(origen)
}

fn opciones(a: &str) -> &'static [&'static str] {
    match a {
        "jpg" => &["-quality", "95", "-sampling-factor", "4:4:4"],
        // Por debajo de 100, libwebp retoca píxeles aunque se pida sin pérdida.
        "webp" => &["-quality", "100", "-define", "webp:lossless=true", "-define", "webp:exact=true"],
        "tiff" => &["-compress", "Zip"],
        "avif" => &["-quality", "85", "-define", "heic:chroma=444"],
        // Sin fijarlo, magick hereda la calidad del JPG de origen y deja de ser sin pérdida.
        "jxl" | "jp2" => &["-quality", "100"],
        _ => &[],
    }
}

/// Nombre del codificador de magick. DTF es un PNG de 8 bits con transparencia.
fn prefijo(a: &str) -> &str {
    if a == "dtf" { "png32" } else { a }
}

/// Codifica `entrada` (ya preparada, dentro de `dir`) como `salida`, con las opciones del formato.
pub(super) fn codificar(ctx: &Contexto, dir: &Path, entrada: &[&str], a: &str, salida: &str) -> Result<()> {
    let destino = format!("{}:{salida}", prefijo(a));
    let mut args = entrada.to_vec();
    args.extend(opciones(a));
    args.push(&destino);
    Magick { ctx, dir }.escribir(&args, salida)
}

/// Comprueba que `resultado` tenga las mismas medidas que `referencia` y, si se pide, los mismos píxeles.
pub(super) fn comprobar(ctx: &Contexto, dir: &Path, referencia: &str, resultado: &str, exacto: bool) -> Result<()> {
    let m = Magick { ctx, dir };
    let medidas = |spec: &str| m.identificar(spec, true).map(|v| (v[0].ancho, v[0].alto));
    let (r, s) = (medidas(referencia)?, medidas(resultado)?);
    if r != s {
        return Err(Error::ResultadoInvalido(format!("{resultado} mide {s:?} y debía medir {r:?}")));
    }
    if exacto { m.exigir_iguales(referencia, resultado) } else { Ok(()) }
}

fn crear_imagen(m: &Magick, t: &Trabajo, refs: &[Cuadro]) -> Result<()> {
    let a = t.a.id;
    let n = refs.len();
    if n > 1 && matches!(a, "gif" | "webp" | "tiff") {
        let nombre = format!("resultado.{a}");
        codificar(m.ctx, m.dir, &["miff:ref.miff"], a, &nombre)?;
        comprobar_animacion(m, a, &nombre, refs)?;
        return mover(m, t, &[nombre]);
    }
    let mut nombres = Vec::with_capacity(n);
    for (i, c) in refs.iter().enumerate() {
        m.ctx.comprobar_cancelacion()?;
        let ext = t.a.extension();
        let nombre = if n == 1 { format!("resultado.{ext}") } else { format!("resultado-{i:05}.{ext}") };
        let referencia = if n == 1 { "miff:ref.miff".to_string() } else { format!("miff:ref.miff[{i}]") };
        let destino = format!("{}:{nombre}", prefijo(a));
        let mut resultado = destino.clone();
        if a == "psd" {
            escribir_psd(m, c, &referencia, &nombre)?;
            resultado = format!("{destino}[1]");
        } else {
            codificar(m.ctx, m.dir, &[&referencia], a, &nombre)?;
        }
        comprobar(m.ctx, m.dir, &referencia, &resultado, SIN_PERDIDA.contains(&a))?;
        nombres.push(nombre);
        (m.ctx.progreso)(Some((i + 1) as f32 / n as f32));
    }
    mover(m, t, &nombres)
}

/// Una vista compuesta sobre blanco, como la espera Photoshop, y una capa con los píxeles exactos.
fn escribir_psd(m: &Magick, c: &Cuadro, referencia: &str, nombre: &str) -> Result<()> {
    let mut args: Vec<&str> = if c.alfa && c.espacio != "CMYK" {
        vec![
            "(", referencia, "-background", "white", "-alpha", "remove", ")",
            "(", referencia, "-alpha", "extract", ")",
            "-compose", "CopyOpacity", "-composite",
        ]
    } else {
        vec![referencia]
    };
    args.extend(["(", referencia, "-set", "label", CAPA, ")"]);
    // Sin fijar el tipo, las imágenes de pocos colores salen como paleta o mapa de bits y el PSD falla.
    let tipo = match (c.espacio.as_str(), c.alfa) {
        ("CMYK", _) => None,
        ("Gray", false) => Some("Grayscale"),
        ("Gray", true) => Some("GrayscaleAlpha"),
        (_, false) => Some("TrueColor"),
        (_, true) => Some("TrueColorAlpha"),
    };
    if let Some(tipo) = tipo {
        args.extend(["-type", tipo]);
    }
    let destino = format!("psd:{nombre}");
    args.push(&destino);
    m.escribir(&args, nombre)
}

/// GIF, WebP y TIFF con varios cuadros en un solo archivo.
fn comprobar_animacion(m: &Magick, a: &str, nombre: &str, refs: &[Cuadro]) -> Result<()> {
    let spec = if a == "tiff" {
        format!("tiff:{nombre}")
    } else {
        m.escribir(&[&format!("{a}:{nombre}"), "-coalesce", "miff:vuelta.miff"], "vuelta.miff")?;
        "miff:vuelta.miff".to_string()
    };
    let salida = m.identificar(&spec, true)?;
    // WebP une los cuadros idénticos seguidos (sumando su duración); los demás no quitan ninguno.
    if salida.len() > refs.len() || (salida.len() != refs.len() && a != "webp") {
        return Err(Error::ResultadoInvalido(format!("{} cuadros en vez de {}", salida.len(), refs.len())));
    }
    let mut i = 0;
    for (j, s) in salida.iter().enumerate() {
        m.ctx.comprobar_cancelacion()?;
        let fuera = || Error::ResultadoInvalido(format!("el cuadro {j} no corresponde"));
        let r = refs.get(i).ok_or_else(fuera)?;
        if (r.ancho, r.alto) != (s.ancho, s.alto) {
            return Err(fuera());
        }
        let hecho = format!("{spec}[{j}]");
        if a != "gif" {
            m.exigir_iguales(&format!("miff:ref.miff[{i}]"), &hecho)?;
        }
        i += 1;
        while salida.len() < refs.len() && i < refs.len() && m.iguales(&format!("miff:ref.miff[{i}]"), &hecho)? {
            i += 1;
        }
        (m.ctx.progreso)(Some((j + 1) as f32 / salida.len() as f32));
    }
    if i != refs.len() {
        return Err(Error::ResultadoInvalido("faltan cuadros".into()));
    }
    Ok(())
}

fn mover(m: &Magick, t: &Trabajo, nombres: &[String]) -> Result<()> {
    for n in nombres {
        fs::rename(m.dir.join(n), t.salida.join(n))?;
    }
    Ok(())
}

/// Resolución creíble para calcular el tamaño de la página.
pub(super) fn dpi_valido(d: f64) -> f64 {
    if (30.0..=2400.0).contains(&d) { d } else { 96.0 }
}

/// Puntos de PDF que ocupan `px`. Un PDF no admite páginas de más de 14400 puntos.
fn pagina(ancho: u32, alto: u32, dpi: (f64, f64)) -> (f64, f64) {
    let w = f64::from(ancho) * 72.0 / dpi_valido(dpi.0);
    let h = f64::from(alto) * 72.0 / dpi_valido(dpi.1);
    let k = (14400.0 / w.max(h)).min(1.0);
    (w * k, h * k)
}

fn crear_pdf(m: &Magick, t: &Trabajo, origen: &[Cuadro], refs: &[Cuadro]) -> Result<()> {
    let largo = refs.iter().map(|c| c.ancho.max(c.alto)).max().unwrap_or(1);
    let d = dpi_valido(origen[0].dpi.0).max(f64::from(largo) * 72.0 / 14400.0);
    let densidad = format!("{d:.4}");
    let args = ["miff:ref.miff", "-units", "PixelsPerInch", "-density", &densidad, "-compress", "Zip", "pdf:resultado.pdf"];
    m.escribir(&args, "resultado.pdf")?;
    comprobar_pdf(m, &m.dir.join("resultado.pdf"), refs.len(), None)?;
    fs::rename(m.dir.join("resultado.pdf"), t.archivo_salida())?;
    Ok(())
}

fn comprobar_pdf(m: &Magick, ruta: &Path, paginas: usize, medida: Option<(f64, f64)>) -> Result<()> {
    let p = super::pdf::medidas(ruta, m.ctx)?;
    let bien = p.len() == paginas
        && medida.is_none_or(|(w, h)| (f64::from(p[0].0) - w).abs() < 1.0 && (f64::from(p[0].1) - h).abs() < 1.0);
    if bien { Ok(()) } else { Err(Error::ResultadoInvalido(format!("PDF con páginas {p:?}"))) }
}

/// Mete los bytes del JPG tal cual en un PDF, sin recomprimir. `false` si es un JPG que PDF no admite.
fn jpg_a_pdf(m: &Magick, t: &Trabajo, entrada: &str) -> Result<bool> {
    let datos = fs::read(m.dir.join(entrada))?;
    let Some(j) = leer_jpeg(&datos) else { return Ok(false) };
    m.leer(&[&format!("jpeg:{entrada}"), "null:"])?;

    let girada = j.orientacion >= 5;
    let (ancho, alto) = if girada { (j.alto, j.ancho) } else { (j.ancho, j.alto) };
    let dpi = if girada { (j.dpi.1, j.dpi.0) } else { j.dpi };
    let (w, h) = pagina(ancho, alto, dpi);
    // Coloca la imagen en la página según la orientación EXIF, sin tocar sus píxeles.
    let [a, b, c, d, e, f] = match j.orientacion {
        2 => [-w, 0.0, 0.0, h, w, 0.0],
        3 => [-w, 0.0, 0.0, -h, w, h],
        4 => [w, 0.0, 0.0, -h, 0.0, h],
        5 => [0.0, -h, -w, 0.0, w, h],
        6 => [0.0, -h, w, 0.0, 0.0, h],
        7 => [0.0, h, w, 0.0, 0.0, 0.0],
        8 => [0.0, h, -w, 0.0, w, 0.0],
        _ => [w, 0.0, 0.0, h, 0.0, 0.0],
    };
    let dibujo = format!("q {a:.4} {b:.4} {c:.4} {d:.4} {e:.4} {f:.4} cm /Im0 Do Q");
    let dispositivo = match j.componentes {
        1 => "/DeviceGray",
        3 => "/DeviceRGB",
        _ => "/DeviceCMYK",
    };
    let color = match &j.icc {
        Some(_) => "[/ICCBased 6 0 R]",
        None => dispositivo,
    };
    // Adobe guarda el CMYK invertido.
    let invertido = if j.componentes == 4 && j.adobe { " /Decode [1 0 1 0 1 0 1 0]" } else { "" };

    let mut objetos: Vec<(String, Option<&[u8]>)> = vec![
        ("/Type /Catalog /Pages 2 0 R".into(), None),
        ("/Type /Pages /Kids [3 0 R] /Count 1".into(), None),
        (
            format!("/Type /Page /Parent 2 0 R /MediaBox [0 0 {w:.4} {h:.4}] /Resources << /XObject << /Im0 4 0 R >> >> /Contents 5 0 R"),
            None,
        ),
        (
            format!(
                "/Type /XObject /Subtype /Image /Width {} /Height {} /BitsPerComponent 8 /ColorSpace {color}{invertido} /Filter /DCTDecode",
                j.ancho, j.alto
            ),
            Some(&datos),
        ),
        (String::new(), Some(dibujo.as_bytes())),
    ];
    if let Some(icc) = &j.icc {
        objetos.push((format!("/N {} /Alternate {dispositivo}", j.componentes), Some(icc)));
    }
    let salida = m.dir.join("resultado.pdf");
    fs::write(&salida, montar_pdf(&objetos))?;
    comprobar_pdf(m, &salida, 1, Some((w, h)))?;
    fs::rename(&salida, t.archivo_salida())?;
    Ok(true)
}

/// Escribe objetos (diccionario y, si lo tiene, contenido) con su tabla de referencias.
fn montar_pdf(objetos: &[(String, Option<&[u8]>)]) -> Vec<u8> {
    let mut v = b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut posiciones = Vec::new();
    for (i, (dic, flujo)) in objetos.iter().enumerate() {
        posiciones.push(v.len());
        v.extend(format!("{} 0 obj\n<< {dic}", i + 1).bytes());
        match flujo {
            Some(f) => {
                v.extend(format!(" /Length {} >>\nstream\n", f.len()).bytes());
                v.extend_from_slice(f);
                v.extend_from_slice(b"\nendstream\nendobj\n");
            }
            None => v.extend_from_slice(b" >>\nendobj\n"),
        }
    }
    let xref = v.len();
    let n = objetos.len() + 1;
    v.extend(format!("xref\n0 {n}\n0000000000 65535 f \n").bytes());
    for p in posiciones {
        v.extend(format!("{p:010} 00000 n \n").bytes());
    }
    v.extend(format!("trailer\n<< /Size {n} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").bytes());
    v
}

struct Jpeg {
    ancho: u32,
    alto: u32,
    componentes: u8,
    adobe: bool,
    orientacion: u16,
    dpi: (f64, f64),
    icc: Option<Vec<u8>>,
}

fn be16(d: &[u8], i: usize) -> Option<u16> {
    Some(u16::from_be_bytes(d.get(i..i + 2)?.try_into().ok()?))
}

/// Lee las cabeceras hasta los datos comprimidos. `None` si PDF no puede mostrar ese JPG.
fn leer_jpeg(d: &[u8]) -> Option<Jpeg> {
    if !d.starts_with(&[0xFF, 0xD8]) {
        return None;
    }
    let mut j = Jpeg { ancho: 0, alto: 0, componentes: 0, adobe: false, orientacion: 1, dpi: (0.0, 0.0), icc: None };
    let mut trozos: Vec<(u8, &[u8])> = Vec::new();
    let mut exif_dpi = (0.0, 0.0);
    let mut i = 2;
    loop {
        while *d.get(i)? != 0xFF {
            i += 1;
        }
        while *d.get(i)? == 0xFF {
            i += 1;
        }
        let marca = d[i];
        i += 1;
        if marca == 0xDA {
            break;
        }
        if matches!(marca, 0x01 | 0xD0..=0xD9) {
            continue;
        }
        let largo = usize::from(be16(d, i)?);
        let s = d.get(i + 2..i + largo)?;
        i += largo;
        match marca {
            // Base, extendido y progresivo de 8 bits. El resto (sin pérdida, aritmético) no.
            0xC0..=0xC2 => {
                if *s.first()? != 8 {
                    return None;
                }
                j.alto = be16(s, 1)?.into();
                j.ancho = be16(s, 3)?.into();
                j.componentes = *s.get(5)?;
            }
            0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF => return None,
            0xE0 if s.starts_with(b"JFIF\0") => {
                let k = match s.get(7) {
                    Some(1) => 1.0,
                    Some(2) => 2.54,
                    _ => 0.0,
                };
                j.dpi = (f64::from(be16(s, 8)?) * k, f64::from(be16(s, 10)?) * k);
            }
            0xE1 if s.starts_with(b"Exif\0\0") => {
                if let Some((o, r)) = leer_exif(&s[6..]) {
                    j.orientacion = o;
                    exif_dpi = r;
                }
            }
            0xE2 if s.starts_with(b"ICC_PROFILE\0") && s.len() > 14 => trozos.push((s[12], &s[14..])),
            0xEE if s.starts_with(b"Adobe") => j.adobe = true,
            _ => {}
        }
    }
    if j.ancho == 0 || j.alto == 0 || !matches!(j.componentes, 1 | 3 | 4) {
        return None;
    }
    if j.dpi.0 <= 1.0 {
        j.dpi = exif_dpi;
    }
    if !trozos.is_empty() {
        trozos.sort_by_key(|t| t.0);
        j.icc = Some(trozos.iter().flat_map(|t| t.1.iter().copied()).collect());
    }
    Some(j)
}

/// Orientación y resolución de la primera tabla EXIF.
fn leer_exif(t: &[u8]) -> Option<(u16, (f64, f64))> {
    let chico = match t.get(..2)? {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let u16_en = |i: usize| {
        let b: [u8; 2] = t.get(i..i.checked_add(2)?)?.try_into().ok()?;
        Some(if chico { u16::from_le_bytes(b) } else { u16::from_be_bytes(b) })
    };
    let u32_en = |i: usize| {
        let b: [u8; 4] = t.get(i..i.checked_add(4)?)?.try_into().ok()?;
        Some((if chico { u32::from_le_bytes(b) } else { u32::from_be_bytes(b) }) as usize)
    };
    let racional = |i: usize| {
        let donde = u32_en(i)?;
        let divisor = u32_en(donde.checked_add(4)?)?;
        (divisor != 0).then(|| u32_en(donde).map(|n| n as f64 / divisor as f64))?
    };
    let ifd = u32_en(4)?;
    let (mut orientacion, mut x, mut y, mut unidad) = (1, 0.0, 0.0, 2);
    for n in 0..usize::from(u16_en(ifd)?) {
        let e = ifd + 2 + n * 12;
        match u16_en(e)? {
            0x0112 => orientacion = u16_en(e + 8)?,
            0x011A => x = racional(e + 8).unwrap_or(0.0),
            0x011B => y = racional(e + 8).unwrap_or(0.0),
            0x0128 => unidad = u16_en(e + 8)?,
            _ => {}
        }
    }
    let k = if unidad == 3 { 2.54 } else { 1.0 };
    Some((if (1..=8).contains(&orientacion) { orientacion } else { 1 }, (x * k, y * k)))
}

/// ¿Está entera la vista compuesta, que va al final del PSD?
fn psd_completo(d: &[u8]) -> bool {
    fn medir(d: &[u8]) -> Option<bool> {
        let n = |i: usize, b: usize| {
            d.get(i..i.checked_add(b)?).map(|s| s.iter().fold(0usize, |a, &x| (a << 8) | usize::from(x)))
        };
        if d.get(..4)? != b"8BPS" {
            return Some(false);
        }
        let grande = n(4, 2)? == 2;
        let (canales, alto, ancho, bits) = (n(12, 2)?, n(14, 4)?, n(18, 4)?, n(22, 2)?);
        let mut i = 26;
        for ancho_largo in [4, 4, if grande { 8 } else { 4 }] {
            i = n(i, ancho_largo)?.checked_add(i + ancho_largo)?;
        }
        let compresion = n(i, 2)?;
        i += 2;
        let resto = d.len().checked_sub(i)?;
        Some(match compresion {
            0 => resto >= canales * alto * (ancho * bits).div_ceil(8),
            1 => {
                let b = if grande { 4 } else { 2 };
                let filas = canales * alto;
                let mut total = filas * b;
                for k in 0..filas {
                    total += n(i + k * b, b)?;
                }
                resto >= total
            }
            _ => true,
        })
    }
    medir(d).unwrap_or(false)
}

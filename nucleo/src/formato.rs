//! Tabla de formatos. Sumar un formato empieza aquí.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Familia {
    Imagen,
    Vectorial,
    Bordado,
    Audio,
    Video,
    Documento,
    Hoja,
    Presentacion,
    Comprimido,
}

#[derive(Debug, PartialEq, Eq, Hash)]
pub struct Formato {
    /// Identificador, y extensión con que se guarda salvo que `extension` diga otra.
    pub id: &'static str,
    pub nombre: &'static str,
    /// Para qué sirve, en palabras de cualquier persona.
    pub descripcion: &'static str,
    pub familia: Familia,
    /// Otras extensiones con las que aparece.
    pub alias: &'static [&'static str],
    /// Guardar en este formato siempre descarta algo de calidad.
    pub con_perdida: bool,
}

impl Formato {
    /// DTF es una técnica de impresión, no un formato: su archivo es un PNG preparado.
    pub fn extension(&self) -> &'static str {
        if self.id == "dtf" { "png" } else { self.id }
    }
}

/// Formatos que guardan contornos para una cortadora, sin relleno.
pub fn es_de_corte(f: &Formato) -> bool {
    matches!(f.id, "dxf" | "plt")
}

/// ¿Hay que preguntar la medida, los colores y el fondo? Una imagen no dice cuánto medirá en tela.
pub fn pide_medida(de: &Formato, a: &Formato) -> bool {
    match a.familia {
        Familia::Bordado => de.familia != Familia::Bordado,
        // Los dibujos ya traen su medida real; Illustrator llega convertido en imagen.
        _ => es_de_corte(a) && (de.familia != Familia::Vectorial || de.id == "ai"),
    }
}

/// Formatos cerrados, sin motor libre que los abra, y cómo sacar el diseño de ellos.
pub fn formato_cerrado(nombre: &str) -> Option<&'static str> {
    const DE: &[(&str, &str)] = &[
        (".jef+", "JEF+ solo se abre con los programas de Janome. Ábrelo allí y guárdalo como JEF."),
        (".jan", "JAN solo se abre con Janome Digitizer. Ábrelo allí y guárdalo como JEF."),
        (".emb", "EMB solo se abre con Wilcom o Hatch. Ábrelo allí y guárdalo como DST o PES."),
        (".art", "ART solo se abre con el programa de bordado de BERNINA. Ábrelo allí y guárdalo como EXP."),
        (".ofm", "OFM solo se abre con el programa de Melco. Ábrelo allí y guárdalo como EXP o DST."),
        (".pxf", "PXF solo se abre con Tajima Pulse. Ábrelo allí y guárdalo como DST."),
    ];
    let n = nombre.to_lowercase();
    DE.iter().find(|(e, _)| n.ends_with(e)).map(|(_, m)| *m)
}

const fn f(
    id: &'static str,
    nombre: &'static str,
    descripcion: &'static str,
    familia: Familia,
    alias: &'static [&'static str],
    con_perdida: bool,
) -> Formato {
    Formato { id, nombre, descripcion, familia, alias, con_perdida }
}

use Familia::*;

pub static FORMATOS: &[Formato] = &[
    f("png", "PNG", "Imagen sin pérdida, admite transparencia", Imagen, &[], false),
    f("jpg", "JPG", "Fotos que pesan poco y se abren en todas partes", Imagen, &["jpeg", "jpe", "jfif"], true),
    f("webp", "WebP", "Imagen para páginas web, sin pérdida", Imagen, &[], false),
    f("tiff", "TIFF", "Imagen para imprenta y escáner", Imagen, &["tif"], false),
    f("bmp", "BMP", "Imagen clásica de Windows", Imagen, &["dib"], false),
    f("gif", "GIF", "Animaciones cortas, hasta 256 colores", Imagen, &[], true),
    f("ico", "ICO", "Icono de Windows, hasta 256 × 256", Imagen, &[], false),
    f("avif", "AVIF", "Fotos modernas que pesan muy poco", Imagen, &[], true),
    f("jxl", "JPEG XL", "Imagen moderna sin pérdida", Imagen, &[], false),
    f("psd", "PSD", "Photoshop, en una sola capa", Imagen, &[], false),
    f("tga", "TGA", "Texturas de videojuegos", Imagen, &[], false),
    f("jp2", "JPEG 2000", "Imagen para archivo y medicina, sin pérdida", Imagen, &["j2k"], false),
    f("qoi", "QOI", "Imagen sin pérdida, muy rápida", Imagen, &[], false),
    f("dtf", "PNG para DTF", "Imagen para estampar en tela, a 300 ppp y con transparencia", Imagen, &[], false),
    f("heic", "HEIC", "Fotos de iPhone", Imagen, &["heif"], true),
    f("dng", "DNG", "Foto RAW", Imagen, &[], false),
    f("cr2", "CR2", "Foto RAW de Canon", Imagen, &[], false),
    f("nef", "NEF", "Foto RAW de Nikon", Imagen, &[], false),
    f("arw", "ARW", "Foto RAW de Sony", Imagen, &[], false),
    f("xcf", "XCF", "Proyecto de GIMP", Imagen, &[], false),
    f("svg", "SVG", "Dibujo vectorial: se agranda sin perder calidad", Vectorial, &["svgz"], false),
    f("eps", "EPS", "Dibujo vectorial que piden muchas imprentas", Vectorial, &[], false),
    f("emf", "EMF", "Dibujo vectorial de Windows y Office", Vectorial, &[], false),
    f("wmf", "WMF", "Dibujo vectorial antiguo de Windows", Vectorial, &[], false),
    f("odg", "ODG", "Dibujo de LibreOffice", Vectorial, &[], false),
    f("ai", "AI", "Diseño de Adobe Illustrator", Vectorial, &[], false),
    f("cdr", "CDR", "Diseño de CorelDRAW", Vectorial, &[], false),
    f("cmx", "CMX", "Diseño de Corel para compartir", Vectorial, &[], false),
    f("dxf", "DXF", "Contornos para cortar vinil textil, y planos de AutoCAD", Vectorial, &[], false),
    f("plt", "PLT (HPGL)", "Contornos para plotters de corte de vinil", Vectorial, &["hpgl"], false),
    f("vsdx", "Visio (VSDX)", "Diagrama de Visio", Vectorial, &[], false),
    f("vsd", "Visio antiguo (VSD)", "Diagrama de Visio 2003 a 2010", Vectorial, &[], false),
    f("pub", "Publisher (PUB)", "Publicación de Microsoft Publisher", Vectorial, &[], false),
    f("cgm", "CGM", "Dibujo técnico", Vectorial, &[], false),
    f("wpg", "WPG", "Dibujo de WordPerfect", Vectorial, &[], false),
    f("fh", "FreeHand (FH)", "Diseño de FreeHand", Vectorial, &["fh5", "fh7", "fh8", "fh9", "fh10", "fh11"], false),
    f("pes", "PES", "Bordado para máquinas Brother, Babylock y Bernina", Bordado, &[], false),
    f("dst", "DST", "Bordado Tajima, el que acepta casi cualquier máquina", Bordado, &[], false),
    f("jef", "JEF", "Bordado para máquinas Janome y Elna", Bordado, &[], false),
    f("exp", "EXP", "Bordado para máquinas Melco y Bernina", Bordado, &[], false),
    f("vp3", "VP3", "Bordado para máquinas Pfaff y Husqvarna Viking", Bordado, &[], false),
    f("xxx", "XXX", "Bordado para máquinas Singer", Bordado, &[], false),
    f("sew", "SEW", "Bordado para máquinas Janome antiguas", Bordado, &[], false),
    f("pec", "PEC", "Bordado Brother básico", Bordado, &[], false),
    f("u01", "U01", "Bordado para máquinas Barudan", Bordado, &["u00", "u02"], false),
    f("tbf", "TBF", "Bordado Tajima con colores de hilo", Bordado, &[], false),
    f("qcc", "QCC", "Diseño para acolchado (QuiltEZ)", Bordado, &[], false),
    f("hus", "HUS", "Bordado de Husqvarna Viking", Bordado, &[], false),
    f("shv", "SHV", "Bordado de Husqvarna Viking", Bordado, &[], false),
    f("jpx", "JPX", "Bordado Janome", Bordado, &[], false),
    f("phb", "PHB", "Bordado Brother", Bordado, &[], false),
    f("phc", "PHC", "Bordado Brother", Bordado, &[], false),
    f("pmv", "PMV", "Puntada Brother", Bordado, &[], false),
    f("pcs", "PCS", "Bordado Pfaff", Bordado, &[], false),
    f("pcd", "PCD", "Bordado Pfaff", Bordado, &[], false),
    f("pcq", "PCQ", "Bordado Pfaff", Bordado, &[], false),
    f("pcm", "PCM", "Bordado Pfaff", Bordado, &[], false),
    f("ksm", "KSM", "Bordado Pfaff", Bordado, &[], false),
    f("spx", "SPX", "Bordado Pfaff", Bordado, &[], false),
    f("max", "MAX", "Bordado Pfaff", Bordado, &[], false),
    f("emd", "EMD", "Bordado Elna", Bordado, &[], false),
    f("dsb", "DSB", "Bordado Barudan", Bordado, &[], false),
    f("dsz", "DSZ", "Bordado ZSK", Bordado, &[], false),
    f("z00", "Z00", "Bordado ZSK", Bordado, &["z01", "z02"], false),
    f("dat", "DAT", "Bordado Sunstar o Barudan", Bordado, &[], false),
    f("tap", "TAP", "Bordado Happy", Bordado, &[], false),
    f("100", "100", "Bordado Toyota", Bordado, &[], false),
    f("10o", "10O", "Bordado Toyota", Bordado, &[], false),
    f("bro", "BRO", "Bordado Bits & Volts", Bordado, &[], false),
    f("e00", "E00", "Bordado Eltac", Bordado, &["e01", "e02"], false),
    f("f00", "F00", "Bordado Fortron", Bordado, &["f01", "f02"], false),
    f("gt", "GT", "Bordado Gold Thread", Bordado, &[], false),
    f("inb", "INB", "Bordado Inbro", Bordado, &[], false),
    f("mit", "MIT", "Bordado Mitsubishi", Bordado, &[], false),
    f("new", "NEW", "Bordado Ameco", Bordado, &[], false),
    f("stc", "STC", "Bordado Gunold", Bordado, &[], false),
    f("stx", "STX", "Bordado Data Stitch", Bordado, &[], false),
    f("zhs", "ZHS", "Bordado Zeng Hsing", Bordado, &[], false),
    f("iqp", "IQP", "Diseño para acolchado (Intelliquilter)", Bordado, &[], false),
    f("mp3", "MP3", "Música que suena en cualquier aparato", Audio, &[], true),
    f("wav", "WAV", "Audio sin comprimir", Audio, &["wave"], false),
    f("flac", "FLAC", "Audio sin pérdida que pesa menos que WAV", Audio, &[], false),
    f("m4a", "M4A (AAC)", "Audio para iPhone y iTunes", Audio, &["aac", "m4b"], true),
    f("ogg", "OGG", "Audio libre (Vorbis)", Audio, &["oga"], true),
    f("opus", "Opus", "Voz y música con muy poco peso", Audio, &[], true),
    f("wma", "WMA", "Audio de Windows Media", Audio, &[], true),
    f("aiff", "AIFF", "Audio sin comprimir de Apple", Audio, &["aif"], false),
    f("mp4", "MP4", "Video que se ve en cualquier aparato", Video, &["m4v"], true),
    f("mkv", "MKV", "Video con varios audios y subtítulos", Video, &[], true),
    f("webm", "WebM", "Video para páginas web", Video, &[], true),
    f("mov", "MOV", "Video de Apple", Video, &["qt"], true),
    f("avi", "AVI", "Video para equipos antiguos", Video, &[], true),
    f("wmv", "WMV", "Video de Windows Media", Video, &["asf"], true),
    f("mpg", "MPG", "Video MPEG-2, como el de los DVD", Video, &["mpeg", "vob"], true),
    f("flv", "FLV", "Video de Flash", Video, &[], true),
    f("pdf", "PDF", "Documento listo para enviar o imprimir", Documento, &[], false),
    f("docx", "Word (DOCX)", "Documento editable de Word", Documento, &[], false),
    f("doc", "Word antiguo (DOC)", "Word 97 a 2003", Documento, &[], false),
    f("odt", "ODT", "Documento de LibreOffice", Documento, &[], false),
    f("rtf", "RTF", "Texto con formato para cualquier editor", Documento, &[], false),
    f("txt", "Texto (TXT)", "Solo el texto, sin formato ni imágenes", Documento, &["log"], false),
    f("html", "HTML", "Página web", Documento, &["htm"], false),
    f("md", "Markdown", "Texto con marcas simples", Documento, &["markdown"], false),
    f("epub", "EPUB", "Libro electrónico", Documento, &[], false),
    f("tex", "LaTeX", "Documento científico", Documento, &["latex"], false),
    f("xlsx", "Excel (XLSX)", "Hoja de cálculo de Excel", Hoja, &[], false),
    f("xls", "Excel antiguo (XLS)", "Excel 97 a 2003", Hoja, &[], false),
    f("ods", "ODS", "Hoja de cálculo de LibreOffice", Hoja, &[], false),
    f("csv", "CSV", "Solo los datos, separados por comas", Hoja, &["tsv"], false),
    f("pptx", "PowerPoint (PPTX)", "Presentación de PowerPoint", Presentacion, &[], false),
    f("ppt", "PowerPoint antiguo (PPT)", "PowerPoint 97 a 2003", Presentacion, &[], false),
    f("odp", "ODP", "Presentación de LibreOffice", Presentacion, &[], false),
    f("zip", "ZIP", "Comprimido que abre cualquier equipo", Comprimido, &[], false),
    f("7z", "7Z", "Comprimido que pesa menos", Comprimido, &[], false),
    f("tar", "TAR", "Paquete sin comprimir de Linux", Comprimido, &[], false),
    f("tar.gz", "TAR.GZ", "Paquete comprimido de Linux", Comprimido, &["tgz"], false),
    f("tar.xz", "TAR.XZ", "Paquete de Linux que pesa menos", Comprimido, &["txz"], false),
    f("rar", "RAR", "Comprimido de WinRAR", Comprimido, &[], false),
];

pub fn por_id(id: &str) -> Option<&'static Formato> {
    FORMATOS.iter().find(|x| x.id == id)
}

/// Busca por el final del nombre, para reconocer extensiones dobles como `tar.gz`.
pub fn por_nombre(nombre: &str) -> Option<&'static Formato> {
    let n = nombre.to_lowercase();
    let termina = |e: &str| n.strip_suffix(e).is_some_and(|r| r.ends_with('.') && r.len() > 1);
    FORMATOS
        .iter()
        .filter_map(|x| {
            std::iter::once(&x.id).chain(x.alias).filter(|e| termina(e)).map(|e| e.len()).max().map(|l| (l, x))
        })
        .max_by_key(|(l, _)| *l)
        .map(|(_, x)| x)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn los_identificadores_y_alias_no_se_repiten() {
        let mut v: Vec<_> = FORMATOS.iter().flat_map(|x| std::iter::once(x.id).chain(x.alias.iter().copied())).collect();
        let total = v.len();
        v.sort();
        v.dedup();
        assert_eq!(v.len(), total);
    }

    #[test]
    fn reconoce_extension_doble_mayusculas_y_alias() {
        assert_eq!(por_nombre("copia.TAR.GZ").unwrap().id, "tar.gz");
        assert_eq!(por_nombre("Foto.JPEG").unwrap().id, "jpg");
        assert!(por_nombre("sin_extension").is_none());
        assert!(por_nombre(".png").is_none());
    }
}

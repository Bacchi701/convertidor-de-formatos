//! Tabla de formatos. Sumar un formato empieza aquí.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Familia {
    Imagen,
    Audio,
    Video,
    Documento,
    Hoja,
    Presentacion,
    Comprimido,
}

#[derive(Debug, PartialEq, Eq, Hash)]
pub struct Formato {
    /// Identificador y extensión con que se guarda.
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
    f("svg", "SVG", "Dibujo vectorial", Imagen, &["svgz"], false),
    f("heic", "HEIC", "Fotos de iPhone", Imagen, &["heif"], true),
    f("dng", "DNG", "Foto RAW", Imagen, &[], false),
    f("cr2", "CR2", "Foto RAW de Canon", Imagen, &[], false),
    f("nef", "NEF", "Foto RAW de Nikon", Imagen, &[], false),
    f("arw", "ARW", "Foto RAW de Sony", Imagen, &[], false),
    f("xcf", "XCF", "Proyecto de GIMP", Imagen, &[], false),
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

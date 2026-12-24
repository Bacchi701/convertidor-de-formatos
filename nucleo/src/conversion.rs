//! Elige la ruta, convierte en una carpeta temporal y solo entrega resultados completos.
use crate::{
    Contexto, Error, Formato, Motor, Result, Trabajo, detectar,
    formato::{FORMATOS, Familia, es_de_corte, por_id},
    motores,
};
use std::{fs, io, path::{Path, PathBuf}};

#[derive(Debug, Clone, PartialEq)]
pub struct Resultado {
    /// Archivo creado, o carpeta si la conversión dio varios archivos.
    pub ruta: PathBuf,
    pub archivos: usize,
}

pub struct Conversor {
    motores: Vec<Box<dyn Motor>>,
}

impl Default for Conversor {
    fn default() -> Self {
        Self::con_motores(motores::todos())
    }
}

impl Conversor {
    pub fn con_motores(motores: Vec<Box<dyn Motor>>) -> Self {
        Self { motores }
    }

    fn directo(&self, de: &Formato, a: &Formato) -> Option<&dyn Motor> {
        self.motores.iter().find(|m| m.convierte(de, a)).map(|m| &**m)
    }

    /// Pasos necesarios, con sus motores. Si no hay camino directo, los documentos pasan por DOCX o PDF.
    fn ruta(&self, de: &'static Formato, a: &'static Formato) -> Option<Vec<(&dyn Motor, &'static Formato)>> {
        if de.id == a.id {
            return None;
        }
        if let Some(m) = self.directo(de, a) {
            return Some(vec![(m, a)]);
        }
        let intermedios: &[&[&str]] = match de.familia {
            Familia::Documento if de.id == "pdf" && a.familia == Familia::Bordado => &[&["png"]],
            Familia::Vectorial if a.familia == Familia::Bordado => &[&["svg"], &["pdf", "png"]],
            // Un bordado son puntadas, no contornos que cortar.
            Familia::Bordado if es_de_corte(a) => &[],
            Familia::Imagen if a.familia == Familia::Vectorial => &[&["svg"]],
            Familia::Documento if de.id == "pdf" && a.familia == Familia::Vectorial => &[&["png"], &["png", "svg"]],
            Familia::Documento if a.familia == Familia::Imagen => &[&["pdf"], &["docx", "pdf"], &["png"]],
            Familia::Documento => &[&["docx"]],
            Familia::Vectorial | Familia::Bordado if matches!(a.familia, Familia::Imagen | Familia::Vectorial) || a.id == "pdf" => {
                &[&["svg"], &["pdf"], &["pdf", "png"], &["pdf", "png", "svg"]]
            }
            Familia::Hoja | Familia::Presentacion if a.familia == Familia::Imagen || a.id == "txt" => &[&["pdf"]],
            _ => &[],
        };
        intermedios.iter().find_map(|medio| {
            let mut actual = de;
            let mut pasos = Vec::new();
            for siguiente in medio.iter().filter_map(|i| por_id(i)).chain([a]) {
                pasos.push((self.directo(actual, siguiente)?, siguiente));
                actual = siguiente;
            }
            Some(pasos)
        })
    }

    pub fn destinos(&self, de: &'static Formato) -> Vec<&'static Formato> {
        FORMATOS.iter().filter(|a| self.ruta(de, a).is_some()).collect()
    }

    /// Lo que la persona debe saber antes de convertir. Vacío si no se pierde nada.
    pub fn avisos(&self, de: &'static Formato, a: &'static Formato) -> Vec<&'static str> {
        let mut v = Vec::new();
        match (de.id, a.id) {
            (_, "gif") => v.push("GIF solo guarda 256 colores, así que la imagen puede perder detalle."),
            (_, "ico") => v.push("Los iconos miden como máximo 256 × 256. Las imágenes más grandes se reducen."),
            ("pdf", _) if a.familia == Familia::Documento && a.id != "txt" => {
                v.push("El texto quedará editable, pero el diseño puede cambiar.")
            }
            (_, "txt") => v.push("Solo se guarda el texto, sin imágenes ni formato."),
            (_, "csv") => v.push("Se guardan los datos, sin colores, fórmulas ni gráficos."),
            _ if a.con_perdida && a.familia == Familia::Video => {
                v.push("Si el video ya es compatible se copia sin tocar su calidad. Si no, se vuelve a comprimir con calidad alta.")
            }
            _ if a.con_perdida => v.push("Este formato siempre pierde un poco de calidad. Se usará calidad alta."),
            _ => {}
        }
        if a.id == "jpg" && de.familia == Familia::Imagen {
            v.push("JPG no guarda transparencia: esas zonas quedarán blancas.");
        }
        if de.familia == Familia::Imagen {
            // Las fotos RAW, TIFF y PSD son las que suelen traer 16 bits por color.
            if ["tiff", "psd", "dng", "cr2", "nef", "arw", "xcf"].contains(&de.id) && ["webp", "bmp", "qoi", "tga"].contains(&a.id) {
                v.push("Si tu imagen tiene 16 bits por color, se guardará con 8.");
            }
            if ["tiff", "psd", "jp2"].contains(&a.id) {
                v.push("No se conservan los datos de la cámara, como la fecha o el lugar de la foto.");
            }
        }
        if de.familia == Familia::Vectorial && a.familia == Familia::Imagen {
            v.push("El dibujo pasa a ser una imagen de tamaño fijo.");
        }
        if a.familia == Familia::Vectorial && (matches!(de.familia, Familia::Imagen | Familia::Documento) || de.id == "ai") {
            v.push("El dibujo se crea siguiendo los colores. Sale bien con logos y dibujos planos, y mal con fotos, sombras o letras muy pequeñas.");
        }
        if es_de_corte(a) {
            v.push("Solo guarda los contornos para cortar, sin relleno. Cada color queda aparte.");
        }
        if de.familia == Familia::Vectorial && a.id == "pdf" && de.id != "ai" {
            v.push("El PDF lleva fondo blanco. Si necesitas transparencia, elige PNG para DTF o SVG.");
        }
        if de.familia == Familia::Bordado && a.familia != Familia::Bordado {
            v.push("Es una vista del diseño para mostrar o imprimir. No sirve para bordar.");
        }
        if a.familia == Familia::Bordado {
            v.push(if de.familia == Familia::Bordado {
                "Las puntadas se conservan. Haz una prueba en tu máquina antes de bordar la prenda final."
            } else {
                "Las puntadas se crean solas. Sale bien con logos y dibujos de colores planos, y mal con fotos, sombras o letras pequeñas. Prueba primero en un retazo."
            });
            if ["dst", "exp", "u01"].contains(&a.id) {
                v.push("Este formato no guarda los colores de los hilos. Anótalos antes.");
            } else if ["dst", "exp", "u01"].contains(&de.id) {
                v.push("El original no trae los colores de los hilos, así que tendrás que elegirlos en la máquina.");
            } else if ["jef", "sew", "pec"].contains(&a.id) {
                v.push("Usa la paleta de hilos de la marca: los colores pueden cambiar un poco.");
            }
        }
        if a.id == "dtf" {
            v.push(if de.familia == Familia::Imagen {
                "Se imprime a 300 ppp: una imagen de 3000 píxeles de ancho mide 25 cm. El fondo no se quita solo."
            } else {
                "Sale a la medida real del diseño y con fondo transparente. Si el diseño trae un fondo, no se quita."
            });
        }
        if a.familia == Familia::Imagen && matches!(de.familia, Familia::Documento | Familia::Hoja | Familia::Presentacion) {
            v.push("Cada página se guarda como una imagen con calidad de impresión (300 ppp).");
        }
        if de.con_perdida && !a.con_perdida && de.familia == a.familia {
            v.push("No se pierde nada más, pero tampoco se recupera la calidad que el original ya perdió.");
        }
        v
    }

    /// Imagen de cómo quedaría bordado `origen`, dentro de `carpeta`.
    pub fn vista_previa_bordado(&self, origen: &Path, a: &'static Formato, carpeta: &Path, ctx: &Contexto) -> Result<PathBuf> {
        let png = por_id("png").expect("PNG está en la tabla");
        let hecho = self.convertir(origen, a, carpeta, ctx)?;
        // Un PDF de varias páginas da un bordado por página: se muestra el primero.
        let bordado = if hecho.archivos > 1 { listar(&hecho.ruta)?.swap_remove(0) } else { hecho.ruta };
        Ok(self.convertir(&bordado, png, carpeta, ctx)?.ruta)
    }

    /// Convierte `origen` y guarda el resultado en `carpeta`. Nunca toca el original ni pisa otros archivos.
    pub fn convertir(&self, origen: &Path, a: &'static Formato, carpeta: &Path, ctx: &Contexto) -> Result<Resultado> {
        let de = detectar(origen)?;
        let pasos = self.ruta(de, a).ok_or(Error::SinConversion(de.nombre, a.nombre))?;
        fs::create_dir_all(carpeta)?;
        // En la misma unidad que el destino: así el paso final es un cambio de nombre, no una copia.
        // Se borra sola al salir, también si hay un error.
        let temporal = tempfile::Builder::new().prefix(".convertidor-").tempdir_in(carpeta)?;

        let mut entradas = vec![origen.to_path_buf()];
        let mut formato = de;
        for (i, (motor, siguiente)) in pasos.into_iter().enumerate() {
            // Un paso puede dar varios archivos (las páginas de un dibujo): todos siguen adelante.
            let mut creados = Vec::new();
            for (j, entrada) in entradas.iter().enumerate() {
                ctx.comprobar_cancelacion()?;
                let salida = temporal.path().join(format!("s{i}-{j}"));
                let auxiliar = temporal.path().join(format!("x{i}-{j}"));
                fs::create_dir(&salida)?;
                fs::create_dir(&auxiliar)?;
                motor.convertir(&Trabajo { origen: entrada, de: formato, a: siguiente, salida: &salida, auxiliar: &auxiliar }, ctx)?;
                creados.extend(listar(&salida)?);
                // Libera ya los intermedios, que pueden pesar mucho.
                let _ = fs::remove_dir_all(&auxiliar);
            }
            entradas = creados;
            formato = siguiente;
        }
        ctx.comprobar_cancelacion()?;
        entregar(&entradas, origen, de, a, carpeta)
    }
}

/// Archivos producidos, en orden. Ninguno, o alguno vacío, es un fallo del motor.
fn listar(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut v = fs::read_dir(dir)?.map(|e| e.map(|e| e.path())).collect::<io::Result<Vec<_>>>()?;
    v.sort();
    if v.is_empty() {
        return Err(Error::ResultadoInvalido("el motor no creó ningún archivo".into()));
    }
    for p in &v {
        let m = fs::metadata(p)?;
        if !m.is_file() || m.len() == 0 {
            return Err(Error::ResultadoInvalido(format!("resultado vacío: {}", p.display())));
        }
    }
    Ok(v)
}

fn entregar(archivos: &[PathBuf], origen: &Path, de: &Formato, a: &Formato, carpeta: &Path) -> Result<Resultado> {
    let base = nombre_base(origen, de);
    if let [unico] = archivos {
        let ruta = mover_sin_pisar(unico, carpeta, &base, &format!(".{}", a.extension()))?;
        return Ok(Resultado { ruta, archivos: 1 });
    }
    let ancho = archivos.len().to_string().len();
    let juntos = archivos[0].parent().expect("está en salida").with_file_name("juntos");
    fs::create_dir(&juntos)?;
    for (i, p) in archivos.iter().enumerate() {
        fs::rename(p, juntos.join(format!("{base} - {:0ancho$}.{}", i + 1, a.extension())))?;
    }
    let ruta = mover_sin_pisar(&juntos, carpeta, &format!("{base} ({})", a.id.to_uppercase()), "")?;
    Ok(Resultado { ruta, archivos: archivos.len() })
}

/// Nombre sin la extensión, solo si esa extensión corresponde a un formato conocido.
fn nombre_base(origen: &Path, de: &Formato) -> String {
    let n = origen.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let min = n.to_lowercase();
    let ext = std::iter::once(&de.id).chain(de.alias).filter(|e| min.ends_with(&format!(".{e}"))).max_by_key(|e| e.len());
    let base = match ext {
        Some(e) => n[..n.len() - e.len() - 1].to_owned(),
        None => origen.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default(),
    };
    if base.is_empty() { "convertido".into() } else { base }
}

/// `foto.png`, `foto (2).png`, `foto (3).png`... `rename` en Windows reemplaza archivos,
/// por eso primero se reserva el nombre con una operación que falla si ya existe.
fn mover_sin_pisar(desde: &Path, carpeta: &Path, base: &str, ext: &str) -> Result<PathBuf> {
    let es_dir = desde.is_dir();
    for n in 1u32.. {
        let sufijo = if n == 1 { String::new() } else { format!(" ({n})") };
        let destino = carpeta.join(format!("{base}{sufijo}{ext}"));
        let reserva = if es_dir {
            fs::create_dir(&destino)
        } else {
            fs::OpenOptions::new().write(true).create_new(true).open(&destino).map(drop)
        };
        match reserva {
            Ok(()) => {
                if es_dir {
                    fs::remove_dir(&destino)?;
                }
                if let Err(e) = fs::rename(desde, &destino) {
                    if !es_dir {
                        let _ = fs::remove_file(&destino);
                    }
                    return Err(e.into());
                }
                return Ok(destino);
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            // Windows responde "acceso denegado" si ya hay una carpeta con ese nombre.
            Err(_) if destino.exists() => continue,
            Err(e) => return Err(e.into()),
        }
    }
    unreachable!()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, atomic::AtomicBool};

    /// Escribe `n` archivos, o falla después de haber escrito.
    struct Falso { n: usize, falla: bool }
    impl Motor for Falso {
        fn convierte(&self, de: &Formato, a: &Formato) -> bool {
            matches!((de.id, a.id), ("txt", "docx") | ("docx", "pdf") | ("pdf", "png"))
        }
        fn convertir(&self, t: &Trabajo, _: &Contexto) -> Result<()> {
            // Varias páginas solo al final de la cadena, como un PDF.
            let n = if self.n > 1 && t.de.id != "pdf" { 1 } else { self.n };
            for i in 0..n {
                fs::write(t.salida.join(format!("{i}")), "datos")?;
            }
            if self.falla { Err(Error::motor("falló", "")) } else { Ok(()) }
        }
    }

    fn ctx(cancelado: bool) -> Contexto {
        Contexto { bordado: Default::default(), motores: "".into(), cancelar: Arc::new(AtomicBool::new(cancelado)), progreso: Box::new(|_| {}) }
    }
    fn preparar(n: usize, falla: bool) -> (Conversor, tempfile::TempDir, PathBuf) {
        let d = tempfile::tempdir().unwrap();
        let o = d.path().join("mi nota.v2.txt");
        fs::write(&o, "original").unwrap();
        (Conversor::con_motores(vec![Box::new(Falso { n, falla })]), d, o)
    }
    fn nombres(d: &Path) -> Vec<String> {
        let mut v: Vec<_> = fs::read_dir(d).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        v.sort();
        v
    }

    #[test]
    fn no_pisa_archivos_y_conserva_el_original() {
        let (c, d, o) = preparar(1, false);
        fs::write(d.path().join("mi nota.v2.docx"), "ajeno").unwrap();
        let r = c.convertir(&o, por_id("docx").unwrap(), d.path(), &ctx(false)).unwrap();
        assert_eq!(r.ruta.file_name().unwrap(), "mi nota.v2 (2).docx");
        assert_eq!(fs::read_to_string(d.path().join("mi nota.v2.docx")).unwrap(), "ajeno");
        assert_eq!(fs::read_to_string(&o).unwrap(), "original");
        assert_eq!(nombres(d.path()).len(), 3);
    }

    #[test]
    fn varios_resultados_van_a_una_carpeta_por_ruta_encadenada() {
        let (c, d, o) = preparar(2, false);
        let r = c.convertir(&o, por_id("png").unwrap(), d.path(), &ctx(false)).unwrap();
        assert_eq!(r.archivos, 2);
        assert_eq!(nombres(&r.ruta), ["mi nota.v2 - 1.png", "mi nota.v2 - 2.png"]);
        let otra = c.convertir(&o, por_id("png").unwrap(), d.path(), &ctx(false)).unwrap();
        assert_eq!(otra.ruta.file_name().unwrap(), "mi nota.v2 (PNG) (2)");
    }

    #[test]
    fn varias_paginas_intermedias_llegan_todas() {
        /// svg con dos páginas; cada una da un png con su propio contenido.
        struct Paginas;
        impl Motor for Paginas {
            fn convierte(&self, de: &Formato, a: &Formato) -> bool {
                matches!((de.id, a.id), ("dxf", "svg") | ("svg", "png"))
            }
            fn convertir(&self, t: &Trabajo, _: &Contexto) -> Result<()> {
                if t.a.id == "svg" {
                    fs::write(t.salida.join("1.svg"), "una")?;
                    fs::write(t.salida.join("2.svg"), "dos")?;
                } else {
                    fs::copy(t.origen, t.archivo_salida())?;
                }
                Ok(())
            }
        }
        let d = tempfile::tempdir().unwrap();
        let o = d.path().join("plano.dxf");
        fs::write(&o, "0\nSECTION").unwrap();
        let r = Conversor::con_motores(vec![Box::new(Paginas)]).convertir(&o, por_id("png").unwrap(), d.path(), &ctx(false)).unwrap();
        assert_eq!(nombres(&r.ruta), ["plano - 1.png", "plano - 2.png"]);
        assert_eq!(fs::read_to_string(r.ruta.join("plano - 2.png")).unwrap(), "dos");
    }

    #[test]
    fn si_falla_o_se_cancela_no_deja_rastro() {
        let (c, d, o) = preparar(1, true);
        assert!(c.convertir(&o, por_id("docx").unwrap(), d.path(), &ctx(false)).is_err());
        let (c2, ..) = preparar(1, false);
        assert!(matches!(c2.convertir(&o, por_id("docx").unwrap(), d.path(), &ctx(true)), Err(Error::Cancelado)));
        assert_eq!(nombres(d.path()), ["mi nota.v2.txt"]);
    }

    #[test]
    fn un_motor_que_no_produce_nada_es_error() {
        let (c, d, o) = preparar(0, false);
        assert!(matches!(c.convertir(&o, por_id("docx").unwrap(), d.path(), &ctx(false)), Err(Error::ResultadoInvalido(_))));
    }
}

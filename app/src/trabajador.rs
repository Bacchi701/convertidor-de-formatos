//! Todo lo lento ocurre aquí, en otro hilo: revisar archivos y convertirlos.
use crate::{
    bordado::{Imagen, Pedido, TELA},
    estado::{Detectado, Id, Opcion, Situacion, Tarea},
};
use image::{RgbaImage, imageops};
use nucleo::{Contexto, Conversor, Error, detectar, formato::es_de_corte};
use std::{
    fs,
    panic::{AssertUnwindSafe, catch_unwind},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc::{Receiver, Sender, channel},
    },
    thread,
};

pub enum Orden {
    Revisar(Vec<PathBuf>),
    Convertir(Vec<Tarea>, Arc<AtomicBool>),
    Previsualizar(Pedido, Arc<AtomicBool>),
}

pub enum Evento {
    Archivo(Detectado),
    /// Terminó una tanda de revisión, con lo que haya que contarle a la persona.
    Revisado(Vec<String>),
    Progreso(Id, Option<f32>),
    Termino(Id, Situacion),
    FinTanda,
    PreviaProgreso(u64, Option<f32>),
    /// Siempre llega, también si se canceló.
    Previa(u64, Result<Imagen, String>),
}

/// Pide que la ventana se vuelva a dibujar.
pub type Repintar = Arc<dyn Fn() + Send + Sync>;

#[derive(Clone)]
struct Emisor {
    tx: Sender<Evento>,
    repintar: Repintar,
}

impl Emisor {
    fn enviar(&self, e: Evento) {
        // Si la ventana ya se cerró no hay a quién avisar.
        let _ = self.tx.send(e);
        (self.repintar)();
    }
}

pub struct Trabajador {
    ordenes: Sender<Orden>,
    eventos: Receiver<Evento>,
    cancelar: Arc<AtomicBool>,
    cancelar_previa: Arc<AtomicBool>,
}

impl Trabajador {
    pub fn nuevo(conversor: Arc<Conversor>, motores: PathBuf, repintar: Repintar) -> Self {
        let (ordenes, rx) = channel();
        let (tx, eventos) = channel();
        let emisor = Emisor { tx, repintar };
        thread::spawn(move || {
            for orden in rx {
                match orden {
                    Orden::Revisar(rutas) => revisar(&conversor, rutas, &emisor),
                    Orden::Convertir(tareas, cancelar) => convertir(&conversor, &motores, tareas, cancelar, &emisor),
                    Orden::Previsualizar(pedido, cancelar) => previsualizar(&conversor, &motores, pedido, cancelar, &emisor),
                }
            }
        });
        Self { ordenes, eventos, cancelar: Arc::default(), cancelar_previa: Arc::default() }
    }

    pub fn revisar(&self, rutas: Vec<PathBuf>) {
        let _ = self.ordenes.send(Orden::Revisar(rutas));
    }

    pub fn convertir(&mut self, tareas: Vec<Tarea>) {
        self.cancelar = Arc::new(AtomicBool::new(false));
        let _ = self.ordenes.send(Orden::Convertir(tareas, Arc::clone(&self.cancelar)));
    }

    pub fn cancelar(&self) {
        self.cancelar.store(true, Ordering::Relaxed);
    }

    /// Detiene la vista previa anterior, si la había, y pide otra.
    pub fn previsualizar(&mut self, pedido: Pedido) {
        self.cancelar_previa();
        self.cancelar_previa = Arc::new(AtomicBool::new(false));
        let _ = self.ordenes.send(Orden::Previsualizar(pedido, Arc::clone(&self.cancelar_previa)));
    }

    pub fn cancelar_previa(&self) {
        self.cancelar_previa.store(true, Ordering::Relaxed);
    }

    pub fn eventos(&self) -> impl Iterator<Item = Evento> + '_ {
        self.eventos.try_iter()
    }

    #[cfg(test)]
    pub fn esperar(&self) -> Evento {
        self.eventos.recv_timeout(std::time::Duration::from_secs(10)).expect("el trabajador no respondió")
    }
}

fn nombre(p: &Path) -> String {
    p.file_name().map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().into_owned())
}

fn revisar(conversor: &Conversor, rutas: Vec<PathBuf>, emisor: &Emisor) {
    let mut notas = Vec::new();
    for ruta in rutas {
        if !ruta.is_dir() {
            revisar_archivo(conversor, ruta, emisor);
            continue;
        }
        let Ok(entradas) = fs::read_dir(&ruta) else {
            notas.push(format!("No pude abrir la carpeta «{}».", nombre(&ruta)));
            continue;
        };
        let (mut carpetas, mut archivos): (Vec<_>, Vec<_>) = entradas.flatten().map(|e| e.path()).partition(|p| p.is_dir());
        archivos.sort();
        carpetas.truncate(1);
        if !carpetas.is_empty() {
            notas.push(format!(
                "La carpeta «{}» tiene otras carpetas dentro. Sus archivos no se agregaron; arrástralas aparte si los necesitas.",
                nombre(&ruta)
            ));
        } else if archivos.is_empty() {
            notas.push(format!("La carpeta «{}» está vacía.", nombre(&ruta)));
        }
        for a in archivos {
            revisar_archivo(conversor, a, emisor);
        }
    }
    emisor.enviar(Evento::Revisado(notas));
}

fn revisar_archivo(conversor: &Conversor, ruta: PathBuf, emisor: &Emisor) {
    let tamano = fs::metadata(&ruta).map(|m| m.len()).unwrap_or(0);
    let formato = catch_unwind(|| detectar(&ruta));
    let formato = match formato {
        Ok(r) => r.map_err(|e| e.to_string()),
        Err(_) => Err("No se pudo revisar el archivo.".to_owned()),
    };
    let opciones = match &formato {
        Ok(de) => conversor
            .destinos(de)
            .into_iter()
            .map(|a| Opcion { formato: a, avisos: conversor.avisos(de, a) })
            .collect(),
        Err(_) => Vec::new(),
    };
    emisor.enviar(Evento::Archivo(Detectado { ruta, tamano, formato, opciones }));
}

fn convertir(conversor: &Conversor, motores: &Path, tareas: Vec<Tarea>, cancelar: Arc<AtomicBool>, emisor: &Emisor) {
    for t in tareas {
        if cancelar.load(Ordering::Relaxed) {
            break;
        }
        emisor.enviar(Evento::Progreso(t.id, None));
        let avisar = emisor.clone();
        let id = t.id;
        // `Sender` y el aviso de repintado se pueden usar desde los hilos del motor.
        let ctx = Contexto {
            bordado: t.bordado,
            motores: motores.to_path_buf(),
            cancelar: Arc::clone(&cancelar),
            progreso: Box::new(move |v| avisar.enviar(Evento::Progreso(id, v))),
        };
        let carpeta = t.carpeta.clone().or_else(|| t.origen.parent().map(Path::to_path_buf)).unwrap_or_default();
        // Un fallo grave de un motor no debe dejar la ventana esperando para siempre.
        let resultado = catch_unwind(AssertUnwindSafe(|| conversor.convertir(&t.origen, t.a, &carpeta, &ctx)));
        let situacion = match resultado {
            Ok(Ok(r)) => Situacion::Listo(r),
            Ok(Err(Error::Cancelado)) => Situacion::Cancelado,
            Ok(Err(e)) => Situacion::Fallo { mensaje: e.to_string(), detalle: e.detalle() },
            Err(p) => Situacion::Fallo {
                mensaje: "Algo falló al convertir este archivo. El original sigue intacto.".into(),
                detalle: p.downcast_ref::<String>().cloned().or_else(|| p.downcast_ref::<&str>().map(|s| (*s).to_owned())),
            },
        };
        emisor.enviar(Evento::Termino(t.id, situacion));
    }
    emisor.enviar(Evento::FinTanda);
}

/// Carpeta propia para una vista previa; se borra al soltarla.
struct Temporal(PathBuf);

impl Temporal {
    fn nueva() -> std::io::Result<Self> {
        static N: AtomicUsize = AtomicUsize::new(0);
        let ahora = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let ruta = std::env::temp_dir().join(format!("convertidor-vista-{}-{n}-{ahora}", std::process::id()));
        // `create_dir` falla si ya existe: nunca se borra una carpeta ajena.
        fs::create_dir(&ruta)?;
        Ok(Self(ruta))
    }
}

impl Drop for Temporal {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn previsualizar(conversor: &Conversor, motores: &Path, p: Pedido, cancelar: Arc<AtomicBool>, emisor: &Emisor) {
    let avisar = emisor.clone();
    let num = p.num;
    let ctx = Contexto {
        bordado: p.opciones,
        motores: motores.to_path_buf(),
        cancelar,
        progreso: Box::new(move |v| avisar.enviar(Evento::PreviaProgreso(num, v))),
    };
    let calcular = || -> Result<Imagen, String> {
        ctx.comprobar_cancelacion().map_err(|e| e.to_string())?;
        let carpeta = Temporal::nueva().map_err(|e| Error::from(e).to_string())?;
        let png = conversor.vista_previa_bordado(&p.origen, p.a, &carpeta.0, &ctx).map_err(|e| {
            // El núcleo entrega una carpeta cuando el original tiene varias páginas.
            let varias = fs::read_dir(&carpeta.0).is_ok_and(|d| d.flatten().any(|x| x.path().is_dir()));
            if varias {
                "Este archivo tiene varias páginas y la vista previa solo funciona con una. Puedes convertirlo igual.".to_owned()
            } else {
                e.to_string()
            }
        })?;
        let imagen = image::open(png).map_err(|_| "No pude abrir la imagen de la vista previa.".to_owned())?;
        preparar_imagen(imagen.into_rgba8(), es_de_corte(p.a))
    };
    let resultado = catch_unwind(AssertUnwindSafe(calcular))
        .unwrap_or_else(|_| Err("Algo falló al preparar la vista previa. Tu archivo sigue intacto.".to_owned()));
    emisor.enviar(Evento::Previa(num, resultado));
}

/// Recorta a lo bordado (con un margen) y reduce, para que la ventana no tenga que hacerlo.
pub fn preparar_imagen(mut imagen: RgbaImage, contornos: bool) -> Result<Imagen, String> {
    const LADO_MAXIMO: u32 = 1000;
    let (ancho, alto) = imagen.dimensions();
    let (mut x0, mut y0, mut x1, mut y1) = (ancho, alto, 0, 0);
    let mut hay_transparencia = false;
    for (x, y, p) in imagen.enumerate_pixels_mut() {
        let a = p.0[3];
        hay_transparencia |= a < 255;
        if a > 16 {
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1));
        }
        // Con el color ya multiplicado, reducir no deja bordes oscuros.
        for c in &mut p.0[..3] {
            *c = ((u16::from(*c) * u16::from(a) + 127) / 255) as u8;
        }
    }
    if x1 <= x0 {
        let casilla = if contornos { "No cortar el fondo" } else { "No bordar el fondo" };
        return Err(format!("La vista previa salió vacía. Prueba sin marcar «{casilla}»."));
    }
    // Sin transparencia no se sabe dónde termina el bordado, así que no se inventa el alto.
    let proporcion = hay_transparencia.then(|| (y1 - y0) as f32 / (x1 - x0) as f32);
    let margen = ((x1 - x0).max(y1 - y0) / 25).max(1);
    let (w, h) = (x1 - x0 + 2 * margen, y1 - y0 + 2 * margen);
    let mut lienzo = RgbaImage::new(w, h);
    let recorte = imageops::crop_imm(&imagen, x0, y0, x1 - x0, y1 - y0).to_image();
    imageops::replace(&mut lienzo, &recorte, i64::from(margen), i64::from(margen));
    if w.max(h) > LADO_MAXIMO {
        let f = f64::from(LADO_MAXIMO) / f64::from(w.max(h));
        let reducir = |v: u32| ((f64::from(v) * f) as u32).max(1);
        lienzo = imageops::thumbnail(&lienzo, reducir(w), reducir(h));
    }
    if contornos {
        lienzo = resaltar(&lienzo);
    }
    let (ancho, alto) = (lienzo.width() as usize, lienzo.height() as usize);
    Ok(Imagen { ancho, alto, rgba: lienzo.into_raw(), proporcion })
}

/// Los contornos son rayas muy finas: se engrosan, y las de colores claros se rodean de una
/// sombra oscura para que no se pierdan en la tela. Recibe y devuelve color ya multiplicado.
fn resaltar(imagen: &RgbaImage) -> RgbaImage {
    const SOMBRA: [u8; 3] = [0x33, 0x33, 0x33];
    // Proporcional a la imagen, porque en pantalla se ve a un tamaño parecido sea cual sea.
    let grueso = i64::from(imagen.width().max(imagen.height()) / 400).max(1);
    let borde = grueso + i64::from(imagen.width().max(imagen.height()) / 300).max(1);
    let (ancho, alto) = (i64::from(imagen.width()), i64::from(imagen.height()));
    let luz_tela = luz(TELA);
    let mut rayas = RgbaImage::new(imagen.width(), imagen.height());
    let mut sombra = vec![0u8; (ancho * alto) as usize];
    for (x, y, p) in imagen.enumerate_pixels() {
        let a = p.0[3];
        if a == 0 {
            continue;
        }
        let color = [0, 1, 2].map(|i| (u32::from(p.0[i]) * 255 / u32::from(a)).min(255) as u8);
        let l = luz(color);
        let clara = (l.max(luz_tela) + 0.05) / (l.min(luz_tela) + 0.05) < 2.0;
        let radio = if clara { borde } else { grueso };
        for dy in -radio..=radio {
            for dx in -radio..=radio {
                let (u, v) = (i64::from(x) + dx, i64::from(y) + dy);
                let lejos = dx * dx + dy * dy;
                if u < 0 || v < 0 || u >= ancho || v >= alto || lejos > radio * radio {
                    continue;
                }
                if lejos <= grueso * grueso {
                    let q = rayas.get_pixel_mut(u as u32, v as u32);
                    if a > q.0[3] {
                        *q = *p;
                    }
                }
                if clara {
                    let s = &mut sombra[(v * ancho + u) as usize];
                    *s = (*s).max(a);
                }
            }
        }
    }
    for (p, s) in rayas.pixels_mut().zip(sombra) {
        let debajo = u32::from(s) * (255 - u32::from(p.0[3])) / 255;
        for i in 0..3 {
            p.0[i] = (u32::from(p.0[i]) + u32::from(SOMBRA[i]) * debajo / 255).min(255) as u8;
        }
        p.0[3] = (u32::from(p.0[3]) + debajo).min(255) as u8;
    }
    rayas
}

/// Luminancia relativa, como la define la norma de contraste.
fn luz(c: [u8; 3]) -> f32 {
    let l = |v: u8| {
        let v = f32::from(v) / 255.0;
        if v <= 0.040_45 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * l(c[0]) + 0.7152 * l(c[1]) + 0.0722 * l(c[2])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pruebas::{Carpeta, conversor_falso};
    use nucleo::por_id;

    fn trabajador() -> Trabajador {
        Trabajador::nuevo(Arc::new(conversor_falso()), "motores".into(), Arc::new(|| {}))
    }

    fn tarea(id: Id, origen: PathBuf) -> Tarea {
        Tarea { id, origen, a: por_id("docx").unwrap(), carpeta: None, bordado: Default::default() }
    }

    fn hasta_el_fin(t: &Trabajador) -> Vec<(Id, Situacion)> {
        let mut v = Vec::new();
        loop {
            match t.esperar() {
                Evento::Termino(id, s) => v.push((id, s)),
                Evento::FinTanda => return v,
                _ => {}
            }
        }
    }

    #[test]
    fn los_contornos_claros_se_rodean_de_sombra_y_los_oscuros_no() {
        let raya = |color: [u8; 4]| {
            let mut i = RgbaImage::new(40, 40);
            for x in 5..35 {
                i.put_pixel(x, 20, image::Rgba(color));
            }
            resaltar(&i)
        };
        let blanca = raya([255, 255, 255, 255]);
        assert_eq!(blanca.get_pixel(20, 20).0, [255, 255, 255, 255]);
        assert_eq!(blanca.get_pixel(20, 22).0, [0x33, 0x33, 0x33, 255]);
        let negra = raya([0, 0, 0, 255]);
        assert_eq!(negra.get_pixel(20, 21).0, [0, 0, 0, 255], "más gruesa");
        assert_eq!(negra.get_pixel(20, 22).0[3], 0, "sin sombra");
    }

    #[test]
    fn revisa_archivos_carpetas_y_errores() {
        let c = Carpeta::nueva();
        c.archivo("uno.txt", "hola");
        c.archivo("vacio.txt", "");
        fs::create_dir(c.ruta().join("dentro")).unwrap();
        let t = trabajador();
        t.revisar(vec![c.ruta().to_path_buf()]);
        let mut archivos = Vec::new();
        let notas = loop {
            match t.esperar() {
                Evento::Archivo(d) => archivos.push(d),
                Evento::Revisado(n) => break n,
                _ => {}
            }
        };
        assert_eq!(archivos.len(), 2);
        assert_eq!(archivos[0].formato.as_ref().unwrap().id, "txt");
        assert!(!archivos[0].opciones.is_empty());
        assert_eq!(archivos[1].formato.as_ref().unwrap_err(), "El archivo está vacío.");
        assert_eq!(notas.len(), 1);
    }

    #[test]
    fn convierte_y_un_fallo_no_detiene_a_los_demas() {
        let c = Carpeta::nueva();
        let mal = c.archivo("falla.txt", "a");
        let panico = c.archivo("panico.txt", "a");
        let bien = c.archivo("bien.txt", "a");
        let mut t = trabajador();
        t.convertir(vec![tarea(1, mal), tarea(2, panico), tarea(3, bien)]);
        let r = hasta_el_fin(&t);
        assert!(matches!(&r[0].1, Situacion::Fallo { detalle: Some(d), .. } if d == "detalle falso"));
        assert!(matches!(r[1].1, Situacion::Fallo { .. }));
        assert!(matches!(&r[2].1, Situacion::Listo(x) if x.ruta.is_file()));
    }

    #[test]
    fn cancelar_detiene_la_tanda() {
        let c = Carpeta::nueva();
        let lento = c.archivo("lento.txt", "a");
        let otro = c.archivo("otro.txt", "a");
        let mut t = trabajador();
        t.convertir(vec![tarea(1, lento), tarea(2, otro)]);
        // El motor avisa su avance y luego espera hasta que se cancele.
        while !matches!(t.esperar(), Evento::Progreso(1, Some(_))) {}
        t.cancelar();
        let r = hasta_el_fin(&t);
        assert_eq!(r, [(1, Situacion::Cancelado)]);
        assert!(!c.ruta().join("otro.docx").exists());
    }
}

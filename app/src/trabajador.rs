//! Todo lo lento ocurre aquí, en otro hilo: revisar archivos y convertirlos.
use crate::estado::{Detectado, Id, Opcion, Situacion, Tarea};
use nucleo::{Contexto, Conversor, Error, detectar};
use std::{
    fs,
    panic::{AssertUnwindSafe, catch_unwind},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, Sender, channel},
    },
    thread,
};

pub enum Orden {
    Revisar(Vec<PathBuf>),
    Convertir(Vec<Tarea>, Arc<AtomicBool>),
}

pub enum Evento {
    Archivo(Detectado),
    /// Terminó una tanda de revisión, con lo que haya que contarle a la persona.
    Revisado(Vec<String>),
    Progreso(Id, Option<f32>),
    Termino(Id, Situacion),
    FinTanda,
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
                }
            }
        });
        Self { ordenes, eventos, cancelar: Arc::default() }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pruebas::{Carpeta, conversor_falso};
    use nucleo::por_id;

    fn trabajador() -> Trabajador {
        Trabajador::nuevo(Arc::new(conversor_falso()), "motores".into(), Arc::new(|| {}))
    }

    fn tarea(id: Id, origen: PathBuf) -> Tarea {
        Tarea { id, origen, a: por_id("docx").unwrap(), carpeta: None }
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

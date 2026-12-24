//! Lo que la ventana sabe y puede hacer, sin nada de dibujo.
use crate::bordado::{Ajuste, Cambio, Imagen, Pedido, Previa, Vista, formato_de_vista};
use nucleo::{
    Familia, Formato, OpcionesBordado, Resultado,
    formato::{es_de_corte, pide_medida, por_nombre},
};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
};

pub type Id = u64;

/// Un destino posible y lo que la persona debe saber antes de elegirlo.
#[derive(Debug, Clone)]
pub struct Opcion {
    pub formato: &'static Formato,
    pub avisos: Vec<&'static str>,
}

/// Lo que se sabe de un archivo después de revisarlo.
#[derive(Debug, Clone)]
pub struct Detectado {
    pub ruta: PathBuf,
    pub tamano: u64,
    /// El formato real, o por qué no se pudo saber.
    pub formato: Result<&'static Formato, String>,
    pub opciones: Vec<Opcion>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Situacion {
    EnEspera,
    Convirtiendo(Option<f32>),
    Listo(Resultado),
    Fallo { mensaje: String, detalle: Option<String> },
    Cancelado,
}

#[derive(Debug, Clone)]
pub struct Archivo {
    pub id: Id,
    pub ruta: PathBuf,
    pub nombre: String,
    pub tamano: u64,
    pub formato: Option<&'static Formato>,
    /// Por qué no se puede convertir.
    pub problema: Option<String>,
    /// La extensión dice una cosa y el contenido otra.
    pub nota: Option<String>,
    pub situacion: Situacion,
    /// Destino con el que se lanzó la última conversión.
    pub destino: Option<&'static Formato>,
}

/// Archivos del mismo formato, que se convierten a lo mismo.
#[derive(Debug)]
pub struct Grupo<'a> {
    pub formato: &'static Formato,
    pub archivos: Vec<&'a Archivo>,
    pub opciones: &'a [Opcion],
    pub elegida: Option<&'a Opcion>,
    /// Medida, colores y fondo: solo si el destino los necesita (crear puntadas o contornos de corte).
    pub bordado: Option<Ajuste>,
}

impl Grupo<'_> {
    /// "3 imágenes PNG", "1 documento PDF".
    pub fn titulo(&self) -> String {
        let n = self.archivos.len();
        format!("{n} {} {}", sustantivo(self.formato.familia, n), self.formato.nombre)
    }

    /// "las 3 imágenes PNG", "el documento PDF".
    pub fn con_articulo(&self) -> String {
        let f = self.formato.familia;
        let femenino = matches!(f, Familia::Imagen | Familia::Hoja | Familia::Presentacion);
        let n = self.archivos.len();
        let nombre = self.formato.nombre;
        if n == 1 {
            format!("{} {} {nombre}", if femenino { "la" } else { "el" }, sustantivo(f, 1))
        } else {
            format!("{} {n} {} {nombre}", if femenino { "las" } else { "los" }, sustantivo(f, n))
        }
    }
}

pub fn sustantivo(f: Familia, n: usize) -> &'static str {
    let (uno, varios) = match f {
        Familia::Imagen => ("imagen", "imágenes"),
        Familia::Vectorial => ("dibujo", "dibujos"),
        Familia::Bordado => ("bordado", "bordados"),
        Familia::Audio => ("audio", "audios"),
        Familia::Video => ("video", "videos"),
        Familia::Documento => ("documento", "documentos"),
        Familia::Hoja => ("hoja de cálculo", "hojas de cálculo"),
        Familia::Presentacion => ("presentación", "presentaciones"),
        Familia::Comprimido => ("archivo comprimido", "archivos comprimidos"),
    };
    if n == 1 { uno } else { varios }
}

pub fn nombre_familia(f: Familia) -> &'static str {
    match f {
        Familia::Imagen => "Imágenes",
        Familia::Vectorial => "Dibujos vectoriales",
        Familia::Bordado => "Bordados",
        Familia::Audio => "Audio",
        Familia::Video => "Video",
        Familia::Documento => "Documentos",
        Familia::Hoja => "Hojas de cálculo",
        Familia::Presentacion => "Presentaciones",
        Familia::Comprimido => "Comprimidos",
    }
}

/// Destinos que casi todo el mundo busca, en orden.
fn comunes(f: Familia) -> &'static [&'static str] {
    match f {
        Familia::Imagen => &["png", "jpg", "pdf", "webp"],
        Familia::Vectorial => &["pdf", "png"],
        Familia::Bordado => &["pes", "dst", "jef", "exp", "png"],
        Familia::Audio => &["mp3", "wav", "flac"],
        Familia::Video => &["mp4", "mp3", "gif"],
        Familia::Documento => &["pdf", "docx", "txt"],
        Familia::Hoja => &["pdf", "xlsx", "csv"],
        Familia::Presentacion => &["pdf", "pptx"],
        Familia::Comprimido => &["zip", "7z"],
    }
}

pub const ESTAMPAR: &str = "Para estampar";

/// Lo que se le lleva a una imprenta o a una cortadora, en orden de uso.
const PARA_ESTAMPAR: [&str; 6] = ["dtf", "svg", "eps", "pdf", "dxf", "plt"];

/// Orígenes que pueden traer un diseño para poner en una prenda.
fn se_estampa(origen: &Formato) -> bool {
    matches!(origen.familia, Familia::Imagen | Familia::Vectorial | Familia::Bordado) || origen.id == "pdf"
}

/// Palabras del oficio que no salen en el nombre ni en la descripción del formato.
fn palabras_de_uso(id: &str) -> &'static str {
    const IMPRIMIR: &str = "estampar estampado estampados serigrafia sublimacion camiseta playera polera remera tela imprenta";
    const CORTAR: &str = "vinil vinilo corte cortar plotter";
    match id {
        "dtf" | "eps" | "pdf" => IMPRIMIR,
        // SVG sirve para las dos cosas.
        "svg" => "estampar estampado estampados serigrafia sublimacion camiseta playera polera remera tela imprenta vinil vinilo corte cortar plotter",
        "dxf" | "plt" => CORTAR,
        _ => "",
    }
}

/// Minúsculas y sin tildes, para que "imagenes" encuentre "Imágenes".
fn normalizar(texto: &str) -> String {
    texto
        .to_lowercase()
        .chars()
        .map(|c| match c {
            'á' => 'a',
            'é' => 'e',
            'í' => 'i',
            'ó' => 'o',
            'ú' | 'ü' => 'u',
            'ñ' => 'n',
            c => c,
        })
        .collect()
}

/// Palabras con las que alguien puede buscar toda una familia.
fn palabras_de_familia(f: Familia) -> &'static str {
    match f {
        Familia::Imagen => "imagen imagenes foto fotos",
        Familia::Vectorial => "dibujo dibujos vectorial vectoriales",
        Familia::Bordado => "bordado bordados bordar puntadas",
        Familia::Audio => "audio musica sonido",
        Familia::Video => "video videos pelicula",
        Familia::Documento => "documento documentos",
        Familia::Hoja => "hoja hojas de calculo",
        Familia::Presentacion => "presentacion presentaciones diapositivas",
        Familia::Comprimido => "comprimido comprimidos",
    }
}

/// Las opciones repartidas en secciones con título. Con texto de búsqueda, solo las que coinciden.
pub fn secciones<'a>(origen: &Formato, opciones: &'a [Opcion], busqueda: &str) -> Vec<(&'static str, Vec<&'a Opcion>)> {
    let q = normalizar(busqueda);
    // Cada palabra por separado: "bordado brother" debe encontrar PES.
    let coincide = |o: &&Opcion| {
        let f = o.formato;
        let donde = normalizar(&format!(
            "{} {} {} {} {} {}",
            f.nombre,
            f.id,
            f.alias.join(" "),
            f.descripcion,
            palabras_de_familia(f.familia),
            palabras_de_uso(f.id)
        ));
        q.split_whitespace().all(|palabra| donde.contains(palabra))
    };
    let usados = comunes(origen.familia);
    let mut salida = Vec::new();
    let primeros: Vec<_> = usados.iter().filter_map(|id| opciones.iter().find(|o| o.formato.id == *id)).filter(coincide).collect();
    if !primeros.is_empty() {
        salida.push(("Los más usados", primeros));
    }
    // Cada formato sale una sola vez: lo que ya está arriba no se repite abajo.
    let estampar: Vec<&str> =
        if se_estampa(origen) { PARA_ESTAMPAR.into_iter().filter(|id| !usados.contains(id)).collect() } else { Vec::new() };
    let para_estampar: Vec<_> = estampar.iter().filter_map(|id| opciones.iter().find(|o| o.formato.id == *id)).filter(coincide).collect();
    if !para_estampar.is_empty() {
        salida.push((ESTAMPAR, para_estampar));
    }
    let mut resto: Vec<&Opcion> = opciones
        .iter()
        .filter(|o| !usados.contains(&o.formato.id) && !estampar.contains(&o.formato.id))
        .filter(coincide)
        .collect();
    // Primero la misma familia del original; el orden dentro de cada una es el de la tabla.
    resto.sort_by_key(|o| (o.formato.familia != origen.familia, o.formato.familia));
    for o in resto {
        let titulo = nombre_familia(o.formato.familia);
        match salida.last_mut() {
            Some((t, v)) if *t == titulo => v.push(o),
            _ => salida.push((titulo, vec![o])),
        }
    }
    salida
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Fase {
    #[default]
    Preparando,
    Convirtiendo {
        cancelando: bool,
    },
    Terminado,
}

/// Un archivo por convertir.
#[derive(Debug, Clone)]
pub struct Tarea {
    pub id: Id,
    pub origen: PathBuf,
    pub a: &'static Formato,
    /// `None`: junto al original.
    pub carpeta: Option<PathBuf>,
    pub bordado: OpcionesBordado,
}

#[derive(Debug, Default)]
#[cfg_attr(test, derive(Clone))]
pub struct Estado {
    archivos: Vec<Archivo>,
    opciones: HashMap<&'static str, Vec<Opcion>>,
    elegidas: HashMap<&'static str, &'static str>,
    bordado: HashMap<&'static str, Ajuste>,
    previa: Option<Previa>,
    pub carpeta: Option<PathBuf>,
    fase: Fase,
    /// Tandas de archivos que todavía se están revisando.
    revisando: usize,
    repetidos: usize,
    /// Cosas que se le deben contar a la persona.
    pub notas: Vec<String>,
    tanda: Vec<Id>,
    siguiente: Id,
}

fn clave(ruta: &Path) -> String {
    ruta.to_string_lossy().replace('/', "\\").to_lowercase()
}

impl Estado {
    pub fn archivos(&self) -> &[Archivo] {
        &self.archivos
    }

    pub fn fase(&self) -> Fase {
        self.fase
    }

    pub fn convirtiendo(&self) -> bool {
        matches!(self.fase, Fase::Convirtiendo { .. })
    }

    pub fn revisando(&self) -> bool {
        self.revisando > 0
    }

    /// Antes de mandar archivos a revisar. Devuelve `false` si ahora no se puede agregar.
    pub fn empezar_revision(&mut self) -> bool {
        if self.convirtiendo() {
            self.anotar("Espera a que termine la conversión para agregar más archivos.");
            return false;
        }
        if self.fase == Fase::Terminado {
            self.nuevo();
        }
        if self.revisando == 0 {
            self.notas.clear();
            self.repetidos = 0;
        }
        self.revisando += 1;
        true
    }

    pub fn agregar(&mut self, d: Detectado) {
        let k = clave(&d.ruta);
        if self.archivos.iter().any(|a| clave(&a.ruta) == k) {
            self.repetidos += 1;
            return;
        }
        let nombre = d.ruta.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let (formato, mut problema) = match d.formato {
            Ok(f) => (Some(f), None),
            Err(e) => (None, Some(e)),
        };
        let mut nota = None;
        if let Some(f) = formato {
            if d.opciones.is_empty() {
                problema = Some(format!("Todavía no se puede convertir un archivo {}.", f.nombre));
            } else {
                self.opciones.entry(f.id).or_insert(d.opciones);
            }
            if let Some(e) = por_nombre(&nombre).filter(|e| e.id != f.id) {
                nota = Some(format!("El nombre dice {}, pero por dentro es {}. Lo tratamos como {}.", e.nombre, f.nombre, f.nombre));
            }
        }
        self.siguiente += 1;
        self.archivos.push(Archivo {
            id: self.siguiente,
            ruta: d.ruta,
            nombre,
            tamano: d.tamano,
            formato,
            problema,
            nota,
            situacion: Situacion::EnEspera,
            destino: None,
        });
    }

    pub fn terminar_revision(&mut self, notas: Vec<String>) {
        self.revisando = self.revisando.saturating_sub(1);
        for n in notas {
            self.anotar(&n);
        }
        if self.revisando == 0 && self.repetidos > 0 {
            let texto = match self.repetidos {
                1 => "1 archivo ya estaba en la lista y no se repitió.".to_owned(),
                n => format!("{n} archivos ya estaban en la lista y no se repitieron."),
            };
            self.anotar(&texto);
            self.repetidos = 0;
        }
    }

    pub fn anotar(&mut self, nota: &str) {
        if !self.notas.iter().any(|n| n == nota) {
            self.notas.push(nota.to_owned());
        }
    }

    pub fn quitar(&mut self, id: Id) {
        if self.fase == Fase::Preparando {
            self.archivos.retain(|a| a.id != id);
            if self.previa.as_ref().is_some_and(|p| p.archivo == id) {
                self.previa = None;
            }
        }
    }

    pub fn elegir(&mut self, origen: &'static str, destino: &'static str) {
        if self.fase == Fase::Preparando && self.opciones.get(origen).is_some_and(|v| v.iter().any(|o| o.formato.id == destino)) {
            self.elegidas.insert(origen, destino);
        }
    }

    /// Los archivos que se pueden convertir, agrupados por formato.
    pub fn grupos(&self) -> Vec<Grupo<'_>> {
        let mut grupos: Vec<Grupo<'_>> = Vec::new();
        for a in &self.archivos {
            let (Some(f), None) = (a.formato, &a.problema) else { continue };
            if let Some(g) = grupos.iter_mut().find(|g| g.formato.id == f.id) {
                g.archivos.push(a);
                continue;
            }
            let opciones = self.opciones.get(f.id).map(Vec::as_slice).unwrap_or_default();
            let elegida = match self.elegidas.get(f.id) {
                Some(id) => opciones.iter().find(|o| o.formato.id == *id),
                None if opciones.len() == 1 => opciones.first(),
                None => None,
            };
            let bordado = elegida
                .is_some_and(|o| pide_medida(f, o.formato))
                .then(|| self.bordado.get(f.id).cloned().unwrap_or_default());
            grupos.push(Grupo { formato: f, archivos: vec![a], opciones, elegida, bordado });
        }
        grupos.sort_by_key(|g| g.formato.familia);
        grupos
    }

    pub fn con_problema(&self) -> Vec<&Archivo> {
        self.archivos.iter().filter(|a| a.problema.is_some()).collect()
    }

    pub fn convertibles(&self) -> usize {
        self.archivos.iter().filter(|a| a.problema.is_none()).count()
    }

    pub fn texto_boton(&self) -> String {
        match self.convertibles() {
            0 => "Convertir".into(),
            1 => "Convertir 1 archivo".into(),
            n => format!("Convertir {n} archivos"),
        }
    }

    /// Qué falta para poder convertir; `None` si ya se puede.
    pub fn motivo_bloqueo(&self) -> Option<String> {
        if self.revisando() {
            return Some("Revisando tus archivos…".into());
        }
        if self.archivos.is_empty() {
            return Some("Primero agrega archivos".into());
        }
        if self.convertibles() == 0 {
            return Some("Ninguno de estos archivos se puede convertir".into());
        }
        let grupos = self.grupos();
        if let Some(g) = grupos.iter().find(|g| g.elegida.is_none()) {
            return Some(format!("Elige a qué formato convertir {}", g.con_articulo()));
        }
        grupos
            .iter()
            .find(|g| g.bordado.as_ref().is_some_and(|b| !b.ancho_valido()))
            .map(|g| {
                let que = if g.elegida.is_some_and(|o| es_de_corte(o.formato)) { "corte" } else { "bordado" };
                format!("Revisa el ancho del {que} para {}", g.con_articulo())
            })
    }

    pub fn ajustar_bordado(&mut self, origen: &'static str, cambio: Cambio) {
        if self.fase == Fase::Preparando {
            self.bordado.entry(origen).or_default().aplicar(cambio);
        }
    }

    pub fn previa(&self) -> Option<&Previa> {
        self.previa.as_ref()
    }

    pub fn previa_abierta(&self) -> bool {
        self.previa.as_ref().is_some_and(|p| p.abierta)
    }

    /// La última vista de este grupo ya no corresponde a lo que está elegido.
    pub fn previa_desactualizada(&self, g: &Grupo<'_>) -> bool {
        self.previa.as_ref().is_some_and(|p| {
            p.origen == g.formato.id
                && matches!(p.vista, Vista::Lista(_))
                && (g.bordado.as_ref().is_some_and(|b| b.opciones != p.opciones) || g.elegida.is_some_and(|o| o.formato != p.a))
        })
    }

    /// Abre la vista previa del archivo número `indice` del grupo. Devuelve lo que hay que
    /// calcular, o `None` si no se puede o si la que ya está hecha sirve.
    pub fn pedir_previa(&mut self, origen: &'static str, indice: usize) -> Option<Pedido> {
        if self.fase != Fase::Preparando {
            return None;
        }
        let (archivo, ruta, a, opciones) = {
            let grupos = self.grupos();
            let g = grupos.iter().find(|g| g.formato.id == origen)?;
            let ajuste = g.bordado.as_ref().filter(|b| b.ancho_valido())?;
            let x = g.archivos.get(indice)?;
            (x.id, x.ruta.clone(), g.elegida?.formato, ajuste.opciones)
        };
        if let Some(p) = &mut self.previa
            && (p.archivo, p.a, p.opciones) == (archivo, a, opciones)
            && matches!(p.vista, Vista::Lista(_))
        {
            p.abierta = true;
            return None;
        }
        self.siguiente += 1;
        let num = self.siguiente;
        self.previa = Some(Previa { num, origen, archivo, a, opciones, abierta: true, vista: Vista::Calculando(None) });
        Some(Pedido { num, origen: ruta, a: formato_de_vista(a), opciones })
    }

    fn previa_en_calculo(&mut self, num: u64) -> Option<&mut Previa> {
        self.previa.as_mut().filter(|p| p.num == num && matches!(p.vista, Vista::Calculando(_)))
    }

    pub fn previa_progreso(&mut self, num: u64, avance: Option<f32>) {
        if let Some(p) = self.previa_en_calculo(num) {
            p.vista = Vista::Calculando(avance.map(|v| v.clamp(0.0, 1.0)));
        }
    }

    pub fn previa_terminada(&mut self, num: u64, resultado: Result<Imagen, String>) {
        if let Some(p) = self.previa_en_calculo(num) {
            p.vista = match resultado {
                Ok(imagen) => Vista::Lista(Arc::new(imagen)),
                Err(mensaje) => Vista::Fallo(mensaje),
            };
        }
    }

    /// Cierra el diálogo. Devuelve `true` si había un cálculo que ahora hay que detener.
    pub fn cerrar_previa(&mut self) -> bool {
        match &mut self.previa {
            Some(Previa { vista: Vista::Calculando(_), .. }) => {
                self.previa = None;
                true
            }
            Some(p) => {
                p.abierta = false;
                false
            }
            None => false,
        }
    }

    /// Las tareas a ejecutar; vacío si todavía falta algo.
    pub fn iniciar(&mut self) -> Vec<Tarea> {
        if self.fase != Fase::Preparando || self.motivo_bloqueo().is_some() {
            return Vec::new();
        }
        let destinos: HashMap<Id, &'static Formato> = self
            .grupos()
            .iter()
            .flat_map(|g| {
                let a = g.elegida.map(|o| o.formato);
                g.archivos.iter().filter_map(move |x| a.map(|a| (x.id, a)))
            })
            .collect();
        for x in &mut self.archivos {
            x.destino = destinos.get(&x.id).copied();
        }
        self.notas.clear();
        let ids = self.archivos.iter().filter(|a| a.destino.is_some()).map(|a| a.id).collect();
        self.lanzar(ids)
    }

    fn lanzar(&mut self, ids: Vec<Id>) -> Vec<Tarea> {
        let mut tareas = Vec::new();
        for a in self.archivos.iter_mut().filter(|a| ids.contains(&a.id)) {
            let Some(destino) = a.destino else { continue };
            a.situacion = Situacion::EnEspera;
            let bordado = a.formato.and_then(|f| self.bordado.get(f.id)).map(|b| b.opciones).unwrap_or_default();
            tareas.push(Tarea { id: a.id, origen: a.ruta.clone(), a: destino, carpeta: self.carpeta.clone(), bordado });
        }
        if !tareas.is_empty() {
            self.tanda = ids;
            self.fase = Fase::Convirtiendo { cancelando: false };
        }
        tareas
    }

    /// Los archivos de la conversión en curso o recién terminada.
    pub fn resultados(&self) -> impl Iterator<Item = &Archivo> {
        self.archivos.iter().filter(|a| a.destino.is_some())
    }

    fn archivo_mut(&mut self, id: Id) -> Option<&mut Archivo> {
        self.archivos.iter_mut().find(|a| a.id == id)
    }

    pub fn progreso(&mut self, id: Id, avance: Option<f32>) {
        if let Some(a) = self.archivo_mut(id) {
            // Un avance atrasado no debe revivir un archivo terminado.
            if matches!(a.situacion, Situacion::EnEspera | Situacion::Convirtiendo(_)) {
                a.situacion = Situacion::Convirtiendo(avance.map(|v| v.clamp(0.0, 1.0)));
            }
        }
    }

    pub fn terminar(&mut self, id: Id, situacion: Situacion) {
        if let Some(a) = self.archivo_mut(id) {
            a.situacion = situacion;
        }
    }

    pub fn pedir_cancelacion(&mut self) {
        if self.convirtiendo() {
            self.fase = Fase::Convirtiendo { cancelando: true };
        }
    }

    pub fn fin_tanda(&mut self) {
        for a in &mut self.archivos {
            if a.destino.is_some() && matches!(a.situacion, Situacion::EnEspera | Situacion::Convirtiendo(_)) {
                a.situacion = Situacion::Cancelado;
            }
        }
        self.fase = Fase::Terminado;
    }

    fn contar(&self, f: impl Fn(&Situacion) -> bool) -> usize {
        self.resultados().filter(|a| f(&a.situacion)).count()
    }

    pub fn fallidos(&self) -> usize {
        self.contar(|s| matches!(s, Situacion::Fallo { .. }))
    }

    pub fn cancelados(&self) -> usize {
        self.contar(|s| *s == Situacion::Cancelado)
    }

    pub fn listos(&self) -> usize {
        self.contar(|s| matches!(s, Situacion::Listo(_)))
    }

    /// Avance de la tanda, de 0 a 1, y cuántos archivos de cuántos ya se procesaron.
    pub fn avance(&self) -> (f32, usize, usize) {
        let (mut suma, mut hechos, total) = (0.0, 0, self.tanda.len());
        for a in self.archivos.iter().filter(|a| self.tanda.contains(&a.id)) {
            match a.situacion {
                Situacion::EnEspera => {}
                Situacion::Convirtiendo(v) => suma += v.unwrap_or(0.0),
                _ => {
                    suma += 1.0;
                    hechos += 1;
                }
            }
        }
        (if total == 0 { 0.0 } else { suma / total as f32 }, hechos, total)
    }

    pub fn resumen(&self) -> String {
        let (ok, mal, sin) = (self.listos(), self.fallidos(), self.cancelados());
        let convertidos = |n| if n == 1 { "1 archivo convertido".to_owned() } else { format!("{n} archivos convertidos") };
        let mut texto = match (ok, sin) {
            (0, 0) => return "No se pudo convertir ningún archivo.".into(),
            (0, _) => "Cancelaste la conversión. No se creó ningún archivo.".to_owned(),
            (_, 0) => format!("Listo: {}.", convertidos(ok)),
            _ => format!("Cancelaste la conversión: {} y {sin} sin convertir.", convertidos(ok)),
        };
        if mal > 0 {
            texto += &if mal == 1 { " 1 no se pudo.".to_owned() } else { format!(" {mal} no se pudieron.") };
        }
        texto
    }

    /// Vuelve a convertir lo que falló o quedó sin hacer.
    pub fn reintentar(&mut self) -> Vec<Tarea> {
        if self.fase != Fase::Terminado {
            return Vec::new();
        }
        let ids = self
            .resultados()
            .filter(|a| matches!(a.situacion, Situacion::Fallo { .. } | Situacion::Cancelado))
            .map(|a| a.id)
            .collect();
        self.lanzar(ids)
    }

    /// Empieza de cero; conserva la carpeta elegida.
    pub fn nuevo(&mut self) {
        if !self.convirtiendo() {
            *self = Self { carpeta: self.carpeta.take(), siguiente: self.siguiente, revisando: self.revisando, ..Self::default() };
        }
    }
}

pub fn tamano_legible(bytes: u64) -> String {
    let mut v = bytes as f64;
    let mut unidad = "bytes";
    for u in ["KB", "MB", "GB", "TB"] {
        if v < 1000.0 {
            break;
        }
        v /= 1024.0;
        unidad = u;
    }
    match unidad {
        "bytes" if bytes == 1 => "1 byte".into(),
        "bytes" => format!("{bytes} bytes"),
        _ if v < 10.0 => format!("{v:.1} {unidad}").replace('.', ","),
        _ => format!("{v:.0} {unidad}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nucleo::por_id;

    fn opciones(ids: &[&str]) -> Vec<Opcion> {
        ids.iter().map(|i| Opcion { formato: por_id(i).unwrap(), avisos: vec![] }).collect()
    }

    fn det(nombre: &str, id: &str, destinos: &[&str]) -> Detectado {
        Detectado {
            ruta: PathBuf::from("C:\\x").join(nombre),
            tamano: 10,
            formato: Ok(por_id(id).unwrap()),
            opciones: opciones(destinos),
        }
    }

    fn con(archivos: Vec<Detectado>) -> Estado {
        let mut e = Estado::default();
        e.empezar_revision();
        for a in archivos {
            e.agregar(a);
        }
        e.terminar_revision(vec![]);
        e
    }

    #[test]
    fn agrupa_por_formato_y_ordena_por_familia() {
        let e = con(vec![
            det("a.mp3", "mp3", &["wav", "flac"]),
            det("b.png", "png", &["jpg", "pdf"]),
            det("c.png", "png", &["jpg", "pdf"]),
        ]);
        let g = e.grupos();
        assert_eq!(g.len(), 2);
        assert_eq!(g[0].titulo(), "2 imágenes PNG");
        assert_eq!(g[1].titulo(), "1 audio MP3");
    }

    #[test]
    fn explica_que_falta_en_singular_y_plural() {
        let mut e = Estado::default();
        assert_eq!(e.motivo_bloqueo().unwrap(), "Primero agrega archivos");
        e = con(vec![det("a.png", "png", &["jpg", "pdf"])]);
        assert_eq!(e.motivo_bloqueo().unwrap(), "Elige a qué formato convertir la imagen PNG");
        assert_eq!(e.texto_boton(), "Convertir 1 archivo");
        e = con(vec![det("a.png", "png", &["jpg", "pdf"]), det("b.png", "png", &["jpg", "pdf"])]);
        assert_eq!(e.motivo_bloqueo().unwrap(), "Elige a qué formato convertir las 2 imágenes PNG");
        e.elegir("png", "jpg");
        assert_eq!(e.motivo_bloqueo(), None);
        assert_eq!(e.texto_boton(), "Convertir 2 archivos");
    }

    #[test]
    fn un_solo_destino_queda_elegido() {
        let e = con(vec![det("a.rar", "rar", &["zip"])]);
        assert_eq!(e.motivo_bloqueo(), None);
    }

    #[test]
    fn ignora_repetidos_y_lo_dice() {
        let e = con(vec![det("a.png", "png", &["jpg"]), det("A.PNG", "png", &["jpg"])]);
        assert_eq!(e.archivos().len(), 1);
        assert_eq!(e.notas, ["1 archivo ya estaba en la lista y no se repitió."]);
    }

    #[test]
    fn los_que_fallan_al_revisar_no_bloquean() {
        let mut malo = det("vacio.png", "png", &[]);
        malo.formato = Err("El archivo está vacío.".into());
        let e = con(vec![malo, det("sin.png", "png", &[]), det("a.gif", "gif", &["png"])]);
        assert_eq!(e.con_problema().len(), 2);
        assert_eq!(e.convertibles(), 1);
        assert_eq!(e.motivo_bloqueo(), None);
        let e = con(vec![det("sin.png", "png", &[])]);
        assert_eq!(e.motivo_bloqueo().unwrap(), "Ninguno de estos archivos se puede convertir");
    }

    #[test]
    fn avisa_si_la_extension_no_coincide() {
        let e = con(vec![det("foto.jpg", "png", &["pdf"]), det("b.jpeg", "jpg", &["pdf"])]);
        assert!(e.archivos()[0].nota.as_deref().unwrap().contains("por dentro es PNG"));
        assert!(e.archivos()[1].nota.is_none());
    }

    #[test]
    fn reintenta_solo_lo_que_no_salio() {
        let mut e = con(vec![det("a.gif", "gif", &["png"]), det("b.gif", "gif", &["png"]), det("c.gif", "gif", &["png"])]);
        let t = e.iniciar();
        assert_eq!(t.len(), 3);
        let ok = Resultado { ruta: "C:\\x\\a.png".into(), archivos: 1 };
        e.terminar(t[0].id, Situacion::Listo(ok));
        e.terminar(t[1].id, Situacion::Fallo { mensaje: "x".into(), detalle: None });
        e.fin_tanda();
        assert_eq!(e.resumen(), "Cancelaste la conversión: 1 archivo convertido y 1 sin convertir. 1 no se pudo.");
        let otra = e.reintentar();
        assert_eq!(otra.iter().map(|t| t.id).collect::<Vec<_>>(), [t[1].id, t[2].id]);
        assert_eq!(e.avance(), (0.0, 0, 2));
    }

    #[test]
    fn resumenes() {
        let mut e = con(vec![det("a.gif", "gif", &["png"]), det("b.gif", "gif", &["png"])]);
        let t = e.iniciar();
        for x in &t {
            e.terminar(x.id, Situacion::Listo(Resultado { ruta: "r".into(), archivos: 1 }));
        }
        e.fin_tanda();
        assert_eq!(e.resumen(), "Listo: 2 archivos convertidos.");
    }

    #[test]
    fn mientras_convierte_no_se_edita() {
        let mut e = con(vec![det("a.gif", "gif", &["png"])]);
        e.iniciar();
        e.quitar(e.archivos()[0].id);
        assert_eq!(e.archivos().len(), 1);
        assert!(!e.empezar_revision());
        assert_eq!(e.notas.len(), 1);
    }

    #[test]
    fn busca_y_pone_primero_los_comunes() {
        let o = opciones(&["bmp", "jpg", "pdf", "tiff", "docx"]);
        let png = por_id("png").unwrap();
        let s = secciones(png, &o, "");
        assert_eq!(s[0].0, "Los más usados");
        assert_eq!(s[0].1.iter().map(|o| o.formato.id).collect::<Vec<_>>(), ["jpg", "pdf"]);
        assert_eq!(s[1].0, "Imágenes");
        assert_eq!(secciones(png, &o, "word").iter().flat_map(|s| &s.1).count(), 1);
    }

    #[test]
    fn busca_sin_tildes_y_por_marca_o_uso() {
        let o = opciones(&["jpg", "tiff", "eps", "docx", "pes", "jef", "dst"]);
        let png = por_id("png").unwrap();
        let ids = |q: &str| {
            let mut v: Vec<_> = secciones(png, &o, q).iter().flat_map(|s| &s.1).map(|o| o.formato.id).collect();
            v.sort();
            v
        };
        assert_eq!(ids("BROTHER"), ["pes"]);
        assert_eq!(ids("janome"), ["jef"]);
        assert_eq!(ids("bordado"), ["dst", "jef", "pes"]);
        assert_eq!(ids("bordádo janome"), ["jef"]);
        assert_eq!(ids("imprenta"), ["eps", "tiff"]);
        assert_eq!(ids("word"), ["docx"]);
        assert_eq!(ids("maquina"), ["dst", "jef", "pes"]);
        assert_eq!(ids("imagenes"), ["jpg", "tiff"]);
    }

    #[test]
    fn el_bordado_va_despues_de_las_imagenes() {
        let o = opciones(&["docx", "pes", "tiff", "svg", "emf"]);
        let titulos: Vec<_> = secciones(por_id("png").unwrap(), &o, "").iter().map(|s| s.0).collect();
        assert_eq!(titulos, ["Para estampar", "Imágenes", "Dibujos vectoriales", "Bordados", "Documentos"]);
    }

    const TODOS: [&str; 17] = [
        "jpg", "png", "webp", "bmp", "pdf", "dtf", "svg", "eps", "emf", "dxf", "plt", "pes", "dst", "jef", "exp", "docx", "txt",
    ];

    fn titulos_e_ids(origen: &str, destinos: &[&str], q: &str) -> Vec<(&'static str, Vec<&'static str>)> {
        let o = opciones(destinos);
        secciones(por_id(origen).unwrap(), &o, q)
            .into_iter()
            .map(|(t, v)| (t, v.iter().map(|o| o.formato.id).collect()))
            .collect()
    }

    #[test]
    fn para_estampar_segun_el_origen_sin_repetir() {
        for (origen, esperado) in [
            ("png", &["dtf", "svg", "eps", "dxf", "plt"][..]),
            ("svg", &["dtf", "eps", "dxf", "plt"]),
            ("pes", &["dtf", "svg", "eps", "pdf", "dxf", "plt"]),
            ("pdf", &["dtf", "svg", "eps", "dxf", "plt"]),
        ] {
            let destinos: Vec<_> = TODOS.iter().copied().filter(|d| *d != origen).collect();
            let s = titulos_e_ids(origen, &destinos, "");
            assert_eq!(s[0].0, "Los más usados", "{origen}");
            assert_eq!((s[1].0, &s[1].1[..]), (ESTAMPAR, esperado), "{origen}");
            let mut todos: Vec<_> = s.iter().flat_map(|s| s.1.clone()).collect();
            assert_eq!(todos.len(), destinos.len(), "{origen}: no falta ni se repite ninguno");
            todos.sort();
            todos.dedup();
            assert_eq!(todos.len(), destinos.len(), "{origen}");
        }
        // Solo lo que se ofrece, y nada de esto para un documento o un audio.
        assert_eq!(titulos_e_ids("png", &["jpg", "eps"], "")[1], (ESTAMPAR, vec!["eps"]));
        for origen in ["docx", "mp3"] {
            assert!(titulos_e_ids(origen, &["pdf", "svg", "dtf"], "").iter().all(|s| s.0 != ESTAMPAR), "{origen}");
        }
    }

    #[test]
    fn busca_por_palabras_del_oficio() {
        let imprimir: &[&str] = &["dtf", "eps", "pdf", "svg"];
        let cortar: &[&str] = &["dxf", "plt", "svg"];
        let bordar: &[&str] = &["dst", "exp", "jef", "pes"];
        for (palabras, esperado) in [
            (
                &["estampar", "Estampado", "ESTAMPADOS", "serigrafía", "serigrafia", "sublimación", "camiseta", "playera", "polera", "remera", "tela", "imprenta"][..],
                imprimir,
            ),
            (&["vinil", "vinilo", "corte", "CORTAR", "plotter"], cortar),
            (&["bordado", "bordar", "puntadas"], bordar),
        ] {
            for q in palabras {
                let mut ids: Vec<_> = titulos_e_ids("png", &TODOS, q).into_iter().flat_map(|s| s.1).collect();
                ids.sort();
                assert_eq!(ids, esperado, "{q}");
            }
        }
    }

    #[test]
    fn tamanos() {
        assert_eq!(tamano_legible(1), "1 byte");
        assert_eq!(tamano_legible(2_400_000), "2,3 MB");
        assert_eq!(tamano_legible(15 * 1024), "15 KB");
    }
}

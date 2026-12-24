//! Contrato entre el conversor y los motores. Sumar un motor es implementar `Motor`.
use crate::{Error, Formato, Result};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, atomic::{AtomicBool, Ordering}},
};

/// Lo que comparte toda una conversión.
pub struct Contexto {
    /// Carpeta `motores/` con los programas externos.
    pub motores: PathBuf,
    pub cancelar: Arc<AtomicBool>,
    /// Avance de 0.0 a 1.0; `None` cuando el motor no puede saberlo.
    pub progreso: Box<dyn Fn(Option<f32>) + Send + Sync>,
}

impl Contexto {
    pub fn comprobar_cancelacion(&self) -> Result<()> {
        if self.cancelar.load(Ordering::Relaxed) { Err(Error::Cancelado) } else { Ok(()) }
    }

    /// Ruta de un programa dentro de `motores/`, o error si falta.
    pub fn programa(&self, relativa: &str) -> Result<PathBuf> {
        let p = self.motores.join(relativa);
        if p.is_file() { Ok(p) } else { Err(Error::MotorAusente(relativa.into())) }
    }
}

pub struct Trabajo<'a> {
    /// Archivo real de la persona. Solo lectura, siempre.
    pub origen: &'a Path,
    pub de: &'static Formato,
    pub a: &'static Formato,
    /// Carpeta vacía donde dejar los resultados y nada más.
    pub salida: &'a Path,
    /// Carpeta vacía para archivos intermedios.
    pub auxiliar: &'a Path,
}

impl Trabajo<'_> {
    /// Copia el original a `auxiliar/entrada.<ext>`. Evita que nombres con `[`, `%` o `:`
    /// confundan a un motor y protege el original. No usar con audio ni video, que pesan mucho.
    pub fn copia_segura(&self) -> Result<PathBuf> {
        let destino = self.auxiliar.join(format!("entrada.{}", self.de.id));
        fs::copy(self.origen, &destino)?;
        // La copia hereda "solo lectura" y eso impediría borrarla después.
        let mut p = fs::metadata(&destino)?.permissions();
        if p.readonly() {
            #[allow(clippy::permissions_set_readonly_false)]
            p.set_readonly(false);
            fs::set_permissions(&destino, p)?;
        }
        Ok(destino)
    }

    /// `salida/resultado.<ext>`, para motores que producen un solo archivo.
    pub fn archivo_salida(&self) -> PathBuf {
        self.salida.join(format!("resultado.{}", self.a.extension()))
    }
}

pub trait Motor: Send + Sync {
    fn convierte(&self, de: &Formato, a: &Formato) -> bool;

    /// Deja uno o más archivos en `t.salida` y comprueba que sean válidos antes de volver.
    /// Si hay varios (páginas de un PDF), sus nombres deben ordenar bien alfabéticamente.
    fn convertir(&self, t: &Trabajo, ctx: &Contexto) -> Result<()>;
}

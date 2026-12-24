//! LibreOffice: documentos, hojas y presentaciones.
use crate::{Contexto, Formato, Motor, Result, Trabajo};

pub struct Oficina;

impl Motor for Oficina {
    fn convierte(&self, _de: &Formato, _a: &Formato) -> bool {
        false
    }

    fn convertir(&self, _t: &Trabajo, _ctx: &Contexto) -> Result<()> {
        unreachable!("todavía no convierte nada")
    }
}

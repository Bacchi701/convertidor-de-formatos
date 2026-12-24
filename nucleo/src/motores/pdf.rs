//! PDFium: PDF a imagen y a texto.
use crate::{Contexto, Formato, Motor, Result, Trabajo};

pub struct Pdf;

impl Motor for Pdf {
    fn convierte(&self, _de: &Formato, _a: &Formato) -> bool {
        false
    }

    fn convertir(&self, _t: &Trabajo, _ctx: &Contexto) -> Result<()> {
        unreachable!("todavía no convierte nada")
    }
}

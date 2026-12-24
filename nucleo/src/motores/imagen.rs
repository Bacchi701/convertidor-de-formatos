//! ImageMagick: imágenes entre sí e imagen a PDF.
use crate::{Contexto, Formato, Motor, Result, Trabajo};

pub struct Imagen;

impl Motor for Imagen {
    fn convierte(&self, _de: &Formato, _a: &Formato) -> bool {
        false
    }

    fn convertir(&self, _t: &Trabajo, _ctx: &Contexto) -> Result<()> {
        unreachable!("todavía no convierte nada")
    }
}

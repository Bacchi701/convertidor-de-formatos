//! tar de Windows (bsdtar): comprimidos.
use crate::{Contexto, Formato, Motor, Result, Trabajo};

pub struct Comprimidos;

impl Motor for Comprimidos {
    fn convierte(&self, _de: &Formato, _a: &Formato) -> bool {
        false
    }

    fn convertir(&self, _t: &Trabajo, _ctx: &Contexto) -> Result<()> {
        unreachable!("todavía no convierte nada")
    }
}

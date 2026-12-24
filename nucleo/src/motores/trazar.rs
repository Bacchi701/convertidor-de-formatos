//! vtracer: convierte una imagen en dibujo vectorial, y un dibujo en contornos de corte.
use crate::{Contexto, Formato, Motor, Result, Trabajo};

pub struct Trazar;

impl Motor for Trazar {
    fn convierte(&self, _de: &Formato, _a: &Formato) -> bool {
        false
    }

    fn convertir(&self, _t: &Trabajo, _ctx: &Contexto) -> Result<()> {
        unreachable!("todavía no convierte nada")
    }
}

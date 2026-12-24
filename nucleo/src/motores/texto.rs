//! Pandoc: Markdown, HTML, EPUB y LaTeX.
use crate::{Contexto, Formato, Motor, Result, Trabajo};

pub struct Texto;

impl Motor for Texto {
    fn convierte(&self, _de: &Formato, _a: &Formato) -> bool {
        false
    }

    fn convertir(&self, _t: &Trabajo, _ctx: &Contexto) -> Result<()> {
        unreachable!("todavía no convierte nada")
    }
}

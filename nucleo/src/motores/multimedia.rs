//! FFmpeg: audio y video.
use crate::{Contexto, Formato, Motor, Result, Trabajo};

pub struct Multimedia;

impl Motor for Multimedia {
    fn convierte(&self, _de: &Formato, _a: &Formato) -> bool {
        false
    }

    fn convertir(&self, _t: &Trabajo, _ctx: &Contexto) -> Result<()> {
        unreachable!("todavía no convierte nada")
    }
}

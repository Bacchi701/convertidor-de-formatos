//! Un archivo por motor. El orden importa: gana el primero que sepa hacer la conversión.
use crate::Motor;

mod comprimidos;
mod imagen;
mod multimedia;
mod oficina;
mod pdf;
mod texto;

pub fn todos() -> Vec<Box<dyn Motor>> {
    vec![
        Box::new(pdf::Pdf),
        Box::new(imagen::Imagen),
        Box::new(multimedia::Multimedia),
        Box::new(texto::Texto),
        Box::new(oficina::Oficina),
        Box::new(comprimidos::Comprimidos),
    ]
}

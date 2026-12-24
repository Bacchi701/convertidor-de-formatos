//! Un archivo por motor. El orden importa: gana el primero que sepa hacer la conversión.
use crate::Motor;

mod bordado;
mod comprimidos;
mod digitalizar;
mod imagen;
mod multimedia;
mod oficina;
mod pdf;
mod texto;
mod trazar;
mod vectorial;

pub fn todos() -> Vec<Box<dyn Motor>> {
    vec![
        Box::new(pdf::Pdf),
        Box::new(bordado::Bordado),
        Box::new(digitalizar::Digitalizar),
        Box::new(trazar::Trazar),
        Box::new(vectorial::Vectorial),
        Box::new(imagen::Imagen),
        Box::new(multimedia::Multimedia),
        Box::new(texto::Texto),
        Box::new(oficina::Oficina),
        Box::new(comprimidos::Comprimidos),
    ]
}

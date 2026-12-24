//! Lógica del convertidor. No conoce la ventana.
pub mod conversion;
pub mod deteccion;
pub mod error;
pub mod formato;
pub mod motor;
pub mod motores;
pub mod proceso;

pub use conversion::{Conversor, Resultado};
pub use deteccion::detectar;
pub use error::{Error, Result};
pub use formato::{Familia, Formato, por_id};
pub use motor::{Contexto, Motor, OpcionesBordado, Trabajo};

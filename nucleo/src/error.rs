use std::io;

pub type Result<T> = std::result::Result<T, Error>;

/// El texto de `Display` se muestra tal cual a la persona: sin jerga.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Conversión cancelada.")]
    Cancelado,
    #[error("No reconozco este tipo de archivo.")]
    NoReconocido,
    #[error("Este archivo tiene contraseña. Quítala antes de convertirlo.")]
    ConContrasena,
    #[error("{0}")]
    FormatoCerrado(&'static str),
    #[error("El archivo está vacío.")]
    Vacio,
    #[error("No se puede convertir de {0} a {1}.")]
    SinConversion(&'static str, &'static str),
    #[error("Falta una parte del programa ({0}). Vuelve a instalarlo.")]
    MotorAusente(String),
    /// `mensaje` es para la persona; `detalle`, para diagnosticar.
    #[error("{mensaje}")]
    Motor { mensaje: String, detalle: String },
    #[error("El resultado no pasó la comprobación, así que no se guardó. Tu archivo original sigue intacto.")]
    ResultadoInvalido(String),
    #[error("{}", explicar_io(.0))]
    Io(#[from] io::Error),
}

impl Error {
    pub fn motor(mensaje: impl Into<String>, detalle: impl Into<String>) -> Self {
        Self::Motor { mensaje: mensaje.into(), detalle: detalle.into() }
    }

    /// Texto técnico para el botón "Ver detalle".
    pub fn detalle(&self) -> Option<String> {
        match self {
            Self::Motor { detalle, .. } | Self::ResultadoInvalido(detalle) => Some(detalle.clone()),
            Self::Io(e) => Some(e.to_string()),
            _ => None,
        }
        .filter(|d| !d.trim().is_empty())
    }
}

fn explicar_io(e: &io::Error) -> String {
    match e.kind() {
        io::ErrorKind::NotFound => "No encuentro el archivo. ¿Se movió o se borró?".into(),
        io::ErrorKind::PermissionDenied => {
            "Windows no me deja leer o guardar ahí. Prueba con otra carpeta.".into()
        }
        io::ErrorKind::StorageFull => "No queda espacio en el disco.".into(),
        // 32: otro programa tiene el archivo abierto.
        _ if e.raw_os_error() == Some(32) => {
            "Otro programa está usando el archivo. Ciérralo y vuelve a intentarlo.".into()
        }
        _ => "No se pudo leer o guardar el archivo.".into(),
    }
}

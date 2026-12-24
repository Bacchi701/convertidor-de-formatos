//! Datos de las opciones de bordado y de la vista previa, sin nada de dibujo.
use crate::estado::Id;
use nucleo::{Formato, OpcionesBordado, por_id};
use std::{path::PathBuf, sync::Arc};

/// Color de la tela sobre la que se muestra la vista previa: claro, pero deja ver el hilo blanco.
pub const TELA: [u8; 3] = [0xD6, 0xD2, 0xC9];

/// Cuánto cambian el ancho los botones: 0,5 cm.
const PASO_MM: f32 = 5.0;

/// Lo que la persona decidió para un grupo. El ancho se guarda también tal como lo escribió.
#[derive(Debug, Clone, PartialEq)]
pub struct Ajuste {
    pub opciones: OpcionesBordado,
    pub texto_ancho: String,
}

impl Default for Ajuste {
    fn default() -> Self {
        let opciones = OpcionesBordado::default();
        Self { opciones, texto_ancho: ancho_en_cm(opciones.ancho_mm) }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Cambio {
    Escribir(String),
    /// Al salir del campo se deja el número con su forma normal.
    TerminarDeEscribir,
    PasoDeAncho(i8),
    PasoDeColores(i8),
    Fondo(bool),
}

impl Ajuste {
    pub fn ancho_valido(&self) -> bool {
        leer_ancho(&self.texto_ancho).is_some()
    }

    pub fn aplicar(&mut self, cambio: Cambio) {
        match cambio {
            Cambio::Escribir(texto) => {
                if let Some(mm) = leer_ancho(&texto) {
                    self.opciones.ancho_mm = mm;
                }
                self.texto_ancho = texto;
            }
            Cambio::TerminarDeEscribir => {
                if self.ancho_valido() {
                    self.texto_ancho = ancho_en_cm(self.opciones.ancho_mm);
                }
            }
            Cambio::PasoDeAncho(sentido) => {
                // Lleva al siguiente medio centímetro, también desde un número como 7,3.
                let pasos = self.opciones.ancho_mm / PASO_MM;
                let pasos = if sentido > 0 { pasos.floor() + 1.0 } else { pasos.ceil() - 1.0 };
                let limites = OpcionesBordado::ANCHO_MM;
                self.opciones.ancho_mm = (pasos * PASO_MM).clamp(*limites.start(), *limites.end());
                self.texto_ancho = ancho_en_cm(self.opciones.ancho_mm);
            }
            Cambio::PasoDeColores(sentido) => {
                let limites = OpcionesBordado::COLORES;
                self.opciones.colores =
                    self.opciones.colores.saturating_add_signed(sentido).clamp(*limites.start(), *limites.end());
            }
            Cambio::Fondo(quitar) => self.opciones.quitar_fondo = quitar,
        }
    }
}

/// Centímetros escritos por la persona, con coma o punto, a milímetros. `None` si no sirve.
pub fn leer_ancho(texto: &str) -> Option<f32> {
    let limpio = texto.trim().to_lowercase();
    let limpio = limpio.strip_suffix("cm").unwrap_or(&limpio).trim().replace(',', ".");
    // `parse` también acepta "inf" o "1e1", que aquí no son medidas.
    if !limpio.chars().all(|c| c.is_ascii_digit() || c == '.') {
        return None;
    }
    let mm = (limpio.parse::<f32>().ok()? * 10.0).round();
    OpcionesBordado::ANCHO_MM.contains(&mm).then_some(mm)
}

/// "10", "7,5".
pub fn ancho_en_cm(mm: f32) -> String {
    let texto = format!("{:.1}", mm / 10.0);
    texto.strip_suffix(".0").unwrap_or(&texto).replace('.', ",")
}

/// DST, EXP y U01 no guardan colores: la vista se hace en PES para que se vean los del dibujo.
/// PLT no se puede volver a leer: su vista se hace en DXF, que tiene los mismos contornos.
pub fn formato_de_vista(a: &'static Formato) -> &'static Formato {
    let igual = match a.id {
        "dst" | "exp" | "u01" => "pes",
        "plt" => "dxf",
        _ => return a,
    };
    por_id(igual).unwrap_or(a)
}

/// La imagen lista para mostrar, con el color ya multiplicado por la transparencia.
#[derive(Debug)]
pub struct Imagen {
    pub ancho: usize,
    pub alto: usize,
    pub rgba: Vec<u8>,
    /// Alto dividido por ancho de lo bordado; `None` si no se puede saber.
    pub proporcion: Option<f32>,
}

impl Imagen {
    /// "10 × 7,4 cm", o solo el ancho si el alto no se puede saber.
    pub fn medida(&self, ancho_mm: f32) -> String {
        match self.proporcion {
            Some(p) => format!("{} × {} cm", ancho_en_cm(ancho_mm), ancho_en_cm(ancho_mm * p)),
            None => format!("{} cm de ancho", ancho_en_cm(ancho_mm)),
        }
    }
}

#[derive(Debug, Clone)]
pub enum Vista {
    Calculando(Option<f32>),
    Lista(Arc<Imagen>),
    Fallo(String),
}

/// La última vista previa pedida.
#[derive(Debug, Clone)]
pub struct Previa {
    /// Distingue las respuestas atrasadas del trabajador.
    pub num: u64,
    pub origen: &'static str,
    pub archivo: Id,
    pub a: &'static Formato,
    pub opciones: OpcionesBordado,
    pub abierta: bool,
    pub vista: Vista,
}

/// Lo que se le pide al trabajador.
#[derive(Debug, Clone)]
pub struct Pedido {
    pub num: u64,
    pub origen: PathBuf,
    pub a: &'static Formato,
    pub opciones: OpcionesBordado,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lee_el_ancho_con_coma_o_punto() {
        for (texto, mm) in [("7,5", 75.0), ("7.5", 75.0), (" 10 ", 100.0), ("10 cm", 100.0), ("1", 10.0), ("40", 400.0), ("7,", 70.0)] {
            assert_eq!(leer_ancho(texto), Some(mm), "{texto}");
        }
        for texto in ["", "  ", "0", "0,9", "40,1", "400", "-5", "diez", "7,5,1", "inf", "NaN", "1e1", "cm"] {
            assert_eq!(leer_ancho(texto), None, "{texto}");
        }
    }

    #[test]
    fn escribe_el_ancho_con_coma() {
        assert_eq!(ancho_en_cm(100.0), "10");
        assert_eq!(ancho_en_cm(75.0), "7,5");
        assert_eq!(ancho_en_cm(73.6), "7,4");
    }

    #[test]
    fn los_botones_avanzan_de_medio_en_medio_y_respetan_los_limites() {
        let mut a = Ajuste::default();
        a.aplicar(Cambio::Escribir("7,3".into()));
        a.aplicar(Cambio::PasoDeAncho(1));
        assert_eq!(a.texto_ancho, "7,5");
        a.aplicar(Cambio::Escribir("7,3".into()));
        a.aplicar(Cambio::PasoDeAncho(-1));
        assert_eq!(a.texto_ancho, "7");
        a.aplicar(Cambio::Escribir("40".into()));
        a.aplicar(Cambio::PasoDeAncho(1));
        assert_eq!(a.opciones.ancho_mm, 400.0);
        // Un texto que no sirve no cambia la medida, y los botones lo arreglan.
        a.aplicar(Cambio::Escribir("abc".into()));
        assert!(!a.ancho_valido());
        a.aplicar(Cambio::TerminarDeEscribir);
        assert_eq!(a.texto_ancho, "abc");
        a.aplicar(Cambio::PasoDeAncho(-1));
        assert_eq!(a.texto_ancho, "39,5");
        for _ in 0..20 {
            a.aplicar(Cambio::PasoDeColores(1));
        }
        assert_eq!(a.opciones.colores, 12);
        for _ in 0..20 {
            a.aplicar(Cambio::PasoDeColores(-1));
        }
        assert_eq!(a.opciones.colores, 1);
    }

    #[test]
    fn la_vista_usa_un_formato_que_se_pueda_volver_a_leer() {
        for (a, vista) in [("plt", "dxf"), ("dxf", "dxf"), ("dst", "pes"), ("exp", "pes"), ("jef", "jef")] {
            assert_eq!(formato_de_vista(por_id(a).unwrap()).id, vista, "{a}");
        }
    }

    #[test]
    fn la_medida_solo_dice_el_alto_si_se_sabe() {
        let mut i = Imagen { ancho: 1, alto: 1, rgba: vec![0; 4], proporcion: Some(0.74) };
        assert_eq!(i.medida(100.0), "10 × 7,4 cm");
        i.proporcion = None;
        assert_eq!(i.medida(75.0), "7,5 cm de ancho");
    }
}

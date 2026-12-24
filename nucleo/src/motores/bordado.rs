//! pystitch: bordados entre sí y su vista como dibujo.
use crate::{Contexto, Error, Formato, Motor, Result, Trabajo, formato::Familia, proceso};
use std::{fs, path::Path, process::Command};

pub struct Bordado;

/// El motor completo está en Python; va dentro del programa para que no se pueda perder.
const GUION: &str = include_str!("bordado.py");

/// Faltan los que solo se pueden leer. QCC no está: no distingue saltos de puntadas ni colores,
/// así que al escribirlo se coserían líneas donde no las hay.
pub(super) const ESCRIBE: [&str; 10] = ["pes", "dst", "jef", "exp", "vp3", "xxx", "sew", "pec", "u01", "tbf"];

impl Motor for Bordado {
    fn convierte(&self, de: &Formato, a: &Formato) -> bool {
        de.familia == Familia::Bordado && de.id != a.id && (a.id == "svg" || ESCRIBE.contains(&a.id))
    }

    fn convertir(&self, t: &Trabajo, ctx: &Contexto) -> Result<()> {
        let entrada = t.copia_segura()?;
        pasar(ctx, t.auxiliar, t.de.id, t.a.id, &entrada, &t.archivo_salida())
    }
}

/// Convierte `entrada` con bordado.py, que además relee lo escrito y lo compara.
pub(super) fn pasar(ctx: &Contexto, auxiliar: &Path, de: &str, a: &str, entrada: &Path, salida: &Path) -> Result<()> {
    let python = ctx.programa("bordado/python.exe")?;
    let guion = auxiliar.join("bordado.py");
    fs::write(&guion, GUION)?;
    let mut cmd = Command::new(python);
    cmd.args(["-I", "-B", "-X", "utf8"])
        .arg(std::path::absolute(guion)?)
        .args([de, a])
        .arg(std::path::absolute(entrada)?)
        .arg(std::path::absolute(salida)?);
    let s = proceso::ejecutar(&mut cmd, ctx)?;
    match s.codigo {
        Some(0) if salida.is_file() => Ok(()),
        Some(2) => Err(Error::motor("Este bordado está dañado o no es del tipo que dice ser.", s.stderr)),
        Some(3) => Err(Error::motor(s.stdout.trim(), s.stderr)),
        Some(4) => Err(Error::ResultadoInvalido(s.stderr)),
        _ => Err(Error::motor("No pude convertir este bordado.", format!("código {:?}\n{}", s.codigo, s.stderr))),
    }
}

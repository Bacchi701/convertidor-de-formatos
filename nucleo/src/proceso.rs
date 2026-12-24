//! Ejecuta programas externos sin mostrar consola y permite cancelarlos.
use crate::{Contexto, Error, Result};
use std::{
    io::{BufRead, BufReader, Read},
    os::windows::process::CommandExt,
    process::{Child, Command, Stdio},
    thread,
    time::Duration,
};

const SIN_VENTANA: u32 = 0x0800_0000;
const MAX_TEXTO: usize = 64 * 1024;

pub struct Salida {
    pub codigo: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

impl Salida {
    pub fn bien(&self) -> bool {
        self.codigo == Some(0)
    }

    /// Error con `mensaje` para la persona si el programa falló.
    pub fn exigir(self, mensaje: &str) -> Result<Self> {
        if self.bien() { Ok(self) } else { Err(Error::motor(mensaje, format!("código {:?}\n{}", self.codigo, self.stderr))) }
    }
}

pub fn ejecutar(cmd: &mut Command, ctx: &Contexto) -> Result<Salida> {
    ejecutar_con(cmd, ctx, |_| {})
}

/// Como `ejecutar`, entregando cada línea de stdout según llega (sirve para el progreso).
pub fn ejecutar_con(cmd: &mut Command, ctx: &Contexto, mut linea: impl FnMut(&str) + Send) -> Result<Salida> {
    ctx.comprobar_cancelacion()?;
    let mut hijo = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(SIN_VENTANA)
        .spawn()?;
    let out = hijo.stdout.take().expect("stdout con tubería");
    let mut err = hijo.stderr.take().expect("stderr con tubería");

    thread::scope(|s| {
        let h_out = s.spawn(move || {
            let mut texto = String::new();
            let mut lector = BufReader::new(out);
            let mut buf = Vec::new();
            while matches!(lector.read_until(b'\n', &mut buf), Ok(n) if n > 0) {
                let l = String::from_utf8_lossy(&buf);
                linea(l.trim_end());
                if texto.len() < MAX_TEXTO {
                    texto.push_str(&l);
                }
                buf.clear();
            }
            texto
        });
        let h_err = s.spawn(move || {
            // Se vacía siempre: un tubo lleno dejaría al programa bloqueado. Se guarda el final.
            let (mut fin, mut buf) = (Vec::new(), [0u8; 8192]);
            while let Ok(n) = err.read(&mut buf) {
                if n == 0 { break }
                fin.extend_from_slice(&buf[..n]);
                if fin.len() > 2 * MAX_TEXTO {
                    fin.drain(..fin.len() - MAX_TEXTO);
                }
            }
            String::from_utf8_lossy(&fin).into_owned()
        });
        let estado = loop {
            match hijo.try_wait() {
                Ok(Some(e)) => break Ok(e),
                Ok(None) if ctx.comprobar_cancelacion().is_err() => {
                    terminar(&mut hijo);
                    break Err(Error::Cancelado);
                }
                Ok(None) => thread::sleep(Duration::from_millis(25)),
                Err(e) => {
                    terminar(&mut hijo);
                    break Err(e.into());
                }
            }
        };
        let (stdout, stderr) = (h_out.join().unwrap_or_default(), h_err.join().unwrap_or_default());
        Ok(Salida { codigo: estado?.code(), stdout, stderr })
    })
}

/// Cierra también los procesos hijos: `soffice` y otros lanzan el trabajo real aparte.
fn terminar(hijo: &mut Child) {
    let _ = Command::new("taskkill")
        .args(["/T", "/F", "/PID", &hijo.id().to_string()])
        .creation_flags(SIN_VENTANA)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    let _ = hijo.kill();
    let _ = hijo.wait();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{sync::{Arc, atomic::{AtomicBool, Ordering}}, time::Instant};

    fn ctx(c: &Arc<AtomicBool>) -> Contexto {
        Contexto { bordado: Default::default(), motores: "".into(), cancelar: c.clone(), progreso: Box::new(|_| {}) }
    }

    #[test]
    fn captura_salida_y_codigo() {
        let r = ejecutar(Command::new("cmd").args(["/C", "echo hola& exit 3"]), &ctx(&Default::default())).unwrap();
        assert_eq!((r.stdout.trim(), r.codigo), ("hola", Some(3)));
        assert!(r.exigir("falló").is_err());
    }

    #[test]
    fn cancelar_corta_tambien_a_los_hijos() {
        let c = Arc::new(AtomicBool::new(false));
        let c2 = c.clone();
        thread::spawn(move || { thread::sleep(Duration::from_millis(300)); c2.store(true, Ordering::Relaxed) });
        let t = Instant::now();
        let r = ejecutar(Command::new("cmd").args(["/C", "ping -n 30 127.0.0.1"]), &ctx(&c));
        assert!(matches!(r, Err(Error::Cancelado)));
        assert!(t.elapsed() < Duration::from_secs(5));
    }
}

//! Lo propio de Windows: dónde están los motores y cómo abrir un resultado.
use std::{
    env,
    ffi::OsString,
    io,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
};

/// `motores/` junto al programa; en desarrollo, en alguna carpeta superior.
pub fn carpeta_motores(exe: &Path) -> PathBuf {
    exe.ancestors()
        .skip(1)
        .map(|d| d.join("motores"))
        .find(|d| d.is_dir())
        .unwrap_or_else(|| exe.with_file_name("motores"))
}

/// Entre comillas siempre: el Explorador separa sus argumentos por comas.
/// Las rutas de Windows no pueden llevar comillas.
fn argumento(prefijo: &str, ruta: &Path) -> OsString {
    let mut a = OsString::from(prefijo);
    a.push("\"");
    a.push(ruta);
    a.push("\"");
    a
}

fn explorador(argumento: OsString) -> io::Result<()> {
    let windows = env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    Command::new(Path::new(&windows).join("explorer.exe")).raw_arg(argumento).spawn().map(drop)
}

/// Abre con el programa predeterminado.
pub fn abrir(ruta: &Path) -> io::Result<()> {
    explorador(argumento("", ruta))
}

/// Abre la carpeta con el archivo seleccionado.
pub fn mostrar(ruta: &Path) -> io::Result<()> {
    explorador(argumento("/select,", ruta))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn las_rutas_van_entre_comillas() {
        let p = Path::new("C:\\año, nuevo\\a b.pdf");
        assert_eq!(argumento("/select,", p), "/select,\"C:\\año, nuevo\\a b.pdf\"");
    }

    #[test]
    fn encuentra_los_motores_subiendo_carpetas() {
        let c = crate::pruebas::Carpeta::nueva();
        std::fs::create_dir_all(c.ruta().join("motores")).unwrap();
        let exe = c.ruta().join("target").join("debug").join("convertidor.exe");
        assert_eq!(carpeta_motores(&exe), c.ruta().join("motores"));
    }
}

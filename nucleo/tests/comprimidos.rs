//! Comprimidos: todas las parejas, nombres raros, carpetas vacías y archivos hostiles.
mod comun;

use nucleo::{Conversor, Error, detectar, por_id};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

const SALIDAS: [&str; 5] = ["zip", "7z", "tar", "tar.gz", "tar.xz"];

// Los ZIP se crean y se abren con .NET, que no comparte código con el motor.
fn powershell(guion: &str, variables: &[(&str, &Path)]) {
    let mut c = Command::new("powershell");
    c.args(["-NoProfile", "-NonInteractive", "-Command"])
        .arg(format!("$ErrorActionPreference='Stop'; Add-Type -A System.IO.Compression.FileSystem; {guion}"));
    for (k, v) in variables {
        c.env(k, v);
    }
    let s = c.output().unwrap();
    assert!(s.status.success(), "{guion}\n{}", String::from_utf8_lossy(&s.stderr));
}

fn zip_de(carpeta: &Path, zip: &Path) {
    powershell(
        "[IO.Compression.ZipFile]::CreateFromDirectory($env:ORIGEN, $env:DESTINO)",
        &[("ORIGEN", carpeta), ("DESTINO", zip)],
    );
}

fn abrir_zip(zip: &Path, carpeta: &Path) {
    powershell(
        "[IO.Compression.ZipFile]::ExtractToDirectory($env:ORIGEN, $env:DESTINO)",
        &[("ORIGEN", zip), ("DESTINO", carpeta)],
    );
}

/// Ruta relativa → contenido (`None` en las carpetas).
fn arbol(raiz: &Path) -> BTreeMap<String, Option<Vec<u8>>> {
    fn andar(raiz: &Path, d: &Path, m: &mut BTreeMap<String, Option<Vec<u8>>>) {
        for e in fs::read_dir(d).unwrap() {
            let p = e.unwrap().path();
            let r = p.strip_prefix(raiz).unwrap().to_string_lossy().replace('\\', "/");
            if p.is_dir() {
                m.insert(r, None);
                andar(raiz, &p, m);
            } else {
                m.insert(r, Some(fs::read(&p).unwrap()));
            }
        }
    }
    let mut m = BTreeMap::new();
    andar(raiz, raiz, &mut m);
    m
}

fn muestra(dir: &Path) -> PathBuf {
    let c = dir.join("muestra");
    fs::create_dir_all(c.join("Carpeta ü 中/vacía")).unwrap();
    fs::create_dir_all(c.join("solo vacía")).unwrap();
    fs::write(c.join("ñandú á 😀.txt"), "canción\n").unwrap();
    fs::write(c.join("Carpeta ü 中/mi [1] 100% ñ.bin"), (0..300_000u32).map(|i| (i * 7 % 251) as u8).collect::<Vec<_>>()).unwrap();
    fs::write(c.join("Carpeta ü 中/cero.dat"), []).unwrap();
    c
}

fn convertir(origen: &Path, a: &str, carpeta: &Path) -> nucleo::Result<PathBuf> {
    Conversor::default().convertir(origen, por_id(a).unwrap(), carpeta, &comun::ctx()).map(|r| r.ruta)
}

#[test]
fn todas_las_parejas_conservan_nombres_contenido_y_carpetas_vacias() {
    let d = tempfile::tempdir().unwrap();
    let c = muestra(d.path());
    let esperado = arbol(&c);
    let zip = d.path().join("base ñ 😀.zip");
    zip_de(&c, &zip);

    // Una entrada de cada formato, fabricada desde el ZIP.
    let mut entradas = vec![zip.clone()];
    for a in &SALIDAS[1..] {
        let r = comun::convertir(&zip, a, &d.path().join("entradas"));
        entradas.push(r.ruta);
    }
    std::thread::scope(|s| {
        for (i, origen) in entradas.iter().enumerate() {
            let (d, esperado) = (&d, &esperado);
            s.spawn(move || {
                let de = detectar(origen).unwrap();
                assert_eq!(de.id, SALIDAS[i]);
                for a in SALIDAS.iter().filter(|a| **a != de.id) {
                    let dir = d.path().join(format!("{i}-{a}"));
                    let r = comun::convertir(origen, a, &dir).ruta;
                    assert_eq!(detectar(&r).unwrap().id, *a, "{} -> {a}", de.id);
                    let z = if *a == "zip" { r } else { comun::convertir(&r, "zip", &dir.join("vuelta")).ruta };
                    let abierto = dir.join("abierto");
                    abrir_zip(&z, &abierto);
                    assert_eq!(&arbol(&abierto), esperado, "{} -> {a}", de.id);
                }
            });
        }
    });
}

/// `tar.exe` de Windows lee lo que produce el motor (con nombres que él sí admite).
#[test]
fn tar_de_windows_abre_los_resultados() {
    let d = tempfile::tempdir().unwrap();
    let c = d.path().join("c");
    fs::create_dir_all(c.join("año/vacía")).unwrap();
    fs::write(c.join("año/canción.txt"), "hola").unwrap();
    let zip = d.path().join("a.zip");
    zip_de(&c, &zip);
    let tar = Path::new(&std::env::var("SystemRoot").unwrap()).join("System32/tar.exe");
    for a in &SALIDAS[1..] {
        let r = comun::convertir(&zip, a, &d.path().join(a)).ruta;
        let x = d.path().join(format!("x-{a}"));
        fs::create_dir(&x).unwrap();
        assert!(Command::new(&tar).arg("-xf").arg(&r).arg("-C").arg(&x).status().unwrap().success(), "{a}");
        assert_eq!(arbol(&x), arbol(&c), "{a}");
    }
}

// --- archivos fabricados a mano -------------------------------------------------------------

fn crc32(d: &[u8]) -> u32 {
    !d.iter().fold(!0u32, |mut c, &b| {
        c ^= u32::from(b);
        for _ in 0..8 {
            c = (c >> 1) ^ (0xedb8_8320 & (c & 1).wrapping_neg());
        }
        c
    })
}

fn zip_a_mano(nombre: &[u8], datos: &[u8], banderas: u16) -> Vec<u8> {
    let comun = |v: &mut Vec<u8>| {
        v.extend(20u16.to_le_bytes());
        v.extend(banderas.to_le_bytes());
        v.extend([0; 6]); // sin comprimir, sin fecha
        v.extend(crc32(datos).to_le_bytes());
        v.extend((datos.len() as u32).to_le_bytes());
        v.extend((datos.len() as u32).to_le_bytes());
        v.extend((nombre.len() as u16).to_le_bytes());
        v.extend([0; 2]);
    };
    let mut v = b"PK\x03\x04".to_vec();
    comun(&mut v);
    v.extend(nombre);
    v.extend(datos);
    let central = v.len();
    v.extend(b"PK\x01\x02");
    v.extend(20u16.to_le_bytes());
    comun(&mut v);
    v.extend([0; 14]);
    v.extend(nombre);
    let largo = v.len() - central;
    v.extend(b"PK\x05\x06\0\0\0\0\x01\0\x01\0");
    v.extend((largo as u32).to_le_bytes());
    v.extend((central as u32).to_le_bytes());
    v.extend([0; 2]);
    v
}

fn tar_a_mano(nombre: &str, tipo: u8, enlace: &str, datos: &[u8]) -> Vec<u8> {
    let mut h = vec![0u8; 512];
    h[..nombre.len()].copy_from_slice(nombre.as_bytes());
    h[100..108].copy_from_slice(b"0000644\0");
    h[124..136].copy_from_slice(format!("{:011o}\0", datos.len()).as_bytes());
    h[136..148].copy_from_slice(b"00000000000\0");
    h[148..156].copy_from_slice(b"        ");
    h[156] = tipo;
    h[157..157 + enlace.len()].copy_from_slice(enlace.as_bytes());
    h[257..265].copy_from_slice(b"ustar\x0000");
    let suma: u32 = h.iter().map(|b| u32::from(*b)).sum();
    h[148..156].copy_from_slice(format!("{suma:06o}\0 ").as_bytes());
    h.extend(datos);
    h.resize(h.len().div_ceil(512) * 512 + 1024, 0);
    h
}

/// RAR 4 sin comprimir: no hay en el equipo ningún programa que cree RAR.
fn rar_a_mano(archivos: &[(&str, &[u8])]) -> Vec<u8> {
    fn bloque(tipo: u8, banderas: u16, resto: &[u8]) -> Vec<u8> {
        let mut b = vec![tipo];
        b.extend(banderas.to_le_bytes());
        b.extend((7 + resto.len() as u16).to_le_bytes());
        b.extend(resto);
        let mut v = (crc32(&b) as u16).to_le_bytes().to_vec();
        v.extend(b);
        v
    }
    let mut v = b"Rar!\x1a\x07\x00".to_vec();
    v.extend(bloque(0x73, 0, &[0; 6]));
    for (nombre, datos) in archivos {
        let mut r = Vec::new();
        r.extend((datos.len() as u32).to_le_bytes());
        r.extend((datos.len() as u32).to_le_bytes());
        r.push(2); // Windows
        r.extend(crc32(datos).to_le_bytes());
        r.extend(0x5021_0000u32.to_le_bytes());
        r.extend([20, 0x30]);
        r.extend((nombre.len() as u16).to_le_bytes());
        r.extend(0x20u32.to_le_bytes());
        r.extend(nombre.as_bytes());
        v.extend(bloque(0x74, 0x8000, &r));
        v.extend(*datos);
    }
    v.extend(bloque(0x7b, 0x4000, &[]));
    v
}

#[test]
fn rar_a_todos_los_formatos() {
    let d = tempfile::tempdir().unwrap();
    let rar = d.path().join("viejo.rar");
    fs::write(&rar, rar_a_mano(&[("uno.txt", b"primero"), ("sub\\dos.txt", b"segundo")])).unwrap();
    for a in SALIDAS {
        let r = comun::convertir(&rar, a, &d.path().join(a)).ruta;
        assert_eq!(detectar(&r).unwrap().id, a);
        let z = if a == "zip" { r } else { comun::convertir(&r, "zip", &d.path().join(format!("v-{a}"))).ruta };
        let x = d.path().join(format!("x-{a}"));
        abrir_zip(&z, &x);
        assert_eq!(fs::read(x.join("uno.txt")).unwrap(), b"primero");
        assert_eq!(fs::read(x.join("sub/dos.txt")).unwrap(), b"segundo");
    }
}

fn rechazado(nombre: &str, contenido: &[u8], frase: &str) {
    let d = tempfile::tempdir().unwrap();
    let o = d.path().join(nombre);
    fs::write(&o, contenido).unwrap();
    let salida = d.path().join("salida");
    let destino = if nombre.ends_with(".zip") { "tar" } else { "zip" };
    let e = convertir(&o, destino, &salida).expect_err(nombre);
    assert!(matches!(e, Error::Motor { .. }), "{nombre}: {e:?}");
    assert!(e.to_string().contains(frase), "{nombre}: {e} ({:?})", e.detalle());
    assert_eq!(fs::read_dir(&salida).unwrap().count(), 0, "{nombre} dejó restos");
}

#[test]
fn no_admite_rutas_que_se_escapan_ni_enlaces() {
    rechazado("sube.zip", &zip_a_mano(b"../fuera.txt", b"x", 0), "fuera de su carpeta");
    rechazado("absoluta.zip", &zip_a_mano(b"C:/Windows/x.txt", b"x", 0), "fuera de su carpeta");
    rechazado("sube.tar", &tar_a_mano("a/../../fuera.txt", b'0', "", b"x"), "fuera de su carpeta");
    rechazado("enlace.tar", &tar_a_mano("atajo", b'2', "C:/Windows", b""), "enlaces");
    rechazado("duro.tar", &tar_a_mano("duro", b'1', "../secreto", b""), "enlaces");
}

#[test]
fn contrasena_y_danados_no_dejan_nada() {
    rechazado("clave.zip", &zip_a_mano(b"a.txt", b"cifrado-de-mentira", 1), "contraseña");
    let bueno = zip_a_mano(b"a.txt", &[7u8; 5000], 0);
    rechazado("cortado.zip", &bueno[..bueno.len() / 2], "dañado");
    let tar = tar_a_mano("a.txt", b'0', "", &[7u8; 5000]);
    rechazado("cortado.tar", &tar[..2000], "dañado");
    rechazado("basura.tar.gz", &[0x1f, 0x8b, 8, 0, 1, 2, 3, 4, 5, 6, 7], "dañado");
    rechazado("basura.7z", b"7z\xbc\xaf\x27\x1c esto no es un comprimido de verdad", "dañado");
    // Declara casi 4 GB por archivo, pero trae 1 byte.
    let mut mentira = zip_a_mano(b"a.txt", b"x", 0);
    let central = mentira.windows(4).position(|v| v == b"PK\x01\x02").unwrap();
    for p in [22, central + 24] {
        mentira[p..p + 4].copy_from_slice(&0xfff0_0000u32.to_le_bytes());
    }
    let d = tempfile::tempdir().unwrap();
    let o = d.path().join("bomba.zip");
    fs::write(&o, mentira).unwrap();
    assert!(convertir(&o, "tar", &d.path().join("s")).is_err());
}

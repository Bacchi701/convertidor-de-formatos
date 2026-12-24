//! Comprimidos con el libarchive de Windows (`archiveint.dll`, el mismo que usa `tar.exe`).
//!
//! No se llama a `tar.exe` porque se cierra de golpe con nombres que no caben en la página de
//! códigos de Windows (emojis, chino...). Con la biblioteca, además, las entradas pasan de un
//! comprimido a otro sin extraerse al disco: nada puede escribirse fuera de la carpeta y no
//! importan los nombres que Windows no admite.
use crate::{Contexto, Error, Familia, Formato, Motor, Result, Trabajo};
use std::{
    ffi::{CStr, c_char, c_int, c_uint, c_void},
    fs::File,
    hash::{DefaultHasher, Hasher},
    io::{Read, Seek, SeekFrom, Write},
    os::windows::ffi::OsStrExt,
    path::Path,
    ptr,
    sync::OnceLock,
};

pub struct Comprimidos;

const SALIDAS: [&str; 5] = ["zip", "7z", "tar", "tar.gz", "tar.xz"];
const MARGEN_LIBRE: u64 = 64 * 1024 * 1024;

const M_DANADO: &str = "No pude abrir este comprimido. Puede que esté dañado o incompleto.";
const M_CLAVE: &str = "Este comprimido tiene contraseña. Quítala antes de convertirlo.";
const M_ESPACIO: &str = "El contenido de este comprimido no cabe en el disco. Libera espacio o guarda en otra unidad.";
const M_RUTAS: &str = "Este comprimido intenta guardar archivos fuera de su carpeta. Por seguridad no se convierte.";
const M_ENLACES: &str = "Este comprimido contiene enlaces o archivos especiales de Linux que no se pueden convertir con seguridad.";
const M_CREAR: &str = "No pude crear el comprimido.";

impl Motor for Comprimidos {
    fn convierte(&self, de: &Formato, a: &Formato) -> bool {
        de.familia == Familia::Comprimido && SALIDAS.contains(&a.id) && de.id != a.id
    }

    fn convertir(&self, t: &Trabajo, ctx: &Contexto) -> Result<()> {
        let lib = biblioteca()?;
        let destino = t.archivo_salida();

        // Primera pasada: nombres, contraseñas y tamaño total, antes de escribir nada.
        let mut total = 0u64;
        let mut lector = Lector::abrir(lib, t.origen, t.de.id)?;
        while let Some(e) = lector.siguiente()? {
            ctx.comprobar_cancelacion()?;
            total = total.saturating_add(e.tamano.unwrap_or(0));
        }
        drop(lector);
        let libre = espacio_libre(t.salida)?;
        if total.saturating_add(MARGEN_LIBRE) > libre {
            return Err(Error::motor(M_ESPACIO, format!("ocupa {total} bytes, hay {libre}")));
        }

        let originales = copiar(lib, t, ctx, &destino, total, libre)?;
        let copiados = inventario(lib, &destino, t.a.id, ctx)
            .map_err(|e| match e {
                Error::Cancelado => Error::Cancelado,
                e => Error::ResultadoInvalido(format!("no se puede releer: {}", e.detalle().unwrap_or_default())),
            })?;
        if originales != copiados {
            return Err(Error::ResultadoInvalido("el contenido del comprimido nuevo no coincide con el original".into()));
        }
        Ok(())
    }
}

/// Lo que identifica a una entrada: ruta, si es carpeta, tamaño y huella del contenido.
type Ficha = (String, bool, u64, u64);

fn copiar(lib: &Lib, t: &Trabajo, ctx: &Contexto, destino: &Path, total: u64, libre: u64) -> Result<Vec<Ficha>> {
    let mut lector = Lector::abrir(lib, t.origen, t.de.id)?;
    let mut escritor = Escritor::crear(lib, destino, t.a.id)?;
    let mut fichas = Vec::new();
    let mut hechos = 0u64;
    let mut buf = vec![0u8; 256 * 1024];
    while let Some(e) = lector.siguiente()? {
        ctx.comprobar_cancelacion()?;
        let mut huella = DefaultHasher::new();
        let mut tamano = 0u64;
        if e.carpeta {
            escritor.cabecera(&e, 0)?;
        } else if let Some(declarado) = e.tamano {
            escritor.cabecera(&e, declarado)?;
            loop {
                ctx.comprobar_cancelacion()?;
                let n = lector.leer(&mut buf)?;
                if n == 0 {
                    break;
                }
                tamano += n as u64;
                if tamano > declarado {
                    return Err(Error::motor(M_DANADO, format!("«{}» ocupa más de lo que declara", e.ruta)));
                }
                huella.write(&buf[..n]);
                escritor.datos(&buf[..n])?;
                hechos += n as u64;
                (ctx.progreso)((total > 0).then(|| (hechos as f32 / total as f32).min(1.0)));
            }
            if tamano != declarado {
                return Err(Error::motor(M_DANADO, format!("«{}» está incompleto", e.ruta)));
            }
        } else {
            // Sin tamaño declarado hay que leerlo entero antes de escribir la cabecera.
            let temporal = t.auxiliar.join("entrada.tmp");
            let mut f = File::options().read(true).write(true).create(true).truncate(true).open(&temporal)?;
            loop {
                ctx.comprobar_cancelacion()?;
                let n = lector.leer(&mut buf)?;
                if n == 0 {
                    break;
                }
                tamano += n as u64;
                if tamano.saturating_add(MARGEN_LIBRE) > libre {
                    return Err(Error::motor(M_ESPACIO, format!("«{}» no tiene fin conocido", e.ruta)));
                }
                huella.write(&buf[..n]);
                f.write_all(&buf[..n])?;
            }
            escritor.cabecera(&e, tamano)?;
            f.seek(SeekFrom::Start(0))?;
            loop {
                let n = f.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                escritor.datos(&buf[..n])?;
            }
        }
        fichas.push((e.ruta, e.carpeta, tamano, huella.finish()));
    }
    escritor.cerrar()?;
    fichas.sort();
    Ok(fichas)
}

fn inventario(lib: &Lib, ruta: &Path, id: &str, ctx: &Contexto) -> Result<Vec<Ficha>> {
    let mut lector = Lector::abrir(lib, ruta, id)?;
    let mut fichas = Vec::new();
    let mut buf = vec![0u8; 256 * 1024];
    while let Some(e) = lector.siguiente()? {
        let mut huella = DefaultHasher::new();
        let mut tamano = 0u64;
        if !e.carpeta {
            loop {
                ctx.comprobar_cancelacion()?;
                let n = lector.leer(&mut buf)?;
                if n == 0 {
                    break;
                }
                tamano += n as u64;
                huella.write(&buf[..n]);
            }
        }
        fichas.push((e.ruta, e.carpeta, tamano, huella.finish()));
    }
    fichas.sort();
    Ok(fichas)
}

/// Lo usan otros motores para revisar DOCX, ODT, XLSX y EPUB. `None` si no tiene esa entrada.
/// Corta a los 64 MB: basta para revisar un documento.
pub(super) fn entrada_zip(ruta: &Path, nombre: &str) -> Result<Option<Vec<u8>>> {
    let mut lector = Lector::abrir(biblioteca()?, ruta, "zip")?;
    while let Some(e) = lector.siguiente()? {
        if e.ruta == nombre {
            let mut v = Vec::new();
            let mut buf = vec![0u8; 64 * 1024];
            while v.len() < 64 * 1024 * 1024 {
                let n = lector.leer(&mut buf)?;
                if n == 0 {
                    break;
                }
                v.extend_from_slice(&buf[..n]);
            }
            return Ok(Some(v));
        }
    }
    Ok(None)
}

struct Entrada {
    ruta: String,
    carpeta: bool,
    tamano: Option<u64>,
    fecha: Option<i64>,
}

/// Quita `./` y barras sobrantes. `None` si la ruta intenta salir de la carpeta.
fn ruta_segura(cruda: &str) -> Option<String> {
    // Windows trata `\` como separador aunque en Linux sea una letra más.
    let r = cruda.replace('\\', "/");
    let b = r.as_bytes();
    if r.starts_with('/') || (b.len() > 1 && b[1] == b':' && b[0].is_ascii_alphabetic()) {
        return None;
    }
    let partes: Vec<&str> = r.split('/').filter(|p| !p.is_empty() && *p != ".").collect();
    // Windows ignora puntos y espacios finales: ".. " también subiría de carpeta.
    if partes.iter().any(|p| p.trim_end_matches([' ', '.']).is_empty() && p.starts_with("..")) {
        return None;
    }
    Some(partes.join("/"))
}

/// Nombres sin marca de codificación: casi siempre UTF-8 o la página de la consola en español (CP850).
fn texto_de_bytes(b: &[u8]) -> String {
    const ALTOS: &str = "ÇüéâäàåçêëèïîìÄÅÉæÆôöòûùÿÖÜø£Ø×ƒáíóúñÑªº¿®¬½¼¡«»░▒▓│┤ÁÂÀ©╣║╗╝¢¥┐└┴┬├─┼ãÃ╚╔╩╦╠═╬¤ðÐÊËÈıÍÎÏ┘┌█▄¦Ì▀ÓßÔÒõÕµþÞÚÛÙýÝ¯´\u{ad}±‗¾¶§÷¸°¨·¹³²■\u{a0}";
    match std::str::from_utf8(b) {
        Ok(s) => s.to_owned(),
        Err(_) => b
            .iter()
            .map(|&c| if c < 128 { c as char } else { ALTOS.chars().nth(c as usize - 128).unwrap_or('_') })
            .collect(),
    }
}

// ---------------------------------------------------------------------------------------------
// libarchive

type Arch = *mut c_void;
type Ent = *mut c_void;

const EOF: c_int = 1;
const AVISO: c_int = -20;
const IFMT: u16 = 0o170000;
const IFREG: u16 = 0o100000;
const IFDIR: u16 = 0o040000;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryExW(nombre: *const u16, archivo: *mut c_void, opciones: u32) -> *mut c_void;
    fn GetProcAddress(modulo: *mut c_void, nombre: *const c_char) -> *mut c_void;
    fn GetDiskFreeSpaceExW(carpeta: *const u16, libres: *mut u64, total: *mut u64, libres_total: *mut u64) -> i32;
}

macro_rules! funciones {
    ($($nombre:ident: fn($($t:ty),*) $(-> $r:ty)?;)*) => {
        struct Lib { $($nombre: unsafe extern "C" fn($($t),*) $(-> $r)?,)* }

        impl Lib {
            /// `modulo` debe ser libarchive: las firmas de arriba son las de `archive.h`.
            unsafe fn cargar(modulo: *mut c_void) -> Option<Self> {
                Some(Self { $($nombre: {
                    let n = concat!(stringify!($nombre), "\0");
                    // SAFETY: nombre terminado en cero; el puntero se comprueba antes de usarlo.
                    let p = unsafe { GetProcAddress(modulo, n.as_ptr().cast()) };
                    if p.is_null() { return None; }
                    // SAFETY: es la función de libarchive con esa firma.
                    unsafe { std::mem::transmute::<*mut c_void, unsafe extern "C" fn($($t),*) $(-> $r)?>(p) }
                },)* })
            }
        }
    };
}

funciones! {
    archive_error_string: fn(Arch) -> *const c_char;
    archive_read_new: fn() -> Arch;
    archive_read_free: fn(Arch) -> c_int;
    archive_read_support_format_zip_seekable: fn(Arch) -> c_int;
    archive_read_support_format_7zip: fn(Arch) -> c_int;
    archive_read_support_format_tar: fn(Arch) -> c_int;
    archive_read_support_format_gnutar: fn(Arch) -> c_int;
    archive_read_support_format_empty: fn(Arch) -> c_int;
    archive_read_support_format_rar: fn(Arch) -> c_int;
    archive_read_support_format_rar5: fn(Arch) -> c_int;
    archive_read_support_filter_gzip: fn(Arch) -> c_int;
    archive_read_support_filter_xz: fn(Arch) -> c_int;
    archive_read_set_read_callback: fn(Arch, unsafe extern "C" fn(Arch, *mut c_void, *mut *const u8) -> isize) -> c_int;
    archive_read_set_seek_callback: fn(Arch, unsafe extern "C" fn(Arch, *mut c_void, i64, c_int) -> i64) -> c_int;
    archive_read_set_callback_data: fn(Arch, *mut c_void) -> c_int;
    archive_read_open1: fn(Arch) -> c_int;
    archive_read_next_header: fn(Arch, *mut Ent) -> c_int;
    archive_read_data: fn(Arch, *mut u8, usize) -> isize;
    archive_entry_new: fn() -> Ent;
    archive_entry_free: fn(Ent);
    archive_entry_pathname: fn(Ent) -> *const c_char;
    archive_entry_pathname_utf8: fn(Ent) -> *const c_char;
    archive_entry_pathname_w: fn(Ent) -> *const u16;
    archive_entry_filetype: fn(Ent) -> u16;
    archive_entry_size: fn(Ent) -> i64;
    archive_entry_size_is_set: fn(Ent) -> c_int;
    archive_entry_mtime: fn(Ent) -> i64;
    archive_entry_mtime_is_set: fn(Ent) -> c_int;
    archive_entry_hardlink_w: fn(Ent) -> *const u16;
    archive_entry_hardlink: fn(Ent) -> *const c_char;
    archive_entry_is_encrypted: fn(Ent) -> c_int;
    archive_entry_update_pathname_utf8: fn(Ent, *const c_char) -> c_int;
    archive_entry_set_filetype: fn(Ent, c_uint);
    archive_entry_set_perm: fn(Ent, u16);
    archive_entry_set_size: fn(Ent, i64);
    archive_entry_set_mtime: fn(Ent, i64, i32);
    archive_write_new: fn() -> Arch;
    archive_write_free: fn(Arch) -> c_int;
    archive_write_set_format_zip: fn(Arch) -> c_int;
    archive_write_set_format_7zip: fn(Arch) -> c_int;
    archive_write_set_format_pax_restricted: fn(Arch) -> c_int;
    archive_write_add_filter_gzip: fn(Arch) -> c_int;
    archive_write_add_filter_xz: fn(Arch) -> c_int;
    archive_write_set_options: fn(Arch, *const c_char) -> c_int;
    archive_write_set_bytes_in_last_block: fn(Arch, c_int) -> c_int;
    archive_write_open: fn(Arch, *mut c_void, *const c_void, unsafe extern "C" fn(Arch, *mut c_void, *const u8, usize) -> isize, *const c_void) -> c_int;
    archive_write_header: fn(Arch, Ent) -> c_int;
    archive_write_data: fn(Arch, *const u8, usize) -> isize;
    archive_write_close: fn(Arch) -> c_int;
}

fn biblioteca() -> Result<&'static Lib> {
    static LIB: OnceLock<Option<Lib>> = OnceLock::new();
    LIB.get_or_init(|| {
        const SOLO_SYSTEM32: u32 = 0x800;
        let nombre = ancho(Path::new("archiveint.dll"));
        // SAFETY: cadena terminada en cero; solo se busca en System32.
        let m = unsafe { LoadLibraryExW(nombre.as_ptr(), ptr::null_mut(), SOLO_SYSTEM32) };
        // SAFETY: `m` es libarchive.
        if m.is_null() { None } else { unsafe { Lib::cargar(m) } }
    })
    .as_ref()
    .ok_or_else(|| Error::MotorAusente("archiveint.dll de Windows".into()))
}

fn ancho(p: &Path) -> Vec<u16> {
    p.as_os_str().encode_wide().chain([0]).collect()
}

fn espacio_libre(carpeta: &Path) -> Result<u64> {
    let ruta = ancho(carpeta);
    let mut libre = 0u64;
    // SAFETY: cadena terminada en cero y un puntero válido; los otros pueden ser nulos.
    let bien = unsafe { GetDiskFreeSpaceExW(ruta.as_ptr(), &mut libre, ptr::null_mut(), ptr::null_mut()) };
    if bien == 0 { Err(std::io::Error::last_os_error().into()) } else { Ok(libre) }
}

fn mensaje_de(lib: &Lib, a: Arch) -> String {
    // SAFETY: `a` está abierto; la cadena se copia enseguida.
    unsafe {
        let p = (lib.archive_error_string)(a);
        if p.is_null() { String::new() } else { CStr::from_ptr(p).to_string_lossy().into_owned() }
    }
}

fn error_de_lectura(detalle: String) -> Error {
    let d = detalle.to_lowercase();
    let mensaje = if d.contains("crypt") || d.contains("passphrase") { M_CLAVE } else { M_DANADO };
    Error::motor(mensaje, detalle)
}

// El archivo lo abre Rust y no libarchive: los que abre su biblioteca de C los heredan los
// programas que se lancen mientras tanto, y Windows no deja renombrar un archivo así retenido.
struct Fuente {
    archivo: File,
    buf: Vec<u8>,
}

unsafe extern "C" fn al_leer(_: Arch, datos: *mut c_void, bloque: *mut *const u8) -> isize {
    // SAFETY: `datos` es la `Fuente` del lector, que vive más que él; `bloque` es de libarchive.
    unsafe {
        let f = &mut *datos.cast::<Fuente>();
        *bloque = f.buf.as_ptr();
        f.archivo.read(&mut f.buf).map_or(-30, |n| n as isize)
    }
}

unsafe extern "C" fn al_saltar(_: Arch, datos: *mut c_void, donde: i64, desde: c_int) -> i64 {
    // SAFETY: igual que en `al_leer`.
    let f = unsafe { &mut *datos.cast::<Fuente>() };
    let donde = match desde {
        0 => SeekFrom::Start(donde.max(0) as u64),
        1 => SeekFrom::Current(donde),
        _ => SeekFrom::End(donde),
    };
    f.archivo.seek(donde).map_or(-30, |p| p as i64)
}

unsafe extern "C" fn al_escribir(_: Arch, datos: *mut c_void, b: *const u8, n: usize) -> isize {
    // SAFETY: `datos` es el `File` del escritor y `b` tiene `n` bytes.
    unsafe {
        let f = &mut *datos.cast::<File>();
        f.write_all(std::slice::from_raw_parts(b, n)).map_or(-1, |_| n as isize)
    }
}

struct Lector<'a> {
    lib: &'a Lib,
    a: Arch,
    /// libarchive guarda este puntero; se suelta al final de `drop`.
    fuente: *mut Fuente,
}

impl Drop for Lector<'_> {
    fn drop(&mut self) {
        // SAFETY: `a` es de `archive_read_new` y no se usa después.
        unsafe { (self.lib.archive_read_free)(self.a) };
        // SAFETY: viene de `Box::into_raw` y libarchive ya no lo usa.
        drop(unsafe { Box::from_raw(self.fuente) });
    }
}

impl<'a> Lector<'a> {
    fn abrir(lib: &'a Lib, ruta: &Path, id: &str) -> Result<Self> {
        let fuente = Box::new(Fuente { archivo: File::open(ruta)?, buf: vec![0; 128 * 1024] });
        // SAFETY: llamadas en el orden que pide libarchive sobre un objeto recién creado.
        unsafe {
            let l = Self { lib, a: (lib.archive_read_new)(), fuente: Box::into_raw(fuente) };
            // Solo el formato detectado: así un archivo cortado no se lee "a medias" sin avisar.
            match id {
                "zip" => {
                    (lib.archive_read_support_format_zip_seekable)(l.a);
                }
                "7z" => {
                    (lib.archive_read_support_format_7zip)(l.a);
                }
                "rar" => {
                    (lib.archive_read_support_format_rar)(l.a);
                    (lib.archive_read_support_format_rar5)(l.a);
                }
                _ => {
                    (lib.archive_read_support_format_tar)(l.a);
                    (lib.archive_read_support_format_gnutar)(l.a);
                    (lib.archive_read_support_format_empty)(l.a);
                    if id == "tar.gz" {
                        (lib.archive_read_support_filter_gzip)(l.a);
                    } else if id == "tar.xz" {
                        (lib.archive_read_support_filter_xz)(l.a);
                    }
                }
            }
            (lib.archive_read_set_read_callback)(l.a, al_leer);
            (lib.archive_read_set_seek_callback)(l.a, al_saltar);
            (lib.archive_read_set_callback_data)(l.a, l.fuente.cast());
            if (lib.archive_read_open1)(l.a) < AVISO {
                return Err(error_de_lectura(mensaje_de(lib, l.a)));
            }
            Ok(l)
        }
    }

    /// Siguiente archivo o carpeta, ya validado.
    fn siguiente(&mut self) -> Result<Option<Entrada>> {
        let lib = self.lib;
        loop {
            let mut e: Ent = ptr::null_mut();
            // SAFETY: `e` es válido hasta la siguiente cabecera; todo se copia antes.
            unsafe {
                let r = (lib.archive_read_next_header)(self.a, &mut e);
                if r == EOF {
                    return Ok(None);
                }
                if r < AVISO {
                    return Err(error_de_lectura(mensaje_de(lib, self.a)));
                }
                if (lib.archive_entry_is_encrypted)(e) != 0 {
                    return Err(Error::motor(M_CLAVE, "entrada cifrada"));
                }
                let cruda = nombre_de(lib, e)
                    .ok_or_else(|| Error::motor(M_DANADO, format!("nombre ilegible: {}", mensaje_de(lib, self.a))))?;
                let ruta = ruta_segura(&cruda).ok_or_else(|| Error::motor(M_RUTAS, cruda.clone()))?;
                let tipo = (lib.archive_entry_filetype)(e) & IFMT;
                let enlace = !(lib.archive_entry_hardlink_w)(e).is_null() || !(lib.archive_entry_hardlink)(e).is_null();
                if enlace || (tipo != IFREG && tipo != IFDIR) {
                    return Err(Error::motor(M_ENLACES, format!("{cruda} (tipo {tipo:o})")));
                }
                if ruta.is_empty() {
                    continue;
                }
                let carpeta = tipo == IFDIR;
                return Ok(Some(Entrada {
                    ruta,
                    carpeta,
                    tamano: ((lib.archive_entry_size_is_set)(e) != 0)
                        .then(|| (lib.archive_entry_size)(e).max(0) as u64),
                    fecha: ((lib.archive_entry_mtime_is_set)(e) != 0).then(|| (lib.archive_entry_mtime)(e)),
                }));
            }
        }
    }

    fn leer(&mut self, buf: &mut [u8]) -> Result<usize> {
        // SAFETY: se pasa el tamaño real del búfer.
        let n = unsafe { (self.lib.archive_read_data)(self.a, buf.as_mut_ptr(), buf.len()) };
        usize::try_from(n).map_err(|_| error_de_lectura(mensaje_de(self.lib, self.a)))
    }
}

/// SAFETY: `e` debe ser una entrada viva.
unsafe fn nombre_de(lib: &Lib, e: Ent) -> Option<String> {
    // SAFETY: libarchive devuelve cadenas terminadas en cero o nulo.
    unsafe {
        let utf8 = (lib.archive_entry_pathname_utf8)(e);
        if !utf8.is_null()
            && let Ok(s) = CStr::from_ptr(utf8).to_str()
        {
            return Some(s.to_owned());
        }
        let w = (lib.archive_entry_pathname_w)(e);
        if !w.is_null() {
            let largo = (0..).take_while(|&i| *w.add(i) != 0).count();
            return Some(String::from_utf16_lossy(std::slice::from_raw_parts(w, largo)));
        }
        let crudo = (lib.archive_entry_pathname)(e);
        (!crudo.is_null()).then(|| texto_de_bytes(CStr::from_ptr(crudo).to_bytes()))
    }
}

struct Escritor<'a> {
    lib: &'a Lib,
    a: Arch,
    archivo: Box<File>,
}

impl Drop for Escritor<'_> {
    fn drop(&mut self) {
        // SAFETY: `a` es de `archive_write_new` y no se usa después.
        unsafe { (self.lib.archive_write_free)(self.a) };
    }
}

impl<'a> Escritor<'a> {
    fn crear(lib: &'a Lib, ruta: &Path, id: &str) -> Result<Self> {
        // SAFETY: llamadas en el orden que pide libarchive sobre un objeto recién creado.
        unsafe {
            let mut s = Self { lib, a: (lib.archive_write_new)(), archivo: Box::new(File::create(ruta)?) };
            let (r, opciones) = match id {
                "zip" => ((lib.archive_write_set_format_zip)(s.a), Some(c"zip:hdrcharset=UTF-8")),
                "7z" => ((lib.archive_write_set_format_7zip)(s.a), Some(c"7zip:compression=lzma2")),
                _ => ((lib.archive_write_set_format_pax_restricted)(s.a), Some(c"pax:hdrcharset=UTF-8")),
            };
            let f = match id {
                "tar.gz" => (lib.archive_write_add_filter_gzip)(s.a),
                "tar.xz" => (lib.archive_write_add_filter_xz)(s.a),
                _ => 0,
            };
            let o = opciones.map_or(0, |o| (lib.archive_write_set_options)(s.a, o.as_ptr()));
            if id != "tar" {
                // Sin relleno de ceros al final.
                (lib.archive_write_set_bytes_in_last_block)(s.a, 1);
            }
            let datos: *mut File = &mut *s.archivo;
            if r < AVISO
                || f < AVISO
                || o < AVISO
                || (lib.archive_write_open)(s.a, datos.cast(), ptr::null(), al_escribir, ptr::null()) < AVISO
            {
                return Err(Error::motor(M_CREAR, mensaje_de(lib, s.a)));
            }
            Ok(s)
        }
    }

    fn cabecera(&mut self, e: &Entrada, tamano: u64) -> Result<()> {
        let lib = self.lib;
        let nombre = std::ffi::CString::new(e.ruta.as_str()).map_err(|_| Error::motor(M_DANADO, "nombre con un cero"))?;
        // SAFETY: la entrada se crea, se usa y se libera aquí; `nombre` vive hasta el final.
        unsafe {
            let n = (lib.archive_entry_new)();
            // Devuelve aviso si el nombre no cabe en la página de Windows, pero el UTF-8 queda puesto.
            (lib.archive_entry_update_pathname_utf8)(n, nombre.as_ptr());
            (lib.archive_entry_set_filetype)(n, c_uint::from(if e.carpeta { IFDIR } else { IFREG }));
            (lib.archive_entry_set_perm)(n, if e.carpeta { 0o755 } else { 0o644 });
            (lib.archive_entry_set_size)(n, tamano as i64);
            if let Some(f) = e.fecha {
                (lib.archive_entry_set_mtime)(n, f, 0);
            }
            let r = (lib.archive_write_header)(self.a, n);
            (lib.archive_entry_free)(n);
            if r < AVISO {
                return Err(Error::motor(M_CREAR, format!("{}: {}", e.ruta, mensaje_de(lib, self.a))));
            }
        }
        Ok(())
    }

    fn datos(&mut self, mut b: &[u8]) -> Result<()> {
        while !b.is_empty() {
            // SAFETY: se pasa el tamaño real del trozo.
            let n = unsafe { (self.lib.archive_write_data)(self.a, b.as_ptr(), b.len()) };
            if n <= 0 {
                return Err(Error::motor(M_CREAR, mensaje_de(self.lib, self.a)));
            }
            b = &b[n as usize..];
        }
        Ok(())
    }

    fn cerrar(self) -> Result<()> {
        // SAFETY: `a` sigue abierto; `drop` lo libera después.
        if unsafe { (self.lib.archive_write_close)(self.a) } < AVISO {
            return Err(Error::motor(M_CREAR, mensaje_de(self.lib, self.a)));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rutas_que_salen_de_la_carpeta() {
        for mala in ["../x", "a/../../x", "a\\..\\x", "/etc/x", "C:/x", "a/.. /x", "\\\\servidor\\x"] {
            assert_eq!(ruta_segura(mala), None, "{mala}");
        }
        assert_eq!(ruta_segura("./a//b/").as_deref(), Some("a/b"));
        assert_eq!(ruta_segura("..oculto/a...").as_deref(), Some("..oculto/a..."));
        assert_eq!(texto_de_bytes(&[b'a', 0xa4, b'o']), "año");
    }
}

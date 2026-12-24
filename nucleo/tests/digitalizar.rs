//! Digitalizar con los motores reales. Lo que sale se lee con pystitch y se mide y se pinta aquí:
//! va a una tela con una aguja.
mod comun;

use comun::{ctx, motor, motores};
use nucleo::{Contexto, Conversor, Error, OpcionesBordado, por_id};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex, OnceLock, atomic::{AtomicBool, Ordering}},
    thread,
    time::{Duration, Instant},
};

/// Lienzo de 1000 x 700 sin ninguna simetría. El dibujo va de x=60 a x=940 y de y=80 a y=621.
const LOGO: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="1000" height="700" viewBox="0 0 1000 700">
<path fill="#d62030" d="M60,80 L420,80 L420,230 L250,230 L250,380 L60,380 Z"/>
<path fill="#1450a0" fill-rule="evenodd" d="M740,110 a200,200 0 1 0 0.1,0 Z M740,200 a110,110 0 1 1 -0.1,0 Z"/>
<path fill="none" stroke="#14803c" stroke-width="7" d="M70,450 C200,400 320,520 500,455"/>
<path fill="#14803c" d="M80,500 h45 v80 h65 v40 h-110 Z"/>
<path fill="none" stroke="#1450a0" stroke-width="16" d="M240,505 v80 q0,28 35,28 q35,0 35,-28 v-80"/>
<path fill="#d62030" d="M350,620 l50,-120 h35 l50,120 h-38 l-9,-25 h-42 l-9,25 Z M408,565 h20 l-10,-30 Z"/>
</svg>"##;

const COLORES: [[u8; 3]; 3] = [[0xd6, 0x20, 0x30], [0x14, 0x50, 0xa0], [0x14, 0x80, 0x3c]];

fn magick(args: &[&str]) -> String {
    motor("imagemagick/magick.exe", args)
}

fn s(p: &Path) -> &str {
    p.to_str().unwrap()
}

/// Como mucho tres conversiones a la vez: cada una arranca un Ink/Stitch.
fn turno<T>(f: impl FnOnce() -> T) -> T {
    static T: (Mutex<usize>, Condvar) = (Mutex::new(0), Condvar::new());
    struct Fin;
    impl Drop for Fin {
        fn drop(&mut self) {
            *T.0.lock().unwrap_or_else(|e| e.into_inner()) -= 1;
            T.1.notify_one();
        }
    }
    {
        let mut n = T.1.wait_while(T.0.lock().unwrap_or_else(|e| e.into_inner()), |n| *n >= 3).unwrap_or_else(|e| e.into_inner());
        *n += 1;
    }
    let _fin = Fin;
    f()
}

fn opciones(ancho_mm: f32, colores: u8, quitar_fondo: bool) -> Contexto {
    let mut c = ctx();
    c.bordado = OpcionesBordado { ancho_mm, colores, quitar_fondo };
    c
}

fn pasar(origen: &Path, a: &str, carpeta: &Path, c: &Contexto) -> Result<PathBuf, Error> {
    turno(|| {
        let t = Instant::now();
        let r = Conversor::default().convertir(origen, por_id(a).unwrap(), carpeta, c).map(|r| r.ruta);
        // Sin contar la espera del turno, y con otras dos en marcha: ni una foto puede tardar más.
        assert!(t.elapsed() < Duration::from_secs(60), "lento: {:?}", t.elapsed());
        eprintln!("{} -> {a} {} mm: {:.1} s", origen.file_name().unwrap().to_string_lossy(), c.bordado.ancho_mm, t.elapsed().as_secs_f32());
        r
    })
}

fn ok(origen: &Path, a: &str, carpeta: &Path, c: &Contexto) -> PathBuf {
    pasar(origen, a, carpeta, c)
        .unwrap_or_else(|e| panic!("{} -> {a}: {e}\n{}", origen.display(), e.detalle().unwrap_or_default()))
}

/// Dibujos de partida; se fabrican una sola vez.
fn fabrica() -> &'static Path {
    static F: OnceLock<tempfile::TempDir> = OnceLock::new();
    F.get_or_init(|| {
        let d = tempfile::tempdir().unwrap();
        let p = |n: &str| d.path().join(n);
        fs::write(p("logo.svg"), LOGO).unwrap();
        magick(&["-background", "none", s(&p("logo.svg")), &format!("png32:{}", s(&p("logo.png")))]);
        magick(&[s(&p("logo.png")), "-background", "white", "-flatten", s(&p("blanco.png"))]);
        magick(&[s(&p("blanco.png")), "-quality", "82", s(&p("blanco.jpg"))]);
        magick(&["-seed", "7", "-size", "900x700", "plasma:fractal", "-quality", "90", s(&p("foto.jpg"))]);
        d
    })
    .path()
}

// ---------------------------------------------------------------- lectura independiente

const LEER: &str = r##"
import sys, pystitch
p = pystitch.read(sys.argv[1])
bloque, pos = 0, (0, 0)
for t in p.threadlist:
    print("T", "%06x" % (t.color & 0xffffff))
for x, y, c in p.stitches:
    f = c & pystitch.COMMAND_MASK
    if f == pystitch.STITCH:
        print("S", bloque, pos[0], pos[1], x, y)
    elif f == pystitch.TRIM:
        print("R")
    elif f == pystitch.COLOR_CHANGE:
        bloque += 1
    pos = (x, y)
"##;

type Puntada = (usize, (f64, f64), (f64, f64));

struct Bordado {
    colores: Vec<[u8; 3]>,
    /// Bloque de color, de dónde viene la aguja y dónde clava, en mm.
    puntadas: Vec<Puntada>,
    cortes: usize,
}

fn leer(ruta: &Path) -> Bordado {
    let d = tempfile::tempdir().unwrap();
    let guion = d.path().join("leer.py");
    fs::write(&guion, LEER).unwrap();
    let texto = motor("bordado/python.exe", &["-I", "-B", "-X", "utf8", s(&guion), s(ruta)]);
    let mut b = Bordado { colores: Vec::new(), puntadas: Vec::new(), cortes: 0 };
    for l in texto.lines() {
        let v: Vec<&str> = l.split_whitespace().collect();
        match v[0] {
            "T" => {
                let c = u32::from_str_radix(v[1], 16).unwrap();
                b.colores.push([(c >> 16) as u8, (c >> 8) as u8, c as u8]);
            }
            "R" => b.cortes += 1,
            _ => {
                let n: Vec<f64> = v[2..].iter().map(|x| x.parse::<f64>().unwrap() / 10.0).collect();
                b.puntadas.push((v[1].parse().unwrap(), (n[0], n[1]), (n[2], n[3])));
            }
        }
    }
    b
}

/// (x0, y0, ancho, alto) de las penetraciones, en mm.
fn caja(b: &Bordado) -> (f64, f64, f64, f64) {
    let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    for &(_, _, (x, y)) in &b.puntadas {
        (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
    }
    (x0, y0, x1 - x0, y1 - y0)
}

/// Límites que ninguna puntada puede pasar.
fn revisar(b: &Bordado, nombre: &str) {
    let largos: Vec<f64> = b.puntadas.iter().map(|&(_, a, z)| (z.0 - a.0).hypot(z.1 - a.1)).collect();
    let maximo = largos.iter().copied().fold(0.0, f64::max);
    assert!(maximo <= 12.0, "{nombre}: puntada de {maximo} mm");
    let cortas = largos.iter().filter(|&&l| l < 0.3).count();
    assert!(cortas * 20 < largos.len(), "{nombre}: {cortas} de {} puntadas de menos de 0,3 mm", largos.len());
    let mut seguidas = 0;
    for &l in &largos {
        seguidas = if l < 0.3 { seguidas + 1 } else { 0 };
        assert!(seguidas < 8, "{nombre}: cola de puntadas diminutas");
    }
    // Penetraciones en cuadrados de 2 mm de lado, pasadas a mm². En un solo mm² se juntan los remates
    // del hilo; lo que rompe agujas es que la densidad alta se mantenga en una zona.
    let mut celdas = std::collections::HashMap::new();
    for &(_, _, (x, y)) in &b.puntadas {
        *celdas.entry(((x / 2.0).floor() as i64, (y / 2.0).floor() as i64)).or_insert(0usize) += 1;
    }
    let mut n: Vec<f64> = celdas.values().map(|&v| v as f64 / 4.0).collect();
    n.sort_by(f64::total_cmp);
    let media = b.puntadas.len() as f64 / (4.0 * n.len() as f64);
    let (p99, maxima) = (n[n.len() * 99 / 100], n[n.len() - 1]);
    eprintln!("{nombre}: {} puntadas, {} hilos, {} cortes, densidad media {media:.2}/mm², p99 {p99}, máx {maxima}", b.puntadas.len(), b.colores.len(), b.cortes);
    assert!(media < 2.5 && p99 <= 6.0 && maxima <= 9.0, "{nombre}: demasiado denso ({media:.2}, {p99}, {maxima})");
}

const PASO: f64 = 0.2; // mm por píxel al comparar

/// Pinta las puntadas como hilo de 0,45 mm.
fn pintar(b: &Bordado) -> (Vec<bool>, usize, usize) {
    let (x0, y0, ancho, alto) = caja(b);
    let (w, h) = ((ancho / PASO).ceil() as usize + 1, (alto / PASO).ceil() as usize + 1);
    let mut m = vec![false; w * h];
    for &(_, a, z) in &b.puntadas {
        let n = ((z.0 - a.0).hypot(z.1 - a.1) / 0.1).ceil().max(1.0) as usize;
        for k in 0..=n {
            let t = k as f64 / n as f64;
            let (x, y) = ((a.0 + (z.0 - a.0) * t - x0) / PASO, (a.1 + (z.1 - a.1) * t - y0) / PASO);
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let (i, j) = (x.round() as i64 + dx, y.round() as i64 + dy);
                    if i >= 0 && j >= 0 && (i as usize) < w && (j as usize) < h && ((i as f64 - x).hypot(j as f64 - y)) * PASO <= 0.25 {
                        m[j as usize * w + i as usize] = true;
                    }
                }
            }
        }
    }
    (m, w, h)
}

/// Silueta del original (su zona opaca), a la misma escala.
fn silueta(w: usize, h: usize, espejo: bool) -> Vec<bool> {
    let mut args = vec![s(&fabrica().join("logo.png")).to_owned(), "-alpha".into(), "extract".into(), "-trim".into(), "+repage".into()];
    if espejo {
        args.push("-flop".into());
    }
    let d = tempfile::tempdir().unwrap();
    let salida = d.path().join("m.gray");
    args.extend(["-resize".into(), format!("{w}x{h}!"), "-depth".into(), "8".into(), format!("gray:{}", salida.display())]);
    magick(&args.iter().map(String::as_str).collect::<Vec<_>>());
    fs::read(salida).unwrap().iter().map(|&v| v > 127).collect()
}

fn iou(a: &[bool], b: &[bool]) -> f64 {
    let ambos = a.iter().zip(b).filter(|(a, b)| **a && **b).count();
    let alguno = a.iter().zip(b).filter(|(a, b)| **a || **b).count();
    ambos as f64 / alguno as f64
}

fn parecidos(a: [u8; 3], b: [u8; 3]) -> bool {
    a.iter().zip(b).all(|(x, y)| x.abs_diff(y) <= 14)
}

fn hilos_del_logo(b: &Bordado, extra: &[[u8; 3]]) {
    let esperados: Vec<[u8; 3]> = COLORES.iter().chain(extra).copied().collect();
    assert_eq!(b.colores.len(), esperados.len(), "hilos: {:?}", b.colores);
    for e in esperados {
        assert!(b.colores.iter().any(|&c| parecidos(c, e)), "falta {e:?} en {:?}", b.colores);
    }
}

// ---------------------------------------------------------------- pruebas

#[test]
fn logo_transparente_a_tres_medidas() {
    let d = tempfile::tempdir().unwrap();
    let logo = fabrica().join("logo.png");
    thread::scope(|sc| {
        for ancho in [50.0f32, 100.0, 200.0] {
            let (d, logo) = (&d, &logo);
            sc.spawn(move || {
                let r = ok(logo, "pes", &d.path().join(format!("{ancho}")), &opciones(ancho, 6, true));
                let b = leer(&r);
                let (_, _, w, h) = caja(&b);
                assert!((w - f64::from(ancho)).abs() <= 1.0, "{ancho}: mide {w}");
                assert!((h / w - 541.0 / 880.0).abs() < 0.03, "{ancho}: proporción {}", h / w);
                hilos_del_logo(&b, &[]);
                revisar(&b, &format!("logo {ancho} mm"));
                assert!(b.cortes <= 30, "{} cortes", b.cortes);
                let (m, pw, ph) = pintar(&b);
                let (bien, espejo) = (iou(&m, &silueta(pw, ph, false)), iou(&m, &silueta(pw, ph, true)));
                eprintln!("logo {ancho} mm: IoU {bien:.3}, reflejado {espejo:.3}");
                assert!(bien > if ancho < 60.0 { 0.82 } else { 0.9 }, "{ancho}: cubre mal ({bien})");
                assert!(espejo < bien - 0.2);
            });
        }
    });
}

#[test]
fn sobre_blanco_y_jpg_suavizado() {
    let d = tempfile::tempdir().unwrap();
    thread::scope(|sc| {
        for nombre in ["blanco.png", "blanco.jpg"] {
            let d = &d;
            sc.spawn(move || {
                let b = leer(&ok(&fabrica().join(nombre), "pes", &d.path().join(nombre), &opciones(100.0, 6, true)));
                // El blanco encerrado en el anillo y en la A se borda; el de alrededor, no.
                hilos_del_logo(&b, &[[255, 255, 255]]);
                revisar(&b, nombre);
                let (_, _, w, _) = caja(&b);
                assert!((w - 100.0).abs() <= 1.0, "mide {w}");
                let blanco = b.colores.iter().position(|&c| parecidos(c, [255; 3])).unwrap();
                let (x0, y0, ..) = caja(&b);
                let k = w / 880.0;
                for &(bloque, _, (x, y)) in &b.puntadas {
                    if bloque == blanco {
                        let (px, py) = ((x - x0) / k + 60.0, (y - y0) / k + 80.0);
                        let en_anillo = (px - 740.0).hypot(py - 310.0) < 125.0;
                        let en_a = (385.0..450.0).contains(&px) && (525.0..575.0).contains(&py);
                        assert!(en_anillo || en_a, "hilo blanco fuera de lo encerrado: {px:.0},{py:.0}");
                    }
                }
            });
        }
    });
}

#[test]
fn con_fondo_y_con_dos_colores() {
    let d = tempfile::tempdir().unwrap();
    let blanco = fabrica().join("blanco.png");
    thread::scope(|sc| {
        sc.spawn(|| {
            let b = leer(&ok(&blanco, "pes", &d.path().join("fondo"), &opciones(60.0, 6, false)));
            // Ahora el ancho es el de toda la imagen, fondo incluido.
            let (_, _, w, h) = caja(&b);
            assert!((w - 60.0).abs() <= 1.0 && (h - 42.0).abs() <= 1.0, "{w} x {h}");
            hilos_del_logo(&b, &[[255, 255, 255]]);
            revisar(&b, "con fondo");
        });
        sc.spawn(|| {
            let b = leer(&ok(&blanco, "pes", &d.path().join("dos"), &opciones(60.0, 2, true)));
            assert!(b.colores.len() <= 2, "{:?}", b.colores);
        });
    });
}

#[test]
fn foto_y_icono_diminuto() {
    let d = tempfile::tempdir().unwrap();
    let icono = d.path().join("icono.ico");
    magick(&["-size", "16x16", "xc:none", "-fill", "#d62030", "-draw", "rectangle 1,1 9,14", "-fill", "#1450a0", "-draw", "rectangle 10,7 14,14", s(&icono)]);
    thread::scope(|sc| {
        sc.spawn(|| {
            let b = leer(&ok(&fabrica().join("foto.jpg"), "pes", &d.path().join("foto"), &opciones(100.0, 6, true)));
            assert!((2..=6).contains(&b.colores.len()) && b.puntadas.len() < 150_000);
            let (_, _, w, h) = caja(&b);
            assert!((w - 100.0).abs() <= 1.0 && (h - 77.8).abs() <= 1.5, "{w} x {h}");
            revisar(&b, "foto");
        });
        sc.spawn(|| {
            let b = leer(&ok(&icono, "pes", &d.path().join("icono"), &opciones(30.0, 6, true)));
            assert_eq!(b.colores.len(), 2, "{:?}", b.colores);
            let (_, _, w, _) = caja(&b);
            assert!((w - 30.0).abs() <= 1.0, "{w}");
            revisar(&b, "icono 16x16");
        });
    });
}

#[test]
fn todos_los_formatos_y_nombres_raros() {
    let d = tempfile::tempdir().unwrap();
    let raro = d.path().join("logo [1] 100% ñ.png");
    fs::copy(fabrica().join("logo.png"), &raro).unwrap();
    let antes = fs::read(&raro).unwrap();
    let cola = Mutex::new(vec!["pes", "dst", "jef", "exp", "vp3", "xxx", "sew", "pec", "u01", "tbf"]);
    thread::scope(|sc| {
        for _ in 0..3 {
            sc.spawn(|| {
                loop {
                    let Some(a) = cola.lock().unwrap().pop() else { break };
                    let carpeta = d.path().join(a).join("salida ñ [2]");
                    let r = ok(&raro, a, &carpeta, &opciones(40.0, 6, true));
                    assert_eq!(r.file_name().unwrap().to_str().unwrap(), format!("logo [1] 100% ñ.{a}"));
                    assert_eq!(fs::read_dir(&carpeta).unwrap().count(), 1, "{a}: quedaron restos");
                    let b = leer(&r);
                    let (_, _, w, _) = caja(&b);
                    assert!((w - 40.0).abs() <= 1.0, "{a}: {w}");
                }
            });
        }
    });
    assert_eq!(fs::read(&raro).unwrap(), antes, "el original cambió");
}

#[test]
fn desde_svg_pdf_ai_y_vista_previa() {
    let d = tempfile::tempdir().unwrap();
    let svg = fabrica().join("logo.svg");
    let pdf = comun::convertir(&svg, "pdf", &d.path().join("pdf")).ruta;
    let ai = d.path().join("logo.ai");
    fs::copy(&pdf, &ai).unwrap();
    thread::scope(|sc| {
        for (n, origen) in [&svg, &pdf, &ai].into_iter().enumerate() {
            let d = &d;
            sc.spawn(move || {
                let b = leer(&ok(origen, "pes", &d.path().join(format!("{n}")), &opciones(60.0, 6, true)));
                let (_, _, w, h) = caja(&b);
                assert!((w - 60.0).abs() <= 1.0 && (h / w - 541.0 / 880.0).abs() < 0.04, "{}: {w} x {h}", origen.display());
                assert!((3..=4).contains(&b.colores.len()), "{}: {:?}", origen.display(), b.colores);
            });
        }
    });
    let png = turno(|| {
        Conversor::default().vista_previa_bordado(&svg, por_id("pes").unwrap(), &d.path().join("vista"), &opciones(60.0, 6, true))
    })
    .unwrap();
    assert!(fs::read(png).unwrap().starts_with(b"\x89PNG"));
}

#[test]
fn lo_que_no_se_puede_bordar_se_explica_y_no_deja_restos() {
    let d = tempfile::tempdir().unwrap();
    let liso = d.path().join("liso.png");
    magick(&["-size", "300x200", "xc:#3377aa", s(&liso)]);
    let vacio = d.path().join("vacio.png");
    magick(&["-size", "300x200", "xc:none", &format!("png32:{}", s(&vacio))]);
    let roto = d.path().join("roto.png");
    let bytes = fs::read(fabrica().join("logo.png")).unwrap();
    fs::write(&roto, &bytes[..bytes.len() / 2]).unwrap();
    let alto = d.path().join("alto.png");
    magick(&["-size", "40x400", "xc:white", "-fill", "black", "-draw", "rectangle 10,10 29,389", s(&alto)]);
    for (origen, ancho, texto) in [
        (&liso, 100.0, "un solo color"),
        (&vacio, 100.0, "un solo color"),
        (&roto, 100.0, "dañada"),
        (&alto, 100.0, "40 cm"),
    ] {
        let salida = d.path().join("salida");
        let e = pasar(origen, "pes", &salida, &opciones(ancho, 6, true)).unwrap_err();
        assert!(e.to_string().contains(texto), "{}: {e} {:?}", origen.display(), e.detalle());
        assert_eq!(fs::read_dir(&salida).unwrap().count(), 0);
    }
    // Sin quitar el fondo, una imagen lisa es un rectángulo que sí se puede bordar.
    let grande = pasar(&liso, "pes", &d.path().join("g"), &opciones(400.0, 6, false)).unwrap_err();
    assert!(grande.to_string().contains("demasiadas puntadas"), "{grande}");
}

#[test]
fn cancelar_no_deja_procesos() {
    let d = tempfile::Builder::new().prefix("cancelar-bordado-").tempdir().unwrap();
    let logo = fabrica().join("logo.png");
    let marca = d.path().file_name().unwrap().to_str().unwrap().to_owned();
    let vivos = || {
        let orden = format!("@(Get-CimInstance Win32_Process -Filter \"Name='inkstitch.exe'\" | Where-Object {{ $_.CommandLine -like '*{marca}*' }}).Count");
        let s = std::process::Command::new("powershell").args(["-NoProfile", "-Command", &orden]).output().unwrap();
        String::from_utf8_lossy(&s.stdout).trim().parse::<usize>().unwrap()
    };
    turno(|| {
        let mut c = opciones(250.0, 6, true);
        let parar = Arc::new(AtomicBool::new(false));
        c.cancelar = parar.clone();
        thread::scope(|sc| {
            let h = sc.spawn(|| Conversor::default().convertir(&logo, por_id("pes").unwrap(), d.path(), &c));
            let t = Instant::now();
            while vivos() == 0 {
                assert!(t.elapsed() < Duration::from_secs(30) && !h.is_finished(), "Ink/Stitch no llegó a arrancar");
            }
            parar.store(true, Ordering::Relaxed);
            let t = Instant::now();
            assert!(matches!(h.join().unwrap(), Err(Error::Cancelado)));
            assert!(t.elapsed() < Duration::from_secs(5), "{:?}", t.elapsed());
        });
    });
    assert_eq!(vivos(), 0);
    assert_eq!(fs::read_dir(d.path()).unwrap().count(), 0);
}

#[test]
fn el_motor_solo_ofrece_lo_que_sabe() {
    let c = Conversor::default();
    for de in ["png", "jpg", "svg", "pdf", "ai"] {
        let destinos = c.destinos(por_id(de).unwrap());
        for a in ["pes", "dst", "jef", "tbf"] {
            assert!(destinos.iter().any(|f| f.id == a), "{de} -> {a}");
        }
        assert!(!destinos.iter().any(|f| f.id == "hus"));
    }
    assert!(motores().join("inkstitch/bin/inkstitch.exe").is_file());
}

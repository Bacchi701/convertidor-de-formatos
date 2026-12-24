//! Bordados con el motor real. Lo comprobado aquí se vuelve a leer con código propio de la prueba,
//! no con el del motor: un diseño estropeado arruina una prenda.
mod comun;

use comun::{ctx, motor, motores};
use nucleo::{Conversor, Error, Familia, formato::FORMATOS, por_id};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
    thread,
};

const ESCRIBIBLES: [&str; 10] = ["pes", "dst", "jef", "exp", "vp3", "xxx", "sew", "pec", "u01", "tbf"];
const CON_COLORES: [&str; 4] = ["pes", "vp3", "xxx", "tbf"];

/// Diseños de partida. Coordenadas en décimas de milímetro, con la y hacia abajo.
const FABRICA: &str = r##"
import sys, pystitch
d = sys.argv[1]

def bloque(p, puntos, saltar=True):
    if saltar:
        p.add_stitch_absolute(pystitch.JUMP, *puntos[0])
    for x, y in puntos:
        p.add_stitch_absolute(pystitch.STITCH, x, y)

def recta(a, b, paso=30):
    n = max(1, int(max(abs(b[0]-a[0]), abs(b[1]-a[1])) / paso))
    return [(round(a[0]+(b[0]-a[0])*i/n), round(a[1]+(b[1]-a[1])*i/n)) for i in range(n+1)]

def guardar(p, nombre):
    p.add_stitch_relative(pystitch.END)
    pystitch.write(p, d + "/" + nombre, {"version": "6"} if nombre.endswith(".pes") else None)

p = pystitch.EmbPattern()
for c in ("#e00000", "#0050c0", "#008040", "#f0a000"):
    p.add_thread({"hex": c, "description": "Hilo " + c, "catalog": "7"})
# Marca roja rellena en la esquina superior izquierda: delata cualquier reflejo.
for fila in range(0, 101, 5):
    bloque(p, recta((0, fila), (100, fila)), saltar=(fila == 0))
# Salto antes de cambiar de color, a una posición con x = 0.
p.add_stitch_absolute(pystitch.JUMP, 0, 250)
p.add_stitch_relative(pystitch.COLOR_CHANGE)
# Satén en zigzag.
bloque(p, [(200 + i*8, 300 + (60 if i % 2 else 0)) for i in range(40)])
p.add_stitch_relative(pystitch.TRIM)
# Salto de más de 12,7 mm y una puntada de 15 mm (más de lo que admite casi todo formato).
bloque(p, [(700, 310), (850, 310), (850, 340), (820, 347)])
p.add_stitch_relative(pystitch.COLOR_CHANGE)
# Parada de máquina sin cambio de color, y salto de más de 30 cm.
bloque(p, recta((900, 400), (1100, 420), 33))
p.add_stitch_relative(pystitch.STOP)
p.add_stitch_absolute(pystitch.JUMP, 1700, 600)
bloque(p, recta((3600, 500), (3300, 700), 37))
p.add_stitch_relative(pystitch.COLOR_CHANGE)
bloque(p, recta((100, 900), (1500, 905), 41))
guardar(p, "base.pes")

p = pystitch.EmbPattern()
for i in range(15):
    p.add_thread({"hex": "#%02x%02x%02x" % (i*16, 255-i*16, (i*53) % 256)})
    if i:
        p.add_stitch_relative(pystitch.COLOR_CHANGE)
    bloque(p, recta((i*60, i*20), (i*60 + 40, i*20 + 200)))
guardar(p, "quince.pes")

p = pystitch.EmbPattern()
p.add_thread({"hex": "#202020"})
puntos = [((i % 300)*4 + (i // 300 % 2)*2, (i // 300)*5) for i in range(60000)]
bloque(p, puntos)
guardar(p, "grande.pes")
"##;

/// Penetraciones por bloque de color, leídas con pystitch y comparadas aquí mismo.
const COMPARA: &str = r##"
import sys, math, pystitch

def leer(ruta):
    p = pystitch.read(ruta)
    bloques, actual, colores, indice, aguja, pos = [], [], [], 0, None, (0, 0)
    def cerrar():
        if actual:
            bloques.append(list(actual))
            i = aguja - 1 if aguja is not None else indice
            colores.append(p.threadlist[i].color & 0xffffff if i < len(p.threadlist) else None)
            actual.clear()
    for x, y, c in p.stitches:
        f = c & pystitch.COMMAND_MASK
        if f == pystitch.STITCH:
            actual.append((x, y, pos[0], pos[1]))
        elif f in (pystitch.COLOR_CHANGE, pystitch.STOP):
            cerrar()
            indice += f == pystitch.COLOR_CHANGE
        elif f == pystitch.NEEDLE_SET:
            cerrar()
            aguja = pystitch.decode_embroidery_command(c)[2]
        pos = (x, y)
    cerrar()
    mx = min(p[0] for b in bloques for p in b)
    my = min(p[1] for b in bloques for p in b)
    return [[(x - mx, y - my, ox - mx, oy - my) for x, y, ox, oy in b] for b in bloques], colores

def cerca(a, b):
    return abs(a[0]-b[0]) <= 1.01 and abs(a[1]-b[1]) <= 1.01

def en_segmento(p, a, b):
    dx, dy = b[0]-a[0], b[1]-a[1]
    largo = dx*dx + dy*dy
    t = 0 if not largo else max(0, min(1, ((p[0]-a[0])*dx + (p[1]-a[1])*dy) / largo))
    return math.hypot(p[0]-a[0]-t*dx, p[1]-a[1]-t*dy) <= 1.5

def comparar(a, b, colores):
    (ba, ca), (bb, cb) = leer(a), leer(b)
    if len(ba) != len(bb):
        return "bloques %d != %d" % (len(ba), len(bb))
    if colores and ca != cb:
        return "colores %s != %s" % (ca, cb)
    for n, (x, y) in enumerate(zip(ba, bb)):
        j = 0
        for s in x:
            # Desde donde estaba la aguja: un salto no es una puntada que se pueda partir.
            origen = s[2:]
            while j < len(y) and not cerca(y[j], s):
                # Solo se admite un punto de más si parte en dos una puntada de la recta original.
                if not en_segmento(y[j], origen, s) or math.dist(origen, s[:2]) < 100:
                    return "bloque %d: sobra %s antes de %s" % (n, y[j], s)
                j += 1
            if j == len(y):
                return "bloque %d: falta %s" % (n, s)
            j += 1
        if j != len(y):
            return "bloque %d: sobran %d al final" % (n, len(y) - j)

for linea in open(sys.argv[1], encoding="utf8").read().splitlines():
    a, b, colores = linea.split("|")
    try:
        r = comparar(a, b, colores == "1")
    except Exception as e:
        r = repr(e)
    if r:
        print(a, "->", b, ":", r)
"##;

fn python(carpeta: &Path, script: &str, arg: &str) -> String {
    let s = carpeta.join("script.py");
    fs::write(&s, script).unwrap();
    motor("bordado/python.exe", &["-I", "-B", "-X", "utf8", s.to_str().unwrap(), arg])
}

/// Carpeta con los diseños de partida; se fabrican una sola vez.
fn fabrica() -> &'static Path {
    static F: OnceLock<tempfile::TempDir> = OnceLock::new();
    F.get_or_init(|| {
        let d = tempfile::tempdir().unwrap();
        python(d.path(), FABRICA, d.path().to_str().unwrap());
        d
    })
    .path()
}

fn pasar(origen: &Path, a: &str, carpeta: &Path) -> Result<PathBuf, Error> {
    Conversor::default().convertir(origen, por_id(a).unwrap(), carpeta, &ctx()).map(|r| r.ruta)
}

fn ok(origen: &Path, a: &str, carpeta: &Path) -> PathBuf {
    pasar(origen, a, carpeta)
        .unwrap_or_else(|e| panic!("{} -> {a}: {e}\n{}", origen.display(), e.detalle().unwrap_or_default()))
}

/// Como mucho cuatro a la vez.
fn en_paralelo<T: Send>(tareas: Vec<T>, f: impl Fn(T) + Sync) {
    let cola = Mutex::new(tareas);
    thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| {
                loop {
                    let t = cola.lock().unwrap().pop();
                    match t {
                        Some(t) => f(t),
                        None => break,
                    }
                }
            });
        }
    });
}

fn comparar(carpeta: &Path, pares: &[(PathBuf, PathBuf, bool)]) {
    let lista = carpeta.join("pares.txt");
    let texto: Vec<String> =
        pares.iter().map(|(a, b, c)| format!("{}|{}|{}", a.display(), b.display(), u8::from(*c))).collect();
    fs::write(&lista, texto.join("\n")).unwrap();
    let fallos = python(carpeta, COMPARA, lista.to_str().unwrap());
    assert!(fallos.trim().is_empty(), "{fallos}");
}

#[test]
fn de_cada_formato_a_cada_formato_las_puntadas_son_las_mismas() {
    let d = tempfile::tempdir().unwrap();
    let base = fabrica().join("base.pes");
    let antes = fs::read(&base).unwrap();
    let primeros = Mutex::new(vec![("pes", base.clone())]);
    en_paralelo(ESCRIBIBLES.iter().filter(|a| **a != "pes").collect(), |a: &&str| {
        let r = ok(&base, a, &d.path().join(a));
        primeros.lock().unwrap().push((a, r));
    });
    let primeros = primeros.into_inner().unwrap();
    let pares = Mutex::new(Vec::new());
    let tareas: Vec<_> = primeros
        .iter()
        .flat_map(|(de, ruta)| ESCRIBIBLES.iter().filter(move |a| *a != de).map(move |a| (*de, ruta, *a)))
        .collect();
    en_paralelo(tareas, |(de, ruta, a)| {
        let r = ok(ruta, a, &d.path().join(format!("{de}-{a}")));
        // Los colores solo pueden conservarse si los dos formatos los guardan tal cual.
        let colores = CON_COLORES.contains(&de) && CON_COLORES.contains(&a);
        let mut p = pares.lock().unwrap();
        // Contra el diseño de partida y contra el paso anterior.
        p.push((base.clone(), r.clone(), CON_COLORES.contains(&a) && CON_COLORES.contains(&de)));
        p.push((ruta.clone(), r, colores));
    });
    let mut pares = pares.into_inner().unwrap();
    pares.extend(primeros.iter().skip(1).map(|(a, r)| (base.clone(), r.clone(), CON_COLORES.contains(a))));
    comparar(d.path(), &pares);
    assert_eq!(fs::read(&base).unwrap(), antes, "el original cambió");
}

#[test]
fn muchos_colores_se_conservan_o_se_avisa_que_no_caben() {
    let d = tempfile::tempdir().unwrap();
    let q = fabrica().join("quince.pes");
    let pares = Mutex::new(Vec::new());
    en_paralelo(ESCRIBIBLES.iter().filter(|a| !["pes", "sew"].contains(a)).collect(), |a: &&str| {
        let r = ok(&q, a, &d.path().join(a));
        pares.lock().unwrap().push((q.clone(), r, CON_COLORES.contains(a)));
    });
    comparar(d.path(), &pares.into_inner().unwrap());
    let sew = d.path().join("sew");
    let e = pasar(&q, "sew", &sew).unwrap_err();
    assert!(e.to_string().contains("colores"), "{e}");
    assert_eq!(fs::read_dir(&sew).unwrap().count(), 0);
}

#[test]
fn un_diseno_de_60_mil_puntadas() {
    let d = tempfile::tempdir().unwrap();
    let g = fabrica().join("grande.pes");
    let pares = Mutex::new(Vec::new());
    en_paralelo(vec!["dst", "jef", "vp3", "exp"], |a| {
        let r = ok(&g, a, d.path());
        pares.lock().unwrap().push((g.clone(), r, false));
    });
    comparar(d.path(), &pares.into_inner().unwrap());
    let svg = ok(&g, "svg", d.path());
    let magick = motores().join("imagemagick/magick.exe");
    let s = std::process::Command::new(magick)
        .args([svg.to_str().unwrap(), "-format", "%w %h", "info:"])
        .output()
        .unwrap();
    assert!(s.status.success(), "{}", String::from_utf8_lossy(&s.stderr));
}

/// Fracción de píxeles rojos en el recuadro dado, en partes de la imagen.
fn rojo(imagen: &Path, zona: &str) -> f64 {
    let s = motor(
        "imagemagick/magick.exe",
        &[imagen.to_str().unwrap(), "-background", "white", "-flatten", "-gravity", zona, "-crop", "8%x20%+0+0",
          "+repage", "-fuzz", "25%", "-fill", "black", "-opaque", "#e00000", "-fill", "white", "+opaque", "black",
          "-format", "%[fx:1-mean]", "info:"],
    );
    s.trim().parse().unwrap()
}

#[test]
fn el_dibujo_no_queda_reflejado_y_mide_lo_que_mide_el_bordado() {
    let d = tempfile::tempdir().unwrap();
    let base = fabrica().join("base.pes");
    let svg = ok(&base, "svg", d.path());
    let texto = fs::read_to_string(&svg).unwrap();
    // 360 mm de ancho por 90,5 mm de alto, más 2 mm de margen a cada lado.
    assert!(texto.contains("width=\"364mm\""), "{}", &texto[..300]);
    assert!(texto.contains("#0050c0") && texto.contains("#f0a000"));
    assert!(rojo(&svg, "NorthWest") > 0.1);
    for zona in ["NorthEast", "SouthWest", "SouthEast"] {
        assert!(rojo(&svg, zona) < 0.01, "marca roja en {zona}");
    }
    // Desde otro formato sin colores, la forma sigue igual (la marca toma el primer color de la paleta).
    let exp = ok(&base, "exp", d.path());
    let otro = fs::read_to_string(ok(&exp, "svg", &d.path().join("b"))).unwrap();
    assert_eq!(primer_punto(&texto), primer_punto(&otro));
    assert!(otro.contains("width=\"364mm\""));
}

fn primer_punto(svg: &str) -> &str {
    let s = &svg[svg.find(" d=\"M").unwrap()..];
    &s[..s.find('L').unwrap()]
}

#[test]
fn la_cabecera_del_dst_coincide_con_el_contenido() {
    let d = tempfile::tempdir().unwrap();
    let r = fs::read(ok(&fabrica().join("base.pes"), "dst", d.path())).unwrap();
    let campo = |n: &str| -> i64 {
        let t = String::from_utf8_lossy(&r[..512]).into_owned();
        let i = t.find(n).unwrap() + n.len();
        t[i..].split('\r').next().unwrap().trim().parse().unwrap()
    };
    let (mut x, mut y, mut n, mut cambios) = (0i64, 0i64, 0, 0);
    let (mut minx, mut maxx, mut miny, mut maxy) = (0, 0, 0, 0);
    let mut fin = false;
    for t in r[512..].as_chunks::<3>().0 {
        n += 1;
        if t[2] & 0xf3 == 0xf3 {
            fin = true;
            break;
        }
        if t[2] & 0xc3 == 0xc3 {
            cambios += 1;
            continue;
        }
        let bit = |b: u8, i: u8| i64::from((b >> i) & 1);
        let (a, b, c) = (t[0], t[1], t[2]);
        x += 81 * (bit(c, 2) - bit(c, 3)) + 27 * (bit(b, 2) - bit(b, 3)) + 9 * (bit(a, 2) - bit(a, 3))
            + 3 * (bit(b, 0) - bit(b, 1)) + bit(a, 0) - bit(a, 1);
        y += 81 * (bit(c, 5) - bit(c, 4)) + 27 * (bit(b, 5) - bit(b, 4)) + 9 * (bit(a, 5) - bit(a, 4))
            + 3 * (bit(b, 7) - bit(b, 6)) + bit(a, 7) - bit(a, 6);
        (minx, maxx, miny, maxy) = (minx.min(x), maxx.max(x), miny.min(y), maxy.max(y));
    }
    assert!(fin);
    assert_eq!((campo("ST:"), campo("CO:")), (n, cambios));
    assert_eq!((campo("+X:"), -campo("-X:"), campo("+Y:"), -campo("-Y:")), (maxx, minx, maxy, miny));
    // 360 mm, más lo que se mueve el carro al cortar el hilo.
    assert!((3600..=3604).contains(&(maxx - minx)));
}

fn ruido(n: usize, semilla: u64) -> Vec<u8> {
    let mut x = semilla | 1;
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 24) as u8
        })
        .collect()
}

fn debe_fallar(d: &Path, nombre: &str, datos: &[u8]) {
    let dir = d.join(format!("caso {nombre}"));
    fs::create_dir_all(&dir).unwrap();
    let origen = dir.join(nombre);
    fs::write(&origen, datos).unwrap();
    let salida = dir.join("salida");
    let destino = if nombre.ends_with(".exp") { "dst" } else { "exp" };
    let r = pasar(&origen, destino, &salida);
    assert!(r.is_err(), "{nombre}: se aceptó basura");
    assert!(!salida.exists() || fs::read_dir(&salida).unwrap().count() == 0, "{nombre}: dejó restos");
}

#[test]
fn lo_truncado_se_rechaza() {
    let d = tempfile::tempdir().unwrap();
    let base = fabrica().join("base.pes");
    let casos = Mutex::new(vec![("pes", fs::read(&base).unwrap())]);
    en_paralelo(vec!["pec", "dst", "vp3", "jef", "xxx", "tbf", "u01"], |a| {
        let r = fs::read(ok(&base, a, &d.path().join(a))).unwrap();
        casos.lock().unwrap().push((a, r));
    });
    en_paralelo(casos.into_inner().unwrap(), |(a, datos)| {
        // PES y PEC llevan miniaturas al final: se corta dentro de las puntadas.
        let corte = if a == "pes" || a == "pec" { datos.len() / 3 } else { datos.len() * 2 / 3 };
        debe_fallar(d.path(), &format!("corto.{a}"), &datos[..corte]);
    });
}

#[test]
fn la_basura_se_rechaza_en_todos_los_formatos() {
    let d = tempfile::tempdir().unwrap();
    let firmas: [(&str, &[u8]); 9] = [
        ("pes", b"#PES0060"),
        ("pec", b"#PEC0001"),
        ("dst", b"LA:flor            \r"),
        ("vp3", b"%vsm%\0"),
        ("hus", &[0x5b, 0xaf, 0xc8, 0x00]),
        ("phb", b"#PHB0003"),
        ("phc", b"#PHC0003"),
        ("shv", b"Embroidery disk"),
        ("iqp", b"StitchV2"),
    ];
    let mut tareas: Vec<(String, Vec<u8>)> = firmas
        .iter()
        .map(|(a, f)| (format!("firma.{a}"), [f.to_vec(), ruido(3000, 7)].concat()))
        .collect();
    for (i, f) in FORMATOS.iter().filter(|f| f.familia == Familia::Bordado).enumerate() {
        tareas.push((format!("ruido.{}", f.id), ruido(4096, 99 + i as u64)));
        tareas.push((format!("ceros.{}", f.id), vec![0; 4096]));
    }
    en_paralelo(tareas, |(nombre, datos)| debe_fallar(d.path(), &nombre, &datos));
}

#[test]
fn nombres_raros_y_alias() {
    let d = tempfile::tempdir().unwrap();
    let origen = d.path().join("flor [1] 100% ñ.pes");
    fs::copy(fabrica().join("base.pes"), &origen).unwrap();
    let u01 = ok(&origen, "u01", d.path());
    assert_eq!(u01.file_name().unwrap().to_str().unwrap(), "flor [1] 100% ñ.u01");
    let alias = d.path().join("maquina.U02");
    fs::copy(&u01, &alias).unwrap();
    ok(&alias, "dst", d.path());
}

#[test]
fn a_imagen_pdf_y_estampado() {
    let d = tempfile::tempdir().unwrap();
    let base = fabrica().join("base.pes");
    let c = Conversor::default();
    let posibles = c.destinos(por_id("pes").unwrap());
    en_paralelo(vec!["png", "jpg", "pdf", "dtf"], |a| {
        if posibles.iter().any(|f| f.id == a) {
            ok(&base, a, &d.path().join(a));
        } else {
            eprintln!("SIN COMPROBAR: no hay camino de PES a {a}");
        }
    });
}

#[test]
fn el_acolchado_qcc_se_lee_como_una_linea_continua() {
    let d = tempfile::tempdir().unwrap();
    let origen = d.path().join("ola.qcc");
    fs::write(&origen, "c s\np X0.0000 Y0.0000\np X1.0000 Y0.5000\np X2.0000 Y0.0000\nM02\n").unwrap();
    let svg = fs::read_to_string(ok(&origen, "svg", d.path())).unwrap();
    assert_eq!(svg.matches("<path").count(), 1, "{svg}");
    assert!(svg.contains("width=\"54.8mm\""), "{svg}");
    ok(&origen, "dst", d.path());
}

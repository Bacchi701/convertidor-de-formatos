//! vtracer: convierte una imagen en dibujo vectorial, y un dibujo en contornos de corte.
//!
//! imagen (magick) -> agrandada si es pequeña -> un color por píxel, sin las mezclas del borde ->
//! fronteras compartidas suavizadas (vtracer) -> SVG, o líneas cerradas en milímetros (DXF y PLT).
//! Cada frontera entre dos colores se calcula una sola vez: no quedan rendijas ni solapes.
use super::digitalizar::{self as dig, FONDO, Fondo, Lab, Lienzo, PENDIENTE, Punto};
use super::imagen::{self, Magick};
use crate::{Contexto, Error, Familia, Formato, Motor, Result, Trabajo};
use std::{
    collections::{HashMap, VecDeque},
    fmt::Write as _,
    fs,
};
use vtracer::{
    Color, PointF64, PointI32,
    ir::{Layer, Paint, PathCmd, RegionMask, Segmentation},
    mosaic::{SplineSegmentFitter, compose_mosaic},
};

/// Colores lisos como máximo en un dibujo vectorial.
const MAX_COLORES: usize = 32;
const COLORES_FOTO: usize = 24;
/// Lado largo, en píxeles, con el que se traza.
const LADO: usize = 2000;
const LADO_FOTO: usize = 1000;
/// Más formas que esto es ruido de foto: se alisa hasta bajar de aquí.
const MAX_ZONAS: usize = 2500;
/// Corte: manchas y huecos menores no se pueden pelar del vinilo.
const MOTA_MM2: f32 = 0.5;
/// Corte: un trazo más fino que esto es una línea de dibujo, no una pieza.
const TRAZO_FINO_MM: f32 = 0.5;

const NADA_QUE_CORTAR: &str = "La imagen es de un solo color y no hay nada que recortar.";
const VACIA: &str = "La imagen es completamente transparente y no hay nada que dibujar.";
const DIBUJO_MAL: &str = "No pude abrir este dibujo. Puede que esté dañado.";

pub struct Trazar;

impl Motor for Trazar {
    fn convierte(&self, de: &Formato, a: &Formato) -> bool {
        let imagen = de.familia == Familia::Imagen && de.id != "dtf";
        match a.id {
            "svg" => imagen,
            "dxf" | "plt" => imagen || de.id == "svg",
            _ => false,
        }
    }

    fn convertir(&self, t: &Trabajo, ctx: &Contexto) -> Result<()> {
        (ctx.progreso)(Some(0.02));
        t.copia_segura()?;
        let m = Magick { ctx, dir: t.auxiliar };
        if t.de.id == "svg" {
            let pieza = cortar_dibujo(&m)?;
            escribir_corte(t, &pieza, &t.archivo_salida())?;
            (ctx.progreso)(Some(1.0));
            return Ok(());
        }
        let origen = imagen::preparar(&m, t, &format!("entrada.{}", t.de.id))?;
        // Los cuadros de una animación o las páginas de un TIFF: un resultado por cada uno.
        let n = origen.len();
        for (i, c) in origen.iter().enumerate() {
            ctx.comprobar_cancelacion()?;
            let destino = if n == 1 { t.archivo_salida() } else { t.salida.join(format!("resultado-{:05}.{}", i + 1, t.a.id)) };
            let cuadro = format!("miff:ref.miff[{i}]");
            if t.a.id == "svg" {
                dibujar(&m, &cuadro, c.dpi, &destino)?;
            } else {
                let pieza = cortar_imagen(&m, &cuadro)?;
                escribir_corte(t, &pieza, &destino)?;
            }
            (ctx.progreso)(Some((i + 1) as f32 / n as f32));
        }
        Ok(())
    }
}

// ---------------------------------------------------------------- píxeles

fn medidas(m: &Magick, spec: &str, antes: &[&str]) -> Result<(usize, usize)> {
    let mut args = antes.to_vec();
    args.extend([spec, "-format", "%w %h", "-write", "info:medidas.txt", "null:"]);
    m.escribir(&args, "medidas.txt")?;
    let texto = fs::read_to_string(m.dir.join("medidas.txt"))?;
    let mut n = texto.split_whitespace().map(|x| x.parse().unwrap_or(0));
    Ok((n.next().unwrap_or(0), n.next().unwrap_or(0)))
}

/// Píxeles RGBA de `spec`, al tamaño pedido.
fn cargar(m: &Magick, antes: &[&str], spec: &str, medida: Option<(usize, usize)>, difuminar: f64) -> Result<Lienzo> {
    let destino = medida.map(|(w, h)| format!("{w}x{h}!"));
    let mut args = antes.to_vec();
    args.push(spec);
    if let Some(d) = &destino {
        args.extend(["-filter", "Mitchell", "-resize", d]);
    }
    // Al agrandar mucho, el ruido y los escalones de cada píxel original se verían en la curva.
    let radio = format!("0x{:.2}", difuminar * 0.35);
    if difuminar > 2.0 {
        args.extend(["-blur", &radio]);
    }
    args.extend(["-depth", "8", "-format", "%w %h", "-write", "info:medidas.txt", "rgba:lienzo.rgba"]);
    m.escribir(&args, "lienzo.rgba")?;
    let texto = fs::read_to_string(m.dir.join("medidas.txt"))?;
    let mut n = texto.split_whitespace().map(|x| x.parse().unwrap_or(0));
    let (w, h): (usize, usize) = (n.next().unwrap_or(0), n.next().unwrap_or(0));
    let d = fs::read(m.dir.join("lienzo.rgba"))?;
    if w == 0 || h == 0 || d.len() != w * h * 4 {
        return Err(Error::ResultadoInvalido(format!("{} bytes para {w} x {h}", d.len())));
    }
    Ok(Lienzo { w, h, rgba: d.as_chunks::<4>().0.to_vec() })
}

/// Oklab de cada píxel. Los colores se repiten tanto que conviene recordarlos.
fn a_oklab(l: &Lienzo) -> Vec<Lab> {
    let tabla = dig::lineal();
    let mut visto: HashMap<[u8; 4], Lab> = HashMap::new();
    let mut ultimo = ([0u8; 4], dig::oklab(&tabla, [0; 4]));
    l.rgba
        .iter()
        .map(|&p| {
            if p != ultimo.0 {
                ultimo = (p, *visto.entry(p).or_insert_with(|| dig::oklab(&tabla, p)));
            }
            ultimo.1
        })
        .collect()
}

struct Paleta {
    tonos: Vec<(Lab, [u8; 3])>,
    foto: bool,
}

/// Los colores se sacan de la imagen sin agrandar, donde no hay mezclas inventadas por el escalado.
fn paleta(l: &Lienzo, fondo: Fondo, maximo: usize) -> Result<Paleta> {
    let lab = a_oklab(l);
    let mascara = dig::mascara_fondo(l, &lab, fondo);
    if mascara.iter().all(|&f| f) {
        return Err(Error::motor(VACIA, "todo es fondo o transparente"));
    }
    let (mut tonos, mut foto) = dig::paleta_con(l, &lab, &mascara, maximo, 0.035, 0.0002);
    if foto && maximo > COLORES_FOTO {
        (tonos, foto) = (dig::paleta_con(l, &lab, &mascara, COLORES_FOTO, 0.035, 0.0002).0, true);
    }
    // El color exacto: el que más se repite en las zonas lisas de cada tono, no un promedio.
    let mut cuenta: HashMap<[u8; 4], usize> = HashMap::new();
    for y in 0..l.h {
        for x in 0..l.w {
            let i = y * l.w + x;
            let p = l.rgba[i];
            if !mascara[i] && (x == 0 || l.rgba[i - 1] == p) && (y == 0 || l.rgba[i - l.w] == p) {
                *cuenta.entry(p).or_default() += 1;
            }
        }
    }
    let tabla = dig::lineal();
    let mut mejor = vec![(0usize, [0u8; 3]); tonos.len()];
    let mut ocupa = vec![0usize; tonos.len()];
    for (p, n) in cuenta {
        let c = dig::oklab(&tabla, p);
        let rgb = [p[0], p[1], p[2]];
        for ((t, m), total) in tonos.iter().zip(&mut mejor).zip(&mut ocupa) {
            if dig::dist(t.0, c) < 0.025 {
                *total += n;
                *m = (*m).max((n, rgb));
            }
        }
    }
    for (t, m) in tonos.iter_mut().zip(mejor) {
        if m.0 > 2 {
            t.1 = m.1;
        }
    }
    // El halo que deja un JPG junto a un borde: un tono casi igual a otro que ocupa muchísimo más.
    let antes = tonos.clone();
    let mut i = 0;
    tonos.retain(|t| {
        let propio = ocupa[i];
        i += 1;
        !antes.iter().zip(&ocupa).any(|(o, &n)| n > propio * 20 && dig::dist(o.0, t.0) < 0.07)
    });
    Ok(Paleta { tonos, foto })
}

/// ¿Es `c` una mezcla de `a` y `b`, como la que deja el suavizado de un borde?
fn mezcla(c: [u8; 3], a: [u8; 3], b: [u8; 3]) -> bool {
    let d = |x: [u8; 3], y: [u8; 3], k: usize| f32::from(x[k]) - f32::from(y[k]);
    let largo: f32 = (0..3).map(|k| d(b, a, k).powi(2)).sum();
    if largo < 1.0 {
        return false;
    }
    let t: f32 = (0..3).map(|k| d(c, a, k) * d(b, a, k)).sum::<f32>() / largo;
    (0.08..0.92).contains(&t) && (0..3).map(|k| (d(c, a, k) - d(b, a, k) * t).powi(2)).sum::<f32>() < 40.0 * 40.0
}

/// En el borde entre dos colores, la mezcla puede parecerse a un tercero y dejar una tira de ese
/// color. Las zonas de menos de `2r` píxeles que sean mezcla de sus vecinas se reparten entre ellas.
fn quitar_hilachas(e: &mut [u8], l: &Lienzo, lab: &[Lab], colores: &[(Lab, [u8; 3])], fondo: Fondo, r: usize) {
    let (w, h) = (l.w, l.h);
    // El color real del fondo, para reconocer las mezclas contra él.
    let (mut suma, mut n) = ([0u64; 3], 0u64);
    for (p, _) in l.rgba.iter().zip(e.iter()).filter(|(p, v)| **v == FONDO && p[3] >= 128) {
        (0..3).for_each(|k| suma[k] += u64::from(p[k]));
        n += 1;
    }
    let papel = suma.map(|v| (v / n.max(1)) as u8);
    let (id, zonas) = dig::componentes(e, w, h);
    let color_de = |v: u8| match (v, fondo) {
        (FONDO, Fondo::Color(_)) => Some(papel),
        (FONDO, _) => None,
        _ => Some(colores[usize::from(v)].1),
    };
    let ancha = |p: usize, v: u8| {
        let (x, y) = (p % w, p / w);
        x >= r && y >= r && x + r < w && y + r < h && {
            let q = [p - r, p + r, p - r * w, p + r * w, p - r * w - r, p - r * w + r, p + r * w - r, p + r * w + r];
            q.iter().all(|&j| e[j] == v)
        }
    };
    let mut sobran = Vec::new();
    let mut halo = Vec::new();
    for (n, (v, pix)) in zonas.iter().enumerate() {
        if *v == FONDO || pix.iter().any(|&p| ancha(p as usize, *v)) {
            continue;
        }
        let mut lados: HashMap<u8, usize> = HashMap::new();
        for &p in pix {
            for j in dig::vecinos4(p as usize, w, h) {
                if id[j] != n as u32 {
                    *lados.entry(e[j]).or_default() += 1;
                }
            }
        }
        let total: usize = lados.values().sum();
        let vecinos: Vec<u8> = lados.iter().filter(|(_, c)| **c * 20 >= total).map(|(v, _)| *v).collect();
        let propio = colores[usize::from(*v)].1;
        // Trocitos del color del fondo pegados al borde: el ruido de un JPG, no una pieza.
        if let Fondo::Color(c) = fondo
            && dig::dist(colores[usize::from(*v)].0, c) < 0.07
            && lados.contains_key(&FONDO)
        {
            for &p in pix {
                halo.push(p as usize);
            }
            continue;
        }
        let es = vecinos.iter().any(|&a| {
            vecinos.iter().any(|&b| matches!((color_de(a), color_de(b)), (Some(x), Some(y)) if mezcla(propio, x, y)))
        });
        if es {
            sobran.push(n);
        }
    }
    for p in halo {
        e[p] = FONDO;
    }
    let mut propio = HashMap::new();
    for n in sobran {
        for &p in &zonas[n].1 {
            propio.insert(p as usize, zonas[n].0);
            e[p as usize] = PENDIENTE;
        }
    }
    let mut cola: VecDeque<usize> =
        propio.keys().copied().filter(|&i| dig::vecinos4(i, w, h).any(|j| e[j] != PENDIENTE)).collect();
    cola.make_contiguous().sort_unstable();
    while let Some(i) = cola.pop_front() {
        if e[i] != PENDIENTE {
            continue;
        }
        let elegido = dig::vecinos4(i, w, h)
            .map(|j| e[j])
            .filter(|&v| v != PENDIENTE)
            .map(|v| {
                let d = match (v, fondo) {
                    (FONDO, Fondo::Color(c)) => dig::dist(lab[i], c),
                    (FONDO, Fondo::Transparente) => f32::MAX,
                    _ => dig::dist(lab[i], colores[usize::from(v)].0),
                };
                (d, v)
            })
            .min_by(|a, b| a.0.total_cmp(&b.0));
        let Some((_, v)) = elegido else { continue };
        e[i] = v;
        cola.extend(dig::vecinos4(i, w, h).filter(|&j| e[j] == PENDIENTE));
    }
    // Lo que quedó encerrado entre hilachas vuelve a ser lo que era.
    for (i, v) in propio {
        if e[i] == PENDIENTE {
            e[i] = v;
        }
    }
}

/// Un número de color por píxel, limpio. `escala` son píxeles de trabajo por píxel original.
fn etiquetar(ctx: &Contexto, l: &Lienzo, lab: &[Lab], fondo: Fondo, p: &Paleta, escala: f32, mota: usize) -> Result<Vec<u8>> {
    let mascara = dig::mascara_fondo(l, lab, fondo);
    let mut e = dig::etiquetar(l, lab, &mascara, fondo, &p.tonos);
    ctx.comprobar_cancelacion()?;
    let r = (escala.ceil() as usize).clamp(1, 6);
    quitar_hilachas(&mut e, l, lab, &p.tonos, fondo, r);
    dig::suavizar(&mut e, l.w, l.h, 6);
    let mut minimo = mota.max(2);
    if p.foto {
        dig::alisar(&mut e, l.w, l.h, 2, p.tonos.len());
        minimo = minimo.max(20);
    }
    dig::quitar_motas(&mut e, l.w, l.h, minimo);
    let mut vueltas = 0;
    while vueltas < 4 && dig::componentes(&e, l.w, l.h).1.len() > MAX_ZONAS {
        ctx.comprobar_cancelacion()?;
        dig::alisar(&mut e, l.w, l.h, 2 + vueltas, p.tonos.len());
        minimo *= 2;
        dig::quitar_motas(&mut e, l.w, l.h, minimo);
        vueltas += 1;
    }
    Ok(e)
}

// ---------------------------------------------------------------- formas

/// Una zona conectada de un color: su borde de fuera y sus huecos.
struct Forma {
    color: usize,
    anillos: Vec<Vec<PathCmd>>,
}

/// Fronteras suavizadas. La que comparten dos colores es la misma curva para los dos.
fn formas(e: &[u8], w: usize, h: usize, colores: usize) -> Vec<Forma> {
    let mut seg = Segmentation::new(w as u32, h as u32);
    for c in 0..colores {
        let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
        for (i, _) in e.iter().enumerate().filter(|(_, v)| usize::from(**v) == c) {
            let (x, y) = (i % w, i / w);
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1));
        }
        if x0 >= x1 {
            continue;
        }
        let mut mascara = RegionMask { image: Default::default(), offset: PointI32 { x: x0 as i32, y: y0 as i32 } };
        mascara.image.width = x1 - x0;
        mascara.image.height = y1 - y0;
        mascara.image.pixels = (y0..y1).flat_map(|y| (x0..x1).map(move |x| usize::from(e[y * w + x]) == c)).collect();
        // El «color» de la capa solo sirve para saber de cuál es cada forma.
        seg.layers.push(Layer { paint: Paint::Solid(Color::new(c as u8, 0, 0)), mask: mascara });
    }
    let doc = compose_mosaic(&seg, &SplineSegmentFitter::default(), -1, &[]);
    let dentro = |p: PointF64| PointF64 { x: p.x.clamp(0.0, w as f64), y: p.y.clamp(0.0, h as f64) };
    doc.shapes
        .iter()
        .map(|s| Forma {
            color: usize::from(s.paint.color().r),
            anillos: s
                .path
                .subpaths
                .iter()
                .map(|sub| {
                    sub.commands
                        .iter()
                        .map(|c| match *c {
                            PathCmd::MoveTo(p) => PathCmd::MoveTo(dentro(p)),
                            PathCmd::LineTo(p) => PathCmd::LineTo(dentro(p)),
                            PathCmd::CubicTo(a, b, p) => PathCmd::CubicTo(dentro(a), dentro(b), dentro(p)),
                            PathCmd::Close => PathCmd::Close,
                        })
                        .collect()
                })
                .collect(),
        })
        .collect()
}

// ---------------------------------------------------------------- SVG

fn dibujar(m: &Magick, cuadro: &str, dpi: (f64, f64), destino: &std::path::Path) -> Result<()> {
    let (w, h) = medidas(m, cuadro, &[])?;
    // Para elegir los colores basta una versión de 1200 px, sin agrandar.
    let k = (1200.0 / w.max(h) as f64).min(1.0);
    let chica = (k < 1.0).then(|| (((w as f64 * k) as usize).max(1), ((h as f64 * k) as usize).max(1)));
    let p = paleta(&cargar(m, &[], cuadro, chica, 0.0)?, Fondo::Transparente, MAX_COLORES)?;
    m.ctx.comprobar_cancelacion()?;

    let largo = w.max(h) as f64;
    let lado = if p.foto { LADO_FOTO } else { LADO } as f64;
    // Los logos pequeños se trazan agrandados para que las curvas no salgan a saltos.
    let f = if largo < lado { (lado / largo).min(8.0) } else { lado / largo };
    let (tw, th) = (((w as f64 * f).round() as usize).max(1), ((h as f64 * f).round() as usize).max(1));
    let l = cargar(m, &[], cuadro, Some((tw, th)), f)?;
    let lab = a_oklab(&l);
    let mota = (3.0 * f.max(1.0).powi(2)) as usize;
    let e = etiquetar(m.ctx, &l, &lab, Fondo::Transparente, &p, f as f32, mota)?;
    m.ctx.comprobar_cancelacion()?;
    let zonas = formas(&e, tw, th, p.tonos.len());
    if zonas.is_empty() {
        return Err(Error::motor(VACIA, "sin formas que trazar"));
    }

    let (kx, ky) = (w as f64 / tw as f64, h as f64 / th as f64);
    let mut areas = vec![0usize; p.tonos.len()];
    for &v in e.iter().filter(|&&v| v != FONDO) {
        areas[usize::from(v)] += 1;
    }
    let mut orden: Vec<usize> = (0..p.tonos.len()).filter(|&c| areas[c] > 0).collect();
    orden.sort_by_key(|&c| std::cmp::Reverse(areas[c]));
    let n = |p: PointF64| format!("{} {}", corto(p.x * kx), corto(p.y * ky));
    let mut cuerpo = rendijas(&zonas, &orden, &p.tonos, &n);
    for c in orden {
        let mut d = String::new();
        for anillo in zonas.iter().filter(|z| z.color == c).flat_map(|z| &z.anillos) {
            for cmd in anillo {
                let _ = match *cmd {
                    PathCmd::MoveTo(p) => write!(d, "M{}", n(p)),
                    PathCmd::LineTo(p) => write!(d, "L{}", n(p)),
                    PathCmd::CubicTo(a, b, p) => write!(d, "C{} {} {}", n(a), n(b), n(p)),
                    PathCmd::Close => write!(d, "Z"),
                };
            }
        }
        let [r, g, b] = p.tonos[c].1;
        let _ = writeln!(cuerpo, "<path fill=\"#{r:02x}{g:02x}{b:02x}\" d=\"{d}\"/>");
    }
    let mm = |px: usize, ppp: f64| corto(px as f64 * 25.4 / imagen::dpi_valido(ppp));
    let svg = |ancho: &str, alto: &str| {
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{ancho}\" height=\"{alto}\" \
             viewBox=\"0 0 {w} {h}\" preserveAspectRatio=\"none\">\n{cuerpo}</svg>\n"
        )
    };
    // Antes de entregarlo se pinta al tamaño de trabajo y se compara con la imagen.
    fs::write(m.dir.join("prueba.svg"), svg(&tw.to_string(), &th.to_string()))?;
    comparar(m, &l, p.foto)?;
    fs::write(destino, svg(&format!("{}mm", mm(w, dpi.0)), &format!("{}mm", mm(h, dpi.1))))?;
    Ok(())
}

/// Los programas dejan una rendija clara entre dos formas que se tocan. Debajo de cada frontera
/// compartida, y solo ahí, va una línea fina: la silueta de fuera no engorda.
fn rendijas(zonas: &[Forma], orden: &[usize], tonos: &[(Lab, [u8; 3])], n: &dyn Fn(PointF64) -> String) -> String {
    let mut lineas: Vec<String> = vec![String::new(); orden.len()];
    // Cada tramo compartido aparece dos veces, una en cada sentido.
    let mut vistos: HashMap<String, usize> = HashMap::new();
    for (puesto, &c) in orden.iter().enumerate() {
        for anillo in zonas.iter().filter(|z| z.color == c).flat_map(|z| &z.anillos) {
            let mut desde = None;
            for cmd in anillo {
                let (ida, vuelta, hasta) = match (*cmd, desde) {
                    (PathCmd::LineTo(p), Some(a)) => (format!("L{}", n(p)), format!("{} L{}", n(p), n(a)), p),
                    (PathCmd::CubicTo(b, q, p), Some(a)) => {
                        (format!("C{} {} {}", n(b), n(q), n(p)), format!("{} C{} {} {}", n(p), n(q), n(b), n(a)), p)
                    }
                    (PathCmd::MoveTo(p), _) => {
                        desde = Some(p);
                        continue;
                    }
                    _ => continue,
                };
                let a = n(desde.expect("hay un punto de partida"));
                let tramo = format!("{a} {ida}");
                match vistos.get(&vuelta) {
                    // Se pinta con el color que ocupa más, el primero de los dos.
                    Some(&primero) => {
                        let _ = write!(lineas[primero], "M{tramo}");
                    }
                    None => {
                        vistos.insert(tramo, puesto);
                    }
                }
                desde = Some(hasta);
            }
        }
    }
    let mut s = String::new();
    for (l, &c) in lineas.iter().zip(orden).filter(|(l, _)| !l.is_empty()) {
        let [r, g, b] = tonos[c].1;
        let _ = writeln!(s, "<path fill=\"none\" stroke=\"#{r:02x}{g:02x}{b:02x}\" stroke-width=\"1\" stroke-linecap=\"round\" d=\"{l}\"/>");
    }
    s
}

/// Número con dos decimales como mucho.
fn corto(v: f64) -> String {
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_owned()
}

fn comparar(m: &Magick, original: &Lienzo, foto: bool) -> Result<()> {
    let pintado = cargar(m, &["-background", "none"], "rsvg:prueba.svg", None, 0.0)?;
    if (pintado.w, pintado.h) != (original.w, original.h) {
        return Err(Error::ResultadoInvalido(format!("el dibujo mide {} x {}", pintado.w, pintado.h)));
    }
    let (mut ambos, mut alguno, mut dif) = (0u64, 0u64, 0u64);
    for (a, b) in original.rgba.iter().zip(&pintado.rgba) {
        let (x, y) = (a[3] >= 128, b[3] >= 128);
        alguno += u64::from(x || y);
        if x && y {
            ambos += 1;
            dif += (0..3).map(|k| u64::from(a[k].abs_diff(b[k]))).sum::<u64>();
        }
    }
    let iou = ambos as f64 / alguno.max(1) as f64;
    let color = dif as f64 / (3 * ambos.max(1)) as f64;
    let (minimo, maximo) = if foto { (0.85, 45.0) } else { (0.9, 16.0) };
    if ambos == 0 || iou < minimo || color > maximo {
        return Err(Error::ResultadoInvalido(format!("el dibujo no se parece: cubre {iou:.3}, diferencia de color {color:.1}")));
    }
    Ok(())
}

// ---------------------------------------------------------------- corte

/// Un contorno como puntos.
type Anillo = Vec<(f64, f64)>;
/// Cada zona: su color y sus contornos.
type Planas = Vec<(usize, Vec<Anillo>)>;

/// Contornos cerrados en milímetros, con el origen abajo a la izquierda.
struct Pieza {
    ancho: f64,
    alto: f64,
    /// Color y sus contornos; el primer punto no se repite al final.
    capas: Vec<([u8; 3], Vec<Anillo>)>,
}

fn cortar_imagen(m: &Magick, cuadro: &str) -> Result<Pieza> {
    let op = m.ctx.bordado;
    if !crate::OpcionesBordado::ANCHO_MM.contains(&op.ancho_mm) {
        return Err(Error::motor("El ancho del corte debe estar entre 1 y 40 cm.", op.ancho_mm.to_string()));
    }
    let (w, h) = medidas(m, cuadro, &[])?;
    let k = (1200.0 / w.max(h) as f64).min(1.0);
    let chica = (((w as f64 * k) as usize).max(1), ((h as f64 * k) as usize).max(1));
    let mira = cargar(m, &[], cuadro, (k < 1.0).then_some(chica), 0.0)?;
    let lab = a_oklab(&mira);
    let fondo = dig::elegir_fondo(&mira, &lab, op.quitar_fondo);
    let mascara = dig::mascara_fondo(&mira, &lab, fondo);
    let Some((x0, y0, x1, y1)) = dig::caja(&mascara, mira.w) else {
        return Err(Error::motor(NADA_QUE_CORTAR, "todo es fondo o transparente"));
    };
    let p = paleta(&mira, fondo, usize::from(op.colores.clamp(1, 12)))?;
    // Una imagen lisa y sin transparencia no tiene ninguna forma dentro.
    if p.tonos.len() < 2 && mascara.iter().all(|&f| !f) && mira.rgba.iter().all(|&c| dig::dist(a_uno(c), p.tonos[0].0) < 0.05) {
        return Err(Error::motor(NADA_QUE_CORTAR, "imagen lisa"));
    }
    m.ctx.comprobar_cancelacion()?;

    // Se agranda hasta que lo recortado mida unos 2000 px, sin pasarse con el total.
    let contenido = ((x1 - x0) as f64 / k).max((y1 - y0) as f64 / k);
    let f = (LADO as f64 / contenido).min(3000.0 / w.max(h) as f64).min(8.0);
    let (tw, th) = (((w as f64 * f).round() as usize).max(1), ((h as f64 * f).round() as usize).max(1));
    let l = cargar(m, &[], cuadro, Some((tw, th)), f)?;
    let lab = a_oklab(&l);
    // Píxeles de trabajo por milímetro.
    let s = (x1 - x0) as f64 / k * f / f64::from(op.ancho_mm);
    let mota = (f64::from(MOTA_MM2) * s * s).ceil() as usize;
    let e = etiquetar(m.ctx, &l, &lab, fondo, &p, f as f32, mota)?;
    m.ctx.comprobar_cancelacion()?;
    let zonas = formas(&e, tw, th, p.tonos.len());
    let planas: Planas =
        zonas.iter().map(|z| (z.color, z.anillos.iter().map(|a| aplanar(a, 0.02 * s)).collect())).collect();
    let [bx0, _, bx1, _] = caja_de(&planas).ok_or_else(|| Error::motor(NADA_QUE_CORTAR, "sin formas"))?;
    // La medida pedida es la de lo que se corta.
    montar(&p, &planas, (bx1 - bx0) / f64::from(op.ancho_mm), false)
}

fn a_uno(p: [u8; 4]) -> Lab {
    dig::oklab(&dig::lineal(), p)
}

fn cortar_dibujo(m: &Magick) -> Result<Pieza> {
    let mal = |e: Error| match e {
        Error::Cancelado => e,
        otro => Error::motor(DIBUJO_MAL, otro.detalle().unwrap_or_else(|| otro.to_string())),
    };
    // A 96 ppp, un píxel es un píxel de CSS: de ahí sale la medida real.
    let (w96, h96) = medidas(m, "rsvg:entrada.svg", &["-background", "none", "-density", "96"]).map_err(mal)?;
    let largo_mm = w96.max(h96) as f64 * 25.4 / 96.0;
    // Al menos 12 px por mm para que no se corten las líneas finas.
    let lado = (largo_mm * 12.0).clamp(2000.0, 4000.0);
    let densidad = format!("{:.3}", (96.0 * lado / w96.max(h96).max(1) as f64).max(1.0));
    let l = cargar(m, &["-background", "none", "-density", &densidad], "rsvg:entrada.svg", None, 0.0).map_err(mal)?;
    let s = densidad.parse::<f64>().unwrap_or(96.0) / 25.4;
    let fondo = Fondo::Transparente;
    let lab = a_oklab(&l);
    let mascara = dig::mascara_fondo(&l, &lab, fondo);
    if mascara.iter().all(|&f| f) {
        return Err(Error::motor(NADA_QUE_CORTAR, "dibujo en blanco"));
    }
    let (tonos, _) = dig::paleta_con(&l, &lab, &mascara, MAX_COLORES, 0.035, 0.0002);
    let p = Paleta { tonos, foto: false };
    m.ctx.comprobar_cancelacion()?;
    let mota = (f64::from(MOTA_MM2) * s * s).ceil() as usize;
    let e = etiquetar(m.ctx, &l, &lab, fondo, &p, 1.0, mota)?;
    let zonas = formas(&e, l.w, l.h, p.tonos.len());
    let planas: Planas = zonas
        .iter()
        .map(|z| {
            let anillos = z.anillos.iter().map(|a| aplanar(a, 0.02 * s)).collect();
            (z.color, linea_de_corte(anillos, f64::from(TRAZO_FINO_MM) * s))
        })
        .collect();
    montar(&p, &planas, s, true)
}

/// Área con signo.
fn area(a: &[(f64, f64)]) -> f64 {
    a.iter().zip(a.iter().cycle().skip(1)).map(|(p, q)| p.0 * q.1 - q.0 * p.1).sum::<f64>() / 2.0
}

fn perimetro(a: &[(f64, f64)]) -> f64 {
    a.iter().zip(a.iter().cycle().skip(1)).map(|(p, q)| (q.0 - p.0).hypot(q.1 - p.1)).sum()
}

/// Una línea cerrada dibujada con grosor tiene borde de fuera y de dentro: cortar los dos daría una
/// tira imposible de pelar. Se deja un solo corte por el centro de la línea.
fn linea_de_corte(anillos: Vec<Anillo>, fino: f64) -> Vec<Anillo> {
    if anillos.len() != 2 {
        return anillos;
    }
    let (a, b) = (area(&anillos[0]).abs(), area(&anillos[1]).abs());
    let grosor = 2.0 * (a - b).abs() / (perimetro(&anillos[0]) + perimetro(&anillos[1]));
    if grosor >= fino {
        return anillos;
    }
    let fuera = &anillos[usize::from(b > a)];
    let n = fuera.len();
    let giro = area(fuera).signum();
    // Hacia dentro, media línea.
    let normal = |p: (f64, f64), q: (f64, f64)| {
        let (dx, dy) = (q.0 - p.0, q.1 - p.1);
        let l = dx.hypot(dy).max(1e-9);
        (-dy / l * giro, dx / l * giro)
    };
    let centro = (0..n)
        .map(|i| {
            let (p, q, r) = (fuera[(i + n - 1) % n], fuera[i], fuera[(i + 1) % n]);
            let (u, v) = (normal(p, q), normal(q, r));
            let d = (grosor / 2.0) / (1.0 + u.0 * v.0 + u.1 * v.1).max(0.5);
            (q.0 + (u.0 + v.0) * d, q.1 + (u.1 + v.1) * d)
        })
        .collect();
    vec![centro]
}

/// El contorno como puntos, sin alejarse de la curva más de `tolerancia`.
fn aplanar(anillo: &[PathCmd], tolerancia: f64) -> Anillo {
    fn curva(v: &mut Anillo, p: [(f64, f64); 4], tol: f64, hondo: u8) {
        let lejos = |q: (f64, f64), t: f64| {
            (q.0 - (p[0].0 + (p[3].0 - p[0].0) * t)).hypot(q.1 - (p[0].1 + (p[3].1 - p[0].1) * t))
        };
        if hondo >= 12 || lejos(p[1], 1.0 / 3.0).max(lejos(p[2], 2.0 / 3.0)) * 0.75 <= tol {
            v.push(p[3]);
            return;
        }
        let medio = |a: (f64, f64), b: (f64, f64)| ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
        let (a, b, c) = (medio(p[0], p[1]), medio(p[1], p[2]), medio(p[2], p[3]));
        let (d, e) = (medio(a, b), medio(b, c));
        let f = medio(d, e);
        curva(v, [p[0], a, d, f], tol, hondo + 1);
        curva(v, [f, e, c, p[3]], tol, hondo + 1);
    }
    let mut v: Anillo = Vec::new();
    let par = |p: PointF64| (p.x, p.y);
    for c in anillo {
        match *c {
            PathCmd::MoveTo(p) | PathCmd::LineTo(p) => v.push(par(p)),
            PathCmd::CubicTo(a, b, p) => {
                let desde = v.last().copied().unwrap_or(par(a));
                curva(&mut v, [desde, par(a), par(b), par(p)], tolerancia, 0);
            }
            PathCmd::Close => {}
        }
    }
    v
}

fn caja_de(planas: &Planas) -> Option<[f64; 4]> {
    let mut c = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    for &(x, y) in planas.iter().flat_map(|p| &p.1).flatten() {
        c = [c[0].min(x), c[1].min(y), c[2].max(x), c[3].max(y)];
    }
    (c[0] < c[2] && c[1] < c[3]).then_some(c)
}

/// Pasa los puntos a milímetros, con la Y hacia arriba, y quita los que sobran.
fn montar(p: &Paleta, planas: &Planas, s: f64, dibujo: bool) -> Result<Pieza> {
    let vacio = || Error::motor(NADA_QUE_CORTAR, "sin contornos");
    let [x0, y0, x1, y1] = caja_de(planas).ok_or_else(vacio)?;
    let mm = |(x, y): (f64, f64)| ((x - x0) / s, (y1 - y) / s);
    let mut areas = vec![0.0; p.tonos.len()];
    let mut capas: Vec<Vec<Anillo>> = vec![Vec::new(); p.tonos.len()];
    for (color, anillos) in planas {
        for a in anillos {
            let puntos: Anillo = a.iter().map(|&q| mm(q)).collect();
            let v = adelgazar(&puntos, 0.03);
            let sup = area(&v).abs();
            // En un dibujo una línea fina casi no tiene área, pero es un corte de verdad.
            if v.len() < 3 || (!dibujo && sup < f64::from(MOTA_MM2) * 0.8) || sup < 0.05 {
                continue;
            }
            areas[*color] += sup;
            capas[*color].push(v);
        }
    }
    let mut orden: Vec<usize> = (0..capas.len()).filter(|&c| !capas[c].is_empty()).collect();
    orden.sort_by(|&a, &b| areas[b].total_cmp(&areas[a]));
    if orden.is_empty() {
        return Err(vacio());
    }
    Ok(Pieza {
        ancho: (x1 - x0) / s,
        alto: (y1 - y0) / s,
        capas: orden.into_iter().map(|c| (p.tonos[c].1, std::mem::take(&mut capas[c]))).collect(),
    })
}

/// Douglas y Peucker sobre un contorno cerrado: se parte por el punto más lejano del primero.
fn adelgazar(p: &[(f64, f64)], tolerancia: f32) -> Anillo {
    if p.len() < 4 {
        return p.to_vec();
    }
    let lejos = |q: &(f64, f64)| (q.0 - p[0].0).hypot(q.1 - p[0].1);
    let k = (1..p.len()).max_by(|&a, &b| lejos(&p[a]).total_cmp(&lejos(&p[b]))).expect("hay puntos");
    let f: Vec<Punto> = p.iter().map(|q| (q.0 as f32, q.1 as f32)).collect();
    let mut v = dig::simplificar(&f[..=k], tolerancia);
    let mut vuelta = f[k..].to_vec();
    vuelta.push(f[0]);
    v.pop();
    v.extend(dig::simplificar(&vuelta, tolerancia));
    v.pop();
    v.dedup_by(|a, b| (a.0 - b.0).hypot(a.1 - b.1) < 0.03);
    if v.len() > 1 && (v[0].0 - v[v.len() - 1].0).hypot(v[0].1 - v[v.len() - 1].1) < 0.03 {
        v.pop();
    }
    v.into_iter().map(|q| (f64::from(q.0), f64::from(q.1))).collect()
}

// ---------------------------------------------------------------- DXF y PLT

fn escribir_corte(t: &Trabajo, p: &Pieza, destino: &std::path::Path) -> Result<()> {
    let texto = if t.a.id == "dxf" { dxf(p) } else { plt(p) };
    fs::write(destino, &texto)?;
    let leido = fs::read_to_string(destino)?;
    let contornos = if t.a.id == "dxf" { releer_dxf(&leido) } else { releer_plt(&leido) };
    let esperados: usize = p.capas.iter().map(|c| c.1.len()).sum();
    let bien = contornos.is_some_and(|v| {
        let puntos = v.iter().flatten();
        let ancho = puntos.clone().map(|q| q.0).fold(0.0, f64::max);
        let alto = puntos.clone().map(|q| q.1).fold(0.0, f64::max);
        v.len() == esperados
            && puntos.clone().all(|q| q.0 >= 0.0 && q.1 >= 0.0)
            && (ancho - p.ancho).abs() < 0.2
            && (alto - p.alto).abs() < 0.2
    });
    if bien { Ok(()) } else { Err(Error::ResultadoInvalido("los contornos escritos no cuadran".into())) }
}

/// El color de AutoCAD (1 a 255) más parecido.
fn aci(c: [u8; 3]) -> u8 {
    const BASE: [[u8; 3]; 9] =
        [[255, 0, 0], [255, 255, 0], [0, 255, 0], [0, 255, 255], [0, 0, 255], [255, 0, 255], [0, 0, 0], [128, 128, 128], [192, 192, 192]];
    let rueda = |n: u8| -> [u8; 3] {
        let tono = (f64::from(n / 10) - 1.0) * 15.0;
        let valor = [1.0, 0.65, 0.5, 0.3, 0.15][usize::from(n % 10 / 2)];
        let saturacion = if n % 2 == 1 { 0.5 } else { 1.0 };
        [5.0, 3.0, 1.0].map(|d| {
            let k = (d + tono / 60.0) % 6.0;
            (valor * (1.0 - saturacion * k.min(4.0 - k).clamp(0.0, 1.0)) * 255.0f64).round() as u8
        })
    };
    let dist = |a: [u8; 3]| (0..3).map(|k| u32::from(a[k].abs_diff(c[k])).pow(2)).sum::<u32>();
    (1..=9u8)
        .map(|n| (dist(BASE[usize::from(n - 1)]), n))
        .chain((10..=249u8).map(|n| (dist(rueda(n)), n)))
        .chain((250..=254u8).map(|n| (dist([0x33 + (n - 250) * 0x2b; 3]), n)))
        .min()
        .map_or(7, |m| m.1)
}

/// DXF de AutoCAD R12, el que abren casi todos los programas de corte.
fn dxf(p: &Pieza) -> String {
    fn par(s: &mut String, codigo: u16, valor: impl std::fmt::Display) {
        let _ = write!(s, "{codigo}\r\n{valor}\r\n");
    }
    let n = |v: f64| format!("{:.3}", v.max(0.0));
    let nombres: Vec<String> =
        p.capas.iter().enumerate().map(|(i, (c, _))| format!("COLOR_{}_{:02X}{:02X}{:02X}", i + 1, c[0], c[1], c[2])).collect();
    let mut s = String::new();
    par(&mut s, 0, "SECTION");
    par(&mut s, 2, "HEADER");
    par(&mut s, 9, "$ACADVER");
    par(&mut s, 1, "AC1009");
    // Milímetros.
    par(&mut s, 9, "$INSUNITS");
    par(&mut s, 70, 4);
    par(&mut s, 9, "$MEASUREMENT");
    par(&mut s, 70, 1);
    for (nombre, x, y) in [("$EXTMIN", 0.0, 0.0), ("$EXTMAX", p.ancho, p.alto)] {
        par(&mut s, 9, nombre);
        par(&mut s, 10, n(x));
        par(&mut s, 20, n(y));
    }
    par(&mut s, 0, "ENDSEC");
    par(&mut s, 0, "SECTION");
    par(&mut s, 2, "TABLES");
    par(&mut s, 0, "TABLE");
    par(&mut s, 2, "LTYPE");
    par(&mut s, 70, 1);
    par(&mut s, 0, "LTYPE");
    par(&mut s, 2, "CONTINUOUS");
    par(&mut s, 70, 0);
    par(&mut s, 3, "Solid line");
    par(&mut s, 72, 65);
    par(&mut s, 73, 0);
    par(&mut s, 40, "0.0");
    par(&mut s, 0, "ENDTAB");
    par(&mut s, 0, "TABLE");
    par(&mut s, 2, "LAYER");
    par(&mut s, 70, nombres.len());
    for (nombre, (c, _)) in nombres.iter().zip(&p.capas) {
        par(&mut s, 0, "LAYER");
        par(&mut s, 2, nombre);
        par(&mut s, 70, 0);
        par(&mut s, 62, aci(*c));
        par(&mut s, 6, "CONTINUOUS");
    }
    par(&mut s, 0, "ENDTAB");
    par(&mut s, 0, "ENDSEC");
    par(&mut s, 0, "SECTION");
    par(&mut s, 2, "ENTITIES");
    for (nombre, (_, contornos)) in nombres.iter().zip(&p.capas) {
        for v in contornos {
            par(&mut s, 0, "POLYLINE");
            par(&mut s, 8, nombre);
            par(&mut s, 66, 1);
            par(&mut s, 70, 1);
            par(&mut s, 10, "0.0");
            par(&mut s, 20, "0.0");
            par(&mut s, 30, "0.0");
            for &(x, y) in v {
                par(&mut s, 0, "VERTEX");
                par(&mut s, 8, nombre);
                par(&mut s, 10, n(x));
                par(&mut s, 20, n(y));
                par(&mut s, 30, "0.0");
            }
            par(&mut s, 0, "SEQEND");
            par(&mut s, 8, nombre);
        }
    }
    par(&mut s, 0, "ENDSEC");
    par(&mut s, 0, "EOF");
    s
}

/// HPGL: 40 unidades por milímetro y una pluma por color; a partir del noveno color se repiten.
fn plt(p: &Pieza) -> String {
    let u = |(x, y): (f64, f64)| ((x * 40.0).round().max(0.0) as i64, (y * 40.0).round().max(0.0) as i64);
    let mut s = String::from("IN;PA;\n");
    for (i, (_, contornos)) in p.capas.iter().enumerate() {
        let _ = writeln!(s, "SP{};", i % 8 + 1);
        for c in contornos {
            let mut v: Vec<(i64, i64)> = c.iter().map(|&q| u(q)).collect();
            v.dedup();
            v.push(v[0]);
            let _ = write!(s, "PU{},{};PD", v[0].0, v[0].1);
            let puntos: Vec<String> = v[1..].iter().map(|q| format!("{},{}", q.0, q.1)).collect();
            let _ = writeln!(s, "{};", puntos.join(","));
        }
    }
    s.push_str("PU;SP0;\n");
    s
}

/// Contornos de un DXF propio, leídos solo del texto. `None` si alguno está abierto o vacío.
fn releer_dxf(s: &str) -> Option<Vec<Anillo>> {
    let mut lineas = s.lines();
    let mut v: Vec<Anillo> = Vec::new();
    let (mut tipo, mut x, mut abierta, mut fin) = ("", 0.0, false, false);
    while let (Some(c), Some(valor)) = (lineas.next(), lineas.next()) {
        match c.trim() {
            "0" => {
                tipo = valor;
                match valor {
                    "POLYLINE" if !abierta => {
                        abierta = true;
                        v.push(Vec::new());
                    }
                    "SEQEND" if abierta && v.last()?.len() >= 3 => abierta = false,
                    "VERTEX" if abierta => {}
                    "POLYLINE" | "SEQEND" | "VERTEX" => return None,
                    "EOF" => fin = true,
                    _ => {}
                }
            }
            "70" if tipo == "POLYLINE" && valor != "1" => return None,
            "10" if tipo == "VERTEX" => x = valor.parse().ok()?,
            "20" if tipo == "VERTEX" => v.last_mut()?.push((x, valor.parse().ok()?)),
            _ => {}
        }
    }
    (fin && !abierta && !v.is_empty()).then_some(v)
}

fn releer_plt(s: &str) -> Option<Vec<Anillo>> {
    let mut v = Vec::new();
    let mut desde = None;
    for orden in s.split(';').map(str::trim) {
        if let Some(r) = orden.strip_prefix("PU") {
            desde = r.split_once(',').and_then(|(x, y)| Some((x.parse::<i64>().ok()?, y.parse::<i64>().ok()?)));
        } else if let Some(r) = orden.strip_prefix("PD") {
            let n: Vec<i64> = r.split(',').map(|x| x.parse().ok()).collect::<Option<_>>()?;
            let inicio = desde?;
            if n.len() < 4 || !n.len().is_multiple_of(2) || (n[n.len() - 2], n[n.len() - 1]) != inicio {
                return None;
            }
            v.push(n.chunks(2).map(|p| (p[0] as f64 / 40.0, p[1] as f64 / 40.0)).collect());
        }
    }
    (s.starts_with("IN;") && s.trim_end().ends_with("PU;SP0;") && !v.is_empty()).then_some(v)
}

//! Trazar con los motores reales: el SVG se pinta y se compara con la imagen, y los contornos de
//! corte se leen y se rellenan aquí, sin usar el código que los escribió.
mod comun;

use comun::{convertir, ctx, motor};
use nucleo::{Contexto, Conversor, Error, OpcionesBordado, por_id};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    sync::OnceLock,
    time::{Duration, Instant},
};

/// Lienzo de 1000 x 700 sin ninguna simetría. El dibujo va de x=60 a x=940 y de y=80 a y=621.
/// Hay un anillo, una línea fina, letras (U y A) y esquinas rectas.
const LOGO: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="1000" height="700" viewBox="0 0 1000 700">
<path fill="#d62030" d="M60,80 L420,80 L420,230 L250,230 L250,380 L60,380 Z"/>
<path fill="#1450a0" fill-rule="evenodd" d="M740,110 a200,200 0 1 0 0.1,0 Z M740,200 a110,110 0 1 1 -0.1,0 Z"/>
<path fill="none" stroke="#14803c" stroke-width="7" d="M70,450 C200,400 320,520 500,455"/>
<path fill="#14803c" d="M80,500 h45 v80 h65 v40 h-110 Z"/>
<path fill="none" stroke="#1450a0" stroke-width="16" d="M240,505 v80 q0,28 35,28 q35,0 35,-28 v-80"/>
<path fill="#d62030" d="M350,620 l50,-120 h35 l50,120 h-38 l-9,-25 h-42 l-9,25 Z M408,565 h20 l-10,-30 Z"/>
</svg>"##;

const ROJO: [u8; 3] = [0xd6, 0x20, 0x30];
const AZUL: [u8; 3] = [0x14, 0x50, 0xa0];
const VERDE: [u8; 3] = [0x14, 0x80, 0x3c];
const BLANCO: [u8; 3] = [255; 3];
const PROPORCION: f64 = 541.0 / 880.0;

fn magick(args: &[&str]) -> String {
    motor("imagemagick/magick.exe", args)
}

fn s(p: &Path) -> &str {
    p.to_str().unwrap()
}

/// Dibujos de partida; se fabrican una sola vez.
fn fabrica() -> &'static Path {
    static F: OnceLock<tempfile::TempDir> = OnceLock::new();
    F.get_or_init(|| {
        let d = tempfile::tempdir().unwrap();
        let p = |n: &str| d.path().join(n);
        fs::write(p("logo.svg"), LOGO).unwrap();
        for (n, densidad) in [("200", "19.2"), ("1500", "144")] {
            let t = p(&format!("t{n}.png"));
            magick(&["-background", "none", "-density", densidad, s(&p("logo.svg")), &format!("png32:{}", s(&t))]);
            magick(&[s(&t), "-background", "white", "-flatten", &format!("png24:{}", s(&p(&format!("b{n}.png"))))]);
            magick(&[s(&p(&format!("b{n}.png"))), "-quality", "85", s(&p(&format!("j{n}.jpg")))]);
        }
        magick(&["-seed", "7", "-size", "900x700", "plasma:fractal", "-quality", "90", s(&p("foto.jpg"))]);
        d
    })
    .path()
}

fn opciones(ancho_mm: f32, colores: u8) -> Contexto {
    let mut c = ctx();
    c.bordado = OpcionesBordado { ancho_mm, colores, quitar_fondo: true };
    c
}

fn pasar(origen: &Path, a: &str, carpeta: &Path, c: &Contexto) -> Result<PathBuf, Error> {
    let t = Instant::now();
    let r = Conversor::default().convertir(origen, por_id(a).unwrap(), carpeta, c).map(|r| r.ruta);
    eprintln!("{} -> {a}: {:.1} s", origen.file_name().unwrap().to_string_lossy(), t.elapsed().as_secs_f32());
    r
}

fn ok(origen: &Path, a: &str, carpeta: &Path, c: &Contexto) -> PathBuf {
    pasar(origen, a, carpeta, c)
        .unwrap_or_else(|e| panic!("{} -> {a}: {e}\n{}", origen.display(), e.detalle().unwrap_or_default()))
}

// ---------------------------------------------------------------- píxeles

struct Imagen {
    px: Vec<[u8; 4]>,
}

/// Píxeles de cualquier imagen o dibujo, al tamaño pedido.
fn pixeles(origen: &str, w: usize, h: usize) -> Imagen {
    let d = tempfile::tempdir().unwrap();
    let salida = d.path().join("p.rgba");
    magick(&["-background", "none", origen, "-resize", &format!("{w}x{h}!"), "-depth", "8", &format!("rgba:{}", s(&salida))]);
    let px = fs::read(salida).unwrap().as_chunks::<4>().0.to_vec();
    assert_eq!(px.len(), w * h);
    Imagen { px }
}

fn medidas(p: &Path) -> (usize, usize) {
    let t = magick(&["identify", "-format", "%w %h\n", s(p)]);
    let (w, h) = t.lines().next().unwrap().split_once(' ').unwrap();
    (w.parse().unwrap(), h.parse().unwrap())
}

/// Lo dibujado: opaco y que no sea el blanco del papel.
fn tinta(p: [u8; 4]) -> bool {
    p[3] >= 128 && p[..3].iter().any(|&c| c < 200)
}

fn iou(a: &[bool], b: &[bool]) -> f64 {
    let ambos = a.iter().zip(b).filter(|(a, b)| **a && **b).count();
    let alguno = a.iter().zip(b).filter(|(a, b)| **a || **b).count();
    ambos as f64 / alguno.max(1) as f64
}

/// Parecido de la silueta y diferencia media de color donde las dos tienen algo.
fn parecido(a: &Imagen, b: &Imagen) -> (f64, f64) {
    let (ma, mb): (Vec<bool>, Vec<bool>) = (a.px.iter().map(|&p| tinta(p)).collect(), b.px.iter().map(|&p| tinta(p)).collect());
    let (mut n, mut dif) = (0usize, 0u64);
    for (x, y) in a.px.iter().zip(&b.px) {
        if x[3] >= 128 && y[3] >= 128 {
            n += 1;
            dif += (0..3).map(|k| u64::from(x[k].abs_diff(y[k]))).sum::<u64>();
        }
    }
    (iou(&ma, &mb), dif as f64 / (3 * n.max(1)) as f64)
}

fn atributo<'a>(svg: &'a str, nombre: &str) -> &'a str {
    let i = svg.find(&format!(" {nombre}=\"")).unwrap() + nombre.len() + 3;
    &svg[i..i + svg[i..].find('"').unwrap()]
}

fn colores_svg(svg: &str) -> BTreeSet<[u8; 3]> {
    svg.split(" fill=\"#")
        .skip(1)
        .map(|t| {
            let c = u32::from_str_radix(&t[..6], 16).unwrap();
            [(c >> 16) as u8, (c >> 8) as u8, c as u8]
        })
        .collect()
}

fn cerca(a: [u8; 3], b: [u8; 3]) -> bool {
    a.iter().zip(b).all(|(x, y)| x.abs_diff(y) <= 5)
}

fn estan(colores: impl IntoIterator<Item = [u8; 3]>, esperados: &[[u8; 3]], que: &str) {
    let v: Vec<[u8; 3]> = colores.into_iter().collect();
    assert_eq!(v.len(), esperados.len(), "{que}: {v:02x?}");
    for &e in esperados {
        assert!(v.iter().any(|&c| cerca(c, e)), "{que}: falta {e:02x?} en {v:02x?}");
    }
}

// ---------------------------------------------------------------- imagen a SVG

#[test]
fn logo_a_svg_en_dos_tamanos_y_tres_fondos() {
    let d = tempfile::tempdir().unwrap();
    for n in ["200", "1500"] {
        for (nombre, fondo) in [(format!("t{n}.png"), false), (format!("b{n}.png"), true), (format!("j{n}.jpg"), true)] {
            let origen = fabrica().join(&nombre);
            let antes = fs::read(&origen).unwrap();
            let r = ok(&origen, "svg", &d.path().join(&nombre), &ctx());
            assert_eq!(fs::read(&origen).unwrap(), antes, "el original cambió");
            let svg = fs::read_to_string(&r).unwrap();
            assert!(!svg.contains("<image") && !svg.contains("base64"), "{nombre}: lleva una foto dentro");
            assert!(svg.matches('C').count() > 20, "{nombre}: sin curvas");
            let (w, h) = medidas(&origen);
            assert_eq!(atributo(&svg, "viewBox"), format!("0 0 {w} {h}"));
            let mm: f64 = atributo(&svg, "width").trim_end_matches("mm").parse().unwrap();
            assert!((mm - w as f64 * 25.4 / 96.0).abs() < 0.1, "{nombre}: {mm} mm");
            let mut esperados = vec![ROJO, AZUL, VERDE];
            if fondo {
                esperados.push(BLANCO);
            }
            estan(colores_svg(&svg), &esperados, &nombre);

            // La referencia es el dibujo exacto, no la imagen: así se ve lo que se gana al trazar.
            let original = pixeles(s(&origen), w, h);
            let pintado = pixeles(&format!("rsvg:{}", s(&r)), w, h);
            let (cubre, color) = parecido(&original, &pintado);
            let volteada: Vec<bool> =
                (0..w * h).map(|i| tinta(pintado.px[i / w * w + (w - 1 - i % w)])).collect();
            let recta: Vec<bool> = original.px.iter().map(|&p| tinta(p)).collect();
            eprintln!("{nombre}: IoU {cubre:.4}, color {color:.2}, {} KB", svg.len() / 1024);
            assert!(cubre > if n == "200" { 0.955 } else { 0.985 }, "{nombre}: IoU {cubre}");
            assert!(color < if n == "200" { 6.0 } else { 2.0 }, "{nombre}: color {color}");
            assert!(iou(&recta, &volteada) < 0.6, "{nombre}: reflejado");
            // Sin fondo, las esquinas siguen vacías; con fondo, sigue siendo blanco.
            assert_eq!(pintado.px[w - 1 + (h - 1) * w][3], if fondo { 255 } else { 0 }, "{nombre}");
            // Sin rendijas donde se tocan dos colores: con fondo no puede verse nada transparente.
            if fondo {
                let huecos = pintado.px.iter().filter(|p| p[3] < 235).count();
                assert_eq!(huecos, 0, "{nombre}: {huecos} píxeles con rendija");
            }
        }
    }
}

#[test]
fn colores_parecidos_franjas_y_semitransparencia() {
    let d = tempfile::tempdir().unwrap();
    let franjas = d.path().join("franjas.png");
    let colores: [&str; 12] = [
        "#ffffff", "#e4e4e4", "#000000", "#d62030", "#f26a21", "#ffd400", "#14803c", "#7ac143", "#1450a0", "#35a7e0", "#6a2c91", "#8a5a2b",
    ];
    let mut args: Vec<String> = vec!["-size".into(), "600x300".into(), "xc:none".into(), "+antialias".into()];
    for (i, c) in colores.iter().enumerate() {
        args.extend(["-fill".into(), (*c).into(), "-draw".into(), format!("rectangle {},20 {},279", i * 50, i * 50 + 49)]);
    }
    args.push(format!("png32:{}", s(&franjas)));
    magick(&args.iter().map(String::as_str).collect::<Vec<_>>());
    let r = ok(&franjas, "svg", d.path(), &ctx());
    let hallados = colores_svg(&fs::read_to_string(r).unwrap());
    let esperados: Vec<[u8; 3]> = colores
        .iter()
        .map(|c| {
            let n = u32::from_str_radix(&c[1..], 16).unwrap();
            [(n >> 16) as u8, (n >> 8) as u8, n as u8]
        })
        .collect();
    estan(hallados, &esperados, "franjas");
}

#[test]
fn ai_y_pdf_llegan_a_svg() {
    let d = tempfile::tempdir().unwrap();
    let pdf = d.path().join("logo.pdf");
    magick(&[s(&fabrica().join("b1500.png")), "-units", "PixelsPerInch", "-density", "144", &format!("pdf:{}", s(&pdf))]);
    let ai = d.path().join("diseño.ai");
    fs::copy(&pdf, &ai).unwrap();
    for origen in [&pdf, &ai] {
        let r = ok(origen, "svg", &d.path().join("svg"), &ctx());
        let svg = fs::read_to_string(r).unwrap();
        assert!(!svg.contains("<image"));
        estan(colores_svg(&svg), &[ROJO, AZUL, VERDE, BLANCO], "pdf");
    }
}

#[test]
fn png_y_jpg_a_los_formatos_de_imprenta() {
    let d = tempfile::tempdir().unwrap();
    for (origen, a) in [("t200.png", "eps"), ("j200.jpg", "emf"), ("t200.png", "wmf"), ("t200.png", "odg")] {
        let r = ok(&fabrica().join(origen), a, &d.path().join(a), &ctx());
        let datos = fs::read(&r).unwrap();
        match a {
            "eps" => {
                let t = String::from_utf8_lossy(&datos);
                assert!(t.starts_with("%!PS-Adobe") && !t.contains("colorimage"), "EPS con foto dentro");
                assert!(t.lines().any(|l| l.ends_with(" ct") || l.contains(" ct ")), "EPS sin curvas");
            }
            "odg" => assert!(datos.starts_with(b"PK")),
            _ => {
                let png = convertir(&r, "png", &d.path().join(format!("ver-{a}"))).ruta;
                // La vista de un dibujo se recorta a lo que tiene pintado; el blanco del JPG también cuenta.
                let (w, h) = medidas(&png);
                let esperada = if origen.ends_with("jpg") { 0.7 } else { PROPORCION };
                assert!((h as f64 / w as f64 - esperada).abs() < 0.03, "{a}: {w} x {h}");
                let logo = fabrica().join("t1500.png");
                let original = if origen.ends_with("jpg") { pixeles(s(&logo), 880, 541) } else { recorte(&logo, 880, 541, &[]) };
                let visto = if origen.ends_with("jpg") { pixeles(s(&png), 880, 541) } else { recorte(&png, 880, 541, &[]) };
                let (cubre, _) = parecido(&original, &visto);
                assert!(cubre > 0.9, "{a}: IoU {cubre}");
            }
        }
    }
}

#[test]
fn foto_a_svg_en_poco_tiempo_y_poco_peso() {
    let d = tempfile::tempdir().unwrap();
    let foto = fabrica().join("foto.jpg");
    let t = Instant::now();
    let r = ok(&foto, "svg", d.path(), &ctx());
    // Las otras pruebas corren a la vez.
    assert!(t.elapsed() < Duration::from_secs(40), "lento: {:?}", t.elapsed());
    let svg = fs::read_to_string(&r).unwrap();
    let n = colores_svg(&svg).len();
    let (cubre, color) = parecido(&pixeles(s(&foto), 450, 350), &pixeles(&format!("rsvg:{}", s(&r)), 450, 350));
    eprintln!("foto: {n} colores, {} KB, IoU {cubre:.3}, color {color:.1}", svg.len() / 1024);
    assert!((8..=24).contains(&n) && svg.len() < 3_000_000 && !svg.contains("<image"));
    assert!(color < 25.0);
}

// ---------------------------------------------------------------- lectura de los cortes

type Contorno = Vec<(f64, f64)>;
/// Capa o pluma y sus contornos, en mm con la Y hacia arriba.
type Capas = BTreeMap<String, Vec<Contorno>>;

fn leer_dxf(p: &Path) -> Capas {
    let t = fs::read_to_string(p).unwrap();
    assert!(t.is_ascii() && t.contains("AC1009") && t.trim_end().ends_with("EOF"));
    let v: Vec<&str> = t.lines().map(str::trim).collect();
    let mut capas = Capas::new();
    let (mut tipo, mut capa, mut x, mut actual) = ("", String::new(), 0.0, None::<Contorno>);
    for par in v.chunks(2) {
        match par[0] {
            "0" => {
                tipo = par[1];
                if tipo == "POLYLINE" {
                    assert!(actual.is_none());
                    actual = Some(Vec::new());
                } else if tipo == "SEQEND" {
                    capas.entry(capa.clone()).or_default().push(actual.take().expect("SEQEND suelto"));
                }
            }
            "8" => capa = par[1].to_owned(),
            "70" if tipo == "POLYLINE" => assert_eq!(par[1], "1", "polilínea abierta"),
            "10" if tipo == "VERTEX" => x = par[1].parse().unwrap(),
            "20" if tipo == "VERTEX" => actual.as_mut().unwrap().push((x, par[1].parse().unwrap())),
            _ => {}
        }
    }
    assert!(actual.is_none());
    capas
}

fn leer_plt(p: &Path) -> Capas {
    let t = fs::read_to_string(p).unwrap();
    assert!(t.is_ascii() && t.starts_with("IN;") && t.trim_end().ends_with("PU;SP0;"), "{t}");
    let mut capas = Capas::new();
    let (mut pluma, mut desde) = (String::new(), (0i64, 0i64));
    for o in t.split(';').map(str::trim) {
        let par = |r: &str| -> Vec<i64> { r.split(',').map(|x| x.parse().unwrap()).collect() };
        if let Some(n) = o.strip_prefix("SP") {
            pluma = n.to_owned();
        } else if let Some(r) = o.strip_prefix("PU").filter(|r| !r.is_empty()) {
            desde = (par(r)[0], par(r)[1]);
        } else if let Some(r) = o.strip_prefix("PD") {
            let n = par(r);
            assert_eq!((n[n.len() - 2], n[n.len() - 1]), desde, "contorno abierto");
            let mut c = vec![(desde.0 as f64 / 40.0, desde.1 as f64 / 40.0)];
            c.extend(n.chunks(2).map(|p| (p[0] as f64 / 40.0, p[1] as f64 / 40.0)));
            c.pop();
            capas.entry(pluma.clone()).or_default().push(c);
        }
    }
    capas
}

fn caja(c: &Capas) -> [f64; 4] {
    let mut r = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    for &(x, y) in c.values().flatten().flatten() {
        r = [r[0].min(x), r[1].min(y), r[2].max(x), r[3].max(y)];
    }
    r
}

/// Sin tramos de largo cero, sin contornos repetidos en una capa y sin miles de puntos.
fn revisar(c: &Capas, que: &str) {
    let mut puntos = 0;
    for (capa, v) in c {
        let mut vistos = BTreeSet::new();
        for k in v {
            assert!(k.len() >= 3, "{que} {capa}");
            puntos += k.len();
            for (i, a) in k.iter().enumerate() {
                let b = k[(i + 1) % k.len()];
                assert!((a.0 - b.0).hypot(a.1 - b.1) > 0.005, "{que} {capa}: tramo de largo cero");
            }
            let mut firma: Vec<(i64, i64)> = k.iter().map(|p| ((p.0 * 20.0) as i64, (p.1 * 20.0) as i64)).collect();
            firma.sort_unstable();
            assert!(vistos.insert(firma), "{que} {capa}: contorno repetido");
        }
    }
    eprintln!("{que}: {} capas, {} contornos, {puntos} puntos", c.len(), c.values().map(Vec::len).sum::<usize>());
    assert!(puntos < 4000, "{que}: {puntos} puntos");
}

/// Rellena una capa (par e impar) sobre la caja de todo, con `w` píxeles de ancho.
fn rellenar(contornos: &[Contorno], caja: [f64; 4], w: usize, h: usize) -> Vec<bool> {
    let k = (caja[2] - caja[0]) / w as f64;
    let mut m = vec![false; w * h];
    for y in 0..h {
        let yy = caja[3] - (y as f64 + 0.5) * (caja[3] - caja[1]) / h as f64;
        let mut cortes = Vec::new();
        for c in contornos {
            for (i, a) in c.iter().enumerate() {
                let b = c[(i + 1) % c.len()];
                if (a.1 > yy) != (b.1 > yy) {
                    cortes.push(a.0 + (yy - a.1) / (b.1 - a.1) * (b.0 - a.0));
                }
            }
        }
        cortes.sort_by(f64::total_cmp);
        for p in cortes.chunks(2) {
            let desde = ((p[0] - caja[0]) / k - 0.5).ceil().max(0.0) as usize;
            let hasta = (((p[1] - caja[0]) / k - 0.5).floor().max(-1.0) + 1.0) as usize;
            m[y * w + desde.min(w)..y * w + hasta.min(w).max(desde.min(w))].fill(true);
        }
    }
    m
}

/// El dibujo de partida recortado a su contenido, `w` x `h`.
fn recorte(origen: &Path, w: usize, h: usize, extra: &[&str]) -> Imagen {
    let d = tempfile::tempdir().unwrap();
    let salida = d.path().join("r.png");
    let mut args = vec![s(origen), "-trim", "+repage"];
    args.extend(extra);
    let destino = format!("png32:{}", s(&salida));
    args.push(&destino);
    magick(&args);
    pixeles(s(&salida), w, h)
}

/// Las capas rellenas tapan lo mismo que el dibujo, sin reflejar, y no se pisan.
fn comparar_corte(c: &Capas, que: &str) {
    let caja = caja(c);
    let w = 880;
    let h = 541;
    let capas: Vec<Vec<bool>> = c.values().map(|v| rellenar(v, caja, w, h)).collect();
    let todo: Vec<bool> = (0..w * h).map(|i| capas.iter().any(|m| m[i])).collect();
    let pisados = (0..w * h).filter(|&i| capas.iter().filter(|m| m[i]).count() > 1).count();
    let logo = fabrica().join("t1500.png");
    let bien: Vec<bool> = recorte(&logo, w, h, &[]).px.iter().map(|&p| p[3] >= 128).collect();
    let espejo: Vec<bool> = recorte(&logo, w, h, &["-flop"]).px.iter().map(|&p| p[3] >= 128).collect();
    let vuelta: Vec<bool> = recorte(&logo, w, h, &["-flip"]).px.iter().map(|&p| p[3] >= 128).collect();
    let n = iou(&todo, &bien);
    eprintln!("{que}: IoU {n:.4}, pisados {pisados}");
    assert!(n > 0.96, "{que}: IoU {n}");
    assert!(iou(&todo, &espejo) < 0.6 && iou(&todo, &vuelta) < 0.6, "{que}: reflejado");
    assert!(pisados * 500 < w * h, "{que}: {pisados} píxeles en dos colores");
}

#[test]
fn contornos_dxf_y_plt_a_dos_medidas() {
    let d = tempfile::tempdir().unwrap();
    for (origen, ancho) in [("t200.png", 50.0f32), ("t1500.png", 200.0), ("j200.jpg", 200.0), ("j1500.jpg", 50.0)] {
        for a in ["dxf", "plt"] {
            let que = format!("{origen} {a} {ancho}");
            let r = ok(&fabrica().join(origen), a, &d.path().join(&que), &opciones(ancho, 6));
            let c = if a == "dxf" { leer_dxf(&r) } else { leer_plt(&r) };
            revisar(&c, &que);
            let [x0, y0, x1, y1] = caja(&c);
            assert!(x0.abs() < 0.05 && y0.abs() < 0.05, "{que}: origen {x0} {y0}");
            assert!((x1 - f64::from(ancho)).abs() < 0.3, "{que}: mide {x1}");
            assert!((y1 / x1 - PROPORCION).abs() < 0.01, "{que}: proporción {}", y1 / x1);
            // En el JPG sobre blanco, además, el blanco encerrado en la A y en el anillo.
            let blancos = usize::from(origen.ends_with("jpg"));
            assert_eq!(c.len(), 3 + blancos, "{que}: {:?}", c.keys());
            if a == "dxf" {
                let nombres: Vec<&String> = c.keys().collect();
                for n in &nombres {
                    assert!(n.starts_with("COLOR_") && n.len() == 14, "{n}");
                }
                // Azul: el anillo (fuera y hueco) y la U. Rojo: la L y la A (fuera y hueco).
                for (color, contornos) in [(AZUL, 3), (ROJO, 3)] {
                    let v = c.iter().find(|(n, _)| {
                        let h = u32::from_str_radix(&n[8..], 16).unwrap();
                        cerca([(h >> 16) as u8, (h >> 8) as u8, h as u8], color)
                    });
                    assert_eq!(v.expect("capa de color").1.len(), contornos, "{que}");
                }
            } else {
                assert_eq!(c.keys().map(String::as_str).collect::<Vec<_>>(), ["1", "2", "3", "4"][..c.len()]);
            }
            if blancos == 0 {
                comparar_corte(&c, &que);
            }
        }
    }
}

#[test]
fn svg_a_corte_conserva_la_medida_y_dxf_pasa_a_plt() {
    let d = tempfile::tempdir().unwrap();
    // 120 x 84 mm de página: el dibujo mide 880 x 541 milésimas de 120 mm.
    let svg = d.path().join("diseño.svg");
    fs::write(&svg, LOGO.replace("width=\"1000\" height=\"700\"", "width=\"120mm\" height=\"84mm\"")).unwrap();
    // La medida pedida no cuenta: el dibujo ya trae la suya.
    let r = ok(&svg, "dxf", d.path(), &opciones(33.0, 1));
    let c = leer_dxf(&r);
    revisar(&c, "svg");
    let [_, _, w, h] = caja(&c);
    assert!((w - 105.6).abs() < 0.2 && (h - 64.92).abs() < 0.2, "{w} x {h}");
    assert_eq!(c.len(), 3);
    comparar_corte(&c, "svg -> dxf");

    let plt = ok(&r, "plt", &d.path().join("plt"), &ctx());
    let p = leer_plt(&plt);
    revisar(&p, "dxf -> plt");
    let [_, _, w2, h2] = caja(&p);
    assert!((w2 - w).abs() < 0.4 && (h2 - h).abs() < 0.4, "{w2} x {h2}");
    // Un solo corte por línea, no uno a cada lado del trazo.
    let antes: usize = c.values().map(Vec::len).sum();
    let despues: usize = p.values().map(Vec::len).sum();
    assert_eq!(despues, antes);

    // El DXF propio lo abre también el lector de planos.
    let png = convertir(&r, "png", &d.path().join("png")).ruta;
    assert!(medidas(&png).0 > 100);
}

#[test]
fn nombres_raros_y_varios_cuadros() {
    let d = tempfile::tempdir().unwrap();
    let raro = d.path().join("logo [1] 100% ñ.png");
    fs::copy(fabrica().join("t200.png"), &raro).unwrap();
    for a in ["svg", "dxf", "plt"] {
        let r = ok(&raro, a, &d.path().join(a), &opciones(60.0, 6));
        assert_eq!(r.file_name().unwrap().to_str().unwrap(), format!("logo [1] 100% ñ.{a}"));
    }
    let gif = d.path().join("dos.gif");
    magick(&["-size", "80x60", "(", "xc:white", "-fill", "red", "-draw", "rectangle 5,5 30,40", ")", "(", "xc:white", "-fill", "blue", "-draw", "circle 50,30 50,50", ")", s(&gif)]);
    let r = ok(&gif, "svg", &d.path().join("gif"), &ctx());
    let mut v: Vec<PathBuf> = fs::read_dir(r).unwrap().map(|e| e.unwrap().path()).collect();
    v.sort();
    assert_eq!(v.len(), 2);
    for (p, color) in v.iter().zip([[255, 0, 0], [0, 0, 255]]) {
        assert!(colores_svg(&fs::read_to_string(p).unwrap()).iter().any(|&c| cerca(c, color)));
    }
}

#[test]
fn lo_que_no_se_puede_se_explica_y_no_deja_restos() {
    let d = tempfile::tempdir().unwrap();
    let liso = d.path().join("liso.png");
    magick(&["-size", "300x200", "xc:#3377aa", s(&liso)]);
    let vacio = d.path().join("vacio.png");
    magick(&["-size", "300x200", "xc:none", &format!("png32:{}", s(&vacio))]);
    let roto = d.path().join("roto.png");
    let bytes = fs::read(fabrica().join("t1500.png")).unwrap();
    fs::write(&roto, &bytes[..bytes.len() / 2]).unwrap();
    let dibujo = d.path().join("nada.svg");
    fs::write(&dibujo, "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10mm\" height=\"10mm\"/>").unwrap();
    for (origen, a, texto) in [
        (&liso, "dxf", "nada que recortar"),
        (&liso, "plt", "nada que recortar"),
        (&vacio, "dxf", "nada que recortar"),
        (&dibujo, "plt", "nada que recortar"),
        (&vacio, "svg", "transparente"),
        (&roto, "svg", "dañada"),
        (&roto, "dxf", "dañada"),
    ] {
        let salida = d.path().join("salida");
        let e = pasar(origen, a, &salida, &ctx()).unwrap_err();
        assert!(e.to_string().contains(texto), "{} {a}: {e} {:?}", origen.display(), e.detalle());
        assert_eq!(fs::read_dir(&salida).unwrap().count(), 0);
    }
    // Como dibujo, una imagen de un solo color es un rectángulo.
    let r = ok(&liso, "svg", &d.path().join("ok"), &ctx());
    estan(colores_svg(&fs::read_to_string(r).unwrap()), &[[0x33, 0x77, 0xaa]], "liso");
}

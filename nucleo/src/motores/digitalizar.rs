//! vtracer e Ink/Stitch: crean un bordado a partir de una imagen.
//!
//! imagen preparada (magick) -> fondo fuera -> pocos colores -> zonas limpias medidas en mm ->
//! contornos (vtracer) -> SVG en mm -> Ink/Stitch pone las puntadas -> bordado.py escribe y comprueba.
use super::{bordado, imagen};
use crate::{Contexto, Error, Familia, Formato, Motor, Result, Trabajo};
use std::{
    collections::VecDeque,
    fmt::Write as _,
    fs,
    os::windows::process::CommandExt,
    path::Path,
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};
use vtracer::{Clustering, ColorImage, Config, ir::PathCmd};

const INKSTITCH: &str = "inkstitch/bin/inkstitch.exe";
const SIN_VENTANA: u32 = 0x0800_0000;
/// Cualquier cuadro de diálogo escondido dejaría a Ink/Stitch esperando para siempre.
const SIN_AVANCE: Duration = Duration::from_secs(300);
const MAX_PUNTADAS: usize = 150_000;
const MAX_ALTO_MM: f32 = 400.0;
pub(super) const FONDO: u8 = 255;
pub(super) const PENDIENTE: u8 = 254;
/// Diferencia (en Oklab) que todavía se toma como el mismo color liso, con el ruido de un JPG.
const TOLERANCIA_FONDO: f32 = 0.07;

const UN_COLOR: &str = "La imagen es de un solo color y no hay nada que bordar.";
const NADA: &str = "No queda nada lo bastante grande para bordar. Prueba con un ancho mayor.";
const DEMASIADO: &str = "El bordado tendría demasiadas puntadas. Elige un tamaño menor o menos colores.";

pub struct Digitalizar;

impl Motor for Digitalizar {
    fn convierte(&self, de: &Formato, a: &Formato) -> bool {
        (de.familia == Familia::Imagen || de.id == "svg") && bordado::ESCRIBE.contains(&a.id)
    }

    fn convertir(&self, t: &Trabajo, ctx: &Contexto) -> Result<()> {
        (ctx.progreso)(Some(0.02));
        let diseno = disenar(t, ctx)?;
        ctx.comprobar_cancelacion()?;
        (ctx.progreso)(Some(0.35));

        let svg = t.auxiliar.join("diseno.svg");
        fs::write(&svg, diseno)?;
        let csv = t.auxiliar.join("puntadas.csv");
        inkstitch(ctx, t.auxiliar, &svg, &csv)?;
        (ctx.progreso)(Some(0.9));
        if puntadas(&csv)? > MAX_PUNTADAS {
            return Err(Error::motor(DEMASIADO, "Ink/Stitch superó el límite"));
        }
        bordado::pasar(ctx, t.auxiliar, "csv", t.a.id, &csv, &t.archivo_salida())?;
        (ctx.progreso)(Some(1.0));
        Ok(())
    }
}

// ---------------------------------------------------------------- imagen y color

pub(super) struct Lienzo {
    pub(super) w: usize,
    pub(super) h: usize,
    pub(super) rgba: Vec<[u8; 4]>,
}

/// Color en Oklab: distancias parecidas se ven como diferencias parecidas.
pub(super) type Lab = [f32; 3];

pub(super) fn lineal() -> [f32; 256] {
    std::array::from_fn(|i| {
        let c = i as f32 / 255.0;
        if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    })
}

pub(super) fn oklab(t: &[f32; 256], p: [u8; 4]) -> Lab {
    let (r, g, b) = (t[p[0] as usize], t[p[1] as usize], t[p[2] as usize]);
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}

pub(super) fn dist(a: Lab, b: Lab) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

pub(super) fn vecinos4(i: usize, w: usize, h: usize) -> impl Iterator<Item = usize> {
    let (x, y) = (i % w, i / w);
    [(x > 0).then(|| i - 1), (x + 1 < w).then(|| i + 1), (y > 0).then(|| i - w), (y + 1 < h).then(|| i + w)]
        .into_iter()
        .flatten()
}

fn borde(w: usize, h: usize) -> impl Iterator<Item = usize> {
    (0..w).flat_map(move |x| [x, (h - 1) * w + x]).chain((0..h).flat_map(move |y| [y * w, y * w + w - 1]))
}

// ---------------------------------------------------------------- fondo

#[derive(Clone, Copy)]
pub(super) enum Fondo {
    /// Solo lo transparente queda sin bordar.
    Transparente,
    /// Además, el color liso que toca los bordes.
    Color(Lab),
}

/// Decide qué es el fondo mirando el borde de la imagen. Una foto, sin color dominante en el
/// borde, se borda entera.
pub(super) fn elegir_fondo(l: &Lienzo, lab: &[Lab], quitar: bool) -> Fondo {
    if !quitar {
        return Fondo::Transparente;
    }
    let orilla: Vec<usize> = borde(l.w, l.h).collect();
    let opacos: Vec<Lab> = orilla.iter().filter(|&&i| l.rgba[i][3] >= 128).map(|&i| lab[i]).collect();
    // Si el borde ya es transparente, el dibujo viene recortado: no hay que quitarle colores.
    if opacos.len() * 2 < orilla.len() {
        return Fondo::Transparente;
    }
    let paso = (opacos.len() / 400).max(1);
    let mejor = opacos
        .iter()
        .step_by(paso)
        .map(|&c| (opacos.iter().filter(|&&o| dist(o, c) < TOLERANCIA_FONDO).count(), c))
        .max_by_key(|p| p.0);
    match mejor {
        Some((n, c)) if n * 2 >= opacos.len() => Fondo::Color(c),
        _ => Fondo::Transparente,
    }
}

/// `true` en lo que no se borda. Solo sale el color de fondo que llega al borde: el mismo color
/// encerrado dentro del dibujo (el blanco de unas letras, el hueco de una O) sí se borda, porque
/// es preferible una puntada de más a que desaparezca una parte del logo.
pub(super) fn mascara_fondo(l: &Lienzo, lab: &[Lab], fondo: Fondo) -> Vec<bool> {
    let mut m: Vec<bool> = l.rgba.iter().map(|p| p[3] < 128).collect();
    if let Fondo::Color(c) = fondo {
        let es = |i: usize| l.rgba[i][3] < 128 || dist(lab[i], c) < TOLERANCIA_FONDO;
        let mut visto = vec![false; m.len()];
        let mut cola: VecDeque<usize> = borde(l.w, l.h).filter(|&i| es(i)).collect();
        for &i in &cola {
            visto[i] = true;
        }
        while let Some(i) = cola.pop_front() {
            m[i] = true;
            for j in vecinos4(i, l.w, l.h) {
                if !visto[j] && es(j) {
                    visto[j] = true;
                    cola.push_back(j);
                }
            }
        }
    }
    m
}

/// Rectángulo (x0, y0, x1, y1), con x1 e y1 fuera, de lo que se borda.
pub(super) fn caja(fondo: &[bool], w: usize) -> Option<(usize, usize, usize, usize)> {
    let mut c: Option<(usize, usize, usize, usize)> = None;
    for (i, _) in fondo.iter().enumerate().filter(|(_, f)| !**f) {
        let (x, y) = (i % w, i / w);
        let v = c.get_or_insert((x, y, x + 1, y + 1));
        *v = (v.0.min(x), v.1.min(y), v.2.max(x + 1), v.3.max(y + 1));
    }
    c
}

// ---------------------------------------------------------------- colores

struct Tono {
    lab: Lab,
    peso: f32,
    /// Suma de los colores reales, para devolver exactamente el color de una zona lisa.
    suma: [f32; 3],
}

impl Tono {
    fn absorber(&mut self, o: &Tono) {
        let p = self.peso + o.peso;
        for k in 0..3 {
            self.lab[k] = (self.lab[k] * self.peso + o.lab[k] * o.peso) / p;
            self.suma[k] += o.suma[k];
        }
        self.peso = p;
    }
}

/// ¿`c` es una mezcla de `a` y `b`, como el borde suavizado entre dos zonas?
fn es_mezcla(c: Lab, a: Lab, b: Lab) -> bool {
    let ab: [f32; 3] = std::array::from_fn(|k| b[k] - a[k]);
    let largo: f32 = ab.iter().map(|v| v * v).sum();
    if largo < 1e-6 {
        return false;
    }
    let t: f32 = (0..3).map(|k| (c[k] - a[k]) * ab[k]).sum::<f32>() / largo;
    (0.1..0.9).contains(&t) && dist(c, std::array::from_fn(|k| a[k] + ab[k] * t)) < 0.06
}

/// Como mucho `maximo` colores sacados de las zonas lisas; los bordes suavizados casi no pesan.
/// También dice si la imagen es una foto: buena parte de ella no se parece a ninguno de esos colores.
fn paleta(l: &Lienzo, lab: &[Lab], fondo: &[bool], maximo: usize) -> (Vec<(Lab, [u8; 3])>, bool) {
    // Un hilo por cada color que se distinga bien y ocupe algo.
    paleta_con(l, lab, fondo, maximo, 0.07, 0.001)
}

/// `junta`: distancia a la que dos tonos son el mismo color. `mota`: parte mínima que ocupa un color.
pub(super) fn paleta_con(l: &Lienzo, lab: &[Lab], fondo: &[bool], maximo: usize, junta: f32, mota: f32) -> (Vec<(Lab, [u8; 3])>, bool) {
    let mut cubos = vec![(0f32, [0f32; 3], [0f32; 3]); 1 << 15];
    for y in 0..l.h {
        for x in 0..l.w {
            let i = y * l.w + x;
            if fondo[i] {
                continue;
            }
            let liso = x > 0 && y > 0 && x + 1 < l.w && y + 1 < l.h
                && [i - 1, i + 1, i - l.w, i + l.w, i - l.w - 1, i - l.w + 1, i + l.w - 1, i + l.w + 1]
                    .iter()
                    .all(|&j| !fondo[j] && dist(lab[i], lab[j]) < 0.05);
            let peso = if liso { 1.0 } else { 0.03 };
            let p = l.rgba[i];
            let c = &mut cubos[usize::from(p[0] >> 3) << 10 | usize::from(p[1] >> 3) << 5 | usize::from(p[2] >> 3)];
            c.0 += peso;
            for k in 0..3 {
                c.1[k] += lab[i][k] * peso;
                c.2[k] += f32::from(p[k]) * peso;
            }
        }
    }
    let mut cubos: Vec<Tono> = cubos
        .into_iter()
        .filter(|c| c.0 > 0.0)
        .map(|(peso, l, suma)| Tono { lab: l.map(|v| v / peso), peso, suma })
        .collect();
    cubos.sort_by(|a, b| b.peso.total_cmp(&a.peso));

    let mut tonos: Vec<Tono> = Vec::new();
    for c in cubos {
        match tonos.iter_mut().find(|t| dist(t.lab, c.lab) < junta) {
            Some(t) => t.absorber(&c),
            None => tonos.push(c),
        }
    }
    let total: f32 = tonos.iter().map(|t| t.peso).sum();
    // Fuera motas de color y mezclas de borde: no merecen un hilo.
    tonos.sort_by(|a, b| b.peso.total_cmp(&a.peso));
    let mut i = tonos.len();
    while i > 1 {
        i -= 1;
        let t = &tonos[i];
        let mezcla = t.peso < total * 0.03
            && tonos[..i].iter().enumerate().any(|(n, a)| tonos[n + 1..i].iter().any(|b| es_mezcla(t.lab, a.lab, b.lab)));
        if t.peso < total * mota || mezcla {
            tonos.remove(i);
        }
    }
    // Si sobran, se juntan los dos más parecidos; la raíz protege los colores pequeños pero distintos.
    tonos.truncate(160);
    while tonos.len() > maximo {
        let mut mejor = (f32::MAX, 0, 1);
        for a in 0..tonos.len() {
            for b in a + 1..tonos.len() {
                let coste = dist(tonos[a].lab, tonos[b].lab).powi(2) * tonos[a].peso.min(tonos[b].peso).sqrt();
                if coste < mejor.0 {
                    mejor = (coste, a, b);
                }
            }
        }
        let b = tonos.remove(mejor.2);
        tonos[mejor.1].absorber(&b);
    }
    let colores: Vec<(Lab, [u8; 3])> =
        tonos.iter().map(|t| (t.lab, t.suma.map(|v| (v / t.peso).round().clamp(0.0, 255.0) as u8))).collect();
    let dentro = (0..lab.len()).filter(|&i| !fondo[i]);
    let total = dentro.clone().count();
    let fieles = dentro.filter(|&i| colores.iter().any(|c| dist(c.0, lab[i]) < 0.05)).count();
    (colores, fieles * 10 < total * 7)
}

/// Un número de color por píxel. Los píxeles de mezcla se reparten entre sus vecinos para que
/// los bordes suavizados no se conviertan en hilos ni en tiras finas.
pub(super) fn etiquetar(l: &Lienzo, lab: &[Lab], fondo: &[bool], color_fondo: Fondo, colores: &[(Lab, [u8; 3])]) -> Vec<u8> {
    let cercano = |c: Lab| {
        colores.iter().enumerate().map(|(n, t)| (dist(c, t.0), n)).min_by(|a, b| a.0.total_cmp(&b.0)).expect("hay colores")
    };
    let mut e: Vec<u8> = (0..lab.len())
        .map(|i| {
            if fondo[i] {
                return FONDO;
            }
            let (d, n) = cercano(lab[i]);
            let mezcla = d > 0.04 && vecinos4(i, l.w, l.h).any(|j| dist(lab[i], lab[j]) > 0.02);
            if mezcla { PENDIENTE } else { n as u8 }
        })
        .collect();
    let mut cola: VecDeque<usize> =
        (0..e.len()).filter(|&i| e[i] == PENDIENTE && vecinos4(i, l.w, l.h).any(|j| e[j] != PENDIENTE)).collect();
    while let Some(i) = cola.pop_front() {
        if e[i] != PENDIENTE {
            continue;
        }
        let elegido = vecinos4(i, l.w, l.h)
            .map(|j| e[j])
            .filter(|&v| v != PENDIENTE)
            .map(|v| {
                let d = match (v, color_fondo) {
                    (FONDO, Fondo::Color(c)) => dist(lab[i], c),
                    // La transparencia ya decidió el contorno.
                    (FONDO, Fondo::Transparente) => f32::MAX,
                    _ => dist(lab[i], colores[usize::from(v)].0),
                };
                (d, v)
            })
            .min_by(|a, b| a.0.total_cmp(&b.0));
        let Some((_, v)) = elegido else { continue };
        e[i] = if v == FONDO && matches!(color_fondo, Fondo::Transparente) { cercano(lab[i]).1 as u8 } else { v };
        cola.extend(vecinos4(i, l.w, l.h).filter(|&j| e[j] == PENDIENTE));
    }
    for (i, v) in e.iter_mut().enumerate() {
        if *v == PENDIENTE {
            *v = cercano(lab[i]).1 as u8;
        }
    }
    e
}

// ---------------------------------------------------------------- limpieza de zonas

/// Cambia los píxeles sueltos por lo que los rodea, sin borrar líneas de dos píxeles.
pub(super) fn suavizar(e: &mut [u8], w: usize, h: usize, minimo: u8) {
    let antes = e.to_vec();
    for y in 1..h.saturating_sub(1) {
        for x in 1..w - 1 {
            let i = y * w + x;
            let v = [i - w - 1, i - w, i - w + 1, i - 1, i + 1, i + w - 1, i + w, i + w + 1].map(|j| antes[j]);
            for &c in &v {
                if c != antes[i] && v.iter().filter(|&&o| o == c).count() >= usize::from(minimo) {
                    e[i] = c;
                    break;
                }
            }
        }
    }
}

/// A cada píxel con color le pone el color más frecuente en un cuadrado de radio `r`.
pub(super) fn alisar(e: &mut [u8], w: usize, h: usize, r: usize, colores: usize) {
    let mut mejor = vec![(0u32, FONDO); e.len()];
    // Sumas acumuladas: cada cuadrado cuesta lo mismo sea cual sea su tamaño.
    let mut suma = vec![0u32; (w + 1) * (h + 1)];
    for c in 0..colores as u8 {
        for y in 0..h {
            let mut fila = 0;
            for x in 0..w {
                fila += u32::from(e[y * w + x] == c);
                suma[(y + 1) * (w + 1) + x + 1] = suma[y * (w + 1) + x + 1] + fila;
            }
        }
        for y in 0..h {
            let (a, b) = (y.saturating_sub(r) * (w + 1), (y + r + 1).min(h) * (w + 1));
            for x in 0..w {
                let (i, d) = (x.saturating_sub(r), (x + r + 1).min(w));
                let n = suma[b + d] + suma[a + i] - suma[a + d] - suma[b + i];
                if n > mejor[y * w + x].0 {
                    mejor[y * w + x] = (n, c);
                }
            }
        }
    }
    for (v, m) in e.iter_mut().zip(mejor) {
        if *v != FONDO && m.1 != FONDO {
            *v = m.1;
        }
    }
}

/// Zonas conectadas de igual valor.
pub(super) fn componentes(e: &[u8], w: usize, h: usize) -> (Vec<u32>, Vec<(u8, Vec<u32>)>) {
    let mut id = vec![u32::MAX; e.len()];
    let mut v: Vec<(u8, Vec<u32>)> = Vec::new();
    for i in 0..e.len() {
        if id[i] != u32::MAX {
            continue;
        }
        let n = v.len() as u32;
        let mut pix = vec![i as u32];
        id[i] = n;
        let mut k = 0;
        while k < pix.len() {
            for j in vecinos4(pix[k] as usize, w, h) {
                if id[j] == u32::MAX && e[j] == e[i] {
                    id[j] = n;
                    pix.push(j as u32);
                }
            }
            k += 1;
        }
        v.push((e[i], pix));
    }
    (id, v)
}

/// Funde con su vecino toda mota o agujero de menos de `minimo` píxeles.
pub(super) fn quitar_motas(e: &mut [u8], w: usize, h: usize, minimo: usize) {
    let (id, zonas) = componentes(e, w, h);
    let mut orden: Vec<usize> = (0..zonas.len()).filter(|&n| zonas[n].1.len() < minimo).collect();
    orden.sort_by_key(|&n| zonas[n].1.len());
    for n in orden {
        let (valor, pix) = &zonas[n];
        let mut lados = [0usize; 256];
        for &p in pix {
            for j in vecinos4(p as usize, w, h) {
                if id[j] != n as u32 && e[j] != *valor {
                    lados[usize::from(e[j])] += 1;
                }
            }
        }
        let fuera = pix.iter().any(|&p| {
            let (x, y) = (p as usize % w, p as usize / w);
            x == 0 || y == 0 || x + 1 == w || y + 1 == h
        });
        // El margen transparente alrededor del dibujo no es un agujero.
        if *valor == FONDO && fuera {
            continue;
        }
        if let Some((nuevo, _)) = lados.iter().enumerate().filter(|(_, c)| **c > 0).max_by_key(|(_, c)| **c) {
            for &p in pix {
                e[p as usize] = nuevo as u8;
            }
        }
    }
}

// ---------------------------------------------------------------- formas

/// Distancia exacta de cada píxel al más cercano de `marca` (Felzenszwalb y Huttenlocher).
fn distancia(marca: &[bool], w: usize, h: usize) -> Vec<f32> {
    const LEJOS: f32 = 1e12;
    fn pasada(f: &[f32], d: &mut [f32], v: &mut [usize], z: &mut [f32]) {
        let n = f.len();
        let mut k = 0;
        v[0] = 0;
        z[0] = -f32::MAX;
        z[1] = f32::MAX;
        for q in 1..n {
            let cruce = |p: usize| ((f[q] + (q * q) as f32) - (f[p] + (p * p) as f32)) / (2 * (q - p)) as f32;
            let mut s = cruce(v[k]);
            while s <= z[k] {
                k -= 1;
                s = cruce(v[k]);
            }
            k += 1;
            v[k] = q;
            z[k] = s;
            z[k + 1] = f32::MAX;
        }
        k = 0;
        for (q, salida) in d.iter_mut().enumerate() {
            while z[k + 1] < q as f32 {
                k += 1;
            }
            let p = v[k];
            *salida = (q as f32 - p as f32).powi(2) + f[p];
        }
    }
    let lado = w.max(h);
    let (mut v, mut z) = (vec![0; lado], vec![0.0; lado + 1]);
    let (mut f, mut d) = (vec![0.0; lado], vec![0.0; lado]);
    let mut g: Vec<f32> = marca.iter().map(|&m| if m { 0.0 } else { LEJOS }).collect();
    for x in 0..w {
        for y in 0..h {
            f[y] = g[y * w + x];
        }
        pasada(&f[..h], &mut d[..h], &mut v, &mut z);
        for y in 0..h {
            g[y * w + x] = d[y];
        }
    }
    for fila in g.chunks_mut(w) {
        f[..w].copy_from_slice(fila);
        pasada(&f[..w], fila, &mut v, &mut z);
    }
    g.iter_mut().for_each(|x| *x = x.sqrt());
    g
}

/// Adelgaza hasta dejar una línea de un píxel (Zhang y Suen).
fn esqueleto(m: &mut [bool], w: usize, h: usize) {
    // Se trabaja sobre una lista: recorrer la imagen entera en cada vuelta sería muy lento.
    let mut vivos: Vec<usize> = (0..m.len()).filter(|&i| m[i]).collect();
    loop {
        let mut cambio = false;
        for fase in 0..2 {
            let borrar: Vec<usize> = vivos
                .iter()
                .copied()
                .filter(|&i| {
                    let (x, y) = (i % w, i / w);
                    if !m[i] || x == 0 || y == 0 || x + 1 == w || y + 1 == h {
                        return false;
                    }
                    // Desde arriba, en el sentido del reloj.
                    let p = [i - w, i - w + 1, i + 1, i + w + 1, i + w, i + w - 1, i - 1, i - w - 1].map(|j| m[j]);
                    let n = p.iter().filter(|v| **v).count();
                    let saltos = (0..8).filter(|&k| !p[k] && p[(k + 1) % 8]).count();
                    let (a, b) = if fase == 0 {
                        (p[0] && p[2] && p[4], p[2] && p[4] && p[6])
                    } else {
                        (p[0] && p[2] && p[6], p[0] && p[4] && p[6])
                    };
                    (2..=6).contains(&n) && saltos == 1 && !a && !b
                })
                .collect();
            cambio |= !borrar.is_empty();
            for i in borrar {
                m[i] = false;
            }
        }
        vivos.retain(|&i| m[i]);
        if !cambio {
            break;
        }
    }
}

pub(super) type Punto = (f32, f32);

/// Recorre el esqueleto y lo devuelve como líneas de puntos (en índices de píxel).
fn trazar(sk: &[bool], w: usize, h: usize) -> Vec<Vec<usize>> {
    let vecinos = |i: usize| {
        let (x, y) = ((i % w) as isize, (i / w) as isize);
        // Primero los de lado: así las diagonales no dejan píxeles sueltos.
        [(1, 0), (0, 1), (-1, 0), (0, -1), (1, 1), (-1, 1), (-1, -1), (1, -1)].into_iter().filter_map(move |(dx, dy)| {
            let (a, b) = (x + dx, y + dy);
            (a >= 0 && b >= 0 && a < w as isize && b < h as isize).then(|| b as usize * w + a as usize)
        })
    };
    let puntos: Vec<usize> = (0..sk.len()).filter(|&i| sk[i]).collect();
    let mut visto = vec![false; sk.len()];
    let mut lineas = Vec::new();
    let extremos = puntos.iter().copied().filter(|&i| vecinos(i).filter(|&j| sk[j]).count() == 1);
    for inicio in extremos.chain(puntos.iter().copied()) {
        if visto[inicio] {
            continue;
        }
        let mut linea = Vec::new();
        // Si nace de una línea ya trazada, se empalma con ella.
        if let Some(j) = vecinos(inicio).find(|&j| sk[j] && visto[j]) {
            linea.push(j);
        }
        let mut i = inicio;
        loop {
            visto[i] = true;
            linea.push(i);
            match vecinos(i).find(|&j| sk[j] && !visto[j]) {
                Some(j) => i = j,
                None => break,
            }
        }
        // Un anillo se cierra sobre sí mismo.
        if linea.len() > 8 && vecinos(i).any(|j| j == linea[0]) {
            linea.push(linea[0]);
        }
        lineas.push(linea);
    }
    lineas
}

/// Quita puntos que no cambian la forma (Douglas y Peucker).
pub(super) fn simplificar(p: &[Punto], tolerancia: f32) -> Vec<Punto> {
    if p.len() < 3 {
        return p.to_vec();
    }
    let (a, b) = (p[0], p[p.len() - 1]);
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let largo = dx.hypot(dy);
    let lejos = |q: Punto| {
        if largo < 1e-3 { (q.0 - a.0).hypot(q.1 - a.1) } else { ((q.0 - a.0) * dy - (q.1 - a.1) * dx).abs() / largo }
    };
    let (k, d) = (1..p.len() - 1).map(|k| (k, lejos(p[k]))).max_by(|x, y| x.1.total_cmp(&y.1)).expect("hay puntos");
    if d <= tolerancia {
        return vec![a, b];
    }
    let mut v = simplificar(&p[..=k], tolerancia);
    v.pop();
    v.extend(simplificar(&p[k..], tolerancia));
    v
}

fn largo(p: &[Punto]) -> f32 {
    p.windows(2).map(|s| (s[1].0 - s[0].0).hypot(s[1].1 - s[0].1)).sum()
}

struct Linea {
    puntos: Vec<Punto>,
    ancho_mm: f32,
}

/// Separa de una zona lo que es demasiado estrecho para rellenar. Devuelve las líneas que hay
/// que coser como satén y deja en `relleno` el resto. `s` son píxeles por milímetro.
///
/// Se decide pieza a pieza: la que en ningún sitio pasa de unos 2,2 mm (una raya, una letra fina)
/// va entera en satén, para que no quede un trozo de cada manera; de las demás solo salen los rabos largos, porque una letra a medias queda deshecha.
fn separar_finas(relleno: &mut [bool], w: usize, h: usize, s: f32) -> Vec<Linea> {
    // Un trazo de menos de unos 1,8 mm queda mucho mejor en satén que relleno.
    let r = (0.9 * s).round().max(1.0);
    let vacio: Vec<bool> = relleno.iter().map(|m| !m).collect();
    let dentro = distancia(&vacio, w, h);
    let nucleo: Vec<bool> = dentro.iter().map(|&d| d > r).collect();
    let alcance = distancia(&nucleo, w, h);
    let fino: Vec<bool> = (0..w * h).map(|i| relleno[i] && alcance[i] > r + 0.5).collect();
    let marcas: Vec<u8> = relleno.iter().map(|&m| u8::from(m)).collect();
    let mut lineas = Vec::new();
    for (_, pieza) in componentes(&marcas, w, h).1.iter().filter(|z| z.0 == 1) {
        // El 5 % más hondo no cuenta: es el cruce de dos trazos.
        let mut hondo: Vec<f32> = pieza.iter().map(|&p| dentro[p as usize]).collect();
        hondo.sort_by(f32::total_cmp);
        if hondo[hondo.len() * 95 / 100] <= 1.15 * s {
            let nuevas = coser_como_linea(pieza, &dentro, w, h, s, 1.0);
            if !nuevas.is_empty() {
                lineas.extend(nuevas);
                pieza.iter().for_each(|&p| relleno[p as usize] = false);
            }
            continue;
        }
        let mut resto = vec![0u8; w * h];
        pieza.iter().for_each(|&p| resto[p as usize] = u8::from(fino[p as usize]));
        for (_, rabo) in componentes(&resto, w, h).1.iter().filter(|z| z.0 == 1 && z.1.len() as f32 >= s * s) {
            let nuevas = coser_como_linea(rabo, &dentro, w, h, s, 4.0);
            if !nuevas.is_empty() {
                lineas.extend(nuevas);
                rabo.iter().for_each(|&p| relleno[p as usize] = false);
            }
        }
    }
    lineas
}

/// El eje de una forma estrecha, si es al menos `esbeltez` veces más larga que ancha.
fn coser_como_linea(pix: &[u32], dentro: &[f32], w: usize, h: usize, s: f32, esbeltez: f32) -> Vec<Linea> {
    // Se adelgaza en su propio recuadro.
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
    for &p in pix {
        let (x, y) = (p as usize % w, p as usize / w);
        (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
    }
    let (cw, ch) = (x1 - x0 + 3, y1 - y0 + 3);
    let local = |p: u32| (p as usize / w - y0 + 1) * cw + (p as usize % w - x0 + 1);
    let global = |i: usize| (i / cw + y0 - 1) * w + (i % cw + x0 - 1);
    let mut sk = vec![false; cw * ch];
    for &p in pix {
        sk[local(p)] = true;
    }
    esqueleto(&mut sk, cw, ch);
    let n = sk.iter().filter(|v| **v).count();
    let ancho_medio = pix.len() as f32 / n.max(1) as f32;
    // Las esquinas y rebordes que sobran al medir son cortos o casi sin grosor.
    if (n as f32) < (1.5 * s).max(esbeltez * ancho_medio) || ancho_medio < 1.5 {
        return Vec::new();
    }
    let mut lineas = Vec::new();
    for trazo in trazar(&sk, cw, ch) {
        let mut grosor: Vec<f32> = trazo.iter().map(|&i| dentro[global(i)]).collect();
        grosor.sort_by(f32::total_cmp);
        let puntos: Vec<Punto> =
            trazo.iter().map(|&i| ((global(i) % w) as f32 + 0.5, (global(i) / w) as f32 + 0.5)).collect();
        // Se promedian vecinos para quitar la escalera de píxeles.
        let cerrada = trazo.first() == trazo.last();
        let suaves: Vec<Punto> = (0..puntos.len())
            .map(|k| {
                if !cerrada && (k == 0 || k + 1 == puntos.len()) {
                    return puntos[k];
                }
                let v = &puntos[k.saturating_sub(3)..(k + 4).min(puntos.len())];
                let n = v.len() as f32;
                (v.iter().map(|p| p.0).sum::<f32>() / n, v.iter().map(|p| p.1).sum::<f32>() / n)
            })
            .collect();
        let puntos = simplificar(&suaves, 0.12 * s);
        if largo(&puntos) < s {
            continue;
        }
        let ancho = (2.0 * grosor[grosor.len() / 2] - 1.0) / s;
        lineas.push(Linea { puntos, ancho_mm: (ancho + 0.15).clamp(1.0, 2.4) });
    }
    lineas
}

/// Contornos suaves de una máscara: un `d` de SVG por zona, con sus huecos, y puntos de su borde.
fn contornos(m: &[bool], w: usize, h: usize, s: f32) -> Result<Vec<(String, Vec<Punto>)>> {
    let mut img = ColorImage::new_w_h(w, h);
    img.pixels = m.iter().flat_map(|&v| if v { [0, 0, 0, 255] } else { [255, 255, 255, 255] }).collect();
    let cfg = Config { clustering: Clustering::Binary, filter_speckle: 0, optimize: 0, ..Config::default() };
    let doc = cfg
        .build()
        .and_then(|p| p.run(&img))
        .map_err(|e| Error::motor("No pude trazar los contornos de la imagen.", e.to_string()))?;
    let mut v = Vec::new();
    for forma in &doc.shapes {
        let mut d = String::new();
        let mut orilla = Vec::new();
        for sub in &forma.path.subpaths {
            for c in &sub.commands {
                let mm = |p: vtracer::PointF64| (p.x as f32 / s, p.y as f32 / s);
                let _ = match *c {
                    PathCmd::MoveTo(p) | PathCmd::LineTo(p) => {
                        let letra = if matches!(c, PathCmd::MoveTo(_)) { 'M' } else { 'L' };
                        let p = mm(p);
                        orilla.push(p);
                        write!(d, "{letra}{:.2},{:.2}", p.0, p.1)
                    }
                    PathCmd::CubicTo(a, b, p) => {
                        let (a, b, p) = (mm(a), mm(b), mm(p));
                        orilla.push(p);
                        write!(d, "C{:.2},{:.2} {:.2},{:.2} {:.2},{:.2}", a.0, a.1, b.0, b.1, p.0, p.1)
                    }
                    PathCmd::Close => write!(d, "Z"),
                };
            }
        }
        if !orilla.is_empty() {
            v.push((d, orilla));
        }
    }
    Ok(v)
}

// ---------------------------------------------------------------- de la imagen al SVG

struct Objeto {
    d: String,
    /// Puntos de su borde, en mm, para ordenar y decidir cortes de hilo.
    orilla: Vec<Punto>,
    /// Ancho del satén; `None` si es un relleno.
    saten: Option<f32>,
    angulo: i32,
}

/// Del más cercano al siguiente, para que el hilo viaje poco.
fn ordenar_cerca(mut v: Vec<Objeto>, desde: &mut Punto) -> Vec<Objeto> {
    let mut salida = Vec::with_capacity(v.len());
    while !v.is_empty() {
        let lejos = |o: &Objeto| (o.orilla[0].0 - desde.0).hypot(o.orilla[0].1 - desde.1);
        let k = (0..v.len()).min_by(|&a, &b| lejos(&v[a]).total_cmp(&lejos(&v[b]))).expect("no está vacía");
        let o = v.swap_remove(k);
        *desde = o.orilla[0];
        salida.push(o);
    }
    salida
}

fn disenar(t: &Trabajo, ctx: &Contexto) -> Result<String> {
    let op = ctx.bordado;
    if !crate::OpcionesBordado::ANCHO_MM.contains(&op.ancho_mm) {
        return Err(Error::motor("El ancho del bordado debe estar entre 1 y 40 cm.", op.ancho_mm.to_string()));
    }
    let maximo = usize::from(op.colores.clamp(1, 12));
    t.copia_segura()?;
    let m = imagen::Magick { ctx, dir: t.auxiliar };
    imagen::preparar(&m, t, &format!("entrada.{}", t.de.id))?;
    let tabla = lineal();
    let medidas = || -> Result<(usize, usize)> {
        let texto = fs::read_to_string(t.auxiliar.join("medidas.txt"))?;
        let mut n = texto.split_whitespace().map(|x| x.parse().unwrap_or(0));
        Ok((n.next().unwrap_or(0), n.next().unwrap_or(0)))
    };
    let cargar = |args: &[&str]| -> Result<(Lienzo, Vec<Lab>)> {
        let mut v = vec!["miff:ref.miff[0]"];
        v.extend(args);
        // Píxeles en crudo, cuatro bytes cada uno, y las medidas aparte.
        v.extend(["-depth", "8", "-format", "%w %h", "-write", "info:medidas.txt", "rgba:lienzo.rgba"]);
        m.escribir(&v, "lienzo.rgba")?;
        let (w, h) = medidas()?;
        let d = fs::read(t.auxiliar.join("lienzo.rgba"))?;
        if w == 0 || h == 0 || d.len() != w * h * 4 {
            return Err(Error::ResultadoInvalido(format!("{} bytes para {w} x {h}", d.len())));
        }
        let l = Lienzo { w, h, rgba: d.as_chunks::<4>().0.to_vec() };
        let lab = l.rgba.iter().map(|&p| oklab(&tabla, p)).collect();
        Ok((l, lab))
    };

    // Primera mirada, pequeña: qué es fondo, cuánto ocupa el dibujo y qué colores tiene.
    m.escribir(&["miff:ref.miff[0]", "-format", "%w %h", "-write", "info:medidas.txt", "null:"], "medidas.txt")?;
    let (ancho_real, alto_real) = medidas()?;
    let (mira, lab) = cargar(&["-resize", "1200x1200>"])?;
    let tipo = elegir_fondo(&mira, &lab, op.quitar_fondo);
    let fondo = mascara_fondo(&mira, &lab, tipo);
    let Some((x0, y0, x1, y1)) = caja(&fondo, mira.w) else {
        return Err(Error::motor(UN_COLOR, "todo es fondo o transparente"));
    };
    let alto_mm = op.ancho_mm * (y1 - y0) as f32 / (x1 - x0) as f32;
    if alto_mm > MAX_ALTO_MM + 0.5 {
        return Err(Error::motor("Con ese ancho, el bordado mediría más de 40 cm de alto. Elige un ancho menor.", format!("{alto_mm} mm")));
    }
    let (colores, foto) = paleta(&mira, &lab, &fondo, maximo);
    ctx.comprobar_cancelacion()?;
    (ctx.progreso)(Some(0.12));

    // Segunda, a 10 píxeles por milímetro (menos si el diseño es muy grande), solo del dibujo.
    let (fx, fy) = (ancho_real as f32 / mira.w as f32, alto_real as f32 / mira.h as f32);
    let rx0 = (x0.saturating_sub(2) as f32 * fx) as usize;
    let ry0 = (y0.saturating_sub(2) as f32 * fy) as usize;
    let rw = (((x1 + 2) as f32 * fx).ceil() as usize).min(ancho_real) - rx0;
    let rh = (((y1 + 2) as f32 * fy).ceil() as usize).min(alto_real) - ry0;
    let s = (2000.0 / op.ancho_mm.max(alto_mm)).min(10.0);
    // Píxeles de trabajo por píxel original.
    let k = op.ancho_mm * s / ((x1 - x0) as f32 * fx);
    let destino = format!("{}x{}!", ((rw as f32 * k).round() as usize).max(1), ((rh as f32 * k).round() as usize).max(1));
    let recorte = format!("{rw}x{rh}+{rx0}+{ry0}");
    let (l, lab) = cargar(&["-crop", &recorte, "+repage", "-filter", "Mitchell", "-resize", &destino])?;
    let fondo = mascara_fondo(&l, &lab, tipo);
    let mut e = etiquetar(&l, &lab, &fondo, tipo, &colores);
    ctx.comprobar_cancelacion()?;
    (ctx.progreso)(Some(0.2));

    let (w, h) = (l.w, l.h);
    suavizar(&mut e, w, h, 6);
    let mut minimo = (s * s) as usize;
    // Una foto da miles de zonas de borde roto, que tardan en coserse y quedan mal: se alisa con un
    // radio de 1 mm y solo se conservan manchas de cierto tamaño.
    if foto {
        alisar(&mut e, w, h, s as usize, colores.len());
        minimo *= 8;
    }
    quitar_motas(&mut e, w, h, minimo);
    let mut vueltas = 0;
    while componentes(&e, w, h).1.len() > 150 && vueltas < 5 {
        ctx.comprobar_cancelacion()?;
        alisar(&mut e, w, h, (s * (0.6 + 0.4 * vueltas as f32)) as usize, colores.len());
        minimo *= 2;
        quitar_motas(&mut e, w, h, minimo);
        vueltas += 1;
    }

    // Primero el color que más ocupa; los detalles quedan para el final y encima.
    let mut areas = vec![0usize; colores.len()];
    for &v in e.iter().filter(|&&v| v != FONDO) {
        areas[usize::from(v)] += 1;
    }
    let mut orden: Vec<usize> = (0..colores.len()).filter(|&c| areas[c] > 0).collect();
    orden.sort_by_key(|&c| std::cmp::Reverse(areas[c]));
    if orden.is_empty() {
        return Err(Error::motor(NADA, "sin zonas tras limpiar"));
    }
    // Antes de gastar minutos: cerca de 1,6 puntadas por mm² de relleno.
    let area_mm2 = areas.iter().sum::<usize>() as f32 / (s * s);
    if area_mm2 * 1.6 > MAX_PUNTADAS as f32 {
        return Err(Error::motor(DEMASIADO, format!("{area_mm2:.0} mm² de relleno")));
    }
    let mut puesto = vec![usize::MAX; colores.len()];
    for (n, &c) in orden.iter().enumerate() {
        puesto[c] = n;
    }

    const ANGULOS: [i32; 6] = [45, -45, 0, 90, 20, -70];
    let mut bloques = Vec::new();
    let mut desde = (0.0, 0.0);
    for (n, &c) in orden.iter().enumerate() {
        ctx.comprobar_cancelacion()?;
        let mut relleno: Vec<bool> = e.iter().map(|&v| usize::from(v) == c).collect();
        // En una foto lo estrecho es ruido, no un trazo que haya que respetar.
        let lineas = if foto { Vec::new() } else { separar_finas(&mut relleno, w, h, s) };
        // Se mete 0,25 mm por debajo de los colores que se cosen después, para que no quede rendija.
        let cerca = distancia(&relleno, w, h);
        for i in 0..w * h {
            if e[i] != FONDO && puesto[usize::from(e[i])] > n && cerca[i] <= 0.25 * s {
                relleno[i] = true;
            }
        }
        let mut llenos = Vec::new();
        for (d, orilla) in contornos(&relleno, w, h, s)? {
            llenos.push(Objeto { d, orilla, saten: None, angulo: ANGULOS[n % ANGULOS.len()] });
        }
        let satenes: Vec<Objeto> = lineas
            .into_iter()
            .map(|l| {
                let mut d = String::new();
                for (k, p) in l.puntos.iter().enumerate() {
                    let _ = write!(d, "{}{:.2},{:.2}", if k == 0 { "M" } else { "L" }, p.0 / s, p.1 / s);
                }
                let orilla = l.puntos.iter().map(|p| (p.0 / s, p.1 / s)).collect();
                Objeto { d, orilla, saten: Some(l.ancho_mm), angulo: 0 }
            })
            .collect();
        let mut objetos = ordenar_cerca(llenos, &mut desde);
        objetos.extend(ordenar_cerca(satenes, &mut desde));
        if !objetos.is_empty() {
            bloques.push((colores[c].1, objetos));
        }
        (ctx.progreso)(Some(0.2 + 0.15 * (n + 1) as f32 / orden.len() as f32));
    }
    if bloques.is_empty() {
        return Err(Error::motor(NADA, "sin formas tras trazar"));
    }
    Ok(escribir_svg(&bloques, w as f32 / s, h as f32 / s))
}

/// ¿Quedan las dos formas a más de `mm` una de otra?
fn separadas(a: &[Punto], b: &[Punto], mm: f32) -> bool {
    !a.iter().any(|p| b.iter().any(|q| (p.0 - q.0).hypot(p.1 - q.1) <= mm))
}

fn escribir_svg(bloques: &[([u8; 3], Vec<Objeto>)], ancho: f32, alto: f32) -> String {
    let mut s = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<svg xmlns=\"http://www.w3.org/2000/svg\" \
         xmlns:inkstitch=\"http://inkstitch.org/namespace\" width=\"{ancho}mm\" height=\"{alto}mm\" viewBox=\"0 0 {ancho} {alto}\">\n\
         <metadata><inkstitch:inkstitch_svg_version>4</inkstitch:inkstitch_svg_version>\
         <inkstitch:collapse_len_mm>3</inkstitch:collapse_len_mm>\
         <inkstitch:min_stitch_len_mm>0.3</inkstitch:min_stitch_len_mm></metadata>\n"
    );
    for (rgb, objetos) in bloques {
        let color = format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2]);
        for (i, o) in objetos.iter().enumerate() {
            // Se corta el hilo al cambiar de color y antes de un viaje que se vería.
            let cortar = objetos.get(i + 1).is_none_or(|p| separadas(&o.orilla, &p.orilla, 3.0));
            let corte = if cortar { " inkstitch:trim_after=\"True\"" } else { "" };
            let _ = match o.saten {
                Some(a) => writeln!(
                    s,
                    "<path style=\"fill:none;stroke:{color};stroke-width:{a:.2}\" inkstitch:stroke_method=\"zigzag_stitch\" \
                     inkstitch:zigzag_spacing_mm=\"0.4\"{corte} d=\"{}\"/>",
                    o.d
                ),
                None => writeln!(
                    s,
                    "<path style=\"fill:{color};stroke:none;fill-rule:evenodd\" inkstitch:angle=\"{}\" \
                     inkstitch:row_spacing_mm=\"0.3\" inkstitch:max_stitch_length_mm=\"4\" inkstitch:expand_mm=\"0.15\" \
                     inkstitch:fill_underlay=\"True\"{corte} d=\"{}\"/>",
                    o.angulo,
                    o.d
                ),
            };
        }
    }
    s.push_str("</svg>\n");
    s
}

// ---------------------------------------------------------------- Ink/Stitch

/// Como `proceso::ejecutar`, pero la salida es binaria y puede ser grande: va directa a un archivo.
fn inkstitch(ctx: &Contexto, dir: &Path, svg: &Path, salida: &Path) -> Result<()> {
    ctx.comprobar_cancelacion()?;
    let avisos = dir.join("inkstitch.log");
    let mut hijo = Command::new(ctx.programa(INKSTITCH)?)
        .args(["--extension=output", "--format=csv"])
        .arg(std::path::absolute(svg)?)
        .current_dir(dir)
        .env("INKSTITCH_OFFLINE_SCRIPT", "true")
        .stdin(Stdio::null())
        .stdout(fs::File::create(salida)?)
        .stderr(fs::File::create(&avisos)?)
        .creation_flags(SIN_VENTANA)
        .spawn()?;
    let peso = || [salida, &avisos].map(|p| fs::metadata(p).map_or(0, |m| m.len()));
    let (mut antes, mut desde) = (peso(), Instant::now());
    let estado = loop {
        match hijo.try_wait() {
            Ok(Some(e)) => break e,
            Ok(None) => {}
            Err(e) => {
                terminar(&mut hijo);
                return Err(e.into());
            }
        }
        if ctx.comprobar_cancelacion().is_err() {
            terminar(&mut hijo);
            return Err(Error::Cancelado);
        }
        let ahora = peso();
        if ahora != antes {
            (antes, desde) = (ahora, Instant::now());
        } else if desde.elapsed() > SIN_AVANCE {
            terminar(&mut hijo);
            return Err(Error::motor(
                "Crear las puntadas tardaba demasiado y se detuvo. Prueba con un tamaño menor o menos colores.",
                "Ink/Stitch sin avance",
            ));
        }
        thread::sleep(Duration::from_millis(50));
    };
    if !estado.success() || fs::metadata(salida)?.len() == 0 {
        let detalle = String::from_utf8_lossy(&fs::read(&avisos)?).into_owned();
        return Err(Error::motor("No pude crear las puntadas de esta imagen.", format!("{estado}\n{detalle}")));
    }
    Ok(())
}

/// Ink/Stitch trabaja en un proceso hijo, así que se cierra todo el árbol.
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

fn puntadas(csv: &Path) -> Result<usize> {
    let texto = fs::read(csv)?;
    Ok(String::from_utf8_lossy(&texto[..texto.len().min(2048)])
        .lines()
        .find_map(|l| l.strip_prefix("\">\",\"STITCH_COUNT:\",\""))
        .and_then(|v| v.trim_end_matches('"').trim().parse().ok())
        .unwrap_or(0))
}

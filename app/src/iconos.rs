//! Iconos dibujados a mano, para no depender de que una tipografía tenga el símbolo.
use eframe::egui::{self, Color32, Pos2, Rect, Sense, Shape, Stroke, Ui, Vec2, pos2, vec2};

#[derive(Clone, Copy, PartialEq)]
pub enum Icono {
    Bien,
    Mal,
    Ojo,
    Reloj,
    Cruz,
    Subir,
    Candado,
}

/// Dibuja el icono en `r`. Siempre va acompañado de palabras.
pub fn pintar(p: &egui::Painter, r: Rect, icono: Icono, color: Color32) {
    let t = (r.width() / 10.0).max(1.6);
    let s = Stroke::new(t, color);
    let en = |x: f32, y: f32| pos2(r.left() + x * r.width(), r.top() + y * r.height());
    let linea = |puntos: Vec<Pos2>| {
        p.add(Shape::line(puntos, s));
    };
    match icono {
        Icono::Bien => {
            p.circle_stroke(r.center(), r.width() * 0.45, s);
            linea(vec![en(0.28, 0.52), en(0.44, 0.68), en(0.72, 0.36)]);
        }
        Icono::Mal => {
            p.circle_stroke(r.center(), r.width() * 0.45, s);
            linea(vec![en(0.34, 0.34), en(0.66, 0.66)]);
            linea(vec![en(0.66, 0.34), en(0.34, 0.66)]);
        }
        Icono::Ojo => {
            linea(vec![en(0.5, 0.08), en(0.95, 0.88), en(0.05, 0.88), en(0.5, 0.08)]);
            linea(vec![en(0.5, 0.36), en(0.5, 0.61)]);
            p.circle_filled(en(0.5, 0.75), t * 0.7, color);
        }
        Icono::Reloj => {
            p.circle_stroke(r.center(), r.width() * 0.45, s);
            linea(vec![en(0.5, 0.27), en(0.5, 0.5), en(0.67, 0.62)]);
        }
        Icono::Cruz => {
            linea(vec![en(0.2, 0.2), en(0.8, 0.8)]);
            linea(vec![en(0.8, 0.2), en(0.2, 0.8)]);
        }
        Icono::Subir => {
            linea(vec![en(0.5, 0.66), en(0.5, 0.1)]);
            linea(vec![en(0.27, 0.33), en(0.5, 0.1), en(0.73, 0.33)]);
            linea(vec![en(0.1, 0.62), en(0.1, 0.9), en(0.9, 0.9), en(0.9, 0.62)]);
        }
        Icono::Candado => {
            p.rect_stroke(Rect::from_min_max(en(0.18, 0.45), en(0.82, 0.92)), 2.0, s, egui::StrokeKind::Middle);
            linea(vec![en(0.3, 0.45), en(0.3, 0.26), en(0.4, 0.12), en(0.6, 0.12), en(0.7, 0.26), en(0.7, 0.45)]);
        }
    }
}

/// Reserva sitio y dibuja el icono.
pub fn icono(ui: &mut Ui, icono: Icono, lado: f32, color: Color32) {
    let (r, _) = ui.allocate_exact_size(Vec2::splat(lado), Sense::hover());
    pintar(ui.painter(), r, icono, color);
}

/// El icono de la ventana: una flecha que va de un archivo a otro.
pub fn de_la_ventana() -> egui::IconData {
    const N: u32 = 64;
    let mut rgba = Vec::with_capacity((N * N * 4) as usize);
    let dentro = |p: egui::Pos2, r: Rect, radio: f32| {
        let q = pos2(p.x.clamp(r.left() + radio, r.right() - radio), p.y.clamp(r.top() + radio, r.bottom() - radio));
        p.distance(q) <= radio
    };
    let fondo = Rect::from_min_size(pos2(2.0, 2.0), vec2(60.0, 60.0));
    // Dos flechas en sentidos opuestos.
    let flecha = |p: egui::Pos2, y: f32, derecha: bool| {
        let x = if derecha { p.x } else { 64.0 - p.x };
        let cuerpo = (13.0..38.0).contains(&x) && (p.y - y).abs() <= 4.0;
        let punta = (36.0..52.0).contains(&x) && (p.y - y).abs() <= (52.0 - x) * 0.75;
        cuerpo || punta
    };
    for j in 0..N {
        for i in 0..N {
            let p = pos2(i as f32 + 0.5, j as f32 + 0.5);
            let color = if !dentro(p, fondo, 14.0) {
                [0, 0, 0, 0]
            } else if flecha(p, 22.0, true) || flecha(p, 42.0, false) {
                [255, 255, 255, 255]
            } else {
                [0x0F, 0x5F, 0xC4, 255]
            };
            rgba.extend_from_slice(&color);
        }
    }
    egui::IconData { rgba, width: N, height: N }
}

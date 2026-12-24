//! Controles pequeños que se repiten.
use crate::{
    iconos::{Icono, icono, pintar},
    tema::{ALTO_CONTROL, fuerte, paleta},
};
use eframe::egui::{
    self, Color32, FontId, Rect, Response, RichText, Sense, Stroke, StrokeKind, Ui, Vec2, Role, WidgetInfo, vec2,
};

pub fn boton(ui: &mut Ui, texto: &str) -> Response {
    ui.add(egui::Button::new(texto).min_size(vec2(0.0, ALTO_CONTROL)))
}

/// El botón que hace avanzar. Solo uno a la vez en pantalla.
pub fn boton_principal(ui: &mut Ui, texto: &str, activo: bool) -> Response {
    let p = paleta(ui);
    ui.scope(|ui| {
        let w = &mut ui.visuals_mut().widgets;
        for (estado, fondo) in [(&mut w.inactive, p.acento), (&mut w.hovered, p.acento_fuerte), (&mut w.active, p.acento_fuerte)] {
            estado.weak_bg_fill = fondo;
            estado.bg_stroke = Stroke::new(1.0, fondo);
            estado.fg_stroke.color = p.sobre_acento;
        }
        let mut letra = RichText::new(texto).font(fuerte(17.0));
        if activo {
            letra = letra.color(p.sobre_acento);
        } else {
            // Apagado se ve como un botón sin relleno, no como uno azul desteñido.
            let w = &mut ui.visuals_mut().widgets;
            w.noninteractive.weak_bg_fill = p.control_activo;
            w.inactive.weak_bg_fill = p.control_activo;
            w.inactive.bg_stroke = Stroke::new(1.0, p.borde);
            ui.visuals_mut().disabled_alpha = 1.0;
            letra = letra.color(p.texto_suave);
        }
        ui.add_enabled(activo, egui::Button::new(letra).min_size(vec2(160.0, 40.0)))
    })
    .inner
}

/// Botón con solo un dibujo; `nombre` es lo que leen los lectores de pantalla.
pub fn boton_icono(ui: &mut Ui, dibujo: Icono, nombre: &str) -> Response {
    let p = paleta(ui);
    let (r, resp) = ui.allocate_exact_size(Vec2::splat(ALTO_CONTROL), Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, nombre));
    let encima = resp.hovered() || resp.has_focus();
    if encima {
        ui.painter().rect_filled(r, 8.0, p.control_activo);
    }
    pintar(ui.painter(), Rect::from_center_size(r.center(), Vec2::splat(12.0)), dibujo, if encima { p.texto } else { p.texto_suave });
    resp.on_hover_text(nombre)
}

/// Acorta por el medio para que se vean el principio y la extensión.
pub fn recortar(texto: &str, ancho: f32, medir: impl Fn(&str) -> f32) -> String {
    if medir(texto) <= ancho {
        return texto.to_owned();
    }
    let letras: Vec<char> = texto.chars().collect();
    let con = |n: usize| {
        let fin = n / 2;
        let mut s: String = letras[..n - fin].iter().collect();
        s.push('…');
        s.extend(&letras[letras.len() - fin..]);
        s
    };
    let (mut bajo, mut alto) = (0, letras.len().saturating_sub(1));
    while bajo < alto {
        let medio = (bajo + alto).div_ceil(2);
        if medir(&con(medio)) <= ancho { bajo = medio } else { alto = medio - 1 }
    }
    con(bajo)
}

/// Texto de una línea; el completo aparece al pasar el ratón y lo leen los lectores de pantalla.
pub fn texto_recortado(ui: &mut Ui, completo: &str, fuente: FontId, color: Color32, ancho: f32) -> Response {
    texto_recortado_con_ayuda(ui, completo, completo, fuente, color, ancho)
}

pub fn texto_recortado_con_ayuda(ui: &mut Ui, completo: &str, ayuda: &str, fuente: FontId, color: Color32, ancho: f32) -> Response {
    let medir = |s: &str| ui.painter().layout_no_wrap(s.to_owned(), fuente.clone(), color).size().x;
    let corto = recortar(completo, ancho, medir);
    let recortado = corto != completo;
    let galera = ui.painter().layout_no_wrap(corto, fuente, color);
    let (r, resp) = ui.allocate_exact_size(galera.size(), Sense::hover());
    ui.painter().galley(r.min, galera, color);
    resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, completo));
    if recortado || ayuda != completo { resp.on_hover_text(ayuda) } else { resp }
}

/// Un icono seguido de un texto que puede ocupar varias líneas.
pub fn linea_con_icono(ui: &mut Ui, dibujo: Icono, color: Color32, texto: &str, pequeno: bool) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.add_space(3.0);
            icono(ui, dibujo, 16.0, color);
        });
        let mut t = RichText::new(texto).color(color);
        if pequeno {
            t = t.small();
        }
        ui.add(egui::Label::new(t).wrap());
    });
}

/// Algo que la persona debe saber.
pub fn nota(ui: &mut Ui, texto: &str) {
    let p = paleta(ui);
    let marco = egui::Frame::new().fill(p.acento_tenue).corner_radius(8.0).inner_margin(egui::Margin::symmetric(12, 8));
    marco.show(ui, |ui| {
        ui.set_width(ui.available_width());
        linea_con_icono(ui, Icono::Ojo, p.texto, texto, false);
    });
}

/// El recuadro de cada grupo de archivos.
pub fn tarjeta(ui: &mut Ui, contenido: impl FnOnce(&mut Ui)) {
    let p = paleta(ui);
    egui::Frame::new()
        .fill(p.superficie)
        .stroke(Stroke::new(1.0, p.borde))
        .corner_radius(12.0)
        .inner_margin(egui::Margin::symmetric(16, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            contenido(ui);
        });
    ui.add_space(4.0);
}

/// Raya fina entre filas de una tarjeta.
pub fn raya(ui: &mut Ui) {
    let p = paleta(ui);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_stroke(Rect::from_min_size(r.min, vec2(r.width(), 0.0)), 0.0, Stroke::new(1.0, p.borde), StrokeKind::Middle);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recorta_por_el_medio_y_conserva_la_extension() {
        let medir = |s: &str| s.chars().count() as f32;
        assert_eq!(recortar("corto.png", 20.0, medir), "corto.png");
        let r = recortar("vacaciones de verano en la montaña.jpeg", 15.0, medir);
        assert_eq!(r.chars().count(), 15);
        assert!(r.starts_with("vacacio") && r.ends_with(".jpeg") && r.contains('…'), "{r}");
    }
}

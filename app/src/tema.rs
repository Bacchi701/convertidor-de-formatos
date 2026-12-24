//! Colores, tamaños de letra, espacios y tipografías de Windows.
use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Stroke, TextStyle, Theme, Vec2,
};
use std::sync::Arc;

pub const ALTO_CONTROL: f32 = 36.0;
pub const RADIO: u8 = 8;

#[derive(Clone, Copy)]
pub struct Paleta {
    pub fondo: Color32,
    pub superficie: Color32,
    pub control_activo: Color32,
    pub texto: Color32,
    pub texto_suave: Color32,
    pub borde: Color32,
    /// Borde de botones y campos: más visible que el de las tarjetas.
    pub borde_control: Color32,
    pub acento: Color32,
    pub acento_fuerte: Color32,
    pub sobre_acento: Color32,
    pub acento_tenue: Color32,
    pub bien: Color32,
    pub mal: Color32,
    pub ojo: Color32,
}

const CLARO: Paleta = Paleta {
    fondo: Color32::from_rgb(0xF4, 0xF4, 0xF2),
    superficie: Color32::from_rgb(0xFF, 0xFF, 0xFF),
    control_activo: Color32::from_rgb(0xE9, 0xEA, 0xEE),
    texto: Color32::from_rgb(0x1B, 0x1C, 0x1F),
    texto_suave: Color32::from_rgb(0x55, 0x59, 0x61),
    borde: Color32::from_rgb(0xDA, 0xDB, 0xDF),
    borde_control: Color32::from_rgb(0x8A, 0x8E, 0x98),
    acento: Color32::from_rgb(0x0F, 0x5F, 0xC4),
    acento_fuerte: Color32::from_rgb(0x0A, 0x4A, 0x9C),
    sobre_acento: Color32::WHITE,
    acento_tenue: Color32::from_rgb(0xE6, 0xEF, 0xFB),
    bien: Color32::from_rgb(0x14, 0x6C, 0x37),
    mal: Color32::from_rgb(0xB0, 0x23, 0x1B),
    ojo: Color32::from_rgb(0x80, 0x55, 0x00),
};

const OSCURO: Paleta = Paleta {
    fondo: Color32::from_rgb(0x1B, 0x1C, 0x1F),
    superficie: Color32::from_rgb(0x26, 0x27, 0x2B),
    control_activo: Color32::from_rgb(0x34, 0x36, 0x3C),
    texto: Color32::from_rgb(0xEE, 0xEF, 0xF1),
    texto_suave: Color32::from_rgb(0xB6, 0xB9, 0xC1),
    borde: Color32::from_rgb(0x3A, 0x3C, 0x42),
    borde_control: Color32::from_rgb(0x74, 0x78, 0x83),
    acento: Color32::from_rgb(0x85, 0xB8, 0xFF),
    acento_fuerte: Color32::from_rgb(0xAD, 0xCF, 0xFF),
    sobre_acento: Color32::from_rgb(0x08, 0x1A, 0x33),
    acento_tenue: Color32::from_rgb(0x22, 0x33, 0x4D),
    bien: Color32::from_rgb(0x74, 0xD3, 0x96),
    mal: Color32::from_rgb(0xFF, 0x9F, 0x97),
    ojo: Color32::from_rgb(0xF0, 0xC4, 0x6C),
};

pub fn paleta(ui: &egui::Ui) -> Paleta {
    if ui.visuals().dark_mode { OSCURO } else { CLARO }
}

/// Familia en negrita suave para los títulos.
pub fn fuerte(tamano: f32) -> FontId {
    FontId::new(tamano, FontFamily::Name("fuerte".into()))
}

fn fuentes() -> FontDefinitions {
    let mut f = FontDefinitions::default();
    let windows = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    let carpeta = std::path::Path::new(&windows).join("Fonts");
    let mut cargar = |nombre: &str, archivo: &str| {
        std::fs::read(carpeta.join(archivo))
            .map(|datos| f.font_data.insert(nombre.to_owned(), Arc::new(FontData::from_owned(datos))))
            .is_ok()
    };
    let normal = cargar("segoe", "segoeui.ttf");
    let negrita = cargar("segoe-semi", "seguisb.ttf");
    let proporcional = f.families.entry(FontFamily::Proportional).or_default();
    if normal {
        proporcional.insert(0, "segoe".to_owned());
    }
    let mut titulos = proporcional.clone();
    if negrita {
        titulos.insert(0, "segoe-semi".to_owned());
    }
    f.families.insert(FontFamily::Name("fuerte".into()), titulos);
    f
}

/// Deja el contexto listo. El tema claro u oscuro lo decide Windows.
pub fn instalar(ctx: &egui::Context) {
    ctx.set_fonts(fuentes());
    for (tema, p) in [(Theme::Light, CLARO), (Theme::Dark, OSCURO)] {
        ctx.style_mut_of(tema, |s| {
            s.text_styles = [
                (TextStyle::Heading, fuerte(21.0)),
                (TextStyle::Body, FontId::proportional(16.0)),
                (TextStyle::Button, FontId::proportional(16.0)),
                (TextStyle::Small, FontId::proportional(15.0)),
                (TextStyle::Monospace, FontId::monospace(15.0)),
            ]
            .into();
            s.spacing.item_spacing = Vec2::new(10.0, 8.0);
            s.spacing.button_padding = Vec2::new(14.0, 6.0);
            s.spacing.interact_size = Vec2::new(ALTO_CONTROL, ALTO_CONTROL);
            s.spacing.scroll = egui::style::ScrollStyle::solid();
            s.interaction.selectable_labels = false;
            let v = &mut s.visuals;
            v.panel_fill = p.fondo;
            v.window_fill = p.superficie;
            v.window_stroke = Stroke::new(1.0, p.borde);
            // El fondo de las barras de avance y de desplazamiento tiene que distinguirse.
            v.extreme_bg_color = p.control_activo;
            v.text_edit_bg_color = Some(p.superficie);
            v.faint_bg_color = p.control_activo;
            v.weak_text_color = Some(p.texto_suave);
            v.hyperlink_color = p.acento;
            v.selection.bg_fill = p.acento_tenue;
            v.selection.stroke = Stroke::new(1.0, p.acento);
            v.warn_fg_color = p.ojo;
            v.error_fg_color = p.mal;
            let w = &mut v.widgets;
            for (estado, fondo, borde) in [
                (&mut w.noninteractive, p.superficie, p.borde),
                (&mut w.inactive, p.superficie, p.borde_control),
                (&mut w.hovered, p.control_activo, p.acento),
                (&mut w.active, p.control_activo, p.acento),
                (&mut w.open, p.control_activo, p.borde_control),
            ] {
                estado.bg_fill = fondo;
                estado.weak_bg_fill = fondo;
                estado.bg_stroke = Stroke::new(1.0, borde);
                estado.fg_stroke = Stroke::new(1.5, p.texto);
                estado.corner_radius = CornerRadius::same(RADIO);
                estado.expansion = 0.0;
            }
            // `bg_fill` es el color del tirador de las barras de desplazamiento.
            w.inactive.bg_fill = p.borde_control;
            w.hovered.bg_fill = p.texto_suave;
            w.active.bg_fill = p.texto_suave;
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luz(c: Color32) -> f32 {
        let l = |v: u8| {
            let v = f32::from(v) / 255.0;
            if v <= 0.040_45 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * l(c.r()) + 0.7152 * l(c.g()) + 0.0722 * l(c.b())
    }

    fn contraste(a: Color32, b: Color32) -> f32 {
        let (x, y) = (luz(a) + 0.05, luz(b) + 0.05);
        x.max(y) / x.min(y)
    }

    #[test]
    fn el_texto_se_lee_en_claro_y_oscuro() {
        for p in [CLARO, OSCURO] {
            for fondo in [p.fondo, p.superficie, p.acento_tenue, p.control_activo] {
                for texto in [p.texto, p.texto_suave, p.bien, p.mal, p.ojo, p.acento] {
                    assert!(contraste(texto, fondo) >= 4.5, "{texto:?} sobre {fondo:?}: {}", contraste(texto, fondo));
                }
            }
            assert!(contraste(p.sobre_acento, p.acento) >= 4.5);
            assert!(contraste(p.sobre_acento, p.acento_fuerte) >= 4.5);
            assert!(contraste(p.borde_control, p.superficie) >= 3.0);
        }
    }
}

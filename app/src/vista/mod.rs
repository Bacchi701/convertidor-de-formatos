//! La pantalla. Lee el estado y devuelve lo que la persona pidió; no cambia nada por su cuenta.
mod bordado;
mod dialogos;
mod lista;
pub mod piezas;

use crate::{
    bordado::Cambio,
    estado::{Estado, Fase, Id},
    iconos::{Icono, icono, pintar},
    tema::{self, fuerte, paleta},
};
use eframe::egui::{
    self, Align, Align2, FontId, Layout, Order, Rect, Sense, Shape, Stroke, StrokeKind, Ui, UiBuilder, Vec2, pos2, vec2,
};
use piezas::{boton, boton_principal, linea_con_icono};
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq)]
pub enum Accion {
    ElegirArchivos,
    ElegirCarpeta,
    CarpetaOriginal,
    Quitar(Id),
    Elegir(&'static str, &'static str),
    Bordado(&'static str, Cambio),
    /// Grupo y posición del archivo dentro de él.
    VerPrevia(&'static str, usize),
    CerrarPrevia,
    Convertir,
    Cancelar,
    Reintentar,
    Nuevo,
    Abrir(PathBuf),
    Mostrar(PathBuf),
    SeguirConvirtiendo,
    DetenerYSalir,
}

pub struct Selector {
    pub origen: &'static str,
    pub busqueda: String,
    pub enfocar: bool,
    /// Familia a la que hay que saltar.
    pub saltar_a: Option<&'static str>,
}

/// Lo que solo le importa a la pantalla.
#[derive(Default)]
pub struct Local {
    pub selector: Option<Selector>,
    pub confirmar_salida: bool,
    pub saliendo: bool,
    /// La imagen de la vista previa ya cargada en la tarjeta gráfica.
    pub textura: Option<(u64, egui::TextureHandle)>,
}

const ANCHO_MAXIMO: f32 = 860.0;

pub fn mostrar(ui: &mut Ui, estado: &Estado, local: &mut Local, arrastrando: bool) -> Vec<Accion> {
    let mut acciones = Vec::new();
    let p = paleta(ui);
    let margen = |v: f32| egui::Frame::new().fill(p.fondo).inner_margin(egui::Margin::symmetric(20, v as i8));

    // Con mucho zoom queda poca altura: lo fijo se reduce a la barra con el botón principal.
    let bajo = ui.available_height() < 460.0;
    if !bajo {
        egui::Panel::top("pasos").frame(margen(10.0)).show_separator_line(false).show(ui, |ui| {
            columna(ui, |ui| pasos(ui, estado));
        });
    }
    if !(bajo && estado.archivos().is_empty()) {
        egui::Panel::bottom("barra")
            .frame(egui::Frame::new().fill(p.superficie).inner_margin(egui::Margin::symmetric(20, if bajo { 6 } else { 10 })))
            .show(ui, |ui| columna(ui, |ui| barra(ui, estado, &mut acciones, bajo)));
    }
    egui::CentralPanel::default().frame(margen(0.0)).show(ui, |ui| {
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            columna(ui, |ui| {
                ui.add_space(4.0);
                if bajo {
                    pasos(ui, estado);
                }
                for nota in &estado.notas {
                    piezas::nota(ui, nota);
                }
                if bajo && estado.fase() == Fase::Terminado {
                    resumen(ui, estado);
                }
                if estado.archivos().is_empty() {
                    zona_vacia(ui, estado, &mut acciones);
                } else if estado.fase() == Fase::Preparando {
                    lista::preparar(ui, estado, local, &mut acciones);
                } else {
                    lista::resultados(ui, estado, &mut acciones);
                }
                if bajo {
                    if estado.fase() == Fase::Preparando && !estado.archivos().is_empty() {
                        let angosto = ui.available_width() < 600.0;
                        guardar_en(ui, estado, &mut acciones, angosto);
                    }
                    privacidad(ui);
                }
                ui.add_space(12.0);
            });
        });
    });

    dialogos::selector(ui, estado, local, &mut acciones);
    bordado::previa(ui, estado, local, &mut acciones);
    dialogos::salida(ui, local, &mut acciones);
    if arrastrando {
        velo(ui, estado.convirtiendo());
    }
    anillo_de_foco(ui);
    acciones
}

/// Centra el contenido y evita líneas larguísimas en pantallas anchas.
fn columna(ui: &mut Ui, contenido: impl FnOnce(&mut Ui)) {
    let ancho = ui.available_width().min(ANCHO_MAXIMO);
    let sobra = (ui.available_width() - ancho) / 2.0;
    ui.horizontal(|ui| {
        ui.add_space((sobra - ui.spacing().item_spacing.x).max(0.0));
        ui.vertical(|ui| {
            ui.set_width(ancho);
            contenido(ui);
        });
    });
}

fn pasos(ui: &mut Ui, estado: &Estado) {
    let p = paleta(ui);
    let actual = match estado.fase() {
        _ if estado.archivos().is_empty() => 0,
        Fase::Preparando if estado.motivo_bloqueo().is_some() => 1,
        Fase::Preparando | Fase::Convirtiendo { .. } => 2,
        Fase::Terminado => 3,
    };
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 22.0;
        for (i, nombre) in ["Agrega archivos", "Elige el formato", "Convierte"].into_iter().enumerate() {
            let fuente = if i == actual { fuerte(16.0) } else { FontId::proportional(16.0) };
            let color = if i == actual { p.texto } else { p.texto_suave };
            let texto = ui.painter().layout_no_wrap(nombre.to_owned(), fuente, color);
            let (r, resp) = ui.allocate_exact_size(vec2(26.0 + 8.0 + texto.size().x, 28.0), Sense::hover());
            let estado_paso = if i < actual { "hecho" } else if i == actual { "paso actual" } else { "pendiente" };
            resp.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::Label, true, format!("Paso {}: {nombre}, {estado_paso}", i + 1))
            });
            let centro = pos2(r.left() + 13.0, r.center().y);
            let pintor = ui.painter();
            if i < actual {
                pintar(pintor, Rect::from_center_size(centro, Vec2::splat(24.0)), Icono::Bien, p.bien);
            } else {
                let (fondo, borde, numero) = if i == actual {
                    (p.acento, p.acento, p.sobre_acento)
                } else {
                    (p.fondo, p.borde_control, p.texto_suave)
                };
                pintor.circle(centro, 12.0, fondo, Stroke::new(1.5, borde));
                pintor.text(centro, Align2::CENTER_CENTER, i + 1, fuerte(15.0), numero);
            }
            pintor.galley(pos2(r.left() + 34.0, r.center().y - texto.size().y / 2.0), texto, color);
        }
    });
}

fn zona_punteada(ui: &Ui, r: Rect, color: egui::Color32, grosor: f32) {
    let r = r.shrink(grosor);
    let esquinas = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()];
    ui.painter().extend(Shape::dashed_line(&esquinas, Stroke::new(grosor, color), 8.0, 6.0));
}

fn zona_vacia(ui: &mut Ui, estado: &Estado, acciones: &mut Vec<Accion>) {
    let p = paleta(ui);
    // Todo lo que queda a la vista: cuanto más grande, más fácil es acertar al soltar.
    let alto = (ui.clip_rect().bottom() - ui.cursor().top() - 16.0).max(300.0);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), alto), Sense::hover());
    ui.painter().rect_filled(r, 14.0, p.superficie);
    zona_punteada(ui, r, p.borde_control, 1.5);
    ui.scope_builder(UiBuilder::new().max_rect(r.shrink(20.0)).layout(Layout::top_down(Align::Center)), |ui| {
        ui.add_space(((alto - 40.0 - 236.0) / 2.0).max(0.0));
        icono(ui, Icono::Subir, 44.0, p.acento);
        ui.add_space(6.0);
        ui.label(egui::RichText::new("Arrastra aquí tus archivos").font(fuerte(26.0)).color(p.texto));
        ui.label("o búscalos en tu equipo");
        ui.add_space(6.0);
        if boton_principal(ui, "Elegir archivos", true).clicked() {
            acciones.push(Accion::ElegirArchivos);
        }
        ui.add_space(8.0);
        ui.label(egui::RichText::new("Fotos, música, videos, documentos, hojas de cálculo, comprimidos, bordados y diseños.").small().color(p.texto_suave));
        ui.label(egui::RichText::new("Atajo de teclado: Ctrl + O").small().color(p.texto_suave));
        if estado.revisando() {
            ui.label("Revisando tus archivos…");
        }
    });
}

fn privacidad(ui: &mut Ui) {
    let p = paleta(ui);
    linea_con_icono(ui, Icono::Candado, p.texto_suave, "Tus archivos no salen de este equipo y el original no se modifica.", true);
}

fn barra(ui: &mut Ui, estado: &Estado, acciones: &mut Vec<Accion>, bajo: bool) {
    let p = paleta(ui);
    let angosto = ui.available_width() < 600.0;
    if estado.archivos().is_empty() {
        privacidad(ui);
        return;
    }
    match estado.fase() {
        Fase::Preparando => {
            if !bajo {
                guardar_en(ui, estado, acciones, angosto);
            }
            let motivo = estado.motivo_bloqueo();
            fila_de_botones(ui, angosto, |ui| {
                if boton_principal(ui, &estado.texto_boton(), motivo.is_none()).clicked() {
                    acciones.push(Accion::Convertir);
                }
                if let Some(m) = &motivo {
                    ui.add(egui::Label::new(egui::RichText::new(m).color(p.texto_suave)).wrap());
                }
            });
        }
        Fase::Convirtiendo { cancelando } => {
            let (avance, hechos, total) = estado.avance();
            let texto = if cancelando {
                "Deteniendo…".to_owned()
            } else {
                format!("Convirtiendo {} de {total}", (hechos + 1).min(total))
            };
            ui.label(egui::RichText::new(&texto).font(fuerte(16.0)));
            ui.horizontal(|ui| {
                let ancho = (ui.available_width() - 120.0).max(60.0);
                ui.add(egui::ProgressBar::new(avance).desired_width(ancho).desired_height(10.0).fill(p.acento));
                if ui.add_enabled(!cancelando, egui::Button::new("Cancelar")).clicked() {
                    acciones.push(Accion::Cancelar);
                }
            });
        }
        Fase::Terminado => {
            let (mal, sin) = (estado.fallidos(), estado.cancelados());
            if !bajo {
                resumen(ui, estado);
            }
            fila_de_botones(ui, angosto, |ui| {
                if boton_principal(ui, "Convertir más archivos", true).clicked() {
                    acciones.push(Accion::Nuevo);
                }
                let repetir = match (mal, sin) {
                    (0, 0) => None,
                    (0, _) => Some("Convertir los que faltan"),
                    _ => Some("Reintentar los que fallaron"),
                };
                if let Some(t) = repetir
                    && boton(ui, t).clicked()
                {
                    acciones.push(Accion::Reintentar);
                }
            });
        }
    }
    if !bajo {
        privacidad(ui);
    }
}

fn guardar_en(ui: &mut Ui, estado: &Estado, acciones: &mut Vec<Accion>, angosto: bool) {
    let p = paleta(ui);
    ui.horizontal_wrapped(|ui| {
        ui.label(egui::RichText::new("Guardar en:").font(fuerte(16.0)));
        let ancho = (ui.available_width() - if angosto { 0.0 } else { 340.0 }).max(80.0);
        let carpeta = estado.carpeta.as_ref().map(|c| c.display().to_string());
        let texto = carpeta.as_deref().unwrap_or("La misma carpeta del original");
        piezas::texto_recortado(ui, texto, FontId::proportional(16.0), p.texto, ancho);
        if boton(ui, "Cambiar carpeta").clicked() {
            acciones.push(Accion::ElegirCarpeta);
        }
        if estado.carpeta.is_some() && boton(ui, "Usar la del original").clicked() {
            acciones.push(Accion::CarpetaOriginal);
        }
    });
}

fn resumen(ui: &mut Ui, estado: &Estado) {
    let p = paleta(ui);
    let (ok, mal, sin) = (estado.listos(), estado.fallidos(), estado.cancelados());
    let (dibujo, color) = if mal == 0 && sin == 0 {
        (Icono::Bien, p.bien)
    } else if ok == 0 {
        (Icono::Mal, p.mal)
    } else {
        (Icono::Ojo, p.ojo)
    };
    ui.horizontal(|ui| {
        icono(ui, dibujo, 22.0, color);
        ui.add(egui::Label::new(egui::RichText::new(estado.resumen()).font(fuerte(18.0))).wrap());
    });
}

/// Con sitio, una fila que empieza por la derecha, donde Windows pone el botón principal.
fn fila_de_botones(ui: &mut Ui, angosto: bool, contenido: impl FnOnce(&mut Ui)) {
    if angosto {
        ui.vertical(contenido);
    } else {
        let fila = vec2(ui.available_width(), 40.0);
        ui.allocate_ui_with_layout(fila, Layout::right_to_left(Align::Center), contenido);
    }
}

/// Mientras se arrastra algo encima de la ventana.
fn velo(ui: &Ui, convirtiendo: bool) {
    let p = paleta(ui);
    let r = ui.ctx().content_rect();
    let pintor = ui.ctx().layer_painter(egui::LayerId::new(Order::Tooltip, egui::Id::unique("velo")));
    pintor.rect_filled(r, 0.0, p.acento_tenue.gamma_multiply(0.94));
    let borde = r.shrink(14.0);
    pintor.rect_stroke(borde, 14.0, Stroke::new(3.0, p.acento), StrokeKind::Inside);
    let texto = if convirtiendo { "Espera a que termine la conversión" } else { "Suelta para agregar" };
    pintar(&pintor, Rect::from_center_size(r.center() - vec2(0.0, 40.0), Vec2::splat(48.0)), Icono::Subir, p.acento);
    pintor.text(r.center() + vec2(0.0, 20.0), Align2::CENTER_CENTER, texto, fuerte(24.0), p.texto);
}

/// Marca bien visible del control que tiene el teclado.
fn anillo_de_foco(ui: &Ui) {
    let ctx = ui.ctx();
    let Some(r) = ctx.memory(|m| m.focused()).and_then(|id| ctx.read_response(id)) else { return };
    if r.interact_rect.is_positive() {
        let pintor = ctx.layer_painter(egui::LayerId::new(Order::Tooltip, egui::Id::unique("foco")));
        let color = paleta(ui).acento;
        pintor.rect_stroke(r.interact_rect.expand(2.0), f32::from(tema::RADIO) + 2.0, Stroke::new(2.5, color), StrokeKind::Outside);
    }
}

//! Las dos ventanitas: elegir formato y confirmar la salida.
use super::{Accion, Local, piezas::*};
use crate::{
    estado::{Estado, secciones},
    tema::{fuerte, paleta},
};
use eframe::egui::{self, FontId, Id, Key, RichText, Sense, Stroke, StrokeKind, Ui, Role, WidgetInfo, pos2, vec2};

fn marco(ui: &Ui) -> egui::Frame {
    egui::Frame::popup(ui.style()).corner_radius(14.0).inner_margin(egui::Margin::same(18))
}

pub(super) fn selector(ui: &mut Ui, estado: &Estado, local: &mut Local, acciones: &mut Vec<Accion>) {
    let Some(sel) = &mut local.selector else { return };
    let grupos = estado.grupos();
    let Some(g) = grupos.iter().find(|g| g.formato.id == sel.origen) else {
        local.selector = None;
        return;
    };
    let p = paleta(ui);
    let pantalla = ui.ctx().content_rect();
    let mut cerrar = false;
    let modal = egui::Modal::new(Id::unique("selector")).frame(marco(ui)).show(ui.ctx(), |ui| {
        ui.set_width((pantalla.width() - 72.0).min(480.0));
        ui.add(egui::Label::new(RichText::new(format!("Convertir {} a", g.con_articulo())).heading()).wrap());
        let buscar = ui.add(
            egui::TextEdit::singleline(&mut sel.busqueda)
                .hint_text("Buscar formato, por ejemplo: Word")
                .desired_width(f32::INFINITY)
                .margin(vec2(10.0, 8.0)),
        );
        buscar.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, "Buscar formato"));
        if sel.enfocar {
            buscar.request_focus();
            sel.enfocar = false;
        }
        let secciones = secciones(g.formato, g.opciones, &sel.busqueda);
        // Intro en el buscador elige el primer resultado, solo si se buscó algo.
        if buscar.lost_focus()
            && ui.input(|i| i.key_pressed(Key::Enter))
            && !sel.busqueda.trim().is_empty()
            && let Some(o) = secciones.first().and_then(|s| s.1.first())
        {
            acciones.push(Accion::Elegir(g.formato.id, o.formato.id));
            cerrar = true;
        }
        let alto = (pantalla.height() - 250.0).clamp(80.0, 420.0);
        egui::ScrollArea::vertical().max_height(alto).auto_shrink([false, true]).show(ui, |ui| {
            if secciones.is_empty() {
                ui.label("No hay ningún formato con ese nombre.");
            }
            for (titulo, opciones) in secciones {
                ui.add_space(4.0);
                ui.label(RichText::new(titulo).font(fuerte(15.0)).color(p.texto_suave));
                for o in opciones {
                    let elegida = g.elegida.is_some_and(|e| e.formato.id == o.formato.id);
                    if opcion(ui, o.formato.nombre, o.formato.descripcion, elegida).clicked() {
                        acciones.push(Accion::Elegir(g.formato.id, o.formato.id));
                        cerrar = true;
                    }
                }
            }
        });
        ui.add_space(6.0);
        if boton(ui, "Cerrar").clicked() {
            cerrar = true;
        }
    });
    if cerrar || modal.should_close() {
        local.selector = None;
    }
}

/// Un formato: nombre grande y para qué sirve debajo. Toda la fila se puede pulsar.
fn opcion(ui: &mut Ui, nombre: &str, descripcion: &str, elegida: bool) -> egui::Response {
    let p = paleta(ui);
    let ancho = ui.available_width();
    let etiqueta = if elegida { format!("{nombre} (elegido)") } else { nombre.to_owned() };
    let titulo = ui.painter().layout_no_wrap(etiqueta, fuerte(16.0), p.texto);
    let texto = ui.painter().layout(descripcion.to_owned(), FontId::proportional(15.0), p.texto_suave, ancho - 24.0);
    let alto = titulo.size().y + texto.size().y + 12.0;
    let (r, resp) = ui.allocate_exact_size(vec2(ancho, alto.max(44.0)), Sense::click());
    resp.widget_info(|| WidgetInfo::selected(Role::Button, true, elegida, format!("{nombre}: {descripcion}")));
    if resp.gained_focus() {
        resp.scroll_to_me(None);
    }
    let encima = resp.hovered() || resp.has_focus();
    if elegida || encima {
        ui.painter().rect_filled(r, 8.0, if elegida { p.acento_tenue } else { p.control_activo });
    }
    if elegida {
        ui.painter().rect_stroke(r, 8.0, Stroke::new(1.0, p.acento), StrokeKind::Inside);
    }
    let y = r.top() + 6.0;
    let abajo = y + titulo.size().y;
    ui.painter().galley(pos2(r.left() + 12.0, y), titulo, p.texto);
    ui.painter().galley(pos2(r.left() + 12.0, abajo), texto, p.texto_suave);
    resp
}

pub(super) fn salida(ui: &mut Ui, local: &Local, acciones: &mut Vec<Accion>) {
    if !local.confirmar_salida {
        return;
    }
    let p = paleta(ui);
    let ancho = (ui.ctx().content_rect().width() - 72.0).min(420.0);
    let modal = egui::Modal::new(Id::unique("salida")).frame(marco(ui)).show(ui.ctx(), |ui| {
        ui.set_width(ancho);
        ui.label(RichText::new("¿Detener la conversión y salir?").heading());
        ui.add(
            egui::Label::new("Los archivos que ya están listos se conservan. El que se está convirtiendo no se guardará.").wrap(),
        );
        ui.add_space(8.0);
        if local.saliendo {
            ui.label(RichText::new("Deteniendo…").color(p.texto_suave));
            return;
        }
        ui.horizontal_wrapped(|ui| {
            if boton_principal(ui, "Seguir convirtiendo", true).clicked() {
                acciones.push(Accion::SeguirConvirtiendo);
            }
            if boton(ui, "Detener y salir").clicked() {
                acciones.push(Accion::DetenerYSalir);
            }
        });
    });
    if modal.should_close() && !local.saliendo {
        acciones.push(Accion::SeguirConvirtiendo);
    }
}

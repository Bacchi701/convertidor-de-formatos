//! La lista de archivos: antes de convertir y con los resultados.
use super::{Accion, Local, Selector, bordado, piezas::*, zona_punteada};
use crate::{
    estado::{Archivo, Estado, Grupo, Situacion, tamano_legible},
    iconos::{Icono, icono},
    tema::{ALTO_CONTROL, fuerte, paleta},
};
use eframe::egui::{self, FontId, RichText, Sense, Ui, Role, WidgetInfo, vec2};

pub(super) fn preparar(ui: &mut Ui, estado: &Estado, local: &mut Local, acciones: &mut Vec<Accion>) {
    agregar_mas(ui, estado, acciones);
    for g in estado.grupos() {
        let desactualizada = estado.previa_desactualizada(&g);
        ui.push_id(g.formato.id, |ui| tarjeta(ui, |ui| grupo(ui, &g, desactualizada, local, acciones)));
    }
    con_problema(ui, estado, acciones);
}

fn agregar_mas(ui: &mut Ui, estado: &Estado, acciones: &mut Vec<Accion>) {
    let p = paleta(ui);
    let marco = egui::Frame::new().inner_margin(egui::Margin::symmetric(16, 8)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            icono(ui, Icono::Subir, 18.0, p.acento);
            ui.label(if estado.revisando() { "Revisando tus archivos…" } else { "Arrastra más archivos aquí o" });
            if boton(ui, "Elegir archivos").clicked() {
                acciones.push(Accion::ElegirArchivos);
            }
        });
    });
    zona_punteada(ui, marco.response.rect, p.borde_control, 1.0);
    ui.add_space(4.0);
}

fn grupo(ui: &mut Ui, g: &Grupo<'_>, desactualizada: bool, local: &mut Local, acciones: &mut Vec<Accion>) {
    let p = paleta(ui);
    ui.add(egui::Label::new(RichText::new(g.titulo()).heading()).wrap());
    ui.horizontal_wrapped(|ui| {
        ui.label("Convertir a");
        let (texto, nombre) = match g.elegida {
            Some(o) => {
                ui.label(RichText::new(o.formato.nombre).font(fuerte(17.0)));
                ui.label(RichText::new(o.formato.descripcion).small().color(p.texto_suave));
                ("Cambiar formato", format!("Cambiar formato de {}", g.con_articulo()))
            }
            None => ("Elegir formato", format!("Elegir formato para {}", g.con_articulo())),
        };
        if g.opciones.len() > 1 {
            let r = if g.elegida.is_none() { boton_principal(ui, texto, true) } else { boton(ui, texto) };
            r.widget_info(|| WidgetInfo::labeled(Role::Button, true, &nombre));
            if r.clicked() {
                local.selector = Some(Selector { origen: g.formato.id, busqueda: String::new(), enfocar: true, saltar_a: None });
            }
        }
    });
    if let Some(ajuste) = &g.bordado {
        bordado::opciones(ui, g, ajuste, desactualizada, acciones);
    }
    for aviso in g.elegida.iter().flat_map(|o| &o.avisos) {
        linea_con_icono(ui, Icono::Ojo, p.ojo, aviso, true);
    }
    ui.add_space(2.0);
    for a in &g.archivos {
        raya(ui);
        fila(ui, a, acciones);
    }
}

fn nombre_archivo(ui: &mut Ui, a: &Archivo, ancho: f32) {
    let color = paleta(ui).texto;
    texto_recortado_con_ayuda(ui, &a.nombre, &a.ruta.display().to_string(), FontId::proportional(16.0), color, ancho);
}

fn detalle_archivo(a: &Archivo) -> String {
    let tamano = tamano_legible(a.tamano);
    a.formato.map_or_else(|| tamano.clone(), |f| format!("{} · {tamano}", f.nombre))
}

fn fila(ui: &mut Ui, a: &Archivo, acciones: &mut Vec<Accion>) {
    let p = paleta(ui);
    ui.horizontal(|ui| {
        let ancho = ui.available_width() - ALTO_CONTROL - ui.spacing().item_spacing.x;
        ui.vertical(|ui| {
            ui.set_width(ancho);
            ui.spacing_mut().item_spacing.y = 1.0;
            nombre_archivo(ui, a, ancho);
            ui.label(RichText::new(detalle_archivo(a)).small().color(p.texto_suave));
            if let Some(problema) = &a.problema {
                linea_con_icono(ui, Icono::Mal, p.mal, problema, true);
            }
            if let Some(nota) = &a.nota {
                linea_con_icono(ui, Icono::Ojo, p.ojo, nota, true);
            }
        });
        if boton_icono(ui, Icono::Cruz, &format!("Quitar {}", a.nombre)).clicked() {
            acciones.push(Accion::Quitar(a.id));
        }
    });
}

fn con_problema(ui: &mut Ui, estado: &Estado, acciones: &mut Vec<Accion>) {
    let malos = estado.con_problema();
    if malos.is_empty() {
        return;
    }
    tarjeta(ui, |ui| {
        ui.label(RichText::new("No se pueden convertir").heading());
        for a in malos {
            raya(ui);
            fila(ui, a, acciones);
        }
    });
}

pub(super) fn resultados(ui: &mut Ui, estado: &Estado, acciones: &mut Vec<Accion>) {
    tarjeta(ui, |ui| {
        for (i, a) in estado.resultados().enumerate() {
            if i > 0 {
                raya(ui);
            }
            resultado(ui, a, acciones);
        }
    });
    let malos = estado.con_problema();
    if !malos.is_empty() {
        let p = paleta(ui);
        tarjeta(ui, |ui| {
            ui.label(RichText::new("No se incluyeron").heading());
            for a in malos {
                raya(ui);
                let ancho = ui.available_width();
                nombre_archivo(ui, a, ancho);
                linea_con_icono(ui, Icono::Mal, p.mal, a.problema.as_deref().unwrap_or_default(), true);
            }
        });
    }
}

fn resultado(ui: &mut Ui, a: &Archivo, acciones: &mut Vec<Accion>) {
    let p = paleta(ui);
    ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            ui.add_space(3.0);
            match &a.situacion {
                Situacion::EnEspera => icono(ui, Icono::Reloj, 20.0, p.texto_suave),
                // Sin porcentaje, algo tiene que moverse para que no parezca trabado.
                Situacion::Convirtiendo(None) => drop(ui.add(egui::Spinner::new().size(20.0).color(p.acento))),
                Situacion::Convirtiendo(Some(_)) => icono(ui, Icono::Reloj, 20.0, p.acento),
                Situacion::Listo(_) => icono(ui, Icono::Bien, 20.0, p.bien),
                Situacion::Fallo { .. } => icono(ui, Icono::Mal, 20.0, p.mal),
                Situacion::Cancelado => icono(ui, Icono::Cruz, 20.0, p.texto_suave),
            }
        });
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            let ancho = ui.available_width();
            nombre_archivo(ui, a, ancho);
            let destino = a.destino.map(|d| d.nombre).unwrap_or_default();
            let estado = |ui: &mut Ui, texto: String, color| {
                ui.add(egui::Label::new(RichText::new(texto).small().color(color)).wrap());
            };
            match &a.situacion {
                Situacion::EnEspera => estado(ui, format!("En espera · a {destino}"), p.texto_suave),
                Situacion::Convirtiendo(None) => estado(ui, format!("Convirtiendo a {destino}…"), p.texto),
                Situacion::Convirtiendo(Some(v)) => {
                    estado(ui, format!("Convirtiendo a {destino}: {:.0} %", v * 100.0), p.texto);
                    let (r, _) = ui.allocate_exact_size(vec2(ancho.min(320.0), 6.0), Sense::hover());
                    ui.painter().rect_filled(r, 3.0, p.control_activo);
                    let mut lleno = r;
                    lleno.set_width(r.width() * v);
                    ui.painter().rect_filled(lleno, 3.0, p.acento);
                }
                Situacion::Listo(res) => {
                    let texto = if res.archivos > 1 {
                        format!("Listo · {} archivos {destino} en una carpeta", res.archivos)
                    } else {
                        let nombre = res.ruta.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                        format!("Listo · {nombre}")
                    };
                    estado(ui, texto, p.bien);
                    ui.horizontal_wrapped(|ui| {
                        let abrir = boton(ui, "Abrir");
                        abrir.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("Abrir el resultado de {}", a.nombre)));
                        if abrir.on_hover_text(res.ruta.display().to_string()).clicked() {
                            acciones.push(Accion::Abrir(res.ruta.clone()));
                        }
                        let ver = boton(ui, "Mostrar en la carpeta");
                        ver.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("Mostrar en la carpeta el resultado de {}", a.nombre)));
                        if ver.clicked() {
                            acciones.push(Accion::Mostrar(res.ruta.clone()));
                        }
                    });
                }
                Situacion::Fallo { mensaje, detalle } => {
                    estado(ui, format!("No se pudo. {mensaje}"), p.mal);
                    if let Some(d) = detalle {
                        egui::CollapsingHeader::new(RichText::new("Ver detalle técnico").small()).id_salt(("detalle", a.id)).show(ui, |ui| {
                            ui.add(egui::Label::new(RichText::new(d).monospace().color(p.texto_suave)).wrap().selectable(true));
                        });
                    }
                }
                Situacion::Cancelado => estado(ui, "Cancelado. No se creó ningún archivo.".to_owned(), p.texto_suave),
            }
        });
    });
}

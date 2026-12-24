//! Las opciones para crear un bordado o un corte, y la ventanita de la vista previa.
use super::{Accion, Local, dialogos::marco, piezas::*};
use crate::{
    bordado::{Ajuste, Cambio, Imagen, TELA, Vista, formato_de_vista},
    estado::{Estado, Grupo},
    iconos::Icono,
    tema::{ALTO_CONTROL, fuerte, paleta},
};
use eframe::egui::{
    self, Color32, FontId, Id, Key, Rect, RichText, Role, Sense, Stroke, TextureOptions, Ui, WidgetInfo, pos2, vec2,
};
use nucleo::{OpcionesBordado, formato::es_de_corte};

/// Las mismas opciones sirven para bordar y para cortar vinil, pero se nombran distinto.
struct Textos {
    ancho: &'static str,
    colores: &'static str,
    ayuda_colores: &'static str,
    fondo: &'static str,
    ayuda_fondo: &'static str,
}

const BORDAR: Textos = Textos {
    ancho: "Ancho del bordado",
    colores: "Colores de hilo",
    ayuda_colores: "Como máximo. Si el dibujo tiene menos, se usan menos.",
    fondo: "No bordar el fondo",
    ayuda_fondo: "Deja sin puntadas el color liso que rodea al dibujo.",
};

const CORTAR: Textos = Textos {
    ancho: "Ancho del corte",
    colores: "Colores de vinil",
    ayuda_colores: "Como máximo. Cada color se corta por separado.",
    fondo: "No cortar el fondo",
    ayuda_fondo: "Deja sin contorno el color liso que rodea al dibujo.",
};

pub(super) fn opciones(ui: &mut Ui, g: &Grupo<'_>, ajuste: &Ajuste, desactualizada: bool, acciones: &mut Vec<Accion>) {
    let p = paleta(ui);
    let origen = g.formato.id;
    let t = if g.elegida.is_some_and(|o| es_de_corte(o.formato)) { &CORTAR } else { &BORDAR };
    // El nombre del grupo distingue estos controles de los de otro grupo en un lector de pantalla.
    let para = format!(", para {}", g.con_articulo());
    let marco = egui::Frame::new().fill(p.fondo).corner_radius(8.0).inner_margin(egui::Margin::symmetric(12, 8));
    marco.show(ui, |ui| {
        ui.set_width(ui.available_width());
        let mut pedir = |c: Cambio| acciones.push(Accion::Bordado(origen, c));
        let limites = OpcionesBordado::ANCHO_MM;
        let mm = ajuste.opciones.ancho_mm;
        ui.horizontal_wrapped(|ui| {
            rotulo(ui, t.ancho);
            // Juntos, para que al partirse la línea no se separen los botones del número.
            ui.allocate_ui_with_layout(vec2(178.0, ALTO_CONTROL), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if paso(ui, "−", &format!("Menos ancho{para}"), !ajuste.ancho_valido() || mm > *limites.start()) {
                    pedir(Cambio::PasoDeAncho(-1));
                }
                let mut texto = ajuste.texto_ancho.clone();
                let campo = ui.add(
                    egui::TextEdit::singleline(&mut texto)
                        .desired_width(52.0)
                        .min_size(vec2(0.0, ALTO_CONTROL))
                        .align(egui::Align2::CENTER_CENTER),
                );
                let nombre = format!("{} en centímetros{para}", t.ancho);
                campo.widget_info(|| {
                    let mut info = WidgetInfo::text_edit(true, &ajuste.texto_ancho, &texto, "");
                    info.label = Some(nombre.clone());
                    info
                });
                if campo.changed() {
                    pedir(Cambio::Escribir(texto));
                }
                if campo.lost_focus() {
                    pedir(Cambio::TerminarDeEscribir);
                }
                ui.label("cm");
                if paso(ui, "+", &format!("Más ancho{para}"), !ajuste.ancho_valido() || mm < *limites.end()) {
                    pedir(Cambio::PasoDeAncho(1));
                }
            });
            ayuda(ui, "El alto se ajusta solo.");
        });
        if !ajuste.ancho_valido() {
            linea_con_icono(ui, Icono::Mal, p.mal, "Escribe un número entre 1 y 40. Por ejemplo: 7,5", true);
        }
        let limites = OpcionesBordado::COLORES;
        let colores = ajuste.opciones.colores;
        ui.horizontal_wrapped(|ui| {
            rotulo(ui, t.colores);
            ui.allocate_ui_with_layout(vec2(178.0, ALTO_CONTROL), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if paso(ui, "−", &format!("Menos colores{para}"), colores > *limites.start()) {
                    pedir(Cambio::PasoDeColores(-1));
                }
                // Tan ancho como el campo de arriba con su "cm", para que los botones queden alineados.
                let (r, resp) = ui.allocate_exact_size(vec2(76.0, ALTO_CONTROL), Sense::hover());
                ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, colores, fuerte(17.0), p.texto);
                resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, format!("{}{para}: {colores}", t.colores)));
                if paso(ui, "+", &format!("Más colores{para}"), colores < *limites.end()) {
                    pedir(Cambio::PasoDeColores(1));
                }
            });
            ayuda(ui, t.ayuda_colores);
        });
        ui.horizontal_wrapped(|ui| {
            let mut quitar = ajuste.opciones.quitar_fondo;
            let casilla = ui
                .scope(|ui| {
                    // El relleno de los controles se usa para las barras de desplazamiento; la casilla va en blanco.
                    let w = &mut ui.visuals_mut().widgets;
                    w.inactive.bg_fill = p.superficie;
                    w.hovered.bg_fill = p.superficie;
                    w.active.bg_fill = p.superficie;
                    ui.spacing_mut().icon_width = 24.0;
                    ui.spacing_mut().icon_width_inner = 12.0;
                    ui.checkbox(&mut quitar, t.fondo)
                })
                .inner;
            casilla.widget_info(|| {
                WidgetInfo::selected(Role::CheckBox, true, ajuste.opciones.quitar_fondo, format!("{}{para}", t.fondo))
            });
            if casilla.changed() {
                acciones.push(Accion::Bordado(origen, Cambio::Fondo(quitar)));
            }
            ayuda(ui, t.ayuda_fondo);
        });
        ui.horizontal_wrapped(|ui| {
            let ver = ui.add_enabled(ajuste.ancho_valido(), egui::Button::new("Ver cómo quedará").min_size(vec2(0.0, ALTO_CONTROL)));
            ver.widget_info(|| WidgetInfo::labeled(Role::Button, ajuste.ancho_valido(), format!("Ver cómo quedará{para}")));
            if ver.clicked() {
                acciones.push(Accion::VerPrevia(origen, 0));
            }
            if desactualizada {
                ayuda(ui, "Cambiaste las opciones. La vista que viste ya no vale.");
            }
        });
    });
}

fn rotulo(ui: &mut Ui, texto: &str) {
    let (r, resp) = ui.allocate_exact_size(vec2(150.0, ALTO_CONTROL), Sense::hover());
    let color = paleta(ui).texto;
    ui.painter().text(r.left_center(), egui::Align2::LEFT_CENTER, texto, FontId::proportional(16.0), color);
    resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, texto));
}

/// Texto de ayuda junto a un control; si no cabe con holgura, pasa entero a la línea de abajo.
fn ayuda(ui: &mut Ui, texto: &str) {
    let color = paleta(ui).texto_suave;
    let medir = ui.painter().layout_no_wrap(texto.to_owned(), FontId::proportional(15.0), color).size().x;
    let libre = ui.available_size_before_wrap().x;
    if medir > libre {
        ui.end_row();
    }
    ui.add(egui::Label::new(RichText::new(texto).small().color(color)).wrap());
}

/// Botón cuadrado de − o +, con un nombre entendible para los lectores de pantalla.
fn paso(ui: &mut Ui, signo: &str, nombre: &str, activo: bool) -> bool {
    let boton = egui::Button::new(RichText::new(signo).size(20.0)).min_size(vec2(ALTO_CONTROL, ALTO_CONTROL));
    let r = ui.add_enabled(activo, boton);
    r.widget_info(|| WidgetInfo::labeled(Role::Button, activo, nombre));
    r.on_hover_text(nombre.split(',').next().unwrap_or(nombre)).clicked()
}

pub(super) fn previa(ui: &mut Ui, estado: &Estado, local: &mut Local, acciones: &mut Vec<Accion>) {
    let Some(previa) = estado.previa().filter(|p| p.abierta) else { return };
    let grupos = estado.grupos();
    let Some(g) = grupos.iter().find(|g| g.formato.id == previa.origen) else { return };
    let Some(indice) = g.archivos.iter().position(|a| a.id == previa.archivo) else { return };
    let p = paleta(ui);
    let pantalla = ui.ctx().content_rect();
    let total = g.archivos.len();
    let corte = es_de_corte(previa.a);
    let mut cerrar = false;
    let modal = egui::Modal::new(Id::unique("previa")).frame(marco(ui)).show(ui.ctx(), |ui| {
        ui.set_width((pantalla.width() - 72.0).min(560.0));
        let titulo = match previa.vista {
            Vista::Calculando(_) => "Preparando la vista previa",
            Vista::Lista(_) if corte => "Así quedará el corte",
            Vista::Lista(_) => "Así quedará bordado",
            Vista::Fallo(_) => "No se pudo mostrar",
        };
        ui.add(egui::Label::new(RichText::new(titulo).heading()).wrap());
        let nombre = &g.archivos[indice].nombre;
        if total > 1 {
            ui.horizontal(|ui| {
                let anterior = ui.add_enabled(indice > 0, egui::Button::new("Anterior"));
                if anterior.clicked() {
                    acciones.push(Accion::VerPrevia(previa.origen, indice - 1));
                }
                ui.label(format!("Archivo {} de {total}", indice + 1));
                let siguiente = ui.add_enabled(indice + 1 < total, egui::Button::new("Siguiente"));
                if siguiente.clicked() {
                    acciones.push(Accion::VerPrevia(previa.origen, indice + 1));
                }
            });
        }
        let ancho = ui.available_width();
        texto_recortado(ui, nombre, FontId::proportional(15.0), p.texto_suave, ancho);

        // Calculando y con la imagen mide lo mismo, para que los botones no salten al terminar.
        let alto = (pantalla.height() - if total > 1 { 250.0 } else { 200.0 }).clamp(60.0, 400.0);
        match &previa.vista {
            Vista::Calculando(avance) => {
                let (hueco, _) = ui.allocate_exact_size(vec2(ancho, alto), Sense::hover());
                esperando(ui, hueco, *avance, if corte { "los contornos" } else { "las puntadas" });
            }
            Vista::Lista(imagen) => {
                let (hueco, respuesta) = ui.allocate_exact_size(vec2(ancho, alto), Sense::hover());
                dibujar(ui, hueco, previa.num, imagen, local);
                respuesta.widget_info(|| {
                    let que = if corte { "el corte de" } else { "bordado" };
                    WidgetInfo::labeled(Role::Image, true, format!("Dibujo de cómo quedará {que} {nombre}"))
                });
            }
            Vista::Fallo(mensaje) => {
                ui.add_space(8.0);
                egui::ScrollArea::vertical().max_height(alto).show(ui, |ui| {
                    linea_con_icono(ui, Icono::Mal, p.mal, mensaje, false);
                });
                ui.add_space(8.0);
            }
        }
        ui.horizontal_wrapped(|ui| {
            let salir = if matches!(previa.vista, Vista::Calculando(_)) { "Cancelar" } else { "Cerrar" };
            if boton(ui, salir).clicked() {
                cerrar = true;
            }
            if let Vista::Lista(imagen) = &previa.vista {
                ui.label(RichText::new(imagen.medida(previa.opciones.ancho_mm)).font(fuerte(18.0)));
                if formato_de_vista(previa.a) != previa.a {
                    let texto = if corte {
                        "Se ven los colores del dibujo. El vinil lo eliges al cortar."
                    } else {
                        "Los colores son los del dibujo. Los hilos se eligen en la máquina."
                    };
                    ayuda(ui, texto);
                }
            }
        });
    });
    // Escape o un clic fuera. Las flechas del teclado pasan de un archivo a otro.
    if !cerrar && total > 1 {
        let (izquierda, derecha) = ui.input(|i| (i.key_pressed(Key::ArrowLeft), i.key_pressed(Key::ArrowRight)));
        if izquierda && indice > 0 {
            acciones.push(Accion::VerPrevia(previa.origen, indice - 1));
        } else if derecha && indice + 1 < total {
            acciones.push(Accion::VerPrevia(previa.origen, indice + 1));
        }
    }
    if cerrar || modal.should_close() {
        acciones.push(Accion::CerrarPrevia);
    }
}

fn esperando(ui: &mut Ui, hueco: Rect, avance: Option<f32>, que: &str) {
    let p = paleta(ui);
    ui.painter().rect_filled(hueco, 10.0, p.fondo);
    let texto = match avance {
        Some(v) => format!("Creando {que}: {:.0} %", v * 100.0),
        None => format!("Creando {que}…"),
    };
    // En una capa aparte para no mover lo que viene debajo.
    let medio = Rect::from_center_size(hueco.center(), vec2(hueco.width(), 58.0));
    let mut dentro = ui.new_child(egui::UiBuilder::new().max_rect(medio).layout(egui::Layout::top_down(egui::Align::Center)));
    dentro.add(egui::Spinner::new().size(28.0).color(p.acento));
    dentro.label(texto);
}

/// La imagen bordada o sus contornos sobre una tela clara, sin deformarla.
fn dibujar(ui: &mut Ui, hueco: Rect, num: u64, imagen: &Imagen, local: &mut Local) {
    let pintor = ui.painter_at(hueco);
    let tela = Color32::from_rgb(TELA[0], TELA[1], TELA[2]);
    pintor.rect_filled(hueco, 10.0, tela);
    // Trama muy suave, para que se lea como tela.
    let hilo = Stroke::new(1.0, Color32::from_black_alpha(9));
    let mut x = hueco.left() + 3.0;
    while x < hueco.right() {
        pintor.line_segment([pos2(x, hueco.top()), pos2(x, hueco.bottom())], hilo);
        x += 4.0;
    }
    let mut y = hueco.top() + 3.0;
    while y < hueco.bottom() {
        pintor.line_segment([pos2(hueco.left(), y), pos2(hueco.right(), y)], hilo);
        y += 4.0;
    }
    if local.textura.as_ref().is_none_or(|t| t.0 != num) {
        let color = egui::ColorImage::from_rgba_premultiplied([imagen.ancho, imagen.alto], &imagen.rgba);
        local.textura = Some((num, ui.ctx().load_texture("vista previa", color, TextureOptions::LINEAR)));
    }
    let Some((_, textura)) = &local.textura else { return };
    let medida = vec2(imagen.ancho as f32, imagen.alto as f32);
    let libre = hueco.shrink(8.0).size();
    let escala = (libre.x / medida.x).min(libre.y / medida.y);
    let sitio = Rect::from_center_size(hueco.center(), medida * escala);
    pintor.image(textura.id(), sitio, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
}

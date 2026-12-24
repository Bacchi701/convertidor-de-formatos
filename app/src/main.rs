#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod bordado;
mod estado;
mod iconos;
#[cfg(test)]
mod pruebas;
mod sistema;
mod tema;
mod trabajador;
mod vista;

use app::Aplicacion;
use eframe::egui;
use nucleo::Conversor;
use std::{path::Path, sync::Arc};
use vista::Accion;

struct Ventana(Aplicacion);

impl eframe::App for Ventana {
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.0.logica(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        for accion in self.0.ui(ui) {
            let app = &mut self.0;
            match accion {
                Accion::ElegirArchivos => {
                    let rutas = rfd::FileDialog::new().set_title("Elegir archivos").set_parent(&*frame).pick_files();
                    app.agregar(rutas.unwrap_or_default());
                }
                Accion::ElegirCarpeta => {
                    let carpeta = rfd::FileDialog::new().set_title("Elegir dónde guardar").set_parent(&*frame).pick_folder();
                    if carpeta.is_some() {
                        app.estado.carpeta = carpeta;
                    }
                }
                Accion::Abrir(r) => abrir(app, &r, sistema::abrir),
                Accion::Mostrar(r) => abrir(app, &r, sistema::mostrar),
                _ => {}
            }
            ui.ctx().request_repaint();
        }
    }

    fn on_exit(&mut self) {
        self.0.trabajador.cancelar();
        self.0.trabajador.cancelar_previa();
    }
}

fn abrir(app: &mut Aplicacion, ruta: &Path, como: fn(&Path) -> std::io::Result<()>) {
    app.estado.notas.clear();
    if !ruta.exists() {
        app.estado.anotar("Ya no encuentro ese archivo. Quizá se movió o se borró.");
    } else if como(ruta).is_err() {
        app.estado.anotar("Windows no pudo abrirlo. Búscalo desde el Explorador de archivos.");
    }
}

fn main() -> eframe::Result {
    let opciones = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Convertidor de archivos")
            .with_inner_size([900.0, 700.0])
            .with_min_inner_size([720.0, 560.0])
            .with_icon(iconos::de_la_ventana()),
        ..Default::default()
    };
    eframe::run_native(
        "convertidor",
        opciones,
        Box::new(|cc| {
            tema::instalar(&cc.egui_ctx);
            let ctx = cc.egui_ctx.clone();
            let motores = sistema::carpeta_motores(&std::env::current_exe().unwrap_or_default());
            let app = Aplicacion::nueva(Conversor::default(), motores, Arc::new(move || ctx.request_repaint()));
            Ok(Box::new(Ventana(app)))
        }),
    )
}

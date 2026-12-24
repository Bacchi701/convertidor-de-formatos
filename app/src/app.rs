//! Une el estado, el trabajador y la pantalla.
use crate::{
    estado::Estado,
    trabajador::{Evento, Repintar, Trabajador},
    vista::{self, Accion, Local},
};
use eframe::egui::{self, Key, KeyboardShortcut, Modifiers, ViewportCommand};
use nucleo::Conversor;
use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

/// Cuánto se espera a que los motores paren antes de cerrar de todos modos.
const PLAZO_SALIDA: Duration = Duration::from_secs(5);

pub struct Aplicacion {
    pub estado: Estado,
    pub local: Local,
    pub trabajador: Trabajador,
    limite_salida: Option<Instant>,
    /// Vistas previas pedidas que el trabajador aún no terminó, incluidas las canceladas.
    previas_en_curso: usize,
}

impl Aplicacion {
    pub fn nueva(conversor: Conversor, motores: PathBuf, repintar: Repintar) -> Self {
        Self {
            estado: Estado::default(),
            local: Local::default(),
            trabajador: Trabajador::nuevo(Arc::new(conversor), motores, repintar),
            limite_salida: None,
            previas_en_curso: 0,
        }
    }

    pub fn agregar(&mut self, rutas: Vec<PathBuf>) {
        if !rutas.is_empty() && self.estado.empezar_revision() {
            self.trabajador.revisar(rutas);
        }
    }

    fn procesar_eventos(&mut self) {
        for e in self.trabajador.eventos().collect::<Vec<_>>() {
            match e {
                Evento::Archivo(d) => self.estado.agregar(d),
                Evento::Revisado(notas) => self.estado.terminar_revision(notas),
                Evento::Progreso(id, v) => self.estado.progreso(id, v),
                Evento::Termino(id, s) => self.estado.terminar(id, s),
                Evento::FinTanda => {
                    self.estado.fin_tanda();
                    self.local.confirmar_salida = self.local.saliendo;
                }
                Evento::PreviaProgreso(num, v) => self.estado.previa_progreso(num, v),
                Evento::Previa(num, resultado) => {
                    self.previas_en_curso = self.previas_en_curso.saturating_sub(1);
                    self.estado.previa_terminada(num, resultado);
                }
            }
        }
    }

    /// Se llama siempre, también con la ventana minimizada.
    pub fn logica(&mut self, ctx: &egui::Context) {
        self.procesar_eventos();
        let vencido = self.limite_salida.is_some_and(|l| Instant::now() >= l);
        if ctx.input(|i| i.viewport().close_requested()) && self.estado.convirtiendo() && !vencido {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.local.confirmar_salida = true;
        } else if ctx.input(|i| i.viewport().close_requested()) && self.previas_en_curso > 0 && !vencido {
            // Se espera a que el motor pare para no dejar temporales ni programas abiertos.
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.cerrar_previa();
            self.trabajador.cancelar_previa();
            self.limite_salida.get_or_insert_with(|| Instant::now() + PLAZO_SALIDA);
        }
        if self.limite_salida.is_some() {
            let ocupado = self.estado.convirtiendo() || self.previas_en_curso > 0;
            if !ocupado || vencido {
                ctx.send_viewport_cmd(ViewportCommand::Close);
            } else {
                ctx.request_repaint_after(Duration::from_millis(100));
            }
        }
    }

    #[cfg(test)]
    pub fn ocupada(&self) -> bool {
        self.estado.convirtiendo() || self.previas_en_curso > 0
    }

    fn cerrar_previa(&mut self) {
        if self.estado.cerrar_previa() {
            self.trabajador.cancelar_previa();
        }
    }

    /// Dibuja la pantalla y devuelve lo que necesita a Windows (diálogos y abrir archivos).
    pub fn ui(&mut self, ui: &mut egui::Ui) -> Vec<Accion> {
        let ctx = ui.ctx().clone();
        let (soltados, encima) = ctx.input(|i| {
            let soltados: Vec<PathBuf> = i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect();
            (soltados, !i.raw.hovered_files.is_empty())
        });
        if !soltados.is_empty() {
            self.local.selector = None;
            self.cerrar_previa();
            self.agregar(soltados);
        }
        let mut externas = Vec::new();
        let sin_dialogos = self.local.selector.is_none() && !self.local.confirmar_salida && !self.estado.previa_abierta();
        let abrir = KeyboardShortcut::new(Modifiers::COMMAND, Key::O);
        if ctx.input_mut(|i| i.consume_shortcut(&abrir)) && sin_dialogos && !self.estado.convirtiendo() {
            externas.push(Accion::ElegirArchivos);
        }
        for accion in vista::mostrar(ui, &self.estado, &mut self.local, encima) {
            match accion {
                Accion::Quitar(id) => self.estado.quitar(id),
                Accion::Elegir(de, a) => self.estado.elegir(de, a),
                Accion::Bordado(de, cambio) => self.estado.ajustar_bordado(de, cambio),
                Accion::VerPrevia(de, indice) => {
                    if let Some(pedido) = self.estado.pedir_previa(de, indice) {
                        self.previas_en_curso += 1;
                        self.trabajador.previsualizar(pedido);
                    }
                }
                Accion::CerrarPrevia => self.cerrar_previa(),
                Accion::CarpetaOriginal => self.estado.carpeta = None,
                Accion::Convertir => {
                    let tareas = self.estado.iniciar();
                    if !tareas.is_empty() {
                        self.trabajador.convertir(tareas);
                    }
                }
                Accion::Reintentar => {
                    let tareas = self.estado.reintentar();
                    if !tareas.is_empty() {
                        self.trabajador.convertir(tareas);
                    }
                }
                Accion::Cancelar => {
                    self.estado.pedir_cancelacion();
                    self.trabajador.cancelar();
                }
                Accion::Nuevo => self.estado.nuevo(),
                Accion::SeguirConvirtiendo => self.local.confirmar_salida = false,
                Accion::DetenerYSalir => {
                    self.local.saliendo = true;
                    self.limite_salida = Some(Instant::now() + PLAZO_SALIDA);
                    self.estado.pedir_cancelacion();
                    self.trabajador.cancelar();
                    self.trabajador.cancelar_previa();
                    ctx.request_repaint();
                }
                externa => externas.push(externa),
            }
        }
        externas
    }
}

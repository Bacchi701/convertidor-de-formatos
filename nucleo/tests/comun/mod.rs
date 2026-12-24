//! Ayudas compartidas por las pruebas con los motores reales.
#![allow(dead_code)]
use nucleo::{Contexto, Conversor, Resultado, por_id};
use std::{path::{Path, PathBuf}, process::Command, sync::{Arc, atomic::AtomicBool}};

pub fn motores() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../motores").canonicalize()
        .map(|p| PathBuf::from(p.to_string_lossy().trim_start_matches(r"\\?\")))
        .expect("falta la carpeta motores/")
}

pub fn ctx() -> Contexto {
    Contexto { bordado: Default::default(), motores: motores(), cancelar: Arc::new(AtomicBool::new(false)), progreso: Box::new(|_| {}) }
}

/// Convierte con los motores reales o falla mostrando el detalle técnico.
pub fn convertir(origen: &Path, a: &str, carpeta: &Path) -> Resultado {
    let c = Conversor::default();
    c.convertir(origen, por_id(a).unwrap(), carpeta, &ctx())
        .unwrap_or_else(|e| panic!("{} -> {a}: {e}\n{}", origen.display(), e.detalle().unwrap_or_default()))
}

/// Ejecuta un motor directamente para fabricar archivos de prueba. Devuelve stdout.
pub fn motor(programa: &str, args: &[&str]) -> String {
    let s = Command::new(motores().join(programa)).args(args).output().unwrap();
    assert!(s.status.success(), "{programa} {args:?}\n{}", String::from_utf8_lossy(&s.stderr));
    String::from_utf8_lossy(&s.stdout).into_owned()
}

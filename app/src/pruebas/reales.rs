//! La ventana con los motores de verdad, de punta a punta.
use super::*;
use crate::{estado::Fase, sistema::carpeta_motores};
use nucleo::detectar;
use std::process::Command;

fn motores() -> PathBuf {
    carpeta_motores(&std::env::current_exe().unwrap())
}

fn motor(programa: &str, args: &[&str]) {
    let s = Command::new(motores().join(programa)).args(args).output().unwrap();
    assert!(s.status.success(), "{}", String::from_utf8_lossy(&s.stderr));
}

fn esperar_fin(h: &mut Harness<'_, Mundo>, segundos: u64) {
    let limite = Instant::now() + Duration::from_secs(segundos);
    while h.state().app.estado.fase() != Fase::Terminado {
        assert!(Instant::now() < limite, "no terminó a tiempo");
        h.step();
        thread::sleep(Duration::from_millis(20));
    }
    h.run_steps(2);
}

#[test]
fn convierte_archivos_de_verdad_desde_la_ventana() {
    let c = Carpeta::nueva();
    // Nombres con lo que suele confundir a los programas.
    let dir = c.ruta().join("mis fotos [1] 100% año, nuevo");
    fs::create_dir(&dir).unwrap();
    let r = |n: &str| dir.join(n);
    let s = |p: &Path| p.to_str().unwrap().to_owned();
    motor("imagemagick/magick.exe", &["-size", "300x200", "plasma:red-blue", &format!("png:{}", s(&c.ruta().join("f.png")))]);
    fs::rename(c.ruta().join("f.png"), r("foto.png")).unwrap();
    motor("ffmpeg/bin/ffmpeg.exe", &["-v", "error", "-f", "lavfi", "-i", "sine=d=1", &s(&r("canción.wav"))]);
    motor("ffmpeg/bin/ffmpeg.exe", &["-v", "error", "-f", "lavfi", "-i", "testsrc=d=1:s=160x120", "-f", "lavfi", "-i", "sine=d=1", &s(&r("clip.mkv"))]);
    fs::write(r("lista.csv"), "código;nombre\r\n00123;Ñandú\r\n").unwrap();
    fs::write(r("notas.md"), "# Título\n\nUna **piñata**.\n").unwrap();
    fs::write(r("rota.png"), &fs::read(r("foto.png")).unwrap()[..5000]).unwrap();
    let originales: Vec<_> = fs::read_dir(&dir).unwrap().map(|e| e.unwrap().path()).map(|p| (fs::read(&p).unwrap(), p)).collect();

    let mut h = pantalla_con([900.0, 700.0], Aplicacion::nueva(Conversor::default(), motores(), Arc::new(|| {})));
    h.state_mut().app.agregar(vec![dir.clone()]);
    esperar(&mut h, |h| !h.state().app.estado.revisando());
    for (de, a) in [("png", "jpg"), ("wav", "mp3"), ("mkv", "mp4"), ("csv", "xlsx"), ("md", "pdf")] {
        h.state_mut().app.estado.elegir(de, a);
    }
    h.run_steps(2);
    pulsar(&mut h, "Convertir 6 archivos");
    esperar_fin(&mut h, 90);

    h.get_by_label("Listo: 5 archivos convertidos. 1 no se pudo.");
    for n in ["foto.jpg", "canción.mp3", "clip.mp4", "lista.xlsx", "notas.pdf"] {
        assert_eq!(detectar(&r(n)).unwrap().id, n.rsplit('.').next().unwrap());
    }
    for (bytes, p) in &originales {
        assert!(fs::read(p).unwrap() == *bytes, "cambió {}", p.display());
    }
    assert_eq!(fs::read_dir(&dir).unwrap().count(), originales.len() + 5, "quedaron restos");
}

#[test]
fn cancelar_un_video_real_no_deja_restos() {
    let c = Carpeta::nueva();
    let v = c.ruta().join("largo.mp4");
    motor("ffmpeg/bin/ffmpeg.exe", &["-v", "error", "-f", "lavfi", "-i", "testsrc2=d=40:s=1280x720", "-preset", "ultrafast", v.to_str().unwrap()]);
    let mut h = pantalla_con([900.0, 700.0], Aplicacion::nueva(Conversor::default(), motores(), Arc::new(|| {})));
    h.state_mut().app.agregar(vec![v]);
    esperar(&mut h, |h| !h.state().app.estado.revisando());
    h.state_mut().app.estado.elegir("mp4", "wmv");
    h.run_steps(2);
    pulsar(&mut h, "Convertir 1 archivo");
    esperar(&mut h, |h| h.query_by_label_contains("%").is_some());
    let t = Instant::now();
    h.get_by_label("Cancelar").click();
    esperar_fin(&mut h, 10);
    assert!(t.elapsed() < Duration::from_secs(4));
    assert_eq!(h.state().app.estado.cancelados(), 1);
    assert_eq!(fs::read_dir(c.ruta()).unwrap().count(), 1);
}

#[test]
fn un_logo_se_previsualiza_y_se_convierte_en_bordado() {
    let c = Carpeta::nueva();
    let logo = c.ruta().join("logo.png");
    motor("imagemagick/magick.exe", &[
        "-size", "800x400", "xc:white", "-fill", "#d02030", "-draw", "circle 200,200 200,40",
        "-fill", "#1040b0", "-draw", "rectangle 440,60 760,340", logo.to_str().unwrap(),
    ]);
    let mut h = pantalla_con([900.0, 700.0], Aplicacion::nueva(Conversor::default(), motores(), Arc::new(|| {})));
    h.state_mut().app.agregar(vec![logo]);
    esperar(&mut h, |h| !h.state().app.estado.revisando());
    h.state_mut().app.estado.elegir("png", "pes");
    h.run_steps(2);

    pulsar(&mut h, "Ver cómo quedará, para la imagen PNG");
    let limite = Instant::now() + Duration::from_secs(60);
    while !h.state().app.estado.previa().is_some_and(|p| matches!(p.vista, Vista::Lista(_))) {
        assert!(Instant::now() < limite && h.query_by_label_contains("No se pudo").is_none(), "no hubo vista previa");
        h.step();
        thread::sleep(Duration::from_millis(20));
    }
    h.run_steps(2);
    // El dibujo mide 720 × 320 píxeles sin el fondo.
    h.get_by_label_contains("10 × 4,");
    pulsar(&mut h, "Cerrar");
    pulsar(&mut h, "Convertir 1 archivo");
    esperar_fin(&mut h, 60);
    h.get_by_label("Listo: 1 archivo convertido.");
    assert_eq!(detectar(&c.ruta().join("logo.pes")).unwrap().id, "pes");
    assert_eq!(fs::read_dir(c.ruta()).unwrap().count(), 2);
}

#[test]
fn un_logo_sale_como_dibujo_para_imprenta_y_como_corte_de_vinil() {
    let c = Carpeta::nueva();
    let logo = c.ruta().join("logo.png");
    motor("imagemagick/magick.exe", &[
        "-size", "800x400", "xc:none", "-fill", "#d02030", "-draw", "circle 200,200 200,40",
        "-fill", "#1040b0", "-draw", "rectangle 440,60 760,340", logo.to_str().unwrap(),
    ]);
    let mut h = pantalla_con([900.0, 700.0], Aplicacion::nueva(Conversor::default(), motores(), Arc::new(|| {})));
    h.state_mut().app.agregar(vec![logo]);
    esperar(&mut h, |h| !h.state().app.estado.revisando());
    h.state_mut().app.estado.elegir("png", "plt");
    h.run_steps(2);
    pulsar(&mut h, "Ver cómo quedará, para la imagen PNG");
    let limite = Instant::now() + Duration::from_secs(60);
    while !h.state().app.estado.previa().is_some_and(|p| matches!(p.vista, Vista::Lista(_))) {
        assert!(Instant::now() < limite && h.query_by_label_contains("No se pudo").is_none(), "no hubo vista previa");
        h.step();
        thread::sleep(Duration::from_millis(20));
    }
    h.run_steps(2);
    h.get_by_label_contains("10 × 4,");
    pulsar(&mut h, "Cerrar");
    pulsar(&mut h, "Convertir 1 archivo");
    esperar_fin(&mut h, 60);
    h.get_by_label("Listo: 1 archivo convertido.");
    let plt = fs::read_to_string(c.ruta().join("logo.plt")).unwrap();
    assert!(plt.starts_with("IN;") && plt.contains("SP2;") && plt.contains("PD"));

    pulsar(&mut h, "Convertir más archivos");
    h.state_mut().app.agregar(vec![c.ruta().join("logo.png")]);
    esperar(&mut h, |h| !h.state().app.estado.revisando());
    h.state_mut().app.estado.elegir("png", "eps");
    h.run_steps(2);
    pulsar(&mut h, "Convertir 1 archivo");
    esperar_fin(&mut h, 60);
    h.get_by_label("Listo: 1 archivo convertido.");
    assert!(fs::read(c.ruta().join("logo.eps")).unwrap().starts_with(b"%!PS"));
}

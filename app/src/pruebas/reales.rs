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

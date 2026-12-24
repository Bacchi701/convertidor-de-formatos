//! Audio y video con FFmpeg real.
mod comun;

use nucleo::{Conversor, Error, detectar, por_id};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};

const FFMPEG: &str = "ffmpeg/bin/ffmpeg.exe";
const AUDIOS: [&str; 8] = ["mp3", "wav", "flac", "m4a", "ogg", "opus", "wma", "aiff"];
const VIDEOS: [&str; 7] = ["mp4", "mkv", "webm", "mov", "avi", "wmv", "mpg"];
const SONIDO: &str = "sine=frequency=440:duration=1:sample_rate=44100";
const IMAGEN: &str = "testsrc2=duration=1:size=160x120:rate=25";

fn ffmpeg(args: &str, salida: &Path) -> PathBuf {
    let mut v: Vec<&str> = vec!["-v", "error", "-y"];
    v.extend(args.split_whitespace());
    let s = salida.to_str().unwrap();
    v.push(s);
    comun::motor(FFMPEG, &v);
    salida.to_owned()
}

fn en_paralelo<T: Sync>(casos: &[T], f: impl Fn(&T) + Sync) {
    let siguiente = AtomicUsize::new(0);
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| {
                while let Some(c) = casos.get(siguiente.fetch_add(1, Ordering::Relaxed)) {
                    f(c);
                }
            });
        }
    });
}

fn probar(origen: &Path, a: &str, dir: &Path) -> PathBuf {
    let r = comun::convertir(origen, a, dir).ruta;
    assert_eq!(detectar(&r).unwrap().id, a, "{} -> {a}", origen.display());
    r
}

fn ffprobe(p: &Path, que: &str) -> String {
    comun::motor("ffmpeg/bin/ffprobe.exe", &["-v", "error", "-show_entries", que, "-of", "csv=p=0", p.to_str().unwrap()])
        .trim()
        .replace('\r', "")
}

/// Huella de una pista sin decodificar (`-c copy`) o ya decodificada.
fn md5(p: &Path, pista: &str, codec: &str) -> String {
    comun::motor(FFMPEG, &["-v", "error", "-i", p.to_str().unwrap(), "-map", pista, "-c", codec, "-f", "md5", "-"])
}

fn audio_de_muestra(dir: &Path, id: &str) -> PathBuf {
    ffmpeg(&format!("-f lavfi -i {SONIDO} -ac 2 -strict -2"), &dir.join(format!("son.{id}")))
}

fn video_de_muestra(dir: &Path, id: &str) -> PathBuf {
    let codecs = match id {
        "webm" => "-c:v libvpx -c:a libvorbis",
        "avi" => "-c:v mpeg4 -c:a libmp3lame",
        "wmv" => "-c:v wmv2 -c:a wmav2",
        "mpg" => "-c:v mpeg2video -c:a mp2 -f vob",
        "flv" => "-c:v flv1 -c:a libmp3lame",
        _ => "-c:v libx264 -c:a aac",
    };
    ffmpeg(&format!("-f lavfi -i {IMAGEN} -f lavfi -i {SONIDO} {codecs} -shortest"), &dir.join(format!("vid.{id}")))
}

#[test]
fn audio_a_audio_todas_las_parejas() {
    let d = tempfile::tempdir().unwrap();
    let muestras: Vec<PathBuf> = AUDIOS.iter().map(|id| audio_de_muestra(d.path(), id)).collect();
    let casos: Vec<_> = muestras
        .iter()
        .enumerate()
        .flat_map(|(i, o)| AUDIOS.iter().filter(move |a| **a != AUDIOS[i]).map(move |a| (o, i, *a)))
        .collect();
    en_paralelo(&casos, |(o, i, a)| {
        probar(o, a, &d.path().join(format!("{}-{a}", AUDIOS[*i])));
    });
}

#[test]
fn video_a_video_audio_y_gif_todas_las_parejas() {
    let d = tempfile::tempdir().unwrap();
    let origenes = ["mp4", "mkv", "webm", "mov", "avi", "wmv", "mpg", "flv"];
    let muestras: Vec<_> = origenes.iter().map(|id| (*id, video_de_muestra(d.path(), id))).collect();
    let casos: Vec<_> = muestras
        .iter()
        .flat_map(|(id, o)| {
            VIDEOS.iter().chain(&AUDIOS).chain(&["gif"]).filter(move |a| *a != id).map(move |a| (*id, o, *a))
        })
        .collect();
    en_paralelo(&casos, |(id, o, a)| {
        probar(o, a, &d.path().join(format!("{id}-{a}")));
    });
}

#[test]
fn gif_a_video_y_medidas_impares() {
    let d = tempfile::tempdir().unwrap();
    let gif = ffmpeg("-f lavfi -i testsrc=duration=1:size=161x121:rate=10", &d.path().join("anim.gif"));
    en_paralelo(&["mp4", "webm", "mkv", "mov"], |a| {
        let r = probar(&gif, a, &d.path().join(a));
        assert_eq!(ffprobe(&r, "stream=width,height"), "162,122");
    });
    let grande = ffmpeg("-f lavfi -i testsrc=duration=1:size=800x451:rate=30 -c:v ffv1", &d.path().join("g.mkv"));
    let r = probar(&grande, "gif", &d.path().join("gif"));
    assert!(ffprobe(&r, "stream=width").starts_with("640"));
    probar(&grande, "mp4", &d.path().join("par"));
}

#[test]
fn copia_sin_recodificar_cuando_el_destino_lo_admite() {
    let d = tempfile::tempdir().unwrap();
    let o = video_de_muestra(d.path(), "mp4");
    for a in ["mkv", "mov"] {
        let r = probar(&o, a, d.path());
        assert_eq!(md5(&o, "0:v", "copy"), md5(&r, "0:v", "copy"), "{a}");
        assert_eq!(md5(&o, "0:a", "copy"), md5(&r, "0:a", "copy"), "{a}");
    }
    let r = probar(&o, "m4a", d.path());
    assert_eq!(md5(&o, "0:a", "copy"), md5(&r, "0:a", "copy"));
    // VP8 y Vorbis: a MKV también pasan tal cual.
    let w = video_de_muestra(d.path(), "webm");
    let r = probar(&w, "mkv", &d.path().join("w"));
    assert_eq!(md5(&w, "0:v", "copy"), md5(&r, "0:v", "copy"));
}

#[test]
fn audio_de_24_bits_identico_muestra_a_muestra() {
    let d = tempfile::tempdir().unwrap();
    let o = ffmpeg(
        "-f lavfi -i anoisesrc=duration=1:sample_rate=96000 -sample_fmt s32 -bits_per_raw_sample 24",
        &d.path().join("h.flac"),
    );
    let huella = md5(&o, "0:a", "pcm_s32le");
    let wav = probar(&o, "wav", d.path());
    let aiff = probar(&wav, "aiff", d.path());
    let flac = probar(&aiff, "flac", &d.path().join("otra"));
    let video = ffmpeg(
        &format!("-f lavfi -i {IMAGEN} -i {} -c:v libx264 -c:a copy -shortest", o.display()),
        &d.path().join("v.mkv"),
    );
    let del_video = probar(&video, "wav", &d.path().join("v"));
    for r in [&wav, &aiff, &flac] {
        assert_eq!(md5(r, "0:a", "pcm_s32le"), huella, "{}", r.display());
    }
    assert_eq!(ffprobe(&del_video, "stream=codec_name,sample_rate"), "pcm_s24le,96000");
}

#[test]
fn conserva_varias_pistas_subtitulos_y_etiquetas() {
    let d = tempfile::tempdir().unwrap();
    let srt = d.path().join("s.srt");
    fs::write(&srt, "1\n00:00:00,000 --> 00:00:00,800\nAño nuevo\n").unwrap();
    let o = ffmpeg(
        &format!(
            "-f lavfi -i {IMAGEN} -f lavfi -i {SONIDO} -f lavfi -i {SONIDO} -i {} -map 0 -map 1 -map 2 -map 3 \
             -c:v libx264 -c:a ac3 -c:s srt -metadata title=Canción",
            srt.display()
        ),
        &d.path().join("m.mkv"),
    );
    for (a, sub) in [("mp4", "mov_text"), ("mov", "mov_text"), ("webm", "webvtt")] {
        let r = probar(&o, a, d.path());
        let pistas = ffprobe(&r, "stream=codec_type");
        assert_eq!(pistas.matches("audio").count(), 2, "{a}: {pistas}");
        assert!(ffprobe(&r, "stream=codec_name").contains(sub), "{a}");
        assert_eq!(ffprobe(&r, "format_tags=title"), "Canción", "{a}");
    }
    let mp3 = probar(&o, "mp3", d.path());
    let ogg = probar(&mp3, "ogg", d.path());
    assert_eq!(ffprobe(&ogg, "stream_tags=title"), "Canción");
    let flac = probar(&ogg, "flac", d.path());
    assert_eq!(ffprobe(&flac, "format_tags=title"), "Canción");
}

#[test]
fn portada_surround_y_frecuencias_altas() {
    let d = tempfile::tempdir().unwrap();
    let png = ffmpeg("-f lavfi -i color=red:size=64x64 -frames:v 1", &d.path().join("p.png"));
    let o = ffmpeg(
        &format!("-f lavfi -i {SONIDO} -i {} -map 0 -map 1 -c:v copy -disposition:v attached_pic", png.display()),
        &d.path().join("con portada.mp3"),
    );
    for a in ["flac", "m4a", "wav", "ogg"] {
        let r = probar(&o, a, d.path());
        let esperada = a == "flac" || a == "m4a";
        assert_eq!(ffprobe(&r, "stream=codec_type").contains("video"), esperada, "{a}");
    }
    let surround = ffmpeg(
        "-f lavfi -i sine=duration=1:sample_rate=96000 -af aformat=channel_layouts=5.1(side)",
        &d.path().join("sur.wav"),
    );
    en_paralelo(&["mp3", "opus", "wma", "m4a", "ogg", "flac"], |a| {
        probar(&surround, a, &d.path().join(a));
    });
}

#[test]
fn giro_hdr_y_velocidad_variable() {
    let d = tempfile::tempdir().unwrap();
    let base = video_de_muestra(d.path(), "mp4");
    let girado = ffmpeg(&format!("-display_rotation 90 -i {} -c copy", base.display()), &d.path().join("g.mp4"));
    for a in ["mov", "mkv"] {
        let r = probar(&girado, a, d.path());
        assert!(ffprobe(&r, "stream_side_data=rotation").contains("90"), "{a}");
    }
    let r = probar(&girado, "avi", d.path());
    assert_eq!(ffprobe(&r, "stream=width,height").lines().next(), Some("120,160"));

    let hdr = ffmpeg(
        &format!("-f lavfi -i {IMAGEN} -vf setparams=color_primaries=bt2020:color_trc=smpte2084:colorspace=bt2020nc,format=yuv420p10le -c:v libx265"),
        &d.path().join("hdr.mkv"),
    );
    let r = probar(&hdr, "mp4", d.path());
    assert_eq!(ffprobe(&r, "stream=color_transfer"), "smpte2084");
    let r = probar(&hdr, "webm", d.path());
    assert_eq!(ffprobe(&r, "stream=pix_fmt,color_transfer"), "yuv420p10le,smpte2084");
    probar(&hdr, "avi", &d.path().join("sdr"));
    probar(&hdr, "gif", &d.path().join("sdr"));

    // Cuadros separados de forma irregular.
    let vfr = ffmpeg(
        &format!("-f lavfi -i {IMAGEN} -vf setpts=N*N/(25*25*TB) -fps_mode vfr -c:v libx264"),
        &d.path().join("vfr.mkv"),
    );
    for a in ["mp4", "webm", "avi", "mpg", "wmv"] {
        probar(&vfr, a, &d.path().join("vfr"));
    }
}

#[test]
fn nombres_raros() {
    let d = tempfile::tempdir().unwrap();
    let o = d.path().join("mi [1] 100% ñ 😀.mp4");
    fs::copy(video_de_muestra(d.path(), "mp4"), &o).unwrap();
    for a in ["mkv", "avi", "mp3", "gif"] {
        let r = probar(&o, a, d.path());
        assert_eq!(r.file_stem(), o.file_stem());
    }
}

#[test]
fn errores_claros_y_sin_restos() {
    let d = tempfile::tempdir().unwrap();
    let mudo = ffmpeg(&format!("-f lavfi -i {IMAGEN} -c:v libx264"), &d.path().join("mudo.mp4"));
    let bueno = fs::read(video_de_muestra(d.path(), "mp4")).unwrap();
    let cortado = d.path().join("cortado.mp4");
    fs::write(&cortado, &bueno[..bueno.len() / 2]).unwrap();
    let basura = d.path().join("basura.mp3");
    fs::write(&basura, [b"ID3\x04\0\0\0\0\0\0".as_slice(), &[0x55; 4000]].concat()).unwrap();
    let salida = d.path().join("salida");
    for (o, a, frase) in [
        (&mudo, "mp3", "Este video no tiene sonido."),
        (&cortado, "mkv", "dañado"),
        (&basura, "wav", "dañado"),
    ] {
        let e = Conversor::default().convertir(o, por_id(a).unwrap(), &salida, &comun::ctx()).unwrap_err();
        assert!(matches!(e, Error::Motor { .. }), "{}: {e:?}", o.display());
        assert!(e.to_string().contains(frase), "{}: {e}", o.display());
        assert_eq!(fs::read_dir(&salida).unwrap().count(), 0);
    }
}

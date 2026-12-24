//! FFmpeg: audio y video.
use crate::{Contexto, Error, Familia, Formato, Motor, Result, Trabajo, proceso};
use std::{
    collections::HashMap,
    ffi::OsString,
    path::{Path, PathBuf},
    process::Command,
};

pub struct Multimedia;

const AUDIOS: [&str; 8] = ["mp3", "wav", "flac", "m4a", "ogg", "opus", "wma", "aiff"];
const VIDEOS: [&str; 7] = ["mp4", "mkv", "webm", "mov", "avi", "wmv", "mpg"];
const DESDE_GIF: [&str; 4] = ["mp4", "webm", "mkv", "mov"];

const M_DANADO: &str = "No pude leer este archivo. Puede que esté dañado o incompleto.";
const M_FALLO: &str = "No pude convertir este archivo. Puede que esté dañado.";
const M_SIN_SONIDO: &str = "Este video no tiene sonido.";
const M_SIN_IMAGEN: &str = "Este archivo solo tiene sonido, no hay imagen que convertir.";

impl Motor for Multimedia {
    fn convierte(&self, de: &Formato, a: &Formato) -> bool {
        if de.id == a.id {
            return false;
        }
        match de.familia {
            Familia::Audio => AUDIOS.contains(&a.id),
            Familia::Video => AUDIOS.contains(&a.id) || VIDEOS.contains(&a.id) || a.id == "gif",
            _ => de.id == "gif" && DESDE_GIF.contains(&a.id),
        }
    }

    fn convertir(&self, t: &Trabajo, ctx: &Contexto) -> Result<()> {
        let ff = Ff { ffmpeg: ctx.programa("ffmpeg/bin/ffmpeg.exe")?, ffprobe: ctx.programa("ffmpeg/bin/ffprobe.exe")?, ctx };
        let origen = como_archivo(t.origen)?;
        let fuente = ff.analizar(&origen)?.map_err(|d| Error::motor(M_DANADO, d))?;
        let destino = como_archivo(&t.archivo_salida())?;

        // Primero lo que menos pierde; si FFmpeg o la comprobación lo rechazan, algo más prudente.
        let planes = [Plan { copiar: true, extras: true }, Plan { copiar: false, extras: true }, Plan { copiar: false, extras: false }];
        let mut ultimo = None;
        let mut anterior: Vec<OsString> = Vec::new();
        for plan in planes {
            ctx.comprobar_cancelacion()?;
            let pedido = preparar(t, &fuente, plan)?;
            if pedido.args == anterior {
                continue;
            }
            anterior = pedido.args.clone();
            let r = ff.codificar(&origen, &destino, &pedido, &fuente).and_then(|()| ff.verificar(&origen, &destino, t, &fuente, &pedido));
            match r {
                Ok(()) => return Ok(()),
                Err(Error::Cancelado) => return Err(Error::Cancelado),
                Err(e) => ultimo = Some(e),
            }
        }
        Err(ultimo.expect("hay al menos un plan"))
    }
}

/// Ruta absoluta con `file:`: ni `:` ni un guion inicial se confunden con otra cosa.
fn como_archivo(p: &Path) -> Result<OsString> {
    let mut s = OsString::from("file:");
    s.push(std::path::absolute(p)?);
    Ok(s)
}

#[derive(Clone, Copy)]
struct Plan {
    /// Copiar sin recodificar las pistas que el destino admita.
    copiar: bool,
    /// Portada y subtítulos: nunca deben hacer fallar una conversión.
    extras: bool,
}

struct Pedido {
    args: Vec<OsString>,
    /// Pistas que debe tener el resultado.
    video: usize,
    audio: usize,
    /// Segundos que debe durar, si se sabe.
    duracion: Option<f64>,
    copia_video: bool,
    /// El audio debe salir idéntico muestra a muestra.
    sin_perdida: bool,
}

// ---------------------------------------------------------------------------------------------
// Lectura con ffprobe

struct Pista {
    indice: usize,
    datos: HashMap<String, String>,
}

impl Pista {
    fn texto(&self, clave: &str) -> &str {
        self.datos.get(clave).map_or("", String::as_str)
    }

    fn numero(&self, clave: &str) -> u32 {
        self.texto(clave).parse().unwrap_or(0)
    }

    fn codec(&self) -> &str {
        self.texto("codec_name")
    }

    fn es(&self, tipo: &str) -> bool {
        self.texto("codec_type") == tipo
    }

    fn portada(&self) -> bool {
        self.texto("disposition.attached_pic") == "1"
    }

    fn duracion(&self) -> Option<f64> {
        self.texto("duration").parse().ok().or_else(|| {
            // Matroska la guarda como etiqueta `hh:mm:ss.sss`.
            let mut p = self.datos.iter().find(|(k, _)| k.starts_with("tags.DURATION"))?.1.split(':');
            let (h, m, s): (f64, f64, f64) = (p.next()?.parse().ok()?, p.next()?.parse().ok()?, p.next()?.parse().ok()?);
            Some(h * 3600.0 + m * 60.0 + s)
        })
    }

    fn giro(&self) -> i32 {
        let dato = self.datos.iter().find(|(k, _)| k.ends_with(".rotation") || *k == "tags.rotate");
        dato.and_then(|(_, v)| v.parse::<i32>().ok()).unwrap_or(0).rem_euclid(360)
    }

    fn fps(&self) -> f64 {
        let fraccion = |s: &str| {
            let (a, b) = s.split_once('/')?;
            let (a, b): (f64, f64) = (a.parse().ok()?, b.parse().ok()?);
            (b > 0.0 && a > 0.0).then(|| a / b)
        };
        fraccion(self.texto("avg_frame_rate")).or_else(|| fraccion(self.texto("r_frame_rate"))).unwrap_or(25.0)
    }

    fn hdr(&self) -> bool {
        ["smpte2084", "arib-std-b67"].contains(&self.texto("color_transfer"))
    }

    fn diez_bits(&self) -> bool {
        let p = self.texto("pix_fmt");
        ["p10", "p12", "p14", "p16", "p010"].iter().any(|x| p.contains(x))
    }

    /// Profundidad con la que hay que guardar el audio para no perder nada.
    fn muestra(&self) -> Muestra {
        let codec = self.codec();
        let comprimido = codec.starts_with("pcm_alaw") || codec.starts_with("pcm_mulaw");
        let exacto = !comprimido
            && (codec.starts_with("pcm_") || ["flac", "alac", "wavpack", "ape", "tta", "mlp", "truehd"].contains(&codec));
        if !exacto {
            return Muestra::Entera(16);
        }
        let formato = self.texto("sample_fmt");
        if formato.starts_with("flt") {
            return Muestra::Flotante(32);
        }
        if formato.starts_with("dbl") {
            return Muestra::Flotante(64);
        }
        let bits = match (self.numero("bits_per_raw_sample"), self.numero("bits_per_sample")) {
            (0, 0) if formato.starts_with("s32") => 32,
            (0, 0) if formato.starts_with("u8") => 8,
            (0, 0) => 16,
            (0, b) | (b, _) => b,
        };
        Muestra::Entera(bits)
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Muestra {
    Entera(u32),
    Flotante(u32),
}

struct Info {
    pistas: Vec<Pista>,
    formato: HashMap<String, String>,
}

impl Info {
    fn video(&self) -> Option<&Pista> {
        self.pistas.iter().find(|p| p.es("video") && !p.portada())
    }

    fn audios(&self) -> Vec<&Pista> {
        self.pistas.iter().filter(|p| p.es("audio") && p.numero("channels") > 0).collect()
    }

    fn duracion_total(&self) -> Option<f64> {
        self.formato.get("duration").and_then(|d| d.parse().ok())
    }

    /// Lo que dura la más larga de estas pistas; si alguna no lo dice, la del archivo.
    fn duracion_de(&self, pistas: &[&Pista]) -> Option<f64> {
        let d: Option<Vec<f64>> = pistas.iter().map(|p| p.duracion()).collect();
        match d {
            Some(d) if !d.is_empty() => d.into_iter().reduce(f64::max),
            _ => self.duracion_total(),
        }
    }
}

/// Salida de `ffprobe -of flat`: `streams.stream.0.codec_name="h264"`.
fn leer_info(texto: &str) -> Info {
    let mut pistas: Vec<Pista> = Vec::new();
    let mut formato = HashMap::new();
    for linea in texto.lines() {
        let Some((clave, valor)) = linea.split_once('=') else { continue };
        let valor = valor.trim_matches('"').to_owned();
        if let Some(c) = clave.strip_prefix("format.") {
            formato.insert(c.to_owned(), valor);
        } else if let Some((i, c)) = clave.strip_prefix("streams.stream.").and_then(|r| r.split_once('.')) {
            let Ok(n) = i.parse::<usize>() else { continue };
            while pistas.len() <= n {
                pistas.push(Pista { indice: pistas.len(), datos: HashMap::new() });
            }
            pistas[n].datos.insert(c.to_owned(), valor);
        }
    }
    Info { pistas, formato }
}

// ---------------------------------------------------------------------------------------------
// Qué pedirle a FFmpeg

fn admite_video(destino: &str, codec: &str) -> bool {
    let lista: &[&str] = match destino {
        "mp4" => &["h264", "hevc", "mpeg4", "av1", "vp9"],
        "mov" => &["h264", "hevc", "mpeg4", "mjpeg", "prores"],
        "mkv" => &[
            "h264", "hevc", "vp8", "vp9", "av1", "mpeg4", "mpeg2video", "mpeg1video", "mjpeg", "theora", "prores",
            "ffv1", "wmv1", "wmv2", "wmv3", "vc1", "msmpeg4v3",
        ],
        "webm" => &["vp8", "vp9", "av1"],
        "avi" => &["mpeg4", "mjpeg", "msmpeg4v3"],
        "wmv" => &["wmv1", "wmv2", "wmv3"],
        "mpg" => &["mpeg1video", "mpeg2video"],
        _ => &[],
    };
    lista.contains(&codec)
}

fn admite_audio(destino: &str, codec: &str) -> bool {
    let lista: &[&str] = match destino {
        "mp3" => &["mp3"],
        "wav" => &["pcm_u8", "pcm_s16le", "pcm_s24le", "pcm_s32le", "pcm_f32le", "pcm_f64le"],
        "aiff" => &["pcm_s8", "pcm_s16be", "pcm_s24be", "pcm_s32be", "pcm_f32be", "pcm_f64be"],
        "flac" => &["flac"],
        "m4a" => &["aac", "alac"],
        "ogg" => &["vorbis"],
        "opus" => &["opus"],
        "wma" => &["wmav1", "wmav2"],
        "mp4" => &["aac", "mp3", "ac3", "eac3", "alac", "opus"],
        "mov" => &["aac", "mp3", "ac3", "eac3", "alac", "pcm_s16le", "pcm_s16be", "pcm_s24le"],
        "mkv" => &[
            "aac", "mp3", "mp2", "ac3", "eac3", "dts", "truehd", "flac", "alac", "opus", "vorbis", "wmav1", "wmav2",
            "pcm_u8", "pcm_s16le", "pcm_s24le", "pcm_s32le", "pcm_f32le",
        ],
        "webm" => &["vorbis", "opus"],
        "avi" => &["mp3", "ac3", "pcm_s16le"],
        "wmv" => &["wmav1", "wmav2"],
        "mpg" => &["mp2", "mp3", "ac3"],
        _ => &[],
    };
    lista.contains(&codec)
}

/// Argumentos para la pista de audio número `n` del resultado.
fn audio(args: &mut Vec<String>, destino: &str, n: usize, p: &Pista, copiar: bool) {
    let mut pon = |clave: &str, valor: &str| args.extend([format!("-{clave}:a:{n}"), valor.to_owned()]);
    if copiar && admite_audio(destino, p.codec()) {
        pon("c", "copy");
        return;
    }
    let canales = p.numero("channels");
    let frecuencia = p.numero("sample_rate");
    // Los reproductores de estos formatos no pasan de 48 kHz.
    let limitar = frecuencia > 48_000;
    match destino {
        "wav" | "aiff" => {
            let orden = if destino == "wav" { "le" } else { "be" };
            let codec = match p.muestra() {
                Muestra::Entera(..=8) if destino == "wav" => "pcm_u8".into(),
                Muestra::Entera(..=8) => "pcm_s8".into(),
                Muestra::Entera(..=16) => format!("pcm_s16{orden}"),
                Muestra::Entera(..=24) => format!("pcm_s24{orden}"),
                Muestra::Entera(_) => format!("pcm_s32{orden}"),
                Muestra::Flotante(b) => format!("pcm_f{b}{orden}"),
            };
            pon("c", &codec);
        }
        "flac" => {
            pon("c", "flac");
            match p.muestra() {
                Muestra::Entera(..=16) => pon("sample_fmt", "s16"),
                Muestra::Entera(b @ ..=24) => {
                    pon("sample_fmt", "s32");
                    pon("bits_per_raw_sample", &b.to_string());
                }
                Muestra::Entera(_) => {
                    pon("sample_fmt", "s32");
                    pon("bits_per_raw_sample", "32");
                    pon("strict", "experimental");
                }
                // FLAC no guarda decimales: 24 bits es lo máximo habitual.
                Muestra::Flotante(_) => {
                    pon("sample_fmt", "s32");
                    pon("bits_per_raw_sample", "24");
                }
            }
        }
        "mp3" | "avi" => {
            pon("c", "libmp3lame");
            pon("q", "0");
            if canales > 2 {
                pon("ac", "2");
            }
        }
        "m4a" | "mp4" | "mov" | "mkv" => {
            pon("c", "aac");
            pon("b", "256k");
        }
        "ogg" => {
            pon("c", "libvorbis");
            pon("q", "8");
        }
        "opus" | "webm" => {
            pon("c", "libopus");
            pon("b", "192k");
            // libopus no entiende disposiciones como 5.1(side).
            if canales > 2 {
                pon("filter", "aformat=channel_layouts=7.1|5.1|stereo");
            }
        }
        "wma" | "wmv" => {
            pon("c", "wmav2");
            pon("b", "192k");
            if canales > 2 {
                pon("ac", "2");
            }
            if limitar {
                pon("ar", "48000");
            }
        }
        _ => {
            pon("c", "mp2");
            pon("b", "384k");
            if canales > 2 {
                pon("ac", "2");
            }
            if ![32_000, 44_100, 48_000].contains(&frecuencia) {
                pon("ar", "48000");
            }
        }
    }
}

/// Pasa de HDR a color normal, para los formatos que no saben de HDR.
const A_SDR: &str = "zscale=t=linear:npl=100,format=gbrpf32le,zscale=p=bt709,tonemap=hable:desat=0,zscale=t=bt709:m=bt709:r=tv,format=yuv420p";

/// Velocidades que admite MPEG-2: la primera que no obligue a tirar cuadros.
fn cuadros_mpg(fps: f64) -> &'static str {
    const LEGALES: [(&str, f64); 8] = [
        ("24000/1001", 23.976),
        ("24", 24.0),
        ("25", 25.0),
        ("30000/1001", 29.97),
        ("30", 30.0),
        ("50", 50.0),
        ("60000/1001", 59.94),
        ("60", 60.0),
    ];
    LEGALES.iter().find(|(_, v)| *v >= fps - 0.005).unwrap_or(&LEGALES[7]).0
}

fn video(args: &mut Vec<String>, destino: &str, p: &Pista, copiar: bool) {
    let mut pon = |v: &[&str]| args.extend(v.iter().map(|s| s.to_string()));
    let girado = p.giro() != 0;
    // Solo MP4, MOV y MKV guardan el giro; en los demás hay que girar la imagen de verdad.
    if copiar && admite_video(destino, p.codec()) && (!girado || ["mp4", "mov", "mkv"].contains(&destino)) {
        pon(&["-c:v", "copy"]);
        if p.codec() == "hevc" && destino != "mkv" {
            pon(&["-tag:v", "hvc1"]);
        }
        if p.codec() == "mpeg4" {
            // Los AVI de DivX agrupan cuadros de una forma que otros contenedores no admiten.
            pon(&["-bsf:v", "mpeg4_unpack_bframes"]);
        }
        return;
    }
    let moderno = ["mp4", "mov", "mkv", "webm"].contains(&destino);
    let (ancho, alto) = (p.numero("width"), p.numero("height"));
    let mut filtros = Vec::new();
    if !moderno && p.hdr() {
        filtros.push(A_SDR.to_owned());
    }
    // yuv420p exige medidas pares.
    if ancho % 2 == 1 || alto % 2 == 1 {
        filtros.push("pad=ceil(iw/2)*2:ceil(ih/2)*2".to_owned());
    }
    if !filtros.is_empty() {
        pon(&["-vf", &filtros.join(",")]);
    }
    let profundo = moderno && (p.diez_bits() || p.hdr());
    let pixeles = if profundo { "yuv420p10le" } else { "yuv420p" };
    match destino {
        "webm" => pon(&["-c:v", "libvpx-vp9", "-crf", "24", "-b:v", "0", "-row-mt", "1", "-deadline", "good", "-cpu-used", "2"]),
        // H.264 de 10 bits casi ningún aparato lo reproduce; HEVC sí.
        "mp4" | "mov" | "mkv" if profundo => {
            pon(&["-c:v", "libx265", "-crf", "17", "-preset", "medium"]);
            if destino != "mkv" {
                pon(&["-tag:v", "hvc1"]);
            }
        }
        "mp4" | "mov" | "mkv" => pon(&["-c:v", "libx264", "-crf", "17", "-preset", "medium"]),
        "avi" => pon(&["-c:v", "mpeg4", "-q:v", "2", "-vtag", "XVID"]),
        "wmv" => pon(&["-c:v", "wmv2", "-q:v", "2"]),
        _ => pon(&["-c:v", "mpeg2video", "-q:v", "2", "-maxrate", "30M", "-bufsize", "8M"]),
    }
    pon(&["-pix_fmt", pixeles]);
    match destino {
        // Se conservan los tiempos de cada cuadro (videos de móvil a velocidad variable).
        "mp4" | "mov" | "mkv" | "webm" => pon(&["-fps_mode", "vfr"]),
        "mpg" => pon(&["-r", cuadros_mpg(p.fps())]),
        _ => {
            let fps = format!("{:.3}", p.fps().min(120.0));
            pon(&["-r", &fps]);
        }
    }
}

fn preparar(t: &Trabajo, fuente: &Info, plan: Plan) -> Result<Pedido> {
    let destino = t.a.id;
    let mut args: Vec<String> = Vec::new();
    let mut pedido = Pedido { args: Vec::new(), video: 0, audio: 0, duracion: None, copia_video: false, sin_perdida: false };
    let mapa = |args: &mut Vec<String>, p: &Pista| args.extend(["-map".into(), format!("0:{}", p.indice)]);
    let audios = fuente.audios();
    // Etiquetas generales; OGG y Opus las guardan en la pista.
    let globales = fuente.formato.keys().any(|k| k.starts_with("tags."));
    let primero = audios.iter().find(|p| p.texto("disposition.default") == "1").or(audios.first()).copied();
    let etiquetas = match primero {
        Some(p) if !globales => format!("0:s:a:{}", audios.iter().position(|x| x.indice == p.indice).unwrap_or(0)),
        _ => "0".into(),
    };
    args.extend(["-map_metadata".into(), etiquetas]);

    if AUDIOS.contains(&destino) {
        let sin_audio = if t.de.familia == Familia::Video { M_SIN_SONIDO } else { M_DANADO };
        let p = primero.ok_or_else(|| Error::motor(sin_audio, "no hay pista de audio"))?;
        mapa(&mut args, p);
        audio(&mut args, destino, 0, p, plan.copiar);
        pedido.audio = 1;
        pedido.duracion = fuente.duracion_de(&[p]);
        pedido.sin_perdida = ["wav", "flac", "aiff"].contains(&destino) && !matches!(p.muestra(), Muestra::Flotante(_) if destino == "flac");

        let portada = fuente.pistas.iter().find(|p| p.portada() && ["mjpeg", "png"].contains(&p.codec()));
        if let Some(c) = portada
            && plan.extras
            && ["mp3", "flac", "m4a"].contains(&destino)
        {
            mapa(&mut args, c);
            args.extend(["-c:v".into(), "copy".into(), "-disposition:v:0".into(), "attached_pic".into()]);
        }
    } else {
        let v = fuente.video().ok_or_else(|| Error::motor(M_SIN_IMAGEN, "no hay pista de video"))?;
        pedido.video = 1;
        if destino == "gif" {
            let mut previo = String::new();
            if v.hdr() {
                previo = format!("{A_SDR},");
            }
            let fps = v.fps().min(15.0);
            args.extend([
                "-filter_complex".into(),
                format!("[0:{}]{previo}fps={fps:.3},scale='min(640,iw)':-1:flags=lanczos,split[a][b];[a]palettegen=stats_mode=diff[p];[b][p]paletteuse=dither=sierra2_4a[v]", v.indice),
                "-map".into(),
                "[v]".into(),
                "-loop".into(),
                "0".into(),
            ]);
            pedido.duracion = fuente.duracion_de(&[v]);
        } else {
            mapa(&mut args, v);
            video(&mut args, destino, v, plan.copiar);
            pedido.copia_video = args.windows(2).any(|w| w[0] == "-c:v" && w[1] == "copy");
            let todas = ["mp4", "mkv", "mov", "webm"].contains(&destino);
            let elegidos: Vec<&Pista> =
                if todas { audios.clone() } else { primero.into_iter().collect() };
            for (n, p) in elegidos.iter().enumerate() {
                mapa(&mut args, p);
                audio(&mut args, destino, n, p, plan.copiar);
            }
            pedido.audio = elegidos.len();
            let mut medidas = elegidos.clone();
            medidas.push(v);
            pedido.duracion = fuente.duracion_de(&medidas);

            if plan.extras {
                subtitulos(&mut args, destino, fuente);
                if destino == "mkv" {
                    args.extend(["-map".into(), "0:t?".into(), "-c:t".into(), "copy".into()]);
                }
            }
        }
    }
    if ["mp4", "mov", "m4a"].contains(&destino) {
        args.extend(["-movflags".into(), "+faststart".into()]);
    }
    if destino == "mp3" {
        args.extend(["-id3v2_version".into(), "3".into()]);
    }
    let contenedor = match destino {
        "m4a" => "ipod",
        "mkv" => "matroska",
        "wmv" | "wma" => "asf",
        "mpg" => "vob",
        "aiff" => "aiff",
        "ogg" | "mp3" | "wav" | "flac" | "opus" | "mp4" | "mov" | "webm" | "avi" | "gif" => destino,
        _ => return Err(Error::SinConversion(t.de.nombre, t.a.nombre)),
    };
    args.extend(["-f".into(), contenedor.into()]);
    pedido.args = args.into_iter().map(OsString::from).collect();
    Ok(pedido)
}

fn subtitulos(args: &mut Vec<String>, destino: &str, fuente: &Info) {
    let de_texto = ["subrip", "ass", "ssa", "mov_text", "webvtt", "text"];
    let mut n = 0;
    for p in fuente.pistas.iter().filter(|p| p.es("subtitle")) {
        let texto = de_texto.contains(&p.codec());
        let codec = match destino {
            "mkv" if ["subrip", "ass", "ssa", "webvtt"].contains(&p.codec()) => "copy",
            "mkv" if texto => "srt",
            // Los subtítulos de imagen (DVD, Blu-ray) solo caben en MKV.
            "mkv" if ["hdmv_pgs_subtitle", "dvd_subtitle", "dvb_subtitle"].contains(&p.codec()) => "copy",
            "mp4" | "mov" if texto => "mov_text",
            "webm" if texto => "webvtt",
            _ => continue,
        };
        args.extend(["-map".into(), format!("0:{}", p.indice), format!("-c:s:{n}"), codec.into()]);
        n += 1;
    }
}

// ---------------------------------------------------------------------------------------------
// Ejecución y comprobación

struct Ff<'a> {
    ffmpeg: PathBuf,
    ffprobe: PathBuf,
    ctx: &'a Contexto,
}

impl Ff<'_> {
    fn base(&self) -> Command {
        let mut c = Command::new(&self.ffmpeg);
        // Un video no debe poder hacer que se abran direcciones de internet.
        c.args(["-nostdin", "-hide_banner", "-y", "-v", "error"]);
        c
    }

    fn entrada(c: &mut Command, ruta: &OsString) {
        c.args(["-protocol_whitelist", "file,pipe", "-i"]).arg(ruta);
    }

    /// El `Err` interior trae el porqué de que el archivo no se pueda leer.
    fn analizar(&self, ruta: &OsString) -> Result<std::result::Result<Info, String>> {
        let mut c = Command::new(&self.ffprobe);
        c.args(["-v", "error", "-protocol_whitelist", "file,pipe", "-show_format", "-show_streams", "-of", "flat"]).arg(ruta);
        // Se recogen las líneas aquí: con muchas etiquetas la salida pasa del límite de `Salida`.
        let mut texto = String::new();
        let s = proceso::ejecutar_con(&mut c, self.ctx, |l| {
            texto.push_str(l);
            texto.push('\n');
        })?;
        if !s.bien() {
            return Ok(Err(s.stderr));
        }
        let info = leer_info(&texto);
        Ok(if info.pistas.is_empty() { Err("sin pistas".into()) } else { Ok(info) })
    }

    fn codificar(&self, origen: &OsString, destino: &OsString, pedido: &Pedido, fuente: &Info) -> Result<()> {
        let mut c = self.base();
        c.args(["-progress", "pipe:1", "-nostats"]);
        // Rellena los tiempos que les faltan a algunos AVI y MPG al copiar.
        c.args(["-fflags", "+genpts"]);
        Self::entrada(&mut c, origen);
        c.args(&pedido.args).arg(destino);
        let total = pedido.duracion.or_else(|| fuente.duracion_total()).filter(|d| *d > 0.0);
        let ctx = self.ctx;
        let s = proceso::ejecutar_con(&mut c, ctx, |linea| {
            if let Some(us) = linea.strip_prefix("out_time_us=").and_then(|v| v.parse::<f64>().ok()) {
                (ctx.progreso)(total.map(|t| (us / 1e6 / t).clamp(0.0, 1.0) as f32));
            }
        })?;
        s.exigir(M_FALLO)?;
        Ok(())
    }

    /// Duración real, leyendo el archivo entero: la declarada a veces solo es una estimación.
    fn medir(&self, ruta: &OsString) -> Result<Option<f64>> {
        let mut c = self.base();
        c.args(["-progress", "pipe:1", "-nostats"]);
        Self::entrada(&mut c, ruta);
        c.args(["-map", "0:V?", "-map", "0:a?", "-c", "copy", "-f", "null", "-"]);
        let mut ultimo = None;
        proceso::ejecutar_con(&mut c, self.ctx, |l| {
            if let Some(us) = l.strip_prefix("out_time_us=").and_then(|v| v.parse::<f64>().ok()) {
                ultimo = Some(us / 1e6);
            }
        })?;
        Ok(ultimo)
    }

    fn huella(&self, ruta: &OsString) -> Result<String> {
        let mut c = self.base();
        Self::entrada(&mut c, ruta);
        c.args(["-map", "0:a:0", "-c:a", "pcm_f64le", "-f", "md5", "-"]);
        Ok(proceso::ejecutar(&mut c, self.ctx)?.exigir(M_FALLO)?.stdout.trim().to_owned())
    }

    fn verificar(&self, origen: &OsString, destino: &OsString, t: &Trabajo, fuente: &Info, pedido: &Pedido) -> Result<()> {
        let mal = Error::ResultadoInvalido;
        let r = self.analizar(destino)?.map_err(|d| mal(format!("no se puede leer: {d}")))?;
        let videos = r.pistas.iter().filter(|p| p.es("video") && !p.portada()).count();
        let audios = r.audios().len();
        if (videos, audios) != (pedido.video, pedido.audio) {
            return Err(mal(format!("pistas de video/audio: {videos}/{audios}, se esperaban {}/{}", pedido.video, pedido.audio)));
        }
        if pedido.copia_video
            && let (Some(a), Some(b)) = (fuente.video(), r.video())
            && a.giro() != b.giro()
        {
            return Err(mal("se perdió el giro del video".into()));
        }

        let mut pistas: Vec<&Pista> = r.audios();
        pistas.extend(r.video());
        if let (Some(esperada), Some(obtenida)) = (pedido.duracion, r.duracion_de(&pistas)) {
            let margen = |d: f64| (d * 0.02).max(0.5);
            if (esperada - obtenida).abs() > margen(esperada) {
                // En MP3 y AAC sueltos la duración del original es una estimación. En los demás formatos
                // una diferencia así significa que falta un trozo.
                if !["mp3", "aac"].contains(&fuente.formato.get("format_name").map_or("", String::as_str)) {
                    return Err(mal(format!("dura {obtenida:.2} s en vez de {esperada:.2} s")));
                }
                let (a, b) = (self.medir(origen)?, self.medir(destino)?);
                if !matches!((a, b), (Some(a), Some(b)) if (a - b).abs() <= margen(a)) {
                    return Err(mal(format!("dura {obtenida:.2} s en vez de {esperada:.2} s")));
                }
            }
        }

        let mut c = self.base();
        c.arg("-xerror");
        Self::entrada(&mut c, destino);
        c.args(["-map", "0:V?", "-map", "0:a?", "-fps_mode", "passthrough", "-f", "null", "-"]);
        let s = proceso::ejecutar(&mut c, self.ctx)?;
        if !s.bien() {
            return Err(mal(format!("no se puede reproducir entero: {}", s.stderr)));
        }

        if pedido.sin_perdida {
            let exacta = fuente.audios().first().is_some_and(|p| {
                let c = p.codec();
                c.starts_with("pcm_") || ["flac", "alac"].contains(&c)
            });
            // Solo tiene sentido si la pista elegida es la primera.
            if exacta && fuente.audios().len() == 1 && t.de.familia != Familia::Imagen && self.huella(origen)? != self.huella(destino)? {
                return Err(mal("el audio no es idéntico al original".into()));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lee_la_salida_de_ffprobe() {
        let i = leer_info(
            "streams.stream.0.codec_type=\"video\"\nstreams.stream.0.side_data_list.side_data.0.rotation=-90\n\
             streams.stream.0.tags.DURATION=\"00:01:02.500\"\nformat.duration=\"63.0\"\n",
        );
        let v = i.video().unwrap();
        assert_eq!((v.giro(), v.duracion()), (270, Some(62.5)));
        assert_eq!(cuadros_mpg(10.0), "24000/1001");
        assert_eq!(cuadros_mpg(30.0), "30");
    }
}

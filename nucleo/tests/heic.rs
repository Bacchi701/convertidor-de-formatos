//! HEIC (fotos de iPhone). Ningún motor sabe escribirlo, así que el archivo se arma aquí:
//! un fotograma HEVC de FFmpeg dentro de un contenedor HEIF mínimo.
mod comun;
use std::fs;

fn caja(tipo: &[u8; 4], partes: &[&[u8]]) -> Vec<u8> {
    let cuerpo = partes.concat();
    [&(cuerpo.len() as u32 + 8).to_be_bytes()[..], tipo, &cuerpo].concat()
}

/// Contenido de la primera caja `tipo` que aparezca.
fn extraer<'a>(d: &'a [u8], tipo: &[u8]) -> &'a [u8] {
    let i = d.windows(4).position(|v| v == tipo).unwrap();
    let largo = u32::from_be_bytes(d[i - 4..i].try_into().unwrap()) as usize;
    &d[i + 4..i - 4 + largo]
}

fn heic(mp4: &[u8], ancho: u32, alto: u32) -> Vec<u8> {
    let datos = extraer(mp4, b"mdat");
    let ftyp = caja(b"ftyp", &[b"heic", &[0; 4], b"mif1", b"heic"]);
    let meta = |posicion: u32| {
        let hdlr = caja(b"hdlr", &[&[0; 8], b"pict", &[0; 13]]);
        let pitm = caja(b"pitm", &[&[0; 4], &[0, 1]]);
        let iloc = caja(b"iloc", &[&[0; 4], &[0x44, 0, 0, 1], &[0, 1, 0, 0, 0, 1], &posicion.to_be_bytes(), &(datos.len() as u32).to_be_bytes()]);
        let infe = caja(b"infe", &[&[2, 0, 0, 0], &[0, 1, 0, 0], b"hvc1", &[0]]);
        let iinf = caja(b"iinf", &[&[0; 4], &[0, 1], &infe]);
        let ispe = caja(b"ispe", &[&[0; 4], &ancho.to_be_bytes(), &alto.to_be_bytes()]);
        let ipco = caja(b"ipco", &[&caja(b"hvcC", &[extraer(mp4, b"hvcC")]), &ispe]);
        let ipma = caja(b"ipma", &[&[0; 4], &[0, 0, 0, 1], &[0, 1, 2, 0x81, 2]]);
        caja(b"meta", &[&[0; 4], &hdlr, &pitm, &iloc, &iinf, &caja(b"iprp", &[&ipco, &ipma])])
    };
    let inicio = (ftyp.len() + meta(0).len() + 8) as u32;
    [ftyp, meta(inicio), caja(b"mdat", &[datos])].concat()
}

#[test]
fn convierte_heic_conservando_medidas_y_colores() {
    let d = tempfile::tempdir().unwrap();
    let mp4 = d.path().join("f.mp4");
    comun::motor("ffmpeg/bin/ffmpeg.exe", &[
        "-v", "error", "-f", "lavfi", "-i", "color=red:s=128x64", "-frames:v", "1", "-c:v", "libx265",
        "-pix_fmt", "yuv420p", "-tag:v", "hvc1", mp4.to_str().unwrap(),
    ]);
    // Un iPhone suele dejar estas fotos con extensión .HEIC en mayúsculas.
    let foto = d.path().join("IMG_0001.HEIC");
    fs::write(&foto, heic(&fs::read(&mp4).unwrap(), 128, 64)).unwrap();
    assert_eq!(nucleo::detectar(&foto).unwrap().id, "heic");

    for destino in ["jpg", "png", "pdf"] {
        let r = comun::convertir(&foto, destino, d.path());
        if destino == "pdf" { continue }
        let info = comun::motor("imagemagick/magick.exe", &[
            r.ruta.to_str().unwrap(), "-depth", "8", "-format", "%w %h %[fx:int(255*mean.r)] %[fx:int(255*mean.g)]", "info:",
        ]);
        let n: Vec<i32> = info.split_whitespace().map(|x| x.parse().unwrap()).collect();
        assert_eq!(n[..2], [128, 64], "{destino}");
        assert!(n[2] > 235 && n[3] < 25, "{destino}: {info}");
    }
}

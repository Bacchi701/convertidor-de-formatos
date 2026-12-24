//! Pandoc: Markdown, HTML, EPUB y LaTeX.
use super::{comprimidos, oficina};
use crate::{Contexto, Error, Formato, Motor, Result, Trabajo, proceso};
use std::{fs, path::Path, process::Command};

pub struct Texto;

/// Filtro de Pandoc. Con `--sandbox` Pandoc no abre archivos por su cuenta, así que las imágenes que
/// el documento trae al lado se cargan aquí: solo rutas relativas y sin salir de su carpeta.
const FILTRO: &str = r#"
local destino = FORMAT

local function descodificar(s)
  return (s:gsub('%%(%x%x)', function(h) return string.char(tonumber(h, 16)) end))
end

local function local_y_dentro(p)
  if p:match('^%a[%w+.-]*:') or p:match('^[/\\]') then return false end
  for parte in p:gmatch('[^/\\]+') do
    if parte == '..' then return false end
  end
  return true
end

local tipos = { png = 'image/png', jpg = 'image/jpeg', jpeg = 'image/jpeg', gif = 'image/gif',
  svg = 'image/svg+xml', webp = 'image/webp', bmp = 'image/bmp', tif = 'image/tiff', tiff = 'image/tiff' }

local function base64(d)
  local a = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/'
  local t = {}
  for i = 1, #d, 3 do
    local x, y, z = d:byte(i, i + 2)
    local n = x * 65536 + (y or 0) * 256 + (z or 0)
    local function c(k) local v = (n >> k) & 63; return a:sub(v + 1, v + 1) end
    t[#t + 1] = c(18) .. c(12) .. (y and c(6) or '=') .. (z and c(0) or '=')
  end
  return table.concat(t)
end

local contador = 0

local function sin_imagen(img)
  local t = pandoc.utils.stringify(img.caption)
  return pandoc.Str('[Imagen' .. (t ~= '' and (': ' .. t) or '') .. ']')
end

local function imagen(img)
  if destino == 'plain' then return nil end
  -- LaTeX no puede llevar imágenes dentro de un único archivo.
  if destino == 'latex' then return sin_imagen(img) end
  local mime, datos = pandoc.mediabag.lookup(img.src)
  if not datos and not img.src:match('^data:') then
    local ruta = descodificar(img.src)
    local ext = (ruta:match('%.(%w+)$') or ''):lower()
    if not (local_y_dentro(ruta) and tipos[ext]) then return sin_imagen(img) end
    local bien, leido = pcall(pandoc.system.read_file, ruta)
    if not bien then return sin_imagen(img) end
    contador = contador + 1
    img.src = 'imagen' .. contador .. '.' .. ext
    mime, datos = tipos[ext], leido
    pandoc.mediabag.insert(img.src, mime, datos)
  end
  if destino == 'gfm' and datos then
    img.src = 'data:' .. mime .. ';base64,' .. base64(datos)
  end
  return img
end

function Pandoc(doc)
  local nombre = doc.meta.titulo_archivo
  doc.meta.titulo_archivo = nil
  if nombre and not doc.meta.title then
    if destino:match('^epub') then doc.meta.title = nombre
    elseif destino:match('^html') then doc.meta.pagetitle = nombre end
  end
  return doc:walk({ Image = imagen })
end
"#;

/// Decodifica UTF-8, UTF-16 o Windows-1252, que es lo que suele haber en un Windows en español.
pub(super) fn decodificar(b: &[u8]) -> String {
    fn utf16(b: &[u8], unir: fn([u8; 2]) -> u16) -> String {
        let u: Vec<u16> = b.as_chunks::<2>().0.iter().map(|&c| unir(c)).collect();
        String::from_utf16_lossy(&u)
    }
    if let Some(r) = b.strip_prefix(&[0xef, 0xbb, 0xbf]) {
        return decodificar(r);
    }
    if let Some(r) = b.strip_prefix(&[0xff, 0xfe]) {
        return utf16(r, u16::from_le_bytes);
    }
    if let Some(r) = b.strip_prefix(&[0xfe, 0xff]) {
        return utf16(r, u16::from_be_bytes);
    }
    // UTF-16 sin marca: en texto latino uno de cada dos bytes es cero.
    let ceros = |resto| b.iter().take(4096).skip(resto).step_by(2).filter(|&&x| x == 0).count();
    let mitad = b.len().min(4096) / 2;
    if mitad > 0 && ceros(1) * 2 > mitad {
        return utf16(b, u16::from_le_bytes);
    }
    if mitad > 0 && ceros(0) * 2 > mitad {
        return utf16(b, u16::from_be_bytes);
    }
    match std::str::from_utf8(b) {
        Ok(s) => s.to_owned(),
        Err(_) => {
            const C1: &str = "€\u{81}‚ƒ„…†‡ˆ‰Š‹Œ\u{8d}Ž\u{8f}\u{90}‘’“”•–—˜™š›œ\u{9d}žŸ";
            b.iter()
                .map(|&c| match c {
                    0x80..=0x9f => C1.chars().nth(c as usize - 0x80).unwrap_or('?'),
                    _ => c as char,
                })
                .collect()
        }
    }
}

/// Texto de un XML o HTML sin las etiquetas ni los espacios.
pub(super) fn sin_etiquetas(s: &str) -> String {
    let mut dentro = false;
    s.chars()
        .filter(|&c| match c {
            '<' => {
                dentro = true;
                false
            }
            '>' => {
                dentro = false;
                false
            }
            _ => !dentro && !c.is_whitespace(),
        })
        .collect()
}

fn lector(id: &str) -> &'static str {
    match id {
        "md" => "markdown+lists_without_preceding_blankline+autolink_bare_uris",
        "html" => "html",
        "epub" => "epub",
        "docx" => "docx",
        "odt" => "odt",
        "rtf" => "rtf",
        _ => "latex",
    }
}

fn escritor(id: &str) -> &'static str {
    match id {
        "md" => "gfm+yaml_metadata_block",
        "html" => "html5",
        "epub" => "epub3",
        "docx" => "docx",
        "odt" => "odt",
        "rtf" => "rtf",
        "txt" => "plain",
        _ => "latex",
    }
}

impl Motor for Texto {
    fn convierte(&self, de: &Formato, a: &Formato) -> bool {
        if de.id == a.id {
            return false;
        }
        match de.id {
            "md" | "html" | "epub" | "tex" => {
                matches!(a.id, "md" | "html" | "epub" | "docx" | "odt" | "rtf" | "tex" | "txt")
            }
            "docx" => matches!(a.id, "md" | "html" | "epub" | "tex" | "txt"),
            "odt" => matches!(a.id, "md" | "html" | "epub" | "tex"),
            "rtf" => matches!(a.id, "md" | "epub" | "tex"),
            _ => false,
        }
    }

    fn convertir(&self, t: &Trabajo, ctx: &Contexto) -> Result<()> {
        let pandoc = ctx.programa("pandoc/pandoc.exe")?;
        let origen = std::path::absolute(t.origen)?;
        let carpeta = origen.parent().map(Path::to_path_buf).unwrap_or_default();

        let mut habia_texto = false;
        let entrada = if matches!(t.de.id, "md" | "html" | "tex") {
            let texto = decodificar(&fs::read(t.origen)?);
            habia_texto = match t.de.id {
                "md" => !texto.trim().is_empty(),
                "html" => !sin_etiquetas(cuerpo(&texto, "<body", "</body>")).is_empty(),
                _ => !cuerpo(&texto, "\\begin{document}", "\\end{document}").trim().is_empty(),
            };
            let e = t.auxiliar.join(format!("entrada.{}", t.de.id));
            fs::write(&e, texto)?;
            std::path::absolute(e)?
        } else {
            std::path::absolute(t.copia_segura()?)?
        };

        let filtro = t.auxiliar.join("filtro.lua");
        fs::write(&filtro, FILTRO)?;
        let destino = std::path::absolute(t.archivo_salida())?;
        let titulo = origen.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();

        let mut cmd = Command::new(pandoc);
        // Las rutas relativas de las imágenes parten de la carpeta del original.
        cmd.current_dir(&carpeta)
            .args(["--sandbox", "-s", "-f", lector(t.de.id), "-t", escritor(t.a.id)])
            .arg("-L")
            .arg(std::path::absolute(&filtro)?)
            .arg(format!("--metadata=titulo_archivo:{titulo}"));
        match t.a.id {
            "html" => {
                cmd.arg("--embed-resources");
            }
            "md" | "txt" => {
                cmd.arg("--wrap=none");
            }
            _ => {}
        }
        cmd.arg("-o").arg(&destino).arg(&entrada);
        let s = proceso::ejecutar(&mut cmd, ctx)?;
        if !s.bien() {
            let mensaje = if oficina::protegido(t.origen, t.de.id) {
                oficina::M_CLAVE
            } else {
                "No pude leer este documento. Puede que esté dañado."
            };
            return Err(Error::motor(mensaje, s.stderr));
        }
        verificar(&destino, t.a.id, habia_texto)
    }
}

fn cuerpo<'a>(s: &'a str, abre: &str, cierra: &str) -> &'a str {
    let s = s.find(abre).map_or(s, |i| &s[i..]);
    s.find(cierra).map_or(s, |i| &s[..i])
}

fn verificar(ruta: &Path, id: &str, habia_texto: bool) -> Result<()> {
    let mal = |d: &str| Error::ResultadoInvalido(d.to_owned());
    if !ruta.is_file() {
        return Err(mal("pandoc no creó el archivo"));
    }
    let parte = |nombre: &str| -> Result<String> {
        let x = comprimidos::entrada_zip(ruta, nombre)
            .map_err(|e| mal(&format!("ZIP ilegible: {}", e.detalle().unwrap_or_default())))?
            .ok_or_else(|| mal(&format!("falta {nombre}")))?;
        Ok(String::from_utf8_lossy(&x).into_owned())
    };
    let hay_texto = match id {
        "docx" => !sin_etiquetas(&parte("word/document.xml")?).is_empty(),
        "odt" => !sin_etiquetas(cuerpo(&parte("content.xml")?, "<office:body", "</office:body>")).is_empty(),
        "epub" => {
            parte("mimetype")?;
            parte("META-INF/container.xml")?;
            true
        }
        _ => {
            let s = String::from_utf8(fs::read(ruta)?).map_err(|_| mal("el resultado no es UTF-8"))?;
            match id {
                "html" => {
                    if !s.contains("</html>") {
                        return Err(mal("HTML incompleto"));
                    }
                    !sin_etiquetas(cuerpo(&s, "<body", "</body>")).is_empty()
                }
                "rtf" => {
                    if !s.starts_with("{\\rtf") {
                        return Err(mal("RTF sin cabecera"));
                    }
                    true
                }
                "tex" => s.contains("\\end{document}"),
                _ => !s.trim().is_empty(),
            }
        }
    };
    if habia_texto && !hay_texto {
        return Err(mal("el original tenía texto y el resultado no"));
    }
    Ok(())
}

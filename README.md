# Convertidor de formatos

Programa de escritorio para Windows que convierte imágenes, dibujos vectoriales, bordados, audio, video, documentos, hojas de cálculo, presentaciones y comprimidos. Funciona sin internet y no modifica los archivos originales.

## Usarlo

Abre `Convertidor.exe`. Necesita la carpeta `motores/` a su lado.

## Preparar el proyecto en otro equipo

El repositorio no incluye `motores/` por su tamaño (unos 2 GB). Hacen falta Rust, las herramientas de compilación de Visual C++ y estos programas, cada uno extraído en su carpeta:

| Carpeta | Programa | Versión usada |
|---|---|---|
| `motores/imagemagick/magick.exe` | ImageMagick portable Q16-HDRI x64 | 7.1.2-38 |
| `motores/ffmpeg/bin/ffmpeg.exe` y `ffprobe.exe` | FFmpeg essentials (gyan.dev) | 9.1 |
| `motores/libreoffice/program/soffice.com` | LibreOffice, extraído con `msiexec /a` | 26.8.4 |
| `motores/pandoc/pandoc.exe` | Pandoc | 3.15 |
| `motores/bordado/python.exe` | Python embebible x64, con `Lib` añadido como línea en `python314._pth` | 3.14.11 |
| `motores/bordado/Lib/pystitch` | pystitch (rueda de PyPI extraída) | 1.0.1 |
| `motores/inkstitch/bin/inkstitch.exe` | Ink/Stitch para Windows de 64 bits (zip) | 3.3.0 |
| `motores/pdfium/bin/pdfium.dll` | PDFium (bblanchon/pdfium-binaries) | 162.0.8230.0 |

Para crear el programa:

```powershell
# Evita que las rutas de tu PC queden escritas dentro del programa.
$env:RUSTFLAGS = "--remap-path-prefix=$HOME=usuario --remap-path-prefix=$HOME\.cargo\registry\src=cargo --remap-path-prefix=$PWD=convertidor"
cargo build --release
Copy-Item target\release\convertidor.exe Convertidor.exe
```

El diseño y sus porqués están en [ARQUITECTURA.md](ARQUITECTURA.md).

## Llevarlo a otro PC

`Convertidor-portatil.zip` se publica en la sección Releases del repositorio, porque GitHub no admite archivos de más de 100 MB en el código. Contiene la carpeta `Convertidor` con `Convertidor.exe`, `motores/` y las bibliotecas de Visual C++: `vcruntime140.dll`, `vcruntime140_1.dll` y `msvcp140.dll` junto al programa, y `vcomp140.dll` en `motores/imagemagick/`. También lleva las licencias de todo lo incluido ([LICENCIAS.md](LICENCIAS.md)). No debe llevar las carpetas `__pycache__`, porque guardan rutas del PC donde se crearon. Hay que volver a crearlo con cada versión nueva.

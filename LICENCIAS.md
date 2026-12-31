# Licencias de los programas incluidos

`Convertidor-portatil.zip` incluye programas de otros autores, sin modificar. Cada uno conserva su licencia, que está dentro de su carpeta en `motores/`. El convertidor los ejecuta como programas separados, salvo PDFium, que carga como biblioteca.

| Programa | Versión | Licencia | Texto en `motores/` | Código fuente |
|---|---|---|---|---|
| FFmpeg (compilación essentials de gyan.dev) | 9.1 | GPL 3 | `ffmpeg/LICENSE` | [FFmpeg 74e4393595](https://github.com/FFmpeg/FFmpeg/commit/74e4393595) y [gyan.dev](https://www.gyan.dev/ffmpeg/builds/) |
| Pandoc | 3.15 | GPL 2 o posterior | `pandoc/COPYING.rtf` y `COPYRIGHT.txt` | [pandoc 3.15](https://github.com/jgm/pandoc/tree/3.15) |
| Ink/Stitch | 3.3.0 | GPL 3 | `inkstitch/LICENSE`; las fuentes de bordado, en `inkstitch/fonts/` | [inkstitch v3.3.0](https://github.com/inkstitch/inkstitch/tree/v3.3.0) |
| LibreOffice | 26.8.4 | MPL 2.0 y otras | `libreoffice/license.txt`, `LICENSE.html` y `NOTICE` | [LibreOffice 26.8.4](https://download.documentfoundation.org/libreoffice/src/26.8.4/) |
| ImageMagick | 7.1.2-38 | ImageMagick License | `imagemagick/LICENSE.txt` y `NOTICE.txt` | [ImageMagick 7.1.2-38](https://github.com/ImageMagick/ImageMagick/tree/7.1.2-38) |
| PDFium | 162.0.8230.0 | BSD, Apache 2.0 y otras | `pdfium/LICENSE` y `pdfium/licenses/` | [pdfium-binaries](https://github.com/bblanchon/pdfium-binaries) |
| Python | 3.14.11 | PSF | `bordado/LICENSE.txt` | [Python 3.14.11](https://www.python.org/downloads/release/python-31411/) |
| pystitch | 1.0.1 | MIT | `bordado/Lib/pystitch-1.0.1.dist-info/licenses/` | [pystitch 1.0.1](https://pypi.org/project/pystitch/1.0.1/) |

Las bibliotecas de Visual C++ (`vcruntime140.dll`, `vcruntime140_1.dll`, `msvcp140.dll` y `vcomp140.dll`) son de Microsoft y se incluyen como componentes redistribuibles.

Las licencias de las librerías de Rust que forman parte de `Convertidor.exe` están en `LICENCIAS-RUST.txt`, dentro del ZIP.

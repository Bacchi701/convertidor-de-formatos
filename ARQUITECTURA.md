# Convertidor de formatos: arquitectura

Aprobada el 2026-12-23. Describe lo que hay programado.

## Qué debe cumplir

- Convertir archivos entre todos los formatos que tengan una conversión con sentido.
- No corromper nunca un archivo: ni el original ni el resultado.
- No perder calidad cuando el formato de destino lo permita, y avisar cuando no lo permita.
- Funcionar sin internet: los archivos no salen del equipo.

## Partes

```
app (ventana, egui)  ->  nucleo (lógica, sin ventana)  ->  motores (programas externos)
```

- `nucleo`: crate de Rust sin interfaz. Detecta el formato real por su contenido, sabe qué conversiones existen, elige el motor, ejecuta y verifica.
- `app`: crate con la ventana. Conoce al núcleo; el núcleo no la conoce. Dentro, `estado.rs` guarda los datos sin dibujar nada, `trabajador.rs` hace todo lo lento en otro hilo y `vista/` dibuja.
- `motores/`: programas externos, dentro de la carpeta del proyecto. No se instalan en Windows ni van al repositorio.

Sumar un formato es agregar una entrada a la tabla de formatos. Sumar un motor es implementar una interfaz (`Motor`) con dos operaciones: qué convierte y convertir.

## Motores

| Familia | Motor | Ejemplos |
|---|---|---|
| Imágenes | ImageMagick (Q16-HDRI) | PNG, JPG, WebP, TIFF, BMP, GIF, ICO, HEIC, AVIF, PSD |
| Audio y video | FFmpeg | MP4, MKV, WebM, MOV, AVI, GIF, MP3, WAV, FLAC, OGG, M4A |
| Oficina | LibreOffice | DOCX, ODT, RTF, XLSX, ODS, CSV, PPTX, ODP y su paso a PDF |
| Texto y libros | Pandoc | Markdown, HTML, EPUB, DOCX, LaTeX |
| PDF a imagen o texto | PDFium | PDF a PNG, JPG, TXT |
| Bordado | pystitch sobre Python portátil | Abre 43 formatos (PES, DST, JEF, EXP, VP3, HUS, XXX…) y guarda en 10 |
| Imagen a bordado | vtracer separa las formas por color e Ink/Stitch crea las puntadas | PNG, JPG, SVG, AI, PDF a PES, DST, JEF y los demás |
| Imagen a dibujo y corte | vtracer | PNG, JPG, PDF, AI a SVG, EPS, EMF, WMF, ODG, y a DXF y PLT para vinil |
| Dibujo vectorial | LibreOffice Draw y un lector propio de DXF | SVG, EPS, EMF, WMF, ODG; abre además AI, CDR, CMX, DXF, VSDX, PUB |
| Estampado DTF | ImageMagick y PDFium | PNG transparente con su medida real, a 300 ppp o más |
| Comprimidos | libarchive, incluida en Windows (`archiveint.dll`) | ZIP, 7Z, TAR, TAR.GZ, TAR.XZ, RAR (lectura) |

Cuando no hay camino directo, un documento pasa por DOCX o PDF (por ejemplo, Markdown a PDF). Las rutas posibles están en `nucleo/src/conversion.rs`.

## Reglas contra la corrupción y la pérdida de calidad

1. El original se abre solo para leer y nunca se sobrescribe.
2. El resultado se escribe con un nombre temporal, se vuelve a abrir para comprobar que es válido y solo entonces recibe su nombre final. Si algo falla o se cancela, el temporal se borra.
3. Destino sin pérdida (PNG, TIFF, WebP sin pérdida, FLAC): en imágenes se comparan los píxeles del resultado con los del original.
4. Destino con pérdida (JPG, MP3): calidad alta por defecto y aviso visible antes de convertir.
5. Video: si el contenedor de destino admite las pistas, se copian sin recodificar.
6. JPG a PDF: se inserta el JPG original tal cual, sin recomprimir.

## Límites conocidos

- No toda pareja existe: un MP3 no puede ser un DOCX. Esas opciones no se muestran.
- JPG no admite transparencia y siempre pierde algo. Pasar de JPG a PNG no recupera lo perdido.
- PDF a Word da texto editable, pero el diseño puede cambiar.
- LibreOffice tarda varios segundos en arrancar, así que cada documento de Office tarda al menos eso.
- Las imágenes de 16 bits bajan a 8 en WebP, BMP, QOI y TGA. TIFF, PSD y JPEG 2000 no conservan los datos de la cámara. La ventana lo avisa.
- Un SVG se convierte en imagen de tamaño fijo, también al pasar a PDF.
- Se rechazan los comprimidos con enlaces de Linux, para no perderlos sin avisar.
- Sin probar con archivos reales: fotos RAW (DNG, CR2, NEF, ARW), XCF, RAR creados con WinRAR y archivos de varios GB.
- JEF+, JAN, EMB, ART, OFM y PXF son formatos cerrados sin motor libre. El programa explica cómo exportarlos.
- De imagen a bordado sale bien con logos y dibujos de colores planos. Las fotos, los degradados y las letras de menos de 8 mm salen mal. La ventana lo avisa y ofrece una vista previa.
- Densidad del bordado automático: 1,3 a 2 puntadas por mm² de media, con puntos de hasta 7,75. Falta probarlo en tela.
- Los otros 33 formatos de bordado solo se abren: no hay motor libre que los escriba.
- LibreOffice pinta de blanco el fondo de los PDF que crea a partir de un dibujo. La ventana lo avisa.
- De imagen a dibujo vectorial sale bien con logos de colores planos. Una foto queda como manchas de color.
- El SVG creado de una imagen lleva líneas finas bajo las uniones de color, para que no se vean rendijas. Una cortadora podría seguirlas: para cortar, DXF o PLT.
- PLT solo se puede crear.
- EPS solo se puede crear, porque abrirlo exige Ghostscript.
- DXF con sombreados (HATCH), sólidos 3D o formato binario se rechaza, para no entregar un plano incompleto.
- Bordado: comprobado leyendo de nuevo cada archivo, sin probarlo en una máquina. 33 formatos que solo se abren no se probaron con archivos reales. Tampoco CDR, CMX, VSD, VSDX, PUB, CGM, WPG y FH.
- Archivos protegidos con contraseña o DRM quedan fuera.
- Fuera de la primera versión: MOBI/AZW, CAD y modelos 3D.

## Decisiones y porqué

- **Rust con egui.** Encaja con las reglas del proyecto para Rust y da una ventana ligera. Alternativas: Electron pesa mucho más; C# con el compilador incluido en Windows evita descargas, pero ese compilador se quedó en una versión antigua del lenguaje.
- **Motores ya probados en vez de decodificadores propios.** Escribirlos sería la mayor fuente de archivos corruptos.
- **Ink/Stitch en vez de crear las puntadas por cuenta propia.** Ya resuelve relleno, base, remates y recorridos. Se usa sin Inkscape. Necesita la marca de versión en el SVG: sin ella se queda esperando en un diálogo invisible.
- **CSV entre Ink/Stitch y pystitch.** Su PES cambia los colores; el CSV conserva colores, saltos y cortes.
- **El fondo se quita desde los bordes.** El mismo color encerrado en el dibujo sí se borda, para no perder los blancos de un logo.
- **Ancho, colores y fondo los decide la persona.** Una imagen no dice cuánto medirá bordada. Viajan en `Contexto.bordado`.
- **Cada color de vinil se corta aparte y sin solaparse.** Comparten el borde exacto. En DXF cada color es una capa, y en PLT una pluma.
- **La medida del corte la elige la persona** si el original es una imagen; un dibujo conserva la suya.
- **pystitch sin su codificador.** Varios de sus escritores estropean el diseño en silencio (SEW con saltos largos, DST con medidas cambiadas). `bordado.py` prepara las puntadas, y después se relee el archivo y se compara cada punto.
- **Todo dibujo pasa por un SVG recortado.** LibreOffice exporta la página, no el dibujo, y podía cortarlo.
- **DTF no es un formato.** Es un PNG preparado, por eso tiene identificador propio pero extensión `.png`.
- **libarchive en vez de `tar.exe`.** `tar.exe` se cierra con nombres que llevan emojis o chino. Además, así nada se extrae al disco.
- **PDFium y libarchive van dentro del programa.** Son bibliotecas, no ejecutables. Es la excepción a la regla siguiente.
- **Los documentos no son de fiar.** LibreOffice trabaja sin macros ni enlaces externos, Pandoc en modo aislado y FFmpeg sin acceso a internet.
- **Una conversión a la vez.** Los motores ya usan todos los núcleos y LibreOffice no admite dos a la vez con el mismo perfil.
- **Motores como programas separados.** Si uno falla con un archivo dañado, no cierra la ventana. Si el programa se distribuye, hay que cumplir sus licencias (FFmpeg y Pandoc son GPL).

## Pruebas

- `cargo test --workspace` usa los motores reales, incluida la ventana de punta a punta.
- `cargo test -p nucleo --test oficina -- --include-ignored` añade todas las parejas de LibreOffice (unos 10 minutos).
- Las imágenes sin pérdida se comparan píxel a píxel, y el audio sin pérdida muestra a muestra. Esa comprobación también se hace en cada conversión real.

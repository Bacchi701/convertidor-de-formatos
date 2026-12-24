# Convertidor de formatos: arquitectura

Estado: propuesta del 2026-12-23, pendiente de aprobación. Todavía no hay código.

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
- `app`: crate con la ventana. Arrastrar archivos, elegir destino, ver progreso, cancelar. Conoce al núcleo; el núcleo no la conoce.
- `motores/`: programas externos, dentro de la carpeta del proyecto. No se instalan en Windows.

Sumar un formato es agregar una entrada a la tabla de formatos. Sumar un motor es implementar una interfaz (`Motor`) con dos operaciones: qué convierte y convertir.

## Motores

| Familia | Motor | Ejemplos |
|---|---|---|
| Imágenes | ImageMagick (Q16-HDRI) | PNG, JPG, WebP, TIFF, BMP, GIF, ICO, HEIC, AVIF, PSD (lectura) |
| Audio y video | FFmpeg | MP4, MKV, WebM, MOV, AVI, GIF, MP3, WAV, FLAC, OGG, M4A |
| Oficina | LibreOffice | DOCX, ODT, RTF, XLSX, ODS, CSV, PPTX, ODP y su paso a PDF |
| Texto y libros | Pandoc | Markdown, HTML, EPUB, DOCX, LaTeX |
| PDF a imagen o texto | PDFium | PDF a PNG, JPG, TXT |
| Comprimidos | `tar.exe` de Windows | ZIP, 7Z, TAR, TAR.GZ |

Las listas exactas se confirman con pruebas sobre los programas descargados. La ventana solo ofrecerá conversiones que pasen esas pruebas.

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
- Archivos protegidos con contraseña o DRM quedan fuera.
- Fuera de la primera versión: MOBI/AZW, CAD y modelos 3D.

## Decisiones y porqué

- **Rust con egui.** Encaja con las reglas del proyecto para Rust y da una ventana ligera. Alternativas: Electron pesa mucho más; C# con el compilador incluido en Windows evita descargas, pero ese compilador se quedó en una versión antigua del lenguaje.
- **Motores ya probados en vez de decodificadores propios.** Escribirlos sería la mayor fuente de archivos corruptos.
- **Motores como programas separados.** Si uno falla con un archivo dañado, no cierra la ventana. Si el programa se distribuye, hay que cumplir sus licencias (FFmpeg y Pandoc son GPL).

## Pruebas

- Núcleo: pruebas automáticas de detección, tabla de conversiones, nombres de salida y limpieza de temporales.
- Conversiones: una prueba real por cada pareja ofrecida, que vuelve a abrir el resultado.
- Imágenes sin pérdida: comparación píxel a píxel.

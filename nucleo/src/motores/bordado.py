"""Convierte un bordado en otro o en un dibujo SVG.

Uso: bordado.py <formato de origen> <formato de destino> <entrada> <salida>
Salidas: 0 bien, 2 archivo dañado, 3 el destino no puede guardarlo (mensaje en stdout),
4 el resultado no coincide con el original.

pystitch solo lee y escribe bytes. Lo que se le da para escribir se prepara aquí (sin su
codificador, que añade y mueve puntadas) porque varios escritores estropean en silencio lo que
no les cabe.
"""
import importlib
import io
import math
import os
import re
import sys
import threading

sys.path.insert(0, os.path.join(os.path.dirname(sys.executable), "Lib"))

from pystitch.EmbConstant import (COLOR_BREAK, COLOR_CHANGE, COMMAND_MASK, END, JUMP,  # noqa: E402
                                  NEEDLE_SET, SEQUIN_EJECT, SEQUIN_MODE, STITCH, STOP, TRIM)
from pystitch.EmbFunctions import decode_embroidery_command, encode_thread_change  # noqa: E402
from pystitch.EmbPattern import EmbPattern  # noqa: E402
from pystitch.EmbThread import EmbThread  # noqa: E402

LECTORES = {
    "pes": "Pes", "dst": "Dst", "jef": "Jef", "exp": "Exp", "vp3": "Vp3", "xxx": "Xxx", "sew": "Sew",
    "pec": "Pec", "u01": "U01", "tbf": "Tbf", "qcc": "Qcc", "hus": "Hus", "shv": "Shv", "jpx": "Jpx",
    "phb": "Phb", "phc": "Phc", "pmv": "Pmv", "pcs": "Pcs", "pcd": "Pcd", "pcq": "Pcq", "pcm": "Pcm",
    "ksm": "Ksm", "spx": "Spx", "max": "Max", "emd": "Emd", "dsb": "Dsb", "dsz": "Dsz", "z00": "Zxy",
    "dat": "Dat", "tap": "Tap", "100": "A100", "10o": "A10o", "bro": "Bro", "e00": "Exy", "f00": "Fxy",
    "gt": "Gt", "inb": "Inb", "mit": "Mit", "new": "New", "stc": "Stc", "stx": "Stx", "zhs": "Zhs",
    "iqp": "Iqp",
    # Lo que entrega Ink/Stitch al digitalizar: no es un formato que la persona pueda elegir.
    "csv": "Csv",
}
# Mayor avance por eje, en décimas de milímetro, que cada formato guarda sin estropearlo:
# (puntada, salto). XXX interpreta 124 como salto y DST no pasa de 121.
LIMITES = {
    "pes": (2047, 2047), "pec": (2047, 2047), "dst": (121, 121), "jef": (127, 127), "exp": (127, 127),
    "vp3": (255, 3200), "xxx": (123, 123), "sew": (127, 127), "u01": (127, 127), "tbf": (127, 127),
}
MAX_BLOQUES = {"sew": 12, "xxx": 21, "pes": 255, "pec": 255, "vp3": 255, "jef": 255, "tbf": 256}
MAX_AGUJAS_TBF = 15
COLORES_EXACTOS = ("pes", "vp3", "xxx", "tbf")
# Hilos bien distintos entre sí, para los formatos que no guardan colores.
PALETA = (0x1F4E9E, 0xD7263D, 0x1B8A5A, 0xF29E02, 0x6A3D9A, 0x00A6C8, 0x8C564B, 0xE05FA0,
          0x2F2F2F, 0x9ACD32, 0xFF6B35, 0x7F8C8D)
MAX_ARCHIVO = 16 * 1024 * 1024
MAX_LADO = 20000  # 2 m


class Danado(Exception):
    pass


class NoCabe(Exception):
    pass


class Distinto(Exception):
    pass


def exigir(condicion, detalle):
    if not condicion:
        raise Danado(detalle)


def entero(datos, pos, largo=4, orden="little"):
    exigir(pos >= 0 and pos + largo <= len(datos), "el archivo está cortado")
    return int.from_bytes(datos[pos:pos + largo], orden)


# ---------------------------------------------------------------- comprobaciones previas
# Muchos lectores aceptan un archivo cortado sin quejarse: aquí se exige lo que el formato declara.

def con_fin(datos, inicio, es_fin):
    exigir(any(es_fin(datos[i:i + 3]) for i in range(inicio, len(datos) - 2, 3)), "falta la marca de fin")


def revisar_bloque_pec(datos, inicio):
    bloque = inicio + 512
    largo = entero(datos, bloque + 2, 3)
    exigir(largo > 20 and bloque + largo <= len(datos), "el bloque de puntadas está cortado")
    exigir(0xFF in datos[bloque + largo - 16:bloque + largo], "el bloque de puntadas no termina")


def revisar_pares(datos, inicio, controles, fin=None):
    """Recorre registros de 2 bytes, con escape 0x80 de 4."""
    i = inicio
    while i < len(datos):
        exigir(i + 2 <= len(datos), "registro a medias")
        if datos[i] != 0x80:
            i += 2
            continue
        c = datos[i + 1]
        if c == fin:
            return
        exigir(c in controles and i + 4 <= len(datos), "registro desconocido")
        i += 4
    exigir(fin is None, "falta la marca de fin")


def revisar(formato, d):
    if formato == "pes":
        exigir(d[:4] == b"#PES" or d[:4] == b"#PEC", "no es PES")
        revisar_bloque_pec(d, entero(d, 8) if d[:4] == b"#PES" else 8)
    elif formato == "pec":
        exigir(d[:4] == b"#PEC", "no es PEC")
        revisar_bloque_pec(d, 8)
    elif formato == "dst":
        exigir(d[:3] == b"LA:", "no es DST")
        con_fin(d, 512, lambda r: r[2] & 0xF3 == 0xF3)
    elif formato in ("tap", "e00"):
        con_fin(d, 0 if formato == "tap" else 256, lambda r: r[2] & 0xF3 == 0xF3)
    elif formato in ("dsb",):
        con_fin(d, 512, lambda r: r[0] == 0xF8)
    elif formato == "u01":
        con_fin(d, 256, lambda r: r[0] & 0x1F == 0x18)
    elif formato == "tbf":
        con_fin(d, 0x600, lambda r: r[2] == 0x8F)
    elif formato == "jef":
        inicio, colores = entero(d, 0), entero(d, 24)
        exigir(0 < colores <= 1000 and 116 + colores * 8 <= inicio < len(d), "cabecera JEF imposible")
        revisar_pares(d, inicio, (1, 2), fin=0x10)
    elif formato == "exp":
        revisar_pares(d, 0, (1, 2, 4, 0x80))
    elif formato == "sew":
        colores = entero(d, 0, 2)
        exigir(len(d) > 0x1D78 and colores <= 64, "cabecera SEW imposible")
        # Se comprueba la marca de fin solo si la trae: no consta que todos los SEW la lleven.
        if d[-2:] == b"\x80\x10":
            revisar_pares(d, 0x1D78, (1, 2, 4), fin=0x10)
        else:
            revisar_pares(d, 0x1D78, (1, 2, 4, 0x10))
    elif formato == "vp3":
        exigir(d[:5] == b"%vsm%", "no es VP3")
        p = 8 + entero(d, 6, 2, "big") + 3
        exigir(p + 4 + entero(d, p, 4, "big") <= len(d), "el archivo está cortado")
    elif formato == "xxx":
        fin = entero(d, 0xFC)
        exigir(0x100 <= fin <= len(d) - 4 and d[fin] == 0x7F, "falta la marca de fin")
        exigir(fin + 6 + 4 * entero(d, 0x27, 2) <= len(d), "faltan los colores")
    elif formato == "hus":
        exigir(d[:4] in (b"\x5b\xaf\xc8\x00", b"\x5d\xfc\xc8\x00"), "no es HUS")
        a, b, c = entero(d, 20), entero(d, 24), entero(d, 28)
        exigir(0 < a <= b <= c <= len(d), "posiciones imposibles")
        exigir(entero(d, 4) <= 1000000 and entero(d, 8) <= 256, "cantidades imposibles")
    elif formato in ("phb", "phc"):
        exigir(d[:4] == b"#" + formato.upper().encode(), "no es " + formato.upper())
    elif formato == "shv":
        exigir(d.startswith(b"Embroidery disk"), "no es SHV")
    elif formato == "iqp":
        exigir(d.startswith(b"StitchV2"), "no es IQP")
    elif formato in ("pcs", "pcd", "pcq"):
        exigir(len(d) > 4 and d[0] == 0x32 and d[1] <= 3 and entero(d, 2, 2) <= 256, "cabecera PC imposible")
    elif formato == "emd":
        exigir(b"\x80\xfd" in d[0x30:], "falta la marca de fin")
    elif formato == "mit":
        conocidos = sum(((d[i] & 0x60) >> 3 | (d[i + 1] & 0x60) >> 5) in (0, 4, 5, 7, 8, 12)
                        for i in range(0, len(d) - 1, 2))
        exigir(conocidos >= 0.95 * (len(d) // 2), "no parece un bordado MIT")
    elif formato == "new":
        conocidos = sum(d[i] & 0x1F in (0, 1, 2, 3, 0x11) for i in range(4, len(d), 3))
        exigir(conocidos >= 0.95 * len(range(4, len(d), 3)), "no parece un bordado NEW")
    elif formato == "qcc":
        lineas = [x for x in d.decode("latin-1").splitlines() if x.strip()]
        puntos = sum(1 for x in lineas if len(re.findall(r"[XY][-+]?\d+\.\d*", x)) == 2)
        exigir(puntos >= 2 and puntos * 2 >= len(lineas), "no contiene un recorrido de acolchado")


# Lectores que paran en el primer byte que no entienden y devuelven lo leído como si nada.
HASTA_EL_FINAL = ("exp", "bro", "dat", "dsb", "dsz", "z00", "e00", "f00", "gt", "inb", "ksm", "mit", "emd",
                  "stc", "tap", "10o", "100", "new", "sew", "pcs", "pcd", "pcq", "pcm", "u01")


# Formatos que se reconocen por su contenido, o cuyas líneas son largas por naturaleza.
CON_FIRMA = ("pes", "pec", "dst", "vp3", "hus", "phb", "phc", "shv", "iqp", "qcc", "max", "csv")


# ---------------------------------------------------------------- lectura

class Bloque:
    def __init__(self, hilo):
        self.hilo = hilo
        # ("S", x, y, ox, oy): aguja en (x, y) viniendo de (ox, oy). ("J", x, y). ("T",).
        self.pasos = []

    def puntos(self):
        return [p for p in self.pasos if p[0] == "S"]


class Diseno:
    def __init__(self, bloques, lentejuelas, nombre):
        self.bloques = bloques
        self.lentejuelas = lentejuelas
        self.nombre = nombre


def ascii_corto(texto, largo):
    # Varios escritores cuentan letras y escriben bytes: una tilde descuadra el archivo.
    return "".join(c for c in str(texto or "") if " " <= c <= "~")[:largo]


def copiar_hilo(hilo, color_libre):
    n = EmbThread()
    if hilo is None:
        n.color = color_libre
    else:
        n.color = hilo.color & 0xFFFFFF
        n.description = ascii_corto(hilo.description, 60) or None
        n.catalog_number = ascii_corto(hilo.catalog_number, 20) or None
        n.brand = ascii_corto(hilo.brand, 30) or None
        n.chart = ascii_corto(hilo.chart, 30) or None
    return n


def leer(formato, ruta, estricto):
    """`estricto` añade las pruebas de plausibilidad para archivos que vienen de fuera."""
    exigir(os.path.getsize(ruta) <= MAX_ARCHIVO, "demasiado grande para ser un bordado")
    with open(ruta, "rb") as f:
        datos = f.read()
    revisar(formato, datos)
    lector = importlib.import_module("pystitch.%sReader" % LECTORES[formato])
    patron = EmbPattern()
    # El lector DAT llama a un método que no existe; sin esto fallaría con cualquier cambio de aguja.
    patron.needle_out = patron.needle_change
    if formato in ("qcc", "csv"):
        flujo = io.StringIO(datos.decode("utf-8", "ignore"))
    else:
        flujo = io.BytesIO(datos)
    lector.read(flujo, patron, None)
    if estricto and formato in HASTA_EL_FINAL:
        resto = datos[flujo.tell():]
        exigir(len(resto) <= min(128, len(datos) // 20) or not resto.strip(b"\x00\x1a\x20\xff"), "hay datos que no se entienden")
    d = ordenar(formato, patron)
    if estricto and formato not in CON_FIRMA:
        ordenes = sum(o[2] & COMMAND_MASK != END for o in patron.stitches)
        agujas = sum(len(b.puntos()) for b in d.bloques)
        exigir(agujas * 2 >= ordenes, "casi todo son órdenes sin puntadas")
    revisar_diseno(formato, d, estricto)
    return d


def ordenar(formato, patron):
    """Pasa lo que devuelve pystitch a bloques de color con posiciones enteras."""
    hilos = [] if formato == "jpx" else patron.threadlist  # JPX trae colores al azar
    bloques, pasos = [], []
    indice, aguja = 0, None
    x = y = 0
    lentejuelas = False

    def cerrar():
        if any(p[0] == "S" for p in pasos):
            # Los saltos del final pasan al color siguiente: el cambio de color no guarda posición,
            # y con saltos delante VP3 desplaza el resto y PEC clava la aguja de más.
            ultimo = max(i for i, p in enumerate(pasos) if p[0] == "S")
            saltos = [p for p in pasos[ultimo + 1:] if p[0] == "J"]
            n = indice if aguja is None else aguja - 1
            hilo = hilos[n] if 0 <= n < len(hilos) else None
            bloques.append(Bloque(copiar_hilo(hilo, PALETA[n % len(PALETA)])))
            bloques[-1].pasos = pasos[:ultimo + 1] + [p for p in pasos[ultimo + 1:] if p[0] != "J"]
            pasos[:] = saltos

    for px, py, orden in patron.stitches:
        que = orden & COMMAND_MASK
        exigir(math.isfinite(px) and math.isfinite(py) and abs(px) < 1e7 and abs(py) < 1e7,
               "coordenadas imposibles")
        px, py = int(round(px)), int(round(py))
        if que == STITCH:
            # En VP3 los saltos se guardan como puntadas larguísimas: si se partieran al pasar a
            # otro formato, la aguja agujerearía la tela por donde no debe.
            if formato == "vp3" and max(abs(px - x), abs(py - y)) > 127:
                pasos.append(("J", px, py))
                x, y = px, py
            pasos.append(("S", px, py, x, y))
        elif que == JUMP:
            # El lector QCC salta antes de cada punto, pero en acolchado el hilo es continuo.
            if formato == "qcc" and (bloques or any(p[0] == "S" for p in pasos)):
                continue
            pasos.append(("J", px, py))
        elif que == TRIM:
            pasos.append(("T",))
        elif que in (COLOR_CHANGE, STOP, COLOR_BREAK):
            cerrar()
            if que != STOP:
                indice += 1
        elif que == NEEDLE_SET:
            cerrar()
            aguja = decode_embroidery_command(orden)[2]
            if aguja == 0:
                aguja = None
        elif que == END:
            break
        elif que in (SEQUIN_EJECT, SEQUIN_MODE):
            lentejuelas = True
            continue
        else:
            continue
        x, y = px, py
    cerrar()
    return Diseno(bloques, lentejuelas, ascii_corto(patron.extras.get("name"), 16))


def caja(puntos):
    xs = [p[0] for p in puntos]
    ys = [p[1] for p in puntos]
    return min(xs), min(ys), max(xs), max(ys)


def revisar_diseno(formato, d, estricto):
    puntos = [p[1:3] for b in d.bloques for p in b.puntos()]
    exigir(len(puntos) >= 2, "no tiene puntadas")
    a, b, c, e = caja(puntos)
    exigir(c - a <= MAX_LADO and e - b <= MAX_LADO, "mide más de dos metros")
    exigir(c > a or e > b, "todas las puntadas caen en el mismo punto")
    if not estricto or formato in CON_FIRMA:
        return
    # Sin firma que lo identifique, un archivo cualquiera se "lee" como garabatos: puntadas muy
    # largas y de tamaños dispares, algo que ningún bordado tiene.
    largos = sorted(math.dist(p[1:3], p[3:5]) for bl in d.bloques for p in bl.puntos() if p[1:3] != p[3:5])
    if len(largos) >= 20:
        n = len(largos)
        exigir(not (largos[n // 2] > 85 and largos[n * 9 // 10] - largos[n // 10] > 60),
               "las puntadas no tienen forma de bordado")


# ---------------------------------------------------------------- escritura

def trozos(x0, y0, x1, y1, maximo):
    """Puntos sobre la recta, ninguno a más de `maximo` del anterior en cada eje."""
    n = max(1, -(-max(abs(x1 - x0), abs(y1 - y0)) // maximo))
    for k in range(1, n + 1):
        yield x0 + round((x1 - x0) * k / n), y0 + round((y1 - y0) * k / n)


def codificar(d, formato):
    maxima, salto_maximo = LIMITES[formato]
    bloques = d.bloques
    if len(bloques) > MAX_BLOQUES.get(formato, 10000):
        raise NoCabe("El formato %s admite como máximo %d cambios de colores y este diseño tiene %d."
                     % (formato.upper(), MAX_BLOQUES[formato], len(bloques)))
    if d.lentejuelas:
        raise NoCabe("Este diseño usa lentejuelas y no puedo conservarlas en otro formato.")

    # El viaje desde el origen hasta la primera puntada y el de vuelta al final solo colocan el
    # carro: no forman parte del diseño ni deben contar para su tamaño.
    primero = bloques[0].pasos
    antes = next(i for i, p in enumerate(primero) if p[0] == "S")
    llegada = [p for p in primero[:antes] if p[0] == "J"][-1:]
    primero[:antes] = llegada
    ultimos = bloques[-1].pasos
    while ultimos[-1][0] == "J":
        ultimos.pop()

    a, b, c, e = caja([p[1:3] for bl in bloques for p in bl.pasos if p[0] != "T"])
    if formato in ("pes", "pec") and max(c - a, e - b) > 4000:
        raise NoCabe("El diseño mide más de 40 cm y no cabe en el formato %s." % formato.upper())
    dx = dy = 0
    # Solo se traslada todo el conjunto, y únicamente si la cabecera del formato lo necesita.
    if formato == "jef" or not (a <= 0 <= c and b <= 0 <= e) or max(-a, -b, c, e) > 2000:
        dx, dy = -((a + c) // 2), -((b + e) // 2)

    patron = EmbPattern()
    patron.extras["name"] = d.nombre or "Bordado"
    salida = patron.stitches
    pos = [0, 0]
    saltando = True

    def poner(orden, x=None, y=None):
        if x is not None:
            pos[0], pos[1] = x, y
        salida.append([pos[0], pos[1], orden])

    def saltar(x, y):
        nonlocal saltando
        if (x, y) != tuple(pos):
            for q in trozos(pos[0], pos[1], x, y, salto_maximo):
                poner(JUMP, *q)
            saltando = True

    colores = []
    for bl in bloques:
        if bl.hilo.color not in colores:
            colores.append(bl.hilo.color)
    if formato == "tbf":
        if len(colores) > MAX_AGUJAS_TBF:
            raise NoCabe("El formato TBF admite como máximo %d colores." % MAX_AGUJAS_TBF)
        patron.threadlist = [next(bl.hilo for bl in bloques if bl.hilo.color == k) for k in colores]
    elif formato == "sew":
        from pystitch.EmbThreadSew import get_thread_set
        carta = get_thread_set()
        carta[0] = None
        for bl in bloques:
            # El escritor SEW se salta los hilos sin número y descuadra la lista.
            patron.threadlist.append(carta[bl.hilo.find_nearest_color_index(carta)])
    else:
        patron.threadlist = [bl.hilo for bl in bloques]

    if formato == "exp":
        # Así el archivo empieza siempre por un salto y no por bytes que parezcan otra cosa.
        poner(JUMP)
    for i, bl in enumerate(bloques):
        if formato in ("u01", "tbf"):
            aguja = colores.index(bl.hilo.color) % 14 + 1 if formato == "u01" else colores.index(bl.hilo.color) + 1
            poner(encode_thread_change(NEEDLE_SET, None, aguja))
        elif i:
            # El cambio no guarda posición: va donde quedó la aguja y los saltos, después.
            poner(COLOR_CHANGE)
        for paso in bl.pasos:
            if paso[0] == "J":
                saltar(paso[1] + dx, paso[2] + dy)
            elif paso[0] == "T":
                if formato == "dst":
                    # Tajima corta el hilo con tres saltos que se anulan; escritos aquí, la cuenta
                    # de la cabecera sale bien.
                    x, y = pos
                    for q in ((x + 2, y + 2), (x - 2, y - 2), (x, y)):
                        poner(JUMP, *q)
                elif formato == "jef":
                    poner(JUMP)
                elif formato != "pec" and formato != "pes":
                    poner(TRIM)
            else:
                for q in trozos(pos[0], pos[1], paso[1] + dx, paso[2] + dy, maxima):
                    if formato in ("pes", "pec") and saltando and q[0] != pos[0] and q[1] != pos[1]:
                        # Tras un salto en diagonal, el escritor PEC clavaría la aguja de más.
                        saltar(q[0], pos[1])
                    poner(STITCH, *q)
                    saltando = False

    if formato == "vp3":
        # El centro debe ser un número entero o el lector desplaza cada color una décima. Los
        # saltos no se guardan en VP3, pero sí cuentan para el tamaño.
        a, b, c, e = caja(salida)
        if (c - a) % 2:
            saltar(c + 1, pos[1])
        if (e - b) % 2:
            saltar(pos[0], e + 1)
    poner(END)
    return patron


def escribir(d, formato, ruta):
    patron = codificar(d, formato)
    escritor = importlib.import_module("pystitch.%sWriter" % LECTORES[formato])
    EmbPattern.write_embroidery(escritor, patron, ruta, {"encode": False, "version": "6"})
    if formato in ("dst", "tbf"):
        corregir_cabecera(ruta)


def corregir_cabecera(ruta):
    """pystitch escribe intercambiadas las medidas de arriba y abajo (+Y y -Y) de DST y TBF."""
    with open(ruta, "r+b") as f:
        d = bytearray(f.read())
        mas, menos = d.index(b"+Y:") + 3, d.index(b"-Y:") + 3
        d[mas:mas + 5], d[menos:menos + 5] = d[menos:menos + 5], d[mas:mas + 5]
        f.seek(0)
        f.write(d)


# ---------------------------------------------------------------- comprobación

def normalizados(d):
    a, b, _, _ = caja([p[1:3] for bl in d.bloques for p in bl.puntos()])
    return [[(p[1] - a, p[2] - b, p[3] - a, p[4] - b) for p in bl.puntos()] for bl in d.bloques]


def comprobar(original, formato, ruta):
    """Vuelve a leer lo escrito: mismas penetraciones en el mismo orden, salvo las que parten una
    puntada demasiado larga, mismos bloques y, si el formato los guarda, mismos colores."""
    try:
        leido = leer(formato, ruta, estricto=False)
    except Exception as e:
        raise Distinto("no se puede volver a leer: %r" % e)
    if len(leido.bloques) != len(original.bloques):
        raise Distinto("colores: %d bloques en vez de %d" % (len(leido.bloques), len(original.bloques)))
    if formato in COLORES_EXACTOS:
        for x, y in zip(original.bloques, leido.bloques):
            if x.hilo.color != y.hilo.color:
                raise Distinto("color %06x en vez de %06x" % (y.hilo.color, x.hilo.color))
    maxima = LIMITES[formato][0]

    def igual(p, q):
        return abs(p[0] - q[0]) <= 1 and abs(p[1] - q[1]) <= 1

    for n, (antes, despues) in enumerate(zip(normalizados(original), normalizados(leido))):
        j = 0
        for x, y, ox, oy in antes:
            largo = max(abs(x - ox), abs(y - oy))
            while j < len(despues) and not igual(despues[j], (x, y)):
                px, py = despues[j][:2]
                lejos = abs((x - ox) * (py - oy) - (y - oy) * (px - ox)) / max(1.0, math.hypot(x - ox, y - oy))
                dentro = min(ox, x) - 1 <= px <= max(ox, x) + 1 and min(oy, y) - 1 <= py <= max(oy, y) + 1
                if largo <= maxima or lejos > 1 or not dentro:
                    raise Distinto("bloque %d: puntada de más en %s" % (n, (px, py)))
                j += 1
            if j == len(despues):
                raise Distinto("bloque %d: falta la puntada %s" % (n, (x, y)))
            j += 1
        if j != len(despues):
            raise Distinto("bloque %d: sobran %d puntadas" % (n, len(despues) - j))


# ---------------------------------------------------------------- dibujo

def svg(d, ruta):
    margen = 20  # 2 mm
    a, b, c, e = caja([p[1:3] for bl in d.bloques for p in bl.puntos()])
    ancho, alto = c - a + 2 * margen, e - b + 2 * margen
    s = ['<?xml version="1.0" encoding="UTF-8"?>\n<svg xmlns="http://www.w3.org/2000/svg" width="%gmm" '
         'height="%gmm" viewBox="0 0 %d %d" fill="none" stroke-width="4" stroke-linecap="round" '
         'stroke-linejoin="round">\n' % (ancho / 10, alto / 10, ancho, alto)]
    dx, dy = margen - a, margen - b
    for bl in d.bloques:
        trazo = []

        def cerrar():
            if trazo:
                if len(trazo) == 1:
                    trazo.append(trazo[0])
                s.append('<path stroke="#%06x" d="M%sL%s"/>\n' % (bl.hilo.color, trazo[0], " ".join(trazo[1:])))
                trazo.clear()

        for paso in bl.pasos:
            if paso[0] != "S":
                cerrar()
                continue
            trazo.append("%d %d" % (paso[1] + dx, paso[2] + dy))
            # Trazos cortos: los dibujantes de SVG se arrastran con un camino de 100 000 puntos.
            if len(trazo) >= 500:
                ultimo = trazo[-1]
                cerrar()
                trazo.append(ultimo)
        cerrar()
    s.append("</svg>\n")
    with open(ruta, "w", encoding="utf-8", newline="\n") as f:
        f.write("".join(s))


def principal():
    de, a, entrada, salida = sys.argv[1:]
    # Ningún bordado real tarda tanto: un lector atascado no puede quedarse para siempre.
    reloj = threading.Timer(120, os._exit, (2,))
    reloj.daemon = True
    reloj.start()
    try:
        diseno = leer(de, entrada, estricto=True)
    except Exception as e:  # los lectores fallan de muchas maneras ante basura
        print("%s: %r" % (de, e), file=sys.stderr)
        return 2
    try:
        if a == "svg":
            svg(diseno, salida)
        else:
            escribir(diseno, a, salida)
            comprobar(diseno, a, salida)
    except NoCabe as e:
        print(e)
        return 3
    except Distinto as e:
        print(e, file=sys.stderr)
        return 4
    return 0


if __name__ == "__main__":
    sys.exit(principal())

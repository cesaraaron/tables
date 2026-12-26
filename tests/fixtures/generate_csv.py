"""Regenerates sample.csv and sample-ansi.csv here. Pure stdlib.

sample.csv is Excel's UTF-8 flavour: BOM, CRLF, quoted fields (a comma and a
grouped number inside quotes, a doubled quote). sample-ansi.csv is the older
Excel flavour: semicolon-separated (comma is the decimal separator) in
Windows-1252, where accented letters are single bytes."""
import os

OUT = os.path.dirname(os.path.abspath(__file__))

csv = (
    'Name,Amount,When,Note\r\n'
    '"Doe, Jane","1,200",2024-01-02,"said ""hi"""\r\n'
    '"Smith, John",3.5,2024-01-03,plain\r\n'
)
with open(os.path.join(OUT, "sample.csv"), "wb") as f:
    f.write(b"\xef\xbb\xbf" + csv.encode("utf-8"))

ansi = "Nombre;Monto\r\nJosé;250\r\nMaría;1000\r\n"
with open(os.path.join(OUT, "sample-ansi.csv"), "wb") as f:
    f.write(ansi.encode("cp1252"))

for name in ("sample.csv", "sample-ansi.csv"):
    print(name, os.path.getsize(os.path.join(OUT, name)), "bytes")

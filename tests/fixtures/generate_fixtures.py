"""Regenerates sample.xlsx/.xls/.ods here (sample.xlsb: generate_xlsb.py).
Needs: pip install openpyxl xlwt odfpy olefile
The same two-sheet workbook in each format: numbers, booleans, text that looks
like numbers/dates/formulas, a real date, a same-sheet SUM formula and a
cross-sheet formula with cached value 99 (patched in, as no writer here
calculates formulas)."""
import datetime, struct, zipfile, io, os, shutil

OUT = os.path.dirname(os.path.abspath(__file__))
os.makedirs(OUT, exist_ok=True)

# ---------- XLSX via openpyxl ----------
import openpyxl
wb = openpyxl.Workbook()
ws = wb.active
ws.title = "Data Sheet"
ws["A1"] = "Item"; ws["B1"] = "Value"
ws["A2"] = 42
ws["B2"] = 3.5
ws["C2"] = True
ws["D2"] = "007"
ws["E2"] = "$5"
ws["F2"] = "10%"
ws["G2"] = "2024-01-02"
ws["H2"] = "=1+1"
ws["H2"].data_type = "s"   # literal text, not a formula
ws["A3"] = datetime.datetime(2024, 1, 2)
ws["A3"].number_format = "YYYY-MM-DD"
ws["B3"] = "=SUM(A2:B2)"
ws["C3"] = "=Second!A1"
ws2 = wb.create_sheet("Second")
ws2["A1"] = "Other sheet"
xlsx_path = os.path.join(OUT, "sample.xlsx")
wb.save(xlsx_path)

# Patch cached value 99 into the cross-sheet formula cell (openpyxl writes none).
raw = open(xlsx_path, "rb").read()
zin = zipfile.ZipFile(io.BytesIO(raw))
buf = io.BytesIO()
zout = zipfile.ZipFile(buf, "w", zipfile.ZIP_DEFLATED)
patched = False
for item in zin.infolist():
    data = zin.read(item.filename)
    if item.filename == "xl/worksheets/sheet1.xml":
        needle = b"<f>Second!A1</f><v /></c>"
        if needle in data:
            data = data.replace(needle, b"<f>Second!A1</f><v>99</v></c>")
            patched = True
        else:
            # show context for debugging
            idx = data.find(b"Second!A1")
            print("sheet1.xml around cross formula:", data[max(0,idx-60):idx+120])
    zout.writestr(item, data)
zout.close()
print("xlsx cached patched:", patched)
open(xlsx_path, "wb").write(buf.getvalue())

# ---------- XLS via xlwt ----------
import xlwt
wb = xlwt.Workbook(encoding="utf-8")
ws = wb.add_sheet("Data Sheet")
ws.write(0, 0, "Item"); ws.write(0, 1, "Value")
ws.write(1, 0, 42)
ws.write(1, 1, 3.5)
ws.write(1, 2, True)
ws.write(1, 3, "007")
ws.write(1, 4, "$5")
ws.write(1, 5, "10%")
ws.write(1, 6, "2024-01-02")
ws.write(1, 7, "=1+1")
date_style = xlwt.XFStyle()
date_style.num_format_str = "YYYY-MM-DD"
ws.write(2, 0, datetime.date(2024, 1, 2), date_style)
ws.write(2, 1, xlwt.Formula("SUM(A2:B2)"))
ws2 = wb.add_sheet("Second")
ws2.write(0, 0, "Other sheet")
ws.write(2, 2, xlwt.Formula("Second!A1"))
xls_path = os.path.join(OUT, "sample.xls")
wb.save(xls_path)

# Patch cached result of the C3 formula record (row 2, col 2) to 99. The .xls
# is an OLE compound file; work on the Workbook stream and splice the record's
# bytes back into the file (the record lies within one sector).
import olefile
ole = olefile.OleFileIO(xls_path)
stream = bytearray(ole.openstream("Workbook").read())
ole.close()
i = 0
patched = False
while i + 4 <= len(stream):
    rec_id, rec_len = struct.unpack_from("<HH", stream, i)
    if rec_id == 0x0006 and rec_len >= 14:  # FORMULA
        row, col = struct.unpack_from("<HH", stream, i + 4)
        if row == 2 and col == 2:
            window = bytes(stream[i:i + 32])
            struct.pack_into("<d", stream, i + 10, 99.0)
            patched_window = bytes(stream[i:i + 32])
            data = bytearray(open(xls_path, "rb").read())
            at = data.find(window)
            assert at >= 0, "formula record window not found in OLE file"
            data[at:at + len(patched_window)] = patched_window
            open(xls_path, "wb").write(bytes(data))
            patched = True
    i += 4 + rec_len
print("xls cached patched:", patched)

# ---------- ODS via odfpy ----------
from odf.opendocument import OpenDocumentSpreadsheet
from odf.table import Table, TableRow, TableCell
from odf.text import P

def cell(value=None, valuetype=None, extra=None, text=None):
    attrs = {}
    if valuetype: attrs["valuetype"] = valuetype
    if extra: attrs.update(extra)
    c = TableCell(attributes=attrs)
    if text is not None:
        c.addElement(P(text=text))
    elif value is not None:
        c.addElement(P(text=str(value)))
    return c

doc = OpenDocumentSpreadsheet()
table = Table(name="Data Sheet")
def row(cells):
    r = TableRow()
    for c in cells: r.addElement(c)
    return r

table.addElement(row([cell(text="Item"), cell(text="Value")]))
table.addElement(row([
    cell(valuetype="float", extra={"value": "42"}, text="42"),
    cell(valuetype="float", extra={"value": "3.5"}, text="3.5"),
    cell(valuetype="boolean", extra={"booleanvalue": "true"}, text="TRUE"),
    cell(valuetype="string", text="007"),
    cell(valuetype="string", text="$5"),
    cell(valuetype="string", text="10%"),
    cell(valuetype="string", text="2024-01-02"),
    cell(valuetype="string", text="=1+1"),
]))
table.addElement(row([
    cell(valuetype="date", extra={"datevalue": "2024-01-02"}, text="2024-01-02"),
    cell(valuetype="float", extra={"value": "45.5", "formula": "of:=SUM([.A2:.B2])"}, text="45.5"),
    cell(valuetype="float", extra={"value": "99", "formula": "of:=Second.A1"}, text="99"),
]))
doc.spreadsheet.addElement(table)

table2 = Table(name="Second")
table2.addElement(row([cell(valuetype="string", text="Other sheet")]))
doc.spreadsheet.addElement(table2)
ods_path = os.path.join(OUT, "sample.ods")
doc.save(ods_path)

for f in sorted(os.listdir(OUT)):
    p = os.path.join(OUT, f)
    print(f, os.path.getsize(p), "bytes")

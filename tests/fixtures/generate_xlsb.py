"""Regenerates sample.xlsb here: a minimal binary workbook (BIFF12 records:
inline strings, RK/real/bool cells, a SUM formula and a cross-sheet formula
with cached value 99) in the same layout as the other sample.* fixtures.
Pure stdlib."""
import struct, zipfile, datetime, os

OUT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "sample.xlsb")

def varint(n):
    out = bytearray()
    while True:
        b = n & 0x7F
        n >>= 7
        if n:
            out.append(b | 0x80)
        else:
            out.append(b)
            return bytes(out)

def rec(typ, payload=b""):
    return varint(typ) + varint(len(payload)) + payload

def wide(s):
    return struct.pack("<I", len(s)) + s.encode("utf-16-le")

def cell(col, style=0):
    return struct.pack("<II", col, style)

def row_hdr(row, last_col=8):
    return rec(0x0000, struct.pack("<IIII", row, 0, last_col, 0))

def cell_real(col, value, style=0):
    return rec(0x0005, cell(col, style) + struct.pack("<d", value))

def cell_rk_int(col, value, style=0):
    return rec(0x0002, cell(col, style) + struct.pack("<I", ((value << 2) | 2) & 0xFF_FF_FF_FF))

def cell_bool(col, value, style=0):
    return rec(0x0004, cell(col, style) + bytes([1 if value else 0]))

def cell_st(col, text, style=0):
    return rec(0x0006, cell(col, style) + wide(text))

def fmla_num(col, value, tokens, style=0):
    payload = cell(col, style) + struct.pack("<d", value) + struct.pack("<H", 0) + struct.pack("<I", len(tokens)) + tokens
    return rec(0x0009, payload)

# Formula tokens: SUM(A2:B2) = PtgArea(0x25) rows/cols + PtgFuncVar(0x22, argc=1, iftab=4 SUM)
# Column fields carry the relative flags (0x4000 col-relative, 0x8000 row-relative),
# without which calamine renders the references absolute ($A$2).
REL = 0xC000
sum_tokens = bytes([0x25]) + struct.pack("<IIHH", 1, 1, REL, REL | 1) + bytes([0x22, 0x01, 0x04, 0x00])
# Second!A1 = PtgRef3d(0x3A) ixti=0 row=0 col=0
ref3d_tokens = bytes([0x3A]) + struct.pack("<HIH", 0, 0, REL)

serial = (datetime.date(2024, 1, 2) - datetime.date(1899, 12, 30)).days
print("excel serial 2024-01-02:", serial)

def sheet_binary(rows_cells, end_row, end_col):
    out = bytearray()
    out += rec(0x0081)  # BrtBeginSheet
    out += rec(0x0094, struct.pack("<IIII", 0, end_row, 0, end_col))  # BrtWsDim
    out += rec(0x0091)  # BrtBeginSheetData
    for row, cells in rows_cells:
        out += row_hdr(row, end_col)
        for c in cells:
            out += c
    out += rec(0x0092)  # BrtEndSheetData
    return bytes(out)

sheet1 = sheet_binary([
    (0, [cell_st(0, "Item"), cell_st(1, "Value")]),
    (1, [
        cell_rk_int(0, 42),
        cell_real(1, 3.5),
        cell_bool(2, True),
        cell_st(3, "007"),
        cell_st(4, "$5"),
        cell_st(5, "10%"),
        cell_st(6, "2024-01-02"),
        cell_st(7, "=1+1"),
    ]),
    (2, [
        cell_real(0, float(serial), style=1),
        fmla_num(1, 45.5, sum_tokens),
        fmla_num(2, 99.0, ref3d_tokens),
    ]),
], end_row=2, end_col=7)

sheet2 = sheet_binary([(0, [cell_st(0, "Other sheet")])], end_row=0, end_col=0)

def bundle_sh(state, sheet_id, relid, name):
    rel = relid.encode("utf-16-le")
    payload = struct.pack("<III", state, sheet_id, len(relid)) + rel + wide(name)
    return rec(0x009C, payload)

workbook = bytearray()
workbook += rec(0x0099, b"\x00")                      # BrtWbProp (1900 system)
workbook += bundle_sh(0, 1, "rId1", "Data Sheet")     # BrtBundleSh
workbook += bundle_sh(0, 2, "rId2", "Second")
workbook += rec(0x0090)                               # BrtEndBundleShs
workbook += rec(0x0165)                               # BrtSupSelf
workbook += rec(0x016A, struct.pack("<I", 1) + struct.pack("<Iii", 0, 1, 1))  # BrtExternSheet: xti -> Second
workbook += rec(0x009D)                               # terminator accepted by calamine

def xf(fmt_code):
    return rec(0x002F, struct.pack("<HH", 0, fmt_code) + b"\x00" * 8)  # BrtXF

styles = bytearray()
styles += rec(0x0267, struct.pack("<I", 1))                       # BrtBeginFmts
styles += rec(0x002C, struct.pack("<H", 164) + wide("YYYY-MM-DD"))  # BrtFmt
styles += rec(0x0269, struct.pack("<I", 2))                       # BrtBeginCellXFs
styles += xf(0)
styles += xf(164)

rels = (
    '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>\n'
    '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
    '<Relationship Id="rId1" Type="http://schemas.microsoft.com/office/2007/relationships/worksheet" Target="worksheets/sheet1.bin"/>'
    '<Relationship Id="rId2" Type="http://schemas.microsoft.com/office/2007/relationships/worksheet" Target="worksheets/sheet2.bin"/>'
    '<Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.bin"/>'
    '</Relationships>'
)

content_types = (
    '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>\n'
    '<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">'
    '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>'
    '<Default Extension="bin" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.binary.main"/>'
    '<Override PartName="/xl/workbook.bin" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main"/>'
    '</Types>'
)

root_rels = (
    '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>\n'
    '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
    '<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.bin"/>'
    '</Relationships>'
)

with zipfile.ZipFile(OUT, "w", zipfile.ZIP_DEFLATED) as z:
    z.writestr("[Content_Types].xml", content_types)
    z.writestr("_rels/.rels", root_rels)
    z.writestr("xl/workbook.bin", bytes(workbook))
    z.writestr("xl/_rels/workbook.bin.rels", rels)
    z.writestr("xl/styles.bin", bytes(styles))
    z.writestr("xl/worksheets/sheet1.bin", sheet1)
    z.writestr("xl/worksheets/sheet2.bin", sheet2)

print(OUT, os.path.getsize(OUT), "bytes")

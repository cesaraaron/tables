//! Reading Excel/OpenDocument workbooks (`.xlsx`, `.xlsm`, `.xlsb`, `.xls`, `.ods`)
//! into Tables sheets, through calamine.
//!
//! Each worksheet becomes its own table when imported (see `actions::open_path`);
//! this module only converts. Conversion produces plain owned cells
//! ([`ImportedCell`]) so a large file can be parsed off the main thread and the
//! sheets built on the UI thread — a `Sheet` holds `Rc`s and cannot cross over.
//!
//! Styles and merged cells are not carried over: calamine's style support is
//! minimal, and leaving them out keeps this lean. Export stays CSV.

use std::path::Path;

use calamine::{Data, Reader, SheetType, SheetVisible, open_workbook_auto};

use super::date;
use super::functions::FUNCTIONS;
use super::parse::{Expr, parse};
use super::refs::{MAX_COLS, MAX_ROWS, Pos};
use super::sheet::{Cell, Sheet, Style};
use super::value::{Format, Value, general, parse_literal};

/// One converted cell: where it lands, what it holds, and how it must be put in.
/// `Enter` goes through `Sheet::enter` (typed text: numbers, booleans, dates and
/// formulas are reinterpreted as they would be when typed); `Text` and `Date`
/// are stored verbatim with that format, for strings and dates that `enter`
/// would wrongly reinterpret or lose.
#[derive(Clone, Debug, PartialEq)]
pub struct ImportedCell {
    pub row: u32,
    pub col: u32,
    pub input: String,
    pub kind: ImportedKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImportedKind {
    Enter,
    Text,
    Date,
}

/// Converted worksheets before they become sheets: name and cells, in book order.
pub type ImportedSheets = Vec<(String, Vec<ImportedCell>)>;

/// A workbook converted: one entry per (non-empty, visible) worksheet, in book
/// order, plus whether anything was clipped to Tables' size limits.
#[derive(Clone, Debug, Default)]
pub struct Book {
    pub sheets: Vec<(String, Sheet)>,
    pub clipped: bool,
}

/// Reads a workbook file into Tables sheets, one per worksheet. Pure: no UI.
pub fn read(path: &Path) -> Result<Book, String> {
    let (sheets, clipped) = read_imported(path)?;
    Ok(Book {
        sheets: sheets
            .into_iter()
            .map(|(name, cells)| (name, sheet_from(&cells)))
            .collect(),
        clipped,
    })
}

/// Like [`read`], but keeps the converted cells as plain data, for callers that
/// parse on one thread and build sheets on another.
pub fn read_imported(path: &Path) -> Result<(ImportedSheets, bool), String> {
    let name = path
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let mut workbook =
        open_workbook_auto(path).map_err(|e| format!("Couldn’t open {name}: {e}"))?;
    // Worksheet or not, visible or not, in book order — read before the ranges
    // borrow the workbook mutably.
    let sheets: Vec<(String, bool, bool)> = workbook
        .sheets_metadata()
        .iter()
        .map(|s| {
            (
                s.name.clone(),
                s.typ == SheetType::WorkSheet,
                s.visible == SheetVisible::Visible,
            )
        })
        .collect();

    let mut clipped = false;
    let mut converted = Vec::new();
    for (sheet_name, is_worksheet, visible) in sheets {
        if !is_worksheet || !visible {
            continue;
        }
        let Ok(range) = workbook.worksheet_range(&sheet_name) else {
            continue;
        };
        let Some((first_row, first_col)) = range.start() else {
            continue;
        };
        let formulas = workbook.worksheet_formula(&sheet_name).ok();
        let mut cells = Vec::new();
        for (r, c, data) in range.cells() {
            let (row, col) = (first_row + r as u32, first_col + c as u32);
            if row >= MAX_ROWS || col >= MAX_COLS {
                clipped = true;
                continue;
            }
            let formula = formulas
                .as_ref()
                .and_then(|f| f.get_value((row, col)))
                .map(|f| f.as_str())
                .filter(|f| !f.is_empty());
            let carried = formula.and_then(|f| {
                let body = normalize(f);
                usable(&body).then(|| format!("={body}"))
            });
            if let Some(input) = carried {
                cells.push(ImportedCell {
                    row,
                    col,
                    input,
                    kind: ImportedKind::Enter,
                });
            } else if let Some(cell) = convert(row, col, data) {
                cells.push(cell);
            }
        }
        if !cells.is_empty() {
            converted.push((sheet_name, cells));
        }
    }
    if converted.is_empty() {
        return Err(format!("No worksheets with contents in {name}."));
    }
    Ok((converted, clipped))
}

/// Builds a sheet from converted cells. The header row stays in view, as with
/// CSV import.
pub fn sheet_from(cells: &[ImportedCell]) -> Sheet {
    let mut sheet = Sheet::default();
    sheet.header = true;
    for cell in cells {
        let pos = Pos::new(cell.col, cell.row);
        match cell.kind {
            ImportedKind::Enter => sheet.enter(pos, &cell.input),
            ImportedKind::Text => sheet.put(
                pos,
                Cell {
                    input: cell.input.clone().into(),
                    style: Style {
                        format: Format::Text,
                        ..Style::default()
                    },
                },
            ),
            ImportedKind::Date => sheet.put(
                pos,
                Cell {
                    input: cell.input.clone().into(),
                    style: Style {
                        format: Format::Date,
                        ..Style::default()
                    },
                },
            ),
        }
    }
    sheet
}

fn convert(row: u32, col: u32, data: &Data) -> Option<ImportedCell> {
    let cell = |input: String, kind: ImportedKind| ImportedCell {
        row,
        col,
        input,
        kind,
    };
    match data {
        Data::Empty => None,
        Data::Int(n) => Some(cell(n.to_string(), ImportedKind::Enter)),
        Data::Float(n) if n.is_finite() => Some(cell(general(*n, 12), ImportedKind::Enter)),
        Data::Float(n) => Some(cell(n.to_string(), ImportedKind::Text)),
        Data::Bool(b) => Some(cell(
            if *b { "TRUE" } else { "FALSE" }.into(),
            ImportedKind::Enter,
        )),
        // A string stays text when typing it would reinterpret it as a number,
        // a boolean, a date, or a formula; otherwise it is entered as typed.
        Data::String(s) => string_cell(row, col, s),
        Data::DurationIso(s) => string_cell(row, col, s),
        Data::DateTimeIso(s) => match date::parse(s) {
            Some(serial) => Some(cell(general(serial, 12), ImportedKind::Date)),
            None => string_cell(row, col, s),
        },
        Data::DateTime(dt) => {
            // Through the calendar, not the raw serial: calamine keeps the
            // workbook's 1900/1904 epoch to itself, and Tables' serial is true
            // days since 1899-12-30. (For 1900-system dates after the leap-year
            // bug the two serials agree; this keeps the Jan/Feb 1900s right too.)
            let (y, m, d, h, min, sec, ms) = dt.to_ymd_hms_milli();
            let seconds = u32::from(h) * 3600 + u32::from(min) * 60 + u32::from(sec);
            let serial = date::serial(i64::from(y), i64::from(m), i64::from(d))
                + (f64::from(seconds) + f64::from(ms) / 1000.0) / 86_400.0;
            Some(cell(general(serial, 15), ImportedKind::Date))
        }
        Data::Error(e) => Some(cell(e.to_string(), ImportedKind::Enter)),
    }
}

fn string_cell(row: u32, col: u32, s: &str) -> Option<ImportedCell> {
    if s.is_empty() {
        return None;
    }
    let (value, _) = parse_literal(s);
    let kind = if s.starts_with('=') || matches!(value, Value::Num(_) | Value::Bool(_)) {
        ImportedKind::Text
    } else {
        ImportedKind::Enter
    };
    Some(ImportedCell {
        row,
        col,
        input: s.to_string(),
        kind,
    })
}

/// Calamine hands ODS formulas back in OpenDocument syntax (`of:=SUM([.A2:.B2])`:
/// bracketed references, `;` between arguments). Spells those the A1 way Tables
/// parses (`SUM(A2:B2)`), including `Sheet!A1` for other-sheet references, which
/// [`usable`] then rejects so the cached value is used. Anything this gets
/// wrong simply fails to parse and falls back. Excel formulas pass through
/// unchanged (no brackets, commas already).
fn normalize(formula: &str) -> String {
    let body = ["of:=", "oooc:=", "="]
        .iter()
        .find_map(|p| formula.trim().strip_prefix(p))
        .unwrap_or_else(|| formula.trim());
    let mut out = String::with_capacity(body.len());
    let mut chars = body.chars().peekable();
    let mut braces = 0i32;
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                out.push(c);
                while let Some(c) = chars.next() {
                    out.push(c);
                    if c == '"' {
                        if chars.peek() == Some(&'"') {
                            out.push(chars.next().unwrap());
                        } else {
                            break;
                        }
                    }
                }
            }
            '[' => {
                let mut content = String::new();
                for c in chars.by_ref() {
                    if c == ']' {
                        break;
                    }
                    content.push(c);
                }
                out.push_str(&reference(&content));
            }
            '{' => {
                braces += 1;
                out.push(c);
            }
            '}' => {
                braces -= 1;
                out.push(c);
            }
            ';' if braces == 0 => out.push(','),
            _ => out.push(c),
        }
    }
    out
}

/// One bracketed OpenDocument reference: `[.A2:.B2]`, `[$Sheet.$A$1]`, `[Sheet.A1]`.
fn reference(content: &str) -> String {
    content.split(':').map(side).collect::<Vec<_>>().join(":")
}

fn side(s: &str) -> String {
    let s = s.strip_prefix('.').unwrap_or(s);
    match s.split_once('.') {
        Some((sheet, cell)) => format!("{}!{cell}", sheet.strip_prefix('$').unwrap_or(sheet)),
        None => s.to_string(),
    }
}

/// Whether a workbook formula can be carried over as a Tables formula: it must
/// parse, name only functions Tables implements, use no defined names (they
/// parse to a name error), and refer only to its own sheet — a `Sheet2!A1`
/// reference has no meaning once each sheet is its own table, so those fall
/// back to the value the file cached for the cell.
fn usable(formula: &str) -> bool {
    let body = formula.strip_prefix('=').unwrap_or(formula);
    if sheet_reference(body) {
        return false;
    }
    let Ok(expr) = parse(body) else {
        return false;
    };
    portable(&expr)
}

fn portable(expr: &Expr) -> bool {
    match expr {
        Expr::Call(name, args) => {
            FUNCTIONS.iter().any(|f| f.name.eq_ignore_ascii_case(name)) && args.iter().all(portable)
        }
        Expr::Neg(a) | Expr::Plus(a) | Expr::Percent(a) => portable(a),
        Expr::Binary(_, a, b) => portable(a) && portable(b),
        Expr::Err(super::value::ErrorKind::Name) => false,
        _ => true,
    }
}

/// Whether the formula text names another sheet (`Sheet2!A1`, `'My Sheet'!A1`),
/// ignoring exclamation marks inside string literals.
fn sheet_reference(body: &str) -> bool {
    let bytes = body.as_bytes();
    let mut in_string = false;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => {
                if in_string && bytes.get(i + 1) == Some(&b'"') {
                    i += 2;
                    continue;
                }
                in_string = !in_string;
            }
            b'!' if !in_string => return true,
            _ => {}
        }
        i += 1;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::Calc;
    use crate::engine::value::Value;

    fn book(name: &str) -> Book {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name);
        read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
    }

    fn computed(sheet: &Sheet, pos: Pos) -> Value {
        let mut calc = Calc::default();
        calc.run(sheet, super::super::date::serial(2024, 1, 2));
        calc.value(pos)
    }

    /// Every format carries the same sheet; the mapping must land identically.
    fn check(book: &Book) {
        let names: Vec<&str> = book.sheets.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, ["Data Sheet", "Second"], "sheets: {names:?}");
        let data = &book.sheets[0].1;
        assert!(data.header);
        // Numbers and booleans as typed values.
        assert_eq!(data.input(Pos::new(0, 1)), "42");
        assert_eq!(computed(data, Pos::new(0, 1)), Value::Num(42.0));
        assert_eq!(data.input(Pos::new(1, 1)), "3.5");
        assert_eq!(computed(data, Pos::new(1, 1)), Value::Num(3.5));
        assert_eq!(data.input(Pos::new(2, 1)), "TRUE");
        assert_eq!(computed(data, Pos::new(2, 1)), Value::Bool(true));
        // Text that looks like a number, a date, or a formula stays text.
        for (col, shown) in [
            (3, "007"),
            (4, "$5"),
            (5, "10%"),
            (6, "2024-01-02"),
            (7, "=1+1"),
        ] {
            let pos = Pos::new(col, 1);
            assert_eq!(data.input(pos), shown, "col {col}");
            assert_eq!(data.style(pos).format, Format::Text, "col {col}");
            assert_eq!(
                computed(data, pos),
                Value::text(shown),
                "col {col} must not be reinterpreted"
            );
        }
        // A real date: Excel serial (same epoch) shown as a date.
        let when = Pos::new(0, 2);
        assert_eq!(data.style(when).format, Format::Date);
        let serial: f64 = data.input(when).parse().unwrap();
        assert_eq!(serial, date::serial(2024, 1, 2));
        // A same-sheet formula carries over and computes.
        let total = Pos::new(1, 2);
        assert_eq!(data.input(total), "=SUM(A2:B2)");
        assert_eq!(computed(data, total), Value::Num(45.5));
        // A cross-sheet formula falls back to its cached value.
        let cross = Pos::new(2, 2);
        assert!(!data.input(cross).starts_with('='), "{}", data.input(cross));
        assert_eq!(computed(data, cross), Value::Num(99.0));
        // The second sheet is its own table, with its own contents.
        let second = &book.sheets[1].1;
        assert_eq!(second.input(Pos::new(0, 0)), "Other sheet");
        assert_eq!(computed(second, Pos::new(0, 0)), Value::text("Other sheet"));
    }

    #[test]
    fn xlsx_round_trips() {
        check(&book("sample.xlsx"));
    }

    #[test]
    fn xls_round_trips() {
        check(&book("sample.xls"));
    }

    #[test]
    fn ods_round_trips() {
        check(&book("sample.ods"));
    }

    #[test]
    fn xlsb_round_trips() {
        check(&book("sample.xlsb"));
    }

    #[test]
    fn a_missing_file_is_an_error_not_a_panic() {
        assert!(read(Path::new("tests/fixtures/nope.xlsx")).is_err());
    }

    #[test]
    fn sheet_references_are_spotted_outside_strings() {
        assert!(sheet_reference("Second!A1"));
        assert!(sheet_reference("'My Sheet'!A1"));
        assert!(!sheet_reference("A1+B2"));
        assert!(!sheet_reference("\"a!b\"&A1"));
    }

    #[test]
    fn opendocument_formulas_are_spelled_the_a1_way() {
        assert_eq!(normalize("of:=SUM([.A2:.B2])"), "SUM(A2:B2)");
        assert_eq!(normalize("of:=SUM([.A2];[.B2])"), "SUM(A2,B2)");
        assert_eq!(normalize("of:=[$Second.$A$1]"), "Second!$A$1");
        assert_eq!(normalize("SUM(A2:B2)"), "SUM(A2:B2)");
        assert_eq!(normalize("=SUM(A2:B2)"), "SUM(A2:B2)");
        // Semicolons inside strings and array constants are not separators.
        assert_eq!(normalize("of:=\"a;b\""), "\"a;b\"");
        assert_eq!(normalize("SUM({1;2})"), "SUM({1;2})");
    }

    #[test]
    fn formulas_with_unknown_functions_or_names_do_not_carry_over() {
        assert!(usable("SUM(A1:A2)"));
        assert!(!usable("NOSUCHFUNC(A1)"));
        assert!(!usable("MyNamedRange+1"));
        assert!(!usable("Second!A1"));
        assert!(!usable("A1+"));
    }
}

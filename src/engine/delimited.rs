//! CSV files and the tab-separated text spreadsheets exchange through the clipboard.

pub fn write(rows: impl IntoIterator<Item = Vec<String>>, sep: char) -> String {
    let mut out = String::new();
    for (i, row) in rows.into_iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        for (j, cell) in row.iter().enumerate() {
            if j > 0 {
                out.push(sep);
            }
            if cell.contains([sep, '"', '\n', '\r']) {
                out.push('"');
                out.push_str(&cell.replace('"', "\"\""));
                out.push('"');
            } else {
                out.push_str(cell);
            }
        }
    }
    out
}

#[cfg(not(target_arch = "wasm32"))]
/// The separator a delimited file most likely uses: whichever of comma,
/// semicolon and tab appears most in its first line outside quotes. Excel
/// writes semicolons where the comma is the decimal separator, so a `.csv`
/// from such a locale is one column under commas alone. `fallback` (comma
/// for `.csv`, tab for plain text) wins ties and delimiter-free lines.
pub fn sniff(text: &str, fallback: char) -> char {
    let (mut commas, mut semis, mut tabs) = (0u32, 0u32, 0u32);
    let mut quoted = false;
    for c in text.lines().next().unwrap_or("").chars() {
        match c {
            '"' => quoted = !quoted,
            ',' if !quoted => commas += 1,
            ';' if !quoted => semis += 1,
            '\t' if !quoted => tabs += 1,
            _ => {}
        }
    }
    let best = [(',', commas), (';', semis), ('\t', tabs)]
        .into_iter()
        .max_by_key(|(_, n)| *n);
    match best {
        Some((sep, n)) if n > 0 => sep,
        _ => fallback,
    }
}

#[cfg(not(target_arch = "wasm32"))]
/// The text of a delimited file: UTF-8 when it is UTF-8 (Excel's "CSV UTF-8",
/// BOM and all — [`read`] strips the BOM), else Windows-1252, which older
/// Excel saves use, where accented letters are single bytes that lossy
/// UTF-8 would turn into replacement characters.
pub fn decode(bytes: &[u8]) -> String {
    if let Ok(text) = std::str::from_utf8(bytes) {
        return text.to_string();
    }
    bytes
        .iter()
        .map(|&b| match b {
            0x80..=0x9F => CP1252[(b - 0x80) as usize],
            _ => char::from(b),
        })
        .collect()
}

#[cfg(not(target_arch = "wasm32"))]
/// Windows-1252 for 0x80..=0x9F (0xA0..=0xFF are the same codepoints in Unicode).
const CP1252: [char; 32] = [
    '\u{20AC}', '\u{0081}', '\u{201A}', '\u{0192}', '\u{201E}', '\u{2026}', '\u{2020}', '\u{2021}',
    '\u{02C6}', '\u{2030}', '\u{0160}', '\u{2039}', '\u{0152}', '\u{008D}', '\u{017D}', '\u{008F}',
    '\u{0090}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}', '\u{2022}', '\u{2013}', '\u{2014}',
    '\u{02DC}', '\u{2122}', '\u{0161}', '\u{203A}', '\u{0153}', '\u{009D}', '\u{017E}', '\u{0178}',
];

/// Reads quoted fields, any line ending, and one trailing newline.
pub fn read(text: &str, sep: char) -> Vec<Vec<String>> {
    let mut rows = vec![vec![String::new()]];
    let mut chars = text
        .strip_prefix('\u{feff}')
        .unwrap_or(text)
        .chars()
        .peekable();
    let mut quoted = false;
    while let Some(c) = chars.next() {
        let row = rows.last_mut().expect("starts with a row");
        let cell = row.last_mut().expect("rows start with a cell");
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                chars.next();
                cell.push('"');
            }
            '"' if quoted => quoted = false,
            '"' if cell.is_empty() => quoted = true,
            c if quoted => cell.push(c),
            '\r' | '\n' => {
                if c == '\r' && chars.peek() == Some(&'\n') {
                    chars.next();
                }
                if chars.peek().is_some() {
                    rows.push(vec![String::new()]);
                }
            }
            c if c == sep => row.push(String::new()),
            c => cell.push(c),
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn sniffing_finds_the_separator_excel_used() {
        // The default for a .csv is the comma.
        assert_eq!(sniff("Name,Amount,When\n", ','), ',');
        assert_eq!(sniff("Name,Amount\n", '\t'), ',');
        // Semicolon locales (comma is the decimal separator there).
        assert_eq!(sniff("Nombre;Monto;Total\n", ','), ';');
        assert_eq!(sniff("a;b\n", ','), ';');
        // Tabs in plain text, and the fallback when there is nothing to count.
        assert_eq!(sniff("a\tb\tc\n", '\t'), '\t');
        assert_eq!(sniff("no delimiters here\n", ','), ',');
        assert_eq!(sniff("", '\t'), '\t');
        // Quoted commas do not count.
        assert_eq!(sniff("\"Last, First\";Age\n", ','), ';');
        assert_eq!(read("a;b;c", sniff("a;b;c", ',')), [["a", "b", "c"]]);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn decode_keeps_utf8_and_reads_windows_1252() {
        assert_eq!(decode("José €".as_bytes()), "José €");
        // Windows-1252 bytes: é, í, a curly quote and the euro sign.
        assert_eq!(decode(b"Jos\xe9, \x93s\xed\x94 5\x80"), "José, “sí” 5€");
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn an_excel_csv_reads_as_rows_and_columns() {
        // BOM, CRLF, a quoted comma, a doubled quote and a grouped number.
        let text = decode(
            b"\xef\xbb\xbfName,Amount,Note\r\n\"Doe, Jane\",\"1,200\",\"said \"\"hi\"\"\"\r\n",
        );
        assert_eq!(
            read(&text, sniff(&text, ',')),
            [
                ["Name", "Amount", "Note"],
                ["Doe, Jane", "1,200", "said \"hi\""],
            ]
        );
    }
}

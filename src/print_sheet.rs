//! Printing a sheet: lay the used range (or the selection) out on pages and
//! write a small vector PDF, which the native macOS print dialog then shows
//! (Rune's `print` module, PDFKit on macOS). The PDF is built by hand —
//! Helvetica text, filled cells, optional gridlines — so there is no new
//! dependency and the file stays small and selectable.
//!
//! Formulas print as their displayed values; filtered-out rows are skipped;
//! the header row repeats on continuation pages when asked.

use rune::print::{PageOrientation, PaperSize, PrintMargins, PrintOptions};

use crate::app::App;
use crate::engine::{HAlign, Pos, Rect, Value};
use crate::grid::ROW_H;
use crate::theme::theme;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrintArea {
    Used,
    Selection,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScaleMode {
    Actual,
    Fit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarginPreset {
    Normal,
    Narrow,
    Custom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Paper {
    Letter,
    A4,
    Legal,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Orientation {
    Auto,
    Portrait,
    Landscape,
}

/// Everything the print panel chooses. Header/footer text lives on `App`
/// as text fields; this is the rest.
#[derive(Clone)]
pub struct PrintSettings {
    pub area: PrintArea,
    pub scale_mode: ScaleMode,
    pub scale_pct: u32,
    pub fit_w: u32,
    pub fit_h: u32,
    pub margins: MarginPreset,
    /// Top, right, bottom, left, in inches.
    pub margin_in: [f32; 4],
    pub paper: Paper,
    pub orientation: Orientation,
    pub gridlines: bool,
    pub repeat_header: bool,
    pub black_white: bool,
}

impl Default for PrintSettings {
    fn default() -> Self {
        Self {
            area: PrintArea::Used,
            scale_mode: ScaleMode::Fit,
            scale_pct: 100,
            fit_w: 1,
            fit_h: 0,
            margins: MarginPreset::Normal,
            margin_in: [0.5, 0.5, 0.5, 0.5],
            paper: Paper::Letter,
            orientation: Orientation::Auto,
            gridlines: true,
            repeat_header: true,
            black_white: false,
        }
    }
}

impl PrintSettings {
    pub fn set_preset(&mut self, preset: MarginPreset) {
        self.margins = preset;
        self.margin_in = match preset {
            MarginPreset::Normal => [0.5, 0.5, 0.5, 0.5],
            MarginPreset::Narrow => [0.25, 0.25, 0.25, 0.25],
            MarginPreset::Custom => self.margin_in,
        };
    }

    fn paper_points(&self) -> (f32, f32) {
        match self.paper {
            Paper::Letter => (612.0, 792.0),
            Paper::A4 => (595.28, 841.89),
            Paper::Legal => (612.0, 1008.0),
        }
    }

    fn resolved_orientation(&self, content_w: f32, content_h: f32) -> PageOrientation {
        match self.orientation {
            Orientation::Portrait => PageOrientation::Portrait,
            Orientation::Landscape => PageOrientation::Landscape,
            Orientation::Auto => {
                if content_w > content_h {
                    PageOrientation::Landscape
                } else {
                    PageOrientation::Portrait
                }
            }
        }
    }

    fn page_points(&self, content_w: f32, content_h: f32) -> (f32, f32) {
        let (short, long) = self.paper_points();
        match self.resolved_orientation(content_w, content_h) {
            PageOrientation::Portrait => (short, long),
            PageOrientation::Landscape => (long, short),
        }
    }

    /// Margins in points, clamped so the printable area stays positive.
    fn margins_pt(&self, page_w: f32, page_h: f32) -> [f32; 4] {
        let clamp = |v: f32, max: f32| v.clamp(0.0, max.max(0.0));
        [
            clamp(self.margin_in[0] * 72.0, page_w * 0.45),
            clamp(self.margin_in[1] * 72.0, page_h * 0.45),
            clamp(self.margin_in[2] * 72.0, page_w * 0.45),
            clamp(self.margin_in[3] * 72.0, page_h * 0.45),
        ]
    }

    /// The native-dialog options matching the generated pages.
    pub fn rune_options(&self, job_name: &str, content_w: f32, content_h: f32) -> PrintOptions {
        let (page_w, page_h) = self.page_points(content_w, content_h);
        let m = self.margins_pt(page_w, page_h);
        PrintOptions::new()
            .job_name(job_name)
            .paper_size(match self.paper {
                Paper::Letter => PaperSize::Letter,
                Paper::A4 => PaperSize::A4,
                Paper::Legal => PaperSize::Legal,
            })
            .orientation(self.resolved_orientation(content_w, content_h))
            .margins(PrintMargins::new(m[0], m[1], m[2], m[3]))
    }
}

/// One laid-out job: the rectangle, its visible rows, the scale, the page
/// size, and how columns and rows tile across pages.
pub struct Layout {
    pub area: Rect,
    pub rows: Vec<u32>,
    pub scale: f32,
    pub page_w: f32,
    pub page_h: f32,
    pub margins: [f32; 4],
    pub col_chunks: Vec<Vec<u32>>,
    pub row_chunks: Vec<Vec<u32>>,
    pub repeat: Option<u32>,
}

pub fn layout(app: &App, s: &PrintSettings) -> Option<Layout> {
    let sheet = app.sheet();
    let used = sheet.used();
    if used.0 == 0 || used.1 == 0 {
        return None;
    }
    let sel = app.sel().rect();
    let area = if s.area == PrintArea::Selection && !sel.is_single() {
        sel
    } else {
        Rect::new(Pos::new(0, 0), Pos::new(used.0 - 1, used.1 - 1))
    };
    let rows: Vec<u32> = (area.min.row..=area.max.row)
        .filter(|&r| !sheet.is_hidden(r))
        .collect();
    if rows.is_empty() {
        return None;
    }
    let content_w: f32 = (area.min.col..=area.max.col).map(|c| sheet.width(c)).sum();
    let content_h = rows.len() as f32 * ROW_H;
    let (page_w, page_h) = s.page_points(content_w, content_h);
    let margins = s.margins_pt(page_w, page_h);
    let avail_w = (page_w - margins[1] - margins[3]).max(36.0);
    let avail_h = (page_h - margins[0] - margins[2]).max(36.0);
    let scale = match s.scale_mode {
        ScaleMode::Actual => s.scale_pct.clamp(1, 400) as f32 / 100.0,
        ScaleMode::Fit => {
            let sx = if s.fit_w > 0 {
                avail_w * s.fit_w as f32 / content_w
            } else {
                f32::INFINITY
            };
            let sy = if s.fit_h > 0 {
                avail_h * s.fit_h as f32 / content_h
            } else {
                f32::INFINITY
            };
            sx.min(sy)
        }
    };
    // Columns tile greedily at the scale; at least one per page.
    let mut col_chunks: Vec<Vec<u32>> = Vec::new();
    let mut chunk: Vec<u32> = Vec::new();
    let mut chunk_w = 0.0f32;
    for c in area.min.col..=area.max.col {
        let w = sheet.width(c) * scale;
        if !chunk.is_empty() && chunk_w + w > avail_w {
            col_chunks.push(std::mem::take(&mut chunk));
            chunk_w = 0.0;
        }
        chunk.push(c);
        chunk_w += w;
    }
    if !chunk.is_empty() {
        col_chunks.push(chunk);
    }
    // Rows likewise, with the repeated header row eating into later pages.
    let repeat = (s.repeat_header && sheet.header && rows.contains(&0)).then_some(0);
    let repeat_h = if repeat.is_some() { ROW_H * scale } else { 0.0 };
    let mut row_chunks: Vec<Vec<u32>> = Vec::new();
    let mut chunk: Vec<u32> = Vec::new();
    for &r in &rows {
        let budget = if row_chunks.is_empty() {
            avail_h
        } else {
            avail_h - repeat_h
        };
        if !chunk.is_empty()
            && (chunk.len() as f32 + 1.0) * ROW_H * scale > budget
            && repeat != Some(r)
        {
            row_chunks.push(std::mem::take(&mut chunk));
        }
        chunk.push(r);
    }
    if !chunk.is_empty() {
        row_chunks.push(chunk);
    }
    Some(Layout {
        area,
        rows,
        scale,
        page_w,
        page_h,
        margins,
        col_chunks,
        row_chunks,
        repeat,
    })
}

/// How many pages the current settings would produce (0 = nothing to print).
pub fn page_count(app: &App, s: &PrintSettings) -> usize {
    layout(app, s).map_or(0, |l| l.col_chunks.len() * l.row_chunks.len())
}

/// Helvetica widths (units per 1000 em) for ASCII 32..=126.
static HELV: [u16; 95] = [
    278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556, 556,
    556, 556, 556, 556, 556, 556, 556, 278, 278, 584, 584, 584, 556, 1015, 667, 667, 722, 722, 667,
    611, 778, 722, 278, 500, 722, 556, 833, 722, 778, 667, 778, 722, 667, 611, 722, 667, 944, 667,
    667, 611, 278, 278, 278, 469, 556, 222, 556, 556, 500, 556, 556, 278, 556, 556, 222, 222, 500,
    222, 833, 556, 556, 556, 556, 333, 500, 278, 556, 500, 722, 500, 500, 500, 334, 260, 334, 584,
];

fn text_width(text: &str, pt: f32) -> f32 {
    text.chars()
        .map(|c| {
            if (' '..='~').contains(&c) {
                f32::from(HELV[c as usize - 32])
            } else {
                556.0
            }
        })
        .sum::<f32>()
        * pt
        / 1000.0
}

/// A character as a Windows-1252 byte (the encoding built-in PDF fonts use),
/// or `?` when the font has no glyph for it.
fn cp1252(c: char) -> u8 {
    match c {
        '\u{20AC}' => 0x80,
        '\u{201A}' => 0x82,
        '\u{0192}' => 0x83,
        '\u{201E}' => 0x84,
        '\u{2026}' => 0x85,
        '\u{2020}' => 0x86,
        '\u{2021}' => 0x87,
        '\u{02C6}' => 0x88,
        '\u{2030}' => 0x89,
        '\u{0160}' => 0x8A,
        '\u{2039}' => 0x8B,
        '\u{0152}' => 0x8C,
        '\u{017D}' => 0x8E,
        '\u{2018}' => 0x91,
        '\u{2019}' => 0x92,
        '\u{201C}' => 0x93,
        '\u{201D}' => 0x94,
        '\u{2022}' => 0x95,
        '\u{2013}' => 0x96,
        '\u{2014}' => 0x97,
        '\u{02DC}' => 0x98,
        '\u{2122}' => 0x99,
        '\u{0161}' => 0x9A,
        '\u{203A}' => 0x9B,
        '\u{0153}' => 0x9C,
        '\u{017E}' => 0x9E,
        '\u{0178}' => 0x9F,
        c if (' '..='~').contains(&c) => c as u8,
        c if ('\u{00A0}'..='\u{00FF}').contains(&c) => c as u8,
        _ => b'?',
    }
}

/// A PDF literal string for `text`: escaped, non-ASCII bytes as octal.
fn pdf_literal(text: &str) -> String {
    let mut out = String::from("(");
    for c in text.chars() {
        let b = cp1252(c);
        match b {
            b'(' | b')' | b'\\' => {
                out.push('\\');
                out.push(b as char);
            }
            32..=126 => out.push(b as char),
            _ => out.push_str(&format!("\\{b:03o}")),
        }
    }
    out.push(')');
    out
}

fn num(v: f32) -> String {
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// Numbers in a PDF content stream, trimmed of trailing zeros.
fn fnum(v: f32) -> String {
    if v == 0.0 { "0".to_string() } else { num(v) }
}

fn rgb(m: &mut String, r: f32, g: f32, b: f32) {
    m.push_str(&format!("{} {} {} rg\n", fnum(r), fnum(g), fnum(b)));
}

fn gray(m: &mut String, lum: f32) {
    let v = (lum * 255.0).round() / 255.0;
    m.push_str(&format!("{v} g\n"));
}

fn luminance(r: f32, g: f32, b: f32) -> f32 {
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// Fills the header/footer tokens (&P, &N, &D, &T) for one page.
fn substitute(template: &str, page: usize, total: usize) -> String {
    template
        .replace("&P", &page.to_string())
        .replace("&N", &total.to_string())
        .replace(
            "&D",
            &crate::engine::date::pattern(crate::app::today_serial(), "m/d/yyyy")
                .unwrap_or_default(),
        )
        .replace(
            "&T",
            &crate::engine::date::pattern(crate::app::now_serial(), "h:mm AM/PM")
                .unwrap_or_default(),
        )
}

/// Builds the whole job as PDF bytes. Errors only when there is nothing
/// to print (an empty sheet, or a selection of hidden rows only).
pub fn build_pdf(app: &App, s: &PrintSettings) -> Result<Vec<u8>, String> {
    let Some(layout) = layout(app, s) else {
        return Err("There is nothing to print.".to_string());
    };
    let sheet = app.sheet();
    let t = theme(false);
    let s_pt = layout.scale;
    let font_pt = 10.0 * s_pt;
    let (mt, mb, ml) = (layout.margins[0], layout.margins[2], layout.margins[3]);
    let total = layout.col_chunks.len() * layout.row_chunks.len();
    let bw = s.black_white;

    let mut objects: Vec<String> = Vec::new();
    // 1: catalog, 2: pages (filled at the end), 3..6: fonts.
    objects.push(String::new());
    objects.push(String::new());
    for base in [
        "Helvetica",
        "Helvetica-Bold",
        "Helvetica-Oblique",
        "Helvetica-BoldOblique",
    ] {
        objects.push(format!(
            "<< /Type /Font /Subtype /Type1 /BaseFont /{base} /Encoding /WinAnsiEncoding >>"
        ));
    }
    let mut page_numbers: Vec<usize> = Vec::new();
    let mut page_no = 0usize;
    for (ri, row_chunk) in layout.row_chunks.iter().enumerate() {
        for col_chunk in &layout.col_chunks {
            page_no += 1;
            let mut ops = String::new();
            let content_top = layout.page_h - mt;
            let content_w: f32 = col_chunk.iter().map(|&c| sheet.width(c) * s_pt).sum();
            let mut page_rows: Vec<u32> = Vec::new();
            if ri > 0
                && let Some(rep) = layout.repeat
            {
                page_rows.push(rep);
            }
            page_rows.extend(row_chunk.iter().copied());
            let content_h = page_rows.len() as f32 * ROW_H * s_pt;

            // Header/footer, centred in the margin bands.
            let centred = |ops: &mut String, text: &str, y: f32| {
                if text.is_empty() {
                    return;
                }
                let w = text_width(text, 9.0);
                ops.push_str("BT /F1 9 Tf 0.35 g ");
                ops.push_str(&format!(
                    "{} {} Td {} ET\n",
                    fnum((layout.page_w - w) / 2.0),
                    fnum(y),
                    pdf_literal(text)
                ));
            };
            centred(
                &mut ops,
                &substitute(&app.print_header.text, page_no, total),
                layout.page_h - mt + 14.0,
            );
            centred(
                &mut ops,
                &substitute(&app.print_footer.text, page_no, total),
                mb - 23.0,
            );

            if s.gridlines {
                ops.push_str("0.75 g\n0.5 w\n");
                let mut x = ml;
                for &c in col_chunk {
                    ops.push_str(&format!(
                        "{} {} m {} {} l S\n",
                        fnum(x),
                        fnum(content_top - content_h),
                        fnum(x),
                        fnum(content_top)
                    ));
                    x += sheet.width(c) * s_pt;
                }
                ops.push_str(&format!(
                    "{} {} m {} {} l S\n",
                    fnum(ml + content_w),
                    fnum(content_top - content_h),
                    fnum(ml + content_w),
                    fnum(content_top)
                ));
                for i in 0..=page_rows.len() {
                    let y = content_top - i as f32 * ROW_H * s_pt;
                    ops.push_str(&format!(
                        "{} {} m {} {} l S\n",
                        fnum(ml),
                        fnum(y),
                        fnum(ml + content_w),
                        fnum(y)
                    ));
                }
            }

            let mut y_top = content_top;
            for &row in &page_rows {
                let rh = ROW_H * s_pt;
                let y_bottom = y_top - rh;
                let is_header = sheet.header && row == 0;
                let mut x = ml;
                for &c in col_chunk {
                    let w = sheet.width(c) * s_pt;
                    let p = Pos::new(c, row);
                    let style = sheet.style(p);
                    let fill = if is_header {
                        Some(t.header)
                    } else {
                        style.fill.map(|tint| t.fill(tint))
                    };
                    if let Some(col) = fill {
                        if bw {
                            gray(&mut ops, luminance(col.r, col.g, col.b));
                        } else {
                            rgb(&mut ops, col.r, col.g, col.b);
                        }
                        ops.push_str(&format!(
                            "{} {} {} {} re f\n",
                            fnum(x),
                            fnum(y_bottom),
                            fnum(w),
                            fnum(rh)
                        ));
                    }
                    let text = app.calc.display(sheet, p);
                    if !text.is_empty() {
                        let bold = style.bold || is_header;
                        let font = match (bold, style.italic) {
                            (true, true) => "F4",
                            (true, false) => "F2",
                            (false, true) => "F3",
                            (false, false) => "F1",
                        };
                        let ink = style.color.map(|tint| t.ink(tint));
                        match ink {
                            Some(col) if !bw => rgb(&mut ops, col.r, col.g, col.b),
                            Some(col) => {
                                gray(&mut ops, 0.15 + luminance(col.r, col.g, col.b) * 0.5)
                            }
                            None => {
                                if bw {
                                    gray(&mut ops, 0.1);
                                } else {
                                    rgb(&mut ops, 0.0, 0.0, 0.0);
                                }
                            }
                        }
                        let computed = app.calc.value(p);
                        let align = style.align.unwrap_or(match computed {
                            Value::Num(_) => HAlign::Right,
                            Value::Bool(_) | Value::Err(_) => HAlign::Center,
                            _ => HAlign::Left,
                        });
                        let tw = text_width(&text, font_pt);
                        let tx = match align {
                            HAlign::Left => x + 3.0 * s_pt,
                            HAlign::Right => x + w - 3.0 * s_pt - tw,
                            HAlign::Center => x + (w - tw) / 2.0,
                        };
                        let baseline = y_bottom + (rh - font_pt) / 2.0 + font_pt * 0.2;
                        ops.push_str(&format!(
                            "q {} {} {} {} re W n BT /{font} {} Tf {} {} Td {} ET Q\n",
                            fnum(x),
                            fnum(y_bottom),
                            fnum(w),
                            fnum(rh),
                            fnum(font_pt),
                            fnum(tx),
                            fnum(baseline),
                            pdf_literal(&text)
                        ));
                    }
                    x += w;
                }
                y_top = y_bottom;
            }

            let contents = objects.len() + 2;
            let page = objects.len() + 1;
            page_numbers.push(page);
            objects.push(format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {} {}] /Contents {contents} 0 R \
                 /Resources << /Font << /F1 3 0 R /F2 4 0 R /F3 5 0 R /F4 6 0 R >> >> >>",
                fnum(layout.page_w),
                fnum(layout.page_h)
            ));
            objects.push(format!(
                "<< /Length {} >>\nstream\n{}\nendstream",
                ops.len(),
                ops.trim_end_matches('\n')
            ));
        }
    }
    objects[0] = "<< /Type /Catalog /Pages 2 0 R >>".to_string();
    let kids: Vec<String> = page_numbers.iter().map(|n| format!("{n} 0 R")).collect();
    objects[1] = format!(
        "<< /Type /Pages /Kids [{}] /Count {} >>",
        kids.join(" "),
        page_numbers.len()
    );

    let mut pdf = String::from("%PDF-1.4\n");
    let mut offsets = vec![0usize; objects.len() + 1];
    for (i, obj) in objects.iter().enumerate() {
        offsets[i + 1] = pdf.len();
        pdf.push_str(&format!("{} 0 obj\n{obj}\nendobj\n", i + 1));
    }
    let xref = pdf.len();
    pdf.push_str(&format!("xref\n0 {}\n", objects.len() + 1));
    pdf.push_str("0000000000 65535 f \n");
    for off in &offsets[1..] {
        pdf.push_str(&format!("{off:010} 00000 n \n"));
    }
    pdf.push_str(&format!(
        "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
        objects.len() + 1
    ));
    Ok(pdf.into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::Pos;
    use rune::Tx;
    use rune::prefs::Prefs;

    fn app_with() -> App {
        let mut app = App::with(Prefs::memory());
        let mut tx = Tx::default();
        app.change(&mut tx, |s| {
            s.header = true;
            s.enter(Pos::new(0, 0), "Item");
            s.enter(Pos::new(1, 0), "Note");
            s.enter(Pos::new(0, 1), "Rent");
            s.enter(Pos::new(1, 1), "Office");
            s.enter(Pos::new(0, 2), "Secret");
            s.enter(Pos::new(1, 2), "Hidden row");
        });
        app
    }

    fn text(pdf: &[u8]) -> String {
        String::from_utf8_lossy(pdf).into_owned()
    }

    #[test]
    fn pdf_carries_the_values_and_skips_hidden_rows() {
        let mut app = app_with();
        app.doc_mut().sheet.hidden_rows.insert(2);
        let pdf = build_pdf(&app, &PrintSettings::default()).unwrap();
        let text = text(&pdf);
        assert!(text.starts_with("%PDF-1.4"), "is a PDF");
        assert!(text.contains("(Rent)"), "visible values print");
        assert!(!text.contains("Secret"), "filtered-out rows do not print");
        assert_eq!(
            text.matches("/Type /Page /Parent").count(),
            1,
            "one page at fit"
        );
    }

    #[test]
    fn selection_area_prints_only_the_selection() {
        let mut app = app_with();
        app.select(Pos::new(1, 0), Pos::new(1, 1));
        let settings = PrintSettings {
            area: PrintArea::Selection,
            ..PrintSettings::default()
        };
        let pdf = text(&build_pdf(&app, &settings).unwrap());
        assert!(pdf.contains("(Office)"), "selected column prints");
        assert!(pdf.contains("(Note)"), "selected header prints");
        assert!(!pdf.contains("(Rent)"), "unselected column does not");
    }

    #[test]
    fn actual_size_tiles_and_repeats_the_header() {
        let app = app_with();
        // A narrow paper forces several column pages at 100%.
        let settings = PrintSettings {
            scale_mode: ScaleMode::Actual,
            scale_pct: 400,
            ..PrintSettings::default()
        };
        let layout = layout(&app, &settings).unwrap();
        assert!(layout.col_chunks.len() > 1, "400% tiles across pages");
        assert_eq!(layout.repeat, Some(0));
        assert!(page_count(&app, &settings) > 1);
    }

    #[test]
    fn an_empty_sheet_has_nothing_to_print() {
        let mut app = App::with(Prefs::memory());
        app.doc_mut().sheet = crate::engine::Sheet::default();
        app.recalc();
        assert!(build_pdf(&app, &PrintSettings::default()).is_err());
    }
}

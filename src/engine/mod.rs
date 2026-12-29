//! The spreadsheet itself: values, formulas, and edits. Nothing here knows about the UI.

pub mod date;
pub mod delimited;
pub mod eval;
pub mod functions;
pub mod parse;
pub mod refs;
pub mod sheet;
pub mod tailwind;
pub mod value;
#[cfg(all(feature = "workbooks", not(target_arch = "wasm32")))]
pub mod workbook;

#[cfg(test)]
mod tests;

pub use refs::{Pos, Rect, Splice, col_name};
pub use sheet::{Calc, Cell, HAlign, Sheet, Shift, Style, Tint};
pub use value::{Format, Value};

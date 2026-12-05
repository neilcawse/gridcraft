//! GridCraft core types: cell addresses, values and Excel's coercion rules, error values,
//! date serials, regional formats and typed-input parsing. No dependencies on the rest of the workspace.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]
#![forbid(unsafe_code)]

pub mod addr;
pub mod arith;
pub mod color;
pub mod date;
pub mod locale;
pub mod parse;
pub mod region;
pub mod value;

pub use addr::{
    CategoryLevels, CellRef, MAX_CELL_CHARS, MAX_COLS, MAX_ROWS, RangeRef, category_levels, col_to_letters, is_r1c1_name, is_r1c1_token,
    letters_to_col, quote_sheet, sheet_needs_quotes, split_areas, split_sheet, unquote_sheet, valid_defined_name, valid_table_name,
};
pub use date::DateSystem;
pub use region::Region;
pub use value::{
    Array, CellError, MAX_TEXT_CHARS, Value, cap_text, cap_value, compare, compare_numbers, compare_text, is_network_link, link_location,
    link_scheme, number_to_text, sort_compare, text_eq,
};

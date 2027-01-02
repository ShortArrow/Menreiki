//! Menreiki domain core.
//!
//! Holds the document-model value objects shared by every workflow stage
//! (import, detection, review, rendering, audit). No I/O lives here.

mod edit;
mod finding;
mod geometry;
mod ocr;
mod orientation;
mod source;

pub use edit::{EditStyle, PageEdit, TextAlign};
pub use finding::{Finding, LineBreakPart};
pub use geometry::Rect;
pub use ocr::{
    compose_line_text, merge_row_fragments, reading_order_text, OcrLine, PageOcr, Span,
};
pub use orientation::PageOrientation;
pub use source::SourceDocument;

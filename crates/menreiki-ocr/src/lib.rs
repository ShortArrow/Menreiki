//! OCR port.
//!
//! Defines the interface an OCR backend must implement. Backends live under
//! `adapters/` (Windows OCR first; Tesseract or ONNX models can follow
//! without touching the rest of the workflow).

use menreiki_core::PageOcr;

/// Why an OCR engine could not be created or could not recognize a page.
#[derive(Debug, thiserror::Error)]
pub enum OcrError {
    #[error("page image could not be decoded: {0}")]
    InvalidImage(String),
    #[error("OCR engine is unavailable: {0}")]
    EngineUnavailable(String),
    #[error("recognition failed: {0}")]
    Recognition(String),
}

/// Recognizes text in a PNG-encoded page image.
///
/// Results are reported in the coordinates of the supplied image, whatever
/// internal scaling the backend applies.
pub trait OcrEngine {
    /// Returns the lines and words found in `png`, with rects in pixels of that image.
    fn recognize(&self, png: &[u8]) -> Result<PageOcr, OcrError>;

    /// Returns every reading of one page image, with the first being the one
    /// [`Self::recognize`] returns, which may already be corrected. Any others,
    /// if present, are the same page with other text, such as the engine's own
    /// text before a correction; by default there is only that first one.
    fn recognize_readings(&self, png: &[u8]) -> Result<Vec<PageOcr>, OcrError> {
        Ok(vec![self.recognize(png)?])
    }
}

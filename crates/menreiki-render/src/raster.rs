/// A rendered page: PNG-encoded pixels plus their dimensions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageImage {
    /// Image width in pixels.
    pub width: u32,
    /// Image height in pixels.
    pub height: u32,
    /// PNG-encoded image bytes.
    pub png: Vec<u8>,
}

/// Why a document could not be read. The opening kinds carry a sentence a
/// person can act on; the reader's own text stays in `detail`, shown by
/// `Debug` only.
#[derive(Debug, thiserror::Error)]
pub enum RasterError {
    #[error("the file is not a PDF; save or export it as PDF and import that")]
    NotPdf { detail: String },
    #[error("the file is not an image Menreiki can read; use PNG or JPEG")]
    NotImage { detail: String },
    #[error("the file is damaged and could not be opened; export it again from its source")]
    Damaged { detail: String },
    #[error("the PDF is protected by a password; remove the password and import it again")]
    PasswordProtected,
    #[error("document could not be opened: {0}")]
    UnsupportedDocument(String),
    #[error("page {0} could not be rendered: {1}")]
    Page(u16, String),
}

/// Renders a document's pages independently, so callers can skip pages that
/// already exist (resume) and stop between pages (cancel).
pub trait DocumentRasterizer {
    /// Number of pages in the document, without rasterizing any of them —
    /// lets callers show "page 3 of 12" progress from the first page on.
    fn page_count(&self, document: &[u8]) -> Result<u16, RasterError>;

    /// Rasterizes one 0-based page at `dpi`.
    fn rasterize_page(
        &self,
        document: &[u8],
        page_index: u16,
        dpi: u32,
    ) -> Result<PageImage, RasterError>;
}

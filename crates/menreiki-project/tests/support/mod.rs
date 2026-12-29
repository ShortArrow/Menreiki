use menreiki_render::{DocumentRasterizer, PageImage, RasterError};

/// A reader that opens any bytes, for tests whose input only stands in for
/// a document; import's own refusals are tested against real readers.
pub struct AnyDocument;

impl DocumentRasterizer for AnyDocument {
    fn page_count(&self, _document: &[u8]) -> Result<u16, RasterError> {
        Ok(1)
    }

    fn rasterize_page(
        &self,
        _document: &[u8],
        page_index: u16,
        _dpi: u32,
    ) -> Result<PageImage, RasterError> {
        Err(RasterError::Page(page_index, "not rendered in tests".to_string()))
    }
}

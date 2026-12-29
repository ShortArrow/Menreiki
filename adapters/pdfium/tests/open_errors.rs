//! What a person reads when pdfium cannot open a file: a sentence naming
//! the kind of problem, never pdfium's own error text.

use std::path::{Path, PathBuf};

use menreiki_adapter_pdfium::PdfiumRasterizer;
use menreiki_render::{DocumentRasterizer, RasterError};
use menreiki_test_support::minimal_pdf;

fn rasterizer() -> PdfiumRasterizer {
    let dir: PathBuf = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("vendor")
        .join("pdfium");
    PdfiumRasterizer::new(&dir).expect("pdfium.dll not found; run scripts/fetch-pdfium.ps1 first")
}

fn open_error(document: &[u8]) -> RasterError {
    let error = rasterizer().page_count(document).unwrap_err();
    assert!(
        !error.to_string().contains("Pdfium"),
        "raw pdfium text shown: {error}"
    );
    error
}

#[test]
fn a_file_without_a_pdf_header_is_reported_as_not_a_pdf() {
    let error = open_error(b"Dear team,\r\nplease find the minutes attached.");

    assert!(matches!(error, RasterError::NotPdf { .. }), "{error:?}");
}

#[test]
fn a_pdf_whose_body_is_broken_is_reported_as_damaged() {
    let mut document = b"%PDF-1.7\n".to_vec();
    document.extend(std::iter::repeat_n(b'#', 4096));

    let error = open_error(&document);

    assert!(matches!(error, RasterError::Damaged { .. }), "{error:?}");
}

#[test]
fn a_readable_pdf_still_opens() {
    assert_eq!(rasterizer().page_count(&minimal_pdf(1)).unwrap(), 1);
}

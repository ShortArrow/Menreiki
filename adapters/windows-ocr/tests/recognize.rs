use std::path::{Path, PathBuf};

use menreiki_adapter_windows_ocr::WindowsOcrEngine;
use menreiki_ocr::OcrEngine;

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("test-documents")
        .join(name)
}

#[test]
fn recognizes_text_in_fixture_image() {
    let png = std::fs::read(fixture("ocr-hello.png"))
        .expect("fixture missing; run scripts/make-test-documents.ps1 first");
    let engine = WindowsOcrEngine::from_user_profile_languages()
        .expect("Windows OCR engine unavailable");

    let page = engine.recognize(&png).unwrap();

    assert_eq!(page.width, 400);
    assert_eq!(page.height, 120);
    let text = page.text().to_uppercase();
    assert!(text.contains("HELLO"), "recognized text was: {text}");
    assert!(text.contains("123"), "recognized text was: {text}");
    let first_word = &page.lines[0].words[0];
    assert!(first_word.rect.width > 0.0);
    assert!(first_word.rect.x < page.width as f32);
}

/// Top and bottom of the dark pixels between two columns.
fn ink_rows(image: &image::GrayImage, left: f32, right: f32) -> (f32, f32) {
    let rows: Vec<u32> = image
        .enumerate_pixels()
        .filter(|(x, _, pixel)| (left..right).contains(&(*x as f32)) && pixel.0[0] < 128)
        .map(|(_, y, _)| y)
        .collect();
    (*rows.iter().min().unwrap() as f32, *rows.iter().max().unwrap() as f32 + 1.0)
}

// Windows OCR takes this level picture for one turned by two degrees.
#[test]
fn boxes_lie_on_the_ink_of_a_picture_the_engine_takes_for_turned() {
    let png = std::fs::read(fixture("ocr-hello.png"))
        .expect("fixture missing; run scripts/make-test-documents.ps1 first");
    let engine = WindowsOcrEngine::from_language("ja")
        .expect("Japanese OCR language pack unavailable");
    let picture = image::load_from_memory(&png).unwrap().into_luma8();

    let page = engine.recognize(&png).unwrap();

    assert!((page.text_angle - 2.0).abs() < 0.5, "{}", page.text_angle);
    for word in &page.lines[0].words {
        let (top, bottom) = ink_rows(&picture, word.rect.x, word.rect.x + word.rect.width);
        let rect = word.rect;
        assert!(rect.y <= top + 1.0, "{}: {rect:?}, ink from {top}", word.text);
        assert!(rect.y + rect.height >= bottom - 1.0, "{}: {rect:?}, ink to {bottom}", word.text);
        assert!(rect.y >= top - 5.0, "{}: {rect:?}, ink from {top}", word.text);
        assert!(rect.y + rect.height <= bottom + 5.0, "{}: {rect:?}, ink to {bottom}", word.text);
    }
}

#[test]
fn japanese_engine_recognizes_japanese_text() {
    let png = std::fs::read(fixture("ocr-japanese.png"))
        .expect("fixture missing; run scripts/make-test-documents.ps1 first");
    let engine = WindowsOcrEngine::from_language("ja")
        .expect("Japanese OCR language pack unavailable");

    let page = engine.recognize(&png).unwrap();

    let text = page.text();
    assert!(text.contains("株式会社"), "recognized text was: {text}");
}

#[test]
fn a_small_kana_is_read_at_its_printed_size() {
    let png = std::fs::read(fixture("ocr-kana-size.png"))
        .expect("fixture missing; run scripts/make-test-documents.ps1 first");
    let engine = WindowsOcrEngine::from_language("ja")
        .expect("Japanese OCR language pack unavailable");

    let text = engine.recognize(&png).unwrap().text().replace(' ', "");

    assert_eq!(text.trim(), "納入元はアルファです");
}

#[test]
fn both_readings_are_returned_when_a_kana_size_was_corrected() {
    let png = std::fs::read(fixture("ocr-kana-size.png"))
        .expect("fixture missing; run scripts/make-test-documents.ps1 first");
    let engine = WindowsOcrEngine::from_language("ja")
        .expect("Japanese OCR language pack unavailable");

    let readings = engine.recognize_readings(&png).unwrap();

    let texts: Vec<String> = readings
        .iter()
        .map(|reading| reading.text().replace(' ', "").trim().to_string())
        .collect();
    assert_eq!(texts, ["納入元はアルファです", "納入元はアルフアです"]);
    assert_eq!(readings[0], engine.recognize(&png).unwrap());
}

#[test]
fn one_reading_is_returned_when_no_kana_size_was_corrected() {
    let png = std::fs::read(fixture("ocr-hello.png"))
        .expect("fixture missing; run scripts/make-test-documents.ps1 first");
    let engine = WindowsOcrEngine::from_language("ja")
        .expect("Japanese OCR language pack unavailable");

    let readings = engine.recognize_readings(&png).unwrap();

    assert_eq!(readings, [engine.recognize(&png).unwrap()]);
}

#[test]
fn a_blank_page_has_no_lines_and_no_error() {
    let mut png = std::io::Cursor::new(Vec::new());
    image::GrayImage::from_pixel(400, 300, image::Luma([255]))
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    let engine = WindowsOcrEngine::from_language("ja")
        .expect("Japanese OCR language pack unavailable");

    let page = engine.recognize(png.get_ref()).unwrap();

    assert!(page.lines.is_empty());
}

#[test]
fn rejects_non_png_bytes() {
    let engine = WindowsOcrEngine::from_user_profile_languages()
        .expect("Windows OCR engine unavailable");

    let result = engine.recognize(b"not a png");

    assert!(result.is_err());
}

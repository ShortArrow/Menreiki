//! Windows.Media.Ocr-backed implementation of the Menreiki OCR port.
//!
//! Uses the OCR engine built into Windows, so recognition is fully offline
//! and needs no model download. The engine caps input images at
//! `MaxImageDimension` pixels; larger pages are downscaled before
//! recognition and the resulting coordinates are scaled back to the
//! original image, so callers always receive original-image coordinates.
//! Boxes of text that the Windows OCR engine reports as turned are turned
//! back onto the picture and may reach past its edges.

mod kana_size;

use image::imageops::FilterType;
use menreiki_core::{compose_line_text, OcrLine, PageOcr, Rect, Span};
use menreiki_ocr::{OcrEngine, OcrError};
use windows::core::HSTRING;
use windows::Globalization::Language;
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::{OcrEngine as NativeOcrEngine, OcrResult};
use windows::Storage::Streams::DataWriter;

/// OCR engine backed by the Windows.Media.Ocr recognizer for one language.
pub struct WindowsOcrEngine {
    engine: NativeOcrEngine,
}

impl WindowsOcrEngine {
    /// Creates an engine for the languages installed in the user's profile.
    ///
    /// The profile's first OCR-capable language wins, which is often wrong
    /// for documents in another language — prefer [`Self::from_language`]
    /// when the document language is known.
    pub fn from_user_profile_languages() -> Result<Self, OcrError> {
        let engine = NativeOcrEngine::TryCreateFromUserProfileLanguages()
            .map_err(|error| OcrError::EngineUnavailable(error.to_string()))?;
        Ok(Self { engine })
    }

    /// Creates an engine for a BCP-47 language tag (e.g. "ja"). Fails when
    /// that language's OCR pack is not installed on this Windows.
    pub fn from_language(tag: &str) -> Result<Self, OcrError> {
        let language = Language::CreateLanguage(&HSTRING::from(tag))
            .map_err(|error| OcrError::EngineUnavailable(error.to_string()))?;
        let engine = NativeOcrEngine::TryCreateFromLanguage(&language)
            .map_err(|error| OcrError::EngineUnavailable(error.to_string()))?;
        Ok(Self { engine })
    }

    /// The BCP-47 tag of the language this engine actually recognizes —
    /// differs from the requested one after a profile-language fallback.
    pub fn recognizer_language_tag(&self) -> Result<String, OcrError> {
        let language = self
            .engine
            .RecognizerLanguage()
            .map_err(|error| OcrError::EngineUnavailable(error.to_string()))?;
        let tag = language
            .LanguageTag()
            .map_err(|error| OcrError::EngineUnavailable(error.to_string()))?;
        Ok(tag.to_string())
    }
}

impl OcrEngine for WindowsOcrEngine {
    fn recognize(&self, png: &[u8]) -> Result<PageOcr, OcrError> {
        Ok(with_printed_kana_sizes(self.read(png)?))
    }

    fn recognize_readings(&self, png: &[u8]) -> Result<Vec<PageOcr>, OcrError> {
        let as_read = self.read(png)?;
        let corrected = with_printed_kana_sizes(as_read.clone());
        if corrected == as_read {
            return Ok(vec![corrected]);
        }
        Ok(vec![corrected, as_read])
    }
}

impl WindowsOcrEngine {
    /// Returns the page with the engine's own text, before kana sizes are
    /// corrected, in pixels of the supplied image.
    fn read(&self, png: &[u8]) -> Result<PageOcr, OcrError> {
        let decoded = image::load_from_memory_with_format(png, image::ImageFormat::Png)
            .map_err(|error| OcrError::InvalidImage(error.to_string()))?
            .into_rgba8();
        let (width, height) = decoded.dimensions();

        let max_dimension = NativeOcrEngine::MaxImageDimension()
            .map_err(|error| OcrError::Recognition(error.to_string()))?;
        let scale = fit_scale(width, height, max_dimension);
        let ocr_input = if scale < 1.0 {
            image::imageops::resize(
                &decoded,
                (width as f32 * scale) as u32,
                (height as f32 * scale) as u32,
                FilterType::Triangle,
            )
        } else {
            decoded
        };

        let (mut lines, text_angle) = self
            .recognize_bitmap(&ocr_input)
            .map_err(|error| OcrError::Recognition(error.to_string()))?;
        if scale < 1.0 {
            map_rects(&mut lines, |rect| rescaled(rect, 1.0 / scale));
        }
        Ok(PageOcr {
            text_angle,
            width,
            height,
            lines,
        })
    }

    fn recognize_bitmap(&self, rgba: &image::RgbaImage) -> windows::core::Result<(Vec<OcrLine>, f32)> {
        let bitmap = software_bitmap_from_rgba(rgba)?;
        let result = self.engine.RecognizeAsync(&bitmap)?.get()?;

        let mut lines = Vec::new();
        for line in result.Lines()? {
            let mut words = Vec::new();
            for word in line.Words()? {
                let rect = word.BoundingRect()?;
                words.push(Span {
                    text: word.Text()?.to_string(),
                    rect: Rect {
                        x: rect.X,
                        y: rect.Y,
                        width: rect.Width,
                        height: rect.Height,
                    },
                });
            }
            lines.push(OcrLine {
                text: compose_line_text(&words),
                words,
            });
        }
        let angle = text_angle(&result)? as f32;
        let centre = (rgba.width() as f32 / 2.0, rgba.height() as f32 / 2.0);
        map_rects(&mut lines, |rect| rect.turned(angle, centre));
        Ok((lines, angle))
    }
}

fn with_printed_kana_sizes(mut page: PageOcr) -> PageOcr {
    let level: Vec<Vec<Span>> =
        page.lines.iter().map(|line| page.level_words(&line.words)).collect();
    for (line, as_read) in page.lines.iter_mut().zip(level) {
        let mut words = as_read.clone();
        kana_size::restore_kana_size(&mut words);
        if words == as_read {
            continue;
        }
        line.text = compose_line_text(&words);
        for (word, sized) in line.words.iter_mut().zip(words) {
            word.text = sized.text;
        }
    }
    page
}

fn software_bitmap_from_rgba(rgba: &image::RgbaImage) -> windows::core::Result<SoftwareBitmap> {
    let (width, height) = rgba.dimensions();
    let mut bgra = rgba.as_raw().clone();
    for pixel in bgra.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }

    let writer = DataWriter::new()?;
    writer.WriteBytes(&bgra)?;
    let buffer = writer.DetachBuffer()?;
    SoftwareBitmap::CreateCopyFromBuffer(
        &buffer,
        BitmapPixelFormat::Bgra8,
        width as i32,
        height as i32,
    )
}

/// Uniform factor that fits an image inside `max_dimension`, capped at 1.0
/// so images are never upscaled.
fn fit_scale(width: u32, height: u32, max_dimension: u32) -> f32 {
    let largest = width.max(height) as f32;
    (max_dimension as f32 / largest).min(1.0)
}

fn map_rects(lines: &mut [OcrLine], to: impl Fn(Rect) -> Rect) {
    for word in lines.iter_mut().flat_map(|line| &mut line.words) {
        word.rect = to(word.rect);
    }
}

fn rescaled(rect: Rect, factor: f32) -> Rect {
    Rect {
        x: rect.x * factor,
        y: rect.y * factor,
        width: rect.width * factor,
        height: rect.height * factor,
    }
}

/// Returns the clockwise turn Windows OCR reports for the text in degrees, or
/// zero when it could not detect one.
fn text_angle(result: &OcrResult) -> windows::core::Result<f64> {
    match result.TextAngle() {
        Ok(angle) => angle.Value(),
        Err(error) if error.code().is_ok() => Ok(0.0),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::{fit_scale, with_printed_kana_sizes};
    use menreiki_core::{OcrLine, PageOcr, Rect, Span};

    #[test]
    fn kana_sizes_of_a_turned_page_are_read_as_on_the_level_page() {
        // What Windows OCR returned for the printed line 納入元はアルファです. The
        // gaps beside the small ァ are wide enough to count as spaces.
        let boxes = [
            ("納", 308.0, 202.0, 34.0, 34.0),
            ("入", 348.0, 204.0, 33.0, 32.0),
            ("元", 387.0, 204.0, 33.0, 31.0),
            ("は", 428.0, 203.0, 32.0, 32.0),
            ("ア", 466.0, 206.0, 31.0, 29.0),
            ("ル", 504.0, 206.0, 34.0, 28.0),
            ("フ", 547.0, 207.0, 27.0, 27.0),
            ("ア", 586.0, 212.0, 26.0, 24.0),
            ("で", 623.0, 206.0, 31.0, 28.0),
            ("す", 661.0, 202.0, 33.0, 34.0),
        ];
        for degrees in [-20.0, -3.0, 0.0, 3.0, 20.0] {
            let words: Vec<Span> = boxes
                .iter()
                .map(|&(text, x, y, width, height)| Span {
                    text: text.to_string(),
                    rect: Rect { x, y, width, height }.turned(degrees, (1240.0, 1754.0)),
                })
                .collect();
            let boxes_before: Vec<Rect> = words.iter().map(|word| word.rect).collect();
            let page = PageOcr {
                text_angle: degrees,
                width: 2480,
                height: 3508,
                lines: vec![OcrLine { text: "納入元はアルフアです".to_string(), words }],
            };

            let corrected = with_printed_kana_sizes(page);

            assert_eq!(corrected.lines[0].text, "納入元はアルフ ァ です", "{degrees} degrees");
            let boxes_after: Vec<Rect> =
                corrected.lines[0].words.iter().map(|word| word.rect).collect();
            assert_eq!(boxes_after, boxes_before);
        }
    }

    #[test]
    fn keeps_small_images_unscaled() {
        assert_eq!(fit_scale(400, 120, 2600), 1.0);
    }

    #[test]
    fn shrinks_oversized_images_to_the_cap() {
        let scale = fit_scale(2550, 3300, 2600);

        assert!((3300.0 * scale).round() <= 2600.0);
        assert!(scale > 0.7);
    }
}

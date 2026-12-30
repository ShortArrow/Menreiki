//! Behaviour a document states and no other suite pins. Each test names the
//! sentence it comes from.

mod support;

use std::fs;
use std::path::{Path, PathBuf};

use menreiki_core::{OcrLine, PageOcr, Rect, Span};
use menreiki_inference::{ImageCandidateDetector, InferenceError, LlmCandidate};
use menreiki_project::{
    import, load_findings, page_image_path, page_ocr_path, vlm_detect_pages, IgnoreEntry,
    OCR_DIR, PAGES_DIR,
};

fn fresh_project(tmp: &tempfile::TempDir) -> PathBuf {
    let input = tmp.path().join("spec.pdf");
    fs::write(&input, b"%PDF-1.7 fake body").unwrap();
    let project_dir = tmp.path().join("spec.menreiki");
    import(&input, &project_dir, &support::AnyDocument).unwrap();
    project_dir
}

fn line(text: &str, x: f32, y: f32, width: f32, height: f32) -> OcrLine {
    OcrLine {
        text: text.to_string(),
        words: vec![Span {
            text: text.to_string(),
            rect: Rect {
                x,
                y,
                width,
                height,
            },
        }],
    }
}

fn write_ocr(project_dir: &Path, page_index: u16, lines: Vec<OcrLine>) {
    fs::create_dir_all(project_dir.join(OCR_DIR)).unwrap();
    let page = PageOcr {
        width: 1000,
        height: 1000,
        lines,
    };
    fs::write(
        page_ocr_path(project_dir, page_index),
        serde_json::to_string(&page).unwrap(),
    )
    .unwrap();
}

struct ImageOnlyDetector;

impl ImageCandidateDetector for ImageOnlyDetector {
    fn detect_image(&self, _png: &[u8]) -> Result<Vec<LlmCandidate>, InferenceError> {
        Ok(vec![LlmCandidate {
            category: "organization".to_string(),
            text: "社外秘".to_string(),
            reason: String::new(),
        }])
    }
}

/// docs/README.jp.md: 「OCRで読み取られていない候補は「位置未特定」のページ全体候補として残ります」
#[test]
fn rerunning_vlm_detection_does_not_duplicate_unlocated_findings() {
    let tmp = tempfile::tempdir().unwrap();
    let project_dir = fresh_project(&tmp);
    write_ocr(&project_dir, 0, vec![line("本文", 0.0, 0.0, 100.0, 20.0)]);
    fs::create_dir_all(project_dir.join(PAGES_DIR)).unwrap();
    fs::write(page_image_path(&project_dir, 0), b"fake png").unwrap();

    vlm_detect_pages(&project_dir, &ImageOnlyDetector, &mut |_, _| true).unwrap();
    vlm_detect_pages(&project_dir, &ImageOnlyDetector, &mut |_, _| true).unwrap();

    let pages = load_findings(&project_dir).unwrap();
    assert_eq!(pages[0].findings.len(), 1);
    assert!(pages[0].findings[0].unlocated);
}

/// docs/adr/004-ocr-tolerant-matching.jp.md: 照合は「文字間の任意個の空白」を許容する。
#[test]
fn an_ignore_entry_matches_regardless_of_spacing_but_not_other_text() {
    let entry = IgnoreEntry::from("株式会社 アルファ");

    assert!(entry.matches("株式会社アルファ", "organization"));
    assert!(entry.matches("株式会社　アルファ", "organization"));
    assert!(!entry.matches("株式会社ベータ", "organization"));
}

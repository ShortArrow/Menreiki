mod support;

use std::fs;

use menreiki_core::{OcrLine, PageOcr, Rect, Span};
use menreiki_inference::{
    CandidateDetector, ImageCandidateDetector, InferenceError, LlmCandidate,
};
use menreiki_project::{
    import, llm_detect_pages, load_findings, page_findings_path, page_image_path, page_ocr_path,
    vlm_detect_pages, OCR_DIR, PAGES_DIR,
};

struct FakeDetector;

impl CandidateDetector for FakeDetector {
    fn detect(&self, _page_text: &str) -> Result<Vec<LlmCandidate>, InferenceError> {
        Ok(vec![
            LlmCandidate {
                category: "organization".to_string(),
                text: "ガンマ電子工業".to_string(),
                reason: "文脈から取引先の社名と思われる".to_string(),
            },
            LlmCandidate {
                category: "person".to_string(),
                text: "存在しない架空の文字列".to_string(),
                reason: "モデルの言い換えや幻覚".to_string(),
            },
        ])
    }
}

#[test]
fn model_candidates_are_located_merged_and_hallucinations_dropped() {
    let tmp = tempfile::tempdir().unwrap();
    let input = tmp.path().join("spec.pdf");
    fs::write(&input, b"%PDF-1.7 fake body").unwrap();
    let project_dir = tmp.path().join("spec.menreiki");
    import(&input, &project_dir, &support::AnyDocument).unwrap();
    fs::create_dir_all(project_dir.join(OCR_DIR)).unwrap();
    let page = PageOcr {
        text_angle: 0.0,
        width: 1000,
        height: 100,
        lines: vec![OcrLine {
            text: "納入元はガンマ電子工業とする".to_string(),
            words: vec![Span {
                text: "納入元はガンマ電子工業とする".to_string(),
                rect: Rect {
                    x: 0.0,
                    y: 0.0,
                    width: 500.0,
                    height: 20.0,
                },
            }],
        }],
    };
    fs::write(
        page_ocr_path(&project_dir, 0),
        serde_json::to_string(&page).unwrap(),
    )
    .unwrap();

    let pages = llm_detect_pages(&project_dir, &FakeDetector, &mut |_, _| true).unwrap();

    assert_eq!(pages, 1);
    let findings = load_findings(&project_dir).unwrap();
    let llm: Vec<_> = findings[0]
        .findings
        .iter()
        .filter(|finding| finding.detector == "llm")
        .collect();
    assert_eq!(llm.len(), 1);
    assert_eq!(llm[0].text, "ガンマ電子工業");
    assert_eq!(
        llm[0].note.as_deref(),
        Some("文脈から取引先の社名と思われる")
    );

    // Re-running must not duplicate what is already recorded.
    llm_detect_pages(&project_dir, &FakeDetector, &mut |_, _| true).unwrap();
    let findings = load_findings(&project_dir).unwrap();
    let llm_count = findings[0]
        .findings
        .iter()
        .filter(|finding| finding.detector == "llm")
        .count();
    assert_eq!(llm_count, 1);
    assert!(page_findings_path(&project_dir, 0).exists());
}

struct FakeImageDetector;

impl ImageCandidateDetector for FakeImageDetector {
    fn detect_image(&self, _png: &[u8]) -> Result<Vec<LlmCandidate>, InferenceError> {
        Ok(vec![
            LlmCandidate {
                category: "organization".to_string(),
                text: "ガンマ電子工業".to_string(),
                reason: "本文の社名".to_string(),
            },
            LlmCandidate {
                category: "other".to_string(),
                text: "社外秘".to_string(),
                reason: "図中の透かしに見える".to_string(),
            },
            LlmCandidate {
                category: "organization".to_string(),
                text: "株式会社サンプル精機".to_string(),
                reason: String::new(),
            },
        ])
    }
}

#[test]
fn vlm_candidates_missing_from_ocr_become_whole_page_findings() {
    let tmp = tempfile::tempdir().unwrap();
    let input = tmp.path().join("spec.pdf");
    fs::write(&input, b"%PDF-1.7 fake body").unwrap();
    let project_dir = tmp.path().join("spec.menreiki");
    import(&input, &project_dir, &support::AnyDocument).unwrap();
    fs::create_dir_all(project_dir.join(OCR_DIR)).unwrap();
    fs::create_dir_all(project_dir.join(PAGES_DIR)).unwrap();
    let page = PageOcr {
        text_angle: 0.0,
        width: 1000,
        height: 800,
        lines: vec![OcrLine {
            text: "納入元はガンマ電子工業とする".to_string(),
            words: vec![Span {
                text: "納入元はガンマ電子工業とする".to_string(),
                rect: Rect {
                    x: 0.0,
                    y: 0.0,
                    width: 500.0,
                    height: 20.0,
                },
            }],
        }],
    };
    fs::write(
        page_ocr_path(&project_dir, 0),
        serde_json::to_string(&page).unwrap(),
    )
    .unwrap();
    fs::write(page_image_path(&project_dir, 0), b"fake png").unwrap();

    vlm_detect_pages(&project_dir, &FakeImageDetector, &mut |_, _| true).unwrap();

    let findings = load_findings(&project_dir).unwrap();
    let located = findings[0]
        .findings
        .iter()
        .find(|finding| finding.text == "ガンマ電子工業")
        .expect("OCR-visible candidate should be located");
    assert_eq!(located.detector, "vlm");
    assert!(located.rect.width < 1000.0);

    let unlocated = findings[0]
        .findings
        .iter()
        .find(|finding| finding.text == "社外秘")
        .expect("image-only candidate should be kept");
    assert_eq!(unlocated.rect.width, 1000.0);
    assert_eq!(unlocated.rect.height, 800.0);
    assert!(unlocated.unlocated);
    assert_eq!(unlocated.note.as_deref(), Some("図中の透かしに見える"));

    let without_reason = findings[0]
        .findings
        .iter()
        .find(|finding| finding.text == "株式会社サンプル精機")
        .expect("image-only candidate without a reason should be kept");
    assert!(without_reason.unlocated);
    assert_eq!(without_reason.note, None);
    assert!(!located.unlocated);

    // The flag is structural: no status text leaks into the advisory note,
    // and a located finding does not carry the key at all.
    let raw = fs::read_to_string(page_findings_path(&project_dir, 0)).unwrap();
    assert!(
        !raw.contains("位置未特定"),
        "status leaked into note: {raw}"
    );
    let stored: Vec<serde_json::Value> = serde_json::from_str(&raw).unwrap();
    let located_json = stored
        .iter()
        .find(|value| value["text"] == "ガンマ電子工業")
        .unwrap();
    assert!(located_json.get("unlocated").is_none());
    let unlocated_json = stored
        .iter()
        .find(|value| value["text"] == "社外秘")
        .unwrap();
    assert_eq!(unlocated_json["unlocated"], true);
}

/// A category rule masks each candidate's place, so a name the model finds
/// must be kept at each place the OCR text shows it on the page, or the
/// second place stays readable in the output.
#[test]
fn a_model_candidate_is_kept_at_each_place_on_the_page() {
    let tmp = tempfile::tempdir().unwrap();
    let input = tmp.path().join("spec.pdf");
    fs::write(&input, b"%PDF-1.7 fake body").unwrap();
    let project_dir = tmp.path().join("spec.menreiki");
    import(&input, &project_dir, &support::AnyDocument).unwrap();
    fs::create_dir_all(project_dir.join(OCR_DIR)).unwrap();
    let line = |text: &str, y: f32| OcrLine {
        text: text.to_string(),
        words: vec![Span {
            text: text.to_string(),
            rect: Rect {
                x: 0.0,
                y,
                width: 500.0,
                height: 20.0,
            },
        }],
    };
    let page = PageOcr {
        text_angle: 0.0,
        width: 1000,
        height: 1000,
        lines: vec![
            line("納入元はガンマ電子工業とする", 0.0),
            line("ガンマ電子工業の担当者が確認する", 500.0),
        ],
    };
    fs::write(
        page_ocr_path(&project_dir, 0),
        serde_json::to_string(&page).unwrap(),
    )
    .unwrap();

    llm_detect_pages(&project_dir, &FakeDetector, &mut |_, _| true).unwrap();
    llm_detect_pages(&project_dir, &FakeDetector, &mut |_, _| true).unwrap();

    let findings = load_findings(&project_dir).unwrap();
    let mut places: Vec<f32> = findings[0]
        .findings
        .iter()
        .filter(|finding| finding.text == "ガンマ電子工業")
        .map(|finding| finding.rect.y)
        .collect();
    places.sort_by(f32::total_cmp);
    assert_eq!(places.len(), 2, "places: {places:?}");
    assert!(places[1] >= 500.0);
}

/// A name the model reports that wraps onto the next line is a candidate on
/// both lines, so a category rule masks both halves.
#[test]
fn a_model_candidate_split_across_a_line_break_is_kept_on_both_lines() {
    let tmp = tempfile::tempdir().unwrap();
    let input = tmp.path().join("spec.pdf");
    fs::write(&input, b"%PDF-1.7 fake body").unwrap();
    let project_dir = tmp.path().join("spec.menreiki");
    import(&input, &project_dir, &support::AnyDocument).unwrap();
    fs::create_dir_all(project_dir.join(OCR_DIR)).unwrap();
    let line = |text: &str, y: f32| OcrLine {
        text: text.to_string(),
        words: vec![Span {
            text: text.to_string(),
            rect: Rect {
                x: 0.0,
                y,
                width: 500.0,
                height: 20.0,
            },
        }],
    };
    let page = PageOcr {
        text_angle: 0.0,
        width: 1000,
        height: 1000,
        lines: vec![line("納入元はガンマ電子", 0.0), line("工業とする", 30.0)],
    };
    fs::write(
        page_ocr_path(&project_dir, 0),
        serde_json::to_string(&page).unwrap(),
    )
    .unwrap();

    llm_detect_pages(&project_dir, &FakeDetector, &mut |_, _| true).unwrap();

    let findings = load_findings(&project_dir).unwrap();
    let mut rows: Vec<f32> = findings[0]
        .findings
        .iter()
        .filter(|finding| finding.text == "ガンマ電子工業")
        .map(|finding| finding.rect.y)
        .collect();
    rows.sort_by(f32::total_cmp);
    assert_eq!(rows, vec![0.0, 30.0]);
}

struct LatinDetector;

impl CandidateDetector for LatinDetector {
    fn detect(&self, _page_text: &str) -> Result<Vec<LlmCandidate>, InferenceError> {
        Ok(vec![LlmCandidate {
            category: "organization".to_string(),
            text: "Alpha Beta".to_string(),
            reason: String::new(),
        }])
    }
}

/// A name split at its space across a line break keeps the space.
#[test]
fn a_latin_name_split_at_a_space_is_recorded_as_the_model_wrote_it() {
    let tmp = tempfile::tempdir().unwrap();
    let input = tmp.path().join("spec.pdf");
    fs::write(&input, b"%PDF-1.7 fake body").unwrap();
    let project_dir = tmp.path().join("spec.menreiki");
    import(&input, &project_dir, &support::AnyDocument).unwrap();
    fs::create_dir_all(project_dir.join(OCR_DIR)).unwrap();
    let line = |text: &str, y: f32| OcrLine {
        text: text.to_string(),
        words: vec![Span {
            text: text.to_string(),
            rect: Rect {
                x: 0.0,
                y,
                width: 500.0,
                height: 20.0,
            },
        }],
    };
    let page = PageOcr {
        text_angle: 0.0,
        width: 1000,
        height: 1000,
        lines: vec![line("supplied by Alpha", 0.0), line("Beta Systems", 30.0)],
    };
    fs::write(
        page_ocr_path(&project_dir, 0),
        serde_json::to_string(&page).unwrap(),
    )
    .unwrap();

    llm_detect_pages(&project_dir, &LatinDetector, &mut |_, _| true).unwrap();

    let findings = load_findings(&project_dir).unwrap();
    let mut rows: Vec<f32> = findings[0]
        .findings
        .iter()
        .filter(|finding| finding.text == "Alpha Beta")
        .map(|finding| finding.rect.y)
        .collect();
    rows.sort_by(f32::total_cmp);
    assert_eq!(rows, vec![0.0, 30.0]);
}

struct SpacingDetector;

impl CandidateDetector for SpacingDetector {
    fn detect(&self, _page_text: &str) -> Result<Vec<LlmCandidate>, InferenceError> {
        let spelled = |text: &str| LlmCandidate {
            category: "organization".to_string(),
            text: text.to_string(),
            reason: String::new(),
        };
        Ok(vec![spelled("Alpha Beta"), spelled("AlphaBeta")])
    }
}

#[test]
fn one_place_is_recorded_once_however_the_model_spaces_the_name() {
    let tmp = tempfile::tempdir().unwrap();
    let input = tmp.path().join("spec.pdf");
    fs::write(&input, b"%PDF-1.7 fake body").unwrap();
    let project_dir = tmp.path().join("spec.menreiki");
    import(&input, &project_dir, &support::AnyDocument).unwrap();
    fs::create_dir_all(project_dir.join(OCR_DIR)).unwrap();
    let line = |text: &str, y: f32| OcrLine {
        text: text.to_string(),
        words: vec![Span {
            text: text.to_string(),
            rect: Rect {
                x: 0.0,
                y,
                width: 500.0,
                height: 20.0,
            },
        }],
    };
    let page = PageOcr {
        text_angle: 0.0,
        width: 1000,
        height: 1000,
        lines: vec![line("supplied by Alpha", 0.0), line("Beta Systems", 30.0)],
    };
    fs::write(
        page_ocr_path(&project_dir, 0),
        serde_json::to_string(&page).unwrap(),
    )
    .unwrap();

    llm_detect_pages(&project_dir, &SpacingDetector, &mut |_, _| true).unwrap();

    let places = load_findings(&project_dir).unwrap()[0].findings.len();
    assert_eq!(places, 2, "one finding per line, not one per spelling");
}

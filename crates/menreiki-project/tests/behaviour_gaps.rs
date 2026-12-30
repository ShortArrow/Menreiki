//! Behaviour the other suites leave unpinned: page numbering in the plan,
//! stray findings files, policy category terms in the audit, repeated-layout
//! candidates beside content findings, single-page detection, re-running
//! model detection, whitespace-insensitive ignores, and the Markdown
//! paragraph/heading thresholds.

mod support;

use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};

use image::{Rgba, RgbaImage};
use menreiki_audit::Verdict;
use menreiki_core::{Finding, OcrLine, PageOcr, Rect, Span};
use menreiki_inference::{
    CandidateDetector, ImageCandidateDetector, InferenceError, LlmCandidate,
};
use menreiki_lang_ja::builtin_rules;
use menreiki_ocr::{OcrEngine, OcrError};
use menreiki_policy::parse_policy;
use menreiki_project::{
    apply, audit_output, detect_pages, detect_single_page, import, llm_detect_pages,
    load_findings, load_manifest, page_findings_path, page_image_path, page_ocr_path,
    page_render_path, plan_path, render_markdown, save_project_settings, vlm_detect_pages,
    IgnoreEntry, ProjectSettings, FINDINGS_DIR, OCR_DIR, PAGES_DIR, RENDERS_DIR,
};

fn png(width: u32, height: u32) -> Vec<u8> {
    let image = RgbaImage::from_pixel(width, height, Rgba([200, 0, 0, 255]));
    let mut bytes = Vec::new();
    image::DynamicImage::ImageRgba8(image)
        .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
        .unwrap();
    bytes
}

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

fn finding(category: &str, text: &str) -> Finding {
    Finding {
        category: category.to_string(),
        text: text.to_string(),
        rect: Rect {
            x: 1.0,
            y: 1.0,
            width: 10.0,
            height: 5.0,
        },
        detector: "regex".to_string(),
        note: None,
        unlocated: false,
    }
}

fn write_findings(project_dir: &Path, page_index: u16, findings: &[Finding]) {
    fs::create_dir_all(project_dir.join(FINDINGS_DIR)).unwrap();
    fs::write(
        page_findings_path(project_dir, page_index),
        serde_json::to_string(findings).unwrap(),
    )
    .unwrap();
}

// ---- apply ----

fn two_page_project_with_images(tmp: &tempfile::TempDir) -> PathBuf {
    let project_dir = fresh_project(tmp);
    fs::create_dir_all(project_dir.join(PAGES_DIR)).unwrap();
    for index in 0..2 {
        write_ocr(&project_dir, index, vec![line("plain", 0.0, 0.0, 10.0, 10.0)]);
        fs::write(page_image_path(&project_dir, index), png(100, 100)).unwrap();
    }
    project_dir
}

#[test]
fn the_plan_numbers_pages_from_one() {
    let tmp = tempfile::tempdir().unwrap();
    let project_dir = two_page_project_with_images(&tmp);
    let policy = parse_policy("rules: []\n").unwrap();

    apply(&project_dir, &policy, Path::new("unused-font")).unwrap();

    let plan: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(plan_path(&project_dir)).unwrap()).unwrap();
    let pages: Vec<u64> = plan
        .as_array()
        .unwrap()
        .iter()
        .map(|page| page["page"].as_u64().unwrap())
        .collect();
    assert_eq!(pages, vec![1, 2]);
}

#[test]
fn apply_ignores_a_findings_file_for_a_page_beyond_the_document() {
    let tmp = tempfile::tempdir().unwrap();
    let project_dir = two_page_project_with_images(&tmp);
    for index in 0..3 {
        write_findings(&project_dir, index, &[finding("email", "a@example.com")]);
    }
    let policy = parse_policy("rules: []\n").unwrap();

    let summary = apply(&project_dir, &policy, Path::new("unused-font")).unwrap();

    assert_eq!(summary.page_count, 2);
}

// ---- audit ----

struct FixedTextOcr(String);

impl OcrEngine for FixedTextOcr {
    fn recognize(&self, _png: &[u8]) -> Result<PageOcr, OcrError> {
        Ok(PageOcr {
            width: 100,
            height: 100,
            lines: vec![line(&self.0, 1.0, 1.0, 10.0, 5.0)],
        })
    }
}

#[test]
fn a_category_rule_denies_only_findings_of_that_category() {
    let tmp = tempfile::tempdir().unwrap();
    let project_dir = fresh_project(&tmp);
    fs::create_dir_all(project_dir.join(RENDERS_DIR)).unwrap();
    fs::write(page_render_path(&project_dir, 0), png(100, 100)).unwrap();
    write_findings(
        &project_dir,
        0,
        &[finding("email", "taro@example.com"), finding("person", "山田太郎")],
    );
    let policy = parse_policy("rules:\n  - match: { category: email }\n    action: { type: mask }\n")
        .unwrap();
    // The person finding is still readable, but no rule covers its category.
    let engine = FixedTextOcr("担当 山田太郎".to_string());

    let report =
        audit_output(&project_dir, Some(&policy), &[], &engine, &mut |_, _| true).unwrap();

    assert_eq!(report.verdict, Verdict::Pass);
    assert_eq!(report.checked_terms, 1);
}

// ---- detect ----

#[test]
fn a_repeated_header_is_kept_beside_content_findings() {
    let tmp = tempfile::tempdir().unwrap();
    let project_dir = fresh_project(&tmp);
    for (index, email) in ["taro@example.com", "hanako@example.org"].iter().enumerate() {
        write_ocr(
            &project_dir,
            index as u16,
            vec![
                line("社内資料", 10.0, 10.0, 200.0, 20.0),
                line(&format!("mail {email}"), 10.0, 500.0, 400.0, 20.0),
            ],
        );
    }

    detect_pages(&project_dir, &builtin_rules()).unwrap();

    let pages = load_findings(&project_dir).unwrap();
    for page in &pages {
        assert!(
            page.findings.iter().any(|f| f.category == "email"),
            "{:?}",
            page.findings
        );
        assert!(
            page.findings.iter().any(|f| f.text == "社内資料"),
            "repeated header missing: {:?}",
            page.findings
        );
    }
}

#[test]
fn single_page_detection_counts_and_writes_that_page() {
    let tmp = tempfile::tempdir().unwrap();
    let project_dir = fresh_project(&tmp);
    write_ocr(
        &project_dir,
        0,
        vec![
            line("mail taro@example.com", 10.0, 10.0, 400.0, 20.0),
            line("mail hanako@example.org", 10.0, 100.0, 400.0, 20.0),
        ],
    );

    let count = detect_single_page(&project_dir, 0, &builtin_rules()).unwrap();

    assert_eq!(count, 2);
    let pages = load_findings(&project_dir).unwrap();
    assert_eq!(pages[0].findings.len(), 2);
}

#[test]
fn single_page_detection_without_ocr_finds_nothing_and_writes_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let project_dir = fresh_project(&tmp);

    let count = detect_single_page(&project_dir, 0, &builtin_rules()).unwrap();

    assert_eq!(count, 0);
    assert!(!page_findings_path(&project_dir, 0).exists());
}

#[test]
fn single_page_detection_drops_only_ignored_findings() {
    let tmp = tempfile::tempdir().unwrap();
    let project_dir = fresh_project(&tmp);
    write_ocr(
        &project_dir,
        0,
        vec![
            line("mail taro@example.com", 10.0, 10.0, 400.0, 20.0),
            line("mail hanako@example.org", 10.0, 100.0, 400.0, 20.0),
        ],
    );
    save_project_settings(
        &project_dir,
        &ProjectSettings {
            ignored: vec![IgnoreEntry::from("taro@example.com")],
            ..Default::default()
        },
    )
    .unwrap();

    let count = detect_single_page(&project_dir, 0, &builtin_rules()).unwrap();

    assert_eq!(count, 1);
    let pages = load_findings(&project_dir).unwrap();
    assert_eq!(pages[0].findings[0].text, "hanako@example.org");
}

// ---- llm / vlm merge ----

struct TwoCategoriesDetector;

impl CandidateDetector for TwoCategoriesDetector {
    fn detect(&self, _page_text: &str) -> Result<Vec<LlmCandidate>, InferenceError> {
        Ok(vec![
            LlmCandidate {
                category: "organization".to_string(),
                text: "ガンマ電子工業".to_string(),
                reason: String::new(),
            },
            LlmCandidate {
                category: "person".to_string(),
                text: "ガンマ電子工業".to_string(),
                reason: String::new(),
            },
        ])
    }
}

#[test]
fn the_same_text_under_two_categories_is_kept_twice() {
    let tmp = tempfile::tempdir().unwrap();
    let project_dir = fresh_project(&tmp);
    write_ocr(&project_dir, 0, vec![line("納入元はガンマ電子工業とする", 0.0, 0.0, 500.0, 20.0)]);

    llm_detect_pages(&project_dir, &TwoCategoriesDetector, &mut |_, _| true).unwrap();

    let pages = load_findings(&project_dir).unwrap();
    let mut categories: Vec<&str> = pages[0]
        .findings
        .iter()
        .map(|f| f.category.as_str())
        .collect();
    categories.sort();
    assert_eq!(categories, vec!["organization", "person"]);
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

// ---- manifest ----

#[test]
fn an_ignore_entry_matches_regardless_of_spacing_but_not_other_text() {
    let entry = IgnoreEntry::from("株式会社 アルファ");

    assert!(entry.matches("株式会社アルファ", "organization"));
    assert!(entry.matches("株式会社　アルファ", "organization"));
    assert!(!entry.matches("株式会社ベータ", "organization"));
}

#[test]
fn the_manifest_exposes_the_saved_settings() {
    let tmp = tempfile::tempdir().unwrap();
    let project_dir = fresh_project(&tmp);
    save_project_settings(
        &project_dir,
        &ProjectSettings {
            detectors: Some(vec!["email".to_string()]),
            ..Default::default()
        },
    )
    .unwrap();

    let manifest = load_manifest(&project_dir).unwrap();

    assert_eq!(
        manifest.settings().detectors,
        Some(vec!["email".to_string()])
    );
}

// ---- markdown ----

fn page_of(lines: Vec<OcrLine>) -> PageOcr {
    PageOcr {
        width: 1000,
        height: 1000,
        lines,
    }
}

#[test]
fn pages_are_separated_by_a_blank_line() {
    let markdown = render_markdown(&[
        page_of(vec![line("一枚目", 0.0, 10.0, 100.0, 10.0)]),
        page_of(vec![line("二枚目", 0.0, 10.0, 100.0, 10.0)]),
    ]);

    let second = markdown.find("二枚目").expect("second page text");
    let first = markdown.find("一枚目").expect("first page text");
    assert!(first < second);
    assert!(markdown[first..second].contains("\n\n"), "{markdown}");
}



#[test]
fn lines_without_a_box_do_not_lower_the_median_height() {
    let wordless = |text: &str| OcrLine {
        text: text.to_string(),
        words: Vec::new(),
    };
    let markdown = render_markdown(&[page_of(vec![
        wordless("枠なし一"),
        wordless("枠なし二"),
        line("本文", 0.0, 100.0, 100.0, 20.0),
    ])]);

    assert!(!markdown.contains("###"), "{markdown}");
}



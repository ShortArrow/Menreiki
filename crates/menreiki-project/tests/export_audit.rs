mod support;

use std::fs;
use std::io::Cursor;
use std::path::PathBuf;

use image::{Rgba, RgbaImage};
use menreiki_audit::Verdict;
use menreiki_core::{OcrLine, PageOcr, Rect, Span};
use menreiki_ocr::{OcrEngine, OcrError};
use menreiki_policy::parse_policy;
use menreiki_project::{
    audit_output, audit_report_path, export_pdf, import, page_render_path, AuditOutputError,
    AUDIT_DIR, RENDERS_DIR,
};

fn red_png(width: u32, height: u32) -> Vec<u8> {
    let image = RgbaImage::from_pixel(width, height, Rgba([200, 0, 0, 255]));
    let mut png = Vec::new();
    image::DynamicImage::ImageRgba8(image)
        .write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    png
}

fn project_with_renders(tmp: &tempfile::TempDir, page_count: u16) -> PathBuf {
    let input = tmp.path().join("spec.pdf");
    fs::write(&input, b"%PDF-1.7 fake body").unwrap();
    let project_dir = tmp.path().join("spec.menreiki");
    import(&input, &project_dir, &support::AnyDocument).unwrap();
    fs::create_dir_all(project_dir.join(RENDERS_DIR)).unwrap();
    for index in 0..page_count {
        fs::write(page_render_path(&project_dir, index), red_png(100, 100)).unwrap();
    }
    project_dir
}

struct FixedTextOcr {
    per_page: Vec<String>,
    calls: std::cell::Cell<usize>,
}

impl OcrEngine for FixedTextOcr {
    fn recognize(&self, _png: &[u8]) -> Result<PageOcr, OcrError> {
        let index = self.calls.get();
        self.calls.set(index + 1);
        let text = self.per_page[index].clone();
        Ok(PageOcr {
            text_angle: 0.0,
            width: 100,
            height: 100,
            lines: vec![OcrLine {
                text: text.clone(),
                words: vec![Span {
                    text,
                    rect: Rect {
                        x: 1.0,
                        y: 1.0,
                        width: 10.0,
                        height: 5.0,
                    },
                }],
            }],
        })
    }
}

#[test]
fn export_builds_sanitized_pdf_from_renders() {
    let tmp = tempfile::tempdir().unwrap();
    let project_dir = project_with_renders(&tmp, 2);

    let output = export_pdf(&project_dir, 300, None).unwrap();

    let bytes = fs::read(output).unwrap();
    assert!(bytes.starts_with(b"%PDF-1.4"));
    assert!(String::from_utf8_lossy(&bytes[..1000]).contains("/Count 2"));
}

#[test]
fn export_includes_only_the_selected_pages() {
    let tmp = tempfile::tempdir().unwrap();
    let project_dir = project_with_renders(&tmp, 3);

    // Keep only pages 1 and 3 (0-based 0 and 2).
    let output = export_pdf(&project_dir, 300, Some(&[0, 2])).unwrap();

    let bytes = fs::read(output).unwrap();
    assert!(String::from_utf8_lossy(&bytes[..1000]).contains("/Count 2"));
}

#[test]
fn export_with_an_empty_selection_is_no_pages() {
    let tmp = tempfile::tempdir().unwrap();
    let project_dir = project_with_renders(&tmp, 2);

    assert!(export_pdf(&project_dir, 300, Some(&[])).is_err());
}

#[test]
fn export_images_copies_selected_pages_and_clears_stale_output() {
    let tmp = tempfile::tempdir().unwrap();
    let project_dir = project_with_renders(&tmp, 3);

    let out = menreiki_project::export_images(&project_dir, None).unwrap();
    assert_eq!(fs::read_dir(&out).unwrap().count(), 3);
    assert!(out.join("page-0001.png").exists());

    // A narrower re-export must not leave pages from the previous run.
    let out = menreiki_project::export_images(&project_dir, Some(&[1])).unwrap();
    assert_eq!(fs::read_dir(&out).unwrap().count(), 1);
    assert!(out.join("page-0002.png").exists());
}

struct CorrectingOcr;

impl OcrEngine for CorrectingOcr {
    fn recognize(&self, png: &[u8]) -> Result<PageOcr, OcrError> {
        self.recognize_readings(png).map(|mut readings| readings.remove(0))
    }

    fn recognize_readings(&self, png: &[u8]) -> Result<Vec<PageOcr>, OcrError> {
        let fixed = FixedTextOcr {
            per_page: vec!["アルファ".to_string(), "アルフア".to_string()],
            calls: std::cell::Cell::new(0),
        };
        Ok(vec![fixed.recognize(png)?, fixed.recognize(png)?])
    }
}

// PRD 15.1: 監査は、エンジンが返したままの読みと、かなの大きさを判定し直した読みの
// 両方で禁止語を探す。
#[test]
fn audit_fails_when_only_the_engines_own_reading_holds_the_term() {
    let tmp = tempfile::tempdir().unwrap();
    let project_dir = project_with_renders(&tmp, 1);
    let terms = ["アルフア".to_string()];

    let report =
        audit_output(&project_dir, None, &terms, &CorrectingOcr, &mut |_, _| true).unwrap();

    assert_eq!(report.verdict, Verdict::Fail);
    assert_eq!(report.page_count, 1);
}

#[test]
fn audit_fails_when_a_denied_term_is_still_readable() {
    let tmp = tempfile::tempdir().unwrap();
    let project_dir = project_with_renders(&tmp, 2);
    let engine = FixedTextOcr {
        per_page: vec!["clean page".to_string(), "call 株式会社アルファ".to_string()],
        calls: std::cell::Cell::new(0),
    };

    let report = audit_output(
        &project_dir,
        None,
        &["株式会社アルファ".to_string()],
        &engine,
        &mut |_, _| true,
    )
    .unwrap();

    assert_eq!(report.verdict, Verdict::Fail);
    assert_eq!(report.residuals.len(), 1);
    assert_eq!(report.residuals[0].page, 2);
    assert!(audit_report_path(&project_dir).exists());
}

// PRD 15.1: かなの大きさだけが禁止語と違う文字列は、残存とせず、目で確認する場所として
// ページと位置を付けて報告する。
#[test]
fn audit_report_lists_a_text_that_differs_in_kana_size_only() {
    let tmp = tempfile::tempdir().unwrap();
    let project_dir = project_with_renders(&tmp, 1);
    let engine = FixedTextOcr {
        per_page: vec!["納入元はキヤノンです".to_string()],
        calls: std::cell::Cell::new(0),
    };

    audit_output(&project_dir, None, &["キャノン".to_string()], &engine, &mut |_, _| true)
        .unwrap();

    let written = fs::read_to_string(audit_report_path(&project_dir)).unwrap();
    let report: serde_json::Value = serde_json::from_str(&written).unwrap();
    assert_eq!(report["verdict"], "pass-with-warnings");
    assert_eq!(report["residuals"], serde_json::json!([]));
    assert_eq!(
        report["kana_size_differences"],
        serde_json::json!([{
            "page": 1,
            "term": "キャノン",
            "text": "キヤノン",
            "rect": { "x": 1.0, "y": 1.0, "width": 10.0, "height": 5.0 }
        }])
    );
}

#[test]
fn audit_passes_when_terms_are_gone_and_uses_policy_terms() {
    let tmp = tempfile::tempdir().unwrap();
    let project_dir = project_with_renders(&tmp, 1);
    let policy = parse_policy(
        "rules:\n  - match: { text: 株式会社アルファ }\n    action: { type: replace, value: 開発会社A }\n",
    )
    .unwrap();
    let engine = FixedTextOcr {
        per_page: vec!["開発会社Aの資料".to_string()],
        calls: std::cell::Cell::new(0),
    };

    let report = audit_output(&project_dir, Some(&policy), &[], &engine, &mut |_, _| true).unwrap();

    assert_eq!(report.verdict, Verdict::Pass);
    assert_eq!(report.checked_terms, 1);
}

fn fixed_ocr(page_count: usize) -> FixedTextOcr {
    FixedTextOcr {
        per_page: vec!["clean page".to_string(); page_count],
        calls: std::cell::Cell::new(0),
    }
}

#[test]
fn audit_with_only_region_rules_reports_they_are_not_checked() {
    let tmp = tempfile::tempdir().unwrap();
    let project_dir = project_with_renders(&tmp, 1);
    let policy = parse_policy(
        r#"
rules:
  - match: { region: { x: 0, y: 900, width: 1000, height: 100 }, pages: all }
    action: { type: remove }
  - match: { region: { x: 0, y: 900, width: 1000, height: 100 }, pages: all }
    action: { type: mask }
  - match: { region: { x: 0, y: 900, width: 1000, height: 100 }, pages: all }
    action: { type: replace, value: X }
"#,
    )
    .unwrap();
    let engine = fixed_ocr(1);

    let result = audit_output(&project_dir, Some(&policy), &[], &engine, &mut |_, _| true);

    assert!(matches!(result, Err(AuditOutputError::NoTextTerms(3))));
    assert!(!audit_report_path(&project_dir).exists());
    assert_eq!(engine.calls.get(), 0);
}

#[test]
fn audit_with_only_a_kept_region_has_no_terms() {
    let tmp = tempfile::tempdir().unwrap();
    let project_dir = project_with_renders(&tmp, 1);
    let policy = parse_policy(
        "rules:\n  - match: { region: { x: 0, y: 900, width: 1000, height: 100 }, pages: all }\n    action: { type: keep }\n",
    )
    .unwrap();
    let engine = fixed_ocr(1);

    let result = audit_output(&project_dir, Some(&policy), &[], &engine, &mut |_, _| true);

    assert!(matches!(result, Err(AuditOutputError::NoTerms)));
    assert_eq!(engine.calls.get(), 0);
}

#[test]
fn audit_without_policy_or_words_has_no_terms() {
    let tmp = tempfile::tempdir().unwrap();
    let project_dir = project_with_renders(&tmp, 1);
    let engine = fixed_ocr(1);

    let result = audit_output(&project_dir, None, &[], &engine, &mut |_, _| true);

    assert!(matches!(result, Err(AuditOutputError::NoTerms)));
    assert_eq!(engine.calls.get(), 0);
}

#[test]
fn audit_with_mixed_rules_checks_only_the_text_terms() {
    let tmp = tempfile::tempdir().unwrap();
    let project_dir = project_with_renders(&tmp, 1);
    let policy = parse_policy(
        r#"
rules:
  - match: { text: 株式会社アルファ }
    action: { type: replace, value: 開発会社A }
  - match: { region: { x: 0, y: 900, width: 1000, height: 100 }, pages: all }
    action: { type: mask }
"#,
    )
    .unwrap();
    let engine = fixed_ocr(1);

    let report = audit_output(&project_dir, Some(&policy), &[], &engine, &mut |_, _| true).unwrap();

    assert_eq!(report.verdict, Verdict::Pass);
    assert_eq!(report.checked_terms, 1);
}

#[test]
fn no_text_terms_message_names_the_count_and_visual_check() {
    let message = AuditOutputError::NoTextTerms(2).to_string();
    assert!(message.contains('2'));
    assert!(message.contains("visual"));
}

#[test]
fn audit_reports_each_page_after_it_is_recognized() {
    let tmp = tempfile::tempdir().unwrap();
    let project_dir = project_with_renders(&tmp, 3);
    let engine = fixed_ocr(3);
    let mut calls = Vec::new();

    let report = audit_output(
        &project_dir,
        None,
        &["株式会社アルファ".to_string()],
        &engine,
        &mut |page_index, total| {
            assert_eq!(engine.calls.get(), page_index as usize + 1);
            calls.push((page_index, total));
            true
        },
    )
    .unwrap();

    assert_eq!(calls, vec![(0, 3), (1, 3), (2, 3)]);
    assert_eq!(report.verdict, Verdict::Pass);
    assert!(audit_report_path(&project_dir).exists());
}

#[test]
fn audit_cancelled_on_the_first_page_writes_no_report() {
    let tmp = tempfile::tempdir().unwrap();
    let project_dir = project_with_renders(&tmp, 3);
    let engine = fixed_ocr(3);

    let result = audit_output(
        &project_dir,
        None,
        &["株式会社アルファ".to_string()],
        &engine,
        &mut |_, _| false,
    );

    assert!(matches!(result, Err(AuditOutputError::Cancelled)));
    assert_eq!(engine.calls.get(), 1);
    assert!(!audit_report_path(&project_dir).exists());
}

#[test]
fn audit_cancelled_on_the_last_page_keeps_the_previous_report() {
    let tmp = tempfile::tempdir().unwrap();
    let project_dir = project_with_renders(&tmp, 2);
    fs::create_dir_all(project_dir.join(AUDIT_DIR)).unwrap();
    fs::write(audit_report_path(&project_dir), b"previous").unwrap();
    let engine = fixed_ocr(2);

    let result = audit_output(
        &project_dir,
        None,
        &["株式会社アルファ".to_string()],
        &engine,
        &mut |page_index, total| (page_index, total) != (1, 2),
    );

    assert!(matches!(result, Err(AuditOutputError::Cancelled)));
    assert_eq!(
        fs::read(audit_report_path(&project_dir)).unwrap(),
        b"previous"
    );
}

#[test]
fn audit_without_terms_fails_before_any_page() {
    let tmp = tempfile::tempdir().unwrap();
    let project_dir = project_with_renders(&tmp, 2);
    let engine = fixed_ocr(2);
    let mut called = false;

    let result = audit_output(&project_dir, None, &[], &engine, &mut |_, _| {
        called = true;
        true
    });

    assert!(matches!(result, Err(AuditOutputError::NoTerms)));
    assert!(!called);
    assert_eq!(engine.calls.get(), 0);
}

#[test]
fn audit_without_renders_fails_before_any_page() {
    let tmp = tempfile::tempdir().unwrap();
    let project_dir = project_with_renders(&tmp, 0);
    let engine = fixed_ocr(0);
    let mut called = false;

    let result = audit_output(
        &project_dir,
        None,
        &["株式会社アルファ".to_string()],
        &engine,
        &mut |_, _| {
            called = true;
            true
        },
    );

    assert!(matches!(result, Err(AuditOutputError::NoRenders)));
    assert!(!called);
    assert_eq!(engine.calls.get(), 0);
}

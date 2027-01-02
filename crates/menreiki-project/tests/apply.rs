mod support;

use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::fs;

use image::{Rgba, RgbaImage};
use menreiki_core::{OcrLine, PageOcr, Rect, Span};
use menreiki_lang_ja::builtin_rules;
use menreiki_policy::parse_policy;
use menreiki_project::{
    apply, detect_pages, import, page_image_path, page_ocr_path, page_render_path, plan_path,
    OCR_DIR, PAGES_DIR,
};

const RED: Rgba<u8> = Rgba([200, 0, 0, 255]);
const WHITE: Rgba<u8> = Rgba([255, 255, 255, 255]);
const BLACK: Rgba<u8> = Rgba([0, 0, 0, 255]);

fn red_png(width: u32, height: u32) -> Vec<u8> {
    let image = RgbaImage::from_pixel(width, height, RED);
    let mut png = Vec::new();
    image::DynamicImage::ImageRgba8(image)
        .write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    png
}

fn page_ocr(line_text: &str, word: &str, rect: Rect) -> PageOcr {
    PageOcr {
        text_angle: 0.0,
        width: 100,
        height: 100,
        lines: vec![OcrLine {
            text: line_text.to_string(),
            words: vec![Span {
                text: word.to_string(),
                rect,
            }],
        }],
    }
}

fn project_fixture(tmp: &tempfile::TempDir) -> PathBuf {
    let input = tmp.path().join("spec.pdf");
    fs::write(&input, b"%PDF-1.7 fake body").unwrap();
    let project_dir = tmp.path().join("spec.menreiki");
    import(&input, &project_dir, &support::AnyDocument).unwrap();

    fs::create_dir_all(project_dir.join(PAGES_DIR)).unwrap();
    fs::create_dir_all(project_dir.join(OCR_DIR)).unwrap();
    for (index, ocr) in [
        page_ocr(
            "taro@example.com",
            "taro@example.com",
            Rect {
                x: 10.0,
                y: 10.0,
                width: 60.0,
                height: 10.0,
            },
        ),
        page_ocr(
            "clean page",
            "clean",
            Rect {
                x: 10.0,
                y: 40.0,
                width: 30.0,
                height: 10.0,
            },
        ),
    ]
    .iter()
    .enumerate()
    {
        fs::write(page_image_path(&project_dir, index as u16), red_png(100, 100)).unwrap();
        fs::write(
            page_ocr_path(&project_dir, index as u16),
            serde_json::to_string(ocr).unwrap(),
        )
        .unwrap();
    }
    detect_pages(&project_dir, &builtin_rules()).unwrap();
    project_dir
}

fn pixel(path: &Path, x: u32, y: u32) -> Rgba<u8> {
    let image = image::open(path).unwrap().into_rgba8();
    *image.get_pixel(x, y)
}

#[test]
fn apply_masks_findings_and_erases_region_on_all_pages() {
    let tmp = tempfile::tempdir().unwrap();
    let project_dir = project_fixture(&tmp);
    let policy = parse_policy(
        r"
rules:
  - match: { category: email }
    action: { type: mask }
  - match:
      region: { x: 0, y: 80, width: 100, height: 20 }
      pages: all
    action: { type: remove }
",
    )
    .unwrap();

    let summary = apply(&project_dir, &policy, Path::new("unused-font")).unwrap();

    assert_eq!(summary.page_count, 2);
    assert_eq!(summary.edit_count, 3);
    assert!(plan_path(&project_dir).exists());

    let first = page_render_path(&project_dir, 0);
    assert_eq!(pixel(&first, 30, 15), BLACK);
    assert_eq!(pixel(&first, 50, 90), WHITE);
    assert_eq!(pixel(&first, 50, 50), RED);

    let second = page_render_path(&project_dir, 1);
    assert_eq!(pixel(&second, 50, 90), WHITE);
    assert_eq!(pixel(&second, 50, 50), RED);
}

#[test]
fn apply_replaces_text_using_a_real_font() {
    let tmp = tempfile::tempdir().unwrap();
    let project_dir = project_fixture(&tmp);
    let policy = parse_policy(
        r"
rules:
  - match: { text: taro@example.com }
    action: { type: replace, value: mail-A }
",
    )
    .unwrap();

    let summary = apply(
        &project_dir,
        &policy,
        Path::new(r"C:\Windows\Fonts\msgothic.ttc"),
    )
    .unwrap();

    assert_eq!(summary.edit_count, 1);
    let first = page_render_path(&project_dir, 0);
    let image = image::open(&first).unwrap().into_rgba8();
    let mut region = Vec::new();
    for x in 10..70 {
        for y in 10..20 {
            region.push(*image.get_pixel(x, y));
        }
    }
    assert!(region.iter().all(|p| *p != RED));
    assert!(region.iter().any(|p| p.0[0] < 128));
}

#[test]
fn a_region_that_is_not_a_number_stops_apply_before_anything_is_written() {
    let tmp = tempfile::tempdir().unwrap();
    let project_dir = project_fixture(&tmp);
    let good = parse_policy("rules:\n  - match: { category: email }\n    action: { type: mask }\n").unwrap();
    apply(&project_dir, &good, Path::new("unused-font")).unwrap();
    let saved = |path: &Path| fs::read(path).unwrap();
    let plan = saved(&plan_path(&project_dir));
    let render = saved(&page_render_path(&project_dir, 0));

    let bad = parse_policy(
        "rules:\n  - match: { category: email }\n    action: { type: remove }\n  - match: { region: { x: .nan, y: 0, width: 10, height: 10 } }\n    action: { type: mask }\n",
    )
    .unwrap();
    apply(&project_dir, &bad, Path::new("unused-font")).expect_err("the region cannot be hidden");

    assert_eq!(saved(&plan_path(&project_dir)), plan);
    assert_eq!(saved(&page_render_path(&project_dir, 0)), render);
}

#[test]
fn page_images_of_another_size_than_the_ocr_result_stop_apply() {
    // `analyze --only render --dpi N` replaces the images and leaves the OCR
    // result and the findings with positions of the old size.
    let tmp = tempfile::tempdir().unwrap();
    let project_dir = project_fixture(&tmp);
    let earlier_render = page_render_path(&project_dir, 0);
    fs::create_dir_all(earlier_render.parent().unwrap()).unwrap();
    fs::write(&earlier_render, b"earlier run").unwrap();

    for size in [50, 200] {
        fs::write(page_image_path(&project_dir, 1), red_png(size, size)).unwrap();
        for matcher in ["category: email", "text: clean", "region: { x: 0, y: 0, width: 9, height: 9 }"] {
            let policy = parse_policy(&format!(
                "rules:\n  - match: {{ {matcher} }}\n    action: {{ type: mask }}\n",
            ))
            .unwrap();

            let error = apply(&project_dir, &policy, Path::new("unused-font"))
                .expect_err(matcher)
                .to_string();

            assert!(error.contains("page 2"), "{error}");
            assert!(!plan_path(&project_dir).exists());
            assert_eq!(fs::read(&earlier_render).unwrap(), b"earlier run");
        }
    }
}

#[test]
fn the_size_error_names_the_full_analysis_and_warns_against_a_narrower_one() {
    let tmp = tempfile::tempdir().unwrap();
    let project_dir = project_fixture(&tmp);
    fs::write(page_image_path(&project_dir, 1), red_png(50, 50)).unwrap();
    let policy =
        parse_policy("rules:\n  - match: { category: email }\n    action: { type: mask }\n").unwrap();

    let error = apply(&project_dir, &policy, Path::new("unused-font"))
        .expect_err("the image has another size")
        .to_string();

    // the sentence is shown untranslated, so it must quote the app's labels
    // exactly, in both languages
    let labels = include_str!("../../../apps/desktop/src/i18n.tsx");
    for (key, quoted) in [
        ("reanalyze", ["Re-analyze…", "再解析…"]),
        ("reanalyzeAll", ["Everything (from scratch)", "すべて（最初から）"]),
        ("reanalyzeOcr", ["OCR and detection only", "OCRのみ＋検出"]),
    ] {
        for label in quoted {
            let entry = format!("\"review.{key}\": \"{label}\"");
            assert!(labels.contains(&entry), "not a label of the app: {entry}");
        }
    }
    // every clause changes what a person does next, so the whole text counts
    assert_eq!(
        error,
        "page 2: the image is 50 x 50 pixels but its text was recognized at 100 x 100; \
         in the app, choose 'Re-analyze…' ('再解析…') then 'Everything (from scratch)' ('すべて（最初から）'), or in the CLI run menreiki analyze <project> without --only or --resume; \
         hand-added findings and findings suggested by an LLM/VLM are deleted and both must be made again; \
         check hand-drawn regions, policy-file regions, and per-place text alignment, and set again \
         only those that are out of place; \
         do not use 'OCR and detection only' ('OCRのみ＋検出') or --only ocr, and do not re-analyze a single page: apply may then paint the wrong place and still report success"
    );
}

#[test]
fn a_policy_that_only_keeps_accepts_page_images_of_another_size() {
    let tmp = tempfile::tempdir().unwrap();
    let project_dir = project_fixture(&tmp);
    fs::write(page_image_path(&project_dir, 1), red_png(50, 50)).unwrap();
    let policy =
        parse_policy("rules:\n  - match: { category: email }\n    action: { type: keep }\n").unwrap();

    apply(&project_dir, &policy, Path::new("unused-font")).expect("nothing is to be hidden");
}

/// Specification: docs/PRD.jp.md 12.7. A page whose image cannot be read is
/// named, so the person knows which page to analyse again.
#[test]
fn an_unreadable_page_image_stops_apply_and_names_the_page() {
    let policy = parse_policy(
        "rules:\n  - match: { region: { x: 0, y: 80, width: 100, height: 20 }, pages: portrait }\n    action: { type: remove }\n",
    )
    .unwrap();
    for broken in ["not an image", "cut off", "missing"] {
        let tmp = tempfile::tempdir().unwrap();
        let project_dir = project_fixture(&tmp);
        let image = page_image_path(&project_dir, 1);
        if broken == "missing" {
            fs::remove_file(&image).unwrap();
        } else if broken == "cut off" {
            // The header with the size is whole, the picture after it is not.
            let png = fs::read(&image).unwrap();
            fs::write(&image, &png[..50]).unwrap();
        } else {
            fs::write(&image, b"no image").unwrap();
        }

        let error = apply(&project_dir, &policy, Path::new("unused-font"))
            .unwrap_err()
            .to_string();

        assert!(error.contains("page 2"), "{broken}: {error}");
        if broken != "cut off" {
            assert!(!page_render_path(&project_dir, 0).exists());
        }
    }
}

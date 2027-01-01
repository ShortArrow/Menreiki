//! A box drawn by hand belongs to the page image it was drawn on.

mod support;

use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};

use image::{Rgba, RgbaImage};
use menreiki_core::{Finding, PageOcr, Rect};
use menreiki_policy::parse_policy;
use menreiki_project::{
    add_manual_finding, apply, detect_pages, detect_single_page, import, load_findings,
    page_findings_path, page_image_path, page_ocr_path, page_render_path, OCR_DIR, PAGES_DIR,
};

const RED: Rgba<u8> = Rgba([200, 0, 0, 255]);
const BLACK: Rgba<u8> = Rgba([0, 0, 0, 255]);
const DRAWN: Rect = Rect { x: 20.0, y: 20.0, width: 20.0, height: 10.0 };
const DOUBLED: Rect = Rect { x: 40.0, y: 40.0, width: 40.0, height: 20.0 };

fn store_image(project: &Path, (width, height): (u32, u32)) {
    let mut png = Vec::new();
    image::DynamicImage::ImageRgba8(RgbaImage::from_pixel(width, height, RED))
        .write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    fs::write(page_image_path(project, 0), png).unwrap();
}

fn store_ocr(project: &Path, (width, height): (u32, u32)) {
    let ocr = PageOcr { text_angle: 0.0, width, height, lines: Vec::new() };
    fs::write(page_ocr_path(project, 0), serde_json::to_string(&ocr).unwrap()).unwrap();
}

/// Stores what analysing the one page at a given resolution leaves behind.
fn analyze_at(project: &Path, size: (u32, u32)) {
    store_image(project, size);
    store_ocr(project, size);
    detect_pages(project, &[]).unwrap();
}

fn draw_on(project: &Path, shown: (u32, u32)) {
    add_manual_finding(project, 0, DRAWN, shown, "organization", "SECRET").unwrap();
}

/// A project whose only page is 100 pixels wide and carries one hand-drawn box.
fn boxed_at_100(tmp: &tempfile::TempDir) -> PathBuf {
    let input = tmp.path().join("spec.pdf");
    fs::write(&input, b"%PDF-1.7 fake body").unwrap();
    let project = tmp.path().join("spec.menreiki");
    import(&input, &project, &support::AnyDocument).unwrap();
    fs::create_dir_all(project.join(PAGES_DIR)).unwrap();
    fs::create_dir_all(project.join(OCR_DIR)).unwrap();
    analyze_at(&project, (100, 100));
    draw_on(&project, (100, 100));
    project
}

fn the_box(project: &Path) -> Finding {
    let findings = load_findings(project).unwrap().remove(0).findings;
    assert_eq!(findings.len(), 1);
    findings[0].clone()
}

// PRD 13.1: 「記録したサイズが保存中のページ画像のサイズと異なる場合は、」
#[test]
fn a_hand_drawn_box_is_painted_at_the_same_place_of_a_larger_image() {
    for matcher in ["category: organization", "text: SECRET"] {
        let tmp = tempfile::tempdir().unwrap();
        let project = boxed_at_100(&tmp);
        analyze_at(&project, (200, 200));
        let policy = parse_policy(&format!(
            "rules:\n  - match: {{ {matcher} }}\n    action: {{ type: mask }}\n"
        ))
        .unwrap();

        apply(&project, &policy, Path::new("no-font-needed")).unwrap();

        let render = image::open(page_render_path(&project, 0)).unwrap().into_rgba8();
        assert_eq!(*render.get_pixel(75, 55), BLACK, "{matcher}");
        assert_eq!(*render.get_pixel(25, 25), RED, "{matcher}");
    }
}

#[test]
fn a_box_moved_to_another_size_carries_that_size() {
    let tmp = tempfile::tempdir().unwrap();
    let project = boxed_at_100(&tmp);

    analyze_at(&project, (200, 200));
    assert_eq!((the_box(&project).rect, the_box(&project).page_size), (DOUBLED, Some((200, 200))));

    detect_pages(&project, &[]).unwrap();
    assert_eq!(the_box(&project).rect, DOUBLED, "moved twice");

    analyze_at(&project, (100, 100));
    assert_eq!((the_box(&project).rect, the_box(&project).page_size), (DRAWN, Some((100, 100))));
}

#[test]
fn width_and_height_follow_their_own_ratio() {
    let tmp = tempfile::tempdir().unwrap();
    let project = boxed_at_100(&tmp);

    analyze_at(&project, (200, 300));

    assert_eq!(the_box(&project).rect, Rect { x: 40.0, y: 60.0, width: 40.0, height: 30.0 });
}

#[test]
fn a_box_is_moved_when_one_page_is_detected_alone() {
    let tmp = tempfile::tempdir().unwrap();
    let project = boxed_at_100(&tmp);
    store_image(&project, (200, 200));
    store_ocr(&project, (200, 200));

    detect_single_page(&project, 0, &[]).unwrap();

    assert_eq!(the_box(&project).rect, DOUBLED);
}

/// The reviewer sees the page image, which can be newer than the OCR result.
#[test]
fn a_box_belongs_to_the_image_shown_and_not_to_an_older_ocr_result() {
    let tmp = tempfile::tempdir().unwrap();
    let project = boxed_at_100(&tmp);
    fs::remove_file(page_findings_path(&project, 0)).unwrap();
    store_image(&project, (200, 200));
    draw_on(&project, (200, 200));
    detect_pages(&project, &[]).unwrap();
    assert_eq!(the_box(&project).rect, DRAWN, "moved to the older OCR result");

    analyze_at(&project, (200, 200));

    assert_eq!(the_box(&project).rect, DRAWN);
}

/// The screen can still show an earlier image, such as an old render.
#[test]
fn a_box_drawn_on_an_earlier_image_is_stored_at_its_place_on_the_present_one() {
    let tmp = tempfile::tempdir().unwrap();
    let project = boxed_at_100(&tmp);
    fs::remove_file(page_findings_path(&project, 0)).unwrap();
    store_image(&project, (200, 200));

    draw_on(&project, (100, 100));

    assert_eq!((the_box(&project).rect, the_box(&project).page_size), (DOUBLED, Some((200, 200))));
}

#[test]
fn the_same_numbers_on_an_image_of_another_size_are_another_place() {
    let tmp = tempfile::tempdir().unwrap();
    let project = boxed_at_100(&tmp);
    store_image(&project, (200, 200));

    draw_on(&project, (200, 200));
    detect_pages(&project, &[]).unwrap();

    let findings = load_findings(&project).unwrap().remove(0).findings;
    let rects: Vec<Rect> = findings.iter().map(|finding| finding.rect).collect();
    assert_eq!(rects, [DOUBLED, DRAWN]);
}

#[test]
fn each_page_uses_the_size_of_its_own_image() {
    let tmp = tempfile::tempdir().unwrap();
    let project = boxed_at_100(&tmp);
    for (from, to) in [
        (page_image_path(&project, 0), page_image_path(&project, 1)),
        (page_ocr_path(&project, 0), page_ocr_path(&project, 1)),
        (page_findings_path(&project, 0), page_findings_path(&project, 1)),
    ] {
        fs::copy(from, to).unwrap();
    }

    analyze_at(&project, (200, 200));

    let pages = load_findings(&project).unwrap();
    assert_eq!((pages[0].findings[0].rect, pages[1].findings[0].rect), (DOUBLED, DRAWN));
}

/// Only the image is made again, twice, with a detection in between.
#[test]
fn a_box_is_right_after_the_image_goes_to_another_size_and_back() {
    let tmp = tempfile::tempdir().unwrap();
    let project = boxed_at_100(&tmp);
    store_image(&project, (200, 200));
    detect_pages(&project, &[]).unwrap();
    assert_eq!(the_box(&project).rect, DOUBLED);

    store_image(&project, (100, 100));

    assert_eq!(the_box(&project).rect, DRAWN);
}

/// Otherwise each change of size would round the numbers once more.
#[test]
fn the_stored_box_stays_as_it_was_drawn() {
    let tmp = tempfile::tempdir().unwrap();
    let project = boxed_at_100(&tmp);
    let before = fs::read_to_string(page_findings_path(&project, 0)).unwrap();

    analyze_at(&project, (200, 300));

    assert_eq!(fs::read_to_string(page_findings_path(&project, 0)).unwrap(), before);
}

/// Projects made before the size was recorded keep opening and applying.
#[test]
fn a_box_without_a_recorded_size_stays_where_it_is() {
    let tmp = tempfile::tempdir().unwrap();
    let project = boxed_at_100(&tmp);
    let path = page_findings_path(&project, 0);
    let mut stored: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    stored[0].as_object_mut().unwrap().remove("page_size").expect("a size was recorded");
    fs::write(&path, stored.to_string()).unwrap();

    analyze_at(&project, (200, 200));

    assert_eq!(the_box(&project).rect, DRAWN);
    assert!(!fs::read_to_string(&path).unwrap().contains("page_size"));
}

//! Cells P6 of docs/BEHAVIOUR.jp.md for the Markdown export: after an
//! interrupted apply, the original page text must not leave as sanitized.md.

mod support;

use std::fs;
use std::path::Path;

use menreiki_core::PageOcr;
use menreiki_ocr::{OcrEngine, OcrError};
use menreiki_project::{export_markdown, import, page_image_path, page_render_path, plan_path};

struct BlankOcr;

impl OcrEngine for BlankOcr {
    fn recognize(&self, _png: &[u8]) -> Result<PageOcr, OcrError> {
        Ok(PageOcr {
            text_angle: 0.0,
            width: 10,
            height: 10,
            lines: Vec::new(),
        })
    }
}

fn project_with_pages(tmp: &Path, pages: u16) -> std::path::PathBuf {
    let input = tmp.join("spec.pdf");
    fs::write(&input, b"%PDF-1.7 fake body").unwrap();
    let project_dir = tmp.join("spec.menreiki");
    import(&input, &project_dir, &support::AnyDocument).unwrap();
    for index in 0..pages {
        let page = page_image_path(&project_dir, index);
        fs::create_dir_all(page.parent().unwrap()).unwrap();
        fs::write(page, b"original").unwrap();
    }
    project_dir
}

#[test]
fn given_an_apply_stopped_before_its_first_page_when_exporting_markdown_then_it_refuses() {
    let tmp = tempfile::tempdir().unwrap();
    let project_dir = project_with_pages(tmp.path(), 2);
    let plan = plan_path(&project_dir);
    fs::create_dir_all(plan.parent().unwrap()).unwrap();
    fs::write(plan, "[]").unwrap();

    assert!(
        export_markdown(&project_dir, &BlankOcr, &mut |_, _| {}).is_err(),
        "the original pages must not be recognized once apply has started"
    );
}

#[test]
fn given_three_pages_and_an_apply_stopped_after_page_one_when_exporting_markdown_then_it_refuses() {
    let tmp = tempfile::tempdir().unwrap();
    let project_dir = project_with_pages(tmp.path(), 3);
    let render = page_render_path(&project_dir, 0);
    fs::create_dir_all(render.parent().unwrap()).unwrap();
    fs::write(render, b"masked").unwrap();

    assert!(
        export_markdown(&project_dir, &BlankOcr, &mut |_, _| {}).is_err(),
        "a one-page Markdown of a three-page document must not be written as if complete"
    );
}

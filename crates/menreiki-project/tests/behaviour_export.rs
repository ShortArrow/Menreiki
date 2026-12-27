//! Cells P6 of docs/BEHAVIOUR.jp.md: export after an interrupted apply.

use std::fs;
use std::io::Cursor;

use image::{Rgba, RgbaImage};
use menreiki_project::{export_pdf, import, page_image_path, page_render_path, plan_path};

fn png() -> Vec<u8> {
    let image = RgbaImage::from_pixel(10, 10, Rgba([200, 0, 0, 255]));
    let mut out = Vec::new();
    image::DynamicImage::ImageRgba8(image)
        .write_to(&mut Cursor::new(&mut out), image::ImageFormat::Png)
        .unwrap();
    out
}

#[test]
fn given_three_pages_and_an_apply_stopped_after_page_one_when_exporting_then_it_refuses() {
    let tmp = tempfile::tempdir().unwrap();
    let input = tmp.path().join("spec.pdf");
    fs::write(&input, b"%PDF-1.7 fake body").unwrap();
    let project_dir = tmp.path().join("spec.menreiki");
    import(&input, &project_dir).unwrap();
    for index in 0..3 {
        let page = page_image_path(&project_dir, index);
        fs::create_dir_all(page.parent().unwrap()).unwrap();
        fs::write(page, png()).unwrap();
    }
    let render = page_render_path(&project_dir, 0);
    fs::create_dir_all(render.parent().unwrap()).unwrap();
    fs::write(render, png()).unwrap();

    assert!(
        export_pdf(&project_dir, 300, None).is_err(),
        "a one-page PDF of a three-page document must not be written as if complete"
    );
}

#[test]
fn given_an_apply_stopped_before_its_first_page_when_exporting_then_it_refuses() {
    let tmp = tempfile::tempdir().unwrap();
    let input = tmp.path().join("spec.pdf");
    fs::write(&input, b"%PDF-1.7 fake body").unwrap();
    let project_dir = tmp.path().join("spec.menreiki");
    import(&input, &project_dir).unwrap();
    for index in 0..2 {
        let page = page_image_path(&project_dir, index);
        fs::create_dir_all(page.parent().unwrap()).unwrap();
        fs::write(page, png()).unwrap();
    }
    let plan = plan_path(&project_dir);
    fs::create_dir_all(plan.parent().unwrap()).unwrap();
    fs::write(plan, "[]").unwrap();
    fs::create_dir_all(page_render_path(&project_dir, 0).parent().unwrap()).unwrap();

    assert!(
        export_pdf(&project_dir, 300, None).is_err(),
        "untransformed pages must not leave once apply has started"
    );
}

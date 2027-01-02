mod support;

use std::fs;

use menreiki_core::Rect;
use menreiki_project::{
    clear_analysis, import, load_decisions, save_decisions, FindingDecision, RegionDecision,
    ReviewDecisions, TextDecision,
};

fn fresh_project(tmp: &tempfile::TempDir) -> std::path::PathBuf {
    let input = tmp.path().join("spec.pdf");
    fs::write(&input, b"%PDF-1.7 fake body").unwrap();
    let project_dir = tmp.path().join("spec.menreiki");
    import(&input, &project_dir, &support::AnyDocument).unwrap();
    project_dir
}

fn sample_decisions() -> ReviewDecisions {
    ReviewDecisions {
        findings: vec![FindingDecision {
            category: "email".to_string(),
            text: "taro@example.com".to_string(),
            action: "mask".to_string(),
            value: String::new(),
            align: None,
        }],
        texts: vec![TextDecision {
            text: "株式会社アルファ技研".to_string(),
            action: "replace".to_string(),
            value: "開発会社A".to_string(),
            align: Some(menreiki_core::TextAlign::Right),
        }],
        regions: vec![RegionDecision {
            rect: Rect {
                x: 0.0,
                y: 3100.0,
                width: 2550.0,
                height: 200.0,
            },
            action: "erase".to_string(),
            page: Some(0),
            orientation: None,
            drawn_on: 0,
            page_size: Some((2550, 3300)),
        }],
        align_overrides: vec![menreiki_project::AlignOverride {
            owner: "txt-株式会社アルファ技研".to_string(),
            page: 2,
            rect: Rect {
                x: 100.0,
                y: 200.0,
                width: 300.0,
                height: 30.0,
            },
            align: menreiki_core::TextAlign::Left,
        }],
    }
}

#[test]
fn decisions_round_trip_and_default_to_empty() {
    let tmp = tempfile::tempdir().unwrap();
    let project_dir = fresh_project(&tmp);

    assert_eq!(load_decisions(&project_dir).unwrap(), ReviewDecisions::default());

    let decisions = sample_decisions();
    save_decisions(&project_dir, &decisions).unwrap();

    assert_eq!(load_decisions(&project_dir).unwrap(), decisions);
}

#[test]
fn decisions_survive_clear_analysis() {
    let tmp = tempfile::tempdir().unwrap();
    let project_dir = fresh_project(&tmp);
    let decisions = sample_decisions();
    save_decisions(&project_dir, &decisions).unwrap();

    clear_analysis(&project_dir).unwrap();

    assert_eq!(load_decisions(&project_dir).unwrap(), decisions);
}

/// Decisions saved before the size was recorded still load.
#[test]
fn decisions_without_an_image_size_load_without_one() {
    let tmp = tempfile::tempdir().unwrap();
    let project_dir = fresh_project(&tmp);
    save_decisions(&project_dir, &sample_decisions()).unwrap();
    let path = project_dir.join("decisions").join("decisions.json");
    let mut saved: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let region = saved["regions"][0].as_object_mut().unwrap();
    assert!(region.remove("page_size").is_some());
    std::fs::write(&path, saved.to_string()).unwrap();

    let loaded = load_decisions(&project_dir).unwrap();

    assert_eq!(loaded.regions[0].page_size, None);
}

/// Specification: docs/PRD.jp.md 12.7. `page` stays null, which an older
/// version reads as all pages.
#[test]
fn a_region_keeps_its_orientation_and_an_older_file_has_none() {
    let tmp = tempfile::tempdir().unwrap();
    let project_dir = fresh_project(&tmp);
    let mut decisions = sample_decisions();
    decisions.regions[0].page = None;
    decisions.regions[0].orientation = Some(menreiki_core::PageOrientation::Landscape);
    save_decisions(&project_dir, &decisions).unwrap();
    let path = project_dir.join("decisions").join("decisions.json");
    let mut saved: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();

    assert_eq!(load_decisions(&project_dir).unwrap(), decisions);
    assert_eq!(saved["regions"][0]["orientation"], "landscape");
    assert!(saved["regions"][0]["page"].is_null());

    let region = saved["regions"][0].as_object_mut().unwrap();
    region.remove("orientation");
    std::fs::write(&path, saved.to_string()).unwrap();

    assert_eq!(load_decisions(&project_dir).unwrap().regions[0].orientation, None);
}

#[test]
fn page_image_sizes_are_listed_in_page_order_with_none_for_an_unreadable_image() {
    let tmp = tempfile::tempdir().unwrap();
    let project_dir = fresh_project(&tmp);
    for (page, width, height) in [(0, 20, 30), (1, 1, 1), (2, 40, 50)] {
        let path = menreiki_project::page_image_path(&project_dir, page);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        image::RgbImage::new(width, height).save(path).unwrap();
    }

    std::fs::write(menreiki_project::page_image_path(&project_dir, 1), b"no image").unwrap();

    let sizes = menreiki_project::page_image_sizes(&project_dir);

    assert_eq!(sizes, [Some((20, 30)), None, Some((40, 50))]);
}

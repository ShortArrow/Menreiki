use std::fs;
use std::path::Path;

use menreiki_core::{Finding, Rect};
use menreiki_render::page_image_size;

use crate::layout::{page_findings_path, page_image_path};

/// Note attached to reviewer-asserted candidates.
const MANUAL_NOTE: &str = "手動指定（ここを検出）";

#[derive(Debug, thiserror::Error)]
pub enum ManualFindingError {
    #[error("findings could not be read: {0}")]
    Read(std::io::Error),
    #[error("findings are not valid: {0}")]
    Parse(#[from] serde_json::Error),
    #[error("findings could not be written: {0}")]
    Write(std::io::Error),
}

/// Adds a reviewer-asserted candidate ("Detect here") at the exact box they
/// drew. The coordinates are ground truth, so the finding is pinned there even
/// when page OCR misread the text and a literal search would miss it.
///
/// `drawn_on` is the width and height of the image on which the user drew the
/// box. The box and the size are stored as drawn.
///
/// A box is a duplicate only when its category, text, rect, and image size all
/// match: a second occurrence of a known text on the same page, or a box drawn
/// to locate a whole-page (location-unknown) candidate, is a new position the
/// policy must edit and is therefore stored.
pub fn add_manual_finding(
    project_dir: &Path,
    page: u16,
    rect: Rect,
    drawn_on: (u32, u32),
    category: &str,
    text: &str,
) -> Result<(), ManualFindingError> {
    let path = page_findings_path(project_dir, page);
    let mut findings: Vec<Finding> = if path.exists() {
        serde_json::from_str(&fs::read_to_string(&path).map_err(ManualFindingError::Read)?)?
    } else {
        Vec::new()
    };
    let duplicate = findings.iter().any(|known| {
        known.category == category
            && known.text == text
            && known.rect == rect
            && known.page_size == Some(drawn_on)
    });
    if duplicate {
        return Ok(());
    }
    findings.push(Finding {
        category: category.to_string(),
        text: text.to_string(),
        rect,
        detector: "manual".to_string(),
        note: Some(MANUAL_NOTE.to_string()),
        unlocated: false,
        line_break: None,
        page_size: Some(drawn_on),
    });
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(ManualFindingError::Write)?;
    }
    let json = serde_json::to_string_pretty(&findings).expect("findings are always serializable");
    fs::write(&path, json).map_err(ManualFindingError::Write)
}

/// Returns findings with a recorded size at the same place on the saved page
/// image, and findings without one unchanged. Returns all findings unchanged
/// when the page image cannot be read.
pub(crate) fn measured_on_saved_image(
    project_dir: &Path,
    page: u16,
    findings: Vec<Finding>,
) -> Vec<Finding> {
    if findings.iter().all(|finding| finding.page_size.is_none()) {
        return findings;
    }
    let Some(saved) = saved_image_size(project_dir, page) else {
        return findings;
    };
    findings.into_iter().map(|finding| moved_to(finding, saved)).collect()
}

fn saved_image_size(project_dir: &Path, page: u16) -> Option<(u32, u32)> {
    page_image_size(&fs::read(page_image_path(project_dir, page)).ok()?).ok()
}

/// Scales the box position and dimensions by the width and height ratios from
/// the recorded size to `size`, then records `size`. It returns findings
/// without a recorded size unchanged.
fn moved_to(finding: Finding, size: (u32, u32)) -> Finding {
    let Some(drawn_on) = finding.page_size else {
        return finding;
    };
    let across = size.0 as f32 / drawn_on.0 as f32;
    let down = size.1 as f32 / drawn_on.1 as f32;
    Finding {
        rect: Rect {
            x: finding.rect.x * across,
            y: finding.rect.y * down,
            width: finding.rect.width * across,
            height: finding.rect.height * down,
        },
        page_size: Some(size),
        ..finding
    }
}

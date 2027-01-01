use std::fs;
use std::path::Path;

use menreiki_core::{Finding, Rect};
use menreiki_detect::RegexRule;

use crate::layout::{page_findings_path, page_ocr_path, FINDINGS_DIR};
use crate::manifest::strip_ws;
use crate::ocr::{load_ocr_pages, LoadOcrError};

#[derive(Debug, thiserror::Error)]
pub enum DetectPagesError {
    #[error(transparent)]
    Load(#[from] LoadOcrError),
    #[error("findings could not be written: {0}")]
    Write(std::io::Error),
}

/// Applies detection rules to every stored OCR result, adds cross-page
/// repeated-layout candidates (headers, footers, page numbers), drops any
/// finding on the project's ignore list, and writes one findings JSON per
/// page under `findings/`. Returns the number of pages processed.
pub fn detect_pages(project_dir: &Path, rules: &[RegexRule]) -> Result<u16, DetectPagesError> {
    let ocr_pages: Vec<menreiki_core::PageOcr> = load_ocr_pages(project_dir)?
        .iter()
        .map(menreiki_core::merge_row_fragments)
        .collect();
    let repeated = menreiki_detect::detect_repeated_lines(&ocr_pages);
    let ignored = crate::load_project_settings(project_dir)
        .map(|settings| settings.ignored)
        .unwrap_or_default();
    fs::create_dir_all(project_dir.join(FINDINGS_DIR)).map_err(DetectPagesError::Write)?;

    for (page_index, ocr) in ocr_pages.iter().enumerate() {
        let mut findings = menreiki_detect::detect_page(ocr, rules);
        // A content classification (organization, department, …) wins over a
        // repeated-layout one for the same text: a company name in a title
        // block is an organization, not a nameless footer.
        let content: std::collections::HashSet<String> =
            findings.iter().map(|finding| strip_ws(&finding.text)).collect();
        findings.extend(
            repeated[page_index]
                .iter()
                .filter(|finding| !content.contains(&strip_ws(&finding.text)))
                .cloned(),
        );
        findings.extend(manual_findings(project_dir, page_index as u16, (ocr.width, ocr.height)));
        findings.retain(|finding| {
            !ignored
                .iter()
                .any(|entry| entry.matches(&finding.text, &finding.category))
        });
        let json =
            serde_json::to_string_pretty(&findings).expect("findings are always serializable");
        fs::write(page_findings_path(project_dir, page_index as u16), json)
            .map_err(DetectPagesError::Write)?;
    }
    Ok(ocr_pages.len() as u16)
}

/// Reviewer-asserted candidates ("ここを検出") already stored for a page.
/// Their box is ground truth the reviewer drew, so re-running detection must
/// carry them over instead of erasing them with the rewritten file.
/// A box drawn on a page image of a different size is moved to the same
/// location on the image specified by `size`.
fn manual_findings(project_dir: &Path, page_index: u16, size: (u32, u32)) -> Vec<Finding> {
    let path = page_findings_path(project_dir, page_index);
    let Ok(text) = fs::read_to_string(path) else {
        return Vec::new();
    };
    let Ok(findings) = serde_json::from_str::<Vec<Finding>>(&text) else {
        return Vec::new();
    };
    findings
        .into_iter()
        .filter(|finding| finding.detector == "manual")
        .map(|finding| moved_to(finding, size))
        .collect()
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

/// Detects on a single page's stored OCR and writes just that page's findings,
/// applying the project ignore list. Used to stream candidates into the UI as
/// each page finishes OCR, before the full [`detect_pages`] pass (which also
/// needs every page for cross-page repeated-layout detection) runs. Returns
/// the finding count, or 0 if the page has no OCR yet.
pub fn detect_single_page(
    project_dir: &Path,
    page_index: u16,
    rules: &[RegexRule],
) -> Result<usize, DetectPagesError> {
    let ocr_path = page_ocr_path(project_dir, page_index);
    if !ocr_path.exists() {
        return Ok(0);
    }
    let text = fs::read_to_string(&ocr_path).map_err(|error| {
        DetectPagesError::Load(LoadOcrError::Read(error))
    })?;
    let ocr: menreiki_core::PageOcr =
        serde_json::from_str(&text).map_err(|error| DetectPagesError::Load(error.into()))?;
    let ocr = menreiki_core::merge_row_fragments(&ocr);
    let ignored = crate::load_project_settings(project_dir)
        .map(|settings| settings.ignored)
        .unwrap_or_default();
    let mut findings = menreiki_detect::detect_page(&ocr, rules);
    findings.extend(manual_findings(project_dir, page_index, (ocr.width, ocr.height)));
    findings.retain(|finding| {
        !ignored
            .iter()
            .any(|entry| entry.matches(&finding.text, &finding.category))
    });
    fs::create_dir_all(project_dir.join(FINDINGS_DIR)).map_err(DetectPagesError::Write)?;
    let json = serde_json::to_string_pretty(&findings).expect("findings are always serializable");
    fs::write(page_findings_path(project_dir, page_index), json)
        .map_err(DetectPagesError::Write)?;
    Ok(findings.len())
}

/// Findings of one page, keyed by 0-based page index.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct PageFindings {
    pub page_index: u16,
    pub findings: Vec<Finding>,
}

#[derive(Debug, thiserror::Error)]
pub enum LoadFindingsError {
    #[error("findings could not be read: {0}")]
    Read(std::io::Error),
    #[error("findings are not valid: {0}")]
    Parse(#[from] serde_json::Error),
}

/// Reads back every per-page findings file written by [`detect_pages`].
pub fn load_findings(project_dir: &Path) -> Result<Vec<PageFindings>, LoadFindingsError> {
    let mut pages = Vec::new();
    let mut page_index: u16 = 0;
    while page_findings_path(project_dir, page_index).exists() {
        let text = fs::read_to_string(page_findings_path(project_dir, page_index))
            .map_err(LoadFindingsError::Read)?;
        let mut findings: Vec<Finding> = serde_json::from_str(&text)?;
        findings.iter_mut().for_each(upgrade_legacy_unlocated);
        pages.push(PageFindings {
            page_index,
            findings,
        });
        page_index += 1;
    }
    Ok(pages)
}

/// Prefix older builds wrote into `note` to mark a location-unknown VLM
/// candidate (followed by ": {reason}", or by a fixed "found in the image"
/// suffix in full-width parentheses), before
/// [`Finding::unlocated`] existed. Kept only to read such projects back.
const LEGACY_UNLOCATED_NOTE_PREFIX: &str = "位置未特定";

/// Moves the legacy note-encoded status into the structured flag, leaving
/// only the model's reason (if any) as the advisory note.
fn upgrade_legacy_unlocated(finding: &mut Finding) {
    let Some(rest) = finding
        .note
        .as_deref()
        .and_then(|note| note.strip_prefix(LEGACY_UNLOCATED_NOTE_PREFIX))
    else {
        return;
    };
    let reason = rest
        .strip_prefix(':')
        .map(str::trim)
        .filter(|reason| !reason.is_empty())
        .map(str::to_string);
    finding.unlocated = true;
    finding.note = reason;
}

use std::fs;
use std::io::BufReader;
use std::path::Path;

use menreiki_core::{EditStyle, Finding, PageEdit, PageOcr};
use menreiki_policy::{plan_page_edits, PlanError, Policy};
use menreiki_render::{apply_edits, load_font, page_image_size, EditError, FontVec};
use serde::Serialize;

use crate::detect::{load_findings, LoadFindingsError};
use crate::layout::{page_image_path, page_render_path, plan_path, DECISIONS_DIR, RENDERS_DIR};
use crate::ocr::{load_ocr_pages, LoadOcrError};

/// Result of applying a policy.
#[derive(Debug, Serialize)]
pub struct ApplySummary {
    pub page_count: u16,
    pub edit_count: usize,
}

#[derive(Debug, thiserror::Error)]
pub enum ApplyError {
    #[error(transparent)]
    Ocr(#[from] LoadOcrError),
    #[error(transparent)]
    Findings(#[from] LoadFindingsError),
    #[error(transparent)]
    Plan(#[from] PlanError),
    #[error(transparent)]
    Edit(#[from] EditError),
    /// Reports that apply refused to write because the page image size differs from the size of the image used for text recognition.
    /// Positions of detected findings and of text therefore belong to the earlier image.
    #[error("page {page}: the image is {} x {} pixels but its text was recognized at {} x {}; in the app, choose 'Re-analyze…' ('再解析…') then 'Everything (from scratch)' ('すべて（最初から）'), or in the CLI run menreiki analyze <project> without --only or --resume; hand-added findings and findings suggested by an LLM/VLM are deleted and both must be made again; check hand-drawn regions, policy-file regions, and per-place text alignment, and set again only those that are out of place; do not use 'OCR and detection only' ('OCRのみ＋検出') or --only ocr, and do not re-analyze a single page: apply may then paint the wrong place and still report success", .image.0, .image.1, .ocr.0, .ocr.1)]
    StaleOcr {
        page: usize,
        image: (u32, u32),
        ocr: (u32, u32),
    },
    #[error("the image of page {page} could not be read: {source}")]
    ReadPage {
        page: usize,
        source: Box<dyn std::error::Error + Send + Sync>,
    },
    #[error("output could not be written: {0}")]
    Write(std::io::Error),
}

#[derive(Serialize)]
struct PlanPage<'a> {
    page: u32,
    edits: &'a [PageEdit],
}

/// Applies an anonymization policy: expands it into per-page edits, records
/// the plan under `decisions/plan.json`, and writes transformed page images
/// to `renders/`. Every page is rendered, edited or not. `renders/` is
/// emptied before the plan is written, so a run that stops part-way leaves
/// fewer renders than pages, never pages from an earlier run under a new plan.
/// Except for keep rules, it refuses, before writing anything, a region that is NaN, has no positive size, or covers no part of any page it applies to, and a finding or text match that is processed by a rule and is NaN or covers no part of its page.
/// Unless every rule is keep, this refuses page images whose size differs from their OCR result before writing anything.
pub fn apply(
    project_dir: &Path,
    policy: &Policy,
    font_path: &Path,
) -> Result<ApplySummary, ApplyError> {
    let ocr_pages = load_ocr_pages(project_dir)?;
    if policy.has_edits() {
        check_ocr_fits_page_images(project_dir, &ocr_pages)?;
    }
    let findings_by_page = findings_by_page(project_dir, ocr_pages.len())?;
    let plans = plan_page_edits(policy, &ocr_pages, &findings_by_page)?;

    let renders_dir = project_dir.join(RENDERS_DIR);
    if renders_dir.exists() {
        fs::remove_dir_all(&renders_dir).map_err(ApplyError::Write)?;
    }
    fs::create_dir_all(project_dir.join(DECISIONS_DIR)).map_err(ApplyError::Write)?;
    let plan_pages: Vec<PlanPage> = plans
        .iter()
        .enumerate()
        .map(|(index, edits)| PlanPage {
            page: index as u32 + 1,
            edits,
        })
        .collect();
    let plan_json =
        serde_json::to_string_pretty(&plan_pages).expect("plan is always serializable");
    fs::write(plan_path(project_dir), plan_json).map_err(ApplyError::Write)?;

    let font = load_font_if_needed(&plans, font_path)?;
    fs::create_dir_all(&renders_dir).map_err(ApplyError::Write)?;
    for (page_index, edits) in plans.iter().enumerate() {
        let page_index = page_index as u16;
        let png = fs::read(page_image_path(project_dir, page_index))
            .map_err(|error| unreadable_page(page_index, error))?;
        let rendered = apply_edits(&png, edits, font.as_ref()).map_err(|error| match error {
            EditError::Decode(_) => unreadable_page(page_index, error),
            other => other.into(),
        })?;
        fs::write(page_render_path(project_dir, page_index), rendered)
            .map_err(ApplyError::Write)?;
    }

    Ok(ApplySummary {
        page_count: plans.len() as u16,
        edit_count: plans.iter().map(Vec::len).sum(),
    })
}

fn unreadable_page(
    page_index: u16,
    error: impl Into<Box<dyn std::error::Error + Send + Sync>>,
) -> ApplyError {
    ApplyError::ReadPage {
        page: usize::from(page_index) + 1,
        source: error.into(),
    }
}

/// This returns an error for the first page whose image size differs from its recorded OCR size.
fn check_ocr_fits_page_images(project_dir: &Path, ocr_pages: &[PageOcr]) -> Result<(), ApplyError> {
    for (page_index, ocr) in ocr_pages.iter().enumerate() {
        let png = fs::File::open(page_image_path(project_dir, page_index as u16))
            .map_err(|error| unreadable_page(page_index as u16, error))?;
        let image = page_image_size(BufReader::new(png))
            .map_err(|error| unreadable_page(page_index as u16, error))?;
        if image != (ocr.width, ocr.height) {
            return Err(ApplyError::StaleOcr {
                page: page_index + 1,
                image,
                ocr: (ocr.width, ocr.height),
            });
        }
    }
    Ok(())
}

fn findings_by_page(
    project_dir: &Path,
    page_count: usize,
) -> Result<Vec<Vec<Finding>>, LoadFindingsError> {
    let stored = load_findings(project_dir)?;
    let mut by_page = vec![Vec::new(); page_count];
    for page in stored {
        if usize::from(page.page_index) < page_count {
            by_page[usize::from(page.page_index)] = page.findings;
        }
    }
    Ok(by_page)
}

fn load_font_if_needed(
    plans: &[Vec<PageEdit>],
    font_path: &Path,
) -> Result<Option<FontVec>, EditError> {
    let needed = plans
        .iter()
        .flatten()
        .any(|edit| matches!(edit.style, EditStyle::ReplaceText { .. }));
    if needed {
        Ok(Some(load_font(font_path)?))
    } else {
        Ok(None)
    }
}

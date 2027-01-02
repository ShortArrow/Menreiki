use std::fs;
use std::path::Path;

use menreiki_core::{PageOrientation, Rect, TextAlign};
use serde::{Deserialize, Serialize};

use crate::layout::{decisions_path, DECISIONS_DIR};

/// The reviewer's work in progress: what to do with each finding, which
/// searched texts to transform, and which regions to blank. Persisted so
/// closing the app (or re-running analysis) never loses decisions.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ReviewDecisions {
    #[serde(default)]
    pub findings: Vec<FindingDecision>,
    #[serde(default)]
    pub texts: Vec<TextDecision>,
    #[serde(default)]
    pub regions: Vec<RegionDecision>,
    #[serde(default)]
    pub align_overrides: Vec<AlignOverride>,
}

/// Per-occurrence alignment override for a replace rule: the rule identified
/// by `owner` keeps its base alignment everywhere except this one box.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AlignOverride {
    /// Owning rule, e.g. `ent-<id>`, `dec-<category|::|text>`, `txt-<text>`.
    pub owner: String,
    /// 0-based page of the occurrence.
    pub page: u16,
    pub rect: Rect,
    pub align: TextAlign,
}

/// Decision on a detected finding, identified by category and text so it
/// survives re-analysis (rects and page indexes may shift).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FindingDecision {
    pub category: String,
    pub text: String,
    /// "keep", "erase", "mask", or "replace".
    pub action: String,
    #[serde(default)]
    pub value: String,
    /// Horizontal placement of the replacement text (replace only).
    #[serde(default)]
    pub align: Option<TextAlign>,
}

/// Document-wide decision on a user-searched text.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextDecision {
    pub text: String,
    /// "erase", "mask", or "replace".
    pub action: String,
    #[serde(default)]
    pub value: String,
    /// Horizontal placement of the replacement text (replace only).
    #[serde(default)]
    pub align: Option<TextAlign>,
}

/// A rectangle to blank, on one page, on all pages, or on all pages of one orientation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RegionDecision {
    pub rect: Rect,
    /// "erase" or "mask".
    pub action: String,
    /// 0-based page the rule is limited to; `None` applies to all pages, or to those of `orientation` when it is set.
    #[serde(default)]
    pub page: Option<u16>,
    /// Optional orientation that limits a region without `page` to pages of this orientation.
    /// An older version ignores this field and applies the region to all pages.
    #[serde(default)]
    pub orientation: Option<PageOrientation>,
    /// 0-based page the rectangle was drawn on, for thumbnails.
    #[serde(default)]
    pub drawn_on: u16,
    /// Width and height in pixels of the image `rect` is measured on. None for
    /// a region that can apply to more than one page and when unknown.
    #[serde(default)]
    pub page_size: Option<(u32, u32)>,
}

#[derive(Debug, thiserror::Error)]
pub enum DecisionsError {
    #[error("decisions could not be read: {0}")]
    Read(std::io::Error),
    #[error("decisions are not valid: {0}")]
    Parse(#[from] serde_json::Error),
    #[error("decisions could not be written: {0}")]
    Write(std::io::Error),
}

/// Reads the persisted review decisions; a project without any has the
/// empty default.
pub fn load_decisions(project_dir: &Path) -> Result<ReviewDecisions, DecisionsError> {
    let path = decisions_path(project_dir);
    if !path.exists() {
        return Ok(ReviewDecisions::default());
    }
    let text = fs::read_to_string(path).map_err(DecisionsError::Read)?;
    Ok(serde_json::from_str(&text)?)
}

pub fn save_decisions(
    project_dir: &Path,
    decisions: &ReviewDecisions,
) -> Result<(), DecisionsError> {
    fs::create_dir_all(project_dir.join(DECISIONS_DIR)).map_err(DecisionsError::Write)?;
    let text =
        serde_json::to_string_pretty(decisions).expect("decisions are always serializable");
    fs::write(decisions_path(project_dir), text).map_err(DecisionsError::Write)
}

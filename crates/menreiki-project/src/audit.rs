use std::fs;
use std::path::Path;

use menreiki_audit::{audit_pages, AuditReport};
use menreiki_ocr::{OcrEngine, OcrError};
use menreiki_policy::{Action, Policy};

use crate::detect::{load_findings, LoadFindingsError, PageFindings};
use crate::layout::{audit_report_path, page_render_path, AUDIT_DIR};

#[derive(Debug, thiserror::Error)]
pub enum AuditOutputError {
    #[error("no deny terms; provide a policy or a word list")]
    NoTerms,
    #[error(
        "no text deny terms; the policy's {0} region rule(s) are not checked by the re-OCR audit, \
         so inspect their position on the transformed pages visually"
    )]
    NoTextTerms(usize),
    #[error("no transformed pages found; run apply first")]
    NoRenders,
    #[error("transformed page could not be read: {0}")]
    Read(std::io::Error),
    #[error(transparent)]
    Ocr(#[from] OcrError),
    #[error(transparent)]
    Findings(#[from] LoadFindingsError),
    #[error("audit report could not be written: {0}")]
    Write(std::io::Error),
    #[error("audit was cancelled")]
    Cancelled,
}

/// Re-runs OCR over the transformed pages and checks that no deny term is
/// still readable. Deny terms come from `extra_terms` plus, when a policy is
/// given, every text the policy transforms (its `text` rules verbatim, and
/// the recorded finding texts of its category rules). Writes
/// `audit/report.json` and returns the report.
///
/// Candidates of a page past the last render are not checked: apply did
/// not use them.
///
/// Region rules (`match.region`, i.e. erase/mask rectangles) are not checked:
/// the audit only looks for deny terms. When a policy has region rules but
/// yields no text term, `NoTextTerms` reports how many went unchecked.
///
/// `on_page` receives each re-recognized 0-based page index with the total
/// page count; returning `false` stops with [`AuditOutputError::Cancelled`]
/// (also after the last page). A cancelled audit has no verdict, so
/// `audit/report.json` is neither written nor removed.
pub fn audit_output(
    project_dir: &Path,
    policy: Option<&Policy>,
    extra_terms: &[String],
    engine: &dyn OcrEngine,
    on_page: &mut dyn FnMut(u16, u16) -> bool,
) -> Result<AuditReport, AuditOutputError> {
    let mut terms: Vec<String> = extra_terms
        .iter()
        .filter(|term| !term.trim().is_empty())
        .cloned()
        .collect();
    let mut total: u16 = 0;
    while page_render_path(project_dir, total).exists() {
        total += 1;
    }
    if let Some(policy) = policy {
        let mut findings = load_findings(project_dir)?;
        findings.retain(|page| page.page_index < total);
        terms.extend(deny_terms_from_policy(policy, &findings));
    }
    terms.sort();
    terms.dedup();
    if terms.is_empty() {
        let regions = policy.map_or(0, Policy::unaudited_region_rule_count);
        return Err(if regions > 0 {
            AuditOutputError::NoTextTerms(regions)
        } else {
            AuditOutputError::NoTerms
        });
    }

    if total == 0 {
        return Err(AuditOutputError::NoRenders);
    }

    let mut pages = Vec::new();
    for page_index in 0..total {
        let png = fs::read(page_render_path(project_dir, page_index))
            .map_err(AuditOutputError::Read)?;
        pages.push(engine.recognize(&png)?);
        if !on_page(page_index, total) {
            return Err(AuditOutputError::Cancelled);
        }
    }

    let report = audit_pages(&pages, &terms);
    fs::create_dir_all(project_dir.join(AUDIT_DIR)).map_err(AuditOutputError::Write)?;
    let json = serde_json::to_string_pretty(&report).expect("report is always serializable");
    fs::write(audit_report_path(project_dir), json).map_err(AuditOutputError::Write)?;
    Ok(report)
}

fn deny_terms_from_policy(policy: &Policy, findings: &[PageFindings]) -> Vec<String> {
    let mut terms = Vec::new();
    for rule in &policy.rules {
        if matches!(rule.action, Action::Keep) {
            continue;
        }
        if let Some(text) = &rule.r#match.text {
            terms.push(text.clone());
        }
        if let Some(category) = &rule.r#match.category {
            for page in findings {
                for finding in &page.findings {
                    if &finding.category == category {
                        terms.push(finding.text.clone());
                    }
                }
            }
        }
    }
    terms
}

//! Post-transformation inspection.
//!
//! Re-checks the OCR of transformed pages for terms that must no longer
//! appear. A Pass verdict means the configured checks found nothing — it is
//! a statement about the checks, never a guarantee of absolute safety.

use menreiki_core::{Finding, LineBreakPart, PageOcr, Rect};
use menreiki_detect::detect_page;
use menreiki_lang_ja::literal_rule;
use serde::Serialize;

/// Outcome of an audit: `Pass` when no deny term was found on any page, `Fail` otherwise.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Verdict {
    Pass,
    Fail,
}

/// One forbidden term still readable on a transformed page.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Residual {
    /// 1-based page number, matching what the user sees.
    pub page: u32,
    /// The deny term that matched.
    pub term: String,
    /// The text as recognized on the page.
    pub text: String,
    /// Where the match was found, in that page image's pixels.
    pub rect: Rect,
    /// For a term split across a line break, which line's part this is.
    /// Omitted from JSON for a match within one line.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line_break: Option<LineBreakPart>,
}

/// Result of [`audit_pages`] over a set of transformed pages.
#[derive(Debug, Serialize)]
pub struct AuditReport {
    /// `Fail` exactly when `residuals` is non-empty.
    pub verdict: Verdict,
    /// Number of deny terms searched for.
    pub checked_terms: usize,
    /// Number of pages searched.
    pub page_count: usize,
    /// Every match of every deny term, grouped by term in input order.
    pub residuals: Vec<Residual>,
}

/// Searches every reading of every page for every deny term. Each input
/// element contains the readings of one page. A term found at the same place
/// in several readings of a page is reported once.
pub fn audit_pages(pages: &[Vec<PageOcr>], deny_terms: &[String]) -> AuditReport {
    let mut residuals = Vec::new();
    for term in deny_terms {
        let rule = [literal_rule("residual", term)];
        for (page_index, page) in pages.iter().enumerate() {
            let mut found: Vec<Finding> = Vec::new();
            for reading in page {
                let mut more = detect_page(reading, &rule);
                more.retain(|finding| !found.iter().any(|known| same_place(known, finding)));
                found.extend(more);
            }
            residuals.extend(found.into_iter().map(|finding| Residual {
                page: page_index as u32 + 1,
                term: term.clone(),
                text: finding.text,
                rect: finding.rect,
                line_break: finding.line_break,
            }));
        }
    }
    AuditReport {
        verdict: if residuals.is_empty() {
            Verdict::Pass
        } else {
            Verdict::Fail
        },
        checked_terms: deny_terms.len(),
        page_count: pages.len(),
        residuals,
    }
}

fn same_place(a: &Finding, b: &Finding) -> bool {
    a.rect == b.rect && a.line_break == b.line_break
}

#[cfg(test)]
mod tests {
    use super::*;
    use menreiki_core::{OcrLine, Span};

    fn page_with_line(text: &str) -> PageOcr {
        PageOcr {
            text_angle: 0.0,
            width: 1000,
            height: 1000,
            lines: vec![OcrLine {
                text: text.to_string(),
                words: vec![Span {
                    text: text.to_string(),
                    rect: Rect {
                        x: 10.0,
                        y: 10.0,
                        width: 100.0,
                        height: 20.0,
                    },
                }],
            }],
        }
    }

    #[test]
    fn residual_term_fails_the_audit_with_its_location() {
        let pages = vec![
            vec![page_with_line("nothing here")],
            vec![page_with_line("contact taro@example.com now")],
        ];
        let terms = vec!["taro@example.com".to_string()];

        let report = audit_pages(&pages, &terms);

        assert_eq!(report.verdict, Verdict::Fail);
        assert_eq!(report.residuals.len(), 1);
        assert_eq!(report.residuals[0].page, 2);
        assert_eq!(report.residuals[0].term, "taro@example.com");
    }

    #[test]
    fn clean_pages_pass() {
        let pages = vec![vec![page_with_line("nothing sensitive")]];
        let terms = vec!["株式会社アルファ".to_string()];

        let report = audit_pages(&pages, &terms);

        assert_eq!(report.verdict, Verdict::Pass);
        assert!(report.residuals.is_empty());
        assert_eq!(report.checked_terms, 1);
        assert_eq!(report.page_count, 1);
    }

    #[test]
    fn a_deny_term_split_across_a_line_break_is_a_residual() {
        let line = |text: &str, y: f32| OcrLine {
            text: text.to_string(),
            words: vec![Span {
                text: text.to_string(),
                rect: Rect {
                    x: 10.0,
                    y,
                    width: 200.0,
                    height: 20.0,
                },
            }],
        };
        let page = PageOcr {
            text_angle: 0.0,
            width: 1000,
            height: 1000,
            lines: vec![line("納入元はガンマ電子", 10.0), line("工業とする", 40.0)],
        };

        let report = audit_pages(&[vec![page]], &["ガンマ電子工業".to_string()]);

        assert_eq!(report.verdict, Verdict::Fail);
        assert_eq!(report.residuals.len(), 2);
        assert!(report.residuals.iter().all(|residual| residual.line_break.is_some()));
    }

    // PRD 15.1: 監査は、エンジンが返したままの読みと、かなの大きさを判定し直した読みの
    // 両方で禁止語を探す。どちらかで見つかれば不合格である。
    #[test]
    fn a_term_in_either_reading_of_a_page_fails_the_audit() {
        let corrected = page_with_line("納入元はアルファです");
        let as_read = page_with_line("納入元はアルフアです");
        let pages = vec![vec![page_with_line("表紙")], vec![corrected, as_read]];

        for term in ["アルファ", "アルフア"] {
            let report = audit_pages(&pages, &[term.to_string()]);

            assert_eq!(report.verdict, Verdict::Fail, "{term}");
            assert_eq!(report.residuals.len(), 1, "{term}");
            assert_eq!(report.residuals[0].page, 2, "{term}");
            assert_eq!(report.page_count, 2, "{term}");
        }
    }

    // PRD 15.1: 同じ語が同じ位置で両方の読みに見つかった場合は、一つの残存として報告する。
    #[test]
    fn a_term_at_one_place_in_both_readings_is_one_residual() {
        let corrected = page_with_line("東京のアルファ");
        let as_read = page_with_line("東京のアルフア");

        let report = audit_pages(&[vec![corrected, as_read]], &["東京".to_string()]);

        assert_eq!(report.residuals.len(), 1);
    }

    #[test]
    fn a_term_twice_in_one_word_stays_two_residuals() {
        let page = page_with_line("123/123");

        let report = audit_pages(&[vec![page.clone(), page]], &["123".to_string()]);

        assert_eq!(report.residuals.len(), 2);
    }

    #[test]
    fn a_term_at_two_places_stays_two_residuals() {
        let mut page = page_with_line("東京");
        let mut lower = page.lines[0].clone();
        lower.words[0].rect.y = 500.0;
        page.lines.push(lower);

        let report = audit_pages(&[vec![page.clone(), page]], &["東京".to_string()]);

        assert_eq!(report.residuals.len(), 2);
    }
}

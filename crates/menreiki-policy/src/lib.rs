//! Anonymization policy: which findings, texts, and regions to transform,
//! and how.
//!
//! A policy is a YAML document the user reviews and reuses across documents
//! of the same engagement. `plan_page_edits` expands it against a document's
//! OCR results and findings into concrete per-page edits, which are persisted
//! before being applied so every transformation stays auditable.

use std::path::Path;

use menreiki_core::{EditStyle, Finding, PageEdit, PageOcr, PageOrientation, Rect, TextAlign};
use menreiki_detect::detect_page;
use menreiki_lang_ja::literal_rule;
use serde::Deserialize;

/// A parsed policy document.
#[derive(Debug, Deserialize)]
pub struct Policy {
    /// Rules are expanded in this order; [`plan_page_edits`] then drops an edit mostly covered by a kept edit at least as large, and masks or erases the part of it outside that edit.
    pub rules: Vec<Rule>,
}

impl Policy {
    /// Returns whether any rule has an action other than keep.
    pub fn has_edits(&self) -> bool {
        self.rules
            .iter()
            .any(|rule| !matches!(rule.action, Action::Keep))
    }

    /// Number of rules that transform a fixed page region (`match.region`
    /// with any action but `keep`). The re-OCR audit only checks deny terms
    /// built from text and category rules, so these regions are never
    /// audited and must be inspected visually. Rules that also carry a
    /// `text` or `category` are counted too, because their region part is
    /// still unchecked.
    pub fn unaudited_region_rule_count(&self) -> usize {
        self.rules
            .iter()
            .filter(|rule| rule.r#match.region.is_some() && !matches!(rule.action, Action::Keep))
            .count()
    }
}

/// One policy rule: what to match and what to do to every match.
#[derive(Debug, Deserialize)]
pub struct Rule {
    /// Optional label shown with the rule number in errors; it does not affect planning.
    #[serde(default)]
    pub name: Option<String>,
    /// What the rule applies to.
    pub r#match: Match,
    /// Transformation applied to each match.
    pub action: Action,
}

/// What a rule applies to. Fields combine as alternatives: a rule may match
/// a finding category, a verbatim text, and/or a fixed page region.
#[derive(Debug, Default, Deserialize)]
pub struct Match {
    /// Matches every finding of this category.
    #[serde(default)]
    pub category: Option<String>,
    /// Matches this text in the row-merged OCR, and findings whose text equals it ignoring whitespace
    /// (except findings that cover about the whole page).
    #[serde(default)]
    pub text: Option<String>,
    /// Fixed region in page-image pixels, applied on `pages` (every page when absent).
    #[serde(default)]
    pub region: Option<Rect>,
    /// Pages a `region` applies to: `all`, `portrait`, `landscape`, or a list of 1-based page numbers.
    /// Orientation keywords are judged against the pages of the document to which the policy is applied.
    #[serde(default)]
    pub pages: Option<PageScope>,
}

/// Pages a region rule applies to: a list of 1-based page numbers, or the keyword `all`, `portrait`, or `landscape`.
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum PageScope {
    Pages(Vec<u16>),
    Keyword(String),
}

/// What a rule does to its matches; `Keep` produces no edit.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum Action {
    Keep,
    Remove,
    Mask,
    Replace {
        value: String,
        #[serde(default)]
        align: TextAlign,
    },
}

/// Why a policy could not be read or parsed.
#[derive(Debug, thiserror::Error)]
pub enum PolicyError {
    #[error("policy file could not be read: {0}")]
    Read(std::io::Error),
    #[error("policy is not valid: {0}")]
    Parse(#[from] serde_yaml::Error),
}

/// Reads and parses the YAML policy at `path`; errors if the file cannot be read or is invalid.
pub fn load_policy(path: &Path) -> Result<Policy, PolicyError> {
    let text = std::fs::read_to_string(path).map_err(PolicyError::Read)?;
    parse_policy(&text)
}

/// Parses a policy from YAML text; errors with `PolicyError::Parse` if it is invalid.
pub fn parse_policy(yaml: &str) -> Result<Policy, PolicyError> {
    Ok(serde_yaml::from_str(yaml)?)
}

/// Why [`plan_page_edits`] could not expand a policy.
#[derive(Debug, thiserror::Error)]
pub enum PlanError {
    #[error("unknown page scope keyword: {0} (expected \"all\", \"portrait\", \"landscape\", or a page list)")]
    UnknownPageScope(String),
    /// The size of a page is unknown while a rule applies to the pages of one orientation.
    #[error("{rule}: the size of page {page} is unknown, so whether it is portrait or landscape cannot be decided")]
    UnknownOrientation { rule: String, page: usize },
    /// A rule that processes an area encounters a NaN position or size and is refused, since skipping it leaves the area unhidden.
    #[error("{rule}: position or size is not a number (x {}, y {}, width {}, height {})", .rect.x, .rect.y, .rect.width, .rect.height)]
    NotANumber { rule: String, rect: Rect },
    /// EmptyRegion means a rule's region has zero or negative width or height.
    #[error("{rule}: region width and height must be greater than 0 (x {}, y {}, width {}, height {})", .rect.x, .rect.y, .rect.width, .rect.height)]
    EmptyRegion { rule: String, rect: Rect },
    /// A rule's region covers no pixels on any page it applies to, so it would hide nothing.
    #[error("{rule}: region covers no part of any page it applies to (x {}, y {}, width {}, height {})", .rect.x, .rect.y, .rect.width, .rect.height)]
    OffEveryPage { rule: String, rect: Rect },
    /// A finding that a rule would process covers no part of its page, so nothing would be hidden.
    #[error("{rule}: a finding on page {page} covers no part of that page (x {}, y {}, width {}, height {})", .rect.x, .rect.y, .rect.width, .rect.height)]
    FindingOffPage { rule: String, page: usize, rect: Rect },
}

/// Expands a policy into one edit list per page.
///
/// `findings_pages` must be indexed by 0-based page like `ocr_pages`; page
/// numbers inside the policy are 1-based, matching what the user sees.
/// Returns an error if a region rule other than keep has an unknown page scope keyword, or if a rule other than keep has or matches an area with a NaN position or size, even if its page scope matches no pages.
/// Also returns an error when a non-keep rule's region has zero or negative width or height.
/// Also returns an error when the region of a non-keep region rule covers no part of any page it applies to, including when none of its listed pages exists, or when a finding to be processed covers no part of its page.
/// Also returns an error when an orientation rule encounters a page with zero width or height; when the document has no page of that orientation, the rule produces no edit and no error.
pub fn plan_page_edits(
    policy: &Policy,
    ocr_pages: &[PageOcr],
    findings_pages: &[Vec<Finding>],
) -> Result<Vec<Vec<PageEdit>>, PlanError> {
    let mut plans: Vec<Vec<PageEdit>> = vec![Vec::new(); ocr_pages.len()];
    // Locate text the same way detection does — over row-merged OCR — or a
    // letter-spaced name that shows up as a candidate would silently produce
    // no edit at apply time.
    let merged: Vec<PageOcr> = ocr_pages
        .iter()
        .map(menreiki_core::merge_row_fragments)
        .collect();

    for (rule_index, rule) in policy.rules.iter().enumerate() {
        let Some(style) = edit_style(&rule.action) else {
            continue;
        };
        let drawable = |rect: &Rect| {
            bounded_rect(rect).ok_or_else(|| PlanError::NotANumber {
                rule: rule_label(rule_index, rule),
                rect: *rect,
            })
        };
        let found_on = |page_index: usize, rect: &Rect| {
            let bounded = drawable(rect)?;
            if !covers_part_of(&bounded, &ocr_pages[page_index]) {
                return Err(PlanError::FindingOffPage {
                    rule: rule_label(rule_index, rule),
                    page: page_index + 1,
                    rect: *rect,
                });
            }
            Ok(bounded)
        };

        if let Some(category) = &rule.r#match.category {
            for (page_index, findings) in findings_pages.iter().enumerate() {
                if page_index >= plans.len() {
                    break;
                }
                for finding in findings.iter().filter(|f| &f.category == category) {
                    plans[page_index].push(PageEdit {
                        rect: found_on(page_index, &finding.rect)?,
                        style: style.clone(),
                    });
                }
            }
        }

        if let Some(text) = &rule.r#match.text {
            let literal = [literal_rule("policy-text", text)];
            for (page_index, ocr) in merged.iter().enumerate() {
                for finding in detect_page(ocr, &literal) {
                    plans[page_index].push(PageEdit {
                        rect: found_on(page_index, &finding.rect)?,
                        style: style.clone(),
                    });
                }
            }
            // A rule usually originates from a candidate row; the stored
            // finding rect is authoritative even when OCR never read this
            // exact string (a manually boxed candidate, a text corrected via
            // group assignment). Whole-page rects (位置未特定 VLM candidates)
            // are skipped — blacking the entire page is never intended.
            let needle = strip_ws(text);
            for (page_index, findings) in findings_pages.iter().enumerate() {
                if page_index >= plans.len() {
                    break;
                }
                let page = &ocr_pages[page_index];
                for finding in findings.iter().filter(|f| {
                    strip_ws(&f.text) == needle && !covers_whole_page(&f.rect, page)
                }) {
                    plans[page_index].push(PageEdit {
                        rect: found_on(page_index, &finding.rect)?,
                        style: style.clone(),
                    });
                }
            }
        }

        if let Some(region) = &rule.r#match.region {
            let bounded = drawable(region)?;
            if region.width <= 0.0 || region.height <= 0.0 {
                return Err(PlanError::EmptyRegion {
                    rule: rule_label(rule_index, rule),
                    rect: *region,
                });
            }
            let scope = reach_of(&rule.r#match.pages)?;
            let mut reaches_a_page = false;
            let mut applies_to_a_page = false;
            for (page_index, page) in ocr_pages.iter().enumerate() {
                let applies = match &scope {
                    Reach::All => true,
                    Reach::Listed(pages) => pages.contains(&(page_index as u16 + 1)),
                    Reach::Oriented(wanted) => {
                        let orientation = PageOrientation::of(page.width, page.height)
                            .ok_or_else(|| PlanError::UnknownOrientation {
                                rule: rule_label(rule_index, rule),
                                page: page_index + 1,
                            })?;
                        orientation == *wanted
                    }
                };
                if applies {
                    applies_to_a_page = true;
                    reaches_a_page |= covers_part_of(&bounded, page);
                    plans[page_index].push(PageEdit {
                        rect: bounded,
                        style: style.clone(),
                    });
                }
            }
            let nothing_to_hide = matches!(scope, Reach::Oriented(_)) && !applies_to_a_page;
            if !reaches_a_page && !nothing_to_hide {
                return Err(PlanError::OffEveryPage {
                    rule: rule_label(rule_index, rule),
                    rect: *region,
                });
            }
        }
    }
    Ok(plans
        .into_iter()
        .zip(ocr_pages)
        .map(|(edits, page)| suppress_covered_edits(edits, page))
        .collect())
}

fn rule_label(index: usize, rule: &Rule) -> String {
    match &rule.name {
        Some(name) => format!("rule {} ({name})", index + 1),
        None => format!("rule {}", index + 1),
    }
}

fn strip_ws(text: &str) -> String {
    text.chars().filter(|c| !c.is_whitespace()).collect()
}

/// Whether a finding rect spans essentially the whole page — the shape of a
/// location-unknown candidate, not a real text position.
fn covers_whole_page(rect: &Rect, page: &PageOcr) -> bool {
    page.width > 0
        && page.height > 0
        && rect.width >= page.width as f32 * 0.85
        && rect.height >= page.height as f32 * 0.85
}

/// This reports whether the rectangle, rounded outward to whole pixels, covers at least one pixel of the page.
fn covers_part_of(rect: &Rect, page: &PageOcr) -> bool {
    let on = |start: f32, size: f32, limit: u32| {
        start.max(0.0).floor() < (start + size).ceil().min(limit as f32)
    };
    on(rect.x, rect.width, page.width) && on(rect.y, rect.height, page.height)
}

/// The share of an edit that must lie under a larger one to count as wholly
/// covered. It is a little below 1 because of rounding.
const ALL_COVERED: f32 = 0.999;

/// Nested matches (犬芝重工業株式会社 and 芝重工業) are reduced to one kept edit to avoid mixed glyph sizes inside a single box.
/// An edit at least 70% covered by one kept edit of equal or larger area is dropped.
/// On a turned page the upright boxes of neighbouring rows can overlap, so there the edit is dropped only if the same kept edit also covers at least 70% of it when both are compared as [`PageOcr::level`] gives them.
/// An edit wholly covered in the picture is dropped even if the levelled boxes cover less.
/// The part of a dropped edit outside the edit that covers it is masked if the dropped edit masked, erased otherwise, and never given a replacement value.
/// Leftovers come before every kept edit, and among themselves in the order their edits were dropped (largest area first, equal areas in expansion order).
/// A leftover can be thinner than a pixel and is still kept.
/// Expects each rect to come from `bounded_rect`, so all its numbers are finite.
fn suppress_covered_edits(edits: Vec<PageEdit>, page: &PageOcr) -> Vec<PageEdit> {
    let area = |rect: &Rect| rect.width * rect.height;
    let overlap = |a: &Rect, b: &Rect| {
        let width = (a.x + a.width).min(b.x + b.width) - a.x.max(b.x);
        let height = (a.y + a.height).min(b.y + b.height) - a.y.max(b.y);
        width.max(0.0) * height.max(0.0)
    };
    let covered_share =
        |outer: &Rect, inner: &Rect| overlap(outer, inner) / area(inner).max(1.0);
    let mut ordered = edits;
    ordered.sort_by(|a, b| {
        area(&b.rect)
            .total_cmp(&area(&a.rect))
    });
    let mut kept: Vec<PageEdit> = Vec::new();
    let mut leftovers: Vec<PageEdit> = Vec::new();
    for edit in ordered {
        let cover = kept.iter().find(|previous| {
            let in_picture = covered_share(&previous.rect, &edit.rect);
            in_picture >= ALL_COVERED
                || in_picture >= 0.7
                    && covered_share(&page.level(previous.rect), &page.level(edit.rect)) >= 0.7
        });
        match cover {
            None => kept.push(edit),
            Some(cover) => {
                let style = match edit.style {
                    EditStyle::Mask => EditStyle::Mask,
                    _ => EditStyle::Erase,
                };
                leftovers.extend(
                    rect_outside(&edit.rect, &cover.rect)
                        .into_iter()
                        .map(|rect| PageEdit { rect, style: style.clone() }),
                );
            }
        }
    }
    // Kept edits fill their whole rect, so drawing them after the leftovers
    // keeps their values on top.
    leftovers.extend(kept);
    leftovers
}

/// Returns the rect with each finite or infinite edge beyond 1e7 pixels from the origin moved to that distance, or `None` if a coordinate or size is NaN.
/// An infinite size runs from the start to that bound, so `x = -inf` with `width = +inf` spans the whole row; a rect already within the bound is returned unchanged.
fn bounded_rect(rect: &Rect) -> Option<Rect> {
    const FAR: f32 = 1.0e7;
    let span = |start: f32, size: f32| {
        if start.is_nan() || size.is_nan() {
            return None;
        }
        let end = if size.is_infinite() { size } else { start + size };
        if start.abs() <= FAR && end.abs() <= FAR {
            return Some((start, size));
        }
        let start = start.clamp(-FAR, FAR);
        Some((start, end.clamp(-FAR, FAR) - start))
    };
    let (x, width) = span(rect.x, rect.width)?;
    let (y, height) = span(rect.y, rect.height)?;
    Some(Rect { x, y, width, height })
}

/// The parts of `rect` outside `cover` are up to four rects (full-height strips left and right of `cover`, then strips above and below within `cover`'s width).
fn rect_outside(rect: &Rect, cover: &Rect) -> Vec<Rect> {
    let (left, right) = (rect.x, rect.x + rect.width);
    let (top, bottom) = (rect.y, rect.y + rect.height);
    let inner_left = cover.x.max(left).min(right);
    let inner_right = (cover.x + cover.width).max(left).min(right);
    let inner_top = cover.y.max(top).min(bottom);
    let inner_bottom = (cover.y + cover.height).max(top).min(bottom);
    [
        Rect { x: left, y: top, width: inner_left - left, height: rect.height },
        Rect { x: inner_right, y: top, width: right - inner_right, height: rect.height },
        Rect { x: inner_left, y: top, width: inner_right - inner_left, height: inner_top - top },
        Rect {
            x: inner_left,
            y: inner_bottom,
            width: inner_right - inner_left,
            height: bottom - inner_bottom,
        },
    ]
    .into_iter()
    .filter(|strip| strip.width > 0.0 && strip.height > 0.0)
    .collect()
}

fn edit_style(action: &Action) -> Option<EditStyle> {
    match action {
        Action::Keep => None,
        Action::Remove => Some(EditStyle::Erase),
        Action::Mask => Some(EditStyle::Mask),
        Action::Replace { value, align } => Some(EditStyle::ReplaceText {
            text: value.clone(),
            align: *align,
        }),
    }
}

enum Reach<'a> {
    All,
    Listed(&'a [u16]),
    Oriented(PageOrientation),
}

fn reach_of(scope: &Option<PageScope>) -> Result<Reach<'_>, PlanError> {
    Ok(match scope {
        None => Reach::All,
        Some(PageScope::Pages(pages)) => Reach::Listed(pages),
        Some(PageScope::Keyword(keyword)) => match keyword.as_str() {
            "all" => Reach::All,
            "portrait" => Reach::Oriented(PageOrientation::Portrait),
            "landscape" => Reach::Oriented(PageOrientation::Landscape),
            _ => return Err(PlanError::UnknownPageScope(keyword.clone())),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use menreiki_core::{OcrLine, Span};

    fn page_with_text(text: &str) -> PageOcr {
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
                        width: 200.0,
                        height: 20.0,
                    },
                }],
            }],
        }
    }

    fn email_finding() -> Finding {
        Finding {
            category: "email".to_string(),
            text: "taro@example.com".to_string(),
            rect: Rect {
                x: 50.0,
                y: 50.0,
                width: 100.0,
                height: 20.0,
            },
            detector: "regex".to_string(),
            note: None,
            unlocated: false,
            line_break: None,
            page_size: None,
        }
    }

    #[test]
    fn parses_yaml_policy() {
        let policy = parse_policy(
            r#"
rules:
  - name: mask emails
    match:
      category: email
    action:
      type: mask
  - match:
      region: { x: 0, y: 900, width: 1000, height: 100 }
      pages: all
    action:
      type: remove
  - match:
      text: 株式会社アルファ
    action:
      type: replace
      value: 開発会社A
"#,
        )
        .unwrap();

        assert_eq!(policy.rules.len(), 3);
    }

    #[test]
    fn counts_region_rules_the_audit_does_not_check() {
        let region_only = parse_policy(
            r#"
rules:
  - match: { region: { x: 0, y: 900, width: 1000, height: 100 }, pages: all }
    action: { type: remove }
  - match: { region: { x: 0, y: 0, width: 100, height: 100 }, pages: [1] }
    action: { type: mask }
  - match: { region: { x: 0, y: 0, width: 100, height: 100 } }
    action: { type: replace, value: X }
"#,
        )
        .unwrap();
        assert_eq!(region_only.unaudited_region_rule_count(), 3);

        let region_keep = parse_policy(
            "rules:\n  - match: { region: { x: 0, y: 0, width: 10, height: 10 } }\n    action: { type: keep }\n",
        )
        .unwrap();
        assert_eq!(region_keep.unaudited_region_rule_count(), 0);

        let text_only = parse_policy(
            "rules:\n  - match: { text: 株式会社アルファ }\n    action: { type: remove }\n",
        )
        .unwrap();
        assert_eq!(text_only.unaudited_region_rule_count(), 0);

        let text_and_region = parse_policy(
            "rules:\n  - match: { text: 株式会社アルファ, region: { x: 0, y: 0, width: 10, height: 10 } }\n    action: { type: remove }\n",
        )
        .unwrap();
        assert_eq!(text_and_region.unaudited_region_rule_count(), 1);
    }

    #[test]
    fn category_rule_edits_matching_findings() {
        let policy = parse_policy(
            "rules:\n  - match: { category: email }\n    action: { type: mask }\n",
        )
        .unwrap();
        let ocr = vec![page_with_text("body"), page_with_text("body")];
        let findings = vec![vec![email_finding()], vec![]];

        let plans = plan_page_edits(&policy, &ocr, &findings).unwrap();

        assert_eq!(plans[0].len(), 1);
        assert_eq!(plans[0][0].style, EditStyle::Mask);
        assert_eq!(plans[0][0].rect, email_finding().rect);
        assert!(plans[1].is_empty());
    }

    #[test]
    fn text_rule_finds_matches_in_ocr_directly() {
        let policy = parse_policy(
            "rules:\n  - match: { text: 株式会社アルファ }\n    action: { type: replace, value: 開発会社A }\n",
        )
        .unwrap();
        let ocr = vec![
            page_with_text("納入元は株式会社アルファです"),
            page_with_text("無関係なページ"),
        ];
        let findings = vec![vec![], vec![]];

        let plans = plan_page_edits(&policy, &ocr, &findings).unwrap();

        assert_eq!(plans[0].len(), 1);
        assert_eq!(
            plans[0][0].style,
            EditStyle::ReplaceText {
                text: "開発会社A".to_string(),
                align: TextAlign::Center,
            }
        );
        assert!(plans[1].is_empty());
    }

    #[test]
    fn replace_alignment_is_parsed_and_carried_into_the_edit() {
        let policy = parse_policy(
            "rules:\n  - match: { text: 株式会社アルファ }\n    action: { type: replace, value: A, align: right }\n",
        )
        .unwrap();
        let ocr = vec![page_with_text("納入元は株式会社アルファです")];

        let plans = plan_page_edits(&policy, &ocr, &[vec![]]).unwrap();

        assert_eq!(
            plans[0][0].style,
            EditStyle::ReplaceText {
                text: "A".to_string(),
                align: TextAlign::Right,
            }
        );
    }

    fn char_line(text: &str, x: f32) -> OcrLine {
        OcrLine {
            text: text.to_string(),
            words: vec![Span {
                text: text.to_string(),
                rect: Rect {
                    x,
                    y: 100.0,
                    width: 20.0,
                    height: 20.0,
                },
            }],
        }
    }

    #[test]
    fn letter_spaced_candidates_still_get_edits_at_apply_time() {
        // A letter-spaced name reaches OCR as one line per character; detection
        // sees it via row-merging, so apply-time planning must too — otherwise
        // the candidate silently produces no edit.
        let policy = parse_policy(
            "rules:\n  - match: { text: 犬芝工業株式会社 }\n    action: { type: mask }\n",
        )
        .unwrap();
        let chars = ["犬", "芝", "工", "業", "株", "式", "会", "社"];
        let ocr = vec![PageOcr {
            text_angle: 0.0,
            width: 1000,
            height: 1000,
            lines: chars
                .iter()
                .enumerate()
                .map(|(index, character)| char_line(character, index as f32 * 30.0))
                .collect(),
        }];

        let plans = plan_page_edits(&policy, &ocr, &[vec![]]).unwrap();

        assert!(!plans[0].is_empty(), "letter-spaced name produced no edit");
    }

    #[test]
    fn a_pinned_finding_supplies_its_rect_when_ocr_never_read_the_text() {
        // "ここを検出" pins a corrected text at the reviewer's box; OCR misread
        // it, so a literal search finds nothing — the finding rect must be
        // used instead of silently dropping the rule.
        let policy = parse_policy(
            "rules:\n  - match: { text: 犬芝重工業株式会社 }\n    action: { type: mask }\n",
        )
        .unwrap();
        let ocr = vec![page_with_text("納入元は犬芝重工業株式です")];
        let findings = vec![vec![Finding {
            category: "organization".to_string(),
            text: "犬芝重工業株式会社".to_string(),
            rect: Rect {
                x: 40.0,
                y: 40.0,
                width: 180.0,
                height: 22.0,
            },
            detector: "manual".to_string(),
            note: None,
            unlocated: false,
            line_break: None,
            page_size: None,
        }]];

        let plans = plan_page_edits(&policy, &ocr, &findings).unwrap();

        assert_eq!(plans[0].len(), 1, "pinned finding produced no edit");
        assert_eq!(plans[0][0].rect.x, 40.0);
    }

    #[test]
    fn a_name_that_shows_below_a_longer_one_is_edited_on_a_turned_page() {
        let policy = parse_policy(
            "rules:\n  - match: { category: organization }\n    action: { type: mask }\n",
        )
        .unwrap();
        for (degrees, left) in [(-10.0, 359.0), (0.0, 359.0), (10.0, 501.0)] {
            let mut page = page_with_text("本文");
            page.text_angle = degrees;
            let name = |x: f32, y: f32, width: f32| {
                let level = Rect { x, y, width, height: 20.0 };
                let mut finding = email_finding();
                finding.category = "organization".to_string();
                finding.rect = level.turned(degrees, (500.0, 500.0));
                finding
            };
            let long = name(200.0, 400.0, 600.0);
            let below = name(left, 430.0, 140.0);
            let nested = name(300.0, 400.0, 100.0);

            let plans =
                plan_page_edits(&policy, &[page], &[vec![long.clone(), below.clone(), nested]])
                    .unwrap();

            let edited: Vec<Rect> = plans[0].iter().map(|edit| edit.rect).collect();
            assert_eq!(edited, [long.rect, below.rect], "{degrees} degrees");
        }
    }

    /// The boxes edited when every box is a candidate drawn in the picture of a
    /// page turned by 10 degrees and each rule names the candidates' category.
    fn edits_of_drawn_boxes(boxes: &[Rect], actions: &[&str]) -> Vec<PageEdit> {
        let rules: String = actions
            .iter()
            .map(|action| {
                format!("  - match: {{ category: drawn }}\n    action: {{ type: {action} }}\n")
            })
            .collect();
        let policy = parse_policy(&format!("rules:\n{rules}")).unwrap();
        let mut page = page_with_text("本文");
        page.text_angle = 10.0;
        let findings = boxes
            .iter()
            .map(|&rect| Finding { category: "drawn".to_string(), rect, ..email_finding() })
            .collect();
        plan_page_edits(&policy, &[page], &[findings]).unwrap().remove(0)
    }

    #[test]
    fn a_drawn_box_half_covered_in_the_picture_is_edited_on_a_turned_page() {
        let name = Rect { x: 525.0, y: 578.0, width: 137.0, height: 40.0 };
        let drawn = Rect { x: 537.7, y: 595.1, width: 168.0, height: 31.0 };

        assert_eq!(edits_of_drawn_boxes(&[name, drawn], &["mask"]).len(), 2);
    }

    #[test]
    fn a_drawn_band_still_takes_the_place_of_the_names_inside_it_on_a_turned_page() {
        let band = Rect { x: 0.0, y: 900.0, width: 1000.0, height: 100.0 };
        let name = Rect { x: 400.0, y: 930.0, width: 140.0, height: 44.0 };

        let edits = edits_of_drawn_boxes(&[name, band], &["mask", "remove"]);

        assert_eq!(edits.len(), 1);
        assert_eq!(edits[0].rect, band);
        assert_eq!(edits[0].style, EditStyle::Mask);
    }

    // PRD 13.1: 「覆う編集の外側に残る当該編集の領域は引き続き処理し、当該編集がマスクなら黒塗りにし」
    #[test]
    fn the_part_outside_the_cover_is_masked_on_a_turned_page() {
        let cover = Rect { x: 400.0, y: 400.0, width: 300.0, height: 120.0 };
        let name = Rect { x: 590.0, y: 430.0, width: 140.0, height: 60.0 };

        let edits = edits_of_drawn_boxes(&[name, cover], &["mask"]);

        let rects: Vec<Rect> = edits.iter().map(|edit| edit.rect).collect();
        let outside = Rect { x: 700.0, y: 430.0, width: 30.0, height: 60.0 };
        assert_eq!(rects, [outside, cover]);
        assert_eq!(edits[0].style, EditStyle::Mask);
    }

    #[test]
    fn an_unlocated_whole_page_finding_never_blacks_the_page() {
        let policy = parse_policy(
            "rules:\n  - match: { text: 図中の機密語 }\n    action: { type: mask }\n",
        )
        .unwrap();
        let ocr = vec![page_with_text("無関係な本文")];
        let findings = vec![vec![Finding {
            category: "other".to_string(),
            text: "図中の機密語".to_string(),
            rect: Rect {
                x: 0.0,
                y: 0.0,
                width: 1000.0,
                height: 1000.0,
            },
            detector: "vlm".to_string(),
            note: None,
            unlocated: true,
            line_break: None,
            page_size: None,
        }]];

        let plans = plan_page_edits(&policy, &ocr, &findings).unwrap();

        assert!(
            plans[0].is_empty(),
            "whole-page rect became an edit: {:?}",
            plans[0]
        );
    }

    #[test]
    fn a_nested_match_does_not_double_draw() {
        // Two rules whose matches occupy the same box: without suppression
        // both would draw, the second erasing part of the first's replacement
        // and leaving mixed glyph sizes inside one rect.
        let policy = parse_policy(
            "rules:\n  - match: { text: 犬芝重工業株式会社 }\n    action: { type: replace, value: A社 }\n  - match: { text: 芝重工業 }\n    action: { type: replace, value: B社 }\n",
        )
        .unwrap();
        let ocr = vec![page_with_text("納入元は犬芝重工業株式会社です")];

        let plans = plan_page_edits(&policy, &ocr, &[vec![]]).unwrap();

        assert_eq!(plans[0].len(), 1, "covered edit kept: {:?}", plans[0]);
        assert!(matches!(
            &plans[0][0].style,
            EditStyle::ReplaceText { text, .. } if text == "A社"
        ));
    }

    #[test]
    fn region_rule_applies_to_selected_pages_only() {
        let policy = parse_policy(
            "rules:\n  - match:\n      region: { x: 0, y: 900, width: 1000, height: 100 }\n      pages: [2]\n    action: { type: remove }\n",
        )
        .unwrap();
        let ocr = vec![page_with_text("one"), page_with_text("two")];
        let findings = vec![vec![], vec![]];

        let plans = plan_page_edits(&policy, &ocr, &findings).unwrap();

        assert!(plans[0].is_empty());
        assert_eq!(plans[1].len(), 1);
        assert_eq!(plans[1][0].style, EditStyle::Erase);
    }

    #[test]
    fn keep_rule_produces_no_edits() {
        let policy =
            parse_policy("rules:\n  - match: { category: email }\n    action: { type: keep }\n")
                .unwrap();
        let ocr = vec![page_with_text("body")];
        let findings = vec![vec![email_finding()]];

        let plans = plan_page_edits(&policy, &ocr, &findings).unwrap();

        assert!(plans[0].is_empty());
    }

    #[test]
    fn unknown_page_scope_keyword_is_an_error() {
        let policy = parse_policy(
            "rules:\n  - match:\n      region: { x: 0, y: 0, width: 10, height: 10 }\n      pages: odd\n    action: { type: remove }\n",
        )
        .unwrap();

        let result = plan_page_edits(&policy, &[page_with_text("one")], &[vec![]]);

        assert!(matches!(result, Err(PlanError::UnknownPageScope(_))));
    }

    // Specification: docs/PRD.jp.md 12.7, the sentences on portrait and
    // landscape pages.
    fn page_of(width: u32, height: u32) -> PageOcr {
        PageOcr {
            width,
            height,
            ..page_with_text("body")
        }
    }

    fn region_on(scope: &str) -> Policy {
        parse_policy(&format!(
            "rules:\n  - match: {{ region: {{ x: 10, y: 150, width: 50, height: 20 }}, pages: {scope} }}\n    action: {{ type: remove }}\n"
        ))
        .unwrap()
    }

    fn edited_pages(scope: &str, pages: &[PageOcr]) -> Vec<usize> {
        let plans = plan_page_edits(&region_on(scope), pages, &vec![vec![]; pages.len()]).unwrap();
        (1..=pages.len())
            .filter(|page| !plans[page - 1].is_empty())
            .collect()
    }

    #[test]
    fn a_region_reaches_only_the_pages_of_its_orientation_with_a_square_as_portrait() {
        let pages = [page_of(200, 300), page_of(300, 200), page_of(200, 200)];

        assert_eq!(edited_pages("portrait", &pages), [1, 3]);
        assert_eq!(edited_pages("landscape", &pages), [2]);
        assert_eq!(edited_pages("all", &pages), [1, 2, 3]);
    }

    #[test]
    fn the_orientation_is_judged_on_the_document_the_policy_is_applied_to() {
        let first = [page_of(200, 300), page_of(300, 200)];
        let second = [page_of(300, 200), page_of(200, 300), page_of(300, 200)];

        assert_eq!(edited_pages("landscape", &first), [2]);
        assert_eq!(edited_pages("landscape", &second), [1, 3]);
    }

    #[test]
    fn a_text_tilt_does_not_change_the_orientation() {
        let tilted = PageOcr {
            text_angle: 90.0,
            ..page_of(200, 300)
        };

        assert_eq!(edited_pages("portrait", &[tilted]), [1]);
    }

    #[test]
    fn an_orientation_no_page_has_is_no_edit_and_no_error() {
        assert_eq!(
            edited_pages("landscape", &[page_of(200, 300)]),
            Vec::<usize>::new()
        );
    }

    #[test]
    fn a_region_off_every_page_of_its_orientation_is_an_error() {
        // y 150 lies on the portrait page and below the landscape one.
        let pages = [page_of(200, 300), page_of(300, 100)];

        let result = plan_page_edits(&region_on("landscape"), &pages, &[vec![], vec![]]);

        assert!(matches!(result, Err(PlanError::OffEveryPage { .. })));
    }

    #[test]
    fn a_page_of_unknown_size_stops_an_orientation_rule_and_names_the_page() {
        for unknown in [page_of(0, 300), page_of(300, 0), page_of(0, 0)] {
            let pages = [page_of(200, 300), unknown];
            for scope in ["portrait", "landscape"] {
                let error = plan_page_edits(&region_on(scope), &pages, &[vec![], vec![]])
                    .unwrap_err()
                    .to_string();

                assert!(error.contains("page 2"), "{error}");
                assert!(error.contains("rule 1"), "{error}");
            }
            assert!(plan_page_edits(&region_on("all"), &pages, &[vec![], vec![]]).is_ok());
        }
    }

    fn pinned(text: &str, rect: Rect) -> Finding {
        Finding {
            category: "organization".to_string(),
            text: text.to_string(),
            rect,
            detector: "manual".to_string(),
            note: None,
            unlocated: false,
            line_break: None,
            page_size: None,
        }
    }

    const PINNED_RECT: Rect = Rect {
        x: 40.0,
        y: 40.0,
        width: 180.0,
        height: 22.0,
    };

    #[test]
    fn a_pinned_finding_with_other_text_supplies_no_rect() {
        let policy = parse_policy(
            "rules:\n  - match: { text: 犬芝重工業株式会社 }\n    action: { type: mask }\n",
        )
        .unwrap();
        let ocr = vec![page_with_text("無関係な本文")];
        let findings = vec![vec![pinned("猫埼電工", PINNED_RECT)]];

        let plans = plan_page_edits(&policy, &ocr, &findings).unwrap();

        assert!(plans[0].is_empty(), "{:?}", plans[0]);
    }

    #[test]
    fn a_pinned_finding_matches_the_rule_text_regardless_of_whitespace() {
        let policy = parse_policy(
            "rules:\n  - match: { text: 犬芝 重工業 }\n    action: { type: mask }\n",
        )
        .unwrap();
        let ocr = vec![page_with_text("無関係な本文")];
        let findings = vec![vec![pinned("犬芝重工業", PINNED_RECT)]];

        let plans = plan_page_edits(&policy, &ocr, &findings).unwrap();

        assert_eq!(plans[0].len(), 1, "{:?}", plans[0]);
        assert_eq!(plans[0][0].rect, PINNED_RECT);
    }

    #[test]
    fn a_pinned_full_width_band_is_not_mistaken_for_the_whole_page() {
        // A header band spans the page width but only a sliver of its height.
        let band = Rect {
            x: 0.0,
            y: 0.0,
            width: 1000.0,
            height: 30.0,
        };
        let policy = parse_policy(
            "rules:\n  - match: { text: 犬芝重工業株式会社 }\n    action: { type: mask }\n",
        )
        .unwrap();
        let ocr = vec![page_with_text("無関係な本文")];
        let findings = vec![vec![pinned("犬芝重工業株式会社", band)]];

        let plans = plan_page_edits(&policy, &ocr, &findings).unwrap();

        assert_eq!(plans[0].len(), 1, "{:?}", plans[0]);
        assert_eq!(plans[0][0].rect, band);
    }

    #[test]
    fn only_edits_mostly_inside_a_larger_one_are_suppressed_on_every_page() {
        // Listed smallest-first so the larger edit must win by area, not order.
        let policy = parse_policy(
            "rules:\n  - match: { region: { x: 150, y: 150, width: 20, height: 20 }, pages: all }\n    action: { type: mask }\n  - match: { region: { x: 100, y: 100, width: 200, height: 200 }, pages: all }\n    action: { type: mask }\n  - match: { region: { x: 250, y: 250, width: 100, height: 100 }, pages: all }\n    action: { type: mask }\n  - match: { region: { x: 600, y: 600, width: 10, height: 10 }, pages: all }\n    action: { type: mask }\n",
        )
        .unwrap();
        let rect = |x: f32, y: f32, size: f32| Rect {
            x,
            y,
            width: size,
            height: size,
        };
        let ocr = vec![page_with_text("one"), page_with_text("two")];

        let plans = plan_page_edits(&policy, &ocr, &[vec![], vec![]]).unwrap();

        for page in &plans {
            // The kept set matters, not the order they come out in.
            let mut rects: Vec<Rect> = page.iter().map(|edit| edit.rect).collect();
            rects.sort_by(|a, b| a.x.total_cmp(&b.x));
            assert_eq!(
                rects,
                vec![rect(100.0, 100.0, 200.0), rect(250.0, 250.0, 100.0), rect(600.0, 600.0, 10.0)]
            );
        }
    }

    #[test]
    fn an_edit_in_the_page_corner_inside_a_larger_one_is_suppressed() {
        let policy = parse_policy(
            "rules:\n  - match: { region: { x: 0, y: 0, width: 20, height: 20 } }\n    action: { type: mask }\n  - match: { region: { x: 0, y: 0, width: 200, height: 200 } }\n    action: { type: mask }\n",
        )
        .unwrap();

        let plans = plan_page_edits(&policy, &[page_with_text("one")], &[vec![]]).unwrap();

        assert_eq!(plans[0].len(), 1, "{:?}", plans[0]);
        assert_eq!(plans[0][0].rect.width, 200.0);
    }

    #[test]
    fn a_replacement_split_across_a_line_break_is_drawn_on_both_lines() {
        // Each line's part draws the value, so no part is ever left without
        // it; the value then reads twice.
        let line = |text: &str, y: f32| OcrLine {
            text: text.to_string(),
            words: vec![Span {
                text: text.to_string(),
                rect: Rect { x: 10.0, y, width: 200.0, height: 20.0 },
            }],
        };
        let ocr = PageOcr {
            text_angle: 0.0,
            width: 1000,
            height: 1000,
            lines: vec![line("納入元はガンマ電子", 10.0), line("工業とする", 40.0)],
        };
        let policy = parse_policy(
            "rules:\n  - match: { text: ガンマ電子工業 }\n    action: { type: replace, value: 取引先A }\n",
        )
        .unwrap();

        let edits = plan_page_edits(&policy, &[ocr], &[vec![]]).unwrap().remove(0);

        assert_eq!(edits.len(), 2);
        assert!(edits
            .iter()
            .all(|edit| matches!(&edit.style, EditStyle::ReplaceText { text, .. } if text == "取引先A")));
    }

    #[test]
    fn the_part_a_covering_edit_leaves_out_is_still_edited() {
        // The larger box covers 80% of the smaller one. Its other 20% (x 100
        // to 120) held text the smaller edit was meant to hide.
        let policy = parse_policy(
            "rules:\n  - match: { region: { x: 0, y: 0, width: 100, height: 20 } }\n    action: { type: replace, value: A社 }\n  - match: { region: { x: 20, y: 0, width: 100, height: 20 } }\n    action: { type: mask }\n",
        )
        .unwrap();

        let plans = plan_page_edits(&policy, &[page_with_text("one")], &[vec![]]).unwrap();

        let edited = |x: f32, y: f32| {
            plans[0].iter().any(|edit| {
                let r = edit.rect;
                x >= r.x && x <= r.x + r.width && y >= r.y && y <= r.y + r.height
            })
        };
        for x in [20.0, 60.0, 101.0, 110.0, 119.0] {
            assert!(edited(x, 10.0), "x {x} left readable: {:?}", plans[0]);
        }
        assert!(
            plans[0].iter().all(|edit| edit.rect.x >= 100.0
                || matches!(&edit.style, EditStyle::ReplaceText { text, .. } if text == "A社")),
            "the replacement is painted over: {:?}",
            plans[0]
        );
    }

    #[test]
    fn a_leftover_does_not_paint_over_a_neighbouring_value() {
        // The mask is mostly inside A; its leftover (x 100 to 115) lies under
        // B, which already hides that text and must stay readable as B.
        let policy = parse_policy(
            "rules:\n  - match: { region: { x: 0, y: 0, width: 100, height: 20 } }\n    action: { type: replace, value: A社 }\n  - match: { region: { x: 100, y: 0, width: 60, height: 20 } }\n    action: { type: replace, value: B社 }\n  - match: { region: { x: 40, y: 0, width: 75, height: 20 } }\n    action: { type: mask }\n",
        )
        .unwrap();

        let plans = plan_page_edits(&policy, &[page_with_text("one")], &[vec![]]).unwrap();

        let b = plans[0]
            .iter()
            .rposition(|edit| matches!(&edit.style, EditStyle::ReplaceText { text, .. } if text == "B社"))
            .expect("B is drawn");
        assert!(
            plans[0][b + 1..].iter().all(|edit| edit.rect.x + edit.rect.width <= 100.0
                || edit.rect.x >= 160.0),
            "an edit drawn after B covers it: {:?}",
            plans[0]
        );
    }

    #[test]
    fn a_leftover_on_any_side_keeps_its_edits_kind() {
        let strips = |dropped: &str, x: u32| {
            let policy = parse_policy(&format!(
                "rules:\n  - match: {{ region: {{ x: 20, y: 20, width: 100, height: 100 }} }}\n    action: {{ type: replace, value: A社 }}\n  - match: {{ region: {{ x: {x}, y: {x}, width: 100, height: 100 }} }}\n    action: {dropped}\n",
            ))
            .unwrap();
            let mut plan = plan_page_edits(&policy, &[page_with_text("one")], &[vec![]])
                .unwrap()
                .remove(0);
            plan.retain(|edit| !matches!(edit.style, EditStyle::ReplaceText { .. }));
            plan.sort_by(|a, b| (a.rect.x, a.rect.y).partial_cmp(&(b.rect.x, b.rect.y)).unwrap());
            plan
        };
        let rect = |x: f32, y: f32, width: f32, height: f32| Rect { x, y, width, height };

        // Up and left of the cover: a replacement's leftover is erased.
        let erased = strips("{ type: replace, value: B社 }", 10);
        assert_eq!(
            erased.iter().map(|edit| edit.rect).collect::<Vec<_>>(),
            vec![rect(10.0, 10.0, 10.0, 100.0), rect(20.0, 10.0, 90.0, 10.0)]
        );
        assert!(erased.iter().all(|edit| edit.style == EditStyle::Erase));

        // Down and right of the cover: a mask's leftover is masked.
        let masked = strips("{ type: mask }", 30);
        assert_eq!(
            masked.iter().map(|edit| edit.rect).collect::<Vec<_>>(),
            vec![rect(30.0, 120.0, 90.0, 10.0), rect(120.0, 30.0, 10.0, 100.0)]
        );
        assert!(masked.iter().all(|edit| edit.style == EditStyle::Mask));
    }

    #[test]
    fn leftovers_are_drawn_largest_dropped_edit_first() {
        // Both later edits are dropped under the first. The smaller one is
        // expanded first, yet the larger mask's leftover comes before it.
        let policy = parse_policy(
            "rules:\n  - match: { region: { x: 0, y: 0, width: 100, height: 20 } }\n    action: { type: replace, value: A社 }\n  - match: { region: { x: 50, y: 0, width: 55, height: 20 } }\n    action: { type: replace, value: B社 }\n  - match: { region: { x: 20, y: 0, width: 100, height: 20 } }\n    action: { type: mask }\n",
        )
        .unwrap();

        let plan = plan_page_edits(&policy, &[page_with_text("one")], &[vec![]]).unwrap().remove(0);

        let styles: Vec<&EditStyle> = plan.iter().map(|edit| &edit.style).collect();
        assert_eq!(styles.len(), 3, "{plan:?}");
        assert_eq!(styles[0], &EditStyle::Mask);
        assert_eq!(styles[1], &EditStyle::Erase);
        assert!(matches!(styles[2], EditStyle::ReplaceText { text, .. } if text == "A社"));
    }

    #[test]
    fn a_region_running_to_infinity_is_still_masked() {
        // The renderer draws such a region up to the page edge.
        let policy = parse_policy(
            "rules:\n  - match: { region: { x: 0, y: 0, width: .inf, height: 20 } }\n    action: { type: mask }\n",
        )
        .unwrap();

        let plan = plan_page_edits(&policy, &[page_with_text("one")], &[vec![]]).unwrap().remove(0);

        assert_eq!(plan.len(), 1, "{plan:?}");
        assert_eq!(plan[0].style, EditStyle::Mask);
        let r = plan[0].rect;
        assert!([r.x, r.y, r.width, r.height].iter().all(|v| v.is_finite()), "{r:?}");
        assert!(r.x <= 0.0 && r.x + r.width >= 100_000.0, "{r:?}");
    }

    #[test]
    fn of_two_equal_sized_edits_the_first_still_wins() {
        let policy = parse_policy(
            "rules:\n  - match: { region: { x: 183.9, y: 0, width: 97.2, height: 20 } }\n    action: { type: replace, value: A社 }\n  - match: { region: { x: 185.5, y: 0, width: 97.2, height: 20 } }\n    action: { type: replace, value: B社 }\n",
        )
        .unwrap();

        let plan = plan_page_edits(&policy, &[page_with_text("one")], &[vec![]]).unwrap().remove(0);

        assert!(
            plan.iter().any(|edit| matches!(&edit.style, EditStyle::ReplaceText { text, .. } if text == "A社")),
            "{plan:?}"
        );
    }

    #[test]
    fn a_region_from_minus_to_plus_infinity_masks_the_whole_row() {
        let policy = parse_policy(
            "rules:\n  - match: { region: { x: -.inf, y: 0, width: .inf, height: 20 } }\n    action: { type: mask }\n  - match: { region: { x: 10, y: 0, width: 50, height: 20 } }\n    action: { type: replace, value: A社 }\n",
        )
        .unwrap();

        let plan = plan_page_edits(&policy, &[page_with_text("one")], &[vec![]]).unwrap().remove(0);

        let r = plan[0].rect;
        assert_eq!(plan[0].style, EditStyle::Mask, "{plan:?}");
        assert!(r.x.is_finite() && r.width.is_finite() && r.x <= 0.0 && r.x + r.width >= 100_000.0, "{r:?}");
    }

    #[test]
    fn a_region_with_a_non_number_is_refused_by_name() {
        for region in [
            "{ x: .nan, y: 0, width: 200, height: 20 }",
            "{ x: 0, y: .nan, width: 200, height: 20 }",
            "{ x: 0, y: 0, width: .nan, height: 20 }",
            "{ x: 0, y: 0, width: 200, height: .nan }",
        ] {
            let policy = parse_policy(&format!(
                "rules:\n  - match: {{ text: one }}\n    action: {{ type: mask }}\n  - name: footer\n    match: {{ region: {region}, pages: [9] }}\n    action: {{ type: mask }}\n",
            ))
            .unwrap();

            let error = plan_page_edits(&policy, &[page_with_text("one")], &[vec![]])
                .expect_err(region)
                .to_string();

            assert!(error.contains("rule 2 (footer)"), "{error}");
            assert!(error.contains("NaN"), "{error}");
        }
    }

    #[test]
    fn a_finding_with_a_non_number_is_refused_too() {
        let policy =
            parse_policy("rules:\n  - match: { category: email }\n    action: { type: mask }\n").unwrap();
        let mut found = email_finding();
        found.rect.x = f32::NAN;

        let error = plan_page_edits(&policy, &[page_with_text("one")], &[vec![found]])
            .expect_err("the finding cannot be hidden")
            .to_string();

        assert!(error.contains("rule 1"), "{error}");
    }

    #[test]
    fn a_finite_region_far_outside_the_page_is_bounded() {
        let policy = parse_policy(
            "rules:\n  - match: { region: { x: -1.0e9, y: 0, width: 2.0e9, height: 20 } }\n    action: { type: mask }\n",
        )
        .unwrap();

        let plan = plan_page_edits(&policy, &[page_with_text("one")], &[vec![]]).unwrap().remove(0);

        assert_eq!(plan[0].rect, Rect { x: -1.0e7, y: 0.0, width: 2.0e7, height: 20.0 });
    }

    #[test]
    fn leftovers_of_equal_sized_edits_keep_the_rule_order() {
        let policy = parse_policy(
            "rules:\n  - match: { region: { x: 0, y: 0, width: 100, height: 20 } }\n    action: { type: replace, value: A社 }\n  - match: { region: { x: 30, y: 0, width: 80, height: 20 } }\n    action: { type: remove }\n  - match: { region: { x: 25, y: 0, width: 80, height: 20 } }\n    action: { type: mask }\n",
        )
        .unwrap();

        let plan = plan_page_edits(&policy, &[page_with_text("one")], &[vec![]]).unwrap().remove(0);

        assert_eq!(plan.len(), 3, "{plan:?}");
        assert_eq!(plan[0].style, EditStyle::Erase);
        assert_eq!(plan[1].style, EditStyle::Mask);
    }

    #[test]
    fn a_dropped_edit_leaves_three_parts_when_it_sticks_out_on_three_sides() {
        let policy = parse_policy(
            "rules:\n  - match: { region: { x: 10, y: 2, width: 80, height: 98 } }\n    action: { type: replace, value: A社 }\n  - match: { region: { x: 0, y: 0, width: 100, height: 20 } }\n    action: { type: mask }\n",
        )
        .unwrap();

        let plan = plan_page_edits(&policy, &[page_with_text("one")], &[vec![]]).unwrap().remove(0);

        let masked: Vec<Rect> = plan
            .iter()
            .filter(|edit| edit.style == EditStyle::Mask)
            .map(|edit| edit.rect)
            .collect();
        assert_eq!(
            masked,
            vec![
                Rect { x: 0.0, y: 0.0, width: 10.0, height: 20.0 },
                Rect { x: 90.0, y: 0.0, width: 10.0, height: 20.0 },
                Rect { x: 10.0, y: 0.0, width: 80.0, height: 2.0 },
            ]
        );
    }

    #[test]
    fn a_leftover_thinner_than_a_pixel_is_still_edited() {
        let policy = parse_policy(
            "rules:\n  - match: { region: { x: 0, y: 0, width: 100, height: 30 } }\n    action: { type: replace, value: A社 }\n  - match: { region: { x: 0, y: 0, width: 100.5, height: 20 } }\n    action: { type: mask }\n",
        )
        .unwrap();

        let plan = plan_page_edits(&policy, &[page_with_text("one")], &[vec![]]).unwrap().remove(0);

        assert_eq!(plan.len(), 2, "{plan:?}");
        assert_eq!(plan[0].style, EditStyle::Mask);
        assert_eq!(plan[0].rect, Rect { x: 100.0, y: 0.0, width: 0.5, height: 20.0 });
    }

    #[test]
    fn a_keep_rule_with_a_non_number_region_is_not_refused() {
        let policy = parse_policy(
            "rules:\n  - match: { region: { x: .nan, y: 0, width: 200, height: 20 } }\n    action: { type: keep }\n",
        )
        .unwrap();

        let plan = plan_page_edits(&policy, &[page_with_text("one")], &[vec![]]).unwrap().remove(0);

        assert!(plan.is_empty(), "{plan:?}");
    }

    #[test]
    fn a_region_without_a_positive_size_is_refused_by_name() {
        for region in [
            "{ x: 10.5, y: 10, width: 0, height: 20 }",
            "{ x: 10, y: 10, width: 20, height: -5 }",
        ] {
            let policy = parse_policy(&format!(
                "rules:\n  - name: footer\n    match: {{ region: {region} }}\n    action: {{ type: mask }}\n",
            ))
            .unwrap();

            let error = plan_page_edits(&policy, &[page_with_text("one")], &[vec![]])
                .expect_err(region)
                .to_string();

            assert!(error.contains("rule 1 (footer)"), "{error}");
            assert!(error.contains("greater than 0"), "{error}");
        }
    }

    #[test]
    fn a_region_that_reaches_no_page_is_refused_by_name() {
        for region in [
            "{ x: 1000, y: 0, width: 50, height: 20 }",
            "{ x: 0, y: -20, width: 50, height: 20 }",
            "{ x: -.inf, y: 0, width: 50, height: 20 }",
        ] {
            let policy = parse_policy(&format!(
                "rules:\n  - name: footer\n    match: {{ region: {region} }}\n    action: {{ type: mask }}\n",
            ))
            .unwrap();

            let error = plan_page_edits(&policy, &[page_with_text("one")], &[vec![]])
                .expect_err(region)
                .to_string();

            assert!(error.contains("rule 1 (footer)"), "{error}");
        }
    }

    #[test]
    fn a_region_is_checked_only_against_the_pages_it_applies_to() {
        let mut short = page_with_text("one");
        short.height = 500;
        let pages = [page_with_text("one"), short];
        let plan = |scope: &str| {
            let policy = parse_policy(&format!(
                "rules:\n  - match: {{ region: {{ x: 0, y: 900, width: 1000, height: 100 }}, pages: {scope} }}\n    action: {{ type: mask }}\n",
            ))
            .unwrap();
            plan_page_edits(&policy, &pages, &[vec![], vec![]])
        };

        assert!(plan("all").is_ok(), "the tall page has this footer");
        assert!(plan("[1, 9]").is_ok(), "one of its pages exists");
        assert!(plan("[2]").is_err(), "the short page has no such footer");
        assert!(plan("[9]").is_err(), "there is no such page");
        assert!(plan("[]").is_err(), "it names no page");
    }

    #[test]
    fn a_finding_that_covers_no_part_of_its_page_is_refused_by_name() {
        let policy = parse_policy(
            "rules:\n  - name: mail\n    match: { category: email }\n    action: { type: mask }\n",
        )
        .unwrap();
        let mut off = email_finding();
        off.rect.x = 1000.0;

        let error = plan_page_edits(&policy, &[page_with_text("one")], &[vec![off]])
            .expect_err("the finding cannot be hidden")
            .to_string();

        assert!(error.contains("rule 1 (mail)"), "{error}");
        assert!(error.contains("page 1"), "{error}");
    }
}

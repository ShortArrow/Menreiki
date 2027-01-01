//! Anonymization policy: which findings, texts, and regions to transform,
//! and how.
//!
//! A policy is a YAML document the user reviews and reuses across documents
//! of the same engagement. `plan_page_edits` expands it against a document's
//! OCR results and findings into concrete per-page edits, which are persisted
//! before being applied so every transformation stays auditable.

use std::path::Path;

use menreiki_core::{EditStyle, Finding, PageEdit, PageOcr, Rect, TextAlign};
use menreiki_detect::detect_page;
use menreiki_lang_ja::literal_rule;
use serde::Deserialize;

/// A parsed policy document.
#[derive(Debug, Deserialize)]
pub struct Policy {
    /// Rules, expanded in this order; [`plan_page_edits`] then drops edits mostly covered by a larger one.
    pub rules: Vec<Rule>,
}

impl Policy {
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
    /// Optional label for the rule; not used when planning edits.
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
    /// Pages a `region` applies to: `all` or a list of 1-based page numbers.
    #[serde(default)]
    pub pages: Option<PageScope>,
}

/// Pages a region rule applies to: a list of 1-based page numbers, or the keyword `all`.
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
    #[error("unknown page scope keyword: {0} (expected \"all\" or a page list)")]
    UnknownPageScope(String),
}

/// Expands a policy into one edit list per page.
///
/// `findings_pages` must be indexed by 0-based page like `ocr_pages`; page
/// numbers inside the policy are 1-based, matching what the user sees.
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

    for rule in &policy.rules {
        let Some(style) = edit_style(&rule.action) else {
            continue;
        };

        if let Some(category) = &rule.r#match.category {
            for (page_index, findings) in findings_pages.iter().enumerate() {
                if page_index >= plans.len() {
                    break;
                }
                for finding in findings.iter().filter(|f| &f.category == category) {
                    plans[page_index].push(PageEdit {
                        rect: finding.rect,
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
                        rect: finding.rect,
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
                        rect: finding.rect,
                        style: style.clone(),
                    });
                }
            }
        }

        if let Some(region) = &rule.r#match.region {
            let scope = rule.r#match.pages.clone();
            for page_index in 0..plans.len() {
                if scope_contains(&scope, page_index as u16 + 1)? {
                    plans[page_index].push(PageEdit {
                        rect: *region,
                        style: style.clone(),
                    });
                }
            }
        }
    }
    Ok(plans
        .into_iter()
        .zip(ocr_pages)
        .map(|(edits, page)| suppress_covered_edits(edits, page))
        .collect())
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

/// The share of an edit that must lie under a larger one to count as wholly
/// covered. It is a little below 1 because of rounding.
const ALL_COVERED: f32 = 0.999;

/// Drops edits whose rect is mostly covered by a larger edit on the same
/// page. Nested matches (犬芝重工業株式会社 and 芝重工業) would otherwise both
/// draw, the smaller one re-erasing part of the larger one's replacement and
/// leaving mixed glyph sizes inside a single box.
///
/// The upright boxes of neighbouring rows of a turned page can overlap, so
/// there an edit must also be mostly covered when both are compared as
/// [`PageOcr::level`] gives them. An edit wholly covered in the picture is
/// always dropped.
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
            .partial_cmp(&area(&a.rect))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut kept: Vec<PageEdit> = Vec::new();
    for edit in ordered {
        let covered = kept.iter().any(|previous| {
            let in_picture = covered_share(&previous.rect, &edit.rect);
            in_picture >= ALL_COVERED
                || in_picture >= 0.7
                    && covered_share(&page.level(previous.rect), &page.level(edit.rect)) >= 0.7
        });
        if !covered {
            kept.push(edit);
        }
    }
    kept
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

fn scope_contains(scope: &Option<PageScope>, page_number: u16) -> Result<bool, PlanError> {
    match scope {
        None => Ok(true),
        Some(PageScope::Pages(pages)) => Ok(pages.contains(&page_number)),
        Some(PageScope::Keyword(keyword)) if keyword == "all" => Ok(true),
        Some(PageScope::Keyword(keyword)) => Err(PlanError::UnknownPageScope(keyword.clone())),
    }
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

    fn pinned(text: &str, rect: Rect) -> Finding {
        Finding {
            category: "organization".to_string(),
            text: text.to_string(),
            rect,
            detector: "manual".to_string(),
            note: None,
            unlocated: false,
            line_break: None,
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
}

//! A literal term split across a line break: two consecutive lines are
//! joined when the second sits just below the first in the same column.
//! Thresholds: the second line's top is at least half the first line's
//! height below the first's top; the gap between them is at most the taller
//! line's height; their horizontal overlap is at least half the narrower
//! line's width. Each line's part is reported as its own finding carrying
//! the whole matched text.

use menreiki_core::{Finding, OcrLine, PageOcr, Rect, Span};
use menreiki_detect::{detect_page, RegexRule};

fn line(text: &str, x: f32, y: f32, width: f32, height: f32) -> OcrLine {
    OcrLine {
        text: text.to_string(),
        words: vec![Span {
            text: text.to_string(),
            rect: Rect {
                x,
                y,
                width,
                height,
            },
        }],
    }
}

fn page(lines: Vec<OcrLine>) -> PageOcr {
    PageOcr {
        width: 1000,
        height: 1000,
        lines,
    }
}

fn literal(pattern: &str) -> RegexRule {
    RegexRule::new("organization", pattern).unwrap().joining_lines()
}

fn rows(findings: &[Finding]) -> Vec<f32> {
    let mut rows: Vec<f32> = findings.iter().map(|finding| finding.rect.y).collect();
    rows.sort_by(f32::total_cmp);
    rows
}

const GAMMA: &str = r"ガ\s*ン\s*マ\s*電\s*子\s*工\s*業";

#[test]
fn a_japanese_name_split_across_a_line_break_is_found_in_both_lines() {
    let ocr = page(vec![
        line("納入元はガンマ電子", 10.0, 10.0, 200.0, 20.0),
        line("工業とする", 10.0, 40.0, 200.0, 20.0),
    ]);

    let findings = detect_page(&ocr, &[literal(GAMMA)]);

    assert_eq!(rows(&findings), vec![10.0, 40.0]);
    assert!(findings.iter().all(|finding| finding.text == "ガンマ電子工業"));
}

#[test]
fn a_rule_that_does_not_join_lines_matches_one_line_only() {
    let ocr = page(vec![
        line("納入元はガンマ電子", 10.0, 10.0, 200.0, 20.0),
        line("工業とする", 10.0, 40.0, 200.0, 20.0),
    ]);

    let rule = RegexRule::new("organization", GAMMA).unwrap();

    assert!(detect_page(&ocr, &[rule]).is_empty());
}

#[test]
fn the_gap_may_be_the_taller_line_height_but_no_more() {
    let at = |y: f32| {
        page(vec![
            line("ガンマ電子", 10.0, 10.0, 200.0, 20.0),
            line("工業", 10.0, y, 200.0, 20.0),
        ])
    };

    assert_eq!(detect_page(&at(50.0), &[literal(GAMMA)]).len(), 2);
    assert!(detect_page(&at(50.5), &[literal(GAMMA)]).is_empty());
}

#[test]
fn the_second_line_must_start_half_a_line_below_the_first() {
    let at = |y: f32| {
        page(vec![
            line("ガンマ電子", 10.0, 10.0, 200.0, 20.0),
            line("工業", 300.0, y, 200.0, 20.0),
        ])
    };
    let overlapping = |y: f32| {
        page(vec![
            line("ガンマ電子", 10.0, 10.0, 200.0, 20.0),
            line("工業", 10.0, y, 200.0, 20.0),
        ])
    };

    assert_eq!(detect_page(&overlapping(20.0), &[literal(GAMMA)]).len(), 2);
    assert!(detect_page(&overlapping(19.5), &[literal(GAMMA)]).is_empty());
    assert!(detect_page(&at(40.0), &[literal(GAMMA)]).is_empty());
}

#[test]
fn lines_in_neighbouring_columns_are_not_joined() {
    // Overlap exactly half the narrower width joins; less does not.
    let at = |x: f32| {
        page(vec![
            line("ガンマ電子", 10.0, 10.0, 200.0, 20.0),
            line("工業", x, 40.0, 200.0, 20.0),
        ])
    };

    assert_eq!(detect_page(&at(110.0), &[literal(GAMMA)]).len(), 2);
    assert!(detect_page(&at(110.5), &[literal(GAMMA)]).is_empty());
}

#[test]
fn a_line_above_the_first_is_not_joined() {
    let ocr = page(vec![
        line("ガンマ電子", 10.0, 40.0, 200.0, 20.0),
        line("工業", 10.0, 10.0, 200.0, 20.0),
    ]);

    assert!(detect_page(&ocr, &[literal(GAMMA)]).is_empty());
}

#[test]
fn a_latin_name_hyphenated_at_the_break_is_found() {
    let ocr = page(vec![
        line("supplied by Gam-", 10.0, 10.0, 200.0, 20.0),
        line("ma Systems", 10.0, 40.0, 200.0, 20.0),
    ]);

    let findings = detect_page(&ocr, &[literal("Gamma")]);

    assert_eq!(rows(&findings), vec![10.0, 40.0]);
}

#[test]
fn a_dash_between_a_letter_and_a_digit_is_optional() {
    // A dash between two Latin letters or digits may be a soft break.
    let ocr = page(vec![
        line("型式はMNR-", 10.0, 10.0, 200.0, 20.0),
        line("0042とする", 10.0, 40.0, 200.0, 20.0),
    ]);

    assert_eq!(detect_page(&ocr, &[literal("MNR-0042")]).len(), 2);
    assert_eq!(detect_page(&ocr, &[literal("MNR0042")]).len(), 2);
}

#[test]
fn a_name_across_three_lines_is_not_found() {
    let ocr = page(vec![
        line("ガン", 10.0, 10.0, 200.0, 20.0),
        line("マ電子", 10.0, 40.0, 200.0, 20.0),
        line("工業", 10.0, 70.0, 200.0, 20.0),
    ]);

    assert!(detect_page(&ocr, &[literal(GAMMA)]).is_empty());
}

#[test]
fn a_match_inside_one_line_is_not_reported_twice() {
    let ocr = page(vec![
        line("ガンマ電子工業", 10.0, 10.0, 200.0, 20.0),
        line("とする", 10.0, 40.0, 200.0, 20.0),
    ]);

    assert_eq!(detect_page(&ocr, &[literal(GAMMA)]).len(), 1);
}

#[test]
fn a_part_far_wider_than_its_text_is_dropped_as_inside_one_line() {
    // Same rule as a match inside one line: a box over six times as wide as
    // its characters' height times their count is a word-mapping artifact.
    let ocr = page(vec![
        line("犬", 10.0, 10.0, 300.0, 20.0),
        line("芝", 10.0, 40.0, 300.0, 20.0),
    ]);

    assert!(detect_page(&ocr, &[literal("犬芝")]).is_empty());
}

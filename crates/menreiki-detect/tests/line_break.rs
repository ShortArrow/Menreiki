//! A literal term split across a line break: two consecutive lines are
//! joined when the second sits just below the first in the same column.
//! Thresholds: the second line's top is at least half the first line's
//! height below the first's top; the gap between them is at most the taller
//! line's height; their horizontal overlap is at least half the narrower
//! line's width. Each line's part is reported as its own finding carrying
//! the whole matched text.

use menreiki_core::{Finding, LineBreakPart, OcrLine, PageOcr, Rect, Span};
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
        text_angle: 0.0,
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

/// One box per letter, 40 px letters, on a page of 3000 px turned clockwise.
fn turned_line(text: &str, x: f32, y: f32, degrees: f32) -> OcrLine {
    let words = text.chars().enumerate().map(|(index, letter)| {
        let level = Rect { x: x + index as f32 * 40.0, y, width: 40.0, height: 40.0 };
        Span { text: letter.to_string(), rect: level.turned(degrees, (1500.0, 1500.0)) }
    });
    OcrLine { text: text.to_string(), words: words.collect() }
}

fn turned_wrap(degrees: f32, pitch: f32) -> PageOcr {
    let filler = "あ".repeat(35);
    PageOcr {
        text_angle: degrees,
        width: 3000,
        height: 3000,
        lines: vec![
            turned_line(&format!("{filler}ガンマ電子"), 200.0, 1000.0, degrees),
            turned_line(&format!("工業{filler}"), 200.0, 1000.0 + pitch, degrees),
        ],
    }
}

#[test]
fn a_name_split_across_a_line_break_is_found_on_a_turned_page() {
    for degrees in [-30.0, -3.2, 0.0, 3.2, 30.0] {
        let findings = detect_page(&turned_wrap(degrees, 60.0), &[literal(GAMMA)]);

        assert_eq!(findings.len(), 2, "{degrees} degrees");
    }
}

#[test]
fn a_name_split_between_lines_of_two_words_is_found_on_a_turned_page() {
    let word = |text: &str, x: f32, y: f32, width: f32| {
        let level = Rect { x, y, width, height: 40.0 };
        let rect = level.turned(10.0, (1500.0, 1500.0));
        line(text, rect.x, rect.y, rect.width, rect.height)
    };
    let mut first = word("manufactured", 200.0, 1000.0, 620.0);
    first.words.push(word("ガンマ電子", 840.0, 1000.0, 620.0).words[0].clone());
    first.text = "manufactured ガンマ電子".to_string();
    let mut ocr = turned_wrap(10.0, 60.0);
    ocr.lines = vec![first, word("工業", 200.0, 1060.0, 200.0)];

    assert_eq!(detect_page(&ocr, &[literal(GAMMA)]).len(), 2);
}

#[test]
fn distant_lines_of_a_turned_page_are_not_joined() {
    for degrees in [-30.0, -3.2, 0.0, 3.2, 30.0] {
        let findings = detect_page(&turned_wrap(degrees, 100.0), &[literal(GAMMA)]);

        assert!(findings.is_empty(), "{degrees} degrees");
    }
}

#[test]
fn a_match_inside_a_long_word_takes_the_whole_word_on_a_turned_page() {
    let level = Rect { x: 1000.0, y: 1000.0, width: 600.0, height: 40.0 };
    let word = level.turned(10.0, (1500.0, 1500.0));
    let text = "taro.gamma.denshi@example.com";
    let ocr = PageOcr {
        text_angle: 10.0,
        width: 3000,
        height: 3000,
        lines: vec![line(text, word.x, word.y, word.width, word.height)],
    };

    let findings = detect_page(&ocr, &[literal("gamma.denshi")]);

    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].rect, word);
}

#[test]
fn a_short_match_inside_a_long_word_is_kept() {
    for degrees in [0.0, 10.0] {
        let level = Rect { x: 1000.0, y: 1000.0, width: 468.0, height: 38.0 };
        let word = level.turned(degrees, (1500.0, 1500.0));
        let ocr = PageOcr {
            text_angle: degrees,
            width: 3000,
            height: 3000,
            lines: vec![line("XK-GAMMADENSHI-2000", word.x, word.y, word.width, word.height)],
        };

        let findings = detect_page(&ocr, &[literal("XK")]);

        assert_eq!(findings.len(), 1, "{degrees} degrees");
        assert_eq!(findings[0].rect, word);
    }
}

#[test]
fn a_match_along_a_steeply_turned_line_is_kept() {
    let text = "あ".repeat(80);
    let ocr = PageOcr {
        text_angle: 40.0,
        width: 3000,
        height: 3000,
        lines: vec![turned_line(&text, -100.0, 1480.0, 40.0)],
    };

    assert_eq!(detect_page(&ocr, &[literal(&text)]).len(), 1);
}

#[test]
fn a_box_stretched_to_a_distant_word_is_dropped_on_a_turned_page() {
    let mut stretched = turned_line("矢印", 300.0, 1480.0, 20.0);
    stretched.words[1] = turned_line("印", 1300.0, 1480.0, 20.0).words[0].clone();
    let ocr = PageOcr { text_angle: 20.0, width: 3000, height: 3000, lines: vec![stretched] };

    assert_eq!(detect_page(&ocr, &[literal("矢印")]).len(), 0);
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

    assert_eq!(detect_page(&at(-90.0), &[literal(GAMMA)]).len(), 2);
    assert!(detect_page(&at(-90.5), &[literal(GAMMA)]).is_empty());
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
fn a_line_returned_as_one_wide_box_is_masked_whole() {
    // An engine may return a line as one box; a part too wide for its text
    // is then masked by the line's box rather than dropped.
    let ocr = page(vec![
        line("犬", 10.0, 10.0, 300.0, 20.0),
        line("芝", 10.0, 40.0, 300.0, 20.0),
    ]);

    assert_eq!(detect_page(&ocr, &[literal("犬芝")]).len(), 2);
}

/// A line as the Windows OCR engine returns Japanese: one box per character,
/// 20 wide, with 一 and ー only 2 high, as in the bundled sample's OCR.
fn char_line(text: &str, x: f32, y: f32) -> OcrLine {
    let words = text
        .chars()
        .enumerate()
        .map(|(index, character)| {
            let flat = matches!(character, '一' | 'ー');
            Span {
                text: character.to_string(),
                rect: Rect {
                    x: x + index as f32 * 22.0,
                    y: if flat { y + 9.0 } else { y },
                    width: 20.0,
                    height: if flat { 2.0 } else { 20.0 },
                },
            }
        })
        .collect();
    OcrLine {
        text: text.to_string(),
        words,
    }
}

#[test]
fn a_part_of_flat_glyphs_is_masked() {
    let ocr = page(vec![
        char_line("担当は田中", 10.0, 10.0),
        char_line("一郎とする", 10.0, 40.0),
    ]);

    let findings = detect_page(&ocr, &[literal("田中一")]);

    assert_eq!(findings.len(), 2, "the half 「一」 must be masked too");
}

#[test]
fn a_wrap_from_the_right_edge_to_the_left_edge_is_masked() {
    let ocr = page(vec![
        char_line("納入元はガンマ電子株式会社のガンマ", 10.0, 10.0),
        char_line("電子工業とし、検収は当社が行う", 10.0, 40.0),
    ]);

    let findings = detect_page(&ocr, &[literal(GAMMA)]);

    assert_eq!(rows(&findings), vec![10.0, 40.0]);
}

#[test]
fn a_part_stretched_along_a_connector_is_masked_by_its_line() {
    // The second line's first box runs along an arrow: 2 characters in a
    // box 400 wide on a 20-high line.
    let mut second = char_line("工業とする", 10.0, 40.0);
    second.words[0] = Span {
        text: "工業".to_string(),
        rect: Rect {
            x: 10.0,
            y: 40.0,
            width: 400.0,
            height: 20.0,
        },
    };
    second.words.remove(1);
    let ocr = page(vec![char_line("本件の部品の納入元は、主にガンマ電子", 10.0, 10.0), second]);

    let findings = detect_page(&ocr, &[literal(GAMMA)]);

    // Dropping the half would leave 工業 readable and the audit passing.
    assert_eq!(rows(&findings), vec![10.0, 40.0]);
    let second = findings.iter().find(|finding| finding.rect.y == 40.0).unwrap();
    assert!(second.rect.width >= 400.0, "masked by the whole line's box");
}

#[test]
fn flat_glyphs_matched_within_one_line_are_masked() {
    let ocr = page(vec![char_line("型番は一ー一です", 10.0, 10.0)]);

    assert_eq!(detect_page(&ocr, &[literal("一ー一")]).len(), 1);
}

#[test]
fn each_part_says_which_side_of_the_break_it_is() {
    let ocr = page(vec![
        line("納入元はガンマ電子", 10.0, 10.0, 200.0, 20.0),
        line("工業とする", 10.0, 40.0, 200.0, 20.0),
    ]);

    let mut findings = detect_page(&ocr, &[literal(GAMMA)]);
    findings.sort_by(|a, b| a.rect.y.total_cmp(&b.rect.y));

    assert_eq!(findings[0].line_break, Some(LineBreakPart::Head));
    assert_eq!(findings[1].line_break, Some(LineBreakPart::Tail));
}

#[test]
fn a_tail_whose_head_was_dropped_stands_alone() {
    // The head's box covers most of the page and is dropped; the tail is then
    // reported as a match of its own, so a replacement is still drawn there.
    let ocr = page(vec![
        line("納入元はガンマ電子", 10.0, 10.0, 980.0, 600.0),
        line("工業とする", 10.0, 700.0, 980.0, 20.0),
    ]);

    let findings = detect_page(&ocr, &[literal(GAMMA)]);

    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].rect.y, 700.0);
    assert_eq!(findings[0].line_break, None);
}

#[test]
fn a_head_whose_tail_was_dropped_stands_alone() {
    let ocr = page(vec![
        line("納入元はガンマ電子", 10.0, 10.0, 980.0, 20.0),
        line("工業とする", 10.0, 40.0, 980.0, 600.0),
    ]);

    let findings = detect_page(&ocr, &[literal(GAMMA)]);

    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].rect.y, 10.0);
    assert_eq!(findings[0].line_break, None);
}

//! Acceptance scenarios of docs/PRD.jp.md, section 25, run through the CLI.

use std::fs;
use std::path::{Path, PathBuf};

use menreiki_test_support::minimal_pdf_with_japanese_text;

fn menreiki() -> assert_cmd::Command {
    let pdfium = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vendor/pdfium");
    let mut command = assert_cmd::Command::cargo_bin("menreiki").unwrap();
    command.env("MENREIKI_PDFIUM_PATH", pdfium);
    command
}

fn analyzed(tmp: &Path, name: &str, pdf: &[u8]) -> PathBuf {
    let input = tmp.join(format!("{name}.pdf"));
    let project = tmp.join(format!("{name}.menreiki"));
    fs::write(&input, pdf).unwrap();
    menreiki().arg("import").arg(&input).arg("--project").arg(&project).assert().success();
    menreiki().arg("analyze").arg(&project).assert().success();
    project
}

/// How often the text recognised on the project's pages holds `needle`,
/// spaces ignored. Counts in the stored result instead of calling `search`,
/// so it does not share the matcher under test.
fn times_read(project: &Path, needle: &str) -> usize {
    menreiki_project::load_ocr_pages(project)
        .unwrap()
        .iter()
        .flat_map(|page| &page.lines)
        .map(|line| line.text.replace(char::is_whitespace, "").matches(needle).count())
        .sum()
}

/// AC-01. The two names stand for one entity by carrying the same alias;
/// the CLI has no other way to say so.
#[test]
fn ac01_both_spellings_of_a_company_become_one_alias_everywhere() {
    // Given a 20-page PDF with one name on ten pages and the other on five
    let tmp = tempfile::tempdir().unwrap();
    let mut texts = vec!["納入元は株式会社アルファです"; 10];
    texts.extend(["納入元はアルファ社です"; 5]);
    texts.extend(["仕様を確認してください"; 5]);
    let project = analyzed(tmp.path(), "spec", &minimal_pdf_with_japanese_text(&texts));
    // アルフ is the part of both names that has no small kana
    assert_eq!(times_read(&project, "アルフ"), 15, "the document must be readable at all");

    // When both names get the same alias and the policy is applied
    let policy = tmp.path().join("policy.yaml");
    fs::write(
        &policy,
        "rules:\n\
         - match: { text: 株式会社アルファ }\n  action: { type: replace, value: 開発会社A }\n\
         - match: { text: アルファ社 }\n  action: { type: replace, value: 開発会社A }\n",
    )
    .unwrap();
    menreiki().arg("apply").arg(&project).arg("--policy").arg(&policy).assert().success();
    menreiki().arg("export").arg(&project).assert().success();

    // Then the exported PDF, read again from nothing, shows the alias in all
    // fifteen places and the name in none
    let exported = fs::read(project.join("output").join("sanitized.pdf")).unwrap();
    let output = analyzed(tmp.path(), "output", &exported);
    assert_eq!(
        (times_read(&output, "開発会社A"), times_read(&output, "アルフ")),
        (15, 0),
        "(alias, original name)"
    );
    // and its bytes hold the name in neither encoding a PDF string can use
    for name in ["アルファ", "アルフア"] {
        let utf16: Vec<u8> = name.encode_utf16().flat_map(u16::to_be_bytes).collect();
        for bytes in [name.as_bytes(), utf16.as_slice()] {
            assert!(!exported.windows(bytes.len()).any(|window| window == bytes));
        }
    }
}

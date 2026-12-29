use std::fs;
use std::path::{Path, PathBuf};

fn repo_path(parts: &[&str]) -> PathBuf {
    let mut path = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..");
    for part in parts {
        path = path.join(part);
    }
    path
}

fn import_and_analyze(input: &Path, project_dir: &Path) {
    assert_cmd::Command::cargo_bin("menreiki")
        .unwrap()
        .arg("import")
        .arg(input)
        .arg("--project")
        .arg(project_dir)
        .assert()
        .success();
    assert_cmd::Command::cargo_bin("menreiki")
        .unwrap()
        .env("MENREIKI_PDFIUM_PATH", repo_path(&["vendor", "pdfium"]))
        .arg("analyze")
        .arg(project_dir)
        .assert()
        .success();
    assert!(project_dir.join("pages").join("page-001.png").exists());
}

#[test]
fn a_pdf_with_bytes_before_its_header_is_imported_and_analyzed() {
    let tmp = tempfile::tempdir().unwrap();
    let pdf = fs::read(repo_path(&["test-documents", "dummy-spec.pdf"])).unwrap();
    for (name, prefix) in [("bom.pdf", &b"\xEF\xBB\xBF"[..]), ("blank.pdf", &b"\r\n\r\n"[..])] {
        let input = tmp.path().join(name);
        fs::write(&input, [prefix, &pdf[..]].concat()).unwrap();

        import_and_analyze(&input, &tmp.path().join(format!("{name}.menreiki")));
    }
}

#[test]
fn a_png_under_a_jpeg_name_is_imported_and_analyzed() {
    let tmp = tempfile::tempdir().unwrap();
    let input = tmp.path().join("scan.jpg");
    fs::copy(repo_path(&["test-documents", "dummy-page.png"]), &input).unwrap();

    import_and_analyze(&input, &tmp.path().join("scan.menreiki"));
}

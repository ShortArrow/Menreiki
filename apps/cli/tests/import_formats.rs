//! Import asks the reader analyze will use, so every file it accepts must
//! analyze, and files that analyze reads today stay importable.

use std::fs;
use std::path::{Path, PathBuf};

fn repo_path(parts: &[&str]) -> PathBuf {
    let mut path = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..");
    for part in parts {
        path = path.join(part);
    }
    path
}

fn menreiki(args: &[&std::ffi::OsStr]) -> bool {
    assert_cmd::Command::cargo_bin("menreiki")
        .unwrap()
        .env("MENREIKI_PDFIUM_PATH", repo_path(&["vendor", "pdfium"]))
        .args(args)
        .output()
        .unwrap()
        .status
        .success()
}

/// A 1x1 GIF and a 1x1 BMP, written out byte for byte.
const GIF: &[u8] = b"GIF89a\x01\x00\x01\x00\x80\x00\x00\x00\x00\x00\xff\xff\xff!\xf9\x04\x01\x00\x00\x00\x00,\x00\x00\x00\x00\x01\x00\x01\x00\x00\x02\x02D\x01\x00;";
const BMP: &[u8] = b"BM\x3a\x00\x00\x00\x00\x00\x00\x00\x36\x00\x00\x00\x28\x00\x00\x00\x01\x00\x00\x00\x01\x00\x00\x00\x01\x00\x18\x00\x00\x00\x00\x00\x04\x00\x00\x00\x13\x0b\x00\x00\x13\x0b\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\xff\xff\xff\x00";

#[test]
fn import_accepts_exactly_the_files_analyze_reads() {
    let tmp = tempfile::tempdir().unwrap();
    let pdf = fs::read(repo_path(&["test-documents", "dummy-spec.pdf"])).unwrap();
    let png = fs::read(repo_path(&["test-documents", "dummy-page.png"])).unwrap();
    let pdf_after = |padding: usize| [vec![b' '; padding], pdf.clone()].concat();
    let table: Vec<(&str, Vec<u8>, bool)> = vec![
        ("plain.pdf", pdf.clone(), true),
        ("bom.pdf", [&b"\xEF\xBB\xBF"[..], &pdf[..]].concat(), true),
        ("blank-line.pdf", [&b"\r\n"[..], &pdf[..]].concat(), true),
        ("header-at-1020.pdf", pdf_after(1020), true),
        ("header-at-1024.pdf", pdf_after(1024), true),
        ("header-at-1100.pdf", pdf_after(1100), false),
        ("text.pdf", b"plain text".to_vec(), false),
        ("png-named.pdf", png.clone(), false),
        ("png-named.jpg", png.clone(), true),
        ("gif-named.png", GIF.to_vec(), true),
        ("bmp-named.png", BMP.to_vec(), true),
        ("pdf-named.jpg", pdf.clone(), false),
    ];

    for (name, bytes, expected) in table {
        let input = tmp.path().join(name);
        fs::write(&input, bytes).unwrap();
        let project_dir = tmp.path().join(format!("{name}.menreiki"));

        let imported = menreiki(&["import".as_ref(), input.as_os_str(), "--project".as_ref(), project_dir.as_os_str()]);

        assert_eq!(imported, expected, "{name}: import");
        assert_eq!(project_dir.exists(), imported, "{name}: project folder");
        if imported {
            assert!(menreiki(&["analyze".as_ref(), project_dir.as_os_str()]), "{name}: analyze");
        }
    }
}

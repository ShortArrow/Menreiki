use std::path::{Path, PathBuf};

/// File name of the project manifest in the project root.
pub const MANIFEST_FILE_NAME: &str = "project.mnrk";
/// Manifest file name used by older builds; still accepted when reading.
pub const LEGACY_MANIFEST_FILE_NAME: &str = "project.json";
/// Project subdirectory for the imported source document.
pub const SOURCE_DIR: &str = "source";
/// Project subdirectory for rasterized source page images.
pub const PAGES_DIR: &str = "pages";
/// Project subdirectory for per-page OCR results.
pub const OCR_DIR: &str = "ocr";
/// Project subdirectory for per-page findings.
pub const FINDINGS_DIR: &str = "findings";
/// Project subdirectory for the edit plan and review decisions.
pub const DECISIONS_DIR: &str = "decisions";
/// Project subdirectory for transformed page images.
pub const RENDERS_DIR: &str = "renders";
/// Project subdirectory for the sanitized outputs (PDF, Markdown and page images).
pub const OUTPUT_DIR: &str = "output";
/// Project subdirectory for the audit report.
pub const AUDIT_DIR: &str = "audit";
/// Project subdirectory for the project dictionary.
pub const RULES_DIR: &str = "rules";
/// Project subdirectory for the entity register.
pub const ENTITIES_DIR: &str = "entities";

/// Accepts what the user opened — the project directory itself, or the
/// `project.mnrk` manifest inside it (file pickers and double-clicked file
/// associations hand over the file) — and returns the project directory.
pub fn resolve_project_dir(path: &Path) -> PathBuf {
    if path.is_file() {
        path.parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| path.to_path_buf())
    } else {
        path.to_path_buf()
    }
}

/// Location of the rasterized source image for a 0-based page index:
/// `pages/page-001.png`.
pub fn page_image_path(project_dir: &Path, page_index: u16) -> PathBuf {
    project_dir
        .join(PAGES_DIR)
        .join(page_file_name(page_index, "png"))
}

/// Location of the OCR result for a 0-based page index: `ocr/page-001.json`.
pub fn page_ocr_path(project_dir: &Path, page_index: u16) -> PathBuf {
    project_dir
        .join(OCR_DIR)
        .join(page_file_name(page_index, "json"))
}

/// Location of the findings for a 0-based page index: `findings/page-001.json`.
pub fn page_findings_path(project_dir: &Path, page_index: u16) -> PathBuf {
    project_dir
        .join(FINDINGS_DIR)
        .join(page_file_name(page_index, "json"))
}

/// Location of the transformed image for a 0-based page index:
/// `renders/page-001.png`.
pub fn page_render_path(project_dir: &Path, page_index: u16) -> PathBuf {
    project_dir
        .join(RENDERS_DIR)
        .join(page_file_name(page_index, "png"))
}

/// Location of the persisted edit plan: `decisions/plan.json`.
pub fn plan_path(project_dir: &Path) -> PathBuf {
    project_dir.join(DECISIONS_DIR).join("plan.json")
}

/// Location of the persisted review decisions: `decisions/decisions.json`.
pub fn decisions_path(project_dir: &Path) -> PathBuf {
    project_dir.join(DECISIONS_DIR).join("decisions.json")
}

/// Location of the reconstructed document: `output/sanitized.pdf`.
pub fn sanitized_pdf_path(project_dir: &Path) -> PathBuf {
    project_dir.join(OUTPUT_DIR).join("sanitized.pdf")
}

/// Location of the Markdown rendition: `output/sanitized.md`.
pub fn sanitized_markdown_path(project_dir: &Path) -> PathBuf {
    project_dir.join(OUTPUT_DIR).join("sanitized.md")
}

/// Location of the audit report: `audit/report.json`.
pub fn audit_report_path(project_dir: &Path) -> PathBuf {
    project_dir.join(AUDIT_DIR).join("report.json")
}

/// Location of the project dictionary: `rules/dictionary.json`.
pub fn dictionary_path(project_dir: &Path) -> PathBuf {
    project_dir.join(RULES_DIR).join("dictionary.json")
}

/// Location of the entity register: `entities/entities.json`.
pub fn entities_path(project_dir: &Path) -> PathBuf {
    project_dir.join(ENTITIES_DIR).join("entities.json")
}

fn page_file_name(page_index: u16, extension: &str) -> String {
    format!("page-{:03}.{extension}", u32::from(page_index) + 1)
}

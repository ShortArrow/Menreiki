use std::fs;
use std::path::Path;

use menreiki_core::SourceDocument;
use menreiki_render::{DocumentRasterizer, RasterError};

use crate::layout::{MANIFEST_FILE_NAME, SOURCE_DIR};
use crate::manifest::{load_manifest, ProjectManifest};

#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    #[error("input file could not be read: {0}")]
    Input(std::io::Error),
    #[error("input path has no file name")]
    MissingFileName,
    #[error("input cannot be read as a document: {0}")]
    Unreadable(RasterError),
    #[error("project directory already exists: {0}")]
    ProjectDirExists(std::path::PathBuf),
    #[error("project could not be written: {0}")]
    Project(std::io::Error),
}

/// Whether analyze reads a source of this file name with the image reader
/// (`.png`, `.jpg`, `.jpeg`); every other name goes to the PDF reader.
pub fn reads_as_image(file_name: &str) -> bool {
    let name = file_name.to_lowercase();
    name.ends_with(".png") || name.ends_with(".jpg") || name.ends_with(".jpeg")
}

/// Creates a new project directory from an input document.
///
/// Copies the original into `source/` under its own file name and writes
/// `project.mnrk`. Refuses to touch a `project_dir` that already exists so
/// an existing project can never be silently overwritten. `rasterizer` is
/// the reader analyze will use for this file name (see [`reads_as_image`]);
/// an input it cannot open is refused before anything is written.
pub fn import(
    input: &Path,
    project_dir: &Path,
    rasterizer: &dyn DocumentRasterizer,
) -> Result<ProjectManifest, ImportError> {
    let bytes = fs::read(input).map_err(ImportError::Input)?;
    let file_name = input
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or(ImportError::MissingFileName)?;

    if project_dir.exists() {
        return Err(ImportError::ProjectDirExists(project_dir.to_path_buf()));
    }
    rasterizer
        .page_count(&bytes)
        .map_err(ImportError::Unreadable)?;

    let manifest = ProjectManifest::new(SourceDocument::from_bytes(file_name, &bytes));

    let source_dir = project_dir.join(SOURCE_DIR);
    fs::create_dir_all(&source_dir).map_err(ImportError::Project)?;
    fs::write(source_dir.join(file_name), &bytes).map_err(ImportError::Project)?;

    let manifest_json =
        serde_json::to_string_pretty(&manifest).expect("manifest is always serializable");
    fs::write(project_dir.join(MANIFEST_FILE_NAME), manifest_json).map_err(ImportError::Project)?;

    Ok(manifest)
}

/// What can be said about a project directory that blocked an import.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExistingProject {
    /// Whether the input has the same SHA-256 as the existing project's
    /// source; `None` when either side could not be read.
    pub same_source: Option<bool>,
    /// The source file name recorded in the existing project; `None` when
    /// the directory is not a readable Menreiki project.
    pub existing_file_name: Option<String>,
}

/// Compares `input` with the project already at `project_dir`, read-only.
///
/// Lets a caller offer to open the existing project only when it was made
/// from exactly the same bytes, so results of a different document are
/// never presented as belonging to this one. Never fails: anything that
/// cannot be read is reported as unknown.
pub fn inspect_existing_project(input: &Path, project_dir: &Path) -> ExistingProject {
    let Ok(manifest) = load_manifest(project_dir) else {
        return ExistingProject {
            same_source: None,
            existing_file_name: None,
        };
    };
    let existing = manifest.source();
    let same_source = fs::read(input)
        .ok()
        .map(|bytes| SourceDocument::from_bytes("", &bytes).sha256_hex() == existing.sha256_hex());
    ExistingProject {
        same_source,
        existing_file_name: Some(existing.file_name().to_string()),
    }
}

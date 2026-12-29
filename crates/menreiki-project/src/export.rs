use std::fs;
use std::path::{Path, PathBuf};

use menreiki_render::{build_image_pdf, PdfBuildError};

use crate::layout::{
    page_image_path, page_render_path, plan_path, sanitized_pdf_path, OUTPUT_DIR,
};

#[derive(Debug, thiserror::Error)]
pub enum ExportError {
    #[error("no page images found; run analyze (and apply) first")]
    NoPages,
    #[error("page image could not be read: {0}")]
    Read(std::io::Error),
    #[error(transparent)]
    Build(#[from] PdfBuildError),
    #[error("output could not be written: {0}")]
    Write(std::io::Error),
    #[error("only {rendered} of {pages} pages were transformed; run analyze and apply again")]
    IncompleteRenders { rendered: u16, pages: u16 },
}

/// The path of each page to export: transformed renders once apply has
/// started (its plan exists) or any render exists, originals otherwise. A
/// render set that stops short of the page set (an interrupted apply) is [`ExportError::IncompleteRenders`].
pub(crate) fn page_source(project_dir: &Path) -> Result<impl Fn(u16) -> PathBuf + '_, ExportError> {
    let count = |path: &dyn Fn(u16) -> PathBuf| {
        let mut n: u16 = 0;
        while path(n).exists() {
            n += 1;
        }
        n
    };
    let apply_started = plan_path(project_dir).exists();
    let use_renders = apply_started || page_render_path(project_dir, 0).exists();
    if use_renders {
        let rendered = count(&|i| page_render_path(project_dir, i));
        let pages = count(&|i| page_image_path(project_dir, i));
        if rendered < pages {
            return Err(ExportError::IncompleteRenders { rendered, pages });
        }
    }
    Ok(move |index: u16| {
        if use_renders {
            page_render_path(project_dir, index)
        } else {
            page_image_path(project_dir, index)
        }
    })
}

/// Rebuilds a PDF from the project's page images and returns its path.
///
/// Transformed pages under `renders/` are used once apply has started or a
/// render exists; otherwise the
/// untransformed `pages/` are exported; renders that cover fewer pages than
/// `pages/` are [`ExportError::IncompleteRenders`]. The PDF is built from pixels alone,
/// so nothing from the source document carries over.
///
/// `pages` selects which 0-based pages to include (in document order);
/// `None` exports every page. An empty or fully out-of-range selection is
/// [`ExportError::NoPages`], so the caller never writes an empty PDF.
pub fn export_pdf(
    project_dir: &Path,
    dpi: u32,
    pages: Option<&[u16]>,
) -> Result<PathBuf, ExportError> {
    let page_path = page_source(project_dir)?;

    let mut pngs = Vec::new();
    let mut page_index: u16 = 0;
    while page_path(page_index).exists() {
        if pages.map_or(true, |selected| selected.contains(&page_index)) {
            pngs.push(fs::read(page_path(page_index)).map_err(ExportError::Read)?);
        }
        page_index += 1;
    }
    if pngs.is_empty() {
        return Err(ExportError::NoPages);
    }

    let pdf = build_image_pdf(&pngs, dpi)?;
    fs::create_dir_all(project_dir.join(OUTPUT_DIR)).map_err(ExportError::Write)?;
    let output = sanitized_pdf_path(project_dir);
    fs::write(&output, pdf).map_err(ExportError::Write)?;
    Ok(output)
}

/// Copies the page images into `output/images/` as `page-0001.png`… and
/// returns that directory — the loose-image sibling of [`export_pdf`], with
/// the same source selection (transformed renders when present, originals
/// otherwise) and the same optional 0-based page selection. The directory is
/// rebuilt from scratch so a narrower re-export leaves no stale pages.
pub fn export_images(
    project_dir: &Path,
    pages: Option<&[u16]>,
) -> Result<PathBuf, ExportError> {
    let page_path = page_source(project_dir)?;

    let out_dir = project_dir.join(OUTPUT_DIR).join("images");
    if out_dir.exists() {
        fs::remove_dir_all(&out_dir).map_err(ExportError::Write)?;
    }
    fs::create_dir_all(&out_dir).map_err(ExportError::Write)?;

    let mut copied: u16 = 0;
    let mut page_index: u16 = 0;
    while page_path(page_index).exists() {
        if pages.map_or(true, |selected| selected.contains(&page_index)) {
            fs::copy(
                page_path(page_index),
                out_dir.join(format!("page-{:04}.png", page_index + 1)),
            )
            .map_err(ExportError::Write)?;
            copied += 1;
        }
        page_index += 1;
    }
    if copied == 0 {
        return Err(ExportError::NoPages);
    }
    Ok(out_dir)
}

use std::fs;
use std::io::BufReader;
use std::path::Path;

use menreiki_render::page_image_size;

use crate::layout::page_image_path;

/// Returns the width and height of each saved page image in page order, or None
/// for unreadable images.
pub fn page_image_sizes(project_dir: &Path) -> Vec<Option<(u32, u32)>> {
    (0..)
        .take_while(|page| page_image_path(project_dir, *page).exists())
        .map(|page| saved_image_size(project_dir, page))
        .collect()
}

pub(crate) fn saved_image_size(project_dir: &Path, page: u16) -> Option<(u32, u32)> {
    let png = fs::File::open(page_image_path(project_dir, page)).ok()?;
    page_image_size(BufReader::new(png)).ok()
}

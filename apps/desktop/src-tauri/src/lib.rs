//! Menreiki desktop backend: Tauri commands wrapping the workflow crates.
//!
//! Project commands work on a project directory created by `import`. Long
//! operations run on a blocking thread and report progress through the
//! `analyze-progress` event.

mod ocr_language;
mod settings;
mod ui_error;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use serde::Serialize;
use tauri::{Emitter, Manager};

use ocr_language::OcrLanguageStatus;
use ui_error::UiError;

/// Set to true by `cancel_analysis`; analysis and audit loops stop between
/// pages.
struct AnalysisCancel(Arc<AtomicBool>);

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ProjectInfo {
    project_dir: String,
    file_name: String,
    sha256: String,
    page_count: u16,
    analyzed: bool,
}

fn project_info(project_dir: &Path) -> Result<ProjectInfo, String> {
    let manifest =
        menreiki_project::load_manifest(project_dir).map_err(|error| error.to_string())?;
    let mut page_count: u16 = 0;
    while menreiki_project::page_image_path(project_dir, page_count).exists() {
        page_count += 1;
    }
    let analyzed = menreiki_project::page_findings_path(project_dir, 0).exists();
    Ok(ProjectInfo {
        project_dir: project_dir.display().to_string(),
        file_name: manifest.source().file_name().to_string(),
        sha256: manifest.source().sha256_hex().to_string(),
        page_count,
        analyzed,
    })
}

/// The pdfium build embedded at compile time, so the desktop app works as
/// a single portable file with no installation step.
static EMBEDDED_PDFIUM: &[u8] =
    include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../vendor/pdfium/pdfium.dll"));

/// The analyzed sample project baked into the binary by build.rs, as
/// `(relative_path, bytes)` pairs. Lets the app demonstrate the full review
/// workflow with no external document and no OCR language pack — see
/// `open_sample`.
mod sample {
    include!(concat!(env!("OUT_DIR"), "/sample_manifest.rs"));
}

/// The rasterizer matching the project's source document.
fn rasterizer_for(
    project_dir: &Path,
) -> Result<Box<dyn menreiki_render::DocumentRasterizer>, String> {
    let manifest =
        menreiki_project::load_manifest(project_dir).map_err(|error| error.to_string())?;
    rasterizer_for_name(manifest.source().file_name())
}

/// The rasterizer analyze uses for a source of this file name: single
/// images pass through as one-page documents, everything else goes through
/// pdfium. Import asks the same reader, so it accepts what analyze reads.
fn rasterizer_for_name(
    file_name: &str,
) -> Result<Box<dyn menreiki_render::DocumentRasterizer>, String> {
    if menreiki_project::reads_as_image(file_name) {
        Ok(Box::new(menreiki_render::ImageRasterizer))
    } else {
        let library_dir = menreiki_adapter_pdfium::library_dir(Some(EMBEDDED_PDFIUM))
            .map_err(|error| error.to_string())?;
        Ok(Box::new(
            menreiki_adapter_pdfium::PdfiumRasterizer::new(&library_dir)
                .map_err(|error| error.to_string())?,
        ))
    }
}

type SelectedOcrEngine = (
    menreiki_adapter_windows_ocr::WindowsOcrEngine,
    OcrLanguageStatus,
);

/// The requested OCR language, or the profile languages when that language
/// pack is not installed, together with which language was actually used.
fn ocr_engine(language: &str) -> Result<SelectedOcrEngine, String> {
    ocr_language::select_engine(
        language,
        |tag| {
            if force_ocr_fallback() {
                return Err("forced by MENREIKI_TEST_FORCE_OCR_FALLBACK".to_string());
            }
            menreiki_adapter_windows_ocr::WindowsOcrEngine::from_language(tag)
                .map_err(|error| error.to_string())
        },
        menreiki_adapter_windows_ocr::WindowsOcrEngine::from_user_profile_languages,
        |engine| engine.recognizer_language_tag().ok(),
    )
}

/// Debug builds only: `MENREIKI_TEST_FORCE_OCR_FALLBACK=1` makes the
/// requested-language engine fail, so the fallback warning can be
/// exercised end to end on a machine that has the language pack.
#[cfg(debug_assertions)]
fn force_ocr_fallback() -> bool {
    std::env::var("MENREIKI_TEST_FORCE_OCR_FALLBACK").as_deref() == Ok("1")
}

#[cfg(not(debug_assertions))]
fn force_ocr_fallback() -> bool {
    false
}

fn default_font_path() -> PathBuf {
    PathBuf::from(r"C:\Windows\Fonts\msgothic.ttc")
}

/// Registers the `.mnrk` file association for the current user (no
/// administrator rights needed) — the portable single-file distribution
/// has no installer to do it.
#[tauri::command]
fn register_file_association() -> Result<(), String> {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;

    let exe = std::env::current_exe()
        .map_err(|error| error.to_string())?
        .display()
        .to_string();
    let classes = RegKey::predef(HKEY_CURRENT_USER)
        .create_subkey("Software\\Classes")
        .map_err(|error| error.to_string())?
        .0;

    let extension = classes
        .create_subkey(".mnrk")
        .map_err(|error| error.to_string())?
        .0;
    extension
        .set_value("", &"Menreiki.Project")
        .map_err(|error| error.to_string())?;

    let prog_id = classes
        .create_subkey("Menreiki.Project")
        .map_err(|error| error.to_string())?
        .0;
    prog_id
        .set_value("", &"Menreiki Project")
        .map_err(|error| error.to_string())?;
    prog_id
        .create_subkey("DefaultIcon")
        .map_err(|error| error.to_string())?
        .0
        .set_value("", &format!("\"{exe}\",0"))
        .map_err(|error| error.to_string())?;
    prog_id
        .create_subkey("shell\\open\\command")
        .map_err(|error| error.to_string())?
        .0
        .set_value("", &format!("\"{exe}\" \"%1\""))
        .map_err(|error| error.to_string())?;
    Ok(())
}

#[tauri::command]
fn get_config() -> settings::Config {
    settings::load_config()
}

/// The ids of the detector groups available to choose from, for a settings UI.
#[tauri::command]
fn list_detectors() -> Vec<String> {
    menreiki_lang_ja::preset()
        .ids()
        .iter()
        .map(|id| id.to_string())
        .collect()
}

#[tauri::command]
fn get_project_settings(project: String) -> Result<menreiki_project::ProjectSettings, String> {
    menreiki_project::load_project_settings(Path::new(&project)).map_err(|error| error.to_string())
}

#[tauri::command]
fn set_project_settings(
    project: String,
    settings: menreiki_project::ProjectSettings,
) -> Result<(), String> {
    menreiki_project::save_project_settings(Path::new(&project), &settings)
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn set_config(config: settings::Config) -> Result<(), String> {
    settings::save_config(&config)
}

/// The project directory passed on the command line, if any — lets the app
/// (and automated smoke tests) open straight into review.
#[tauri::command]
fn initial_project() -> Option<ProjectInfo> {
    let arg = std::env::args().nth(1)?;
    project_info(&menreiki_project::resolve_project_dir(Path::new(&arg))).ok()
}

/// Why an import failed, typed so the UI can explain the common
/// "project folder already exists" case in its own language and offer to
/// open that project when it was made from the same bytes.
#[derive(Debug, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
enum ImportFailure {
    ProjectExists {
        path: String,
        same_source: Option<bool>,
        existing_file_name: Option<String>,
    },
    Other {
        message: String,
    },
}

/// Maps an import error to what the UI receives; `inspect` is only called
/// for an existing project folder, with that folder.
fn import_failure(
    error: menreiki_project::ImportError,
    inspect: impl FnOnce(&Path) -> menreiki_project::ExistingProject,
) -> ImportFailure {
    match error {
        menreiki_project::ImportError::ProjectDirExists(dir) => {
            let existing = inspect(&dir);
            ImportFailure::ProjectExists {
                path: dir.display().to_string(),
                same_source: existing.same_source,
                existing_file_name: existing.existing_file_name,
            }
        }
        other => ImportFailure::Other {
            message: other.to_string(),
        },
    }
}

#[tauri::command]
fn import_document(input: String, project: Option<String>) -> Result<ProjectInfo, ImportFailure> {
    let input = PathBuf::from(input);
    let project_dir = project
        .map(PathBuf::from)
        .unwrap_or_else(|| input.with_extension("menreiki"));
    let file_name = input
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    let rasterizer =
        rasterizer_for_name(file_name).map_err(|message| ImportFailure::Other { message })?;
    menreiki_project::import(&input, &project_dir, rasterizer.as_ref()).map_err(|error| {
        import_failure(error, |dir| {
            menreiki_project::inspect_existing_project(&input, dir)
        })
    })?;
    project_info(&project_dir).map_err(|message| ImportFailure::Other { message })
}

#[tauri::command]
fn open_project(project: String) -> Result<ProjectInfo, String> {
    project_info(&menreiki_project::resolve_project_dir(Path::new(&project)))
}

/// Error returned by `reveal_project` on platforms without a supported file
/// manager; the frontend maps it to a translated message.
#[cfg_attr(windows, allow(dead_code))]
const REVEAL_UNSUPPORTED: &str = "reveal-unsupported";

/// Opens the OS file manager on the project's parent folder with the
/// project folder itself selected, so the user can move or delete it.
///
/// Only paths that load as a Menreiki project are accepted, so this cannot
/// be used to open arbitrary locations. Display-only: it changes no data.
#[tauri::command]
fn reveal_project(project: String) -> Result<(), String> {
    let dir = menreiki_project::resolve_project_dir(Path::new(&project));
    // A bare `x.mnrk` resolves to an empty parent; that means the cwd.
    let dir = if dir.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        dir
    };
    menreiki_project::load_manifest(&dir).map_err(|error| error.to_string())?;
    // `canonicalize` would yield a `\\?\` verbatim path that explorer's
    // `/select,` does not understand; `absolute` keeps a plain path.
    let dir = std::path::absolute(&dir).map_err(|error| error.to_string())?;
    reveal_in_file_manager(&dir)
}

#[cfg(windows)]
fn reveal_in_file_manager(dir: &Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;

    // `raw_arg`, not `arg`: the automatic quoting of `arg` breaks the
    // `/select,"<path>"` form. The exit code is not checked because
    // explorer reports non-zero even on success.
    std::process::Command::new("explorer.exe")
        .raw_arg(format!("/select,\"{}\"", dir.display()))
        .spawn()
        .map(drop)
        .map_err(|error| error.to_string())
}

#[cfg(not(windows))]
fn reveal_in_file_manager(_dir: &Path) -> Result<(), String> {
    Err(REVEAL_UNSUPPORTED.to_string())
}

/// Materializes the embedded sample project into a writable location and
/// opens it. Written fresh on every call so the sample always starts from a
/// known, clean state — the app is fully explorable with no file to import
/// and no OCR language pack installed, which is also what makes it testable
/// for store certification.
#[tauri::command]
fn open_sample() -> Result<ProjectInfo, String> {
    let dir = settings::config_dir()
        .ok_or("home directory not found")?
        .join("sample.menreiki");
    if dir.exists() {
        std::fs::remove_dir_all(&dir).map_err(|error| error.to_string())?;
    }
    for (rel, bytes) in sample::SAMPLE_FILES {
        let path = dir.join(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        std::fs::write(&path, bytes).map_err(|error| error.to_string())?;
    }
    project_info(&dir)
}

/// Which parts of the analysis pipeline a run executes.
#[derive(Debug, Clone, Copy, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
enum AnalysisScope {
    All,
    Resume,
    RenderOnly,
    OcrOnly,
    DetectOnly,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct AnalyzeOutcome {
    cancelled: bool,
    project: ProjectInfo,
    /// The OCR language status when this run created an OCR engine (it
    /// reached the OCR stage); `None` for runs that never did.
    ocr: Option<OcrLanguageStatus>,
}

/// The audit result; a cancelled audit carries no report (and no verdict).
/// `report` keeps the report's own snake_case field names. The OCR status
/// rides beside the core report (left unchanged) so the UI can qualify a
/// pass read by a fallback engine.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct AuditOutcome {
    cancelled: bool,
    report: Option<menreiki_audit::AuditReport>,
    ocr: OcrLanguageStatus,
}

/// Builds the project's detection rules from its selected detectors and
/// dictionary — shared by the full pass and the per-page streaming pass.
fn build_detection_rules(
    project_dir: &Path,
) -> Result<Vec<menreiki_detect::RegexRule>, String> {
    let selection = menreiki_project::load_project_settings(project_dir)
        .map_err(|error| error.to_string())?
        .detectors;
    let set = menreiki_lang_ja::preset();
    let set = match &selection {
        Some(ids) => set.only(ids),
        None => set,
    };
    let mut rules = set.into_rules();
    let dictionary =
        menreiki_project::load_dictionary(project_dir).map_err(|error| error.to_string())?;
    rules.extend(menreiki_project::dictionary_rules(&dictionary));
    for pack in installed_packs() {
        rules.extend(pack.detection_rules());
    }
    Ok(rules)
}

/// App-wide detector pack storage (ADR-016): validated packs live under the
/// config directory and participate in every project's detection,
/// attributed as `pack:<name>`.
fn packs_dir() -> Result<std::path::PathBuf, String> {
    Ok(settings::config_dir()
        .ok_or("home directory not found")?
        .join("packs"))
}

/// Every parseable pack on disk. Files that fail to parse are skipped (the
/// import command validates, so this only happens to hand-edited files).
fn installed_packs() -> Vec<menreiki_lang_ja::pack::DetectorPack> {
    let Ok(dir) = packs_dir() else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut packs: Vec<menreiki_lang_ja::pack::DetectorPack> = entries
        .flatten()
        .filter(|entry| {
            entry
                .path()
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
        })
        .filter_map(|entry| std::fs::read_to_string(entry.path()).ok())
        .filter_map(|json| menreiki_lang_ja::pack::parse_pack(&json).ok())
        .collect();
    packs.sort_by(|a, b| a.name.cmp(&b.name));
    packs.dedup_by(|a, b| a.name == b.name);
    packs
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct PackInfo {
    name: String,
    display_name: String,
    version: String,
    publisher: String,
    description: String,
    rule_count: usize,
    word_count: usize,
}

impl From<&menreiki_lang_ja::pack::DetectorPack> for PackInfo {
    fn from(pack: &menreiki_lang_ja::pack::DetectorPack) -> Self {
        Self {
            name: pack.name.clone(),
            display_name: pack.display_name.clone(),
            version: pack.version.clone(),
            publisher: pack.publisher.clone(),
            description: pack.description.clone(),
            rule_count: pack.rules.len(),
            word_count: pack.words.len(),
        }
    }
}

#[tauri::command]
fn list_detector_packs() -> Result<Vec<PackInfo>, String> {
    Ok(installed_packs().iter().map(PackInfo::from).collect())
}

/// Validates a pack file and installs it app-wide; the stored copy is the
/// re-serialized, validated form under a canonical file name.
#[tauri::command]
fn import_detector_pack(path: String) -> Result<PackInfo, String> {
    let json = std::fs::read_to_string(&path).map_err(|error| error.to_string())?;
    let pack = menreiki_lang_ja::pack::parse_pack(&json).map_err(|error| error.to_string())?;
    let dir = packs_dir()?;
    std::fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
    let stored = serde_json::to_string_pretty(&pack).expect("pack is always serializable");
    std::fs::write(dir.join(format!("{}.mnrkpack.json", pack.name)), stored)
        .map_err(|error| error.to_string())?;
    Ok(PackInfo::from(&pack))
}

#[tauri::command]
fn remove_detector_pack(name: String) -> Result<(), String> {
    if name.is_empty()
        || !name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
    {
        return Err("invalid pack name".to_string());
    }
    let path = packs_dir()?.join(format!("{name}.mnrkpack.json"));
    if path.exists() {
        std::fs::remove_file(&path).map_err(|error| error.to_string())?;
    }
    Ok(())
}

fn run_detection(project_dir: &Path) -> Result<(), String> {
    let rules = build_detection_rules(project_dir)?;
    menreiki_project::detect_pages(project_dir, &rules)
        .map(|_| ())
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn cancel_analysis(state: tauri::State<'_, AnalysisCancel>) {
    state.0.store(true, Ordering::Relaxed);
}

#[tauri::command]
async fn analyze_project(
    app: tauri::AppHandle,
    state: tauri::State<'_, AnalysisCancel>,
    project: String,
    dpi: u32,
    ocr_language: String,
    scope: AnalysisScope,
    pages: Option<Vec<u16>>,
) -> Result<AnalyzeOutcome, String> {
    let cancel = state.0.clone();
    cancel.store(false, Ordering::Relaxed);

    tauri::async_runtime::spawn_blocking(move || {
        let project_dir = PathBuf::from(&project);
        let pages = pages.filter(|list| !list.is_empty());
        let page_scope = pages.as_deref();
        let emit = |stage: &str, page: Option<u16>, total: Option<u16>| {
            let _ = app.emit(
                "analyze-progress",
                serde_json::json!({ "stage": stage, "page": page, "total": total }),
            );
        };
        let outcome =
            |cancelled: bool, ocr: Option<OcrLanguageStatus>| -> Result<AnalyzeOutcome, String> {
                Ok(AnalyzeOutcome {
                    cancelled,
                    project: project_info(&project_dir)?,
                    ocr,
                })
            };
        let mut ocr_status: Option<OcrLanguageStatus> = None;
        let resume = matches!(scope, AnalysisScope::Resume);
        let render = matches!(
            scope,
            AnalysisScope::All | AnalysisScope::Resume | AnalysisScope::RenderOnly
        );
        let ocr = matches!(
            scope,
            AnalysisScope::All | AnalysisScope::Resume | AnalysisScope::OcrOnly
        );

        // A full run starts clean; a page-scoped run keeps the other pages.
        if matches!(scope, AnalysisScope::All) && page_scope.is_none() {
            menreiki_project::clear_analysis(&project_dir).map_err(|error| error.to_string())?;
        }

        if render {
            emit("render", None, None);
            let rasterizer = rasterizer_for(&project_dir)?;
            let result = menreiki_project::analyze(
                &project_dir,
                rasterizer.as_ref(),
                dpi,
                resume,
                page_scope,
                &mut |page_index, total| {
                    emit("render", Some(page_index + 1), Some(total));
                    !cancel.load(Ordering::Relaxed)
                },
            );
            match result {
                Ok(_) => {}
                Err(menreiki_project::AnalyzeError::Cancelled) => return outcome(true, None),
                Err(error) => return Err(error.to_string()),
            }
        }

        if ocr {
            emit("ocr", None, None);
            let (engine, status) = ocr_engine(&ocr_language)?;
            ocr_status = Some(status);
            // Detect each page as its OCR lands, so candidates appear in the
            // UI mid-run; the full pass below adds cross-page layout findings.
            let stream_rules = build_detection_rules(&project_dir)?;
            let result = menreiki_project::ocr_pages(
                &project_dir,
                &engine,
                resume,
                page_scope,
                &mut |page_index, total| {
                    emit("ocr", Some(page_index + 1), Some(total));
                    if menreiki_project::detect_single_page(
                        &project_dir,
                        page_index,
                        &stream_rules,
                    )
                    .is_ok()
                    {
                        let _ = app.emit("page-detected", serde_json::json!({ "page": page_index }));
                    }
                    !cancel.load(Ordering::Relaxed)
                },
            );
            match result {
                Ok(_) => {}
                Err(menreiki_project::OcrPagesError::Cancelled) => {
                    return outcome(true, ocr_status)
                }
                Err(error) => return Err(error.to_string()),
            }
        }

        emit("detect", None, None);
        run_detection(&project_dir)?;

        emit("done", None, None);
        outcome(false, ocr_status)
    })
    .await
    .map_err(|error| error.to_string())?
}

/// Asks the configured local model for extra candidates on every page.
/// Requires `[inference]` in the user config; the endpoint is restricted
/// to this machine by the inference client itself.
#[tauri::command]
async fn llm_detect_project(
    app: tauri::AppHandle,
    state: tauri::State<'_, AnalysisCancel>,
    project: String,
    use_image: bool,
) -> Result<u16, UiError> {
    let cancel = state.0.clone();
    cancel.store(false, Ordering::Relaxed);
    tauri::async_runtime::spawn_blocking(move || {
        let config = settings::load_config();
        let client = menreiki_inference::InferenceClient::new(
            &config.inference.base_url,
            &config.inference.model,
        )
        .map_err(|error| UiError::inference(&error))?;
        let project_dir = PathBuf::from(&project);
        let stage = if use_image { "vlm" } else { "llm" };
        let mut progress = |page_index: u16, total: u16| {
            let _ = app.emit(
                "analyze-progress",
                serde_json::json!({
                    "stage": stage,
                    "page": page_index + 1,
                    "total": total,
                }),
            );
            !cancel.load(Ordering::Relaxed)
        };
        let result = if use_image {
            menreiki_project::vlm_detect_pages(&project_dir, &client, &mut progress)
        } else {
            menreiki_project::llm_detect_pages(&project_dir, &client, &mut progress)
        };
        match result {
            Ok(pages) => Ok(pages),
            Err(menreiki_project::LlmDetectError::Cancelled) => Ok(0),
            Err(error) => Err(UiError::llm_detect(&error)),
        }
    })
    .await
    .map_err(|error| error.to_string())?
}

/// Lists the models the local endpoint offers, so the settings UI can present
/// them as a dropdown instead of asking the user to type a name. `base_url`
/// is whatever the user has entered (still restricted to this machine).
#[tauri::command]
async fn list_models(base_url: String) -> Result<Vec<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        menreiki_inference::list_models(&base_url).map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| error.to_string())?
}

/// Asks the configured local model for replacement suggestions (alias or
/// generalization) for one expression. Advisory only — the reviewer picks.
#[tauri::command]
async fn suggest_replacements(
    text: String,
    category: String,
    context: String,
) -> Result<Vec<String>, UiError> {
    tauri::async_runtime::spawn_blocking(move || {
        let config = settings::load_config();
        let client = menreiki_inference::InferenceClient::new(
            &config.inference.base_url,
            &config.inference.model,
        )
        .map_err(|error| UiError::inference(&error))?;
        menreiki_inference::suggest_replacements(&client, &text, &category, &context)
            .map_err(|error| UiError::inference(&error))
    })
    .await
    .map_err(|error| error.to_string())?
}

/// Asks the local model to propose sensitive terms worth detecting in this
/// document — advisory targets the reviewer can search for and turn into
/// rules, distinct from writing findings directly. Returns unique candidate
/// strings from a bounded sample of the document's OCR text.
#[tauri::command]
async fn suggest_targets(project: String) -> Result<Vec<String>, UiError> {
    tauri::async_runtime::spawn_blocking(move || {
        let config = settings::load_config();
        let client = menreiki_inference::InferenceClient::new(
            &config.inference.base_url,
            &config.inference.model,
        )
        .map_err(|error| UiError::inference(&error))?;
        let pages = menreiki_project::load_ocr_pages(Path::new(&project))
            .map_err(|error| error.to_string())?;
        let mut sample = String::new();
        for page in &pages {
            sample.push_str(&page.text());
            sample.push('\n');
            if sample.len() > 6000 {
                break;
            }
        }
        let mut seen = std::collections::HashSet::new();
        let targets = menreiki_inference::detect_candidates(&client, &sample)
            .map_err(|error| UiError::inference(&error))?
            .into_iter()
            .map(|candidate| candidate.text)
            .filter(|text| !text.trim().is_empty() && seen.insert(text.clone()))
            .collect();
        Ok(targets)
    })
    .await
    .map_err(|error| error.to_string())?
}

/// One applied edit from the persisted plan, for the before/after gallery.
#[derive(serde::Serialize)]
struct AppliedEdit {
    /// 0-based page index.
    page: u16,
    rect: menreiki_core::Rect,
    /// "erase" | "mask" | "replace".
    action: String,
    text: Option<String>,
}

/// The edits the last 適用 actually performed, read back from
/// `decisions/plan.json` — the source for a before/after crop list.
#[tauri::command]
fn list_applied_edits(project: String) -> Result<Vec<AppliedEdit>, String> {
    #[derive(serde::Deserialize)]
    struct PlanPage {
        page: u32,
        edits: Vec<menreiki_core::PageEdit>,
    }
    let path = menreiki_project::plan_path(Path::new(&project));
    if !path.exists() {
        return Ok(Vec::new());
    }
    let pages: Vec<PlanPage> =
        serde_json::from_str(&std::fs::read_to_string(&path).map_err(|error| error.to_string())?)
            .map_err(|error| error.to_string())?;
    let mut out = Vec::new();
    for page in pages {
        for edit in page.edits {
            let (action, text) = match edit.style {
                menreiki_core::EditStyle::Erase => ("erase", None),
                menreiki_core::EditStyle::Mask => ("mask", None),
                menreiki_core::EditStyle::ReplaceText { text, .. } => ("replace", Some(text)),
            };
            out.push(AppliedEdit {
                page: page.page.saturating_sub(1) as u16,
                rect: edit.rect,
                action: action.to_string(),
                text,
            });
        }
    }
    Ok(out)
}

#[tauri::command]
fn list_findings(project: String) -> Result<Vec<menreiki_project::PageFindings>, String> {
    menreiki_project::load_findings(Path::new(&project)).map_err(|error| error.to_string())
}

#[tauri::command]
fn load_review_decisions(
    project: String,
) -> Result<menreiki_project::ReviewDecisions, String> {
    menreiki_project::load_decisions(Path::new(&project)).map_err(|error| error.to_string())
}

#[tauri::command]
fn save_review_decisions(
    project: String,
    decisions: menreiki_project::ReviewDecisions,
) -> Result<(), String> {
    menreiki_project::save_decisions(Path::new(&project), &decisions)
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn list_entities(project: String) -> Result<Vec<menreiki_entity::Entity>, String> {
    menreiki_project::load_entities(Path::new(&project)).map_err(|error| error.to_string())
}

#[tauri::command]
fn save_entities(
    project: String,
    entities: Vec<menreiki_entity::Entity>,
) -> Result<(), String> {
    menreiki_project::save_entities(Path::new(&project), &entities)
        .map_err(|error| error.to_string())
}

/// Spellings among the detected findings that plausibly belong to the
/// entity but are not registered as variants yet.
#[tauri::command]
fn suggest_entity_variants(
    project: String,
    entity: menreiki_entity::Entity,
) -> Result<Vec<String>, String> {
    let findings =
        menreiki_project::load_findings(Path::new(&project)).map_err(|error| error.to_string())?;
    let mut texts: Vec<String> = findings
        .into_iter()
        .flat_map(|page| page.findings)
        .map(|finding| finding.text)
        .collect();
    texts.sort();
    texts.dedup();
    Ok(menreiki_entity::suggest_variants(
        &entity,
        texts.iter().map(String::as_str),
    ))
}

/// Document-wide occurrence count for each text, using the same
/// OCR-tolerant matching as search.
#[tauri::command]
fn count_matches(project: String, texts: Vec<String>) -> Result<Vec<u32>, String> {
    let project_dir = Path::new(&project);
    let mut counts = Vec::new();
    for text in &texts {
        let pages = menreiki_project::search_text(project_dir, text)
            .map_err(|error| error.to_string())?;
        counts.push(
            pages
                .iter()
                .map(|page| page.findings.len() as u32)
                .sum::<u32>(),
        );
    }
    Ok(counts)
}

#[tauri::command]
fn list_dictionary(
    project: String,
) -> Result<Vec<menreiki_project::DictionaryEntry>, String> {
    menreiki_project::load_dictionary(Path::new(&project)).map_err(|error| error.to_string())
}

#[tauri::command]
fn add_dictionary_entry(
    project: String,
    category: String,
    text: String,
) -> Result<Vec<menreiki_project::DictionaryEntry>, String> {
    menreiki_project::add_dictionary_entry(
        Path::new(&project),
        menreiki_project::DictionaryEntry { category, text },
    )
    .map_err(|error| error.to_string())
}

#[tauri::command]
fn remove_dictionary_entry(
    project: String,
    text: String,
) -> Result<Vec<menreiki_project::DictionaryEntry>, String> {
    menreiki_project::remove_dictionary_entry(Path::new(&project), &text)
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn search_project(
    project: String,
    text: String,
) -> Result<Vec<menreiki_project::PageFindings>, String> {
    menreiki_project::search_text(Path::new(&project), &text).map_err(|error| error.to_string())
}

/// Text the OCR recognized inside a page rectangle, in reading order — the
/// seed for "detect this" when the reviewer boxes a spot on the page instead
/// of typing the string.
/// `drawn_on` is the width and height of the image `rect` is measured on, which
/// may differ from the OCR result.
#[tauri::command]
fn text_in_region(
    project: String,
    page: u16,
    rect: menreiki_core::Rect,
    drawn_on: (u32, u32),
) -> Result<String, String> {
    let pages =
        menreiki_project::load_ocr_pages(Path::new(&project)).map_err(|error| error.to_string())?;
    let ocr = pages
        .get(page as usize)
        .ok_or_else(|| "ページが範囲外です".to_string())?;
    let rect = rect.scaled(drawn_on, (ocr.width, ocr.height));
    // Letter-spaced text reaches OCR as one line per character in jittered-top
    // order, so neither the stored order nor a naive coordinate sort reads
    // correctly; cluster into rows and read each row left to right instead.
    let hits: Vec<menreiki_core::Span> = ocr
        .lines
        .iter()
        .flat_map(|line| &line.words)
        .filter(|word| rects_overlap(&word.rect, &rect))
        .cloned()
        .collect();
    Ok(menreiki_core::reading_order_text(ocr, &hits))
}

fn rects_overlap(a: &menreiki_core::Rect, b: &menreiki_core::Rect) -> bool {
    a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height
}

/// The source image of a 0-based page, decoded.
fn load_page_image(project_dir: &Path, page: u16) -> Result<image::DynamicImage, String> {
    let png = std::fs::read(menreiki_project::page_image_path(project_dir, page))
        .map_err(|error| error.to_string())?;
    image::load_from_memory(&png).map_err(|error| error.to_string())
}

/// `image` encoded as PNG bytes.
fn encode_png(image: &image::DynamicImage) -> Result<Vec<u8>, String> {
    let mut buffer = Vec::new();
    image
        .write_to(&mut std::io::Cursor::new(&mut buffer), image::ImageFormat::Png)
        .map_err(|error| error.to_string())?;
    Ok(buffer)
}

/// Re-runs OCR on just the boxed page region (padded and upscaled), which
/// reads far more accurately than fishing words out of the whole-page result:
/// the engine sees only the target text, and small glyphs gain resolution.
#[tauri::command]
async fn read_region(
    project: String,
    page: u16,
    rect: menreiki_core::Rect,
    ocr_language: String,
) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        use menreiki_ocr::OcrEngine;

        let image = load_page_image(Path::new(&project), page)?;
        let (iw, ih) = (image.width() as f32, image.height() as f32);
        // Pad a few pixels so glyph edges at the box border survive.
        let pad = 4.0;
        let x = (rect.x - pad).max(0.0);
        let y = (rect.y - pad).max(0.0);
        let w = (rect.width + pad * 2.0).min(iw - x).max(1.0);
        let h = (rect.height + pad * 2.0).min(ih - y).max(1.0);
        let crop = image.crop_imm(x as u32, y as u32, w as u32, h as u32);
        // Upscale small crops: OCR accuracy improves with glyph resolution.
        let scale = (200.0 / h).clamp(1.0, 4.0);
        let crop = if scale > 1.0 {
            crop.resize(
                (w * scale) as u32,
                (h * scale) as u32,
                image::imageops::FilterType::Lanczos3,
            )
        } else {
            crop
        };
        let buffer = encode_png(&crop)?;

        let (engine, _) = ocr_engine(&ocr_language)?;
        let recognized = engine.recognize(&buffer).map_err(|error| error.to_string())?;
        let words: Vec<menreiki_core::Span> = recognized
            .lines
            .iter()
            .flat_map(|line| line.words.iter().cloned())
            .collect();
        Ok(menreiki_core::reading_order_text(&recognized, &words))
    })
    .await
    .map_err(|error| error.to_string())?
}

/// Adds a reviewer-asserted candidate at the exact box they drew — the
/// coordinates are ground truth, so the finding is pinned there even when
/// page OCR misread the text and a literal search would miss it. Duplicate
/// handling lives in [`menreiki_project::add_manual_finding`].
#[tauri::command]
fn add_manual_finding(
    project: String,
    page: u16,
    rect: menreiki_core::Rect,
    drawn_on: (u32, u32),
    category: String,
    text: String,
) -> Result<(), String> {
    menreiki_project::add_manual_finding(Path::new(&project), page, rect, drawn_on, &category, &text)
        .map_err(|error| error.to_string())
}

/// Removes a reviewer-asserted candidate again — the counterpart to
/// [`add_manual_finding`], used when the boxed text is re-assigned to an
/// existing candidate group and the misread stand-in must not linger.
#[tauri::command]
fn remove_manual_finding(
    project: String,
    page: u16,
    category: String,
    text: String,
) -> Result<(), String> {
    let path = menreiki_project::page_findings_path(Path::new(&project), page);
    if !path.exists() {
        return Ok(());
    }
    let mut findings: Vec<menreiki_core::Finding> =
        serde_json::from_str(&std::fs::read_to_string(&path).map_err(|error| error.to_string())?)
            .map_err(|error| error.to_string())?;
    findings.retain(|finding| {
        !(finding.detector == "manual" && finding.category == category && finding.text == text)
    });
    let json = serde_json::to_string_pretty(&findings).expect("findings are always serializable");
    std::fs::write(&path, json).map_err(|error| error.to_string())
}

/// Reads a page rectangle with the vision model — the "detect this" path for a
/// figure, logo, or rotated label OCR could not read. The position is the box
/// the reviewer drew, so unlike whole-page VLM detection the result is located.
#[tauri::command]
async fn vlm_in_region(
    project: String,
    page: u16,
    rect: menreiki_core::Rect,
) -> Result<Vec<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let config = settings::load_config();
        let client = menreiki_inference::InferenceClient::new(
            &config.inference.base_url,
            &config.inference.model,
        )
        .map_err(|error| error.to_string())?;
        let image = load_page_image(Path::new(&project), page)?;
        let (iw, ih) = (image.width(), image.height());
        let x = rect.x.max(0.0) as u32;
        let y = rect.y.max(0.0) as u32;
        if x >= iw || y >= ih {
            return Err("領域がページ外です".to_string());
        }
        let crop = image.crop_imm(
            x,
            y,
            (rect.width.max(1.0) as u32).min(iw - x),
            (rect.height.max(1.0) as u32).min(ih - y),
        );
        let buffer = encode_png(&crop)?;
        Ok(
            menreiki_inference::detect_candidates_in_image(&client, &buffer)
                .map_err(|error| error.to_string())?
                .into_iter()
                .map(|candidate| candidate.text)
                .filter(|text| !text.trim().is_empty())
                .collect(),
        )
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
fn page_image_sizes(project: String) -> Vec<Option<(u32, u32)>> {
    menreiki_project::page_image_sizes(Path::new(&project))
}

/// Absolute path of a page image; `rendered` selects the transformed image
/// under `renders/` instead of the original under `pages/`.
#[tauri::command]
fn page_image(project: String, page_index: u16, rendered: bool) -> Result<String, String> {
    let project_dir = Path::new(&project);
    let path = if rendered {
        menreiki_project::page_render_path(project_dir, page_index)
    } else {
        menreiki_project::page_image_path(project_dir, page_index)
    };
    if !path.exists() {
        return Err(format!("page image not found: {}", path.display()));
    }
    Ok(path.display().to_string())
}

#[tauri::command]
async fn apply_policy(
    project: String,
    policy: serde_json::Value,
) -> Result<menreiki_project::ApplySummary, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let policy: menreiki_policy::Policy =
            serde_json::from_value(policy).map_err(|error| error.to_string())?;
        menreiki_project::apply(Path::new(&project), &policy, &default_font_path())
            .map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| error.to_string())?
}

/// Exports the (transformed) page images as loose PNGs under
/// `output/images/`; `pages` (0-based) selects which pages, None = all.
#[tauri::command]
async fn export_images(
    project: String,
    pages: Option<Vec<u16>>,
) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let pages = pages.filter(|list| !list.is_empty());
        menreiki_project::export_images(Path::new(&project), pages.as_deref())
            .map(|path| path.display().to_string())
            .map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| error.to_string())?
}

/// Rebuilds the PDF. `pages` (0-based) selects which pages to include; an
/// empty/None selection exports every page.
#[tauri::command]
async fn export_project(
    project: String,
    dpi: u32,
    pages: Option<Vec<u16>>,
) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let pages = pages.filter(|list| !list.is_empty());
        menreiki_project::export_pdf(Path::new(&project), dpi, pages.as_deref())
            .map(|path| path.display().to_string())
            .map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
async fn export_markdown(
    app: tauri::AppHandle,
    project: String,
    ocr_language: String,
) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let (engine, _) = ocr_engine(&ocr_language)?;
        menreiki_project::export_markdown(
            Path::new(&project),
            &engine,
            &mut |page_index, total| {
                let _ = app.emit(
                    "analyze-progress",
                    serde_json::json!({
                        "stage": "markdown",
                        "page": page_index + 1,
                        "total": total,
                    }),
                );
            },
        )
        .map(|path| path.display().to_string())
        .map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
async fn audit_project(
    app: tauri::AppHandle,
    state: tauri::State<'_, AnalysisCancel>,
    project: String,
    policy: Option<serde_json::Value>,
    extra_terms: Vec<String>,
    ocr_language: String,
) -> Result<AuditOutcome, UiError> {
    let cancel = state.0.clone();
    cancel.store(false, Ordering::Relaxed);

    tauri::async_runtime::spawn_blocking(move || {
        let policy: Option<menreiki_policy::Policy> = policy
            .map(serde_json::from_value)
            .transpose()
            .map_err(|error| error.to_string())?;
        let (engine, ocr) = ocr_engine(&ocr_language)?;
        let result = menreiki_project::audit_output(
            Path::new(&project),
            policy.as_ref(),
            &extra_terms,
            &engine,
            &mut |page_index, total| {
                let _ = app.emit(
                    "analyze-progress",
                    serde_json::json!({
                        "stage": "audit",
                        "page": page_index + 1,
                        "total": total,
                    }),
                );
                !cancel.load(Ordering::Relaxed)
            },
        );
        match result {
            Ok(report) => Ok(AuditOutcome {
                cancelled: false,
                report: Some(report),
                ocr,
            }),
            Err(menreiki_project::AuditOutputError::Cancelled) => Ok(AuditOutcome {
                cancelled: true,
                report: None,
                ocr,
            }),
            Err(error) => Err(UiError::audit(&error)),
        }
    })
    .await
    .map_err(|error| error.to_string())?
}

fn restore_window_placement(app: &tauri::App) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    let Some(state) = settings::load_session().window else {
        return;
    };
    if state.maximized {
        let _ = window.maximize();
    } else {
        let _ = window.set_position(tauri::PhysicalPosition::new(state.x, state.y));
        let _ = window.set_size(tauri::PhysicalSize::new(state.width, state.height));
    }
}

fn save_window_placement(window: &tauri::Window) {
    let (Ok(position), Ok(size)) = (window.outer_position(), window.outer_size()) else {
        return;
    };
    let _ = settings::save_session(&settings::Session {
        window: Some(settings::WindowState {
            x: position.x,
            y: position.y,
            width: size.width,
            height: size.height,
            maximized: window.is_maximized().unwrap_or(false),
        }),
    });
}

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(AnalysisCancel(Arc::new(AtomicBool::new(false))))
        .setup(|app| {
            restore_window_placement(app);
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { .. } = event {
                save_window_placement(window);
            }
        })
        .invoke_handler(tauri::generate_handler![
            register_file_association,
            get_config,
            set_config,
            list_detectors,
            get_project_settings,
            set_project_settings,
            initial_project,
            load_review_decisions,
            page_image_sizes,
            save_review_decisions,
            list_entities,
            save_entities,
            suggest_entity_variants,
            count_matches,
            list_dictionary,
            add_dictionary_entry,
            remove_dictionary_entry,
            import_document,
            open_project,
            open_sample,
            reveal_project,
            analyze_project,
            cancel_analysis,
            llm_detect_project,
            list_models,
            suggest_replacements,
            suggest_targets,
            list_findings,
            search_project,
            text_in_region,
            read_region,
            add_manual_finding,
            remove_manual_finding,
            vlm_in_region,
            page_image,
            apply_policy,
            list_applied_edits,
            list_detector_packs,
            import_detector_pack,
            remove_detector_pack,
            export_project,
            export_images,
            export_markdown,
            audit_project,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

#[cfg(test)]
mod tests {
    use super::*;
    use menreiki_project::{ExistingProject, ImportError};
    use serde_json::json;

    #[test]
    fn existing_project_folder_serializes_with_its_comparison() {
        let dir = PathBuf::from("docs").join("spec.menreiki");
        let failure = import_failure(ImportError::ProjectDirExists(dir.clone()), |seen| {
            assert_eq!(seen, dir.as_path());
            ExistingProject {
                same_source: Some(true),
                existing_file_name: Some("spec.pdf".to_string()),
            }
        });

        assert_eq!(
            serde_json::to_value(&failure).unwrap(),
            json!({
                "kind": "projectExists",
                "path": dir.display().to_string(),
                "sameSource": true,
                "existingFileName": "spec.pdf",
            })
        );
    }

    /// A page image can be newer than the OCR result its words come from.
    #[test]
    fn text_in_a_box_is_looked_up_at_the_size_of_the_ocr_result() {
        let dir = std::env::temp_dir().join(format!("menreiki-region-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("ocr")).unwrap();
        let word = |text: &str, x: f32| {
            json!({ "text": text, "rect": { "x": x, "y": 10.0, "width": 20.0, "height": 10.0 } })
        };
        let words = json!([word("SECRET", 10.0), word("OTHER", 50.0)]);
        let ocr = json!({
            "width": 100,
            "height": 100,
            "lines": [{ "text": "SECRET OTHER", "words": words }],
        });
        std::fs::write(dir.join("ocr").join("page-001.json"), ocr.to_string()).unwrap();
        let on_200 = menreiki_core::Rect { x: 50.0, y: 20.0, width: 10.0, height: 20.0 };

        let text = text_in_region(dir.display().to_string(), 0, on_200, (200, 200));

        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(text.unwrap(), "SECRET");
    }

    #[test]
    fn unreadable_existing_project_serializes_as_nulls() {
        let dir = PathBuf::from("spec.menreiki");
        let failure = import_failure(ImportError::ProjectDirExists(dir.clone()), |_| {
            ExistingProject {
                same_source: None,
                existing_file_name: None,
            }
        });

        assert_eq!(
            serde_json::to_value(&failure).unwrap(),
            json!({
                "kind": "projectExists",
                "path": dir.display().to_string(),
                "sameSource": null,
                "existingFileName": null,
            })
        );
    }

    #[test]
    fn other_errors_keep_their_message_and_skip_inspection() {
        let error = ImportError::MissingFileName;
        let message = error.to_string();
        let failure = import_failure(error, |_| panic!("only existing folders are inspected"));

        assert_eq!(
            serde_json::to_value(&failure).unwrap(),
            json!({ "kind": "other", "message": message })
        );
    }
}

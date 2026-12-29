mod support;

use std::fs;

use menreiki_project::{
    import, load_project_settings, save_project_settings, ProjectSettings, MANIFEST_FILE_NAME,
};

fn fresh_project(tmp: &tempfile::TempDir) -> std::path::PathBuf {
    let input = tmp.path().join("spec.pdf");
    fs::write(&input, b"%PDF-1.7 fake body").unwrap();
    let project_dir = tmp.path().join("spec.menreiki");
    import(&input, &project_dir, &support::AnyDocument).unwrap();
    project_dir
}

#[test]
fn a_fresh_project_selects_all_detectors() {
    let tmp = tempfile::tempdir().unwrap();
    let project_dir = fresh_project(&tmp);

    assert_eq!(load_project_settings(&project_dir).unwrap().detectors, None);
}

#[test]
fn detector_selection_round_trips_and_keeps_the_source() {
    let tmp = tempfile::tempdir().unwrap();
    let project_dir = fresh_project(&tmp);

    save_project_settings(
        &project_dir,
        &ProjectSettings {
            detectors: Some(vec!["email".to_string(), "phone-jp".to_string()]),
            ..Default::default()
        },
    )
    .unwrap();

    let settings = load_project_settings(&project_dir).unwrap();
    assert_eq!(
        settings.detectors,
        Some(vec!["email".to_string(), "phone-jp".to_string()])
    );

    // The source identity in the same .mnrk survives the settings write.
    let manifest: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(project_dir.join(MANIFEST_FILE_NAME)).unwrap())
            .unwrap();
    assert_eq!(manifest["source"]["file_name"], "spec.pdf");
    assert_eq!(manifest["schema_version"], 1);
}

#[test]
fn clearing_the_selection_returns_to_all() {
    let tmp = tempfile::tempdir().unwrap();
    let project_dir = fresh_project(&tmp);
    save_project_settings(
        &project_dir,
        &ProjectSettings {
            detectors: Some(vec!["email".to_string()]),
            ..Default::default()
        },
    )
    .unwrap();

    save_project_settings(&project_dir, &ProjectSettings::default()).unwrap();

    assert_eq!(load_project_settings(&project_dir).unwrap().detectors, None);
}

/// A project.mnrk as a newer version might write it: unknown fields at the
/// top, inside `source` and inside `settings`, as a string, a nested object
/// and an array, plus an unknown field inside one ignore entry.
fn project_from_a_newer_version(tmp: &tempfile::TempDir) -> std::path::PathBuf {
    let project_dir = fresh_project(tmp);
    let path = project_dir.join(MANIFEST_FILE_NAME);
    let mut manifest: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    manifest["reviewer"] = serde_json::json!("hanako");
    manifest["history"] = serde_json::json!([{ "at": "2027-01-01", "by": "hanako" }, 2]);
    manifest["source"]["origin"] = serde_json::json!({ "system": "dms", "id": [1, 2] });
    manifest["settings"]["redaction_colour"] = serde_json::json!({ "fill": "black" });
    manifest["settings"]["detectors"] = serde_json::json!(["email"]);
    manifest["settings"]["ignored"] = serde_json::json!([
        { "text": "Sato", "category": "department", "page": 3 },
        "plain"
    ]);
    fs::write(&path, serde_json::to_string_pretty(&manifest).unwrap()).unwrap();
    project_dir
}

fn saved(project_dir: &std::path::Path) -> serde_json::Value {
    serde_json::from_str(&fs::read_to_string(project_dir.join(MANIFEST_FILE_NAME)).unwrap())
        .unwrap()
}

#[test]
fn saving_settings_keeps_fields_written_by_a_newer_version() {
    let tmp = tempfile::tempdir().unwrap();
    let project_dir = project_from_a_newer_version(&tmp);
    let settings = load_project_settings(&project_dir).unwrap();

    save_project_settings(&project_dir, &settings).unwrap();

    let saved = saved(&project_dir);
    assert_eq!(saved["reviewer"], "hanako");
    assert_eq!(saved["history"], serde_json::json!([{ "at": "2027-01-01", "by": "hanako" }, 2]));
    assert_eq!(saved["source"]["origin"], serde_json::json!({ "system": "dms", "id": [1, 2] }));
    assert_eq!(saved["settings"]["redaction_colour"], serde_json::json!({ "fill": "black" }));
    assert_eq!(
        saved["settings"]["ignored"],
        serde_json::json!([{ "text": "Sato", "category": "department", "page": 3 }, "plain"])
    );
}

#[test]
fn clearing_the_detector_selection_keeps_an_unknown_setting() {
    let tmp = tempfile::tempdir().unwrap();
    let project_dir = project_from_a_newer_version(&tmp);
    let mut settings = load_project_settings(&project_dir).unwrap();
    settings.detectors = None;

    save_project_settings(&project_dir, &settings).unwrap();

    let saved = saved(&project_dir);
    assert!(saved["settings"].get("detectors").is_none());
    assert_eq!(saved["settings"]["redaction_colour"], serde_json::json!({ "fill": "black" }));
}

#[test]
fn saving_settings_keeps_the_order_of_the_keys() {
    let tmp = tempfile::tempdir().unwrap();
    let project_dir = fresh_project(&tmp);
    let before = fs::read_to_string(project_dir.join(MANIFEST_FILE_NAME)).unwrap();
    let settings = load_project_settings(&project_dir).unwrap();

    save_project_settings(&project_dir, &settings).unwrap();

    assert_eq!(fs::read_to_string(project_dir.join(MANIFEST_FILE_NAME)).unwrap(), before);
}

#[test]
fn settings_in_a_shape_this_version_does_not_know_still_cannot_be_opened() {
    let tmp = tempfile::tempdir().unwrap();
    let project_dir = fresh_project(&tmp);
    let path = project_dir.join(MANIFEST_FILE_NAME);
    let mut manifest: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    manifest["settings"]["detectors"] = serde_json::json!({ "email": true });
    fs::write(&path, manifest.to_string()).unwrap();

    assert!(load_project_settings(&project_dir).is_err());
    assert!(save_project_settings(&project_dir, &ProjectSettings::default()).is_err());
    assert_eq!(saved(&project_dir)["settings"]["detectors"], serde_json::json!({ "email": true }));
}

use super::*;
use std::error::Error as _;

#[test]
fn enum_all_and_labels_cover_every_variant() {
    let themes = ThemeKind::all();
    assert_eq!(themes.len(), 5);
    assert_eq!(ThemeKind::default(), ThemeKind::Auto);
    let theme_labels: Vec<_> = themes.iter().copied().map(ThemeKind::label).collect();
    assert_eq!(
        theme_labels,
        vec![
            "Auto (System)",
            "Basalt Monolith",
            "Graphite Slate",
            "Limestone Light",
            "High Contrast"
        ]
    );
    assert_eq!(
        ResolvedTheme::all(),
        &[
            ResolvedTheme::BasaltMonolith,
            ResolvedTheme::GraphiteSlate,
            ResolvedTheme::LimestoneLight,
            ResolvedTheme::HighContrast,
        ]
    );

    assert_eq!(TrimWhitespaceMode::ModifiedLines.label(), "Modified lines");
    assert_eq!(TrimWhitespaceMode::All.label(), "All lines");
    assert_eq!(TrimWhitespaceMode::None.label(), "None");

    let presets = KeymapPreset::all();
    assert_eq!(presets.len(), 3);
    let preset_labels: Vec<_> = presets.iter().copied().map(KeymapPreset::label).collect();
    assert_eq!(
        preset_labels,
        vec![
            "Crag Classic (Windows/Linux)",
            "Crag Classic (macOS)",
            "Standard (VS Code / Sublime Text style)",
        ]
    );
    assert_eq!(KeymapPreset::default(), KeymapPreset::platform_default());
}

#[test]
fn add_recent_project_deduplicates_moves_to_front_and_caps_at_15() {
    let mut cfg = AppConfig::default();
    for i in 0..20 {
        cfg.add_recent_project(PathBuf::from(format!("proj_{i}")));
    }
    assert_eq!(cfg.recent_projects.len(), 15);
    assert_eq!(cfg.recent_projects[0], PathBuf::from("proj_19"));
    assert_eq!(cfg.recent_projects[14], PathBuf::from("proj_5"));

    // Re-adding an existing project moves it to index 0 without growing length
    cfg.add_recent_project(PathBuf::from("proj_10"));
    assert_eq!(cfg.recent_projects.len(), 15);
    assert_eq!(cfg.recent_projects[0], PathBuf::from("proj_10"));
    assert_eq!(
        cfg.recent_projects
            .iter()
            .filter(|p| *p == Path::new("proj_10"))
            .count(),
        1
    );
}

#[test]
fn startup_project_skips_missing_and_non_dir_paths() {
    let tmp = tempfile::tempdir().unwrap();
    let file_path = tmp.path().join("not_a_dir.txt");
    fs::write(&file_path, "hi").unwrap();
    let valid_dir = tmp.path().join("workspace");
    fs::create_dir(&valid_dir).unwrap();

    let mut cfg = AppConfig {
        last_project: Some(tmp.path().join("missing_dir")),
        ..Default::default()
    };
    cfg.add_recent_project(valid_dir.clone());
    cfg.add_recent_project(file_path);

    // Missing last_project and file entry are skipped; falls back to valid_dir
    assert_eq!(cfg.startup_project_to_reopen(), Some(valid_dir));

    cfg.last_project_closed = true;
    assert_eq!(cfg.startup_project_to_reopen(), None);

    cfg.last_project_closed = false;
    cfg.reopen_last_project = false;
    assert_eq!(cfg.startup_project_to_reopen(), None);
}

#[test]
fn toml_deserialization_unknown_enum_values_fallback_to_default() {
    let raw = r#"
        theme = "DeletedFutureTheme"
        keymap_preset = "NonExistentKeymap"
        open_files_single_click = false
        subword_navigation = true
    "#;
    let cfg: AppConfig = toml::from_str(raw).unwrap();
    assert_eq!(cfg.theme, ThemeKind::Auto);
    assert_eq!(cfg.keymap_preset, KeymapPreset::platform_default());
}

#[test]
fn theme_kind_resolve_maps_auto_and_explicit_variants() {
    let cases = [
        (ThemeKind::Auto, None, ResolvedTheme::BasaltMonolith),
        (
            ThemeKind::Auto,
            Some(SystemColorScheme::Dark),
            ResolvedTheme::BasaltMonolith,
        ),
        (
            ThemeKind::Auto,
            Some(SystemColorScheme::Light),
            ResolvedTheme::LimestoneLight,
        ),
        (
            ThemeKind::BasaltMonolith,
            None,
            ResolvedTheme::BasaltMonolith,
        ),
        (
            ThemeKind::BasaltMonolith,
            Some(SystemColorScheme::Dark),
            ResolvedTheme::BasaltMonolith,
        ),
        (
            ThemeKind::BasaltMonolith,
            Some(SystemColorScheme::Light),
            ResolvedTheme::BasaltMonolith,
        ),
        (ThemeKind::GraphiteSlate, None, ResolvedTheme::GraphiteSlate),
        (
            ThemeKind::GraphiteSlate,
            Some(SystemColorScheme::Dark),
            ResolvedTheme::GraphiteSlate,
        ),
        (
            ThemeKind::GraphiteSlate,
            Some(SystemColorScheme::Light),
            ResolvedTheme::GraphiteSlate,
        ),
        (
            ThemeKind::LimestoneLight,
            None,
            ResolvedTheme::LimestoneLight,
        ),
        (
            ThemeKind::LimestoneLight,
            Some(SystemColorScheme::Dark),
            ResolvedTheme::LimestoneLight,
        ),
        (
            ThemeKind::LimestoneLight,
            Some(SystemColorScheme::Light),
            ResolvedTheme::LimestoneLight,
        ),
        (ThemeKind::HighContrast, None, ResolvedTheme::HighContrast),
        (
            ThemeKind::HighContrast,
            Some(SystemColorScheme::Dark),
            ResolvedTheme::HighContrast,
        ),
        (
            ThemeKind::HighContrast,
            Some(SystemColorScheme::Light),
            ResolvedTheme::HighContrast,
        ),
    ];
    for (kind, sys, expected) in cases {
        assert_eq!(kind.resolve(sys), expected, "kind={kind:?}, sys={sys:?}");
    }
}

#[test]
fn save_to_path_and_load_from_path_roundtrip_and_corrupt_fallback() {
    let tmp = tempfile::tempdir().unwrap();
    let nested = tmp.path().join("nested").join("settings.toml");

    // Missing file falls back to defaults
    let missing = AppConfig::load_from_path(&nested);
    assert_eq!(missing.theme, ThemeKind::Auto);
    assert_eq!(missing.tab_limit, 25);
    assert!(missing.show_line_numbers);
    assert!(missing.compact_folders);
    assert!(!missing.commit_group_by_directory);

    // Save and reload roundtrip
    let mut cfg = AppConfig {
        theme: ThemeKind::HighContrast,
        font_size: 16.0,
        commit_group_by_directory: true,
        ..Default::default()
    };
    cfg.custom_shortcuts
        .insert("SaveAll".into(), "Ctrl+Shift+S".into());
    cfg.save_to_path(&nested).unwrap();

    let reloaded = AppConfig::load_from_path(&nested);
    assert_eq!(reloaded.theme, ThemeKind::HighContrast);
    assert_eq!(reloaded.font_size, 16.0);
    assert!(reloaded.commit_group_by_directory);
    assert_eq!(
        reloaded.custom_shortcuts.get("SaveAll").map(String::as_str),
        Some("Ctrl+Shift+S")
    );

    // Canonical GraphiteSlate and LimestoneLight configs roundtrip
    let slate_path = tmp.path().join("slate.toml");
    fs::write(
        &slate_path,
        "ui_font_size = 14.0\ntheme = \"GraphiteSlate\"\n",
    )
    .unwrap();
    let loaded_slate = AppConfig::load_from_path(&slate_path);
    assert_eq!(loaded_slate.ui_font_size, 14.0);
    assert_eq!(loaded_slate.theme, ThemeKind::GraphiteSlate);

    let light_path = tmp.path().join("light.toml");
    fs::write(&light_path, "theme = \"LimestoneLight\"\n").unwrap();
    let loaded_light = AppConfig::load_from_path(&light_path);
    assert_eq!(loaded_light.theme, ThemeKind::LimestoneLight);

    // Explicit Auto roundtrip and preservation of saved BasaltMonolith
    let auto_path = tmp.path().join("auto.toml");
    AppConfig {
        theme: ThemeKind::Auto,
        ..Default::default()
    }
    .save_to_path(&auto_path)
    .unwrap();
    let loaded_auto = AppConfig::load_from_path(&auto_path);
    assert_eq!(loaded_auto.theme, ThemeKind::Auto);

    let basalt_path = tmp.path().join("basalt.toml");
    fs::write(&basalt_path, "theme = \"BasaltMonolith\"\n").unwrap();
    let loaded_basalt = AppConfig::load_from_path(&basalt_path);
    assert_eq!(loaded_basalt.theme, ThemeKind::BasaltMonolith);

    // Corrupt TOML falls back to defaults cleanly and backs up corrupt file
    let bad_path = tmp.path().join("bad.toml");
    fs::write(&bad_path, "not valid = = toml [[[").unwrap();
    let fallback = AppConfig::load_from_path(&bad_path);
    assert_eq!(fallback.theme, ThemeKind::Auto);
    let backup_path = bad_path.with_extension("toml.bak");
    assert!(backup_path.is_file(), "corrupt config should be backed up");
    assert_eq!(
        fs::read_to_string(&backup_path).unwrap(),
        "not valid = = toml [[["
    );

    // keymap_onboarded roundtrips cleanly
    let onboarded_path = tmp.path().join("onboarded.toml");
    fs::write(&onboarded_path, "keymap_onboarded = true\n").unwrap();
    let onboarded_loaded = AppConfig::load_from_path(&onboarded_path);
    assert!(onboarded_loaded.keymap_onboarded);

    // config_path returns an optional path without writing anything
    if let Some(p) = AppConfig::config_path() {
        assert!(p.ends_with("settings.toml"));
    }
}

#[test]
fn config_error_display_source_and_io_failure() {
    let no_dir = ConfigError::NoConfigDir;
    assert_eq!(no_dir.to_string(), "could not resolve config directory");
    assert!(no_dir.source().is_none());

    let io_err = ConfigError::from(std::io::Error::new(
        std::io::ErrorKind::PermissionDenied,
        "denied",
    ));
    assert!(io_err.to_string().contains("config I/O error"));
    assert!(io_err.source().is_some());

    let tmp = tempfile::tempdir().unwrap();
    let err = AppConfig::default().save_to_path(tmp.path()).unwrap_err();
    assert!(matches!(err, ConfigError::Io(_)));
    assert!(err.source().is_some());
}

#[test]
fn portable_mode_detects_marker_file_and_portable_data_directory() {
    let tmp = tempfile::tempdir().unwrap();
    assert_eq!(resolve_portable_data_dir(tmp.path()), None);

    // Marker file `textcrag.portable` enables portable_data/
    let marker = tmp.path().join("textcrag.portable");
    fs::write(&marker, "").unwrap();
    assert_eq!(
        resolve_portable_data_dir(tmp.path()),
        Some(tmp.path().join("portable_data"))
    );

    // Removing marker and creating `portable_data/` directory also enables portable mode
    fs::remove_file(&marker).unwrap();
    assert_eq!(resolve_portable_data_dir(tmp.path()), None);
    fs::create_dir(tmp.path().join("portable_data")).unwrap();
    assert_eq!(
        resolve_portable_data_dir(tmp.path()),
        Some(tmp.path().join("portable_data"))
    );
}

#[test]
fn editor_font_family_defaults_empty_and_roundtrips_toml() {
    let default_cfg = AppConfig::default();
    assert!(default_cfg.editor_font_family.is_empty());
    assert_eq!(default_cfg.font_size, 14.0);
    assert_eq!(default_cfg.ui_font_size, 14.0);

    // Legacy TOML without editor_font_family deserializes cleanly to empty string (built-in)
    let legacy: AppConfig = toml::from_str("font_size = 15.0\n").unwrap();
    assert!(legacy.editor_font_family.is_empty());
    assert_eq!(legacy.font_size, 15.0);

    // Non-empty editor_font_family round-trips cleanly
    let custom = AppConfig {
        editor_font_family: "Cascadia Mono".into(),
        ..Default::default()
    };
    let serialized = toml::to_string(&custom).unwrap();
    let reloaded: AppConfig = toml::from_str(&serialized).unwrap();
    assert_eq!(reloaded.editor_font_family, "Cascadia Mono");
}

#[test]
fn config_error_serialize_variant() {
    // Direct From<toml::ser::Error>, Display, and Error::source coverage
    let raw_ser_err = toml::to_string(&42_u32).unwrap_err();
    let cfg_err = ConfigError::from(raw_ser_err);
    assert!(matches!(cfg_err, ConfigError::Serialize(_)));
    assert!(cfg_err.to_string().contains("config serialization error"));
    assert!(cfg_err.source().is_some());

    // save_to_path returns ConfigError::Serialize when a PathBuf contains invalid UTF-8
    #[cfg(windows)]
    let invalid_utf8_path = {
        use std::ffi::OsString;
        use std::os::windows::ffi::OsStringExt;
        PathBuf::from(OsString::from_wide(&[0xD800]))
    };
    #[cfg(unix)]
    let invalid_utf8_path = {
        use std::ffi::OsString;
        use std::os::unix::ffi::OsStringExt;
        PathBuf::from(OsString::from_vec(vec![0xFF]))
    };
    let tmp = tempfile::tempdir().unwrap();
    let bad_cfg = AppConfig {
        last_project: Some(invalid_utf8_path),
        ..Default::default()
    };
    let save_err = bad_cfg
        .save_to_path(&tmp.path().join("settings.toml"))
        .unwrap_err();
    assert!(matches!(save_err, ConfigError::Serialize(_)));
    assert!(save_err.to_string().contains("config serialization error"));
    assert!(save_err.source().is_some());
}

#[test]
fn config_and_local_data_dir_helpers_work_without_writing() {
    let portable = is_portable_mode();
    assert_eq!(portable, portable_data_dir().is_some());

    if let Some(cfg_dir) = config_dir_path() {
        assert!(cfg_dir.ends_with("TextCrag") || cfg_dir.ends_with("portable_data"));
    }
    if let Some(data_dir) = local_data_dir_path() {
        assert!(data_dir.ends_with("TextCrag") || data_dir.ends_with("portable_data"));
    }
}

const PORTABLE_CONFIG_CHILD_ENV: &str = "TEXTCRAG_TEST_PORTABLE_CONFIG_CHILD";

#[test]
fn portable_config_save_and_load_child() {
    if std::env::var_os(PORTABLE_CONFIG_CHILD_ENV).is_none() {
        return;
    }

    let exe = std::env::current_exe().unwrap();
    let expected_dir = exe.parent().unwrap().join("portable_data");
    let expected_settings = expected_dir.join("settings.toml");

    assert!(is_portable_mode());
    assert_eq!(portable_data_dir(), Some(expected_dir.clone()));
    assert_eq!(config_dir_path(), Some(expected_dir.clone()));
    assert_eq!(local_data_dir_path(), Some(expected_dir));
    assert_eq!(AppConfig::config_path(), Some(expected_settings.clone()));

    // First load before file exists returns defaults
    let initial = AppConfig::load();
    assert_eq!(initial.theme, ThemeKind::Auto);
    assert_eq!(initial.font_size, 14.0);

    // save() writes into isolated portable_data/settings.toml and load() restores it
    let custom = AppConfig {
        theme: ThemeKind::GraphiteSlate,
        font_size: 17.5,
        editor_font_family: "Example Mono".into(),
        ..Default::default()
    };
    custom.save().unwrap();
    assert!(expected_settings.is_file());

    let reloaded = AppConfig::load();
    assert_eq!(reloaded.theme, ThemeKind::GraphiteSlate);
    assert_eq!(reloaded.font_size, 17.5);
    assert_eq!(reloaded.editor_font_family, "Example Mono");
}

#[test]
fn save_and_load_roundtrip_in_isolated_portable_dir() {
    let exe = std::env::current_exe().unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let child_exe = tmp.path().join(exe.file_name().unwrap());
    fs::copy(&exe, &child_exe).unwrap();
    fs::write(tmp.path().join("textcrag.portable"), "").unwrap();

    let mut cmd = std::process::Command::new(&child_exe);
    crate::apply_no_window(&mut cmd);
    let output = cmd
        .env(PORTABLE_CONFIG_CHILD_ENV, "1")
        .arg("--exact")
        .arg("config::tests::portable_config_save_and_load_child")
        .arg("--nocapture")
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "portable config child failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn fresh_profile_disables_auto_save_while_existing_profiles_preserve_preferences() {
    let default_cfg = AppConfig::default();
    assert!(
        !default_cfg.auto_save_on_focus_loss,
        "fresh profile must start with focus-loss auto-save off"
    );
    assert!(
        !default_cfg.auto_save_idle_enabled,
        "fresh profile must start with idle auto-save off"
    );

    let tmp = tempfile::tempdir().unwrap();
    // Missing or empty settings.toml starts with both triggers off
    let missing_cfg = AppConfig::load_from_path(&tmp.path().join("missing.toml"));
    assert!(!missing_cfg.auto_save_on_focus_loss);
    assert!(!missing_cfg.auto_save_idle_enabled);

    let empty_path = tmp.path().join("empty.toml");
    fs::write(&empty_path, "").unwrap();
    let empty_cfg = AppConfig::load_from_path(&empty_path);
    assert!(!empty_cfg.auto_save_on_focus_loss);
    assert!(!empty_cfg.auto_save_idle_enabled);

    // Existing profile with Auto-Save enabled retains its configured preferences
    let existing_path = tmp.path().join("existing.toml");
    fs::write(
        &existing_path,
        "auto_save_on_focus_loss = true\nauto_save_idle_enabled = true\nauto_save_idle_secs = 20\n",
    )
    .unwrap();
    let existing_cfg = AppConfig::load_from_path(&existing_path);
    assert!(existing_cfg.auto_save_on_focus_loss);
    assert!(existing_cfg.auto_save_idle_enabled);
    assert_eq!(existing_cfg.auto_save_idle_secs, 20);

    // Mixed profile (only one trigger enabled) also retains both booleans accurately
    let mixed_path = tmp.path().join("mixed.toml");
    fs::write(&mixed_path, "auto_save_on_focus_loss = true\n").unwrap();
    let mixed_cfg = AppConfig::load_from_path(&mixed_path);
    assert!(mixed_cfg.auto_save_on_focus_loss);
    assert!(!mixed_cfg.auto_save_idle_enabled);
}

#[test]
fn os_config_and_local_data_dir_resolution_handles_primary_fallback_empty_and_missing() {
    use std::ffi::OsString;

    let map_lookup = |pairs: &[(&str, &str)]| {
        let owned: Vec<(String, OsString)> = pairs
            .iter()
            .map(|(k, v)| ((*k).to_string(), OsString::from(v)))
            .collect();
        move |key: &str| owned.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone())
    };

    #[cfg(target_os = "windows")]
    {
        assert_eq!(
            resolve_os_config_dir(map_lookup(&[
                ("APPDATA", r"C:\Users\Alice\AppData\Roaming"),
                ("USERPROFILE", r"C:\Users\Alice"),
            ])),
            Some(PathBuf::from(r"C:\Users\Alice\AppData\Roaming"))
        );
        assert_eq!(
            resolve_os_config_dir(map_lookup(&[
                ("APPDATA", ""),
                ("USERPROFILE", r"C:\Users\Alice"),
            ])),
            Some(PathBuf::from(r"C:\Users\Alice\AppData\Roaming"))
        );
        assert_eq!(
            resolve_os_local_data_dir(map_lookup(&[
                ("LOCALAPPDATA", r"C:\Users\Alice\AppData\Local"),
                ("USERPROFILE", r"C:\Users\Alice"),
            ])),
            Some(PathBuf::from(r"C:\Users\Alice\AppData\Local"))
        );
        assert_eq!(
            resolve_os_local_data_dir(map_lookup(&[("USERPROFILE", r"C:\Users\Alice")])),
            Some(PathBuf::from(r"C:\Users\Alice\AppData\Local"))
        );
        assert_eq!(resolve_os_config_dir(map_lookup(&[])), None);
        assert_eq!(
            resolve_os_local_data_dir(map_lookup(&[("USERPROFILE", "")])),
            None
        );
    }

    #[cfg(target_os = "macos")]
    {
        assert_eq!(
            resolve_os_config_dir(map_lookup(&[("HOME", "/Users/alice")])),
            Some(PathBuf::from("/Users/alice/Library/Application Support"))
        );
        assert_eq!(
            resolve_os_local_data_dir(map_lookup(&[("HOME", "/Users/alice")])),
            Some(PathBuf::from("/Users/alice/Library/Application Support"))
        );
        assert_eq!(resolve_os_config_dir(map_lookup(&[("HOME", "")])), None);
        assert_eq!(resolve_os_local_data_dir(map_lookup(&[])), None);
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        assert_eq!(
            resolve_os_config_dir(map_lookup(&[
                ("XDG_CONFIG_HOME", "/custom/config"),
                ("HOME", "/home/alice"),
            ])),
            Some(PathBuf::from("/custom/config"))
        );
        assert_eq!(
            resolve_os_config_dir(map_lookup(&[
                ("XDG_CONFIG_HOME", "relative/config"),
                ("HOME", "/home/alice"),
            ])),
            Some(PathBuf::from("/home/alice/.config"))
        );
        assert_eq!(
            resolve_os_local_data_dir(map_lookup(&[
                ("XDG_DATA_HOME", "/custom/data"),
                ("HOME", "/home/alice"),
            ])),
            Some(PathBuf::from("/custom/data"))
        );
        assert_eq!(
            resolve_os_local_data_dir(map_lookup(&[
                ("XDG_DATA_HOME", ""),
                ("HOME", "/home/alice"),
            ])),
            Some(PathBuf::from("/home/alice/.local/share"))
        );
        assert_eq!(resolve_os_config_dir(map_lookup(&[])), None);
        assert_eq!(resolve_os_local_data_dir(map_lookup(&[("HOME", "")])), None);
    }
}

#[test]
fn load_from_path_sanitizes_nan_bounds_and_unknown_trim_mode() {
    let tmp = tempfile::tempdir().unwrap();
    let cfg_path = tmp.path().join("settings.toml");
    fs::write(
        &cfg_path,
        r#"
trim_trailing_whitespace = "UnknownFutureVariant"
font_size = nan
ui_font_size = 0.0
line_spacing = inf
tab_limit = 0
window_width = 10.0
window_height = nan
"#,
    )
    .unwrap();
    let cfg = AppConfig::load_from_path(&cfg_path);
    assert_eq!(
        cfg.trim_trailing_whitespace,
        TrimWhitespaceMode::ModifiedLines
    );
    assert_eq!(cfg.font_size, AppConfig::default().font_size);
    assert_eq!(cfg.ui_font_size, 11.0);
    assert_eq!(cfg.line_spacing, AppConfig::default().line_spacing);
    assert_eq!(cfg.tab_limit, 1);
    assert_eq!(cfg.window_width, 400.0);
    assert_eq!(cfg.window_height, AppConfig::default().window_height);
}

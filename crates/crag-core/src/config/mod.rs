//! Persistent `TextCrag` application preferences (`Ctrl+Alt+S`), defaulting to Auto (System) theme & explicit Save (Auto-Save OFF).

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::ffi::OsString;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

#[cfg(test)]
mod tests;

/// Errors that can occur while saving [`AppConfig`] to disk.
#[derive(Debug)]
pub enum ConfigError {
    /// Failed to create the configuration directory or write the settings file.
    Io(std::io::Error),
    /// Failed to serialize preferences into TOML.
    Serialize(toml::ser::Error),
    /// Could not determine the platform configuration directory.
    NoConfigDir,
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(err) => write!(f, "config I/O error: {err}"),
            Self::Serialize(err) => write!(f, "config serialization error: {err}"),
            Self::NoConfigDir => f.write_str("could not resolve config directory"),
        }
    }
}

impl std::error::Error for ConfigError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(err) => Some(err),
            Self::Serialize(err) => Some(err),
            Self::NoConfigDir => None,
        }
    }
}

impl From<std::io::Error> for ConfigError {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err)
    }
}

impl From<toml::ser::Error> for ConfigError {
    fn from(err: toml::ser::Error) -> Self {
        Self::Serialize(err)
    }
}

/// Detected OS dark/light appearance preference.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SystemColorScheme {
    Dark,
    Light,
}

/// Concrete resolved palette selected for rendering (never `Auto`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ResolvedTheme {
    BasaltMonolith,
    GraphiteSlate,
    LimestoneLight,
    HighContrast,
}

impl ResolvedTheme {
    pub fn all() -> &'static [ResolvedTheme] {
        &[
            ResolvedTheme::BasaltMonolith,
            ResolvedTheme::GraphiteSlate,
            ResolvedTheme::LimestoneLight,
            ResolvedTheme::HighContrast,
        ]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ThemeKind {
    #[default]
    Auto,
    BasaltMonolith,
    GraphiteSlate,
    LimestoneLight,
    HighContrast,
}

impl ThemeKind {
    pub fn label(self) -> &'static str {
        match self {
            ThemeKind::Auto => "Auto (System)",
            ThemeKind::BasaltMonolith => "Basalt Monolith",
            ThemeKind::GraphiteSlate => "Graphite Slate",
            ThemeKind::LimestoneLight => "Limestone Light",
            ThemeKind::HighContrast => "High Contrast",
        }
    }

    pub fn all() -> &'static [ThemeKind] {
        &[
            ThemeKind::Auto,
            ThemeKind::BasaltMonolith,
            ThemeKind::GraphiteSlate,
            ThemeKind::LimestoneLight,
            ThemeKind::HighContrast,
        ]
    }

    pub fn resolve(self, system_scheme: Option<SystemColorScheme>) -> ResolvedTheme {
        match self {
            ThemeKind::Auto => match system_scheme {
                Some(SystemColorScheme::Light) => ResolvedTheme::LimestoneLight,
                Some(SystemColorScheme::Dark) | None => ResolvedTheme::BasaltMonolith,
            },
            ThemeKind::BasaltMonolith => ResolvedTheme::BasaltMonolith,
            ThemeKind::GraphiteSlate => ResolvedTheme::GraphiteSlate,
            ThemeKind::LimestoneLight => ResolvedTheme::LimestoneLight,
            ThemeKind::HighContrast => ResolvedTheme::HighContrast,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum TrimWhitespaceMode {
    #[default]
    ModifiedLines,
    All,
    None,
}

impl TrimWhitespaceMode {
    pub fn label(self) -> &'static str {
        match self {
            TrimWhitespaceMode::ModifiedLines => "Modified lines",
            TrimWhitespaceMode::All => "All lines",
            TrimWhitespaceMode::None => "None",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum KeymapPreset {
    ClassicIdeWindowsLinux,
    ClassicIdeMacOS,
    Standard,
}

impl Default for KeymapPreset {
    fn default() -> Self {
        Self::platform_default()
    }
}

impl KeymapPreset {
    pub fn label(self) -> &'static str {
        match self {
            KeymapPreset::ClassicIdeWindowsLinux => "Crag Classic (Windows/Linux)",
            KeymapPreset::ClassicIdeMacOS => "Crag Classic (macOS)",
            KeymapPreset::Standard => "Standard (VS Code / Sublime Text style)",
        }
    }

    pub fn all() -> &'static [KeymapPreset] {
        &[
            KeymapPreset::ClassicIdeWindowsLinux,
            KeymapPreset::ClassicIdeMacOS,
            KeymapPreset::Standard,
        ]
    }

    /// Default keymap for new installs on every platform: `Standard (VS Code / Sublime Text style)`.
    pub fn platform_default() -> Self {
        KeymapPreset::Standard
    }

    /// The `Crag Classic` preset variant matching the host OS modifier conventions.
    pub fn classic_for_platform() -> Self {
        if cfg!(target_os = "macos") {
            KeymapPreset::ClassicIdeMacOS
        } else {
            KeymapPreset::ClassicIdeWindowsLinux
        }
    }
}

fn deserialize_or_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de> + Default,
{
    let raw = toml::Value::deserialize(deserializer)?;
    Ok(T::deserialize(raw).unwrap_or_default())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    // System Settings — explicit Save (Auto-Save OFF) by default, fully configurable
    pub auto_save_on_focus_loss: bool,
    pub auto_save_idle_enabled: bool,
    pub auto_save_idle_secs: u64,
    #[serde(deserialize_with = "deserialize_or_default")]
    pub trim_trailing_whitespace: TrimWhitespaceMode,
    pub ensure_final_newline: bool,
    pub confirm_exit: bool,
    pub reopen_last_project: bool,

    // Appearance & Workspace Chrome
    #[serde(deserialize_with = "deserialize_or_default")]
    pub theme: ThemeKind,
    pub show_navigation_bar: bool,
    pub show_status_bar: bool,
    pub compact_folders: bool,
    pub always_select_open_file: bool,
    pub commit_group_by_directory: bool,

    // Editor Tabs
    pub tab_limit: usize,
    pub show_modified_asterisk: bool,

    // Editor Typography & Visuals
    /// User-selected monospace font family name for code & technical text.
    /// Empty string means the built-in embedded `IBM Plex Mono` font.
    pub editor_font_family: String,
    pub font_size: f32,
    pub ui_font_size: f32,
    pub line_spacing: f32,
    pub show_line_numbers: bool,
    pub show_indent_guides: bool,
    pub show_whitespaces: bool,
    pub soft_wrap: bool,
    pub hard_wrap_column: usize,
    pub show_hard_wrap_guide: bool,
    pub smart_keys: bool,
    pub highlight_identifier_under_caret: bool,

    // Keymap
    #[serde(deserialize_with = "deserialize_or_default")]
    pub keymap_preset: KeymapPreset,
    /// Whether the user has completed the first-launch keymap onboarding picker.
    pub keymap_onboarded: bool,
    /// Custom shortcut overrides: `ActionId` debug name -> chord string(s) joined by `"; "` (or `""` to unbind).
    pub custom_shortcuts: HashMap<String, String>,

    // Recent Workspaces & Window Session State
    pub recent_projects: Vec<PathBuf>,
    pub last_project: Option<PathBuf>,
    pub last_project_closed: bool,
    pub window_maximized: bool,
    pub window_width: f32,
    pub window_height: f32,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            auto_save_on_focus_loss: false,
            auto_save_idle_enabled: false,
            auto_save_idle_secs: 15,
            trim_trailing_whitespace: TrimWhitespaceMode::ModifiedLines,
            ensure_final_newline: true,
            confirm_exit: false,
            reopen_last_project: true,

            theme: ThemeKind::Auto,
            show_navigation_bar: true,
            show_status_bar: true,
            compact_folders: true,
            always_select_open_file: false,
            commit_group_by_directory: false,

            tab_limit: 25,
            show_modified_asterisk: true,

            editor_font_family: String::new(),
            font_size: 14.0,
            ui_font_size: 14.0,
            line_spacing: 1.25,
            show_line_numbers: true,
            show_indent_guides: true,
            show_whitespaces: false,
            soft_wrap: false,
            hard_wrap_column: 120,
            show_hard_wrap_guide: true,
            smart_keys: true,
            highlight_identifier_under_caret: true,

            keymap_preset: KeymapPreset::platform_default(),
            keymap_onboarded: false,
            custom_shortcuts: HashMap::new(),
            recent_projects: Vec::new(),
            last_project: None,
            last_project_closed: false,
            window_maximized: false,
            window_width: 1380.0,
            window_height: 800.0,
        }
    }
}

/// Resolves `<exe_dir>/portable_data` when Portable Mode is activated via either
/// a `textcrag.portable` marker file/folder or an existing `portable_data/` directory
/// alongside the executable.
fn resolve_portable_data_dir(exe_dir: &Path) -> Option<PathBuf> {
    let data_dir = exe_dir.join("portable_data");
    if data_dir.is_dir() || exe_dir.join("textcrag.portable").exists() {
        Some(data_dir)
    } else {
        None
    }
}

/// Returns the active Portable Mode data directory next to the running executable, if enabled.
pub fn portable_data_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    resolve_portable_data_dir(dir)
}

/// Returns `true` when `TextCrag` is running in Portable Single-EXE Mode.
pub fn is_portable_mode() -> bool {
    portable_data_dir().is_some()
}

fn non_empty_env_path(get_var: &impl Fn(&str) -> Option<OsString>, key: &str) -> Option<PathBuf> {
    get_var(key).filter(|v| !v.is_empty()).map(PathBuf::from)
}

#[cfg(target_os = "windows")]
fn resolve_os_config_dir(get_var: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    non_empty_env_path(&get_var, "APPDATA").or_else(|| {
        non_empty_env_path(&get_var, "USERPROFILE").map(|home| home.join("AppData").join("Roaming"))
    })
}

#[cfg(target_os = "windows")]
fn resolve_os_local_data_dir(get_var: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    non_empty_env_path(&get_var, "LOCALAPPDATA").or_else(|| {
        non_empty_env_path(&get_var, "USERPROFILE").map(|home| home.join("AppData").join("Local"))
    })
}

#[cfg(target_os = "macos")]
fn resolve_os_config_dir(get_var: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    non_empty_env_path(&get_var, "HOME")
        .map(|home| home.join("Library").join("Application Support"))
}

#[cfg(target_os = "macos")]
fn resolve_os_local_data_dir(get_var: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    resolve_os_config_dir(get_var)
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn resolve_os_config_dir(get_var: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    non_empty_env_path(&get_var, "XDG_CONFIG_HOME")
        .filter(|p| p.is_absolute())
        .or_else(|| non_empty_env_path(&get_var, "HOME").map(|home| home.join(".config")))
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn resolve_os_local_data_dir(get_var: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    non_empty_env_path(&get_var, "XDG_DATA_HOME")
        .filter(|p| p.is_absolute())
        .or_else(|| {
            non_empty_env_path(&get_var, "HOME").map(|home| home.join(".local").join("share"))
        })
}

fn os_config_dir() -> Option<PathBuf> {
    resolve_os_config_dir(|k| std::env::var_os(k))
}

fn os_local_data_dir() -> Option<PathBuf> {
    resolve_os_local_data_dir(|k| std::env::var_os(k))
}

/// Resolves the configuration directory (`portable_data/` in Portable Mode, else OS config dir).
pub fn config_dir_path() -> Option<PathBuf> {
    portable_data_dir().or_else(|| os_config_dir().map(|d| d.join("TextCrag")))
}

/// Resolves the local data directory (`portable_data/` in Portable Mode, else OS local data dir).
pub fn local_data_dir_path() -> Option<PathBuf> {
    portable_data_dir().or_else(|| os_local_data_dir().map(|d| d.join("TextCrag")))
}

impl AppConfig {
    pub fn config_path() -> Option<PathBuf> {
        config_dir_path().map(|d| d.join("settings.toml"))
    }

    fn sanitize(&mut self) {
        let def = Self::default();
        self.font_size = if self.font_size.is_finite() {
            self.font_size.clamp(8.0, 72.0)
        } else {
            def.font_size
        };
        self.ui_font_size = if self.ui_font_size.is_finite() {
            self.ui_font_size.clamp(11.0, 24.0)
        } else {
            def.ui_font_size
        };
        self.line_spacing = if self.line_spacing.is_finite() {
            self.line_spacing.clamp(1.0, 3.0)
        } else {
            def.line_spacing
        };
        self.window_width = if self.window_width.is_finite() {
            self.window_width.max(400.0)
        } else {
            def.window_width
        };
        self.window_height = if self.window_height.is_finite() {
            self.window_height.max(300.0)
        } else {
            def.window_height
        };
        self.tab_limit = self.tab_limit.max(1);
    }

    pub fn load_from_path(path: &Path) -> Self {
        if let Ok(text) = fs::read_to_string(path) {
            if let Ok(mut cfg) = toml::from_str::<AppConfig>(&text) {
                cfg.sanitize();
                return cfg;
            }
            let backup_path = path.with_extension("toml.bak");
            let _ = fs::copy(path, &backup_path);
        }
        Self::default()
    }

    pub fn load() -> Self {
        Self::config_path().map_or_else(Self::default, |p| Self::load_from_path(&p))
    }

    pub fn save_to_path(&self, path: &Path) -> Result<(), ConfigError> {
        let serialized = toml::to_string_pretty(self)?;
        crate::buffer::atomic_write_private_file(path, serialized.as_bytes())?;
        Ok(())
    }

    pub fn save(&self) -> Result<(), ConfigError> {
        let path = Self::config_path().ok_or(ConfigError::NoConfigDir)?;
        self.save_to_path(&path)
    }

    pub fn add_recent_project(&mut self, path: PathBuf) {
        self.recent_projects.retain(|p| p != &path);
        self.recent_projects.insert(0, path);
        self.recent_projects.truncate(15);
    }

    /// Resolves the project directory to automatically reopen at startup, if enabled and present on disk.
    pub fn startup_project_to_reopen(&self) -> Option<PathBuf> {
        if !self.reopen_last_project || self.last_project_closed {
            return None;
        }
        self.last_project
            .iter()
            .chain(self.recent_projects.iter())
            .find(|p| p.is_dir())
            .cloned()
    }
}

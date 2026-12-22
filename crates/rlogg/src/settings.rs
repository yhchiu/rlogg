//! Preferences and session state, stored as a TOML file.

use rlogg_core::query::{Query, QueryError, QueryOptions};
use serde::{Deserialize, Serialize};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

const FILE_NAME: &str = "rlogg.toml";
const MAX_RECENT: usize = 15;
const MAX_HISTORY: usize = 50;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    Light,
    Dark,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SearchOptions {
    pub case_sensitive: bool,
    pub regex: bool,
    pub boolean: bool,
    pub inverse: bool,
}

impl Default for SearchOptions {
    fn default() -> Self {
        QueryOptions::default().into()
    }
}

impl From<QueryOptions> for SearchOptions {
    fn from(o: QueryOptions) -> Self {
        SearchOptions {
            case_sensitive: o.case_sensitive,
            regex: o.regex,
            boolean: o.boolean,
            inverse: o.inverse,
        }
    }
}

impl SearchOptions {
    pub fn compile(self, pattern: &str) -> Result<Query, QueryError> {
        let options = QueryOptions {
            case_sensitive: self.case_sensitive,
            regex: self.regex,
            boolean: self.boolean,
            inverse: self.inverse,
        };
        Query::new(pattern, options)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedSearch {
    pub name: String,
    pub pattern: String,
    #[serde(default)]
    pub options: SearchOptions,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Highlighter {
    pub pattern: String,
    pub regex: bool,
    pub case_sensitive: bool,
    /// Colour the whole line instead of only the matching text.
    pub whole_line: bool,
    /// Colours as `#RRGGBB`, or empty to keep the normal one.
    pub foreground: String,
    pub background: String,
}

impl Default for Highlighter {
    fn default() -> Self {
        Highlighter {
            pattern: String::new(),
            regex: true,
            case_sensitive: false,
            whole_line: true,
            foreground: String::new(),
            background: String::new(),
        }
    }
}

/// A file that was open when the program ended.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionFile {
    pub path: PathBuf,
    pub top_line: u64,
    pub follow: bool,
    /// Empty if the encoding is detected.
    pub encoding: String,
    pub search: String,
    pub marks: Vec<u64>,
    pub search_options: SearchOptions,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Empty for the default monospaced font.
    pub font: String,
    pub font_size: i32,
    pub theme: Theme,
    pub line_numbers: bool,
    pub hide_ansi: bool,
    pub restore_session: bool,
    /// How often open files are checked for changes.
    pub poll_ms: u64,
    /// 0 to choose automatically.
    pub search_threads: usize,
    pub window_size: (i32, i32),
    pub active_file: usize,
    pub recent_files: Vec<PathBuf>,
    pub search_history: Vec<String>,
    pub search: SearchOptions,
    pub saved_searches: Vec<SavedSearch>,
    pub highlighters: Vec<Highlighter>,
    pub session: Vec<SessionFile>,
}

impl Default for Settings {
    fn default() -> Self {
        let level = |pattern: &str, foreground: &str| Highlighter {
            pattern: pattern.into(),
            foreground: foreground.into(),
            case_sensitive: true,
            ..Default::default()
        };
        Settings {
            font: String::new(),
            font_size: 14,
            theme: Theme::Light,
            line_numbers: true,
            hide_ansi: true,
            restore_session: true,
            poll_ms: 500,
            search_threads: 0,
            window_size: (1100, 750),
            active_file: 0,
            recent_files: Vec::new(),
            search_history: Vec::new(),
            search: SearchOptions::default(),
            saved_searches: Vec::new(),
            highlighters: vec![
                level(r"\b(ERROR|FATAL|CRITICAL)\b", "#D7373F"),
                level(r"\bWARN(ING)?\b", "#B87503"),
            ],
            session: Vec::new(),
        }
    }
}

/// Puts `item` first, without duplicates and with a limited length.
fn remember<T: PartialEq>(list: &mut Vec<T>, item: T, limit: usize) {
    list.retain(|i| *i != item);
    list.insert(0, item);
    list.truncate(limit);
}

impl Settings {
    pub fn remember_file(&mut self, path: &Path) {
        // TOML can only store paths that are valid Unicode.
        if path.to_str().is_some() {
            remember(&mut self.recent_files, path.to_owned(), MAX_RECENT);
        }
    }

    pub fn remember_search(&mut self, pattern: &str) {
        remember(&mut self.search_history, pattern.to_owned(), MAX_HISTORY);
    }

    /// Reads the settings. A damaged file is renamed rather than overwritten,
    /// and the reason is returned with the default settings.
    pub fn load(path: &Path) -> (Self, Option<String>) {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Default::default(),
            Err(e) => return (Self::default(), Some(e.to_string())),
        };
        match toml::from_str(&text) {
            Ok(settings) => (Self::sanitize(settings), None),
            Err(e) => {
                let kept = path.with_extension("toml.broken");
                let _ = std::fs::rename(path, &kept);
                let message = format!("{}\n\nThe file was kept as {}", e.message(), kept.display());
                (Self::default(), Some(message))
            }
        }
    }

    fn sanitize(mut settings: Self) -> Self {
        settings.font_size = settings.font_size.clamp(6, 72);
        settings.poll_ms = settings.poll_ms.clamp(100, 60_000);
        settings.search_threads = settings.search_threads.min(64);
        settings
    }

    /// Writes the settings to a new file and then replaces the old one, so that
    /// a crash never leaves half a file.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        let text = toml::to_string_pretty(self).map_err(io::Error::other)?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let temporary = path.with_extension("toml.new");
        let mut file = std::fs::File::create(&temporary)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&temporary, path)
    }
}

/// Where the settings are kept: beside the program if there is a settings file
/// there already, or else in the user's configuration directory.
pub fn default_path() -> Option<PathBuf> {
    let portable = std::env::current_exe()
        .ok()
        .map(|exe| exe.with_file_name(FILE_NAME));
    if let Some(path) = portable.filter(|p| p.is_file()) {
        return Some(path);
    }
    let var = |name| {
        std::env::var_os(name)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    let base = if cfg!(windows) {
        var("APPDATA")
    } else if cfg!(target_os = "macos") {
        var("HOME").map(|home| home.join("Library/Application Support"))
    } else {
        var("XDG_CONFIG_HOME").or_else(|| var("HOME").map(|home| home.join(".config")))
    };
    base.map(|base| base.join("rlogg").join(FILE_NAME))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_survive_a_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("new/dir").join(FILE_NAME);
        let mut settings = Settings {
            theme: Theme::Dark,
            ..Default::default()
        };
        settings.remember_file(Path::new("C:\\logs\\app \"1\".log"));
        settings.remember_search(r#""錯誤" and not "\d+""#);
        settings.session.push(SessionFile {
            path: "/var/log/syslog".into(),
            marks: vec![1, 5_000_000_000],
            ..Default::default()
        });
        settings.saved_searches.push(SavedSearch {
            name: "Errors".into(),
            pattern: "error".into(),
            options: SearchOptions::default(),
        });
        settings.save(&path).unwrap();
        assert_eq!(Settings::load(&path), (settings, None));
    }

    #[test]
    fn unknown_and_missing_keys_are_fine() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        std::fs::write(&path, "font_size = 500\nfrom_the_future = true\n").unwrap();
        let (settings, problem) = Settings::load(&path);
        assert_eq!(problem, None);
        assert_eq!(settings.font_size, 72);
        assert_eq!(settings.highlighters, Settings::default().highlighters);
    }

    #[test]
    fn a_damaged_file_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        std::fs::write(&path, "font_size = [").unwrap();
        let (settings, problem) = Settings::load(&path);
        assert_eq!(settings, Settings::default());
        assert!(problem.unwrap().contains("rlogg.toml.broken"));
        assert!(dir.path().join("rlogg.toml.broken").exists());
    }

    #[test]
    fn a_missing_file_gives_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let loaded = Settings::load(&dir.path().join(FILE_NAME));
        assert_eq!(loaded, (Settings::default(), None));
    }

    #[test]
    fn histories_have_no_duplicates_and_a_limit() {
        let mut settings = Settings::default();
        for i in 0..100 {
            settings.remember_search(&format!("search {i}"));
        }
        settings.remember_search("search 80");
        assert_eq!(settings.search_history.len(), MAX_HISTORY);
        assert_eq!(settings.search_history[..2], ["search 80", "search 99"]);
    }

    #[test]
    fn default_highlighters_compile() {
        for h in Settings::default().highlighters {
            let options = SearchOptions {
                case_sensitive: h.case_sensitive,
                regex: h.regex,
                ..Default::default()
            };
            options.compile(&h.pattern).unwrap();
        }
    }
}

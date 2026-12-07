//! Comma/semicolon-separated positive and negative glob file masks (`*.rs, !*test*`).

use globset::{Glob, GlobBuilder, GlobSet, GlobSetBuilder};
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileMaskError {
    pub pattern: String,
    pub message: String,
}

impl std::fmt::Display for FileMaskError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.pattern.is_empty() {
            write!(f, "Invalid file mask: {}", self.message)
        } else {
            write!(f, "Invalid file mask '{}': {}", self.pattern, self.message)
        }
    }
}

impl std::error::Error for FileMaskError {}

fn build_glob(pattern: &str, display_pattern: &str) -> Result<Glob, FileMaskError> {
    GlobBuilder::new(pattern)
        .case_insensitive(cfg!(windows))
        .build()
        .map_err(|err| FileMaskError {
            pattern: display_pattern.to_string(),
            message: err.to_string(),
        })
}

#[derive(Debug, Clone)]
pub struct FileMaskFilter {
    positives: Option<GlobSet>,
    negatives: Option<GlobSet>,
}

impl FileMaskFilter {
    /// Parses comma-separated file masks like `*.rs, *.toml, !*test*, !*.min.js`.
    pub fn parse(mask: &str) -> Result<Self, FileMaskError> {
        let mut pos = GlobSetBuilder::new();
        let mut neg = GlobSetBuilder::new();
        let mut has_pos = false;
        let mut has_neg = false;

        for raw in mask.split([',', ';']) {
            let t = raw.trim();
            if t.is_empty() {
                continue;
            }
            if let Some(stripped) = t.strip_prefix('!') {
                let pat = stripped.trim();
                if pat.is_empty() {
                    return Err(FileMaskError {
                        pattern: t.to_string(),
                        message: "empty exclusion pattern after '!'".to_string(),
                    });
                }
                neg.add(build_glob(pat, t)?);
                has_neg = true;
            } else {
                pos.add(build_glob(t, t)?);
                has_pos = true;
            }
        }

        let positives = if has_pos {
            Some(pos.build().map_err(|err| FileMaskError {
                pattern: mask.to_string(),
                message: err.to_string(),
            })?)
        } else {
            None
        };
        let negatives = if has_neg {
            Some(neg.build().map_err(|err| FileMaskError {
                pattern: mask.to_string(),
                message: err.to_string(),
            })?)
        } else {
            None
        };

        Ok(Self {
            positives,
            negatives,
        })
    }

    #[cfg(test)]
    pub(crate) fn matches(&self, path: &Path) -> bool {
        self.matches_with_root(path, None)
    }

    /// Matches against the filename, workspace-relative `/`-separated path (when `project_root` is provided),
    /// and normalized full path so masks like `src/*.rs` and `!target/**` work reliably.
    pub(crate) fn matches_with_root(&self, path: &Path, project_root: Option<&Path>) -> bool {
        if self.positives.is_none() && self.negatives.is_none() {
            return true;
        }
        let name = path
            .file_name()
            .map_or_default(|s| s.to_string_lossy().into_owned());
        let norm = path.to_string_lossy().replace('\\', "/");
        let rel = project_root
            .and_then(|r| path.strip_prefix(r).ok())
            .map(|p| p.to_string_lossy().replace('\\', "/"));

        if let Some(ref neg) = self.negatives {
            if neg.is_match(&name)
                || neg.is_match(&norm)
                || rel.as_deref().is_some_and(|r| neg.is_match(r))
            {
                return false;
            }
        }
        if let Some(ref pos) = self.positives {
            return pos.is_match(&name)
                || pos.is_match(&norm)
                || rel.as_deref().is_some_and(|r| pos.is_match(r));
        }
        true
    }
}

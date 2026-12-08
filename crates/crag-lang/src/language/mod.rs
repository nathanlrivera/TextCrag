//! Language registry covering 42 built-in programming, shader, build, `DevOps`, schema,
//! and data/config languages and formats.

use std::ffi::OsStr;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LanguageId {
    // Core & Tier 1 Tree-sitter CST Languages
    Rust,
    CSharp,
    C,
    Cpp,
    Go,
    Java,
    Kotlin,
    Swift,
    Scala,
    Dart,
    Python,
    Ruby,
    JavaScript,
    TypeScript,
    Tsx,
    Php,
    Lua,
    Zig,
    Elixir,
    R,
    Hcl,
    Html,
    Css,
    Json,
    Bash,
    // Tier 2 & Dedicated Pure-Rust Structural Analyzers
    Sql,
    PowerShell,
    Shader,
    CMake,
    Makefile,
    Dockerfile,
    Protobuf,
    GraphQl,
    Batch,
    DiffPatch,
    Markdown,
    Xml,
    Yaml,
    Toml,
    IniConf,
    Csv,
    PlainLog,
}

#[derive(Debug, Clone, Copy)]
pub struct CommentTokens {
    pub line: &'static str,
}

#[derive(Debug, Clone, Copy)]
pub struct FileBadge {
    pub tag: &'static str,
    pub rgb: [u8; 3],
}

impl LanguageId {
    pub fn display_name(self) -> &'static str {
        match self {
            LanguageId::Rust => "Rust",
            LanguageId::CSharp => "C#",
            LanguageId::C => "C",
            LanguageId::Cpp => "C++",
            LanguageId::Go => "Go",
            LanguageId::Java => "Java",
            LanguageId::Kotlin => "Kotlin",
            LanguageId::Swift => "Swift",
            LanguageId::Scala => "Scala",
            LanguageId::Dart => "Dart",
            LanguageId::Python => "Python",
            LanguageId::Ruby => "Ruby",
            LanguageId::JavaScript => "JavaScript",
            LanguageId::TypeScript => "TypeScript",
            LanguageId::Tsx => "TSX",
            LanguageId::Php => "PHP",
            LanguageId::Lua => "Lua",
            LanguageId::Zig => "Zig",
            LanguageId::Elixir => "Elixir",
            LanguageId::R => "R",
            LanguageId::Hcl => "HCL / Terraform",
            LanguageId::Html => "HTML",
            LanguageId::Css => "CSS",
            LanguageId::Json => "JSON",
            LanguageId::Bash => "Shell / Bash",
            LanguageId::Sql => "SQL",
            LanguageId::PowerShell => "PowerShell",
            LanguageId::Shader => "Shader (HLSL / GLSL / WGSL)",
            LanguageId::CMake => "CMake",
            LanguageId::Makefile => "Makefile",
            LanguageId::Dockerfile => "Dockerfile",
            LanguageId::Protobuf => "Protocol Buffers",
            LanguageId::GraphQl => "GraphQL",
            LanguageId::Batch => "Batch / CMD",
            LanguageId::DiffPatch => "Diff / Patch",
            LanguageId::Markdown => "Markdown",
            LanguageId::Xml => "XML",
            LanguageId::Yaml => "YAML",
            LanguageId::Toml => "TOML",
            LanguageId::IniConf => "INI / Config",
            LanguageId::Csv => "CSV / TSV",
            LanguageId::PlainLog => "Plain Text / Log",
        }
    }

    pub fn all() -> &'static [LanguageId] {
        use LanguageId::{
            Bash, Batch, CMake, CSharp, Cpp, Css, Csv, Dart, DiffPatch, Dockerfile, Elixir, Go,
            GraphQl, Hcl, Html, IniConf, Java, JavaScript, Json, Kotlin, Lua, Makefile, Markdown,
            Php, PlainLog, PowerShell, Protobuf, Python, Ruby, Rust, Scala, Shader, Sql, Swift,
            Toml, Tsx, TypeScript, Xml, Yaml, Zig, C, R,
        };
        &[
            Rust, CSharp, C, Cpp, Go, Java, Kotlin, Swift, Scala, Dart, Python, Ruby, JavaScript,
            TypeScript, Tsx, Php, Lua, Zig, Elixir, R, Hcl, Html, Css, Json, Bash, Sql, PowerShell,
            Shader, CMake, Makefile, Dockerfile, Protobuf, GraphQl, Batch, DiffPatch, Markdown,
            Xml, Yaml, Toml, IniConf, Csv, PlainLog,
        ]
    }

    /// Looks up a language by its canonical [`Self::display_name`] (used for manual language
    /// overrides stored on buffers and persisted in Hot-Exit sessions).
    pub fn from_display_name(name: &str) -> Option<Self> {
        Self::all()
            .iter()
            .copied()
            .find(|lang| lang.display_name().eq_ignore_ascii_case(name.trim()))
    }

    pub fn badge(self) -> FileBadge {
        match self {
            LanguageId::Rust => FileBadge {
                tag: "RS",
                rgb: [222, 165, 132],
            },
            LanguageId::CSharp => FileBadge {
                tag: "C#",
                rgb: [146, 112, 214],
            },
            LanguageId::C => FileBadge {
                tag: "C",
                rgb: [110, 148, 198],
            },
            LanguageId::Cpp => FileBadge {
                tag: "C+",
                rgb: [100, 154, 210],
            },
            LanguageId::Go => FileBadge {
                tag: "GO",
                rgb: [0, 173, 216],
            },
            LanguageId::Java => FileBadge {
                tag: "JV",
                rgb: [232, 118, 38],
            },
            LanguageId::Kotlin => FileBadge {
                tag: "KT",
                rgb: [169, 123, 255],
            },
            LanguageId::Swift => FileBadge {
                tag: "SW",
                rgb: [240, 81, 56],
            },
            LanguageId::Scala => FileBadge {
                tag: "SC",
                rgb: [220, 50, 47],
            },
            LanguageId::Dart => FileBadge {
                tag: "DT",
                rgb: [1, 180, 210],
            },
            LanguageId::Python => FileBadge {
                tag: "PY",
                rgb: [95, 158, 209],
            },
            LanguageId::Ruby => FileBadge {
                tag: "RB",
                rgb: [204, 92, 92],
            },
            LanguageId::JavaScript => FileBadge {
                tag: "JS",
                rgb: [232, 191, 106],
            },
            LanguageId::TypeScript => FileBadge {
                tag: "TS",
                rgb: [74, 136, 199],
            },
            LanguageId::Tsx => FileBadge {
                tag: "TX",
                rgb: [97, 175, 239],
            },
            LanguageId::Php => FileBadge {
                tag: "PH",
                rgb: [136, 146, 191],
            },
            LanguageId::Lua => FileBadge {
                tag: "LU",
                rgb: [81, 160, 213],
            },
            LanguageId::Zig => FileBadge {
                tag: "ZG",
                rgb: [247, 164, 29],
            },
            LanguageId::Elixir => FileBadge {
                tag: "EX",
                rgb: [155, 114, 207],
            },
            LanguageId::R => FileBadge {
                tag: "R",
                rgb: [78, 142, 208],
            },
            LanguageId::Hcl => FileBadge {
                tag: "TF",
                rgb: [132, 79, 186],
            },
            LanguageId::Html => FileBadge {
                tag: "<>",
                rgb: [224, 122, 95],
            },
            LanguageId::Css => FileBadge {
                tag: "CS",
                rgb: [86, 156, 214],
            },
            LanguageId::Json => FileBadge {
                tag: "{}",
                rgb: [214, 184, 80],
            },
            LanguageId::Bash => FileBadge {
                tag: "$_",
                rgb: [78, 170, 37],
            },
            LanguageId::Sql => FileBadge {
                tag: "SQ",
                rgb: [102, 140, 200],
            },
            LanguageId::PowerShell => FileBadge {
                tag: "PS",
                rgb: [83, 145, 254],
            },
            LanguageId::Shader => FileBadge {
                tag: "SH",
                rgb: [92, 192, 190],
            },
            LanguageId::CMake => FileBadge {
                tag: "CM",
                rgb: [104, 179, 107],
            },
            LanguageId::Makefile => FileBadge {
                tag: "MK",
                rgb: [210, 142, 93],
            },
            LanguageId::Dockerfile => FileBadge {
                tag: "DK",
                rgb: [56, 151, 240],
            },
            LanguageId::Protobuf => FileBadge {
                tag: "PB",
                rgb: [122, 162, 247],
            },
            LanguageId::GraphQl => FileBadge {
                tag: "GQ",
                rgb: [225, 65, 152],
            },
            LanguageId::Batch => FileBadge {
                tag: "BT",
                rgb: [156, 175, 136],
            },
            LanguageId::DiffPatch => FileBadge {
                tag: "DF",
                rgb: [130, 180, 115],
            },
            LanguageId::Markdown => FileBadge {
                tag: "MD",
                rgb: [137, 180, 214],
            },
            LanguageId::Xml => FileBadge {
                tag: "XM",
                rgb: [212, 163, 96],
            },
            LanguageId::Yaml => FileBadge {
                tag: "YM",
                rgb: [196, 126, 172],
            },
            LanguageId::Toml => FileBadge {
                tag: "TM",
                rgb: [156, 163, 175],
            },
            LanguageId::IniConf => FileBadge {
                tag: "CF",
                rgb: [148, 155, 164],
            },
            LanguageId::Csv => FileBadge {
                tag: "TB",
                rgb: [106, 176, 116],
            },
            LanguageId::PlainLog => FileBadge {
                tag: "TXT",
                rgb: [140, 140, 140],
            },
        }
    }

    pub fn comments(self) -> CommentTokens {
        match self {
            LanguageId::Rust
            | LanguageId::CSharp
            | LanguageId::C
            | LanguageId::Cpp
            | LanguageId::Go
            | LanguageId::Java
            | LanguageId::Kotlin
            | LanguageId::Swift
            | LanguageId::Scala
            | LanguageId::Dart
            | LanguageId::JavaScript
            | LanguageId::TypeScript
            | LanguageId::Tsx
            | LanguageId::Php
            | LanguageId::Shader
            | LanguageId::Protobuf
            | LanguageId::Zig => CommentTokens { line: "//" },
            LanguageId::Css => CommentTokens { line: "/*" },
            LanguageId::Json => CommentTokens { line: "" },
            LanguageId::Lua | LanguageId::Sql => CommentTokens { line: "--" },
            LanguageId::Hcl
            | LanguageId::Ruby
            | LanguageId::Python
            | LanguageId::Elixir
            | LanguageId::R
            | LanguageId::Yaml
            | LanguageId::Toml
            | LanguageId::Bash
            | LanguageId::CMake
            | LanguageId::Makefile
            | LanguageId::Dockerfile
            | LanguageId::GraphQl
            | LanguageId::PowerShell
            | LanguageId::Csv
            | LanguageId::DiffPatch
            | LanguageId::PlainLog => CommentTokens { line: "#" },
            LanguageId::Batch => CommentTokens { line: "REM " },
            LanguageId::Html | LanguageId::Xml | LanguageId::Markdown => {
                CommentTokens { line: "<!--" }
            }
            LanguageId::IniConf => CommentTokens { line: ";" },
        }
    }

    pub fn from_fence_tag(tag: &str) -> Option<Self> {
        match tag.trim().to_ascii_lowercase().as_str() {
            "rs" | "rust" => Some(LanguageId::Rust),
            "cs" | "csharp" | "c#" => Some(LanguageId::CSharp),
            "c" => Some(LanguageId::C),
            "cpp" | "c++" | "cc" | "cxx" | "hpp" => Some(LanguageId::Cpp),
            "go" | "golang" => Some(LanguageId::Go),
            "java" => Some(LanguageId::Java),
            "kt" | "kts" | "kotlin" => Some(LanguageId::Kotlin),
            "swift" => Some(LanguageId::Swift),
            "scala" | "sbt" => Some(LanguageId::Scala),
            "dart" => Some(LanguageId::Dart),
            "py" | "python" | "python3" | "starlark" => Some(LanguageId::Python),
            "rb" | "ruby" => Some(LanguageId::Ruby),
            "js" | "javascript" | "jsx" | "mjs" | "cjs" => Some(LanguageId::JavaScript),
            "ts" | "typescript" | "mts" | "cts" => Some(LanguageId::TypeScript),
            "tsx" => Some(LanguageId::Tsx),
            "php" => Some(LanguageId::Php),
            "lua" | "luau" => Some(LanguageId::Lua),
            "zig" => Some(LanguageId::Zig),
            "ex" | "exs" | "elixir" | "heex" => Some(LanguageId::Elixir),
            "r" => Some(LanguageId::R),
            "hcl" | "tf" | "tfvars" | "terraform" => Some(LanguageId::Hcl),
            "html" | "htm" | "vue" | "svelte" | "astro" | "razor" => Some(LanguageId::Html),
            "css" | "scss" | "less" => Some(LanguageId::Css),
            "sql" | "postgres" | "tsql" | "mysql" => Some(LanguageId::Sql),
            "hlsl" | "glsl" | "wgsl" | "usf" | "ush" | "shader" => Some(LanguageId::Shader),
            "cmake" => Some(LanguageId::CMake),
            "make" | "makefile" => Some(LanguageId::Makefile),
            "docker" | "dockerfile" => Some(LanguageId::Dockerfile),
            "proto" | "protobuf" => Some(LanguageId::Protobuf),
            "graphql" | "gql" => Some(LanguageId::GraphQl),
            "bat" | "batch" | "cmd" => Some(LanguageId::Batch),
            "diff" | "patch" => Some(LanguageId::DiffPatch),
            "md" | "markdown" | "mdx" => Some(LanguageId::Markdown),
            "xml" | "svg" | "xaml" | "csproj" | "plist" => Some(LanguageId::Xml),
            "json" | "jsonc" | "json5" | "jsonl" => Some(LanguageId::Json),
            "yml" | "yaml" => Some(LanguageId::Yaml),
            "toml" => Some(LanguageId::Toml),
            "sh" | "bash" | "zsh" | "ksh" | "shell" => Some(LanguageId::Bash),
            "ps1" | "psm1" | "powershell" | "pwsh" => Some(LanguageId::PowerShell),
            "ini" | "conf" | "cfg" | "env" => Some(LanguageId::IniConf),
            "csv" | "tsv" => Some(LanguageId::Csv),
            _ => None,
        }
    }

    /// Detects language solely from a file's name or extension without inspecting buffer text.
    pub fn detect_from_path(path: &Path) -> Option<Self> {
        if let Some(name) = path.file_name().and_then(OsStr::to_str) {
            let lower = name.to_ascii_lowercase();
            match lower.as_str() {
                "gemfile" | "rakefile" | "guardfile" | "podfile" => return Some(LanguageId::Ruby),
                "cmakelists.txt" => return Some(LanguageId::CMake),
                "makefile" | "gnumakefile" | "justfile" => return Some(LanguageId::Makefile),
                "dockerfile" | "containerfile" => return Some(LanguageId::Dockerfile),
                "sconstruct" | "sconscript" | "build" | "build.bazel" | "workspace"
                | "workspace.bazel" | "pipfile" => return Some(LanguageId::Python),
                ".bashrc" | ".zshrc" | ".profile" | ".bash_profile" => {
                    return Some(LanguageId::Bash);
                }
                "go.mod" | "go.work" | ".gitignore" | ".editorconfig" | ".env" | "hosts"
                | ".gitconfig" | ".npmrc" | ".yarnrc" | ".dockerignore" | ".prettierignore"
                | ".eslintignore" => {
                    return Some(LanguageId::IniConf);
                }
                "tsconfig.json" | "jsconfig.json" | ".prettierrc" | ".eslintrc" | ".babelrc" => {
                    return Some(LanguageId::Json)
                }
                "cargo.lock" => return Some(LanguageId::Toml),
                _ => {}
            }
            if lower.starts_with("dockerfile.") || lower.starts_with("containerfile.") {
                return Some(LanguageId::Dockerfile);
            }
            if lower.starts_with(".env.") {
                return Some(LanguageId::IniConf);
            }
        }
        if let Some(ext) = path.extension().and_then(OsStr::to_str) {
            return match ext.to_ascii_lowercase().as_str() {
                "rs" => Some(LanguageId::Rust),
                "cs" | "csx" => Some(LanguageId::CSharp),
                "c" | "h" => Some(LanguageId::C),
                "cpp" | "cc" | "cxx" | "hpp" | "hh" | "hxx" | "inl" | "ipp" | "tpp" | "ino" => {
                    Some(LanguageId::Cpp)
                }
                "go" => Some(LanguageId::Go),
                "java" => Some(LanguageId::Java),
                "kt" | "kts" => Some(LanguageId::Kotlin),
                "swift" => Some(LanguageId::Swift),
                "scala" | "sbt" | "sc" => Some(LanguageId::Scala),
                "dart" => Some(LanguageId::Dart),
                "py" | "pyi" | "pyw" | "pyx" | "pxd" | "bzl" | "buck" | "tac" => {
                    Some(LanguageId::Python)
                }
                "rb" | "rake" | "gemspec" | "erb" => Some(LanguageId::Ruby),
                "js" | "mjs" | "cjs" | "jsx" => Some(LanguageId::JavaScript),
                "ts" | "mts" | "cts" => Some(LanguageId::TypeScript),
                "tsx" => Some(LanguageId::Tsx),
                "php" | "phtml" => Some(LanguageId::Php),
                "lua" | "luau" => Some(LanguageId::Lua),
                "zig" | "zon" => Some(LanguageId::Zig),
                "ex" | "exs" | "heex" => Some(LanguageId::Elixir),
                "r" => Some(LanguageId::R),
                "tf" | "tfvars" | "hcl" | "nomad" => Some(LanguageId::Hcl),
                "html" | "htm" | "xhtml" | "vue" | "svelte" | "astro" | "razor" | "cshtml"
                | "hbs" | "mustache" | "ejs" | "twig" => Some(LanguageId::Html),
                "css" | "scss" | "less" => Some(LanguageId::Css),
                "sql" | "ddl" | "dml" => Some(LanguageId::Sql),
                "hlsl" | "hlsli" | "fx" | "fxh" | "ush" | "usf" | "glsl" | "vert" | "frag"
                | "comp" | "geom" | "tesc" | "tese" | "wgsl" | "shader" | "cginc" => {
                    Some(LanguageId::Shader)
                }
                "cmake" => Some(LanguageId::CMake),
                "mk" | "mak" => Some(LanguageId::Makefile),
                "dockerfile" | "containerfile" => Some(LanguageId::Dockerfile),
                "proto" => Some(LanguageId::Protobuf),
                "graphql" | "gql" | "graphqls" => Some(LanguageId::GraphQl),
                "bat" | "cmd" => Some(LanguageId::Batch),
                "diff" | "patch" => Some(LanguageId::DiffPatch),
                "md" | "markdown" | "mdx" | "rmd" => Some(LanguageId::Markdown),
                "xml" | "xsd" | "xsl" | "xslt" | "svg" | "csproj" | "vbproj" | "fsproj"
                | "vcxproj" | "filters" | "props" | "targets" | "config" | "xaml" | "plist"
                | "pom" => Some(LanguageId::Xml),
                "json" | "jsonc" | "json5" | "jsonl" | "uproject" | "uplugin" | "gltf"
                | "webmanifest" => Some(LanguageId::Json),
                "yml" | "yaml" => Some(LanguageId::Yaml),
                "toml" => Some(LanguageId::Toml),
                "sh" | "bash" | "zsh" | "ksh" => Some(LanguageId::Bash),
                "ps1" | "psm1" | "psd1" => Some(LanguageId::PowerShell),
                "ini" | "conf" | "cfg" | "env" | "properties" | "service" | "unit" | "sln" => {
                    Some(LanguageId::IniConf)
                }
                "csv" | "tsv" => Some(LanguageId::Csv),
                "log" | "txt" => Some(LanguageId::PlainLog),
                _ => None,
            };
        }
        None
    }

    pub fn detect(path: Option<&Path>, first_line: &str) -> Self {
        if let Some(lang) = path.and_then(Self::detect_from_path) {
            return lang;
        }

        // Shebang & header detection
        let fl = first_line.trim();
        if let Some(rest) = fl.strip_prefix("#!") {
            if let Some(lang) = detect_shebang_interpreter(rest) {
                return lang;
            }
        }
        if fl.starts_with("<?xml") {
            return LanguageId::Xml;
        }
        if fl.starts_with("<?php") {
            return LanguageId::Php;
        }
        if fl.starts_with("diff --git ") {
            return LanguageId::DiffPatch;
        }
        LanguageId::PlainLog
    }
}

fn matches_versioned_interpreter(interp: &str, base: &str) -> bool {
    interp == base
        || interp
            .strip_prefix(base)
            .is_some_and(|suffix| suffix.starts_with(|c: char| c.is_ascii_digit() || c == '.'))
}

fn detect_shebang_interpreter(after_shebang: &str) -> Option<LanguageId> {
    let mut tokens = after_shebang.split_whitespace();
    let first = tokens.next()?;
    let raw_base = first.rsplit(['/', '\\']).next().unwrap_or(first);
    let first_low = raw_base.to_ascii_lowercase();
    let first_base = first_low.strip_suffix(".exe").unwrap_or(&first_low);

    let interp_token = if first_base == "env" {
        tokens.find(|tok| !tok.starts_with('-') && !tok.contains('='))?
    } else {
        first
    };
    let interp_raw = interp_token
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(interp_token);
    let interp_low = interp_raw.to_ascii_lowercase();
    let interp = interp_low.strip_suffix(".exe").unwrap_or(&interp_low);

    if interp == "uv" || interp == "pythonw" || matches_versioned_interpreter(interp, "python") {
        return Some(LanguageId::Python);
    }
    if matches_versioned_interpreter(interp, "ruby") {
        return Some(LanguageId::Ruby);
    }
    if matches!(interp, "node" | "nodejs") {
        return Some(LanguageId::JavaScript);
    }
    if matches!(interp, "pwsh" | "powershell") {
        return Some(LanguageId::PowerShell);
    }
    if interp == "luajit" || matches_versioned_interpreter(interp, "lua") {
        return Some(LanguageId::Lua);
    }
    if matches_versioned_interpreter(interp, "php") {
        return Some(LanguageId::Php);
    }
    if interp == "elixir" {
        return Some(LanguageId::Elixir);
    }
    if interp == "rscript" {
        return Some(LanguageId::R);
    }
    if matches!(
        interp,
        "sh" | "bash" | "zsh" | "dash" | "ash" | "ksh" | "mksh"
    ) {
        return Some(LanguageId::Bash);
    }
    None
}

#[cfg(test)]
mod tests;

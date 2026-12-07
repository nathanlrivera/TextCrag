//! Dedicated pure-Rust structural engines for XML, SQL, Markdown (with fenced code injection!),
//! YAML, TOML, INI/Conf, `PowerShell`, Shaders (HLSL/USF/GLSL/WGSL), `CMake`, Makefile, Dockerfile,
//! Protocol Buffers, `GraphQL`, Batch/CMD, Diff/Patch, CSV/TSV (rainbow columns), and `PlainLog`.

mod build_files;
mod config_formats;
mod idl_and_query;
mod markdown;
mod scanner;
mod shader;
mod shell_and_data;
mod xml;

use crate::treesitter_engine::normalize_line_spans;
use crag_lang::{extract_region_folds, LanguageId, SyntaxSnapshot};
use std::sync::Arc;

use build_files::{analyze_batch, analyze_cmake, analyze_dockerfile, analyze_makefile};
use config_formats::{analyze_ini, analyze_toml, analyze_yaml};
use idl_and_query::{analyze_graphql, analyze_protobuf, analyze_sql};
use markdown::analyze_markdown;
use shader::analyze_shader;
use shell_and_data::{analyze_csv, analyze_diff_patch, analyze_log, analyze_powershell};
use xml::analyze_xml;

pub(crate) fn analyze_custom(lang: LanguageId, text: &str, version: u64) -> SyntaxSnapshot {
    let mut snap = match lang {
        LanguageId::Shader => analyze_shader(text, version),
        LanguageId::CMake => analyze_cmake(text, version),
        LanguageId::Makefile => analyze_makefile(text, version),
        LanguageId::Dockerfile => analyze_dockerfile(text, version),
        LanguageId::Protobuf => analyze_protobuf(text, version),
        LanguageId::GraphQl => analyze_graphql(text, version),
        LanguageId::Batch => analyze_batch(text, version),
        LanguageId::DiffPatch => analyze_diff_patch(text, version),
        LanguageId::Xml => analyze_xml(text, version),
        LanguageId::Sql => analyze_sql(text, version),
        LanguageId::Markdown => analyze_markdown(text, version),
        LanguageId::Yaml => analyze_yaml(text, version),
        LanguageId::Toml => analyze_toml(text, version),
        LanguageId::PowerShell => analyze_powershell(text, version),
        LanguageId::IniConf => analyze_ini(text, version),
        LanguageId::Csv => analyze_csv(text, version),
        LanguageId::PlainLog => analyze_log(text, version),
        _ => {
            let mut s = analyze_log(text, version);
            s.language = lang;
            s
        }
    };
    extract_region_folds(text, &mut snap.folds);
    snap.folds.sort_by_key(|f| (f.start_line, f.end_line));
    snap.folds.dedup_by_key(|f| f.start_line);
    for spans in &mut snap.lines {
        if !spans.is_empty() {
            normalize_line_spans(Arc::make_mut(spans));
        }
    }
    snap.is_analyzed = true;
    snap
}

#[cfg(test)]
mod tests;

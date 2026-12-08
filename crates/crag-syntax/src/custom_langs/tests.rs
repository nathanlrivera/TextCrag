use super::*;
use crag_lang::{FoldKind, TokenKind};

fn has_token(snap: &SyntaxSnapshot, kind: TokenKind) -> bool {
    snap.lines.iter().any(|l| l.iter().any(|s| s.kind == kind))
}

fn line_has(snap: &SyntaxSnapshot, line: usize, kind: TokenKind) -> bool {
    snap.lines[line].iter().any(|s| s.kind == kind)
}

#[test]
fn analyze_custom_fallback_and_regions() {
    let src = "// region Colors\nINFO color = #FF8800\n// endregion\n";
    let snap = analyze_custom(LanguageId::Rust, src, 7);
    assert_eq!(snap.language, LanguageId::Rust);
    assert_eq!(snap.buffer_version, 7);
    assert!(snap.folds.iter().any(|f| f.kind == FoldKind::Region));
    assert!(line_has(&snap, 1, TokenKind::LogInfo));
}

#[test]
fn shader_analyzer_covers_hlsl_glsl_wgsl_comments_folds_and_outline() {
    let src = "\
#include \"Common.ush\"
#define SCALE 2.0
/* multi-line
   block comment
   end */
struct VSOut {
    float4 Pos : SV_Position;
    float2 UV : TEXCOORD0;
    float4 Col : COLOR0;
};
cbuffer Globals {
    float4x4 ViewProj;
};
float4 ProtoOnly(float x);
@vertex
fn vs_main() {
    let ok = true;
    /* inline */ let s = \"a\\\"b\";
    let u = \"unclosed
}
float4 MainPS(VSOut inp) : SV_Target {
    if (false) { return float4(0.0, 0.0, 0.0, 1.0); }
    float d = dot(inp.UV, float2(1.0, 0x10)); // line comment
    return inp.Col;
}
}
/* unclosed block
";
    let snap = analyze_custom(LanguageId::Shader, src, 1);
    assert!(line_has(&snap, 0, TokenKind::Annotation));
    assert!(has_token(&snap, TokenKind::Comment));
    assert!(has_token(&snap, TokenKind::String));
    assert!(has_token(&snap, TokenKind::Number));
    assert!(has_token(&snap, TokenKind::Boolean));
    assert!(has_token(&snap, TokenKind::Keyword));
    assert!(has_token(&snap, TokenKind::Type));
    assert!(has_token(&snap, TokenKind::Annotation));
    assert!(has_token(&snap, TokenKind::FunctionDecl));
    assert!(!snap.folds.is_empty());
    assert!(!snap.ast_ranges.is_empty());
}

#[test]
fn cmake_analyzer_covers_blocks_outline_vars_strings_and_keywords() {
    let src = "\
# build config
project(\"TextCrag\")
add_library(core STATIC src/core.cpp)
add_executable(app main.cpp)
function(setup_target name)
    target_link_libraries(${name} PUBLIC core)
    if(TRUE)
        message(STATUS \"hello \\\"${name}\\\"\")
    elseif (OFF)
        set(UNCLOSED \"oops)
        set(BADVAR ${UNCLOSED)
    endif()
endfunction()
macro(helper m)
    foreach(x IN LISTS m)
        while(ON)
        endwhile()
    endforeach()
endmacro()
endif()
";
    let snap = analyze_custom(LanguageId::CMake, src, 1);
    assert!(line_has(&snap, 0, TokenKind::Comment));
    assert!(has_token(&snap, TokenKind::Keyword));
    assert!(has_token(&snap, TokenKind::String));
    assert!(has_token(&snap, TokenKind::Field));
    assert!(has_token(&snap, TokenKind::Constant));
    assert!(snap.folds.len() >= 4);
}

#[test]
fn makefile_analyzer_covers_targets_vars_recipes_strings_and_expansions() {
    let src = "\
# top comment

CC := gcc
CFLAGS ?= -O2
LDFLAGS += -lm
PLAIN = \"quoted\" 'single' # inline comment
.PHONY: build clean
build: main.o
\t$(CC) ${CFLAGS} -o $@ $<
    echo \"unclosed
    echo $(UNCLOSED $
";
    let snap = analyze_custom(LanguageId::Makefile, src, 1);
    assert!(line_has(&snap, 0, TokenKind::Comment));
    assert!(snap.lines[1].is_empty());
    assert!(line_has(&snap, 2, TokenKind::Field));
    assert!(line_has(&snap, 3, TokenKind::Field));
    assert!(line_has(&snap, 4, TokenKind::Field));
    assert!(line_has(&snap, 5, TokenKind::String));
    assert!(line_has(&snap, 5, TokenKind::Comment));
    assert!(line_has(&snap, 6, TokenKind::Annotation));
    assert!(line_has(&snap, 7, TokenKind::FunctionDecl));
    assert!(line_has(&snap, 8, TokenKind::Constant));
}

#[test]
fn dockerfile_analyzer_covers_instructions_stages_flags_vars_and_strings() {
    let src = "\
# multi-stage build

FROM rust:1.85 AS builder
ARG TARGET=release
ENV RUST_LOG=\"info\\\"ok\" SINGLE='val'
WORKDIR /app
COPY --from=builder --chown=1000:1000 . .
RUN echo ${TARGET} $RUST_LOG \\
    && echo 'unclosed ${BROKEN
EXPOSE 8080
CMD [\"/app/bin\"]
";
    let snap = analyze_custom(LanguageId::Dockerfile, src, 1);
    assert!(line_has(&snap, 0, TokenKind::Comment));
    assert!(snap.lines[1].is_empty());
    assert!(line_has(&snap, 2, TokenKind::Keyword));
    assert!(line_has(&snap, 4, TokenKind::String));
    assert!(line_has(&snap, 6, TokenKind::Annotation));
    assert!(line_has(&snap, 7, TokenKind::Field));
}

#[test]
fn protobuf_analyzer_covers_outline_comments_folds_types_and_literals() {
    let src = "\
syntax = \"proto3\";
package demo;
/* multi-line
   comment
   message Ignored {}
*/
// service AlsoIgnored {}
enum Status {
    UNKNOWN = 0;
}
message PingRequest {
    /* inline */ int32 id = 1;
    string note = 2; // comment
    bool active = true;
    double ratio = 3.14;
    Status status = 5;
    string esc = \"a\\\"b\";
    string unclosed = 'oops
}
service Greeter {
    rpc SayHello(PingRequest) returns (PingRequest) {}
}
}
/* unclosed
";
    let snap = analyze_custom(LanguageId::Protobuf, src, 1);
    assert!(has_token(&snap, TokenKind::Comment));
    assert!(has_token(&snap, TokenKind::String));
    assert!(has_token(&snap, TokenKind::Number));
    assert!(has_token(&snap, TokenKind::Boolean));
    assert!(has_token(&snap, TokenKind::Keyword));
    assert!(has_token(&snap, TokenKind::Type));
    assert!(has_token(&snap, TokenKind::Class));
    assert!(snap.folds.len() >= 3);
    assert!(snap.ast_ranges.len() >= 3);
}

#[test]
fn graphql_analyzer_covers_schema_operations_directives_vars_and_folds() {
    let src = "\
# type CommentedOut {}
interface Node {
    id: ID!
}
enum Role { ADMIN }
input UserFilter {
    limit: Int = 10
    score: Float = 2.5
    active: Boolean = true
    deleted: Boolean = null
}
type User implements Node @auth {
    id: ID!
    name: String! # inline comment
    note: String = \"hi \\\"there\\\"\"
    broken: String = \"unclosed
}
query GetUser($id: ID!) {
    user(id: $id) { ...UserFields }
}
mutation DeleteUser($id: ID!) { delete(id: $id) }
subscription OnUser { userAdded { id } }
fragment UserFields on User { id name }
}
";
    let snap = analyze_custom(LanguageId::GraphQl, src, 1);
    assert!(has_token(&snap, TokenKind::Comment));
    assert!(has_token(&snap, TokenKind::String));
    assert!(has_token(&snap, TokenKind::Annotation));
    assert!(has_token(&snap, TokenKind::Field));
    assert!(has_token(&snap, TokenKind::Number));
    assert!(has_token(&snap, TokenKind::Boolean));
    assert!(has_token(&snap, TokenKind::Keyword));
    assert!(has_token(&snap, TokenKind::Type));
    assert!(has_token(&snap, TokenKind::Class));
    assert!(snap.folds.len() >= 4);
}

#[test]
fn batch_analyzer_covers_comments_labels_vars_strings_and_keywords() {
    let src = "\
@echo off

:: double-colon comment
REM standalone next:
REM
rem lowercase comment
:build_step
setlocal
set NAME=TextCrag
echo \"hi %NAME%\" !DELAYED! %~dp0 %1 %%i
if not exist \"%NAME%\" goto build_step
echo \"unclosed %UNCLOSED %
";
    let snap = analyze_custom(LanguageId::Batch, src, 1);
    assert!(line_has(&snap, 0, TokenKind::Keyword));
    assert!(snap.lines[1].is_empty());
    assert!(line_has(&snap, 2, TokenKind::Comment));
    assert!(line_has(&snap, 3, TokenKind::Comment));
    assert!(line_has(&snap, 4, TokenKind::Comment));
    assert!(line_has(&snap, 5, TokenKind::Comment));
    assert!(line_has(&snap, 6, TokenKind::FunctionDecl));
    assert!(line_has(&snap, 9, TokenKind::String));
    assert!(line_has(&snap, 9, TokenKind::Field));
}

#[test]
fn diff_patch_analyzer_covers_git_and_index_headers_hunks_and_folds() {
    let src = "\
diff --git a/src/a.rs b/src/a.rs
index 111111..222222 100644
--- a/src/a.rs
+++ b/src/a.rs
@@ -1,3 +1,3 @@
 context
-old line
+new line

Index: src/b.rs
--- src/b.rs
+++ src/b.rs
@@ -1 +1 @@
-x
+y
";
    let snap = analyze_custom(LanguageId::DiffPatch, src, 1);
    assert!(line_has(&snap, 0, TokenKind::Heading));
    assert!(line_has(&snap, 1, TokenKind::Keyword));
    assert!(line_has(&snap, 2, TokenKind::Keyword));
    assert!(line_has(&snap, 3, TokenKind::Keyword));
    assert!(line_has(&snap, 4, TokenKind::Annotation));
    assert!(snap.lines[5].is_empty());
    assert!(line_has(&snap, 6, TokenKind::Error));
    assert!(line_has(&snap, 7, TokenKind::String));
    assert!(snap.lines[8].is_empty());
    assert!(line_has(&snap, 9, TokenKind::Heading));

    assert_eq!(snap.folds.len(), 2);
    assert_eq!((snap.folds[0].start_line, snap.folds[0].end_line), (0, 8));
    assert_eq!((snap.folds[1].start_line, snap.folds[1].end_line), (9, 15));
}

#[test]
fn xml_analyzer_covers_comments_pi_tags_folds_outline_and_diagnostics() {
    let src = "\
<?xml version=\"1.0\"?>
<!DOCTYPE root>
<!-- inline -->
<!-- multi-line
     comment
     end -->
<root xmlns:x='http://example.com' data-id=\"1\">
  <lvl1>
    <lvl2>
      <lvl3_deep>inner</lvl3_deep>
      <self-close k=\"v\" />
    </lvl2>
  </lvl1>
  <bad></wrong>
</root>
</orphan>
<日本語 attr=\"unclosed
<!-- unclosed
";
    let snap = analyze_custom(LanguageId::Xml, src, 1);
    assert!(line_has(&snap, 0, TokenKind::Annotation));
    assert!(line_has(&snap, 1, TokenKind::Annotation));
    assert!(line_has(&snap, 2, TokenKind::Comment));
    assert!(line_has(&snap, 4, TokenKind::Comment));
    assert!(line_has(&snap, 6, TokenKind::Tag));
    assert!(line_has(&snap, 6, TokenKind::Attribute));
    assert!(line_has(&snap, 6, TokenKind::String));

    assert!(!snap.folds.is_empty());
    assert!(!snap.ast_ranges.is_empty());
}

#[test]
fn sql_analyzer_covers_statements_comments_strings_folds_and_functions() {
    let src = "\
/* multi-line comment
SELECT ignored_from_comment FROM ghost;
*/
-- line comment
WITH cte AS (
    SELECT COUNT(*) AS \"total\"\"cnt\", COALESCE(name, 'it''s')
    FROM users
    WHERE score >= 42.5
)
BEGIN
    CASE
        WHEN 1 = 1 THEN 'ok'
    END
    INSERT INTO audit VALUES (1, 'unclosed
    UPDATE users SET active = TRUE;
    DELETE FROM temp;
    CREATE TABLE t (id INT);
    ALTER TABLE t ADD COLUMN x TEXT;
END
END
/* unclosed
";
    let snap = analyze_custom(LanguageId::Sql, src, 1);
    assert!(line_has(&snap, 0, TokenKind::Comment));
    assert!(line_has(&snap, 3, TokenKind::Comment));
    assert!(has_token(&snap, TokenKind::Keyword));
    assert!(has_token(&snap, TokenKind::FunctionDecl));
    assert!(has_token(&snap, TokenKind::String));
    assert!(has_token(&snap, TokenKind::Field));
    assert!(has_token(&snap, TokenKind::Number));

    assert!(snap.folds.iter().any(|f| f.placeholder == "... END"));
}

#[test]
fn markdown_analyzer_covers_headings_fences_injection_inline_and_folds() {
    let src = "\
# Top Heading
Intro text with `inline` and `unclosed
> A blockquote line
## Sub Heading
**bold text** and **unclosed
#NotAHeading
####### SevenHashes
```rust
pub fn injected() { let x = 1; }
```
~~~sql
SELECT id FROM items;
~~~
```unknown_lang
plain body
```
```rust
```
# Second Top
Body
```python
def unclosed_fence(): pass
";
    let snap = analyze_custom(LanguageId::Markdown, src, 1);
    // Headings
    assert!(line_has(&snap, 0, TokenKind::Heading));
    assert!(line_has(&snap, 3, TokenKind::Heading));

    // Blockquote, inline code, bold + regression for unclosed `**unclosed`
    assert!(line_has(&snap, 2, TokenKind::DocComment));
    assert!(line_has(&snap, 1, TokenKind::String));
    let line4_len = "**bold text** and **unclosed".chars().count();
    assert!(snap.lines[4]
        .iter()
        .any(|s| s.kind == TokenKind::Keyword && s.end_col == line4_len));

    // Tree-sitter injection (`rust` on line 8) & custom injection (`sql` on line 11)
    assert!(line_has(&snap, 8, TokenKind::Keyword));
    assert!(line_has(&snap, 11, TokenKind::Keyword));
    // Unknown fence tag stays TokenKind::String
    assert!(line_has(&snap, 14, TokenKind::String));
    // Heading & fence folds
    assert!(snap.folds.iter().any(|f| f.start_line == 0));
    assert!(snap.folds.iter().any(|f| f.placeholder == "```rust ...```"));
    assert!(snap.folds.iter().any(|f| f.placeholder == "```sql ...```"));
}

#[test]
fn yaml_analyzer_covers_nesting_block_scalars_types_comments_and_eof_folds() {
    let src = "\
# config file

server:
  host: localhost
  port: 8080
  tls:
    deep_section:
      enabled: true
      ratio: 3.14
      extra: null
  notes: |
    first line
    second line
database:
  driver: postgres
  items:
    - one
    - two
";
    let snap = analyze_custom(LanguageId::Yaml, src, 1);
    assert!(line_has(&snap, 0, TokenKind::Comment));
    assert!(snap.lines[1].is_empty());
    assert!(line_has(&snap, 3, TokenKind::JsonKey));
    assert!(line_has(&snap, 3, TokenKind::String));
    assert!(line_has(&snap, 4, TokenKind::Number));
    assert!(line_has(&snap, 7, TokenKind::Boolean));
    assert!(line_has(&snap, 8, TokenKind::Number));
    assert!(line_has(&snap, 9, TokenKind::Boolean));
    assert!(line_has(&snap, 10, TokenKind::Keyword));

    // Both dedent-closed (`server`, `tls`, `notes`) AND EOF-closed (`database`, `items`) folds
    assert!(snap.folds.iter().any(|f| f.start_line == 2));
    assert!(snap.folds.iter().any(|f| f.start_line == 10));
    assert!(snap
        .folds
        .iter()
        .any(|f| f.start_line == 13 && f.end_line == 17));
}

#[test]
fn toml_analyzer_covers_sections_eof_folds_value_kinds_and_diagnostics() {
    let valid = "\
# Cargo manifest

[package]
name = \"textcrag\"
literal = 'raw'
publish = false
edition = 2021
tags = [\"editor\"]

[[bin]]
name = \"crag\"
enabled = true
";
    let snap = analyze_custom(LanguageId::Toml, valid, 1);
    assert!(line_has(&snap, 0, TokenKind::Comment));
    assert!(line_has(&snap, 2, TokenKind::Heading));
    assert!(line_has(&snap, 3, TokenKind::JsonKey));
    assert!(line_has(&snap, 3, TokenKind::String));
    assert!(line_has(&snap, 4, TokenKind::String));
    assert!(line_has(&snap, 5, TokenKind::Boolean));
    assert!(line_has(&snap, 6, TokenKind::Number));
    assert!(line_has(&snap, 7, TokenKind::Normal));
    // Both `[package]` (closed by `[[bin]]`) AND `[[bin]]` (closed at EOF) fold!
    assert_eq!(snap.folds.len(), 2);
    assert_eq!((snap.folds[0].start_line, snap.folds[0].end_line), (2, 8));
    assert_eq!((snap.folds[1].start_line, snap.folds[1].end_line), (9, 11));

    // Multiline array entries (e.g. Cargo.lock `dependencies = [...]`) highlight strings/numbers/booleans/comments
    let lock_snippet = "\
[[package]]
name = \"crag-syntax\"
dependencies = [
 \"rayon\", # removed
 42,
 true,
]
";
    let lock_snap = analyze_custom(LanguageId::Toml, lock_snippet, 1);
    assert!(line_has(&lock_snap, 3, TokenKind::String));
    assert!(line_has(&lock_snap, 3, TokenKind::Comment));
    assert!(line_has(&lock_snap, 4, TokenKind::Number));
    assert!(line_has(&lock_snap, 5, TokenKind::Boolean));
}

#[test]
fn powershell_analyzer_covers_comments_vars_strings_keywords_functions_and_cmdlets() {
    let src = "\
# PowerShell script
function Get-Crag($Path) {
    param([string]$env:HOME)
    $msg = \"hello `\"world`\"\"
    $raw = 'single'
    $bad = \"unclosed
    if ($msg) { Write-Host $msg } else { return }
}
function { }
";
    let snap = analyze_custom(LanguageId::PowerShell, src, 1);
    assert!(line_has(&snap, 0, TokenKind::Comment));
    assert!(line_has(&snap, 1, TokenKind::Keyword));
    assert!(line_has(&snap, 2, TokenKind::Field));
    assert!(line_has(&snap, 3, TokenKind::String));
    assert!(line_has(&snap, 4, TokenKind::String));
    assert!(line_has(&snap, 6, TokenKind::FunctionDecl));
}

#[test]
fn ini_analyzer_covers_comments_sections_and_key_values() {
    let src = "\
# hash comment
; semicolon comment
// slash comment
[database]
host = 127.0.0.1
bare_line_without_equals
";
    let snap = analyze_custom(LanguageId::IniConf, src, 1);
    assert!(line_has(&snap, 0, TokenKind::Comment));
    assert!(line_has(&snap, 1, TokenKind::Comment));
    assert!(line_has(&snap, 2, TokenKind::Comment));
    assert!(line_has(&snap, 3, TokenKind::Heading));
    assert!(line_has(&snap, 4, TokenKind::JsonKey));
    assert!(line_has(&snap, 4, TokenKind::String));
    assert!(snap.lines[5].is_empty());
}

#[test]
fn csv_analyzer_covers_comma_tab_pipe_quotes_and_rainbow_wrap() {
    // Comma CSV with 7 columns (wraps 6-color palette), quoted comma, trailing comma, empty line
    let csv = "c0,c1,c2,c3,c4,c5,c6\n\"a,b\",x,y,z,w,v,\n\n";
    let snap = analyze_custom(LanguageId::Csv, csv, 1);
    assert_eq!(snap.lines[0].len(), 7);
    assert_eq!(snap.lines[0][0].kind, TokenKind::CsvCol0);
    assert_eq!(snap.lines[0][5].kind, TokenKind::CsvCol5);
    assert_eq!(snap.lines[0][6].kind, TokenKind::CsvCol0);
    assert_eq!(snap.lines[1][0].end_col, 5); // `"a,b"` kept intact as one column
    assert!(snap.lines[2].is_empty());

    // Tab-delimited TSV auto-detection
    let tsv = "a\tb\tc\n1\t2\t3\n";
    let tsv_snap = analyze_custom(LanguageId::Csv, tsv, 1);
    assert_eq!(tsv_snap.lines[0].len(), 3);
    assert_eq!(tsv_snap.lines[0][1].kind, TokenKind::CsvCol1);

    // Pipe-delimited auto-detection
    let psv = "a|b|c\n1|2|3\n";
    let psv_snap = analyze_custom(LanguageId::Csv, psv, 1);
    assert_eq!(psv_snap.lines[0].len(), 3);
    assert_eq!(psv_snap.lines[0][2].kind, TokenKind::CsvCol2);
}

#[test]
fn log_analyzer_covers_severities_case_insensitivity_and_plain_lines() {
    let src = "\
2026-12-01 info server started
2026-12-01 WARN disk 85%
2026-12-01 error failed
2026-12-01 FATAL crash
2026-12-01 panic thread died
2026-12-01 CRITICAL halt
2026-12-01 DEBUG verbose

";
    let snap = analyze_custom(LanguageId::PlainLog, src, 1);
    assert!(line_has(&snap, 0, TokenKind::LogInfo));
    assert!(line_has(&snap, 1, TokenKind::LogWarn));
    assert!(line_has(&snap, 2, TokenKind::Error));
    assert!(line_has(&snap, 3, TokenKind::Error));
    assert!(line_has(&snap, 4, TokenKind::Error));
    assert!(line_has(&snap, 5, TokenKind::Error));
    assert!(snap.lines[6].is_empty());
    assert!(snap.lines[7].is_empty());
}

#[test]
fn all_custom_analyzers_handle_empty_utf8_and_crlf_without_panicking() {
    let custom_langs = [
        LanguageId::Shader,
        LanguageId::CMake,
        LanguageId::Makefile,
        LanguageId::Dockerfile,
        LanguageId::Protobuf,
        LanguageId::GraphQl,
        LanguageId::Batch,
        LanguageId::DiffPatch,
        LanguageId::Xml,
        LanguageId::Sql,
        LanguageId::Markdown,
        LanguageId::Yaml,
        LanguageId::Toml,
        LanguageId::PowerShell,
        LanguageId::IniConf,
        LanguageId::Csv,
        LanguageId::PlainLog,
    ];
    let inputs = [
        "",
        "\r\n\r\n",
        "日本語 🚀\r\nkey = \"値\"\r\n",
        "\"unclosed 'unclosed /* unclosed <!-- unclosed {{{",
    ];
    for lang in custom_langs {
        for input in inputs {
            let snap = analyze_custom(lang, input, 1);
            assert_eq!(snap.language, lang);
            assert!(!snap.lines.is_empty());
        }
    }
}

#[test]
fn markdown_fences_match_char_strip_attrs_and_guard_self_recursion() {
    let src = "\
```rust,no_run
~~~
let x = 1;
```
````markdown
```markdown
nested
```
````
";
    let snap = analyze_custom(LanguageId::Markdown, src, 1);
    // `~~~` inside a backtick fence must NOT close the fence; `let x = 1;` gets Rust highlighting!
    assert!(line_has(&snap, 2, TokenKind::Keyword));
    assert!(snap
        .folds
        .iter()
        .any(|f| f.start_line == 0 && f.end_line == 3 && f.placeholder == "```rust ...```"));
    // Nested markdown fence terminates cleanly without self-recursion and stays String
    assert!(line_has(&snap, 6, TokenKind::String));
    assert!(snap
        .folds
        .iter()
        .any(|f| f.start_line == 4 && f.end_line == 8));
}

#[test]
fn yaml_urls_inline_comments_and_zero_len_spans() {
    let src = "\
items:
  - http://example.com # homepage
url: https://example.com # link
: orphan_colon
";
    let snap = analyze_custom(LanguageId::Yaml, src, 1);
    // `- http://example.com` must NOT be treated as a `JsonKey`
    assert!(!line_has(&snap, 1, TokenKind::JsonKey));
    assert!(line_has(&snap, 1, TokenKind::Comment));
    // `url: https://example.com # link` has key, string value, and comment
    assert!(line_has(&snap, 2, TokenKind::JsonKey));
    assert!(line_has(&snap, 2, TokenKind::String));
    assert!(line_has(&snap, 2, TokenKind::Comment));
    // No zero-length spans anywhere
    for line in &snap.lines {
        assert!(line.iter().all(|s| s.start_col < s.end_col));
        assert!(line.windows(2).all(|w| w[0].end_col <= w[1].start_col));
    }
}

#[test]
fn toml_section_comments_multiline_array_equals_negative_numbers_and_zero_len() {
    let src = "\
[sec] # section comment
neg = -5 # negative int
empty =
items = [
  \"a=b\",
  -42,
]
";
    let snap = analyze_custom(LanguageId::Toml, src, 1);
    assert!(line_has(&snap, 0, TokenKind::Heading));
    assert!(line_has(&snap, 0, TokenKind::Comment));
    assert!(line_has(&snap, 1, TokenKind::JsonKey));
    assert!(line_has(&snap, 1, TokenKind::Number));
    assert!(line_has(&snap, 1, TokenKind::Comment));
    // `"a=b",` inside multiline array must be String, NOT JsonKey
    assert!(line_has(&snap, 4, TokenKind::String));
    assert!(!line_has(&snap, 4, TokenKind::JsonKey));
    // `-42` inside array must be Number
    assert!(line_has(&snap, 5, TokenKind::Number));
    // No zero-length spans
    for line in &snap.lines {
        assert!(line.iter().all(|s| s.start_col < s.end_col));
        assert!(line.windows(2).all(|w| w[0].end_col <= w[1].start_col));
    }
}

#[test]
fn xml_cdata_mismatched_close_recovery_and_accurate_ast_end_byte() {
    let src = "\
<root>
  <inner>
    <![CDATA[a > b]]>
    </typo>
  </inner>
  <a>1</a><b>2</b>
</root>
";
    let snap = analyze_custom(LanguageId::Xml, src, 1);
    // CDATA highlighted as String and does not corrupt tag parsing
    assert!(line_has(&snap, 2, TokenKind::String));
    // Stray `</typo>` does NOT orphan `<inner>` or `<root>` folds
    assert!(snap
        .folds
        .iter()
        .any(|f| f.start_line == 1 && f.end_line == 4 && f.placeholder == "<inner...>"));
    assert!(snap
        .folds
        .iter()
        .any(|f| f.start_line == 0 && f.end_line == 6 && f.placeholder == "<root...>"));
    // Accurate AstRange.end_byte for `<a>1</a>` (must end at `</a>`, NOT at end of `<b>2</b>`)
    let a_start = src.find("<a>").unwrap() as u32;
    let a_end = (src.find("</a>").unwrap() + 4) as u32;
    assert!(
        snap.ast_ranges
            .iter()
            .any(|r| r.start_byte == a_start && r.end_byte == a_end),
        "expected exact <a>1</a> range ({a_start}..{a_end}), got {:?}",
        snap.ast_ranges
    );
}

#[test]
fn makefile_colon_in_var_value_cmake_spaced_if_and_csv_empty_cells() {
    // Makefile: `:` inside `FOO = bar:baz` must NOT override `=` Field highlighting
    let mk = "FOO = bar:baz\n$(TARGET): dep\n";
    let mk_snap = analyze_custom(LanguageId::Makefile, mk, 1);
    assert_eq!(mk_snap.token_at(0, 0), TokenKind::Field);
    for line in &mk_snap.lines {
        assert!(line.windows(2).all(|w| w[0].end_col <= w[1].start_col));
    }

    // CMake: `if (COND)` with space before `(` creates fold and Keyword
    let cm = "if (WIN32)\n  message (STATUS \"ok\")\nendif ()\n";
    let cm_snap = analyze_custom(LanguageId::CMake, cm, 1);
    assert!(line_has(&cm_snap, 0, TokenKind::Keyword));
    assert!(line_has(&cm_snap, 1, TokenKind::Keyword));
    assert_eq!(cm_snap.folds.len(), 1);
    assert_eq!(
        (cm_snap.folds[0].start_line, cm_snap.folds[0].end_line),
        (0, 2)
    );

    // CSV: empty cells `a,,c` skip zero-length spans and keep rainbow column indices
    let csv = "a,,c\n";
    let csv_snap = analyze_custom(LanguageId::Csv, csv, 1);
    assert_eq!(csv_snap.lines[0].len(), 2);
    assert_eq!(csv_snap.lines[0][0].kind, TokenKind::CsvCol0);
    assert_eq!(csv_snap.lines[0][1].kind, TokenKind::CsvCol2);
    assert!(csv_snap.lines[0].iter().all(|s| s.start_col < s.end_col));
}

#[test]
fn yaml_block_scalars_highlight_body_as_string_and_preserve_folds() {
    let yml = "\
steps:
  run: |
    echo \"hello: world\"
    # bash comment inside block scalar
    url: https://example.com

    key: value
  after: 42
  folded: >- # trailing comment
    line one: not_a_key
    line two: still_string
  seq:
    - |2 # seq block comment
        indented: payload
        # also string
    - plain item # seq inline comment
next_top: true
";
    let snap = analyze_custom(LanguageId::Yaml, yml, 1);

    // Line 1: `  run: |` -> JsonKey for `run` and Keyword for `|`
    assert_eq!(snap.token_at(1, 2), TokenKind::JsonKey);
    assert_eq!(snap.token_at(1, 7), TokenKind::Keyword);

    // Lines 2..=6 (including `#` comment, URL, and `key: value`) are all String
    assert_eq!(snap.token_at(2, 4), TokenKind::String);
    assert_eq!(snap.token_at(3, 4), TokenKind::String);
    assert_eq!(snap.token_at(4, 4), TokenKind::String);
    assert_eq!(snap.token_at(6, 4), TokenKind::String);

    // Line 7: `  after: 42` exits block scalar back to JsonKey + Number
    assert_eq!(snap.token_at(7, 2), TokenKind::JsonKey);
    assert_eq!(snap.token_at(7, 10), TokenKind::Number);

    // Line 8: `  folded: >- # trailing comment`
    assert_eq!(snap.token_at(8, 2), TokenKind::JsonKey);
    assert_eq!(snap.token_at(8, 10), TokenKind::Keyword);
    assert_eq!(snap.token_at(8, 13), TokenKind::Comment);
    assert_eq!(snap.token_at(9, 4), TokenKind::String);
    assert_eq!(snap.token_at(10, 4), TokenKind::String);

    // Line 12: sequence `- |2 # seq block comment`
    assert_eq!(snap.token_at(12, 6), TokenKind::Keyword);
    assert_eq!(snap.token_at(12, 9), TokenKind::Comment);
    assert_eq!(snap.token_at(13, 8), TokenKind::String);
    assert_eq!(snap.token_at(14, 8), TokenKind::String);

    // Line 15: regular sequence item `- plain item # seq inline comment`
    assert_eq!(snap.token_at(15, 6), TokenKind::Normal);
    assert_eq!(snap.token_at(15, 17), TokenKind::Comment);

    // Line 16: top-level `next_top: true`
    assert_eq!(snap.token_at(16, 0), TokenKind::JsonKey);
    assert_eq!(snap.token_at(16, 10), TokenKind::Boolean);

    // Fold region for `run: |` covers lines 1..=6
    assert!(
        snap.folds
            .iter()
            .any(|f| f.start_line == 1 && f.end_line == 6),
        "expected block scalar fold 1..=6, got {:?}",
        snap.folds
    );
}

#[test]
fn toml_non_ascii_section_headers_do_not_panic() {
    let src = "[café]\nkey = \"val\"\n[[日本語]]\nx = 1\n[\"über\".\"naïve\"]\ny = true\n";
    let snap = analyze_custom(LanguageId::Toml, src, 1);
    assert_eq!(snap.lines.len(), 7);
    assert!(line_has(&snap, 0, TokenKind::Heading));
    assert!(line_has(&snap, 2, TokenKind::Heading));
    assert!(line_has(&snap, 4, TokenKind::Heading));
}

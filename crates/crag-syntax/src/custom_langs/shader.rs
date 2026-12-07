//! Shader analyzer covering HLSL, Unreal `.usf`/`.ush`, GLSL, and WGSL.

use super::scanner::{char_len, push_span, strip_cr, LineScanner};
use crate::treesitter_engine::compute_line_starts;
use crag_lang::{AstRange, FoldKind, FoldRegion, LanguageId, SyntaxSnapshot, TokenKind};

/// Shader analyzer covering HLSL / Unreal `.usf` & `.ush` / GLSL / WGSL:
/// C-family comments & strings, `#include`/`#define`/`#pragma`, `@vertex`/`@fragment`/`@group` WGSL attributes,
/// shader vector/matrix/texture types, semantics, brace folding & struct/cbuffer/function outline.
pub(super) fn analyze_shader(text: &str, version: u64) -> SyntaxSnapshot {
    let lines_vec: Vec<&str> = text.split('\n').collect();
    let line_starts = compute_line_starts(text);
    let mut snap = SyntaxSnapshot::empty(LanguageId::Shader, version, lines_vec.len());
    let mut in_block_comment = false;
    let mut brace_stack: Vec<(usize, usize)> = Vec::new();

    for (idx, &raw_line) in lines_vec.iter().enumerate() {
        let line = strip_cr(raw_line);
        let trimmed = line.trim();
        let lead = line.chars().take_while(|c| c.is_whitespace()).count();

        if !in_block_comment && trimmed.starts_with('#') {
            push_span(
                &mut snap.lines[idx],
                lead,
                char_len(line),
                TokenKind::Annotation,
            );
            continue;
        }

        let mut sc = LineScanner::new(line);
        while let Some(ch) = sc.peek() {
            if in_block_comment {
                let (s, e) = sc.advance_c_block_comment(&mut in_block_comment);
                push_span(&mut snap.lines[idx], s, e, TokenKind::Comment);
                continue;
            }
            if sc.starts_with("//") {
                let s = sc.col();
                let e = sc.advance_to_end();
                push_span(&mut snap.lines[idx], s, e, TokenKind::Comment);
                break;
            }
            if sc.starts_with("/*") {
                let s = sc.col();
                sc.advance_str("/*");
                in_block_comment = true;
                let (_, e) = sc.advance_c_block_comment(&mut in_block_comment);
                push_span(&mut snap.lines[idx], s, e, TokenKind::Comment);
                continue;
            }
            if ch == '"' {
                let (s, e) = sc.eat_quoted('"', Some('\\'), false);
                push_span(&mut snap.lines[idx], s, e, TokenKind::String);
                continue;
            }
            if ch == '@' {
                let s = sc.col();
                let _ = sc.bump();
                let (_, e, _) = sc.eat_while(|c| c.is_alphanumeric() || c == '_');
                push_span(&mut snap.lines[idx], s, e, TokenKind::Annotation);
                continue;
            }
            if ch == '{' {
                brace_stack.push((idx, *line_starts.get(idx).unwrap_or(&0)));
                let _ = sc.bump();
                continue;
            }
            if ch == '}' {
                if let Some((start_l, start_b)) = brace_stack.pop() {
                    if idx > start_l {
                        snap.folds.push(FoldRegion {
                            start_line: start_l,
                            end_line: idx,
                            kind: FoldKind::Block,
                            placeholder: "{...}".into(),
                        });
                        snap.ast_ranges.push(AstRange {
                            start_byte: u32::try_from(start_b).unwrap_or(u32::MAX),
                            end_byte: u32::try_from(
                                *line_starts.get(idx + 1).unwrap_or(&text.len()),
                            )
                            .unwrap_or(u32::MAX),
                        });
                    }
                }
                let _ = sc.bump();
                continue;
            }
            if ch.is_ascii_digit() {
                let (s, e, _) = sc.eat_while(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_');
                push_span(&mut snap.lines[idx], s, e, TokenKind::Number);
                continue;
            }
            if ch.is_alphabetic() || ch == '_' {
                let (s, e, word) = sc.eat_while(|c| c.is_alphanumeric() || c == '_');
                let kind = match word {
                    "true" | "false" => TokenKind::Boolean,
                    "struct" | "cbuffer" | "tbuffer" | "fn" | "let" | "var" | "const"
                    | "static" | "uniform" | "varying" | "in" | "out" | "inout" | "return"
                    | "if" | "else" | "for" | "while" | "switch" | "case" | "default" | "break"
                    | "continue" | "discard" | "layout" | "register" | "packoffset"
                    | "groupshared" | "nointerpolation" | "linear" | "centroid" | "flat"
                    | "smooth" => TokenKind::Keyword,
                    "void" | "bool" | "int" | "uint" | "int2" | "int3" | "int4" | "uint2"
                    | "uint3" | "uint4" | "half" | "half2" | "half3" | "half4" | "float"
                    | "float2" | "float3" | "float4" | "float2x2" | "float3x3" | "float4x4"
                    | "double" | "vec2" | "vec3" | "vec4" | "ivec2" | "ivec3" | "ivec4"
                    | "uvec2" | "uvec3" | "uvec4" | "mat2" | "mat3" | "mat4" | "f32" | "i32"
                    | "u32" | "vec2f" | "vec3f" | "vec4f" | "mat4x4f" | "sampler" | "sampler2D"
                    | "samplerCube" | "SamplerState" | "Texture2D" | "Texture3D"
                    | "TextureCube" | "RWTexture2D" | "StructuredBuffer" | "RWStructuredBuffer" => {
                        TokenKind::Type
                    }
                    _ if word.starts_with("SV_")
                        || word.starts_with("TEXCOORD")
                        || word.starts_with("COLOR") =>
                    {
                        TokenKind::Annotation
                    }
                    _ if sc.peek() == Some('(') => TokenKind::FunctionDecl,
                    _ => TokenKind::Normal,
                };
                if kind != TokenKind::Normal {
                    push_span(&mut snap.lines[idx], s, e, kind);
                }
                continue;
            }
            let _ = sc.bump();
        }
    }
    snap
}

//! Subword-initial & Fuzzy Path matcher used by Search All,
//! Go to File/Class/Symbol, and Quick Filter.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FuzzyMatch {
    pub score: i32,
    /// Matched char indices into the candidate string (for bold/accent highlighting).
    pub indices: Vec<usize>,
}

/// Scores `query` against `candidate` supporting:
/// - Exact prefix match (highest boost)
/// - Substring match
/// - Subword initials (`UCR` -> `UserController.rb`)
/// - Path segment matching (`s/c/u` -> `src/controllers/user.ts`)
pub fn fuzzy_match(query: &str, candidate: &str) -> Option<FuzzyMatch> {
    let q = query.trim();
    if q.is_empty() {
        return Some(FuzzyMatch {
            score: 0,
            indices: Vec::new(),
        });
    }

    if q.is_ascii() && candidate.is_ascii() {
        return fuzzy_match_ascii(q.as_bytes(), candidate.as_bytes());
    }

    fuzzy_match_unicode(q, candidate)
}

fn fuzzy_match_ascii(qb: &[u8], cb: &[u8]) -> Option<FuzzyMatch> {
    if qb.len() > cb.len() {
        return None;
    }

    // Fast exact substring check (zero heap allocations on miss)
    if let Some(pos) = cb
        .windows(qb.len())
        .position(|w| w.eq_ignore_ascii_case(qb))
    {
        let indices: Vec<usize> = (pos..pos + qb.len()).collect();
        let mut score = 500 - (cb.len() as i32);
        if pos == 0 {
            score += 300;
        } else if matches!(cb[pos - 1], b'/' | b'\\' | b'_' | b'-' | b'.' | b' ') {
            score += 220;
        }
        if cb.eq_ignore_ascii_case(qb) {
            score += 400;
        }
        return Some(FuzzyMatch { score, indices });
    }

    // Backward pass using a stack buffer for queries <= 64 bytes (zero heap allocations on miss)
    let mut stack_buf = [0usize; 64];
    let mut heap_buf = Vec::new();
    let last_possible: &mut [usize] = if qb.len() <= stack_buf.len() {
        &mut stack_buf[..qb.len()]
    } else {
        heap_buf.resize(qb.len(), 0);
        &mut heap_buf
    };

    let mut back = cb.len();
    for qi in (0..qb.len()).rev() {
        let qc_lower = qb[qi].to_ascii_lowercase();
        let mut found = None;
        while back > 0 {
            back -= 1;
            if cb[back].to_ascii_lowercase() == qc_lower {
                found = Some(back);
                break;
            }
        }
        last_possible[qi] = found?;
    }

    // Subword initials + sequential subsequence match
    let mut indices = Vec::with_capacity(qb.len());
    let mut score = 0i32;
    let mut ci = 0usize;
    let mut last_match: Option<usize> = None;

    for (qi, &qc) in qb.iter().enumerate() {
        let qc_lower = qc.to_ascii_lowercase();
        let max_scan = last_possible[qi];
        let mut best_pos: Option<(usize, i32)> = None;

        let mut scan = ci;
        while scan <= max_scan {
            let cc = cb[scan];
            if cc.to_ascii_lowercase() == qc_lower {
                let mut pts = 10i32;
                let is_boundary = scan == 0
                    || matches!(cb[scan - 1], b'/' | b'\\' | b'_' | b'-' | b'.' | b' ')
                    || (cb[scan - 1].is_ascii_lowercase() && cc.is_ascii_uppercase());
                if is_boundary {
                    pts += 45;
                }
                if qc.is_ascii_uppercase() && cc.is_ascii_uppercase() {
                    pts += 20;
                }
                if last_match.is_some_and(|lm| lm + 1 == scan) {
                    pts += 35;
                }
                if best_pos.is_none_or(|(_, bp)| pts > bp) {
                    best_pos = Some((scan, pts));
                    if is_boundary && pts >= 55 {
                        break;
                    }
                }
            }
            scan += 1;
        }

        let (matched_idx, pts) = best_pos?;
        if let Some(lm) = last_match {
            let gap = (matched_idx - lm).saturating_sub(1) as i32;
            score -= gap.min(20);
        }
        score += pts;
        indices.push(matched_idx);
        last_match = Some(matched_idx);
        ci = matched_idx + 1;
    }

    score -= (cb.len() as i32) / 2;
    Some(FuzzyMatch { score, indices })
}

fn char_to_lower(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

fn fuzzy_match_unicode(q: &str, candidate: &str) -> Option<FuzzyMatch> {
    let q_chars: Vec<char> = q.chars().collect();
    let c_chars: Vec<char> = candidate.chars().collect();
    if q_chars.len() > c_chars.len() {
        return None;
    }

    let q_lower: Vec<char> = q_chars.iter().copied().map(char_to_lower).collect();
    let c_lower: Vec<char> = c_chars.iter().copied().map(char_to_lower).collect();

    // Fast exact substring check (Unicode case-insensitive with 1:1 char indices)
    if let Some(start_char) = c_lower
        .windows(q_lower.len())
        .position(|w| w == q_lower.as_slice())
    {
        let indices: Vec<usize> = (start_char..start_char + q_chars.len()).collect();
        let mut score = 500 - (c_chars.len() as i32);
        if start_char == 0 {
            score += 300;
        } else {
            let prev = c_chars[start_char - 1];
            if matches!(prev, '/' | '\\' | '_' | '-' | '.' | ' ') {
                score += 220;
            }
        }
        if c_lower == q_lower {
            score += 400;
        }
        return Some(FuzzyMatch { score, indices });
    }

    // Backward pass: compute the latest candidate index where each query char can still
    // match while leaving room for all remaining query chars.
    let mut last_possible = vec![0usize; q_chars.len()];
    let mut back = c_chars.len();
    for qi in (0..q_chars.len()).rev() {
        let qc_lower = q_lower[qi];
        let mut found = None;
        while back > 0 {
            back -= 1;
            if c_lower[back] == qc_lower {
                found = Some(back);
                break;
            }
        }
        last_possible[qi] = found?;
    }

    // Subword initials + sequential subsequence match
    let mut indices = Vec::with_capacity(q_chars.len());
    let mut score = 0i32;
    let mut ci = 0usize;
    let mut last_match: Option<usize> = None;

    for (qi, &qc) in q_chars.iter().enumerate() {
        let qc_lower = q_lower[qi];
        let max_scan = last_possible[qi];
        let mut best_pos: Option<(usize, i32)> = None;

        // Look ahead preferring word/subword boundary matches when available
        let mut scan = ci;
        while scan <= max_scan {
            let cc = c_chars[scan];
            if c_lower[scan] == qc_lower {
                let mut pts = 10i32;
                let is_boundary = scan == 0
                    || matches!(c_chars[scan - 1], '/' | '\\' | '_' | '-' | '.' | ' ')
                    || (c_chars[scan - 1].is_lowercase() && cc.is_uppercase());
                if is_boundary {
                    pts += 45;
                }
                if qc.is_uppercase() && cc.is_uppercase() {
                    pts += 20;
                }
                if last_match.is_some_and(|lm| lm + 1 == scan) {
                    pts += 35;
                }
                if best_pos.is_none_or(|(_, bp)| pts > bp) {
                    best_pos = Some((scan, pts));
                    if is_boundary && pts >= 55 {
                        break;
                    }
                }
            }
            scan += 1;
        }

        let (matched_idx, pts) = best_pos?;
        if let Some(lm) = last_match {
            let gap = (matched_idx - lm).saturating_sub(1) as i32;
            score -= gap.min(20);
        }
        score += pts;
        indices.push(matched_idx);
        last_match = Some(matched_idx);
        ci = matched_idx + 1;
    }

    score -= (c_chars.len() as i32) / 2;
    Some(FuzzyMatch { score, indices })
}

/// Parses `file.rs:42:10` syntax into `(query_part, Option<line_1based>, Option<col_1based>)`.
pub fn parse_goto_suffix(input: &str) -> (&str, Option<usize>, Option<usize>) {
    let trimmed = input.trim();
    if let Some((prefix, last)) = trimmed.rsplit_once(':') {
        if !last.is_empty() && last.chars().all(|c| c.is_ascii_digit()) {
            if let Ok(last_num) = last.parse::<usize>() {
                if let Some((base, mid)) = prefix.rsplit_once(':') {
                    if !mid.is_empty() && mid.chars().all(|c| c.is_ascii_digit()) {
                        if let Ok(line_num) = mid.parse::<usize>() {
                            return (base, Some(line_num), Some(last_num));
                        }
                    }
                }
                return (prefix, Some(last_num), None);
            }
        }
    }
    (trimmed, None, None)
}

#[cfg(test)]
mod tests;

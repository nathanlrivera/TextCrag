use super::*;

#[test]
fn identical_and_empty_blobs() {
    let empty = ThreeWayDocument::from_three_blobs("", "", "");
    assert!(empty.regions.is_empty());
    assert_eq!(empty.center_result, "");
    assert_eq!(empty.unresolved_conflict_count(), 0);
    assert_eq!(empty.pending_change_count(), 0);

    let base = "line1\nline2\n";
    let mut same = ThreeWayDocument::from_three_blobs(base, base, base);
    assert_eq!(same.regions.len(), 1);
    assert_eq!(same.regions[0].kind, MergeRegionKind::Unchanged);
    assert_eq!(same.center_result, base);
    assert_eq!(same.unresolved_conflict_count(), 0);
    assert_eq!(same.pending_change_count(), 0);
    assert_eq!(same.apply_non_conflicting_changes(), 0);
}

#[test]
fn left_only_right_only_both_identical_and_conflicting_regions() {
    let base = "u0\nl_orig\nu1\nr_orig\nu2\nsame_orig\nu3\nconf_orig\nu4\n";
    let ours = "u0\nl_ours\nu1\nr_orig\nu2\nboth_same\nu3\nconf_ours\nu4\n";
    let theirs = "u0\nl_orig\nu1\nr_theirs\nu2\nboth_same\nu3\nconf_theirs\nu4\n";

    let mut doc = ThreeWayDocument::from_three_blobs(base, ours, theirs);
    assert_eq!(doc.unresolved_conflict_count(), 1);
    assert_eq!(doc.pending_change_count(), 4);

    let kinds: Vec<MergeRegionKind> = doc.regions.iter().map(|r| r.kind).collect();
    assert!(kinds.contains(&MergeRegionKind::Unchanged));
    assert!(kinds.contains(&MergeRegionKind::CleanOurs));
    assert!(kinds.contains(&MergeRegionKind::CleanTheirs));
    assert!(kinds.contains(&MergeRegionKind::CleanBothSame));
    assert!(kinds.contains(&MergeRegionKind::Conflict));

    // Auto-apply resolves CleanOurs, CleanTheirs, CleanBothSame (3 regions), leaving Conflict
    assert_eq!(doc.apply_non_conflicting_changes(), 3);
    assert_eq!(doc.apply_non_conflicting_changes(), 0);
    assert_eq!(doc.unresolved_conflict_count(), 1);
    assert_eq!(doc.pending_change_count(), 1);
    assert!(doc.center_result.contains("l_ours"));
    assert!(doc.center_result.contains("r_theirs"));
    assert!(doc.center_result.contains("both_same"));
    // Unresolved conflict still displays base text in center
    assert!(doc.center_result.contains("conf_orig"));

    // Exercise every MergeResolution variant on the conflict region
    let cid = doc
        .regions
        .iter()
        .find(|r| r.kind == MergeRegionKind::Conflict)
        .unwrap()
        .id;

    assert!(doc.resolve_region(cid, MergeResolution::AcceptedLeft));
    assert_eq!(doc.unresolved_conflict_count(), 0);
    assert_eq!(doc.pending_change_count(), 0);
    assert!(doc.center_result.contains("conf_ours"));
    assert!(!doc.center_result.contains("conf_theirs"));

    assert!(doc.resolve_region(cid, MergeResolution::AcceptedRight));
    assert!(doc.center_result.contains("conf_theirs"));
    assert!(!doc.center_result.contains("conf_ours"));

    assert!(doc.resolve_region(cid, MergeResolution::AcceptedLeftThenRight));
    assert!(doc.center_result.contains("conf_ours\nconf_theirs"));

    assert!(doc.resolve_region(cid, MergeResolution::AcceptedRightThenLeft));
    assert!(doc.center_result.contains("conf_theirs\nconf_ours"));

    // Ignored reverts center to base_lines and counts as resolved (not Pending)
    assert!(doc.resolve_region(cid, MergeResolution::Ignored));
    assert_eq!(doc.unresolved_conflict_count(), 0);
    assert_eq!(doc.pending_change_count(), 0);
    assert!(doc.center_result.contains("conf_orig"));

    // Back to Pending increments counts again
    assert!(doc.resolve_region(cid, MergeResolution::Pending));
    assert_eq!(doc.unresolved_conflict_count(), 1);
    assert_eq!(doc.pending_change_count(), 1);

    // Out-of-bounds region_id returns false
    assert!(!doc.resolve_region(99999, MergeResolution::AcceptedLeft));
}

#[test]
fn overlapping_windows_insertions_deletions_and_empty_ours_trailing_newline() {
    // Overlapping multi-line conflict where ours ends before win_end
    let base = "1\n2\n3\n4\n";
    let ours = "1X\n2X\n3\n4\n";
    let theirs = "1\n2Y\n3Y\n4\n";
    let doc1 = ThreeWayDocument::from_three_blobs(base, ours, theirs);
    assert_eq!(doc1.unresolved_conflict_count(), 1);
    let c1 = doc1
        .regions
        .iter()
        .find(|r| r.kind == MergeRegionKind::Conflict)
        .unwrap();
    assert_eq!(c1.base_lines, vec!["1", "2", "3"]);
    assert_eq!(c1.ours_lines, vec!["1X", "2X", "3"]);
    assert_eq!(c1.theirs_lines, vec!["1", "2Y", "3Y"]);

    // Mirror: theirs ends before win_end
    let doc2 = ThreeWayDocument::from_three_blobs(base, theirs, ours);
    assert_eq!(doc2.unresolved_conflict_count(), 1);
    let c2 = doc2
        .regions
        .iter()
        .find(|r| r.kind == MergeRegionKind::Conflict)
        .unwrap();
    assert_eq!(c2.ours_lines, vec!["1", "2Y", "3Y"]);
    assert_eq!(c2.theirs_lines, vec!["1X", "2X", "3"]);

    // Insertions & deletions on non-overlapping lines
    let base3 = "a\nb\nc\nd\n";
    let ours3 = "a\nINS_OURS\nb\nc\nd\n";
    let theirs3 = "a\nb\nd\n"; // deleted "c"
    let mut doc3 = ThreeWayDocument::from_three_blobs(base3, ours3, theirs3);
    assert_eq!(doc3.unresolved_conflict_count(), 0);
    assert_eq!(doc3.apply_non_conflicting_changes(), 2);
    assert_eq!(doc3.center_result, "a\nINS_OURS\nb\nd\n");

    // Regression: empty left_ours with trailing-newline right_theirs preserves trailing newline
    let mut doc4 = ThreeWayDocument::from_three_blobs("", "", "added_theirs\n");
    assert_eq!(doc4.apply_non_conflicting_changes(), 1);
    assert_eq!(doc4.center_result, "added_theirs\n");
}

#[test]
fn from_conflict_markers_standard_diff3_and_normal_equals_divider() {
    // Standard 2-way Git conflict markers
    let two_way = "top\n<<<<<<< HEAD\nours_a\n=======\ntheirs_b\n>>>>>>> feat\nbottom\n";
    let mut doc2 = ThreeWayDocument::from_conflict_markers(two_way);
    assert_eq!(doc2.unresolved_conflict_count(), 1);
    let cid = doc2
        .regions
        .iter()
        .find(|r| r.kind == MergeRegionKind::Conflict)
        .unwrap()
        .id;
    doc2.resolve_region(cid, MergeResolution::AcceptedRight);
    assert_eq!(doc2.center_result, "top\ntheirs_b\nbottom\n");

    // Diff3 markers with `|||||||` base section
    let diff3 =
        "header\n<<<<<<< HEAD\nours_v2\n||||||| base\norig_v1\n=======\ntheirs_v2\n>>>>>>> feat\nfooter\n";
    let doc3 = ThreeWayDocument::from_conflict_markers(diff3);
    assert_eq!(doc3.unresolved_conflict_count(), 1);
    let c3 = doc3
        .regions
        .iter()
        .find(|r| r.kind == MergeRegionKind::Conflict)
        .unwrap();
    assert_eq!(c3.base_lines, vec!["orig_v1"]);
    assert_eq!(c3.ours_lines, vec!["ours_v2"]);
    assert_eq!(c3.theirs_lines, vec!["theirs_v2"]);

    // Regression: ordinary `=======` markdown/text divider outside conflict block must stay Normal
    let with_divider =
        "Title\n=======\nNormal body\n<<<<<<< HEAD\nleft\n=======\nright\n>>>>>>> feat\n";
    let mut doc_div = ThreeWayDocument::from_conflict_markers(with_divider);
    assert_eq!(doc_div.unresolved_conflict_count(), 1);
    assert!(doc_div.left_ours.contains("Title\n=======\nNormal body"));
    assert!(doc_div.right_theirs.contains("Title\n=======\nNormal body"));
    let cid_div = doc_div
        .regions
        .iter()
        .find(|r| r.kind == MergeRegionKind::Conflict)
        .unwrap()
        .id;
    doc_div.resolve_region(cid_div, MergeResolution::AcceptedLeft);
    assert_eq!(doc_div.center_result, "Title\n=======\nNormal body\nleft\n");
}

#[test]
fn delete_vs_modify_stage_conflict_diff3_markers_and_crlf_preservation() {
    // 1. Delete-vs-modify on empty ancestor must NEVER be misclassified as clean
    let del_mod = ThreeWayDocument::from_three_stages(Some(""), None, Some("added\r\n"));
    assert_eq!(
        del_mod.unresolved_conflict_count(),
        1,
        "delete-vs-modify must report 1 unresolved conflict"
    );
    assert_eq!(del_mod.line_ending, LineEnding::CrLf);
    assert_eq!(del_mod.formatted_result("a\nb\n"), "a\r\nb\r\n");

    // 2. 2-way conflict markers with empty theirs side must still be Conflict
    let two_way_empty = "head\r\n<<<<<<< HEAD\r\nours_only\r\n=======\r\n>>>>>>> feat\r\ntail\r\n";
    let doc2 = ThreeWayDocument::from_conflict_markers(two_way_empty);
    assert_eq!(doc2.unresolved_conflict_count(), 1);
    assert_eq!(doc2.line_ending, LineEnding::CrLf);
    let c2 = doc2
        .regions
        .iter()
        .find(|r| r.kind == MergeRegionKind::Conflict)
        .unwrap();
    assert_eq!(c2.ours_lines, vec!["ours_only"]);
    assert!(c2.theirs_lines.is_empty());

    // 3. diff3 markers where ours == base and theirs deleted must still be Conflict with base_lines preserved
    let diff3_del = "<<<<<<< HEAD\nkeep\n||||||| base\nkeep\n=======\n>>>>>>> theirs\n";
    let doc3 = ThreeWayDocument::from_conflict_markers(diff3_del);
    assert_eq!(doc3.unresolved_conflict_count(), 1);
    let c3 = doc3
        .regions
        .iter()
        .find(|r| r.kind == MergeRegionKind::Conflict)
        .unwrap();
    assert_eq!(c3.base_lines, vec!["keep"]);
    assert_eq!(c3.ours_lines, vec!["keep"]);
    assert!(c3.theirs_lines.is_empty());
}

#[test]
fn merge_non_overlapping_blobs_two_line_and_conflict() {
    // Adjacent non-overlapping edits on line 1 vs line 2 in a 2-line file merge cleanly
    let base = "line1\nline2\n";
    let editor_saved = "line1\nline2 editor\n";
    let diff_edited = "line1 diff\nline2\n";
    assert_eq!(
        merge_non_overlapping_blobs(base, editor_saved, diff_edited).as_deref(),
        Some("line1 diff\nline2 editor\n")
    );

    // Same without trailing newline
    assert_eq!(
        merge_non_overlapping_blobs("line1\nline2", "line1\nline2 editor", "line1 diff\nline2")
            .as_deref(),
        Some("line1 diff\nline2 editor")
    );

    // Overlapping edits on the same line return None (conflict)
    assert_eq!(
        merge_non_overlapping_blobs(base, "line1 editor\nline2\n", "line1 diff\nline2\n"),
        None
    );

    // Identical edits on the same line merge cleanly
    assert_eq!(
        merge_non_overlapping_blobs(base, "line1 same\nline2\n", "line1 same\nline2\n").as_deref(),
        Some("line1 same\nline2\n")
    );
}

#[test]
fn merge3_preserves_encoding_and_manual_center_edits() {
    // Bug 04: Byte-level 3-way merge preserves Windows-1252 & CRLF
    let base: &[u8] = b"hdr\r\ncaf\xE9 base\r\n";
    let ours: &[u8] = b"hdr\r\ncaf\xE9 \x80 ours\r\n";
    let theirs: &[u8] = b"hdr\r\ncaf\xE9 \x80 theirs\r\n";
    let doc_bytes = ThreeWayDocument::from_three_stage_bytes(Some(base), Some(ours), Some(theirs));
    assert_eq!(doc_bytes.encoding, FileEncoding::Windows1252);
    assert_eq!(doc_bytes.line_ending, LineEnding::CrLf);
    assert_eq!(doc_bytes.left_ours, "hdr\ncafé € ours\n");
    assert_eq!(
        doc_bytes.encode_resolved("hdr\ncafé € ours\n"),
        b"hdr\r\ncaf\xE9 \x80 ours\r\n"
    );

    // Bug 06: Manual edits outside a region survive resolve_region and apply_non_conflicting_changes
    let mut doc = ThreeWayDocument::from_three_blobs(
        "top\nmid\nconflict_base\nsep\nfooter_old\n",
        "top\nmid\nconflict_ours\nsep\nfooter_old\n",
        "top\nmid\nconflict_theirs\nsep\nfooter_new\n",
    );
    // User manually edits `top` -> `top_MANUAL` and inserts an extra note line
    let manual = "top_MANUAL\nmanual_note\nmid\nconflict_base\nsep\nfooter_old\n";
    doc.sync_center_from_text(manual);
    assert_eq!(doc.apply_non_conflicting_changes(), 1);
    assert_eq!(
        doc.center_result,
        "top_MANUAL\nmanual_note\nmid\nconflict_base\nsep\nfooter_new\n"
    );
    // Clicking Apply Non-Conflicting again with 0 pending leaves manual edits intact
    assert_eq!(doc.apply_non_conflicting_changes(), 0);
    assert_eq!(
        doc.center_result,
        "top_MANUAL\nmanual_note\nmid\nconflict_base\nsep\nfooter_new\n"
    );
    // Accepting the conflict preserves the manual edits above it
    let cid = doc
        .regions
        .iter()
        .find(|r| r.kind == MergeRegionKind::Conflict)
        .unwrap()
        .id;
    assert!(doc.resolve_region(cid, MergeResolution::AcceptedLeft));
    assert_eq!(
        doc.center_result,
        "top_MANUAL\nmanual_note\nmid\nconflict_ours\nsep\nfooter_new\n"
    );
}

#[test]
fn from_conflict_markers_unclosed_blocks_at_eof_preserve_all_lines() {
    // 1. Unclosed block in Ours mode (no ======= or >>>>>>>)
    let unclosed_ours = "top\n<<<<<<< HEAD\nours_only_1\nours_only_2\n";
    let doc_ours = ThreeWayDocument::from_conflict_markers(unclosed_ours);
    assert_eq!(doc_ours.unresolved_conflict_count(), 0);
    assert_eq!(doc_ours.center_result, unclosed_ours);
    assert_eq!(doc_ours.left_ours, unclosed_ours);
    assert_eq!(doc_ours.right_theirs, unclosed_ours);

    // 2. Unclosed diff3 block in Base mode (has ||||||| but no ======= or >>>>>>>)
    let unclosed_base = "top\n<<<<<<< HEAD\nours_line\n||||||| base\nbase_line\n";
    let doc_base = ThreeWayDocument::from_conflict_markers(unclosed_base);
    assert_eq!(doc_base.unresolved_conflict_count(), 0);
    assert_eq!(doc_base.center_result, unclosed_base);
    assert_eq!(doc_base.left_ours, unclosed_base);
    assert_eq!(doc_base.right_theirs, unclosed_base);

    // 3. Unclosed block in Theirs mode (has ======= but missing >>>>>>> at EOF)
    let unclosed_theirs = "top\n<<<<<<< HEAD\nours_line\n=======\ntheirs_line\n";
    let doc_theirs = ThreeWayDocument::from_conflict_markers(unclosed_theirs);
    assert_eq!(doc_theirs.unresolved_conflict_count(), 0);
    assert_eq!(doc_theirs.center_result, unclosed_theirs);
    assert_eq!(doc_theirs.left_ours, unclosed_theirs);
    assert_eq!(doc_theirs.right_theirs, unclosed_theirs);

    // 4. Valid closed conflict followed by an unclosed block at EOF preserves both
    let mixed = "hdr\n<<<<<<< HEAD\nleft_ok\n=======\nright_ok\n>>>>>>> feat\nmid\n<<<<<<< HEAD\ntrailing_unclosed\n";
    let mut doc_mixed = ThreeWayDocument::from_conflict_markers(mixed);
    assert_eq!(doc_mixed.unresolved_conflict_count(), 1);
    let cid = doc_mixed
        .regions
        .iter()
        .find(|r| r.kind == MergeRegionKind::Conflict)
        .unwrap()
        .id;
    assert!(doc_mixed.resolve_region(cid, MergeResolution::AcceptedLeft));
    assert_eq!(
        doc_mixed.center_result,
        "hdr\nleft_ok\nmid\n<<<<<<< HEAD\ntrailing_unclosed\n"
    );
}

#[test]
fn apply_non_conflicting_changes_batched_preserves_manual_edits_across_many_regions() {
    let base = "u0\nl1\nu1\nr1\nu2\nconf\nu3\nboth\nu4\n";
    let ours = "u0\nl1_ours_a\nl1_ours_b\nu1\nr1\nu2\nconf_ours\nu3\nboth_same\nu4\n";
    let theirs = "u0\nl1\nu1\nr1_theirs\nu2\nconf_theirs\nu3\nboth_same\nu4\n";

    let mut doc = ThreeWayDocument::from_three_blobs(base, ours, theirs);
    let manual = "u0_MANUAL\nl1\nu1_MANUAL_1\nu1_MANUAL_2\nr1\nu2\nconf\nu3\nboth\nu4_MANUAL\n";
    doc.sync_center_from_text(manual);

    assert_eq!(doc.apply_non_conflicting_changes(), 3);
    assert_eq!(
        doc.center_result,
        "u0_MANUAL\nl1_ours_a\nl1_ours_b\nu1_MANUAL_1\nu1_MANUAL_2\nr1_theirs\nu2\nconf\nu3\nboth_same\nu4_MANUAL\n"
    );
    let cid = doc
        .regions
        .iter()
        .find(|r| r.kind == MergeRegionKind::Conflict)
        .unwrap()
        .id;
    assert!(doc.resolve_region(cid, MergeResolution::AcceptedRight));
    assert_eq!(
        doc.center_result,
        "u0_MANUAL\nl1_ours_a\nl1_ours_b\nu1_MANUAL_1\nu1_MANUAL_2\nr1_theirs\nu2\nconf_theirs\nu3\nboth_same\nu4_MANUAL\n"
    );
}

#[test]
fn conflict_markers_do_not_split_on_markdown_underline_inside_ours() {
    let raw = "\
<<<<<<< ours
Heading
==========
body in ours
=======
theirs line
>>>>>>> theirs
";
    let doc = ThreeWayDocument::from_conflict_marker_bytes(raw.as_bytes());
    let conflict = doc
        .regions
        .iter()
        .find(|r| r.kind == MergeRegionKind::Conflict)
        .expect("expected conflict region");
    assert_eq!(
        conflict.ours_lines,
        vec!["Heading", "==========", "body in ours"]
    );
    assert_eq!(conflict.theirs_lines, vec!["theirs line"]);
}

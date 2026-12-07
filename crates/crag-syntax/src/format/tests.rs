use super::*;
use crag_core::IndentStyle;

#[test]
fn format_json_preserves_key_order_and_indent() {
    let pretty = format_json(r#"{"z":1,"b":[1,2],"a":true}"#, IndentStyle::Spaces(2)).unwrap();
    let z_pos = pretty.find("\"z\"").unwrap();
    let b_pos = pretty.find("\"b\"").unwrap();
    let a_pos = pretty.find("\"a\"").unwrap();
    assert!(z_pos < b_pos && b_pos < a_pos);
    assert!(pretty.contains("  \"b\": ["));

    let tabbed = format_json(r#"{"z":1,"a":2}"#, IndentStyle::Tabs(4)).unwrap();
    assert!(tabbed.contains("\t\"z\": 1"));

    assert!(format_json("{invalid", IndentStyle::Spaces(2)).is_none());
}

#[test]
fn minify_json_preserves_key_order_and_rejects_invalid() {
    let mini = minify_json("{\n  \"z\": 1,\n  \"a\": [true, false]\n}").unwrap();
    assert_eq!(mini, r#"{"z":1,"a":[true,false]}"#);
    assert!(minify_json("{not json").is_none());
}

#[test]
fn sort_json_keys_pretty_sorts_recursively() {
    let sorted = sort_json_keys_pretty(
        r#"{"z":1,"a":[{"d":2,"b":3},{"c":4,"a":5}]}"#,
        IndentStyle::Spaces(2),
    )
    .unwrap();
    assert!(sorted.find("\"a\"").unwrap() < sorted.find("\"z\"").unwrap());
    assert!(sorted.find("\"b\"").unwrap() < sorted.find("\"d\"").unwrap());
    assert!(sort_json_keys_pretty("{invalid", IndentStyle::Spaces(2)).is_none());
}

#[test]
fn json_transforms_preserve_arbitrary_precision_integers_beyond_u64() {
    let input = r#"{"z":900719925474099312345,"neg":-1844674407370955161699,"a":{"y":2,"b":[true,false,null]},"exp":1.25e-11}"#;

    let formatted = format_json(input, IndentStyle::Spaces(2)).unwrap();
    assert!(
        formatted.contains("900719925474099312345"),
        "format_json rounded large integer: {formatted}"
    );
    assert!(formatted.contains("-1844674407370955161699"));
    assert!(formatted.contains("1.25e-11"));
    assert!(!formatted.contains("9.007199254740993e+20"));
    assert!(formatted.find("\"z\"").unwrap() < formatted.find("\"a\"").unwrap());

    let minified = minify_json(input).unwrap();
    assert_eq!(minified, input);

    let sorted = sort_json_keys_pretty(input, IndentStyle::Spaces(2)).unwrap();
    assert!(
        sorted.contains("900719925474099312345"),
        "sort_json_keys_pretty rounded large integer: {sorted}"
    );
    assert!(sorted.contains("-1844674407370955161699"));
    assert!(sorted.contains("1.25e-11"));
    assert!(!sorted.contains("9.007199254740993e+20"));
    assert!(sorted.find("\"a\"").unwrap() < sorted.find("\"z\"").unwrap());
}

#[test]
fn json_transforms_preserve_duplicate_members_and_reject_invalid_syntax() {
    let input = r#"{"other":3,"id":1,"id":2,"nested":{"k":"first","k":"second","empty_obj":{},"empty_arr":[]}}"#;

    let formatted = format_json(input, IndentStyle::Spaces(2)).unwrap();
    let id1_f = formatted.find("\"id\": 1").expect("first id preserved");
    let id2_f = formatted.find("\"id\": 2").expect("second id preserved");
    assert!(id1_f < id2_f);
    assert!(formatted.contains("\"k\": \"first\""));
    assert!(formatted.contains("\"k\": \"second\""));
    assert!(formatted.contains("\"empty_obj\": {}"));
    assert!(formatted.contains("\"empty_arr\": []"));

    let minified = minify_json(&formatted).unwrap();
    assert_eq!(minified, input);

    let sorted = sort_json_keys_pretty(input, IndentStyle::Spaces(2)).unwrap();
    let id1_s = sorted
        .find("\"id\": 1")
        .expect("first id preserved in sort");
    let id2_s = sorted
        .find("\"id\": 2")
        .expect("second id preserved in sort");
    let other_s = sorted
        .find("\"other\": 3")
        .expect("other preserved in sort");
    assert!(id1_s < id2_s && id2_s < other_s);
    assert!(sorted.find("\"k\": \"first\"").unwrap() < sorted.find("\"k\": \"second\"").unwrap());

    // Strict RFC 8259 rejection checks
    for bad in [
        "01",
        "1.",
        "-",
        "1e+",
        r#"{"a":1,}"#,
        "[1,]",
        r#"{"a":1} trailing"#,
        r#""unclosed"#,
        r#""raw\n"#,
    ] {
        assert!(
            format_json(bad, IndentStyle::Spaces(2)).is_none(),
            "should reject {bad}"
        );
        assert!(minify_json(bad).is_none(), "should reject {bad}");
        assert!(
            sort_json_keys_pretty(bad, IndentStyle::Spaces(2)).is_none(),
            "should reject {bad}"
        );
    }
}

#[test]
fn json_path_at_byte_handles_objects_arrays_special_keys_and_invalid_json() {
    let doc = r#"{
  "users": [
    {
      "role": "admin",
      "first-name": "Ada Lovelace",
      "a b": 42,
      "quote\"key": true
    },
    {
      "role": "guest"
    }
  ],
  "count": 2
}"#;

    // Nested object/array value & key
    let admin_pos = doc.find("\"admin\"").unwrap() + 2;
    assert_eq!(
        json_path_at_byte(doc, admin_pos).as_deref(),
        Some("$.users[0].role")
    );

    let guest_pos = doc.find("\"guest\"").unwrap() + 1;
    assert_eq!(
        json_path_at_byte(doc, guest_pos).as_deref(),
        Some("$.users[1].role")
    );

    // Special keys requiring bracket notation
    let hyphen_key = doc.find("\"first-name\"").unwrap() + 3;
    assert_eq!(
        json_path_at_byte(doc, hyphen_key).as_deref(),
        Some(r#"$.users[0]["first-name"]"#)
    );
    let space_val = doc.find("42").unwrap();
    assert_eq!(
        json_path_at_byte(doc, space_val).as_deref(),
        Some(r#"$.users[0]["a b"]"#)
    );
    let quote_val = doc.find("true").unwrap();
    assert_eq!(
        json_path_at_byte(doc, quote_val).as_deref(),
        Some(r#"$.users[0]["quote\"key"]"#)
    );

    // Container key, root brace, and EOF
    let users_key = doc.find("\"users\"").unwrap() + 2;
    assert_eq!(
        json_path_at_byte(doc, users_key).as_deref(),
        Some("$.users")
    );
    assert_eq!(json_path_at_byte(doc, 0).as_deref(), Some("$"));
    assert_eq!(json_path_at_byte(doc, doc.len()).as_deref(), Some("$"));

    // Root array
    let arr = "[10, 20, 30]";
    let twenty = arr.find("20").unwrap();
    assert_eq!(json_path_at_byte(arr, twenty).as_deref(), Some("$[1]"));

    // Invalid JSON / empty text -> None
    assert_eq!(json_path_at_byte("fn main() {}", 3), None);
    assert_eq!(json_path_at_byte("   ", 0), None);
}

#[test]
fn json_fold_range_at_byte_prefers_pair_value_and_handles_minified_or_invalid() {
    let doc = "{\n  \"users\": [\n    {\n      \"id\": 1\n    }\n  ],\n  \"meta\": {\n    \"ok\": true\n  }\n}\n";

    // Caret on `"users"` key targets the `users` array (lines 1..5), NOT the root object (0..9)
    let users_key = doc.find("\"users\"").unwrap() + 2;
    assert_eq!(json_fold_range_at_byte(doc, users_key), Some((1, 5)));

    // Caret on scalar `"id": 1` targets its enclosing user object (lines 2..4)
    let id_val = doc.find('1').unwrap();
    assert_eq!(json_fold_range_at_byte(doc, id_val), Some((2, 4)));

    // Caret on `"meta"` key targets the `meta` object (lines 6..8)
    let meta_key = doc.find("\"meta\"").unwrap() + 2;
    assert_eq!(json_fold_range_at_byte(doc, meta_key), Some((6, 8)));

    // Caret on root `{` targets root object (lines 0..9)
    assert_eq!(json_fold_range_at_byte(doc, 0), Some((0, 9)));

    // Minified single-line JSON has no multi-line foldable container
    assert_eq!(json_fold_range_at_byte(r#"{"a":[1,2]}"#, 5), None);

    // Invalid JSON returns None
    assert_eq!(json_fold_range_at_byte("{not valid", 2), None);
}

#[test]
fn json_navigation_rejects_multi_root_documents_and_escapes_controls() {
    assert_eq!(json_path_at_byte("{} {}", 0), None);
    assert_eq!(
        json_fold_range_at_byte("{\n  \"a\": 1\n}\n{\n  \"b\": 2\n}", 4),
        None
    );

    // Control char escaping round-trip through lossless formatter
    let ctrl = "{\"k\":\"line1\\nline2\\t\\b\\f\\u0001\"}";
    assert_eq!(minify_json(ctrl).as_deref(), Some(ctrl));
}

use super::*;

#[test]
fn payload_constructors_set_expected_flags() {
    let p = ClipboardPayload::plain("  hello world  ".to_string());
    assert!(!p.is_whole_line);
    assert!(p.per_caret_lines.is_empty());
    assert_eq!(p.text, "  hello world  ");

    let wl = ClipboardPayload::whole_line("  fn main() {}\n".to_string());
    assert!(wl.is_whole_line);
    assert!(wl.per_caret_lines.is_empty());
    assert_eq!(wl.text, "  fn main() {}\n");
}

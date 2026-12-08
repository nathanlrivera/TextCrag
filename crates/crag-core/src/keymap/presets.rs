//! Preset keybinding tables for `Crag Classic (Windows/Linux)`, `Crag Classic (macOS)`, and `Standard`.

use super::{ActionId, KeyChord, KeyCode, KeyContext, KeymapRegistry, Modifiers};
use crate::config::KeymapPreset;

pub(super) fn populate_preset(reg: &mut KeymapRegistry, preset: KeymapPreset, is_macos: bool) {
    use ActionId::*;
    use KeyCode::*;

    match preset {
        KeymapPreset::ClassicIdeWindowsLinux => {
            let bindings = [
                (NewFile, KeyChord::new(Modifiers::CTRL, N)),
                (OpenFile, KeyChord::new(Modifiers::CTRL, O)),
                (Save, KeyChord::new(Modifiers::CTRL, S)),
                (SaveAs, KeyChord::new(Modifiers::CTRL_SHIFT, S)),
                (SaveAll, KeyChord::new(Modifiers::CTRL_ALT_SHIFT, S)),
                (ReloadAllFromDisk, KeyChord::new(Modifiers::CTRL_ALT, Y)),
                (Settings, KeyChord::new(Modifiers::CTRL_ALT, S)),
                // Tabs
                (NextTab, KeyChord::new(Modifiers::ALT, Right)),
                (PrevTab, KeyChord::new(Modifiers::ALT, Left)),
                (CloseTab, KeyChord::new(Modifiers::CTRL, F4)),
                (ReopenClosedTab, KeyChord::new(Modifiers::CTRL_SHIFT, T)),
                // Panels
                (ToggleProjectPanel, KeyChord::new(Modifiers::ALT, Num1)),
                (ToggleCommitPanel, KeyChord::new(Modifiers::ALT, Num2)),
                (ToggleGitPanel, KeyChord::new(Modifiers::ALT, Num3)),
                (ToggleFindPanel, KeyChord::new(Modifiers::ALT, Num4)),
                // Core editing
                (Undo, KeyChord::new(Modifiers::CTRL, Z)),
                (Redo, KeyChord::new(Modifiers::CTRL_SHIFT, Z)),
                (Cut, KeyChord::new(Modifiers::CTRL, X)),
                (Copy, KeyChord::new(Modifiers::CTRL, C)),
                (Paste, KeyChord::new(Modifiers::CTRL, V)),
                (
                    CopyPathReference,
                    KeyChord::new(Modifiers::CTRL_ALT_SHIFT, C),
                ),
                (SelectAll, KeyChord::new(Modifiers::CTRL, A)),
                (ExpandSelection, KeyChord::new(Modifiers::CTRL, W)),
                (ShrinkSelection, KeyChord::new(Modifiers::CTRL_SHIFT, W)),
                (DuplicateLineOrSelection, KeyChord::new(Modifiers::CTRL, D)),
                (DeleteLine, KeyChord::new(Modifiers::CTRL, Y)),
                (MoveLineUp, KeyChord::new(Modifiers::ALT_SHIFT, Up)),
                (MoveLineDown, KeyChord::new(Modifiers::ALT_SHIFT, Down)),
                (SmartJoinLines, KeyChord::new(Modifiers::CTRL_SHIFT, J)),
                (StartNewLineBelow, KeyChord::new(Modifiers::SHIFT, Enter)),
                (ToggleCase, KeyChord::new(Modifiers::CTRL_SHIFT, U)),
                (ToggleLineComment, KeyChord::new(Modifiers::CTRL, Slash)),
                // Multi-caret & caret mechanics
                (AddNextOccurrence, KeyChord::new(Modifiers::ALT, J)),
                (UnselectOccurrence, KeyChord::new(Modifiers::ALT_SHIFT, J)),
                (
                    SelectAllOccurrences,
                    KeyChord::new(Modifiers::CTRL_ALT_SHIFT, J),
                ),
                (
                    ToggleColumnSelectionMode,
                    KeyChord::new(Modifiers::ALT_SHIFT, Insert),
                ),
                (MoveToMatchingBrace, KeyChord::new(Modifiers::CTRL_SHIFT, M)),
                (
                    MoveToCodeBlockStart,
                    KeyChord::new(Modifiers::CTRL, OpenBracket),
                ),
                (
                    MoveToCodeBlockEnd,
                    KeyChord::new(Modifiers::CTRL, CloseBracket),
                ),
                // Folding & JSON Formatting
                (CollapseRegion, KeyChord::new(Modifiers::CTRL, Minus)),
                (ExpandRegion, KeyChord::new(Modifiers::CTRL, Plus)),
                (CollapseAll, KeyChord::new(Modifiers::CTRL_SHIFT, Minus)),
                (ExpandAll, KeyChord::new(Modifiers::CTRL_SHIFT, Plus)),
                (FormatJson, KeyChord::new(Modifiers::CTRL_ALT, L)),
                // Navigation
                (SearchAll, KeyChord::new(Modifiers::CTRL, E)),
                (CommandPalette, KeyChord::new(Modifiers::CTRL_SHIFT, A)),
                (GotoFile, KeyChord::new(Modifiers::CTRL_SHIFT, N)),
                (GotoLine, KeyChord::new(Modifiers::CTRL, G)),
                (NavigateBack, KeyChord::new(Modifiers::CTRL_ALT, Left)),
                (NavigateForward, KeyChord::new(Modifiers::CTRL_ALT, Right)),
                (
                    LastEditLocation,
                    KeyChord::new(Modifiers::CTRL_SHIFT, Backspace),
                ),
                (ToggleBookmark, KeyChord::new(Modifiers::CTRL, F2)),
                (NextBookmark, KeyChord::new(Modifiers::NONE, F2)),
                (PrevBookmark, KeyChord::new(Modifiers::SHIFT, F2)),
                // Search
                (FindInFile, KeyChord::new(Modifiers::CTRL, F)),
                (ReplaceInFile, KeyChord::new(Modifiers::CTRL, R)),
                (FindNext, KeyChord::new(Modifiers::NONE, F3)),
                (FindPrev, KeyChord::new(Modifiers::SHIFT, F3)),
                (FindInFiles, KeyChord::new(Modifiers::CTRL_SHIFT, F)),
                (ReplaceInFiles, KeyChord::new(Modifiers::CTRL_SHIFT, R)),
                // Git & Diff
                (GitCommit, KeyChord::new(Modifiers::CTRL, K)),
                (GitPush, KeyChord::new(Modifiers::CTRL_SHIFT, K)),
                (GitPull, KeyChord::new(Modifiers::CTRL, T)),
                (GitRevertLines, KeyChord::new(Modifiers::CTRL_ALT, Z)),
                (
                    NextVcsChange,
                    KeyChord::new(Modifiers::CTRL_ALT_SHIFT, Down),
                ),
                (PrevVcsChange, KeyChord::new(Modifiers::CTRL_ALT_SHIFT, Up)),
                // UI Zoom
                (ZoomInUi, KeyChord::new(Modifiers::CTRL_ALT, Plus)),
                (ZoomOutUi, KeyChord::new(Modifiers::CTRL_ALT, Minus)),
            ];
            for (a, c) in bindings {
                reg.bind(a, c);
            }
            reg.bind_in_context(
                KeyContext::ToolWindow,
                CompareFiles,
                KeyChord::new(Modifiers::CTRL, D),
            );
        }
        KeymapPreset::ClassicIdeMacOS => {
            // Start from Win/Linux structure then override with macOS Command/Option defaults
            populate_preset(reg, KeymapPreset::ClassicIdeWindowsLinux, is_macos);
            reg.unbind(CompareFiles);
            let mac_overrides = [
                (NewFile, KeyChord::new(Modifiers::CMD, N)),
                (OpenFile, KeyChord::new(Modifiers::CMD, O)),
                (Save, KeyChord::new(Modifiers::CMD, S)),
                (SaveAs, KeyChord::new(Modifiers::CMD_SHIFT, S)),
                (SaveAll, KeyChord::new(Modifiers::CMD_ALT_SHIFT, S)),
                (ReloadAllFromDisk, KeyChord::new(Modifiers::CMD_ALT, Y)),
                (Settings, KeyChord::new(Modifiers::CMD, Comma)),
                (CloseTab, KeyChord::new(Modifiers::CMD, W)),
                (ReopenClosedTab, KeyChord::new(Modifiers::CMD_SHIFT, T)),
                (NextTab, KeyChord::new(Modifiers::CMD_SHIFT, CloseBracket)),
                (PrevTab, KeyChord::new(Modifiers::CMD_SHIFT, OpenBracket)),
                (ToggleProjectPanel, KeyChord::new(Modifiers::CMD, Num1)),
                (ToggleCommitPanel, KeyChord::new(Modifiers::CMD, Num2)),
                (ToggleGitPanel, KeyChord::new(Modifiers::CMD, Num3)),
                (ToggleFindPanel, KeyChord::new(Modifiers::CMD, Num4)),
                (Undo, KeyChord::new(Modifiers::CMD, Z)),
                (Redo, KeyChord::new(Modifiers::CMD_SHIFT, Z)),
                (Cut, KeyChord::new(Modifiers::CMD, X)),
                (Copy, KeyChord::new(Modifiers::CMD, C)),
                (Paste, KeyChord::new(Modifiers::CMD, V)),
                (
                    CopyPathReference,
                    KeyChord::new(Modifiers::CMD_ALT_SHIFT, C),
                ),
                (SelectAll, KeyChord::new(Modifiers::CMD, A)),
                (ExpandSelection, KeyChord::new(Modifiers::ALT, Up)),
                (ShrinkSelection, KeyChord::new(Modifiers::ALT, Down)),
                (DuplicateLineOrSelection, KeyChord::new(Modifiers::CMD, D)),
                (DeleteLine, KeyChord::new(Modifiers::CMD, Backspace)),
                (ToggleCase, KeyChord::new(Modifiers::CMD_SHIFT, U)),
                (ToggleLineComment, KeyChord::new(Modifiers::CMD, Slash)),
                (SmartJoinLines, KeyChord::new(Modifiers::CMD_SHIFT, J)),
                (AddNextOccurrence, KeyChord::new(Modifiers::CTRL, G)),
                (UnselectOccurrence, KeyChord::new(Modifiers::CTRL_SHIFT, G)),
                (SelectAllOccurrences, KeyChord::new(Modifiers::CTRL_CMD, G)),
                (
                    ToggleColumnSelectionMode,
                    KeyChord::new(Modifiers::CMD_SHIFT, Num8),
                ),
                (MoveToMatchingBrace, KeyChord::new(Modifiers::CTRL, M)),
                (
                    MoveToCodeBlockStart,
                    KeyChord::new(Modifiers::CMD_ALT, OpenBracket),
                ),
                (
                    MoveToCodeBlockEnd,
                    KeyChord::new(Modifiers::CMD_ALT, CloseBracket),
                ),
                (CollapseRegion, KeyChord::new(Modifiers::CMD, Minus)),
                (ExpandRegion, KeyChord::new(Modifiers::CMD, Plus)),
                (CollapseAll, KeyChord::new(Modifiers::CMD_SHIFT, Minus)),
                (ExpandAll, KeyChord::new(Modifiers::CMD_SHIFT, Plus)),
                (FormatJson, KeyChord::new(Modifiers::CMD_ALT, L)),
                (SearchAll, KeyChord::new(Modifiers::CMD, E)),
                (CommandPalette, KeyChord::new(Modifiers::CMD_SHIFT, A)),
                (GotoFile, KeyChord::new(Modifiers::CMD_SHIFT, O)),
                (GotoLine, KeyChord::new(Modifiers::CMD, L)),
                (NavigateBack, KeyChord::new(Modifiers::CMD, OpenBracket)),
                (NavigateForward, KeyChord::new(Modifiers::CMD, CloseBracket)),
                (
                    LastEditLocation,
                    KeyChord::new(Modifiers::CMD_SHIFT, Backspace),
                ),
                (ToggleBookmark, KeyChord::new(Modifiers::CMD, F2)),
                (FindInFile, KeyChord::new(Modifiers::CMD, F)),
                (ReplaceInFile, KeyChord::new(Modifiers::CMD, R)),
                (FindNext, KeyChord::new(Modifiers::CMD, G)),
                (FindPrev, KeyChord::new(Modifiers::CMD_SHIFT, G)),
                (FindInFiles, KeyChord::new(Modifiers::CMD_SHIFT, F)),
                (ReplaceInFiles, KeyChord::new(Modifiers::CMD_SHIFT, R)),
                (GitCommit, KeyChord::new(Modifiers::CMD, K)),
                (GitPush, KeyChord::new(Modifiers::CMD_SHIFT, K)),
                (GitPull, KeyChord::new(Modifiers::CMD, T)),
                (GitRevertLines, KeyChord::new(Modifiers::CMD_ALT, Z)),
                (ZoomInUi, KeyChord::new(Modifiers::CMD_ALT, Plus)),
                (ZoomOutUi, KeyChord::new(Modifiers::CMD_ALT, Minus)),
            ];
            for (a, c) in mac_overrides {
                reg.bind(a, c);
            }
            reg.bind_in_context(
                KeyContext::ToolWindow,
                CompareFiles,
                KeyChord::new(Modifiers::CMD, D),
            );
        }
        KeymapPreset::Standard if !is_macos => {
            populate_preset(reg, KeymapPreset::ClassicIdeWindowsLinux, false);
            let standard_overrides = [
                (NewFile, KeyChord::new(Modifiers::CTRL, N)),
                (OpenFile, KeyChord::new(Modifiers::CTRL, O)),
                (Save, KeyChord::new(Modifiers::CTRL, S)),
                (SaveAs, KeyChord::new(Modifiers::CTRL_SHIFT, S)),
                (SaveAll, KeyChord::new(Modifiers::CTRL_ALT_SHIFT, S)),
                (Settings, KeyChord::new(Modifiers::CTRL, Comma)),
                (GotoFile, KeyChord::new(Modifiers::CTRL, P)),
                (CommandPalette, KeyChord::new(Modifiers::CTRL_SHIFT, P)),
                (SearchAll, KeyChord::new(Modifiers::CTRL, T)),
                (CloseTab, KeyChord::new(Modifiers::CTRL, W)),
                (ReopenClosedTab, KeyChord::new(Modifiers::CTRL_SHIFT, T)),
                (NextTab, KeyChord::new(Modifiers::CTRL, PageDown)),
                (PrevTab, KeyChord::new(Modifiers::CTRL, PageUp)),
                (Redo, KeyChord::new(Modifiers::CTRL, Y)),
                (ReplaceInFile, KeyChord::new(Modifiers::CTRL, H)),
                (ReplaceInFiles, KeyChord::new(Modifiers::CTRL_SHIFT, H)),
                (AddNextOccurrence, KeyChord::new(Modifiers::CTRL, D)),
                (
                    DuplicateLineOrSelection,
                    KeyChord::new(Modifiers::ALT_SHIFT, Down),
                ),
                (DeleteLine, KeyChord::new(Modifiers::CTRL_SHIFT, K)),
                (MoveLineUp, KeyChord::new(Modifiers::ALT, Up)),
                (MoveLineDown, KeyChord::new(Modifiers::ALT, Down)),
                (ExpandSelection, KeyChord::new(Modifiers::ALT_SHIFT, Right)),
                (ShrinkSelection, KeyChord::new(Modifiers::ALT_SHIFT, Left)),
                (ToggleProjectPanel, KeyChord::new(Modifiers::CTRL, B)),
                (GitPush, KeyChord::new(Modifiers::CTRL_ALT, K)),
                (GitPull, KeyChord::new(Modifiers::CTRL_ALT, T)),
            ];
            for (a, c) in standard_overrides {
                reg.bind(a, c);
            }
            reg.add_bind(Redo, KeyChord::new(Modifiers::CTRL_SHIFT, Z));
            reg.add_bind(ToggleProjectPanel, KeyChord::new(Modifiers::ALT, Num1));
            reg.bind_in_context(
                KeyContext::ToolWindow,
                CompareFiles,
                KeyChord::new(Modifiers::CTRL, D),
            );
        }
        KeymapPreset::Standard => {
            populate_preset(reg, KeymapPreset::ClassicIdeMacOS, true);
            let standard_mac_overrides = [
                (NewFile, KeyChord::new(Modifiers::CMD, N)),
                (OpenFile, KeyChord::new(Modifiers::CMD, O)),
                (Save, KeyChord::new(Modifiers::CMD, S)),
                (SaveAs, KeyChord::new(Modifiers::CMD_SHIFT, S)),
                (SaveAll, KeyChord::new(Modifiers::CMD_ALT_SHIFT, S)),
                (Settings, KeyChord::new(Modifiers::CMD, Comma)),
                (GotoFile, KeyChord::new(Modifiers::CMD, P)),
                (CommandPalette, KeyChord::new(Modifiers::CMD_SHIFT, P)),
                (SearchAll, KeyChord::new(Modifiers::CMD, T)),
                (CloseTab, KeyChord::new(Modifiers::CMD, W)),
                (ReopenClosedTab, KeyChord::new(Modifiers::CMD_SHIFT, T)),
                (NextTab, KeyChord::new(Modifiers::CMD_SHIFT, CloseBracket)),
                (PrevTab, KeyChord::new(Modifiers::CMD_SHIFT, OpenBracket)),
                (Redo, KeyChord::new(Modifiers::CMD_SHIFT, Z)),
                (ReplaceInFile, KeyChord::new(Modifiers::CMD_ALT, F)),
                (ReplaceInFiles, KeyChord::new(Modifiers::CMD_ALT_SHIFT, F)),
                (AddNextOccurrence, KeyChord::new(Modifiers::CMD, D)),
                (
                    DuplicateLineOrSelection,
                    KeyChord::new(Modifiers::ALT_SHIFT, Down),
                ),
                (DeleteLine, KeyChord::new(Modifiers::CMD_SHIFT, K)),
                (MoveLineUp, KeyChord::new(Modifiers::ALT, Up)),
                (MoveLineDown, KeyChord::new(Modifiers::ALT, Down)),
                (ExpandSelection, KeyChord::new(Modifiers::CTRL_SHIFT, Right)),
                (ShrinkSelection, KeyChord::new(Modifiers::CTRL_SHIFT, Left)),
                (ToggleProjectPanel, KeyChord::new(Modifiers::CMD, B)),
                (CollapseRegion, KeyChord::new(Modifiers::CMD, Minus)),
                (ExpandRegion, KeyChord::new(Modifiers::CMD, Plus)),
                (CollapseAll, KeyChord::new(Modifiers::CMD_SHIFT, Minus)),
                (ExpandAll, KeyChord::new(Modifiers::CMD_SHIFT, Plus)),
                (ZoomInUi, KeyChord::new(Modifiers::CMD_ALT, Plus)),
                (ZoomOutUi, KeyChord::new(Modifiers::CMD_ALT, Minus)),
                (GitPush, KeyChord::new(Modifiers::CMD_ALT, K)),
                (GitPull, KeyChord::new(Modifiers::CMD_ALT, T)),
            ];
            for (a, c) in standard_mac_overrides {
                reg.bind(a, c);
            }
            reg.add_bind(NextTab, KeyChord::new(Modifiers::CMD, PageDown));
            reg.add_bind(PrevTab, KeyChord::new(Modifiers::CMD, PageUp));
            reg.add_bind(Redo, KeyChord::new(Modifiers::CMD, Y));
            reg.add_bind(ToggleProjectPanel, KeyChord::new(Modifiers::CMD, Num1));
            reg.bind_in_context(
                KeyContext::ToolWindow,
                CompareFiles,
                KeyChord::new(Modifiers::CMD, D),
            );
        }
    }
}

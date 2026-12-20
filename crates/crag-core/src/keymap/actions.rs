//! Action identifiers and metadata catalog for Command Palette, Search All, and Keymap Settings.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone)]
pub struct ActionMeta {
    pub id: ActionId,
    pub name: &'static str,
    pub category: &'static str,
    pub is_toggle: bool,
}

macro_rules! define_actions {
    ($( $variant:ident => ($name:expr, $cat:expr, $toggle:expr) ),* $(,)?) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
        pub enum ActionId {
            $( $variant, )*
        }

        const ALL_ACTIONS: &[ActionMeta] = &[
            $(
                ActionMeta {
                    id: ActionId::$variant,
                    name: $name,
                    category: $cat,
                    is_toggle: $toggle,
                },
            )*
        ];

        pub fn all_actions() -> &'static [ActionMeta] {
            ALL_ACTIONS
        }
    };
}

define_actions! {
    // File & VFS
    NewFile => ("New File...", "File", false),
    OpenFile => ("Open File...", "File", false),
    OpenFolder => ("Open Folder / Project...", "File", false),
    Save => ("Save", "File", false),
    SaveAs => ("Save As...", "File", false),
    SaveAll => ("Save All", "File", false),
    ReloadAllFromDisk => ("Reload Files from Disk", "File", false),
    RevealInFileManager => ("Reveal in File Explorer / Finder", "File", false),
    OpenInTerminal => ("Open in Terminal", "File", false),
    Settings => ("Settings / Preferences...", "File", false),

    // Tabs & Splits
    NextTab => ("Select Next Tab", "Window", false),
    PrevTab => ("Select Previous Tab", "Window", false),
    CloseTab => ("Close Active Tab", "Window", false),
    CloseOtherTabs => ("Close Other Tabs", "Window", false),
    CloseTabsToRight => ("Close Tabs to the Right", "Window", false),
    CloseTabsToLeft => ("Close Tabs to the Left", "Window", false),
    CloseAllTabs => ("Close All Tabs", "Window", false),
    CloseUnmodifiedTabs => ("Close Saved Tabs", "Window", false),
    ReopenClosedTab => ("Reopen Closed Tab", "Window", false),
    SplitRight => ("Split Right", "Window", false),
    SplitDown => ("Split Down", "Window", false),
    Unsplit => ("Merge Splits", "Window", false),
    FocusNextSplit => ("Focus Next Split", "Window", false),

    // Panels & Focus
    ToggleProjectPanel => ("Project Panel", "Panels", false),
    ToggleFindPanel => ("Find Panel", "Panels", false),
    ToggleGitPanel => ("Git Log Panel", "Panels", false),
    ToggleCommitPanel => ("Commit Panel", "Panels", false),
    FocusEditor => ("Focus Editor", "Window", false),

    // Core Text Editing
    Undo => ("Undo", "Edit", false),
    Redo => ("Redo", "Edit", false),
    Cut => ("Cut", "Edit", false),
    Copy => ("Copy", "Edit", false),
    Paste => ("Paste", "Edit", false),
    CopyPathReference => ("Copy Relative Path", "Edit", false),
    CopyAbsolutePath => ("Copy Path", "Edit", false),
    CopyFileName => ("Copy File Name", "Edit", false),
    CopyPathWithLine => ("Copy Path with Line Number", "Edit", false),
    SelectAll => ("Select All", "Edit", false),
    DuplicateLineOrSelection => ("Duplicate Line or Selection", "Edit", false),
    DeleteLine => ("Delete Line", "Edit", false),
    MoveLineUp => ("Move Line Up", "Edit", false),
    MoveLineDown => ("Move Line Down", "Edit", false),
    StartNewLineBelow => ("Start New Line", "Edit", false),
    ToggleCase => ("Toggle Case", "Edit", false),
    ToggleLineComment => ("Toggle Line Comment", "Edit", false),
    SortLinesAsc => ("Sort Lines (A-Z)", "Edit", false),
    SortLinesDesc => ("Sort Lines (Z-A)", "Edit", false),
    DeleteDuplicateLines => ("Delete Duplicate Lines", "Edit", false),
    ReverseLines => ("Reverse Lines", "Edit", false),
    ConvertIndentsToSpaces => ("Convert Indents to Spaces", "Edit", false),
    ConvertIndentsToTabs => ("Convert Indents to Tabs", "Edit", false),

    // Multi-Caret & Caret Mechanics
    AddNextOccurrence => ("Add Next Match to Selection", "Edit", false),
    UnselectOccurrence => ("Skip Last Occurrence", "Edit", false),
    SelectAllOccurrences => ("Select All Matches", "Edit", false),
    ToggleColumnSelectionMode => ("Column Selection Mode", "Edit", true),
    MoveToMatchingBrace => ("Go to Matching Bracket", "Navigate", false),
    MoveToCodeBlockStart => ("Go to Block Start", "Navigate", false),
    MoveToCodeBlockEnd => ("Go to Block End", "Navigate", false),

    // Folding & JSON Formatting
    CollapseRegion => ("Collapse Fold Region", "View", false),
    ExpandRegion => ("Expand Fold Region", "View", false),
    CollapseAll => ("Collapse All", "View", false),
    ExpandAll => ("Expand All", "View", false),
    FormatJson => ("Format JSON", "Edit", false),
    MinifyJson => ("Minify JSON", "Edit", false),
    SortJsonKeys => ("Sort JSON Keys", "Edit", false),
    CopyJsonPath => ("Copy JSON Path at Caret", "Edit", false),
    FoldJsonAtCaret => ("Fold / Unfold JSON Container at Caret", "View", false),

    // Navigation & Popups
    SearchAll => ("Search All", "Navigate", false),
    CommandPalette => ("Command Palette...", "Navigate", false),
    GotoFile => ("Go to File...", "Navigate", false),
    GotoLine => ("Go to Line : Column...", "Navigate", false),
    NavigateBack => ("Navigate Back", "Navigate", false),
    NavigateForward => ("Navigate Forward", "Navigate", false),
    LastEditLocation => ("Go to Last Edit", "Navigate", false),
    RevealInProject => ("Reveal Active File in Project Panel", "Navigate", false),
    ToggleBookmark => ("Toggle Bookmark", "Navigate", false),
    NextBookmark => ("Next Bookmark", "Navigate", false),
    PrevBookmark => ("Previous Bookmark", "Navigate", false),
    ClearBookmarks => ("Clear Bookmarks in File", "Navigate", false),

    // Search & Replace
    FindInFile => ("Find...", "Edit", false),
    ReplaceInFile => ("Replace...", "Edit", false),
    FindNext => ("Find Next Occurrence", "Edit", false),
    FindPrev => ("Find Previous Occurrence", "Edit", false),
    FindInFiles => ("Find in Files...", "Edit", false),
    ReplaceInFiles => ("Replace in Files...", "Edit", false),
    ExportFilteredLinesToNewTab => ("Open Filter Results in New Tab", "Edit", false),

    // Git, Diff & Merge
    GitCommit => ("Commit...", "Git", false),
    GitPush => ("Push...", "Git", false),
    GitPull => ("Pull (Pull)...", "Git", false),
    GitFetch => ("Fetch", "Git", false),
    GitRevertLines => ("Revert Lines / Changes", "Git", false),
    NextVcsChange => ("Next Change", "Git", false),
    PrevVcsChange => ("Previous Change", "Git", false),
    GitShowBlame => ("Show Blame", "Git", true),
    GitShowHistory => ("Show History", "Git", false),
    GitBranchesPopup => ("Branches...", "Git", false),
    GitStashChanges => ("Stash Changes...", "Git", false),
    GitUnstashChanges => ("Unstash Changes...", "Git", false),
    CompareFiles => ("Compare Files...", "View", false),
    CompareFileWithEditor => ("Compare File with Editor...", "View", false),
    CompareWithClipboard => ("Compare with Clipboard", "View", false),

    // Inline Settings Toggles (searchable in Command Palette / Search All!)
    ToggleAutoSave => ("Auto-Save Files Automatically", "Settings", true),
    ToggleShowWhitespaces => ("Show Whitespaces", "View", true),
    ToggleSoftWrap => ("Soft-Wrap", "View", true),
    ToggleIndentGuides => ("Show Indent Guides", "View", true),
    ToggleNavigationBar => ("Show Navigation Bar", "View", true),
    ToggleFollowTail => ("Follow Log Tail (Live Stream)", "View", true),
    ToggleMarkdownPreview => ("Toggle Markdown Preview", "View", true),

    // Menu, UI Zoom & Help Actions
    NewDirectory => ("New Directory...", "File", false),
    CloseProject => ("Close Project", "File", false),
    ExitApp => ("Exit", "File", false),
    ToggleActiveFileReadOnly => ("Toggle Read-Only / Writable", "File", true),
    ToggleStatusBar => ("Show Status Bar", "View", true),
    ToggleLineNumbers => ("Show Line Numbers", "View", true),
    ZoomInUi => ("Zoom In UI", "View", false),
    ZoomOutUi => ("Zoom Out UI", "View", false),
    ResetUiZoom => ("Reset UI Scale", "View", false),
    GitInitRepo => ("Initialize Git Repository (git init)", "Git", false),
    OpenKeymapReference => ("Keymap Reference...", "Help", false),
    AboutTextCrag => ("About TextCrag", "Help", false),
}

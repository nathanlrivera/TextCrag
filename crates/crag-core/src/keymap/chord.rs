//! Modifier flags, key codes, and shortcut chord formatting / parsing.

use serde::{Deserialize, Serialize};
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct Modifiers {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub cmd: bool,
}

impl Modifiers {
    pub const NONE: Self = Self {
        ctrl: false,
        alt: false,
        shift: false,
        cmd: false,
    };
    pub const CTRL: Self = Self {
        ctrl: true,
        alt: false,
        shift: false,
        cmd: false,
    };
    pub const ALT: Self = Self {
        ctrl: false,
        alt: true,
        shift: false,
        cmd: false,
    };
    pub const SHIFT: Self = Self {
        ctrl: false,
        alt: false,
        shift: true,
        cmd: false,
    };
    pub const CMD: Self = Self {
        ctrl: false,
        alt: false,
        shift: false,
        cmd: true,
    };
    pub const CTRL_SHIFT: Self = Self {
        ctrl: true,
        alt: false,
        shift: true,
        cmd: false,
    };
    pub const CTRL_ALT: Self = Self {
        ctrl: true,
        alt: true,
        shift: false,
        cmd: false,
    };
    pub const CTRL_ALT_SHIFT: Self = Self {
        ctrl: true,
        alt: true,
        shift: true,
        cmd: false,
    };
    pub const ALT_SHIFT: Self = Self {
        ctrl: false,
        alt: true,
        shift: true,
        cmd: false,
    };
    pub const CMD_SHIFT: Self = Self {
        ctrl: false,
        alt: false,
        shift: true,
        cmd: true,
    };
    pub const CMD_ALT: Self = Self {
        ctrl: false,
        alt: true,
        shift: false,
        cmd: true,
    };
    pub const CMD_ALT_SHIFT: Self = Self {
        ctrl: false,
        alt: true,
        shift: true,
        cmd: true,
    };
    pub const CTRL_CMD: Self = Self {
        ctrl: true,
        alt: false,
        shift: false,
        cmd: true,
    };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum KeyCode {
    A,
    B,
    C,
    D,
    E,
    F,
    G,
    H,
    I,
    J,
    K,
    L,
    M,
    N,
    O,
    P,
    Q,
    R,
    S,
    T,
    U,
    V,
    W,
    X,
    Y,
    Z,
    Num0,
    Num1,
    Num2,
    Num3,
    Num4,
    Num5,
    Num6,
    Num7,
    Num8,
    Num9,
    F1,
    F2,
    F3,
    F4,
    F5,
    F6,
    F7,
    F8,
    F9,
    F10,
    F11,
    F12,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    Enter,
    Escape,
    Tab,
    Backspace,
    Delete,
    Insert,
    Space,
    Slash,
    Backtick,
    OpenBracket,
    CloseBracket,
    Period,
    Comma,
    Quote,
    Plus,
    Minus,
}

impl fmt::Display for KeyCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self {
            KeyCode::A => "A",
            KeyCode::B => "B",
            KeyCode::C => "C",
            KeyCode::D => "D",
            KeyCode::E => "E",
            KeyCode::F => "F",
            KeyCode::G => "G",
            KeyCode::H => "H",
            KeyCode::I => "I",
            KeyCode::J => "J",
            KeyCode::K => "K",
            KeyCode::L => "L",
            KeyCode::M => "M",
            KeyCode::N => "N",
            KeyCode::O => "O",
            KeyCode::P => "P",
            KeyCode::Q => "Q",
            KeyCode::R => "R",
            KeyCode::S => "S",
            KeyCode::T => "T",
            KeyCode::U => "U",
            KeyCode::V => "V",
            KeyCode::W => "W",
            KeyCode::X => "X",
            KeyCode::Y => "Y",
            KeyCode::Z => "Z",
            KeyCode::Num0 => "0",
            KeyCode::Num1 => "1",
            KeyCode::Num2 => "2",
            KeyCode::Num3 => "3",
            KeyCode::Num4 => "4",
            KeyCode::Num5 => "5",
            KeyCode::Num6 => "6",
            KeyCode::Num7 => "7",
            KeyCode::Num8 => "8",
            KeyCode::Num9 => "9",
            KeyCode::F1 => "F1",
            KeyCode::F2 => "F2",
            KeyCode::F3 => "F3",
            KeyCode::F4 => "F4",
            KeyCode::F5 => "F5",
            KeyCode::F6 => "F6",
            KeyCode::F7 => "F7",
            KeyCode::F8 => "F8",
            KeyCode::F9 => "F9",
            KeyCode::F10 => "F10",
            KeyCode::F11 => "F11",
            KeyCode::F12 => "F12",
            KeyCode::Up => "Up",
            KeyCode::Down => "Down",
            KeyCode::Left => "Left",
            KeyCode::Right => "Right",
            KeyCode::Home => "Home",
            KeyCode::End => "End",
            KeyCode::PageUp => "PageUp",
            KeyCode::PageDown => "PageDown",
            KeyCode::Enter => "Enter",
            KeyCode::Escape => "Esc",
            KeyCode::Tab => "Tab",
            KeyCode::Backspace => "Backspace",
            KeyCode::Delete => "Delete",
            KeyCode::Insert => "Insert",
            KeyCode::Space => "Space",
            KeyCode::Slash => "/",
            KeyCode::Backtick => "`",
            KeyCode::OpenBracket => "[",
            KeyCode::CloseBracket => "]",
            KeyCode::Period => ".",
            KeyCode::Comma => ",",
            KeyCode::Quote => "'",
            KeyCode::Plus => "+",
            KeyCode::Minus => "-",
        };
        f.write_str(s)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct KeyChord {
    pub mods: Modifiers,
    pub key: KeyCode,
}

impl KeyChord {
    pub const fn new(mods: Modifiers, key: KeyCode) -> Self {
        Self { mods, key }
    }

    pub fn display(&self) -> String {
        let mut parts = Vec::new();
        if self.mods.ctrl {
            parts.push("Ctrl");
        }
        if self.mods.alt {
            parts.push("Alt");
        }
        if self.mods.cmd {
            parts.push("Cmd");
        }
        if self.mods.shift {
            parts.push("Shift");
        }
        let key_s = self.key.to_string();
        if parts.is_empty() {
            key_s
        } else {
            format!("{}+{}", parts.join("+"), key_s)
        }
    }

    pub fn parse(input: &str) -> Option<Self> {
        let trimmed = input.trim();
        if trimmed.is_empty() {
            return None;
        }
        let mut mods = Modifiers::NONE;
        let mut key: Option<KeyCode> = None;

        // Handle literal '+' key (e.g. "+", "Ctrl++", "Ctrl+Shift++") before splitting on '+'
        let tokens_str = if trimmed == "+" {
            key = Some(KeyCode::Plus);
            ""
        } else if let Some(before_plus) = trimmed.strip_suffix('+') {
            let before_trimmed = before_plus.trim_end();
            let prefix = before_trimmed.strip_suffix('+')?;
            if prefix.trim().is_empty() {
                return None;
            }
            key = Some(KeyCode::Plus);
            prefix
        } else {
            trimmed
        };

        if !tokens_str.is_empty() {
            for part in tokens_str.split('+').map(str::trim) {
                let parsed_key = match part.to_ascii_lowercase().as_str() {
                    "ctrl" | "control" => {
                        mods.ctrl = true;
                        continue;
                    }
                    "alt" | "opt" | "option" => {
                        mods.alt = true;
                        continue;
                    }
                    "shift" => {
                        mods.shift = true;
                        continue;
                    }
                    "cmd" | "super" | "meta" => {
                        mods.cmd = true;
                        continue;
                    }
                    "a" => KeyCode::A,
                    "b" => KeyCode::B,
                    "c" => KeyCode::C,
                    "d" => KeyCode::D,
                    "e" => KeyCode::E,
                    "f" => KeyCode::F,
                    "g" => KeyCode::G,
                    "h" => KeyCode::H,
                    "i" => KeyCode::I,
                    "j" => KeyCode::J,
                    "k" => KeyCode::K,
                    "l" => KeyCode::L,
                    "m" => KeyCode::M,
                    "n" => KeyCode::N,
                    "o" => KeyCode::O,
                    "p" => KeyCode::P,
                    "q" => KeyCode::Q,
                    "r" => KeyCode::R,
                    "s" => KeyCode::S,
                    "t" => KeyCode::T,
                    "u" => KeyCode::U,
                    "v" => KeyCode::V,
                    "w" => KeyCode::W,
                    "x" => KeyCode::X,
                    "y" => KeyCode::Y,
                    "z" => KeyCode::Z,
                    "0" => KeyCode::Num0,
                    "1" => KeyCode::Num1,
                    "2" => KeyCode::Num2,
                    "3" => KeyCode::Num3,
                    "4" => KeyCode::Num4,
                    "5" => KeyCode::Num5,
                    "6" => KeyCode::Num6,
                    "7" => KeyCode::Num7,
                    "8" => KeyCode::Num8,
                    "9" => KeyCode::Num9,
                    "f1" => KeyCode::F1,
                    "f2" => KeyCode::F2,
                    "f3" => KeyCode::F3,
                    "f4" => KeyCode::F4,
                    "f5" => KeyCode::F5,
                    "f6" => KeyCode::F6,
                    "f7" => KeyCode::F7,
                    "f8" => KeyCode::F8,
                    "f9" => KeyCode::F9,
                    "f10" => KeyCode::F10,
                    "f11" => KeyCode::F11,
                    "f12" => KeyCode::F12,
                    "up" => KeyCode::Up,
                    "down" => KeyCode::Down,
                    "left" => KeyCode::Left,
                    "right" => KeyCode::Right,
                    "home" => KeyCode::Home,
                    "end" => KeyCode::End,
                    "pageup" => KeyCode::PageUp,
                    "pagedown" => KeyCode::PageDown,
                    "enter" | "return" => KeyCode::Enter,
                    "esc" | "escape" => KeyCode::Escape,
                    "tab" => KeyCode::Tab,
                    "backspace" => KeyCode::Backspace,
                    "delete" | "del" => KeyCode::Delete,
                    "insert" | "ins" => KeyCode::Insert,
                    "space" => KeyCode::Space,
                    "/" => KeyCode::Slash,
                    "`" | "~" => KeyCode::Backtick,
                    "[" => KeyCode::OpenBracket,
                    "]" => KeyCode::CloseBracket,
                    "." => KeyCode::Period,
                    "," | "comma" => KeyCode::Comma,
                    "'" => KeyCode::Quote,
                    "=" | "plus" => KeyCode::Plus,
                    "-" => KeyCode::Minus,
                    _ => return None,
                };
                if key.is_some() {
                    return None;
                }
                key = Some(parsed_key);
            }
        }
        Some(KeyChord { mods, key: key? })
    }
}

//! Global Hotkeys with Q26 Typing-Focus Safety, 3-Pedal USB HID Foot Pedal default (Q44),
//! cross-platform hotkey registration trait, and `resonate-profile.json` portable export (Q59).

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::command::{ControlAction, ControlEvent, ControlSource};
use crate::error::Result;
use crate::midi::MidiBindingKey;

/// Keyboard key identifier for cross-platform global hotkey registration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum KeyCode {
    Space,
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
    Char(char),
}

impl KeyCode {
    /// Returns `true` for hardware function keys (`F1..F12`) that remain active while typing (Q26).
    pub const fn is_function_key(self) -> bool {
        matches!(
            self,
            Self::F1
                | Self::F2
                | Self::F3
                | Self::F4
                | Self::F5
                | Self::F6
                | Self::F7
                | Self::F8
                | Self::F9
                | Self::F10
                | Self::F11
                | Self::F12
        )
    }

    /// Map to Windows Win32 Virtual-Key code (`VK_*`) for `RegisterHotKey`.
    pub const fn windows_vk(self) -> u32 {
        match self {
            Self::Space => 0x20,
            Self::F1 => 0x70,
            Self::F2 => 0x71,
            Self::F3 => 0x72,
            Self::F4 => 0x73,
            Self::F5 => 0x74,
            Self::F6 => 0x75,
            Self::F7 => 0x76,
            Self::F8 => 0x77,
            Self::F9 => 0x78,
            Self::F10 => 0x79,
            Self::F11 => 0x7A,
            Self::F12 => 0x7B,
            Self::Char(c) => (c.to_ascii_uppercase()) as u32,
        }
    }
}

/// Modifier key bitmask for global hotkey chords.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct KeyModifiers {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
}

impl KeyModifiers {
    pub const NONE: Self = Self {
        ctrl: false,
        alt: false,
        shift: false,
    };

    pub const CTRL: Self = Self {
        ctrl: true,
        alt: false,
        shift: false,
    };

    pub const fn has_command_modifier(self) -> bool {
        self.ctrl || self.alt
    }

    /// Windows `RegisterHotKey` `fsModifiers` bitmask (`MOD_ALT=1, MOD_CONTROL=2, MOD_SHIFT=4`).
    pub const fn windows_mod_flags(self) -> u32 {
        (if self.alt { 0x0001 } else { 0 })
            | (if self.ctrl { 0x0002 } else { 0 })
            | (if self.shift { 0x0004 } else { 0 })
    }
}

/// Complete hotkey chord (`modifiers + key`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct HotkeyChord {
    pub key: KeyCode,
    pub modifiers: KeyModifiers,
}

impl HotkeyChord {
    pub const fn bare(key: KeyCode) -> Self {
        Self {
            key,
            modifiers: KeyModifiers::NONE,
        }
    }

    pub const fn with_ctrl(key: KeyCode) -> Self {
        Self {
            key,
            modifiers: KeyModifiers::CTRL,
        }
    }

    /// Q26: Bare non-function keys (such as `Space` or single letters) must disable automatically
    /// when a text input field has focus; modifier combos and function keys ALWAYS fire.
    pub const fn allowed_while_typing(self) -> bool {
        self.modifiers.has_command_modifier() || self.key.is_function_key()
    }
}

/// Platform global hotkey registration backend (Win32 `RegisterHotKey` or deterministic mock).
pub trait HotkeyBackend: Send {
    fn register(&mut self, id: u32, chord: HotkeyChord) -> Result<()>;
    fn unregister(&mut self, id: u32) -> Result<()>;
}

/// Deterministic in-memory hotkey backend for Linux & unit/integration verification.
#[derive(Debug, Default)]
pub struct MockHotkeyBackend {
    pub registered: HashMap<u32, HotkeyChord>,
}

impl HotkeyBackend for MockHotkeyBackend {
    fn register(&mut self, id: u32, chord: HotkeyChord) -> Result<()> {
        self.registered.insert(id, chord);
        Ok(())
    }

    fn unregister(&mut self, id: u32) -> Result<()> {
        self.registered.remove(&id);
        Ok(())
    }
}

/// Global hotkey manager enforcing Q26 typing-focus safety (`SPEC.md` §2.2.6).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HotkeyMap {
    pub bindings: Vec<(HotkeyChord, ControlAction)>,
}

impl Default for HotkeyMap {
    fn default() -> Self {
        Self {
            bindings: vec![
                (HotkeyChord::bare(KeyCode::F9), ControlAction::Record),
                (HotkeyChord::bare(KeyCode::F10), ControlAction::Stop),
                (HotkeyChord::bare(KeyCode::F11), ControlAction::MarkCircle),
                (
                    HotkeyChord::bare(KeyCode::F12),
                    ControlAction::MarkFalseTake,
                ),
                (
                    HotkeyChord::bare(KeyCode::F8),
                    ControlAction::SlateLatchToggle,
                ),
                (
                    HotkeyChord::bare(KeyCode::F7),
                    ControlAction::PrivateLineLatchToggle,
                ),
                (
                    HotkeyChord::with_ctrl(KeyCode::Char('r')),
                    ControlAction::ToggleRecord,
                ),
                (
                    HotkeyChord::bare(KeyCode::Space),
                    ControlAction::ToggleRecord,
                ),
            ],
        }
    }
}

impl HotkeyMap {
    /// Register all bindings that are safe to register globally with `backend`.
    pub fn register_all(&self, backend: &mut dyn HotkeyBackend) -> Result<usize> {
        let mut count = 0usize;
        for (idx, (chord, _)) in self.bindings.iter().enumerate() {
            if chord.allowed_while_typing() {
                backend.register((idx + 1) as u32, *chord)?;
                count += 1;
            }
        }
        Ok(count)
    }

    /// Dispatch a key event respecting Q26 (`text_input_focused` suppresses bare keys like `Space`).
    pub fn dispatch(&self, chord: HotkeyChord, text_input_focused: bool) -> Option<ControlEvent> {
        if text_input_focused && !chord.allowed_while_typing() {
            return None;
        }
        self.bindings
            .iter()
            .find(|(c, _)| *c == chord)
            .map(|(_, action)| ControlEvent::now(ControlSource::Hotkey, action.clone()))
    }
}

/// Physical 3-pedal USB HID foot switch positions (Q44).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PedalSlot {
    Left,
    Center,
    Right,
}

/// Behavior for one USB foot pedal slot (edge toggle or momentary PTT).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum PedalBinding {
    OnPress(ControlAction),
    Momentary {
        on_press: ControlAction,
        on_release: ControlAction,
    },
}

/// 3-Pedal USB HID Foot Pedal mapping (Q44 default: Left=False Take, Center=Rec/Stop, Right=PTT Slate).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FootPedalMap {
    pub left: PedalBinding,
    pub center: PedalBinding,
    pub right: PedalBinding,
}

impl Default for FootPedalMap {
    fn default() -> Self {
        Self {
            left: PedalBinding::OnPress(ControlAction::MarkFalseTake),
            center: PedalBinding::OnPress(ControlAction::ToggleRecord),
            right: PedalBinding::Momentary {
                on_press: ControlAction::SlatePtt { active: true },
                on_release: ControlAction::SlatePtt { active: false },
            },
        }
    }
}

/// Stateful USB HID foot-pedal bitmask decoder (bit 0 = Left, bit 1 = Center, bit 2 = Right).
/// Works identically even while typing Notes (Q26).
#[derive(Debug, Default)]
pub struct FootPedalDecoder {
    pub map: FootPedalMap,
    last_mask: u8,
}

impl FootPedalDecoder {
    pub fn new(map: FootPedalMap) -> Self {
        Self { map, last_mask: 0 }
    }

    /// Process a raw HID pedal bitmask (`0b001` Left, `0b010` Center, `0b100` Right) and emit
    /// edge/PTT `ControlEvent`s.
    pub fn process_hid_mask(&mut self, mask: u8) -> Vec<ControlEvent> {
        let mut events = Vec::new();
        let slots = [
            (0x01u8, &self.map.left),
            (0x02u8, &self.map.center),
            (0x04u8, &self.map.right),
        ];

        for (bit, binding) in slots {
            let was_down = (self.last_mask & bit) != 0;
            let is_down = (mask & bit) != 0;
            if was_down == is_down {
                continue;
            }
            match binding {
                PedalBinding::OnPress(action) if is_down => {
                    events.push(ControlEvent::now(ControlSource::FootPedal, action.clone()));
                }
                PedalBinding::OnPress(_) => {}
                PedalBinding::Momentary {
                    on_press,
                    on_release,
                } => {
                    let act = if is_down { on_press } else { on_release };
                    events.push(ControlEvent::now(ControlSource::FootPedal, act.clone()));
                }
            }
        }

        self.last_mask = mask & 0x07;
        events
    }
}

/// Portable control profile section exported/imported inside `resonate-profile.json` (Q59).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ControlProfile {
    pub hotkeys: HotkeyMap,
    pub foot_pedals: FootPedalMap,
    pub midi_bindings: Vec<(MidiBindingKey, ControlAction)>,
}

impl ControlProfile {
    pub fn to_json_pretty(&self) -> Result<String> {
        Ok(serde_json::to_string_pretty(self)?)
    }

    pub fn from_json(json: &str) -> Result<Self> {
        Ok(serde_json::from_str(json)?)
    }
}

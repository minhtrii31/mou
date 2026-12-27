//! Virtual key codes for the current keyboard layout.

use crate::cf;
use crate::ffi;
use mou_core::keys::{Combo, KEYS, Key, KeyKind};
use mou_core::types::Mods;
use objc2_core_foundation::CFData;
use std::collections::HashMap;

/// Which key types which character. Keys such as Return have fixed codes and need no lookup.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeyMap {
    plain: HashMap<char, u16>,
    /// Some layouts, such as "Dvorak - QWERTY ⌘", change while Command is held.
    command: HashMap<char, u16>,
}

impl KeyMap {
    /// Reads the current layout. Must be called on the main thread.
    pub fn current(_: objc2::MainThreadMarker) -> Self {
        // SAFETY: called on the main thread, as the function demands; the result is owned.
        let Some(source) = (unsafe { cf::owned(ffi::TISCopyCurrentKeyboardLayoutInputSource()) }) else {
            return Self::default();
        };
        // SAFETY: `source` is valid, the key is a constant, and the result is borrowed from the source.
        let data = unsafe {
            cf::shared(ffi::TISGetInputSourceProperty(
                cf::ptr(&*source),
                ffi::kTISPropertyUnicodeKeyLayoutData,
            ))
        };
        let Some(data) = data.and_then(|d| d.downcast::<CFData>().ok()) else { return Self::default() };
        const COMMAND: u32 = 1;
        Self { plain: Self::read(&data, 0), command: Self::read(&data, COMMAND) }
    }

    fn read(layout: &CFData, modifiers: u32) -> HashMap<char, u16> {
        const DISPLAY: u16 = 3;
        const NO_DEAD_KEYS: u32 = 1;
        let mut out = HashMap::new();
        // The number pad comes later and must not replace the normal keys.
        for code in 0..0x33_u16 {
            let (mut dead, mut len, mut text) = (0_u32, 0_usize, [0_u16; 4]);
            // SAFETY: `layout` holds the layout table; the output pointers and the capacity match.
            let status = unsafe {
                ffi::UCKeyTranslate(
                    layout.byte_ptr().cast(),
                    code,
                    DISPLAY,
                    modifiers,
                    ffi::LMGetKbdType().into(),
                    NO_DEAD_KEYS,
                    &raw mut dead,
                    text.len(),
                    &raw mut len,
                    text.as_mut_ptr(),
                )
            };
            if status == 0
                && len == 1
                && let Some(c) = char::from_u32(text[0].into())
            {
                out.entry(c.to_ascii_lowercase()).or_insert(code);
            }
        }
        out
    }

    pub fn code(&self, key: Key, mods: Mods) -> u16 {
        let def = key.def();
        match def.kind {
            KeyKind::Char(c) => {
                let map = if mods.has(Mods::CMD) { &self.command } else { &self.plain };
                map.get(&c).copied().unwrap_or(def.code)
            }
            _ => def.code,
        }
    }

    /// The codes of a combination, in order.
    pub fn codes(&self, combo: &Combo) -> Vec<(u16, Option<Mods>)> {
        let mods = combo.mods();
        combo.0.iter().map(|k| (self.code(*k, mods), k.modifier())).collect()
    }

    /// Which key has this code, for recording a shortcut.
    pub fn key(&self, code: u16) -> Option<Key> {
        let typed = self.plain.iter().find(|(_, c)| **c == code).and_then(|(ch, _)| Key::from_char(*ch));
        typed.or_else(|| {
            KEYS.iter()
                .find(|k| k.code == code && !matches!(k.kind, KeyKind::Char(_)))
                .and_then(|k| k.name.parse().ok())
        })
    }
}

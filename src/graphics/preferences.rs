//! Persistent desktop preferences stored in the ParagonOS filesystem.
//!
//! The compact record is versioned and checksummed. Invalid or old records are
//! ignored safely and defaults remain available; no heap allocation is used.

use super::identity::IdentityMode;
use super::theme::{Theme, Wallpaper};

const SETTINGS_PATH: &[u8] = b"/system/desktop.cfg";
const SETTINGS_DIR: &[u8] = b"/system";
const RECORD_LEN: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DesktopPreferences {
    pub theme: Theme,
    pub wallpaper: Wallpaper,
    pub identity: IdentityMode,
}

impl DesktopPreferences {
    fn encode(self) -> [u8; RECORD_LEN] {
        let mut record = [0u8; RECORD_LEN];
        record[0] = b'P'; record[1] = b'D'; record[2] = b'S'; record[3] = 1;
        record[4] = self.theme.index();
        record[5] = self.wallpaper.index();
        record[6] = self.identity.index();
        let checksum = record[..7].iter().fold(0x5Au8, |sum, byte| sum ^ *byte);
        record[7] = checksum;
        record
    }

    fn decode(record: &[u8; RECORD_LEN]) -> Option<Self> {
        let checksum = record[..7].iter().fold(0x5Au8, |sum, byte| sum ^ *byte);
        if &record[..4] != b"PDS\x01" || record[7] != checksum { return None; }
        Some(Self {
            theme: Theme::from_index(record[4])?,
            wallpaper: Wallpaper::from_index(record[5])?,
            identity: IdentityMode::from_index(record[6])?,
        })
    }

    pub fn load() -> Option<Self> { Self::load_at(SETTINGS_PATH) }

    pub fn save(self) -> bool {
        // Existing directories return an error from create; that is expected.
        let _ = crate::fs::create(SETTINGS_DIR, true);
        self.save_at(SETTINGS_PATH)
    }

    fn load_at(path: &[u8]) -> Option<Self> {
        let mut bytes = [0u8; RECORD_LEN];
        let count = crate::fs::read(path, &mut bytes).ok()?;
        if count != RECORD_LEN { return None; }
        Self::decode(&bytes)
    }

    fn save_at(self, path: &[u8]) -> bool {
        let bytes = self.encode();
        if crate::fs::write(path, &bytes).is_ok() { return true; }
        if crate::fs::create(path, false).is_err() { return false; }
        crate::fs::write(path, &bytes).is_ok()
    }
}

/// Exercise settings serialization and real persistent filesystem read/write.
pub fn self_test() -> bool {
    const TEST_PATH: &[u8] = b"/.paragon-desktop-settings-test";
    let _ = crate::fs::remove(TEST_PATH);
    let expected = DesktopPreferences {
        theme: Theme::Aurora,
        wallpaper: Wallpaper::EmberDusk,
        identity: IdentityMode::Creative,
    };
    let mut corrupt = expected.encode();
    corrupt[7] ^= 1;
    if DesktopPreferences::decode(&corrupt).is_some() { return false; }
    let saved = expected.save_at(TEST_PATH);
    let loaded = if saved { DesktopPreferences::load_at(TEST_PATH) } else { None };
    let removed = crate::fs::remove(TEST_PATH).is_ok();
    saved && loaded == Some(expected) && removed
}

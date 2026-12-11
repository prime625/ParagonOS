//! Allocation-free file manager model backed by the persistent ParagonFS API.
//! Directory entries are supplied by the filesystem; this module owns only
//! bounded UI state and never allocates.

const PATH_CAPACITY: usize = 128;
const LIST_CAPACITY: usize = 1088;
const VISIBLE_ROWS: usize = 7;
const PREVIEW_CAPACITY: usize = 256;
const EDITOR_CAPACITY: usize = 512;

pub struct FileManager {
    path: [u8; PATH_CAPACITY],
    path_len: usize,
    listing: [u8; LIST_CAPACITY],
    listing_len: usize,
    selected: usize,
    scroll_top: usize,
    preview: [u8; PREVIEW_CAPACITY],
    preview_len: usize,
    status: &'static str,
    editor_open: bool,
    edit_path: [u8; PATH_CAPACITY],
    edit_path_len: usize,
    edit_buffer: [u8; EDITOR_CAPACITY],
    edit_len: usize,
    edit_cursor: usize,
    editor_top_line: usize,
    editor_left_column: usize,
    edit_dirty: bool,
}

impl FileManager {
    pub const fn new() -> Self {
        let mut path = [0u8; PATH_CAPACITY];
        path[0] = b'/';
        Self {
            path, path_len: 1, listing: [0; LIST_CAPACITY], listing_len: 0,
            selected: 0, scroll_top: 0, preview: [0; PREVIEW_CAPACITY], preview_len: 0,
            status: "OPEN A FILE TO PREVIEW IT",
            editor_open: false, edit_path: [0; PATH_CAPACITY], edit_path_len: 0,
            edit_buffer: [0; EDITOR_CAPACITY], edit_len: 0, edit_cursor: 0,
            editor_top_line: 0, editor_left_column: 0, edit_dirty: false,
        }
    }

    pub fn refresh(&mut self) {
        self.listing.fill(0);
        self.listing_len = 0;
        self.selected = 0;
        self.scroll_top = 0;
        self.preview_len = 0;
        match crate::fs::list(&self.path[..self.path_len], &mut self.listing) {
            Ok(count) => {
                self.listing_len = count;
                self.status = if count == 0 { "THIS FOLDER IS EMPTY" } else { "SELECT A FILE OR FOLDER" };
            }
            Err(_) => self.status = "UNABLE TO READ THIS FOLDER",
        }
    }

    fn select_last_entry(&mut self) {
        let count = self.entry_count();
        if count == 0 { self.selected = 0; self.scroll_top = 0; return; }
        self.selected = count - 1;
        if self.selected >= self.scroll_top.saturating_add(VISIBLE_ROWS) {
            self.scroll_top = self.selected + 1 - VISIBLE_ROWS;
        }
    }

    pub fn path_text(&self) -> &str {
        core::str::from_utf8(&self.path[..self.path_len]).unwrap_or("/")
    }

    pub fn status(&self) -> &'static str { self.status }
    pub fn selected(&self) -> usize { self.selected }
    pub fn visible_index(&self, row: usize) -> usize { self.scroll_top.saturating_add(row) }
    pub fn preview_text(&self) -> Option<&str> {
        if self.preview_len == 0 { return None; }
        core::str::from_utf8(&self.preview[..self.preview_len]).ok()
    }

    pub fn entry_count(&self) -> usize {
        self.listing[..self.listing_len].iter().filter(|byte| **byte == b'\n').count()
    }

    pub fn entry(&self, index: usize) -> Option<&[u8]> {
        let mut current = 0usize;
        let mut start = 0usize;
        for end in 0..self.listing_len {
            if self.listing[end] == b'\n' {
                if current == index { return Some(&self.listing[start..end]); }
                current += 1;
                start = end + 1;
            }
        }
        None
    }

    pub fn scroll_by(&mut self, delta: isize) {
        let count = self.entry_count();
        if count <= VISIBLE_ROWS { self.scroll_top = 0; return; }
        let max_top = count - VISIBLE_ROWS;
        self.scroll_top = if delta < 0 { self.scroll_top.saturating_sub(delta.unsigned_abs()) }
            else { self.scroll_top.saturating_add(delta as usize).min(max_top) };
        self.selected = self.selected.clamp(self.scroll_top, (self.scroll_top + VISIBLE_ROWS - 1).min(count - 1));
        self.preview_len = 0;
        self.status = "SCROLLED FILE LIST";
    }

    pub fn move_selection(&mut self, delta: isize) {
        let count = self.entry_count();
        if count == 0 { self.selected = 0; return; }
        self.selected = if delta < 0 { self.selected.saturating_sub(1) }
            else { self.selected.saturating_add(1).min(count - 1) };
        if self.selected < self.scroll_top { self.scroll_top = self.selected; }
        if self.selected >= self.scroll_top.saturating_add(VISIBLE_ROWS) {
            self.scroll_top = self.selected + 1 - VISIBLE_ROWS;
        }
        self.preview_len = 0;
        self.status = "PRESS ENTER TO OPEN";
    }

    fn build_child_path(&self, name: &[u8], out: &mut [u8; PATH_CAPACITY]) -> Option<usize> {
        if name.is_empty() || name.len() >= 33 { return None; }
        let mut len = self.path_len;
        out[..len].copy_from_slice(&self.path[..len]);
        if len > 1 && out[len - 1] != b'/' {
            if len >= PATH_CAPACITY - 1 { return None; }
            out[len] = b'/'; len += 1;
        }
        if len.checked_add(name.len())? > PATH_CAPACITY - 1 { return None; }
        out[len..len + name.len()].copy_from_slice(name);
        Some(len + name.len())
    }

    pub fn activate_selected(&mut self) -> bool { self.activate_entry(self.selected) }

    pub fn activate_entry(&mut self, index: usize) -> bool {
        let Some(entry) = self.entry(index) else { return false; };
        if entry.is_empty() { return false; }
        let is_dir = entry.last() == Some(&b'/');
        let name = if is_dir { &entry[..entry.len() - 1] } else { entry };
        let mut child = [0u8; PATH_CAPACITY];
        let Some(child_len) = self.build_child_path(name, &mut child) else { return false; };
        if is_dir {
            self.path = child;
            self.path_len = child_len;
            self.refresh();
            return true;
        }
        self.selected = index;
        if self.selected < self.scroll_top { self.scroll_top = self.selected; }
        if self.selected >= self.scroll_top.saturating_add(VISIBLE_ROWS) {
            self.scroll_top = self.selected + 1 - VISIBLE_ROWS;
        }
        self.preview.fill(0);
        self.preview_len = 0;
        match crate::fs::read(&child[..child_len], &mut self.preview) {
            Ok(count) => {
                self.preview_len = count;
                self.status = if count == 0 { "EMPTY FILE" } else { "FILE PREVIEW" };
            }
            Err(_) => self.status = "UNABLE TO READ FILE",
        }
        true
    }

    pub fn go_parent(&mut self) -> bool {
        if self.path_len <= 1 { return false; }
        let mut end = self.path_len;
        while end > 1 && self.path[end - 1] == b'/' { end -= 1; }
        let slash = self.path[..end].iter().rposition(|byte| *byte == b'/').unwrap_or(0);
        self.path_len = if slash == 0 { 1 } else { slash };
        self.path[self.path_len] = 0;
        self.refresh();
        true
    }

    /// Create a uniquely named starter text file in the current directory.
    /// Names are deliberately simple because ParagonFS currently supports a
    /// restricted ASCII filename alphabet and a fixed number of nodes.
    pub fn create_new_file(&mut self) -> bool {
        for number in b'1'..=b'9' {
            let mut name = [0u8; 32];
            let prefix = b"new-file-";
            let suffix = b".txt";
            let name_len = prefix.len() + 1 + suffix.len();
            name[..prefix.len()].copy_from_slice(prefix);
            name[prefix.len()] = number;
            name[prefix.len() + 1..name_len].copy_from_slice(suffix);
            let mut path = [0u8; PATH_CAPACITY];
            let Some(path_len) = self.build_child_path(&name[..name_len], &mut path) else {
                self.status = "PATH IS TOO LONG";
                return false;
            };
            match crate::fs::create(&path[..path_len], false) {
                Ok(()) => {
                    if crate::fs::write(&path[..path_len], b"Created with ParagonOS.\n").is_err() {
                        let _ = crate::fs::remove(&path[..path_len]);
                        self.status = "FILE WRITE FAILED";
                        return false;
                    }
                    self.refresh();
                    self.select_last_entry();
                    self.status = "CREATED NEW TEXT FILE";
                    return true;
                }
                Err(-17) => continue,
                Err(_) => {
                    self.status = "COULD NOT CREATE FILE";
                    return false;
                }
            }
        }
        self.status = "NO FREE FILE NAME";
        false
    }

    /// Create a uniquely named directory in the current directory.
    pub fn create_new_folder(&mut self) -> bool {
        for number in b'1'..=b'9' {
            let mut name = [0u8; 32];
            let prefix = b"new-folder-";
            let name_len = prefix.len() + 1;
            name[..prefix.len()].copy_from_slice(prefix);
            name[prefix.len()] = number;
            let mut path = [0u8; PATH_CAPACITY];
            let Some(path_len) = self.build_child_path(&name[..name_len], &mut path) else {
                self.status = "PATH IS TOO LONG";
                return false;
            };
            match crate::fs::create(&path[..path_len], true) {
                Ok(()) => {
                    self.refresh();
                    self.select_last_entry();
                    self.status = "CREATED NEW FOLDER";
                    return true;
                }
                Err(-17) => continue,
                Err(_) => {
                    self.status = "COULD NOT CREATE FOLDER";
                    return false;
                }
            }
        }
        self.status = "NO FREE FOLDER NAME";
        false
    }

    /// Remove the selected file or an empty selected directory. ParagonFS
    /// rejects non-empty directories, so this operation cannot recursively
    /// delete user data.
    pub fn delete_selected(&mut self) -> bool {
        let Some(entry) = self.entry(self.selected) else {
            self.status = "NOTHING SELECTED";
            return false;
        };
        let name = if entry.last() == Some(&b'/') { &entry[..entry.len() - 1] } else { entry };
        let mut path = [0u8; PATH_CAPACITY];
        let Some(path_len) = self.build_child_path(name, &mut path) else {
            self.status = "INVALID SELECTED PATH";
            return false;
        };
        match crate::fs::remove(&path[..path_len]) {
            Ok(()) => {
                self.refresh();
                self.status = "ITEM DELETED";
                true
            }
            Err(-39) => { self.status = "FOLDER IS NOT EMPTY"; false }
            Err(_) => { self.status = "DELETE FAILED"; false }
        }
    }

    pub fn editor_open(&self) -> bool { self.editor_open }

    pub fn editor_text(&self) -> &str {
        core::str::from_utf8(&self.edit_buffer[..self.edit_len]).unwrap_or("")
    }

    fn line_bounds(&self, wanted_line: usize) -> Option<(usize, usize)> {
        let mut line = 0usize;
        let mut start = 0usize;
        for index in 0..self.edit_len {
            if self.edit_buffer[index] == b'\\n' {
                if line == wanted_line { return Some((start, index)); }
                line += 1;
                start = index + 1;
            }
        }
        if line == wanted_line { Some((start, self.edit_len)) } else { None }
    }

    fn cursor_line_column(&self) -> (usize, usize) {
        let mut line = 0usize;
        let mut start = 0usize;
        for index in 0..self.edit_cursor {
            if self.edit_buffer[index] == b'\\n' {
                line += 1;
                start = index + 1;
            }
        }
        (line, self.edit_cursor.saturating_sub(start))
    }

    fn ensure_editor_cursor_visible(&mut self) {
        const VISIBLE_LINES: usize = 7;
        const VISIBLE_COLUMNS: usize = 48;
        let (line, column) = self.cursor_line_column();
        if line < self.editor_top_line { self.editor_top_line = line; }
        if line >= self.editor_top_line + VISIBLE_LINES {
            self.editor_top_line = line + 1 - VISIBLE_LINES;
        }
        if column < self.editor_left_column { self.editor_left_column = column; }
        if column >= self.editor_left_column + VISIBLE_COLUMNS {
            self.editor_left_column = column + 1 - VISIBLE_COLUMNS;
        }
    }

    pub fn editor_visible_line(&self, row: usize) -> Option<&str> {
        let (start, end) = self.line_bounds(self.editor_top_line.saturating_add(row))?;
        let left = self.editor_left_column.min(end.saturating_sub(start));
        let right = (left + 48).min(end - start);
        core::str::from_utf8(&self.edit_buffer[start + left..start + right]).ok()
    }

    pub fn editor_cursor_position(&self) -> (usize, usize) {
        let (line, column) = self.cursor_line_column();
        (line.saturating_sub(self.editor_top_line), column.saturating_sub(self.editor_left_column))
    }

    /// Open the selected regular file in the bounded in-memory text editor.
    pub fn open_editor_selected(&mut self) -> bool {
        let Some(entry) = self.entry(self.selected) else {
            self.status = "SELECT A FILE TO EDIT";
            return false;
        };
        if entry.is_empty() || entry.last() == Some(&b'/') {
            self.status = "FOLDERS CANNOT BE EDITED";
            return false;
        }
        let mut path = [0u8; PATH_CAPACITY];
        let Some(path_len) = self.build_child_path(entry, &mut path) else {
            self.status = "PATH IS TOO LONG";
            return false;
        };
        self.edit_buffer.fill(0);
        match crate::fs::read(&path[..path_len], &mut self.edit_buffer) {
            Ok(count) => {
                self.edit_path = path;
                self.edit_path_len = path_len;
                self.edit_len = count;
                self.edit_cursor = count;
                self.editor_top_line = 0;
                self.editor_left_column = 0;
                self.ensure_editor_cursor_visible();
                self.edit_dirty = false;
                self.editor_open = true;
                self.status = "EDITOR OPEN - CTRL+S TO SAVE";
                true
            }
            Err(_) => {
                self.status = "UNABLE TO OPEN EDITOR";
                false
            }
        }
    }

    pub fn close_editor(&mut self) {
        if self.edit_dirty {
            self.status = "UNSAVED CHANGES - CTRL+S BEFORE CLOSING";
            return;
        }
        self.editor_open = false;
        self.status = "EDITOR CLOSED";
    }

    /// Save the complete bounded editor buffer through ParagonFS.
    pub fn save_editor(&mut self) -> bool {
        if !self.editor_open || self.edit_path_len == 0 {
            self.status = "NO FILE IS OPEN";
            return false;
        }
        match crate::fs::write(&self.edit_path[..self.edit_path_len], &self.edit_buffer[..self.edit_len]) {
            Ok(written) if written == self.edit_len => {
                self.preview.fill(0);
                let preview_len = self.edit_len.min(PREVIEW_CAPACITY);
                self.preview[..preview_len].copy_from_slice(&self.edit_buffer[..preview_len]);
                self.preview_len = preview_len;
                self.edit_dirty = false;
                self.status = "FILE SAVED TO PERSISTENT STORAGE";
                true
            }
            _ => {
                self.status = "SAVE FAILED - FILE UNCHANGED";
                false
            }
        }
    }

    fn mark_editor_changed(&mut self) {
        self.edit_dirty = true;
        self.status = "UNSAVED EDITS - CTRL+S TO SAVE";
        self.ensure_editor_cursor_visible();
    }

    fn insert_editor_byte(&mut self, byte: u8) -> bool {
        if self.edit_len >= EDITOR_CAPACITY {
            self.status = "FILE LIMIT REACHED (512 BYTES)";
            return false;
        }
        for index in (self.edit_cursor..self.edit_len).rev() {
            self.edit_buffer[index + 1] = self.edit_buffer[index];
        }
        self.edit_buffer[self.edit_cursor] = byte;
        self.edit_len += 1;
        self.edit_cursor += 1;
        self.mark_editor_changed();
        true
    }

    fn move_editor_vertical(&mut self, down: bool) {
        let (line, column) = self.cursor_line_column();
        let target_line = if down { line.saturating_add(1) } else { line.saturating_sub(1) };
        if let Some((start, end)) = self.line_bounds(target_line) {
            self.edit_cursor = start + column.min(end - start);
            self.ensure_editor_cursor_visible();
        }
    }

    /// Handle editing and navigation using Linux input keycodes. The editor
    /// remains byte-oriented and accepts printable US-ASCII only.
    pub fn handle_editor_key(&mut self, code: u16, shift: bool, control: bool) -> bool {
        if !self.editor_open { return false; }
        if control && code == 31 { return self.save_editor(); }
        match code {
            105 => { self.edit_cursor = self.edit_cursor.saturating_sub(1); self.ensure_editor_cursor_visible(); return true; }
            106 => { self.edit_cursor = (self.edit_cursor + 1).min(self.edit_len); self.ensure_editor_cursor_visible(); return true; }
            103 => { self.move_editor_vertical(false); return true; }
            108 => { self.move_editor_vertical(true); return true; }
            102 => { let (line, _) = self.cursor_line_column(); if let Some((start, _)) = self.line_bounds(line) { self.edit_cursor = start; } self.ensure_editor_cursor_visible(); return true; }
            107 => { let (line, _) = self.cursor_line_column(); if let Some((_, end)) = self.line_bounds(line) { self.edit_cursor = end; } self.ensure_editor_cursor_visible(); return true; }
            14 => {
                if self.edit_cursor > 0 {
                    for index in self.edit_cursor..self.edit_len { self.edit_buffer[index - 1] = self.edit_buffer[index]; }
                    self.edit_len -= 1;
                    self.edit_cursor -= 1;
                    self.edit_buffer[self.edit_len] = 0;
                    self.mark_editor_changed();
                }
                return true;
            }
            111 => {
                if self.edit_cursor < self.edit_len {
                    for index in self.edit_cursor + 1..self.edit_len { self.edit_buffer[index - 1] = self.edit_buffer[index]; }
                    self.edit_len -= 1;
                    self.edit_buffer[self.edit_len] = 0;
                    self.mark_editor_changed();
                }
                return true;
            }
            28 => { return self.insert_editor_byte(b'\\n'); }
            _ => {}
        }
        if let Some(byte) = keycode_to_ascii(code, shift) {
            let _ = self.insert_editor_byte(byte);
            return true;
        }
        false
    }

    pub fn self_test() -> bool {
        let mut manager = Self::new();
        if manager.path_text() != "/" || manager.entry_count() != 0
            || manager.selected() != 0 || manager.preview_text().is_some() {
            return false;
        }
        let sample = b"item0\nitem1\nitem2\nitem3\nitem4\nitem5\nitem6\nitem7\n";
        manager.listing[..sample.len()].copy_from_slice(sample);
        manager.listing_len = sample.len();
        manager.scroll_by(1);
        if manager.scroll_top != 1 || manager.selected != 1 { return false; }
        manager.scroll_by(-1);
        manager.scroll_top == 0 && manager.selected == 1 && manager.entry_count() == 8
            && keycode_to_ascii(30, false) == Some(b'a')
            && keycode_to_ascii(30, true) == Some(b'A')
            && keycode_to_ascii(2, false) == Some(b'1')
            && Self::editor_navigation_self_test()
    }

    fn editor_navigation_self_test() -> bool {
        let mut editor = Self::new();
        editor.editor_open = true;
        let sample = b"abc\ndef";
        editor.edit_buffer[..sample.len()].copy_from_slice(sample);
        editor.edit_len = sample.len();
        editor.edit_cursor = 1;
        let inserted = editor.handle_editor_key(46, false, false);
        let after_insert = &editor.edit_buffer[..editor.edit_len] == b"acbc\ndef";
        let moved = editor.handle_editor_key(105, false, false)
            && editor.handle_editor_key(111, false, false);
        let after_delete = &editor.edit_buffer[..editor.edit_len] == b"abc\ndef";
        let home_end = editor.handle_editor_key(102, false, false)
            && editor.edit_cursor == 0
            && editor.handle_editor_key(107, false, false)
            && editor.edit_cursor == 3;
        let vertical = editor.handle_editor_key(108, false, false)
            && editor.cursor_line_column() == (1, 3);
        inserted && after_insert && moved && after_delete && home_end && vertical
    }

    /// Exercise the real mounted filesystem without leaving test data behind.
    pub fn filesystem_self_test() -> bool {
        const TEST_PATH: &[u8] = b"/.paragon-fm-test";
        let _ = crate::fs::remove(TEST_PATH);
        if crate::fs::create(TEST_PATH, true).is_err() { return false; }
        let mut manager = Self::new();
        manager.refresh();
        let expected = &b".paragon-fm-test/"[..];
        let found = (0..manager.entry_count()).find(|index| manager.entry(*index) == Some(expected));
        let navigated = match found {
            Some(index) => manager.activate_entry(index) && manager.path_text() == "/.paragon-fm-test",
            None => false,
        };
        let file_created = navigated && manager.create_new_file();
        let file_previewed = file_created
            && manager.entry_count() == 1
            && manager.activate_entry(0)
            && manager.preview_text() == Some("Created with ParagonOS.\n");
        let file_edited = file_previewed && manager.open_editor_selected()
            && manager.handle_editor_key(30, false, false)
            && manager.save_editor()
            && manager.preview_text() == Some("Created with ParagonOS.\na");
        let file_deleted = file_edited && manager.delete_selected() && manager.entry_count() == 0;
        let folder_created = file_deleted && manager.create_new_folder();
        let folder_opened = folder_created && manager.entry_count() == 1
            && manager.activate_entry(0) && manager.path_text() == "/.paragon-fm-test/new-folder-1";
        let folder_returned = folder_opened && manager.go_parent();
        let folder_removed = folder_returned && manager.delete_selected();
        let returned = folder_removed && manager.go_parent() && manager.path_text() == "/";
        let removed = crate::fs::remove(TEST_PATH).is_ok();
        returned && removed
    }
}


fn keycode_to_ascii(code: u16, shift: bool) -> Option<u8> {
    let letter = match code {
        30 => b'a', 48 => b'b', 46 => b'c', 32 => b'd', 18 => b'e',
        33 => b'f', 34 => b'g', 35 => b'h', 23 => b'i', 36 => b'j',
        37 => b'k', 38 => b'l', 50 => b'm', 49 => b'n', 24 => b'o',
        25 => b'p', 16 => b'q', 19 => b'r', 31 => b's', 20 => b't',
        22 => b'u', 47 => b'v', 17 => b'w', 45 => b'x', 21 => b'y', 44 => b'z',
        _ => 0,
    };
    if letter != 0 { return Some(if shift { letter.to_ascii_uppercase() } else { letter }); }
    let digit = match code { 2 => b'1', 3 => b'2', 4 => b'3', 5 => b'4', 6 => b'5',
        7 => b'6', 8 => b'7', 9 => b'8', 10 => b'9', 11 => b'0', _ => 0 };
    if digit != 0 {
        return Some(if shift { match digit { b'1' => b'!', b'2' => b'@', b'3' => b'#',
            b'4' => b'$', b'5' => b'%', b'6' => b'^', b'7' => b'&', b'8' => b'*',
            b'9' => b'(', _ => b')' } } else { digit });
    }
    Some(match code {
        57 => b' ', 12 => if shift { b'_' } else { b'-' },
        13 => if shift { b'+' } else { b'=' },
        26 => if shift { b'{' } else { b'[' }, 27 => if shift { b'}' } else { b']' },
        39 => if shift { b':' } else { b';' }, 40 => if shift { b'"' } else { b'\'' },
        41 => if shift { b'~' } else { b'`' }, 43 => if shift { b'|' } else { b'\\' },
        51 => if shift { b'<' } else { b',' }, 52 => if shift { b'>' } else { b'.' },
        53 => if shift { b'?' } else { b'/' }, _ => return None,
    })
}

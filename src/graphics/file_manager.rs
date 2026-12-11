//! Allocation-free file manager model backed by the persistent ParagonFS API.
//! Directory entries are supplied by the filesystem; this module owns only
//! bounded UI state and never allocates.

const PATH_CAPACITY: usize = 128;
const LIST_CAPACITY: usize = 1088;
const VISIBLE_ROWS: usize = 7;
const PREVIEW_CAPACITY: usize = 256;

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
}

impl FileManager {
    pub const fn new() -> Self {
        let mut path = [0u8; PATH_CAPACITY];
        path[0] = b'/';
        Self {
            path, path_len: 1, listing: [0; LIST_CAPACITY], listing_len: 0,
            selected: 0, scroll_top: 0, preview: [0; PREVIEW_CAPACITY], preview_len: 0,
            status: "OPEN A FILE TO PREVIEW IT",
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
        let file_deleted = file_previewed && manager.delete_selected() && manager.entry_count() == 0;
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

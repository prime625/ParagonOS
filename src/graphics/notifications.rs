//! Native, fixed-capacity notification environment for ParagonOS.
//!
//! The service is deliberately allocation-free so kernel and early userland
//! components can publish notices without depending on a heap-backed runtime.
//! Applications can later reach the same API through a notification syscall.

pub const CAPACITY: usize = 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Priority { Low, Normal, High, Critical }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Notification {
    pub id: u32,
    pub source: &'static str,
    pub title: &'static str,
    pub detail: &'static str,
    pub priority: Priority,
    pub age_ms: u32,
    pub unread: bool,
}

const EMPTY: Notification = Notification {
    id: 0, source: "", title: "", detail: "", priority: Priority::Low,
    age_ms: 0, unread: false,
};

/// A bounded notification inbox with a single animated toast surface.
pub struct NotificationCenter {
    items: [Notification; CAPACITY],
    len: usize,
    next_id: u32,
    toast_id: Option<u32>,
    toast_elapsed_ms: u32,
    panel_open: bool,
    do_not_disturb: bool,
    unread: usize,
}

impl NotificationCenter {
    pub const fn new() -> Self {
        Self { items: [EMPTY; CAPACITY], len: 0, next_id: 1,
            toast_id: None, toast_elapsed_ms: 0, panel_open: false,
            do_not_disturb: false, unread: 0 }
    }

    /// Publish a notification. New entries appear first; the oldest is evicted
    /// when the bounded history is full. DND suppresses only the toast, not storage.
    pub fn publish(&mut self, source: &'static str, title: &'static str,
        detail: &'static str, priority: Priority) -> u32 {
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1).max(1);
        let count = self.len.min(CAPACITY - 1);
        for index in (0..count).rev() { self.items[index + 1] = self.items[index]; }
        self.items[0] = Notification { id, source, title, detail, priority,
            age_ms: 0, unread: true };
        self.len = (self.len + 1).min(CAPACITY);
        self.recount_unread();
        if !self.do_not_disturb || priority == Priority::Critical {
            self.toast_id = Some(id);
            self.toast_elapsed_ms = 0;
        }
        id
    }

    pub fn len(&self) -> usize { self.len }
    pub fn is_empty(&self) -> bool { self.len == 0 }
    pub fn unread_count(&self) -> usize { self.unread }
    pub fn is_open(&self) -> bool { self.panel_open }
    pub fn do_not_disturb(&self) -> bool { self.do_not_disturb }
    pub fn toast_progress_ms(&self) -> Option<u32> {
        self.toast_id.map(|_| self.toast_elapsed_ms.min(3_600))
    }
    pub fn toast_notification(&self) -> Option<&Notification> {
        let id = self.toast_id?;
        self.items[..self.len].iter().find(|item| item.id == id)
    }
    pub fn get(&self, index: usize) -> Option<&Notification> {
        if index < self.len { self.items.get(index) } else { None }
    }
    pub fn toggle_panel(&mut self) {
        self.panel_open = !self.panel_open;
        if self.panel_open { self.mark_all_read(); }
    }
    pub fn close_panel(&mut self) { self.panel_open = false; }
    pub fn toggle_do_not_disturb(&mut self) { self.do_not_disturb = !self.do_not_disturb; }
    pub fn clear(&mut self) {
        self.items = [EMPTY; CAPACITY]; self.len = 0; self.unread = 0;
        self.toast_id = None; self.toast_elapsed_ms = 0;
    }
    pub fn dismiss(&mut self, id: u32) -> bool {
        let Some(index) = self.items[..self.len].iter().position(|item| item.id == id) else { return false; };
        for i in index..self.len - 1 { self.items[i] = self.items[i + 1]; }
        self.len -= 1; self.items[self.len] = EMPTY;
        if self.toast_id == Some(id) { self.toast_id = None; }
        self.recount_unread(); true
    }
    pub fn advance(&mut self, delta_ms: u32) -> bool {
        if delta_ms == 0 { return false; }
        for item in self.items[..self.len].iter_mut() {
            item.age_ms = item.age_ms.saturating_add(delta_ms);
        }
        if self.toast_id.is_none() { return false; }
        self.toast_elapsed_ms = self.toast_elapsed_ms.saturating_add(delta_ms);
        if self.toast_elapsed_ms >= 3_600 { self.toast_id = None; }
        true
    }
    fn mark_all_read(&mut self) {
        for item in self.items[..self.len].iter_mut() { item.unread = false; }
        self.unread = 0;
    }
    fn recount_unread(&mut self) {
        self.unread = self.items[..self.len].iter().filter(|item| item.unread).count();
    }
}

pub fn self_test() -> bool {
    let mut center = NotificationCenter::new();
    let first = center.publish("SYSTEM", "Desktop ready", "ParagonOS is ready.", Priority::Normal);
    center.publish("FILES", "File saved", "Your changes were saved.", Priority::High);
    if center.len() != 2 || center.unread_count() != 2 || center.get(0).map(|n| n.source) != Some("FILES") { return false; }
    center.toggle_panel();
    if !center.is_open() || center.unread_count() != 0 { return false; }
    if !center.dismiss(first) || center.len() != 1 { return false; }
    center.clear();
    center.toggle_do_not_disturb();
    center.publish("SYSTEM", "Quiet", "Stored while quiet mode is active.", Priority::Normal);
    if !center.do_not_disturb() || center.toast_progress_ms().is_some() { return false; }
    center.publish("SYSTEM", "Urgent", "Critical notices bypass quiet mode.", Priority::Critical);
    if center.toast_progress_ms().is_none() || center.toast_notification().map(|n| n.title) != Some("Urgent") { return false; }
    center.advance(3_600);
    if center.toast_progress_ms().is_some() { return false; }
    center.clear();
    for _ in 0..=CAPACITY { center.publish("TEST", "Capacity", "Bounded history test.", Priority::Low); }
    center.len() == CAPACITY && center.get(CAPACITY - 1).map(|n| n.title) == Some("Capacity")
        && center.unread_count() == CAPACITY
}

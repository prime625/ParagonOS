//! Fixed-capacity native notification center and transient toast state.
//! No heap allocation, timers, or external services are required.

pub const NOTIFICATION_CAPACITY: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Notification {
    pub title: &'static str,
    pub message: &'static str,
    pub timestamp: &'static str,
    pub unread: bool,
}

const EMPTY: Notification = Notification {
    title: "", message: "", timestamp: "", unread: false,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotificationCenter {
    entries: [Notification; NOTIFICATION_CAPACITY],
    len: usize,
    next: usize,
    open: bool,
    toast_ms: u16,
    toast_index: usize,
}

impl NotificationCenter {
    pub const fn new() -> Self {
        Self { entries: [EMPTY; NOTIFICATION_CAPACITY], len: 0, next: 0,
            open: false, toast_ms: 0, toast_index: 0 }
    }

    /// Add a notification and surface it as a short-lived toast.
    pub fn push(&mut self, title: &'static str, message: &'static str, timestamp: &'static str) {
        let index = self.next;
        self.entries[index] = Notification { title, message, timestamp, unread: true };
        self.next = (self.next + 1) % NOTIFICATION_CAPACITY;
        self.len = self.len.saturating_add(1).min(NOTIFICATION_CAPACITY);
        self.toast_index = index;
        self.toast_ms = 3_600;
    }

    pub const fn len(&self) -> usize { self.len }
    pub const fn is_empty(&self) -> bool { self.len == 0 }
    pub const fn is_open(&self) -> bool { self.open }
    pub const fn toast_visible(&self) -> bool { self.toast_ms > 0 && !self.open }
    pub const fn toast_ms(&self) -> u16 { self.toast_ms }
    pub const fn toast(&self) -> Option<Notification> {
        if self.toast_ms == 0 { None } else { Some(self.entries[self.toast_index]) }
    }
    pub fn unread_count(&self) -> usize {
        self.entries.iter().filter(|entry| entry.title.len() > 0 && entry.unread).count()
    }
    pub fn get_newest(&self, offset: usize) -> Option<Notification> {
        if offset >= self.len { return None; }
        let index = (self.next + NOTIFICATION_CAPACITY - 1 - offset) % NOTIFICATION_CAPACITY;
        Some(self.entries[index])
    }
    pub fn toggle(&mut self) { self.open = !self.open; if self.open { self.mark_all_read(); } }
    pub fn close(&mut self) { self.open = false; }
    pub fn mark_all_read(&mut self) {
        for entry in &mut self.entries { if !entry.title.is_empty() { entry.unread = false; } }
    }
    pub fn dismiss_all(&mut self) {
        self.entries = [EMPTY; NOTIFICATION_CAPACITY];
        self.len = 0;
        self.next = 0;
        self.toast_ms = 0;
    }
    pub fn advance(&mut self, delta_ms: u32) -> bool {
        if self.toast_ms == 0 || delta_ms == 0 { return false; }
        self.toast_ms = self.toast_ms.saturating_sub(delta_ms.min(u16::MAX as u32) as u16);
        true
    }
}

pub fn self_test() -> bool {
    let mut center = NotificationCenter::new();
    if !center.is_empty() || center.unread_count() != 0 || center.get_newest(0).is_some() { return false; }
    center.push("SYSTEM", "ParagonOS is ready", "NOW");
    center.push("WORKSPACE", "Explore is ready", "NOW");
    if center.len() != 2 || center.unread_count() != 2 || !center.toast_visible() { return false; }
    if center.get_newest(0).map(|n| n.title) != Some("WORKSPACE")
        || center.get_newest(1).map(|n| n.title) != Some("SYSTEM") { return false; }
    center.toggle();
    if !center.is_open() || center.unread_count() != 0 { return false; }
    center.close();
    if !center.advance(1_000) || center.toast_ms() != 2_600 { return false; }
    center.dismiss_all();
    center.is_empty() && center.unread_count() == 0 && !center.toast_visible()
}

//! Fixed-capacity spatial workspace navigation and overview state.
//! Workspaces are independent desktop spaces; windows carry a workspace ID.

pub const WORKSPACE_COUNT: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorkspaceInfo {
    pub id: u8,
    pub name: &'static str,
    pub subtitle: &'static str,
}

const WORKSPACES: [WorkspaceInfo; WORKSPACE_COUNT] = [
    WorkspaceInfo { id: 0, name: "HOME", subtitle: "EVERYDAY SPACE" },
    WorkspaceInfo { id: 1, name: "CREATE", subtitle: "MAKE SOMETHING" },
    WorkspaceInfo { id: 2, name: "EXPLORE", subtitle: "OPEN POSSIBILITIES" },
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpatialWorkspace {
    active: u8,
    overview_open: bool,
    transition_ms: u16,
    direction: i8,
}

impl SpatialWorkspace {
    pub const fn new() -> Self {
        Self { active: 0, overview_open: false, transition_ms: 0, direction: 0 }
    }
    pub const fn active(&self) -> u8 { self.active }
    pub const fn overview_open(&self) -> bool { self.overview_open }
    pub const fn transition_ms(&self) -> u16 { self.transition_ms }
    pub const fn info(id: u8) -> Option<WorkspaceInfo> {
        if (id as usize) < WORKSPACE_COUNT { Some(WORKSPACES[id as usize]) } else { None }
    }
    pub fn select(&mut self, id: u8) -> bool {
        if id as usize >= WORKSPACE_COUNT { return false; }
        self.overview_open = false;
        if self.active == id { return true; }
        self.direction = if id > self.active { 1 } else { -1 };
        self.active = id;
        self.transition_ms = 360;
        true
    }
    pub fn next(&mut self) -> bool { self.select((self.active + 1) % WORKSPACE_COUNT as u8) }
    pub fn previous(&mut self) -> bool { self.select((self.active + WORKSPACE_COUNT as u8 - 1) % WORKSPACE_COUNT as u8) }
    pub fn toggle_overview(&mut self) { self.overview_open = !self.overview_open; }
    pub fn close_overview(&mut self) { self.overview_open = false; }
    pub fn advance(&mut self, delta_ms: u32) -> bool {
        if self.transition_ms == 0 || delta_ms == 0 { return false; }
        self.transition_ms = self.transition_ms.saturating_sub(delta_ms.min(u16::MAX as u32) as u16);
        if self.transition_ms == 0 { self.direction = 0; }
        true
    }
    pub const fn direction(&self) -> i8 { self.direction }
}

pub fn self_test() -> bool {
    let mut spaces = SpatialWorkspace::new();
    if spaces.active() != 0 || SpatialWorkspace::info(0).is_none()
        || SpatialWorkspace::info(3).is_some() { return false; }
    if !spaces.select(1) || spaces.active() != 1 || spaces.transition_ms() != 360
        || spaces.direction() != 1 { return false; }
    if !spaces.advance(120) || spaces.transition_ms() != 240 { return false; }
    if !spaces.select(2) || spaces.direction() != 1 { return false; }
    if !spaces.select(0) || spaces.direction() != -1 { return false; }
    spaces.toggle_overview();
    if !spaces.overview_open() { return false; }
    if !spaces.select(2) || spaces.overview_open() || spaces.active() != 2 { return false; }
    spaces.advance(500);
    spaces.transition_ms() == 0 && spaces.direction() == 0
}

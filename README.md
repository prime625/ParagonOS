# ParagonOS 2.2.0 — Spatial Workspace

ParagonOS 2.2.0 builds on Living Wallpapers 2.1.0 and adds three native spatial workspaces: Home, Create, and Explore. Each window belongs to the workspace where it is opened. The workspace strip provides direct switching, while the overview presents all spaces as selectable cards. Keyboard navigation uses Ctrl+Alt+Left/Right, and F8 opens or closes the overview. Workspace changes use the existing time-based desktop update loop. The implementation is fixed-capacity and allocation-free.

ParagonOS 2.1.0 builds on the ARM64 kernel, persistent filesystem, native desktop, and Adaptive Identity engine. The living wallpaper layer adds animated aurora ribbons, drifting particles, and a subtle identity-aware ambient glow using the existing software framebuffer.


The HTML concept is a design reference, not a runtime dependency: this milestone renders the butterfly and UI primitives directly through ParagonOS's native software framebuffer. The renderer does not yet provide browser CSS effects such as blur, alpha compositing, or GPU shaders.
Hover feedback highlights actionable controls, and the VirtIO mouse wheel can
scroll the active File Manager list. Existing window dragging, resizing,
clicking, and animated transitions remain available. The interaction state is
fixed-capacity and allocation-free.

## 0.9.2 — Interactive window management

This milestone builds on the VirtIO keyboard and mouse support from 0.9.1. The
desktop now supports focusing windows, dragging them by their title bars,
resizing from the lower-right grip, maximizing and restoring, minimizing to
the dock, restoring from the dock, and closing windows. Mouse-button state is
tracked so drag and resize operations continue while the left button is held.
The desktop self-test exercises these interactions before the boot test
reports graphical-environment success.

The current desktop remains a fixed-capacity, kernel-rendered environment with
two built-in demo windows. This is not yet a general-purpose application
window manager: there is no arbitrary app surface protocol, text-entry widget
system, persistent window state, or multi-monitor support.

## Scope of this milestone

The implementation targets QEMU's ARM64 `virt` machine using
`virtio-keyboard-device` and `virtio-mouse-device`. The input loop is a
single-core polling loop after the boot-time scheduler and userland smoke tests
complete. Text entry, keymaps/layouts, USB HID, touchscreens, input IRQ delivery,
user-process input services, and physical-device support are future work.

---

# ParagonOS 0.1.2 — Process Isolation and Fault-Boundary Foundations

This combined release delivers the planned 0.1.1 and 0.1.2 work in one
incremental update.

## 0.1.1 — Process memory isolation foundations
- Each demonstration process owns private L1, L2, and L3 page-table structures.
- Each process has a private user page and a separate EL1-only page.
- RAM identity block mappings in process roots are changed to privileged-only.
- The same user virtual address resolves to different physical frames in each
  process; the boot test writes one value in A, another in B, and verifies A's
  value remains unchanged after switching back.
- TTBR0_EL1 switching and kernel-root restoration remain covered.

## 0.1.2 — Fault handling and syscall pointer validation
- Adds a range-validation syscall (x8 = 2, x0 = address, x1 = length).
- Valid buffers must fit entirely inside the process demo's mapped user page.
- Invalid/kernel-only ranges return `-EFAULT` (`-14`).
- Adds lower-EL data-abort recognition for the deliberately protected test page.
- A deliberate EL0 read from that page is recovered to the saved EL1 caller.

## Important scope limits
This is still an early QEMU kernel foundation, not production-grade process
isolation. The process-specific L3 mappings and physical-frame separation are
tested from EL1, while the EL0 fault test uses the dedicated bootstrap
protection mapping. The demonstration processes are not yet integrated into
the scheduler, and there is no general virtual-memory manager, copy-on-write,
demand paging, process teardown, or complete syscall object model. User
buffers must not be treated as safe merely because they pass this narrow
single-page range check. Do not run untrusted code.

## Expected new boot markers
```text
[ OK ] Two isolated process page-table roots created
[ OK ] Private process L3 user/kernel permissions verified
[ OK ] Process-private physical memory verified
[ OK ] EL0 kernel-page permission fault recovered
[ OK ] User fault returned safely to EL1
```

Target remains QEMU `virt`, Cortex-A57, 512 MiB RAM, AArch64 EL1, 4 KiB
translation granule. Physical hardware support is not claimed.


# ParagonOS 0.1.9 — Kernel Object and Handle Foundation

This release adds a bounded kernel object manager on top of the 0.1.8
scheduler, IPC, and synchronization foundations.

- Fixed object pool (32 objects) and per-task handle tables (16 handles each).
- Typed object records for events, channels, mutexes, and semaphores.
- Task-local handles: a handle installed in one task is not valid in another.
- Handle duplication across tasks with reference-counted object lifetime.
- Explicit close and automatic handle cleanup when a task slot is reused.
- Generation-tagged handles reject stale references after object-slot reuse.
- IRQ masking protects table operations on the current single-core target.

The object manager is a kernel-side foundation only: this release does not yet
expose object operations through EL0 syscalls, implement event signaling, or
provide SMP-safe locking. The fixed tables are intentionally bounded.


# ParagonOS 0.2.0 — Process Manager Foundation

This milestone introduces a bounded process table above the existing memory
and kernel-object foundations. It provides generation-tagged process IDs,
parent/child relationships, address-space-root association, lifecycle state
transitions, exit status retrieval, reaping, and stale-ID rejection after slot
reuse. The table has eight fixed slots and uses local IRQ masking for the
current single-core target.

## Scope and limitations

This is the process-management foundation, not yet a complete user-process
implementation. The existing demonstration address-space roots are still
clones of the bootstrap mappings; they are not secure per-process memory maps.
Process records are not yet connected to scheduler contexts, EL0 entry/exit,
per-process user stacks, or process-aware syscall dispatch. Do not run untrusted
EL0 code or treat this milestone as a security boundary. The next milestone
should implement private user mappings and scheduler/address-space switching
together, before enabling general user processes.


# ParagonOS 0.2.3 — Scheduler-Integrated Processes

This milestone adds a bounded private user-memory window to the two bootstrap
process address spaces. Each process maps the same user virtual address to a
different physical frame, with EL0 read/write permissions and execute-never
attributes. Supervisor identity mappings remain inaccessible to EL0. The boot
test switches TTBR0_EL1 between the two roots and verifies that writes remain
private to each address space.

Scope note: this is a two-address-space isolation foundation, not yet a general
virtual-memory area manager, dynamic page-table allocator, ELF loader, or full
user-process scheduler. Those are subsequent milestones.


## 0.2.3 — Scheduler-integrated processes

The scheduler can bind task contexts to process IDs and their private address-space roots. On each timer-driven context switch, the kernel updates the process Ready/Running state and installs the selected process's TTBR0_EL1 root. Kernel-only tasks run with the bootstrap kernel root. This milestone still schedules EL1 task contexts; independently resumable EL0 process contexts and process-aware SVC handling are subsequent milestones. The implementation remains single-core.


## 0.2.3 — Process-aware system calls

Adds process-aware SVC queries for the current process ID, parent process ID,
process state, and exit status of an already-exited process. Process identity is
obtained from the currently scheduled task; kernel-only tasks receive `-ESRCH`.
The syscall ABI uses `x8` for the syscall number, `x0` for the first argument
and result, and `SVC #0`. This milestone does not yet provide a general user
pointer validation/copy layer or independently scheduled EL0 contexts.


## 0.2.5 — ELF64 loader foundation

Adds a bounded ELF64 little-endian AArch64 `ET_EXEC` loader for the two
bootstrap process address spaces. It validates ELF/program headers, accepts
`PT_LOAD` segments inside the 2 MiB private user window, allocates and maps
private frames, applies EL0 read/write and execute permissions, copies segment
contents, and zero-fills BSS. Writable+executable segments are rejected.

Not yet supported: `ET_DYN`, dynamic linking, relocations, TLS, argument/env
stack construction, general virtual-memory areas, or arbitrary process roots.


## 0.2.5 — independently compiled EL0 program

The CI pipeline builds `user/` as a separate `aarch64-unknown-none` Rust executable,
then embeds that ELF into the kernel build. The kernel loads its PT_LOAD segment into
a private process address space, maps a user stack, enters EL0, and verifies the
program's `SYS_EXIT` status through the SVC exception path. This is a controlled
single-shot EL0 execution test; preemptive EL0 context switching is not yet claimed.


# ParagonOS 0.2.9 — Blocking Wait and Process Hardening

This milestone hardens the bounded, single-core EL0 process lifecycle:

- `SYS_SPAWN` (x8 = 6) creates a child from the kernel-embedded AArch64 ELF.
  The image is loaded into a newly allocated fixed-pool address space, receives
  a private user stack, a generation-tagged PID, and a scheduler context.
- `SYS_WAIT` (x8 = 7) now blocks the calling parent when its child is still
  running. The condition check and transition to `BLOCKED` are performed with
  local IRQs masked, preventing a lost child-exit wakeup. Child exit wakes the
  parent, which then receives the exit status and reclaims the child's frames
  and process record. If the child has already exited, wait returns immediately.
- The integration ELF now uses one blocking wait instead of polling `-EAGAIN`.
- Wait arguments are checked for zero and out-of-range PIDs; only the actual
  parent may wait for or query a child. Unsupported spawn image selectors are
  rejected with `-EINVAL`.
- The CI boot test requires markers proving the parent really blocked, was
  awakened by child exit, received status 42, and reclaimed the child address
  space. It also checks PID/parent/selector validation.
- Existing bounded address-space and scheduler-slot reuse behavior is retained.

## Scope limits

This is not a general `fork()` implementation or an arbitrary executable
loader syscall. `SYS_SPAWN` still selects the single ELF embedded at kernel
build time; it does not accept an untrusted user pointer or select from a
multi-image registry. Address spaces and scheduler stacks remain fixed-capacity,
the kernel remains single-core, and there is no general-purpose virtual-memory
area manager, SMP-safe allocator, or robust process-group/parent-death policy.
The syscall path is still a development ABI, not a production security boundary.


# Current Source Layout

The 0.2.9 source-organization refactor groups the kernel into modules by
responsibility. This is a code-organization change: it is intended to preserve
the existing kernel behavior and does not, by itself, add new runtime
capabilities.

```text
src/
├── main.rs                 # Kernel entry point and boot/test orchestration
├── arch/
│   └── aarch64/            # AArch64 boot, exception vectors, and timer support
├── drivers/                # Hardware drivers (currently PL011 UART)
├── memory/                 # Physical memory management and heap
├── process/                # Process management and ELF loading
├── scheduler/              # Task scheduling and context switching
├── ipc/                    # Inter-process communication
├── sync/                   # Kernel synchronization primitives
├── object/                 # Kernel objects and task-local handles
└── syscall/                # EL0 system-call interface and dispatch
```

## Module responsibilities

- `arch/aarch64/` contains architecture-specific startup assembly, exception
  vectors, and timer support. Architecture-specific code should remain here
  rather than being mixed into general kernel services.
- `drivers/` contains hardware-facing drivers. The current UART driver provides
  the PL011 serial output used by the QEMU bring-up and boot tests.
- `memory/` owns memory-management code, including the kernel heap.
- `process/` owns process lifecycle management and executable-image loading.
- `scheduler/` owns task scheduling and context switching.
- `ipc/` provides message-passing primitives.
- `sync/` provides mutexes, semaphores, and wait-queue primitives.
- `object/` manages kernel objects and task-local handles.
- `syscall/` defines and dispatches the user-to-kernel system-call interface.
- `main.rs` remains the top-level kernel entry and currently coordinates the
  boot-time integration checks. It should become thinner as initialization
  and subsystem startup are extracted into dedicated modules.

## Current platform status

The current development target is AArch64 under QEMU `virt`, using a single
CPU and the PL011 serial console. The 0.2.9 milestone includes scheduler-managed
EL0 execution, multiple processes, process spawning, blocking wait, child-exit
wakeup, and reclamation of a spawned child's address-space resources, as
covered by the project's CI boot tests.

The source layout does not imply that all planned operating-system facilities
already exist. In particular, this milestone does not yet provide a general
filesystem, disk-backed executable discovery, a graphical desktop, or a
production-ready mobile application environment. Those capabilities require
separate implementation milestones.

# ParagonOS 0.3.0 — Initial userland

Version 0.3.0 begins the transition from a kernel-only development image to an
operating system that launches independently compiled user programs. The build
now produces a separate AArch64 `paragon-init` ELF, embeds it as a boot-time
program image, loads it through the existing ELF64 loader into a private process
address space, and registers it as an EL0 scheduler task. Init uses the existing
`SYS_GETPID` and `SYS_EXIT` ABI to verify its process identity and terminate
cleanly.

The existing 0.2.9 scheduler, process, syscall, IPC, synchronization, and ELF
regression workload remains in place. The executable image is currently staged
into the kernel at build time; there is not yet a filesystem, persistent program
store, general executable lookup service, service manager, or interactive shell.
Those are follow-on userland milestones, not capabilities claimed by 0.3.0.

User programs live under `user/`. `user/src/main.rs` is the existing process
regression workload, while `user/src/init.rs` is the first init executable.


# ParagonOS 0.3.1 — First userland service launch

Version 0.3.1 extends the initial userland with a small built-in executable
image catalog and a real init-to-service launch path. CI separately compiles
`paragon-init` and `paragon-service` as AArch64 EL0 ELF executables. The kernel
embeds both images at build time; init launches the service through
`SYS_SPAWN` (image selector 1), waits through blocking `SYS_WAIT`, and reaps
the child. The service verifies that it has both a non-zero PID and a valid
parent PID before exiting successfully.

`SYS_SPAWN` selector 0 remains the existing process regression image; selector
1 selects `paragon-service`; unknown selectors are rejected. This is a bounded
build-time image catalog, not a filesystem-backed package manager. The service
currently exits after its startup checks; persistent services, restart policy,
console I/O, and an interactive shell remain future milestones.


## ParagonOS 0.3.2 — Interactive userland shell

Version 0.3.2 adds a separately compiled AArch64 `paragon-shell` ELF. Init
launches and reaps the built-in service, then starts the shell as a child process.
The shell runs in EL0 and uses bounded console read/write system calls over the
QEMU PL011 UART. The kernel validates every user buffer against the calling
process's private user mappings before copying bytes.

Built-in commands: `help`, `about`, `pid`, `clear`, `services`, and `exit`. The
GitHub Actions QEMU smoke test feeds a scripted command sequence through the
serial console and checks the shell's output. This is an early serial shell,
not yet a VFS-backed command environment or a production terminal subsystem.


# ParagonOS 0.4.0 — VFS and RAM Filesystem Foundation

This milestone introduces the first kernel-managed filesystem service.

- A small VFS-facing filesystem module with a RAM-backed implementation.
- Bounded root directory with fixed-capacity file and directory records.
- File creation, directory creation, file reads/writes, listing, and removal.
- EL0 filesystem syscalls validate user address ranges before copying data.
- The interactive shell exposes `mkdir`, `touch`, `write`, `cat`, `ls`, and `rm`.
- Boot-time RAM filesystem integrity test exercises create/read/write/remove.

## Current limitations

This is deliberately an initial RAM filesystem, not persistent storage.
The namespace is currently a single flat root directory; nested paths,
mount points, file descriptors, permissions, and block-device drivers are
not implemented yet. File contents are limited to 512 bytes and the filesystem
has a fixed pool of 32 entries. All contents are lost on reboot.

The next storage milestone can introduce open file descriptions, directory
hierarchies, a block-device interface, and a persistent QEMU virtio block
backend. This release does not claim hardware storage support.
\n\n# ParagonOS 0.5.0 — Device Driver Framework

This milestone adds a bounded device registry and a common byte-I/O interface.

- A fixed-capacity registry stores device ID, name, class, capability flags,
  and read/write operation callbacks.
- The registry is populated during single-core boot and becomes read-only
  before the scheduler starts.
- The QEMU PL011 UART is registered as `pl011-uart0`, class `serial`, with
  console/read/write capabilities.
- Device lookup is available by ID or name.
- Kernel device I/O dispatches through registered operations.
- EL0 console read/write syscalls now use the registered device interface
  instead of calling the PL011 implementation directly.
- The UART read callback is non-blocking and returns at most one input line
  per call, preserving the shell's line-oriented behavior.
- CI checks registration metadata, operation dispatch, invalid-device
  rejection, and all existing boot/userland/filesystem regressions.

## Scope limits

This is an initial single-core driver framework, not a hot-plug or SMP-safe
driver model. Registration is boot-only; there is no dynamic unload, interrupt
subscription API, DMA API, power management, device tree enumeration, driver
matching/binding, ioctl configuration ABI, or block/input/display driver yet.
The PL011 remains the only registered device. Kernel boot diagnostics still
use the low-level UART helper directly; EL0 console I/O uses the registry.



## ParagonOS 0.6.0 — Storage Foundation

ParagonOS now probes a QEMU VirtIO-MMIO v2 block device, registers sector-based read/write operations in the device framework, and tests persistence across two QEMU boots using the same raw disk image. The VFS is still RAM-backed in this milestone; mounting a persistent filesystem is a later step. See `docs/STORAGE_0.6.0.md`.


## 0.7.0 — Persistent VFS

The VFS is backed by the registered VirtIO block device. Files created through the shell are stored on disk and are intended to survive a QEMU reboot. This first format is deliberately bounded (31 root entries, 31-byte names, 512-byte files) and is not yet journaled or crash-consistent. See `docs/PERSISTENT_FILESYSTEM_0.7.0.md`.


## 0.7.1 — Shell and filesystem hardening

The EL0 shell now rejects overlong commands, validates command arguments, safely prints arbitrary file bytes, and reports filesystem errors. The filesystem validates on-disk metadata, refuses unsupported or unknown disk formats rather than overwriting them, and enforces mount-state checks. Filesystem syscalls reject oversized requests rather than silently truncating them. See `docs/SHELL_FILESYSTEM_HARDENING_0.7.1.md`.


## 0.7.2 — Userland program launching

Adds a separately compiled EL0 `paragon-hello` application to the built-in executable registry. The shell can launch it with `run hello`; the kernel creates a child process with a private address space and stack, then the shell waits for its exit and reports the status. This is the first complete userland launch path. Arbitrary ELF loading from persistent files is not included yet: the current filesystem stores at most 512 bytes per file, so this milestone uses a kernel-embedded executable registry. See `docs/USERLAND_PROGRAM_LAUNCHING_0.7.2.md`.


## 0.7.3 — Filesystem directories and navigation

ParagonFS now stores parent-directory relationships and supports nested paths,
directory-aware listing, empty-directory removal, and persistent directory
metadata. The shell adds `cd` and `pwd`; `ls` accepts an optional directory,
and file commands accept paths relative to the current directory or absolute
paths. Existing 0.7.2 flat-root volumes are migrated to the version-2 metadata
layout on mount, preserving their root entries. Directories are bounded by the
existing 32-node volume and files remain limited to 512 bytes.

See `docs/FILESYSTEM_DIRECTORIES_0.7.3.md` for the format and limitations.


# ParagonOS 0.8.0 — Graphics Foundation

This milestone introduces an allocation-free software framebuffer abstraction
with checked dimensions, padded scanline stride, RGBX/BGRX 32-bit pixel
formats, pixel writes, clipped rectangle fills, and integer line drawing. A
boot-time self-test exercises format encoding, bounds handling, clipping, and
stride preservation.

This is a renderer foundation only. It does not yet discover or configure a
physical display, map a hardware framebuffer, provide a display driver, or
show graphics on the QEMU display. Those belong to the subsequent display
driver milestone.


# ParagonOS 0.8.1 — Framebuffer Display Driver

This milestone adds a memory-mapped display backend over a platform-provided
framebuffer. It validates dimensions, stride, pixel count, and pointer alignment;
performs volatile pixel/clear writes; and presents a completed software
framebuffer while preserving scanline padding. The platform must discover the
framebuffer, map its physical memory, and reserve that range before attaching
the driver. The current QEMU `virt` direct-kernel boot does not provide a
framebuffer handoff, so CI validates the driver against test memory rather than
claiming that pixels have appeared on the QEMU display. Firmware/device-tree
discovery and live QEMU display output remain follow-up work.

# ParagonOS 0.8.2 — Display Discovery and First Visible Output

The 0.8.2 display path discovers QEMU `fw_cfg` through the boot FDT, configures
the `ramfb` device through fw_cfg DMA, and presents a 640x480 XRGB8888 geometric
ParagonOS splash using the software framebuffer and memory-mapped display
backend. CI configures the device in headless mode; use a graphical QEMU display
locally to see the splash. See `docs/DISPLAY_DISCOVERY_0.8.2.md`.

# ParagonOS 0.8.3 — Fonts and Rendering Engine

ParagonOS 0.8.3 adds an allocation-free 5x7 bitmap font and a clipped text
renderer on top of the software framebuffer. It supports ASCII glyphs,
uppercase rendering, scaling, line breaks, optional cell backgrounds, and
text measurement. The QEMU ramfb boot splash now uses the renderer for its
ParagonOS title and status text. This is an early boot typography layer, not
yet a full Unicode font stack or windowing/text-layout system.

## 0.9.4 — Desktop shell & launcher

The top bar opens an application launcher overlay. F4 toggles it and Escape
dismisses it. Selecting Welcome or Files opens the corresponding built-in
window. The boot self-test covers launcher visibility, rendering, keyboard
toggle, pointer selection, and dismissal.


## 0.9.5 — Filesystem-backed file manager

The Files window now reads directory entries from the persistent ParagonFS
volume rather than displaying placeholder content. It supports directory
navigation, parent-directory navigation, keyboard selection, and bounded text
previews for files. Use the Up/Down arrows to select an entry, Enter to open
a directory or preview a file, and Backspace to move to the parent directory.
Clicking a directory enters it; clicking a file selects and previews it. The
file manager uses fixed-capacity buffers and the existing filesystem API; it
does not allocate memory.


## 0.9.6 — Desktop themes and wallpapers

The desktop appearance system separates theme palettes from wallpaper
presets. Themes coordinate shell panels, accent colours, typography, window
chrome, and file-manager surfaces. Wallpapers are generated by a bounded,
deterministic software gradient renderer. Use F3 to cycle Midnight, Light, and
Aurora themes; use F5 to cycle Deep Space, Aurora Wave, and Ember Dusk
wallpapers. The left rail provides mouse-accessible cycle controls. These
settings currently last for the running session and are not yet persisted.


## 0.9.7 — Adaptive identity engine

The adaptive identity engine selects an accent profile from the active desktop
context and inactivity. Welcome uses Explore, Files uses Focus, and 15 seconds
without keyboard or pointer activity selects Calm. The RGB accent transitions
use the shared animation tween engine over 900 ms and blend with the selected
0.9.6 theme accent. Press F6 to cycle Adaptive, Calm, Focus, and Creative
modes. This milestone is context-driven rather than a biometric or AI-based
profile system; persistent preferences and richer user-defined profiles are
reserved for later desktop integration.


## 0.9.8 — Advanced mouse interactions

The desktop now tracks hover targets and highlights launcher tiles, desktop
shortcuts, theme and wallpaper controls, window controls, dock items, and file
list rows. VirtIO input translates the relative mouse wheel into file-list
scrolling while the Files application is active. Pointer movement updates hover
feedback in the live desktop loop. All state remains fixed-capacity and
allocation-free.


## 0.9.9 — Desktop integration

- Added a Control Center overlay for theme, wallpaper, and adaptive identity selection.
- Saved desktop appearance preferences to `/system/desktop.cfg` on the persistent ParagonOS filesystem and restored them at desktop startup.
- Added `Alt+Tab` switching between visible application windows.
- Added active-application status in the top bar and active-window feedback in the dock.
- Kept the existing launcher, file manager, themes, wallpaper renderer, identity engine, and window manager connected through one desktop shell.
- Preference records are versioned and checksummed; invalid records fall back to defaults.

Keyboard shortcuts: `F4` opens/closes the application launcher, `F7` opens/closes Control Center, `F3` cycles themes, `F5` cycles wallpapers, `F6` cycles identity modes, and `Alt+Tab` switches between visible windows. Clicking outside Control Center dismisses it.

Desktop preferences persist across reboot. Application data and the file manager continue to use the persistent filesystem.


# ParagonOS 1.0.0 — First usable desktop

This release establishes the first usable, integrated ParagonOS desktop for the
QEMU ARM64 `virt` target. It is a real kernel-rendered environment backed by
the persistent ParagonFS volume, not a desktop mock-up.

## User-facing capabilities
- Launch the built-in Welcome and Files applications from the launcher, dock,
  desktop shortcuts, or keyboard shortcuts.
- Move, resize, focus, maximize, minimize, restore, and close application windows.
- Browse persistent directories, preview text files, create starter text files,
  create directories, and delete selected files or empty directories.
- Change themes, wallpapers, and adaptive identity modes from the desktop and
  Control Center; preferences are stored in `/system/desktop.cfg`.
- Use mouse hover, wheel scrolling, keyboard navigation, and `Alt+Tab` window
  switching.
- Enjoy animated window transitions and adaptive accent-color transitions.

## File Manager shortcuts
- `N`: create a starter text file (`new-file-N.txt`).
- `D`: create a directory (`new-folder-N`).
- `Delete`: remove the selected file or an empty directory. Non-empty directories
  are protected and are never recursively deleted.
- `Enter`: open a directory or preview a text file.
- `Backspace`: navigate to the parent directory.
- `Up` / `Down`: change selection.

## Release scope and limitations
This is the first usable desktop release for the supported QEMU virtual platform,
not a claim of production readiness or physical-device compatibility. The file
system remains deliberately bounded (fixed node count and small file payloads);
the file manager creates starter files but does not yet provide a full text
editor or arbitrary filename entry. The desktop has two built-in application
windows, a single display, polling-based VirtIO input, and a single-core target.
USB, audio, networking, GPU acceleration, SMP, general third-party application
installation, and mobile hardware support remain future work.


## ParagonOS 1.1.5 — Orbit Deck Pointer Selection

The Orbit Deck keeps mouse hover and keyboard focus synchronized. Hovering
the Welcome or Files application card updates the selected card, including its
existing animated emphasis. Clicking either card uses the same selection state
and launches the chosen application. Pointer hit regions now match the rendered
application cards, avoiding mismatches between what is visible and what
responds to input.

The implementation remains fixed-capacity and allocation-free. The desktop
self-test checks hover transitions between both cards and confirms that the
selection and hover target stay synchronized.


## ParagonOS 2.0.0 — Adaptive Identity

The 2.0 identity foundation adds explicit Explore, Focus, Unwind, and Play
identities while retaining Adaptive, Calm, and Creative. Each identity has a
distinct accent signature that transitions smoothly and contributes a subtle
ambient tint to the desktop wallpaper. Adaptive mode continues to respond to
the active file-management context and prolonged inactivity. Identity mode
indices 0–3 remain stable so existing 1.x desktop preference records continue
to load; the new modes use indices 4–6.

The engine remains allocation-free and uses the existing software compositor.


## ParagonOS 2.1.0 — Living Wallpapers

The native desktop compositor now layers an allocation-free animated environment
over the selected wallpaper: flowing aurora ribbons, drifting light particles,
and a subtle identity-coloured ambient glow. The effects advance from the
existing frame delta and can be independently enabled or disabled through
`Desktop::set_wallpaper_effects` and `WallpaperEffects`. No browser or GPU runtime
is required; rendering uses the existing software framebuffer primitives.

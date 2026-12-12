#![no_std]
#![no_main]

use core::panic::PanicInfo;
use core::ptr::{read_volatile, write_volatile};

mod arch;
mod drivers;
mod memory;
mod process;
mod scheduler;
mod ipc;
mod sync;
mod object;
mod syscall;
mod fs;
mod graphics;

use arch::aarch64::timer;
use drivers::uart::Uart;
use memory::heap;
use process::elf;

core::arch::global_asm!(include_str!("arch/aarch64/boot.s"));
core::arch::global_asm!(include_str!("arch/aarch64/vectors.s"));

fn read_cpu_registers() -> (u64, u64, u64) {
    let current_el: u64;
    let midr: u64;
    let mpidr: u64;
    unsafe {
        core::arch::asm!("mrs {0}, CurrentEL", out(reg) current_el, options(nomem, nostack, preserves_flags));
        core::arch::asm!("mrs {0}, MIDR_EL1", out(reg) midr, options(nomem, nostack, preserves_flags));
        core::arch::asm!("mrs {0}, MPIDR_EL1", out(reg) mpidr, options(nomem, nostack, preserves_flags));
    }
    (current_el, midr, mpidr)
}

extern "C" {
    static __kernel_end: u8;
    static exception_vectors: u8;
}

fn halt() -> ! {
    loop {
        unsafe { core::arch::asm!("wfi", options(nomem, nostack, preserves_flags)); }
    }
}

#[no_mangle]
pub extern "C" fn kernel_main(fdt_address: usize) -> ! {
    trace_sync_mutex_owner("rust_entry");
    let uart = Uart;
    uart.write_str("[MUTEXASM-EARLY] before_bss=");
    uart.write_hex(SYNC_MUTEX_BOOT_OWNER_PRE_BSS.load(core::sync::atomic::Ordering::Relaxed) as u64);
    uart.write_str(" after_bss=");
    uart.write_hex(SYNC_MUTEX_BOOT_OWNER_POST_BSS.load(core::sync::atomic::Ordering::Relaxed) as u64);
    uart.write_str("\n");
    trace_sync_mutex_owner("before_driver_init");
    let console_device = match drivers::init() {
        Ok(id) => id,
        Err(_) => {
            uart.write_str("[FAIL] Device-driver framework initialization failed\n");
            halt();
        }
    };
    trace_sync_mutex_owner("before_driver_self_test");
    if !drivers::self_test(console_device) {
        uart.write_str("[FAIL] Device registry self-test failed\n");
        halt();
    }
    trace_sync_mutex_owner("before_virtio_block_init");
    let block_device = match drivers::virtio_blk::init() {
        Ok(id) => id,
        Err(error) => {
            uart.write_str("[FAIL] VirtIO block device initialization failed: ");
            uart.write_dec((-error) as usize);
            uart.write_str("\n");
            halt();
        }
    };
    if drivers::get_info(block_device).is_none() {
        uart.write_str("[FAIL] Registered block device metadata missing\n");
        halt();
    }
    trace_sync_mutex_owner("before_virtio_input_init");
    if drivers::virtio_input::init().is_err() {
        uart.write_str("[FAIL] VirtIO keyboard/mouse initialization failed\n");
        halt();
    }
    drivers::finish_registration();
    trace_sync_mutex_owner("after_driver_registration");
    trace_sync_mutex_owner("before_disk_persistence_test");
    let disk_test = match drivers::virtio_blk::persistence_self_test() {
        Ok(persisted) => persisted,
        Err(_) => { uart.write_str("[FAIL] VirtIO block read/write self-test failed\n"); halt(); }
    };
    trace_sync_mutex_owner("before_filesystem_init");
    if fs::init().is_err() {
        uart.write_str("[FAIL] Persistent VFS mount/format failed\n");
        halt();
    }
    trace_sync_mutex_owner("after_filesystem_init");
    uart.write_str("[ OK ] Persistent VFS mounted from virtio-blk0\n");
    trace_sync_mutex_owner("before_filesystem_self_test");
    if fs::self_test() {
        uart.write_str("[ OK ] Persistent VFS create/read/write/remove test passed\n");
    } else {
        uart.write_str("[FAIL] Persistent VFS self-test failed\n");
        halt();
    }
    if fs::reboot_marker_present() {
        uart.write_str("[ OK ] Persistent VFS file survived reboot\n");
    }
    trace_sync_mutex_owner("before_file_manager_fs_test");
    if graphics::file_manager::FileManager::filesystem_self_test() {
        uart.write_str("[ OK ] File manager browse, create, advanced editor, preview, and safe-delete integration test passed\n");
    } else {
        uart.write_str("[FAIL] File manager filesystem integration test failed\n");
        halt();
    }
    uart.write_str("\n================================\n");
    uart.write_str("          PARAGONOS\n");
    uart.write_str("================================\n");
    uart.write_str("Architecture: AArch64\n");
    uart.write_str("Kernel: ParagonOS microkernel foundation\n");
    uart.write_str("Version: 2.3.0\n");
    uart.write_str("[ OK ] VirtIO-MMIO block device registered (virtio-blk0)\n");
    uart.write_str("Block capacity (sectors): ");
    uart.write_dec(drivers::virtio_blk::capacity_sectors() as usize);
    uart.write_str("\n");
    uart.write_str("[ OK ] VirtIO block sector read/write test passed\n");
    if disk_test {
        uart.write_str("[ OK ] Persistent disk data survived reboot\n");
    } else {
        uart.write_str("[ OK ] Persistent disk marker initialized and verified\n");
    }
    uart.write_str("[ OK ] PL011 UART receive path initialized\n");
    uart.write_str("[ OK ] VirtIO keyboard event queue initialized\n");
    uart.write_str("[ OK ] VirtIO relative mouse event queue initialized\n");
    trace_sync_mutex_owner("before_input_self_test");
    if drivers::virtio_input::self_test() && drivers::virtio_input::is_initialized() {
        uart.write_str("[ OK ] Keyboard, mouse, and normalized input event self-test passed\n");
    } else {
        uart.write_str("[FAIL] Keyboard/mouse input self-test failed\n");
        halt();
    }
    uart.write_str("[ OK ] Device-driver framework initialized\n");
    trace_sync_mutex_owner("before_graphics_self_test");
    if graphics::self_test() {
        uart.write_str("[ OK ] Software framebuffer foundation self-test passed\n");
        uart.write_str("[ OK ] RGB/BGR pixel formats, clipping, stride, and primitives passed\n");
    } else {
        uart.write_str("[FAIL] Software framebuffer foundation self-test failed\n");
        halt();
    }
    trace_sync_mutex_owner("before_branding_self_test");
    if graphics::branding::self_test() {
        uart.write_str("[ OK ] Paragon butterfly branding sprite and rendering self-test passed\n");
    } else {
        uart.write_str("[FAIL] Paragon butterfly branding self-test failed\n");
        halt();
    }
    trace_sync_mutex_owner("before_ui_self_test");
    if graphics::ui::self_test() {
        uart.write_str("[ OK ] Reusable native panels, buttons, app cards, and icon components self-test passed\n");
    } else {
        uart.write_str("[FAIL] Native UI component self-test failed\n");
        halt();
    }
    trace_sync_mutex_owner("before_text_self_test");
    if graphics::text::self_test() {
        uart.write_str("[ OK ] Built-in 5x7 bitmap font and text layout self-test passed\n");
        uart.write_str("[ OK ] Scaled glyphs, multiline layout, and clipped text rendering passed\n");
    } else {
        uart.write_str("[FAIL] Bitmap font and text renderer self-test failed\n");
        halt();
    }
    trace_sync_mutex_owner("before_animation_self_test");
    if graphics::animation::self_test() {
        uart.write_str("[ OK ] Animation tween, easing, spring, color, geometry, and timeline self-tests passed\n");
    } else {
        uart.write_str("[FAIL] Animation engine self-test failed\n");
        halt();
    }
    trace_sync_mutex_owner("before_theme_self_test");
    if graphics::theme::self_test() {
        uart.write_str("[ OK ] Desktop theme palettes and wallpaper presets self-test passed\n");
    } else {
        uart.write_str("[FAIL] Desktop theme and wallpaper self-test failed\n");
        halt();
    }
    trace_sync_mutex_owner("before_identity_self_test");
    if graphics::identity::self_test() {
        uart.write_str("[ OK ] Adaptive Identity 2.0 modes, context adaptation, ambient tint, and color transitions self-test passed\n");
    } else {
        uart.write_str("[FAIL] Adaptive Identity 2.0 engine self-test failed\n");
        halt();
    }
    trace_sync_mutex_owner("before_living_wallpaper_self_test");
    if graphics::living_wallpaper::self_test() {
        uart.write_str("[ OK ] Living Wallpaper 2.1 aurora, ambient glow, particles, configuration, and animation self-test passed\n");
    } else {
        uart.write_str("[FAIL] Living Wallpaper 2.1 self-test failed\n");
        halt();
    }
    trace_sync_mutex_owner("before_spatial_workspace_self_test");
    if graphics::spatial_workspace::self_test() {
        uart.write_str("[ OK ] Spatial workspace navigation, overview, and transition self-test passed\n");
    } else {
        uart.write_str("[FAIL] Spatial workspace self-test failed\n");
        halt();
    }
    trace_sync_mutex_owner("before_notification_queue_self_test");
    if graphics::notifications::self_test() {
        uart.write_str("[ OK ] Native notification queue, unread state, toast timer, and clear-all self-test passed\n");
    } else {
        uart.write_str("[FAIL] Native notification queue self-test failed\n");
        halt();
    }
    trace_sync_mutex_owner("before_preferences_self_test");
    if graphics::preferences::self_test() {
        uart.write_str("[ OK ] Persistent desktop preference save/load/checksum test passed\n");
    } else {
        uart.write_str("[FAIL] Persistent desktop preference test failed\n");
        halt();
    }
    trace_sync_mutex_owner("before_desktop_self_test");
    let desktop_self_test_passed = graphics::desktop::self_test();
    trace_sync_mutex_owner("after_desktop_self_test");
    if desktop_self_test_passed {
        uart.write_str("[ OK ] Initial desktop scene and window compositor self-test passed\n");
        let advanced_interaction_passed = graphics::desktop::advanced_interaction_self_test();
        trace_sync_mutex_owner("after_advanced_interaction_self_test");
        let input_self_test_passed = if advanced_interaction_passed {
            drivers::virtio_input::self_test()
        } else {
            false
        };
        trace_sync_mutex_owner("after_desktop_input_self_test");
        if advanced_interaction_passed && input_self_test_passed {
            uart.write_str("[ OK ] Advanced hover and mouse-wheel interaction self-test passed\n");
        } else {
            uart.write_str("[FAIL] Advanced mouse interaction self-test failed\n");
            halt();
        }
        uart.write_str("[ OK ] Pointer hit-testing and widget dispatch self-test passed\n");
        uart.write_str("[ OK ] Window focus, drag, maximize, minimize, restore, and close self-test passed\n");
        uart.write_str("[ OK ] Window resizing and pointer capture self-test passed\n");
        uart.write_str("[ OK ] Animated window open, close, minimize, maximize, and restore passed\n");
        uart.write_str("[ OK ] Application launcher keyboard toggle and selection self-test passed\n");
        uart.write_str("[ OK ] Butterfly launcher expansion and contraction animation self-test passed\n");
        uart.write_str("[ OK ] Orbit Deck pointer hover and keyboard selection synchronization passed\n");
        uart.write_str("[ OK ] Control Center appearance controls and Alt+Tab task switching self-test passed\n");
        uart.write_str("[ OK ] Three-space workspace switching and spatial overview interaction passed\n");
        if graphics::desktop::notification_interaction_self_test() {
            uart.write_str("[ OK ] Desktop notification panel, DND, critical delivery, and clear-all interaction self-test passed\n");
        } else {
            uart.write_str("[FAIL] Desktop notification interaction self-test failed\n");
            halt();
        }
        uart.write_str("[ OK ] Filesystem-backed file manager and editor navigation self-test passed\n");
    } else {
        uart.write_str("[FAIL] Graphical desktop environment self-test failed; stage=");
        uart.write_dec(graphics::desktop::self_test_stage());
        uart.write_str("\n");
        halt();
    }
    trace_sync_mutex_owner("before_display_self_test");
    if drivers::display::self_test() {
        uart.write_str("[ OK ] Memory-mapped display driver self-test passed\n");
        uart.write_str("[ OK ] Volatile framebuffer writes and software presentation passed\n");
    } else {
        uart.write_str("[FAIL] Memory-mapped display driver self-test failed\n");
        halt();
    }
    uart.write_str("[ OK ] PL011 registered as serial console device\n");
    sample_sync_mutex_owner(1);
    uart.write_str("[ OK ] Device registry and driver interface self-test passed\n");
    trace_sync_mutex_owner("after_graphics_and_devices");
    uart.write_str("--------------------------------\n");
    uart.write_str("[ OK ] ARM64 entry point reached\n");
    uart.write_str("[ OK ] Stack and BSS initialized\n");
    uart.write_str("[ OK ] PL011 UART responding\n");

    let cpacr: u64;
    unsafe {
        core::arch::asm!("mrs {0}, CPACR_EL1", out(reg) cpacr,
            options(nomem, nostack, preserves_flags));
    }
    if ((cpacr >> 20) & 0b11) != 0b11 {
        uart.write_str("[FAIL] FP/ASIMD access is not enabled\n");
        halt();
    }
    uart.write_str("[ OK ] FP/ASIMD enabled; per-task context switching available\n");

    let (current_el, midr, mpidr) = read_cpu_registers();
    uart.write_str("[ OK ] CPU information read\nCurrentEL: ");
    uart.write_hex(current_el);
    uart.write_str("\nMIDR_EL1: ");
    uart.write_hex(midr);
    uart.write_str("\nMPIDR_EL1: ");
    uart.write_hex(mpidr);
    uart.write_str("\n");

    unsafe {
        let vectors = core::ptr::addr_of!(exception_vectors) as usize;
        core::arch::asm!(
            "msr VBAR_EL1, {base}",
            "isb",
            base = in(reg) vectors,
            options(nostack, preserves_flags)
        );
    }
    uart.write_str("[ OK ] Exception vectors installed\n");

    let kernel_end = unsafe { core::ptr::addr_of!(__kernel_end) as usize };
    if !memory::init(kernel_end) {
        uart.write_str("[FAIL] Physical frame allocator initialization failed\n");
        halt();
    }

    uart.write_str("[ OK ] Physical frame allocator initialized\n");
    trace_sync_mutex_owner("after_frame_allocator");
    uart.write_str("Reserved frames: ");
    uart.write_dec(memory::reserved_frame_count());
    uart.write_str("\nFree frames: ");
    uart.write_dec(memory::free_frame_count());
    uart.write_str("\n");

    unsafe { memory::init_identity_map(); }
    uart.write_str("[ OK ] Page tables created (identity map)\n");

    unsafe { memory::enable_mmu_el1(); }
    uart.write_str("[ OK ] MMU enabled at EL1\n");
    trace_sync_mutex_owner("after_mmu_enable");

    // Keep the early boot handoff observable while diagnosing display discovery.
    // Only dereference the FDT pointer when it lies inside the identity-mapped RAM.
    uart.write_str("[ DISPLAY-DBG] Boot FDT address: ");
    uart.write_hex(fdt_address as u64);
    uart.write_str("\n");
    if fdt_address >= memory::RAM_BASE
        && fdt_address.checked_add(4).map_or(false, |end| end <= memory::RAM_END)
    {
        let raw_magic = unsafe { read_volatile(fdt_address as *const u32) };
        uart.write_str("[ DISPLAY-DBG] FDT first word (raw): ");
        uart.write_hex(raw_magic as u64);
        uart.write_str("\n");
    } else {
        uart.write_str("[ DISPLAY-DBG] FDT address is outside configured RAM\n");
    }

    match drivers::ramfb::initialize(fdt_address) {
        Ok(()) => {
            uart.write_str("[ OK ] QEMU fw_cfg discovered from boot FDT\n");
            uart.write_str("[ OK ] QEMU ramfb configured through fw_cfg DMA\n");
            uart.write_str("[ OK ] ParagonOS graphical desktop presented to display\n");
            uart.write_str("[ OK ] Initial graphical environment initialized\n");
        }
        Err(error) => {
            uart.write_str("[FAIL] Display discovery/initialization failed: ");
            uart.write_dec(error as usize);
            uart.write_str("\n");
            halt();
        }
    }

    // Exercise allocation, deallocation, and reuse while the identity map is active.
    let first = match memory::allocate_frame() {
        Some(frame) => frame,
        None => {
            uart.write_str("[FAIL] Physical frame allocation failed\n");
            halt();
        }
    };

    let second = match memory::allocate_frame() {
        Some(frame) => frame,
        None => {
            uart.write_str("[FAIL] Second physical frame allocation failed\n");
            halt();
        }
    };

    if first == second {
        uart.write_str("[FAIL] Allocator returned a duplicate frame\n");
        halt();
    }

    if memory::free_frame(first).is_err() {
        uart.write_str("[FAIL] Physical frame deallocation failed\n");
        halt();
    }

    let reused = match memory::allocate_frame() {
        Some(frame) => frame,
        None => {
            uart.write_str("[FAIL] Frame reuse allocation failed\n");
            halt();
        }
    };

    if reused != first {
        uart.write_str("[FAIL] Freed frame was not reused as expected\n");
        halt();
    }

    if memory::free_frame(second).is_err() || memory::free_frame(reused).is_err() {
        uart.write_str("[FAIL] Frame cleanup failed\n");
        halt();
    }

    uart.write_str("[ OK ] Frame allocation test passed\n");
    uart.write_str("[ OK ] Frame deallocation test passed\n");
    uart.write_str("[ OK ] Frame reuse test passed\n");
    uart.write_str("Free frames after test: ");
    uart.write_dec(memory::free_frame_count());
    uart.write_str("\n");

    // 0.0.9: install and inspect real 4 KiB page descriptors in a dedicated
    // 2 MiB virtual window that is not used by the running kernel.
    let user_test_frame = match memory::allocate_frame() {
        Some(frame) => frame,
        None => {
            uart.write_str("[FAIL] User protection test frame allocation failed\n");
            halt();
        }
    };
    let kernel_test_frame = match memory::allocate_frame() {
        Some(frame) => frame,
        None => {
            uart.write_str("[FAIL] Kernel protection test frame allocation failed\n");
            halt();
        }
    };

    if !unsafe {
        memory::install_protection_test_mappings(user_test_frame, kernel_test_frame)
    } {
        uart.write_str("[FAIL] Page-granular protection mappings failed\n");
        halt();
    }

    if !unsafe {
        memory::protection_test_mappings_valid(user_test_frame, kernel_test_frame)
    } {
        uart.write_str("[FAIL] User/kernel page permission descriptor test failed\n");
        halt();
    }

    unsafe {
        let user_page = memory::PROTECTION_USER_VA as *mut u64;
        let kernel_page = memory::PROTECTION_KERNEL_VA as *mut u64;
        core::ptr::write_volatile(user_page, 0x5041_5241_474F_4E4F);
        core::ptr::write_volatile(kernel_page, 0x4B45_524E_454C_3039);
        if core::ptr::read_volatile(user_page) != 0x5041_5241_474F_4E4F
            || core::ptr::read_volatile(kernel_page) != 0x4B45_524E_454C_3039
        {
            uart.write_str("[FAIL] Page-granular mapping data test failed\n");
            halt();
        }
    }

    uart.write_str("[ OK ] 4 KiB page-granular mapping installed\n");
    uart.write_str("[ OK ] EL0-accessible page descriptor verified\n");
    uart.write_str("[ OK ] Kernel-only page descriptor verified\n");
    uart.write_str("[ OK ] User/kernel page execute-never permissions verified\n");
    uart.write_str("[ OK ] Page mapping read/write test passed\n");

    // 0.1.0: create and switch between two distinct process page-table roots.
    let (process_a_root, process_b_root) = match unsafe {
        memory::init_process_address_spaces()
    } {
        Some(roots) => roots,
        None => {
            uart.write_str("[FAIL] Process address-space creation failed\n");
            halt();
        }
    };
    if process_a_root == process_b_root {
        uart.write_str("[FAIL] Process address-space roots are not independent\n");
        halt();
    }
    uart.write_str("[ OK ] Two independent process page-table roots created\n");

    if !unsafe { memory::switch_address_space(process_a_root) }
        || memory::current_address_space_root() != process_a_root
    {
        uart.write_str("[FAIL] Process A address-space switch failed\n");
        halt();
    }
    uart.write_str("[ OK ] Process A TTBR0 address-space switch passed\n");

    if !unsafe { memory::switch_address_space(process_b_root) }
        || memory::current_address_space_root() != process_b_root
    {
        uart.write_str("[FAIL] Process B address-space switch failed\n");
        halt();
    }
    uart.write_str("[ OK ] Process B TTBR0 address-space switch passed\n");

    let kernel_root = unsafe { memory::bootstrap_address_space_root() };
    if !unsafe { memory::switch_address_space(kernel_root) }
        || memory::current_address_space_root() != kernel_root
    {
        uart.write_str("[FAIL] Kernel address-space restore failed\n");
        halt();
    }
    uart.write_str("[ OK ] Kernel address-space restored\n");
    uart.write_str("[ OK ] Address-space switching test passed\n");
    trace_sync_mutex_owner("after_address_space_tests");

    // 0.2.1: give each process the same user VA backed by a different frame.
    let process_a_frame = match memory::allocate_frame() {
        Some(frame) => frame,
        None => { uart.write_str("[FAIL] Process A private frame allocation failed\n"); halt(); }
    };
    let process_b_frame = match memory::allocate_frame() {
        Some(frame) => frame,
        None => { uart.write_str("[FAIL] Process B private frame allocation failed\n"); halt(); }
    };
    if process_a_frame == process_b_frame {
        uart.write_str("[FAIL] Processes received the same physical frame\n");
        halt();
    }
    unsafe {
        core::ptr::write_bytes(process_a_frame as *mut u8, 0, memory::FRAME_SIZE);
        core::ptr::write_bytes(process_b_frame as *mut u8, 0, memory::FRAME_SIZE);
        if !memory::map_process_user_page(process_a_root, memory::PROCESS_USER_VA, process_a_frame)
            || !memory::map_process_user_page(process_b_root, memory::PROCESS_USER_VA, process_b_frame)
        {
            uart.write_str("[FAIL] Private process page mapping failed\n");
            halt();
        }
        if !memory::process_user_mapping_valid(process_a_root, memory::PROCESS_USER_VA, process_a_frame)
            || !memory::process_user_mapping_valid(process_b_root, memory::PROCESS_USER_VA, process_b_frame)
        {
            uart.write_str("[FAIL] Private process page permissions failed\n");
            halt();
        }
        if !memory::process_kernel_mapping_el0_denied(process_a_root)
            || !memory::process_kernel_mapping_el0_denied(process_b_root)
        {
            uart.write_str("[FAIL] Kernel mapping is accessible to EL0\n");
            halt();
        }
    }
    uart.write_str("[ OK ] Private process user pages mapped\n");
    uart.write_str("[ OK ] User pages have EL0 read/write and execute-never permissions\n");
    uart.write_str("[ OK ] Kernel identity mappings remain EL0-inaccessible\n");

    let process_user_word = memory::PROCESS_USER_VA as *mut u64;
    if !unsafe { memory::switch_address_space(process_a_root) } {
        uart.write_str("[FAIL] Process A private mapping switch failed\n");
        halt();
    }
    unsafe { core::ptr::write_volatile(process_user_word, 0xA11C_E001_0000_0001); }
    if !unsafe { memory::switch_address_space(process_b_root) } {
        uart.write_str("[FAIL] Process B private mapping switch failed\n");
        halt();
    }
    if unsafe { core::ptr::read_volatile(process_user_word) } != 0 {
        uart.write_str("[FAIL] Process B observed Process A private data\n");
        halt();
    }
    unsafe { core::ptr::write_volatile(process_user_word, 0xB22C_E002_0000_0002); }
    if !unsafe { memory::switch_address_space(process_a_root) }
        || unsafe { core::ptr::read_volatile(process_user_word) } != 0xA11C_E001_0000_0001
    {
        uart.write_str("[FAIL] Process A private data was not preserved\n");
        halt();
    }
    if !unsafe { memory::switch_address_space(process_b_root) }
        || unsafe { core::ptr::read_volatile(process_user_word) } != 0xB22C_E002_0000_0002
    {
        uart.write_str("[FAIL] Process B private data was not preserved\n");
        halt();
    }
    if !unsafe { memory::switch_address_space(kernel_root) } {
        uart.write_str("[FAIL] Kernel address-space restore after isolation test failed\n");
        halt();
    }
    uart.write_str("[ OK ] Same virtual address resolves to process-private frames\n");
    uart.write_str("[ OK ] Process address-space data isolation test passed\n");

    // 0.2.9: retain the dynamic process-root reclamation regression test
    // and that a released fixed-pool slot can be allocated again.
    if !unsafe { memory::dynamic_address_space_reclaim_self_test() } {
        uart.write_str("[FAIL] Dynamic address-space reclamation self-test failed\n");
        halt();
    }
    uart.write_str("[ OK ] Dynamic process address-space frame reclamation passed\n");
    uart.write_str("[ OK ] Released address-space pool slot reused successfully\n");

    // 0.2.0: establish process identity and lifecycle management on top of
    // the two address-space roots created above. EL0 scheduling is a later step.
    if !process::self_test(process_a_root, process_b_root) {
        uart.write_str("[FAIL] Process manager lifecycle self-test failed\n");
        halt();
    }
    uart.write_str("[ OK ] Process manager initialized (8 fixed process slots)\n");
    uart.write_str("[ OK ] Process IDs and parent-child relationship passed\n");
    uart.write_str("[ OK ] Process lifecycle transitions passed\n");
    uart.write_str("[ OK ] Process exit status and wait passed\n");
    uart.write_str("[ OK ] Process reaping and stale-ID rejection passed\n");
    trace_sync_mutex_owner("after_process_manager_tests");
    if !syscall::process_syscall_self_test(process_a_root, process_b_root) {
        uart.write_str("[FAIL] Process-aware syscall self-test failed\n");
        halt();
    }
    uart.write_str("[ OK ] Process-aware GETPID and GETPPID syscalls passed\n");
    uart.write_str("[ OK ] Process-aware state and wait-status syscalls passed\n");
    uart.write_str("[ OK ] Syscall PID, parent-permission, and image-selector validation passed\n");
    if !elf::validation_self_test() {
        uart.write_str("[FAIL] ELF64 format validation self-test failed\n");
        halt();
    }
    uart.write_str("[ OK ] ELF64 AArch64 executable format validation passed\n");
    if !elf::loader_self_test(process_a_root) {
        uart.write_str("[FAIL] ELF64 PT_LOAD loader self-test failed\n");
        halt();
    }
    uart.write_str("[ OK ] ELF64 PT_LOAD segment mapped into private process memory\n");
    uart.write_str("[ OK ] ELF entry point and executable page permissions validated\n");
    uart.write_str("[ OK ] ELF segment file data and BSS zero-fill passed\n");

    // Initialize and exercise the fixed-region kernel heap.
    if !heap::init() {
        uart.write_str("[FAIL] Kernel heap initialization failed\n");
        halt();
    }
    uart.write_str("[ OK ] Kernel heap initialized (64 KiB fixed region)\n");

    let allocation_a = match heap::kmalloc(100) {
        Some(pointer) => pointer,
        None => {
            uart.write_str("[FAIL] First kernel heap allocation failed\n");
            halt();
        }
    };
    let allocation_b = match heap::kmalloc(700) {
        Some(pointer) => pointer,
        None => {
            uart.write_str("[FAIL] Second kernel heap allocation failed\n");
            halt();
        }
    };

    if allocation_a as usize % 16 != 0 || allocation_b as usize % 16 != 0 {
        uart.write_str("[FAIL] Kernel heap alignment test failed\n");
        halt();
    }

    unsafe {
        for index in 0..100 {
            core::ptr::write_volatile(allocation_a.add(index), index as u8);
        }
        for index in 0..700 {
            core::ptr::write_volatile(allocation_b.add(index), (index ^ 0x5A) as u8);
        }
        for index in 0..100 {
            if core::ptr::read_volatile(allocation_a.add(index)) != index as u8 {
                uart.write_str("[FAIL] Kernel heap data integrity test failed\n");
                halt();
            }
        }
    }

    if heap::kfree(allocation_a).is_err() {
        uart.write_str("[FAIL] Kernel heap first free failed\n");
        halt();
    }
    if heap::kfree(allocation_a) != Err(heap::HeapError::AlreadyFreed) {
        uart.write_str("[FAIL] Kernel heap double-free guard failed\n");
        halt();
    }

    if heap::kfree(allocation_b).is_err() {
        uart.write_str("[FAIL] Kernel heap second free failed\n");
        halt();
    }

    let allocation_c = match heap::kmalloc(1024) {
        Some(pointer) => pointer,
        None => {
            uart.write_str("[FAIL] Kernel heap reuse/coalescing test failed\n");
            halt();
        }
    };
    if heap::kfree(allocation_c).is_err() {
        uart.write_str("[FAIL] Kernel heap cleanup failed\n");
        halt();
    }

    uart.write_str("[ OK ] Kernel heap alignment test passed\n");
    uart.write_str("[ OK ] Kernel heap data integrity test passed\n");
    uart.write_str("[ OK ] Kernel heap free and double-free guard passed\n");
    uart.write_str("[ OK ] Kernel heap reuse/coalescing test passed\n");
    trace_sync_mutex_owner("after_heap_tests");
    uart.write_str("Kernel heap free bytes: ");
    uart.write_dec(heap::free_bytes());
    uart.write_str("\n");

    // Enter AArch64 EL0, issue SVC calls, then return to this EL1 caller.
    // Page-level memory isolation is not implemented in this milestone.
    uart.write_str("[ OK ] EL0 user stack prepared\n");
    if !syscall::run_user_test() {
        uart.write_str("[FAIL] EL0 system call / return test failed\n");
        halt();
    }
    uart.write_str("[ OK ] EL0 user mode entered\n");
    uart.write_str("[ OK ] SVC syscall dispatcher responded\n");
    uart.write_str("[ OK ] User task returned to EL1 via exit syscall\n");
    uart.write_str("[ OK ] User/kernel privilege transition test passed\n");

    // Execute a separately compiled ELF64 image in EL0 and verify its SVC exit.
    uart.write_str("[ OK ] Independent user ELF staged in kernel image\n");
    match syscall::run_independent_user_program(process_b_root) {
        Ok(42) => uart.write_str("[ OK ] Independently compiled user ELF executed in EL0\n[ OK ] User ELF SYS_EXIT returned status 42\n"),
        Ok(status) => { uart.write_str("[FAIL] User ELF returned unexpected status: "); uart.write_dec(status as usize); uart.write_str("\n"); halt(); }
        Err(_) => { uart.write_str("[FAIL] Independent user ELF execution failed\n"); halt(); }
    }

    // Validate the kernel object table before starting preemptive scheduling.
    if !object::self_test() {
        uart.write_str("[FAIL] Kernel object/handle self-test failed\n");
        halt();
    }
    uart.write_str("[ OK ] Kernel object table initialized\n");
    uart.write_str("[ OK ] Task-local object handles isolated\n");
    uart.write_str("[ OK ] Object reference counting and close passed\n");
    uart.write_str("[ OK ] Stale handles rejected after task-slot cleanup\n");
    trace_sync_mutex_owner("after_object_tests");

    // Configure the QEMU virt GICv2 CPU/distributor interfaces. The timer is
    // armed with IRQs still masked; the first task restore unmasks them only
    // after execution has moved onto a dedicated task stack.
    if !timer::init_controller() {
        uart.write_str("[FAIL] GIC interrupt controller initialization failed\n");
        halt();
    }
    uart.write_str("[ OK ] GICv2 interrupt controller initialized\n");
    trace_sync_mutex_owner("after_gic_init");

    if !scheduler::init([task_a, task_b, scheduler_monitor]) {
        uart.write_str("[FAIL] Kernel task scheduler initialization failed\n");
        halt();
    }
    uart.write_str("[ OK ] Three kernel task contexts and idle context initialized\n");
    uart.write_str("[ OK ] Independent task stacks allocated\n");
    trace_sync_mutex_owner("after_scheduler_init");

    // 0.2.2: bind the first two scheduled execution contexts to independent
    // process records. The monitor remains a kernel-only scheduler task.
    let scheduled_process_a = match process::create(process_a_root, None) {
        Ok(id) => id, Err(_) => { uart.write_str("[FAIL] Scheduler process A creation failed\n"); halt(); }
    };
    let scheduled_process_b = match process::create(process_b_root, None) {
        Ok(id) => id, Err(_) => { uart.write_str("[FAIL] Scheduler process B creation failed\n"); halt(); }
    };
    if process::mark_ready(scheduled_process_a).is_err()
        || process::mark_ready(scheduled_process_b).is_err()
        || !scheduler::bind_process(0, scheduled_process_a)
        || !scheduler::bind_process(1, scheduled_process_b)
    {
        uart.write_str("[FAIL] Scheduler/process address-space binding failed\n");
        halt();
    }
    SCHEDULED_ROOT_A.store(process_a_root, core::sync::atomic::Ordering::Release);
    SCHEDULED_ROOT_B.store(process_b_root, core::sync::atomic::Ordering::Release);
    SCHEDULED_PROCESS_BINDING_PASSED.store(true, core::sync::atomic::Ordering::Release);
    uart.write_str("[ OK ] Scheduler tasks bound to independent process IDs\n");
    uart.write_str("[ OK ] Per-process TTBR0 switching enabled on context switch\n");

    let scheduled_user_root = match unsafe { memory::create_additional_process_address_space() } {
        Some(root) => root,
        None => { uart.write_str("[FAIL] Dedicated EL0 process address space creation failed\n"); halt(); }
    };
    uart.write_str("[ OK ] Dedicated EL0 process address space created\n");
    let scheduled_user_pid = match syscall::stage_scheduled_user_process(scheduled_user_root) {
        Ok(pid) => pid,
        Err(_) => { uart.write_str("[FAIL] Scheduler-owned EL0 process staging failed\n"); halt(); }
    };
    SCHEDULED_USER_PID.store(scheduled_user_pid.0, core::sync::atomic::Ordering::Release);
    uart.write_str("[ OK ] EL0 scheduler context initialized\n");
    uart.write_str("[ OK ] User process bound to scheduler\n");
    // 0.2.7: a second independently mapped EL0 process, parented to process A.
    let second_user_root = match unsafe { memory::create_process_address_space() } {
        Some(root) => root,
        None => { uart.write_str("[FAIL] Second process address-space allocation failed\n"); halt(); }
    };
    let second_user_pid = match syscall::stage_scheduled_user_process_with_parent(
        second_user_root, Some(scheduled_process_a)
    ) {
        Ok(pid) => pid,
        Err(_) => { uart.write_str("[FAIL] Second EL0 process staging failed\n"); halt(); }
    };
    SCHEDULED_USER_PID_SECOND.store(second_user_pid.0, core::sync::atomic::Ordering::Release);
    SCHEDULED_PARENT_PID.store(scheduled_process_a.0, core::sync::atomic::Ordering::Release);
    uart.write_str("[ OK ] Bounded process address-space pool allocated second root\n");
    uart.write_str("[ OK ] Second independent EL0 process created with unique PID\n");
    uart.write_str("[ OK ] Parent-child process relationship assigned\n");
    uart.write_str("[ OK ] Two independent ELF process contexts staged\n");

    // 0.3.0: first independently compiled userland process.
    uart.write_str("\nStarting init...\n");
    let init_root = match unsafe { memory::create_process_address_space() } {
        Some(root) => root,
        None => { uart.write_str("[FAIL] Init address-space allocation failed\n"); halt(); }
    };
    let init_pid = match syscall::stage_init_process(init_root) {
        Ok(pid) => pid,
        Err(_) => { uart.write_str("[FAIL] Init ELF staging failed\n"); halt(); }
    };
    uart.write_str("[ OK ] Init ELF loaded into private address space\n");
    uart.write_str("[ OK ] Init process created with PID ");
    uart.write_dec(init_pid.0 as usize);
    uart.write_str("\n[ OK ] Init process scheduled for EL0 execution\n");
    uart.write_str("[ OK ] Initial userland process staged\n");
    trace_sync_mutex_owner("after_userland_staging");

    trace_sync_mutex_owner("before_timer_start");
    sample_sync_mutex_owner(2);
    if !timer::start_masked() {
        uart.write_str("[FAIL] ARM generic physical timer initialization failed\n");
        halt();
    }
    uart.write_str("[ OK ] ARM generic physical timer configured (100 Hz)\n");
    uart.write_str("[ OK ] Preemptive round-robin scheduler starting\n");
    trace_sync_mutex_owner("before_scheduler_start");
    sample_sync_mutex_owner(3);
    uart.write_str("[MUTEXSNAP] entry=");
    uart.write_hex(SYNC_MUTEX_BOOT_OWNER_ENTRY.load(core::sync::atomic::Ordering::Relaxed) as u64);
    uart.write_str(" graphics=");
    uart.write_hex(SYNC_MUTEX_BOOT_OWNER_GRAPHICS.load(core::sync::atomic::Ordering::Relaxed) as u64);
    uart.write_str(" pre_timer=");
    uart.write_hex(SYNC_MUTEX_BOOT_OWNER_PRE_TIMER.load(core::sync::atomic::Ordering::Relaxed) as u64);
    uart.write_str(" pre_scheduler=");
    uart.write_hex(SYNC_MUTEX_BOOT_OWNER_PRE_SCHEDULER.load(core::sync::atomic::Ordering::Relaxed) as u64);
    uart.write_str("\n");
    uart.write_str("[MUTEXWATCH] PRESTART mutex=");
    uart.write_hex((&SYNC_MUTEX as *const sync::Mutex) as usize as u64);
    uart.write_str(" owner=");
    let prestart_owner = SYNC_MUTEX.debug_owner();
    if prestart_owner == usize::MAX { uart.write_str("NONE"); }
    else { uart.write_dec(prestart_owner); }
    uart.write_str("\n");

    scheduler::start()

}

static TASK_A_ITERATIONS: core::sync::atomic::AtomicU64 =
    core::sync::atomic::AtomicU64::new(0);
static TASK_B_ITERATIONS: core::sync::atomic::AtomicU64 =
    core::sync::atomic::AtomicU64::new(0);
static TASK_A_RESUMED: core::sync::atomic::AtomicBool =
    core::sync::atomic::AtomicBool::new(false);
static DYNAMIC_TASK_RAN: core::sync::atomic::AtomicBool =
    core::sync::atomic::AtomicBool::new(false);
static DYNAMIC_TASK_RUNS: core::sync::atomic::AtomicUsize =
    core::sync::atomic::AtomicUsize::new(0);
static REUSE_TASK_STARTED: core::sync::atomic::AtomicBool =
    core::sync::atomic::AtomicBool::new(false);
static REUSE_TASK_PASSED: core::sync::atomic::AtomicBool =
    core::sync::atomic::AtomicBool::new(false);
static TASK_LIFECYCLE_PASSED: core::sync::atomic::AtomicBool =
    core::sync::atomic::AtomicBool::new(false);
static SCHEDULER_BASELINE_PASSED: core::sync::atomic::AtomicBool =
    core::sync::atomic::AtomicBool::new(false);
static TASK0_QUANTA_AT_EXIT: core::sync::atomic::AtomicU64 =
    core::sync::atomic::AtomicU64::new(0);
static DYNAMIC_TASK_ID: core::sync::atomic::AtomicUsize =
    core::sync::atomic::AtomicUsize::new(usize::MAX);
static TASK_A_WAKE_SUCCEEDED: core::sync::atomic::AtomicBool =
    core::sync::atomic::AtomicBool::new(false);
static IPC_MESSAGE_SENT: core::sync::atomic::AtomicBool =
    core::sync::atomic::AtomicBool::new(false);
static IPC_MESSAGE_SEND_FAILED: core::sync::atomic::AtomicBool =
    core::sync::atomic::AtomicBool::new(false);
static IPC_TEST_PASSED: core::sync::atomic::AtomicBool =
    core::sync::atomic::AtomicBool::new(false);
#[no_mangle]
pub static SYNC_MUTEX: sync::Mutex = sync::Mutex::new();
#[no_mangle]
pub static SYNC_MUTEX_BOOT_OWNER_PRE_BSS: core::sync::atomic::AtomicUsize =
    core::sync::atomic::AtomicUsize::new(usize::MAX);
#[no_mangle]
pub static SYNC_MUTEX_BOOT_OWNER_POST_BSS: core::sync::atomic::AtomicUsize =
    core::sync::atomic::AtomicUsize::new(usize::MAX);
static SYNC_MUTEX_BOOT_OWNER_ENTRY: core::sync::atomic::AtomicUsize =
    core::sync::atomic::AtomicUsize::new(usize::MAX);
static SYNC_MUTEX_BOOT_OWNER_GRAPHICS: core::sync::atomic::AtomicUsize =
    core::sync::atomic::AtomicUsize::new(usize::MAX);
static SYNC_MUTEX_BOOT_OWNER_PRE_TIMER: core::sync::atomic::AtomicUsize =
    core::sync::atomic::AtomicUsize::new(usize::MAX);
static SYNC_MUTEX_BOOT_OWNER_PRE_SCHEDULER: core::sync::atomic::AtomicUsize =
    core::sync::atomic::AtomicUsize::new(usize::MAX);

fn sample_sync_mutex_owner(slot: usize) {
    use core::sync::atomic::Ordering;
    let owner = SYNC_MUTEX.debug_owner();
    match slot {
        0 => SYNC_MUTEX_BOOT_OWNER_ENTRY.store(owner, Ordering::Relaxed),
        1 => SYNC_MUTEX_BOOT_OWNER_GRAPHICS.store(owner, Ordering::Relaxed),
        2 => SYNC_MUTEX_BOOT_OWNER_PRE_TIMER.store(owner, Ordering::Relaxed),
        _ => SYNC_MUTEX_BOOT_OWNER_PRE_SCHEDULER.store(owner, Ordering::Relaxed),
    }
}

#[inline(never)]
fn trace_sync_mutex_owner(stage: &str) {
    let uart = Uart;
    uart.write_str("[MUTEXPOINT] ");
    uart.write_str(stage);
    uart.write_str(" owner=");
    uart.write_hex(SYNC_MUTEX.debug_owner() as u64);
    uart.write_str("\n");
}
static SYNC_SEMAPHORE: sync::Semaphore = sync::Semaphore::new(0, 1);
static SYNC_SHARED_VALUE: core::sync::atomic::AtomicU64 =
    core::sync::atomic::AtomicU64::new(0);
static SYNC_MUTEX_ATTEMPTED: core::sync::atomic::AtomicBool =
    core::sync::atomic::AtomicBool::new(false);
static SYNC_MUTEX_CONFIRMED: core::sync::atomic::AtomicBool =
    core::sync::atomic::AtomicBool::new(false);
static SYNC_SEMAPHORE_PASSED: core::sync::atomic::AtomicBool =
    core::sync::atomic::AtomicBool::new(false);
static SYNC_RECURSIVE_GUARD_PASSED: core::sync::atomic::AtomicBool =
    core::sync::atomic::AtomicBool::new(false);
static SYNC_SEMAPHORE_BOUNDS_PASSED: core::sync::atomic::AtomicBool =
    core::sync::atomic::AtomicBool::new(false);

static SCHEDULED_USER_PID: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
static SCHEDULED_USER_PID_SECOND: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
static SCHEDULED_PARENT_PID: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
static SCHEDULED_ROOT_A: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);
static SCHEDULED_ROOT_B: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);
static SCHEDULED_PROCESS_BINDING_PASSED: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
static SCHEDULED_ROOT_A_OBSERVED: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
static SCHEDULED_ROOT_B_OBSERVED: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

extern "C" fn task_a() -> ! {
    if memory::current_address_space_root() == SCHEDULED_ROOT_A.load(core::sync::atomic::Ordering::Acquire) {
        SCHEDULED_ROOT_A_OBSERVED.store(true, core::sync::atomic::Ordering::Release);
    }
    Uart.write_str("[SYNCDBG] Task A entered\n");
    // First prove this task has been preempted at least once, then block.
    while scheduler::task_ticks(0).unwrap_or(0) == 0 {
        TASK_A_ITERATIONS.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
        core::hint::spin_loop();
    }
    Uart.write_str("[SYNCDBG] Task A observed first preemption; entering BLOCKED state\n");
    // Task 1 will wake task 0 after observing its BLOCKED state.
    scheduler::block_current();
    Uart.write_str("[SYNCDBG] Task A resumed after wakeup\n");
    TASK_A_RESUMED.store(true, core::sync::atomic::Ordering::Release);
    Uart.write_str("[SYNCDBG] Task A exiting\n");
    scheduler::exit_current()
}

extern "C" fn task_b() -> ! {
    if memory::current_address_space_root() == SCHEDULED_ROOT_B.load(core::sync::atomic::Ordering::Acquire) {
        SCHEDULED_ROOT_B_OBSERVED.store(true, core::sync::atomic::Ordering::Release);
    }
    Uart.write_str("[SYNCDBG] Task B entered\n");
    loop {
        TASK_B_ITERATIONS.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
        if scheduler::task_state(0) == Some(scheduler::TaskState::Blocked)
            && !TASK_A_WAKE_SUCCEEDED.load(core::sync::atomic::Ordering::Acquire)
        {
            // Publish the expected wake before calling wake_task. The monitor
            // requires Task A to be both EXITED and resumed before accepting
            // this flag, so publishing early cannot produce a false pass; it
            // only prevents a timer preemption between wake_task() and the
            // diagnostic store from leaving the monitor waiting forever.
            TASK_A_WAKE_SUCCEEDED.store(true, core::sync::atomic::Ordering::Release);
            if scheduler::wake_task(0) {
                Uart.write_str("[SYNCDBG] Task B successfully woke Task A\n");
            } else {
                TASK_A_WAKE_SUCCEEDED.store(false, core::sync::atomic::Ordering::Release);
                Uart.write_str("[SYNCDBG] Task B observed Task A BLOCKED but wake_task rejected it\n");
            }
        }
        // The monitor blocks in receive_blocking() first. Send only after its
        // BLOCKED state is visible, proving the IPC wakeup path.
        if scheduler::task_state(2) == Some(scheduler::TaskState::Blocked)
            && !IPC_MESSAGE_SENT.load(core::sync::atomic::Ordering::Acquire)
            && !IPC_MESSAGE_SEND_FAILED.load(core::sync::atomic::Ordering::Acquire)
        {
            const IPC_TEST_TAG: u64 = 0x5041_5241_474F_4E31;
            let payload = [0x4950_435F_4F4B, 0x0170_0001];
            // Acquire the mutex BEFORE waking the monitor. Sending IPC first
            // allowed the monitor to race ahead, acquire the mutex itself,
            // and invert the ownership order this regression test expects.
            Uart.write_str("[MUTEXSNAP] at_task_b entry=");
            Uart.write_hex(SYNC_MUTEX_BOOT_OWNER_ENTRY.load(core::sync::atomic::Ordering::Relaxed) as u64);
            Uart.write_str(" graphics=");
            Uart.write_hex(SYNC_MUTEX_BOOT_OWNER_GRAPHICS.load(core::sync::atomic::Ordering::Relaxed) as u64);
            Uart.write_str(" pre_timer=");
            Uart.write_hex(SYNC_MUTEX_BOOT_OWNER_PRE_TIMER.load(core::sync::atomic::Ordering::Relaxed) as u64);
            Uart.write_str(" pre_scheduler=");
            Uart.write_hex(SYNC_MUTEX_BOOT_OWNER_PRE_SCHEDULER.load(core::sync::atomic::Ordering::Relaxed) as u64);
            Uart.write_str(" current=");
            Uart.write_hex(SYNC_MUTEX.debug_owner() as u64);
            Uart.write_str("\n");
            Uart.write_str("[SYNCDBG] Task B acquiring mutex; task=");
            Uart.write_dec(scheduler::current_task_id());
            Uart.write_str(" state=");
            Uart.write_dec(match scheduler::task_state(scheduler::current_task_id()) {
                Some(scheduler::TaskState::Ready) => 0,
                Some(scheduler::TaskState::Running) => 1,
                Some(scheduler::TaskState::Blocked) => 2,
                Some(scheduler::TaskState::Exited) => 3,
                _ => 4,
            });
            Uart.write_str(" locked=");
            Uart.write_dec(SYNC_MUTEX.is_locked() as usize);
            Uart.write_str("\n");
            let guard = match SYNC_MUTEX.lock() {
                Ok(guard) => {
                    Uart.write_str("[SYNCDBG] Task B acquired mutex\n");
                    guard
                },
                Err(error) => {
                    Uart.write_str("[FAIL] Task B mutex lock error=");
                    Uart.write_dec(match error {
                        sync::SyncError::NotTaskContext => 1,
                        sync::SyncError::RecursiveLock => 2,
                        sync::SyncError::NotOwner => 3,
                        sync::SyncError::SemaphoreFull => 4,
                    });
                    Uart.write_str(" current_task=");
                    Uart.write_dec(scheduler::current_task_id());
                    Uart.write_str("\n");
                    IPC_MESSAGE_SEND_FAILED.store(true, core::sync::atomic::Ordering::Release);
                    scheduler::exit_current();
                }
            };
            if !matches!(SYNC_MUTEX.try_lock(), Err(sync::SyncError::RecursiveLock)) {
                IPC_MESSAGE_SEND_FAILED.store(true, core::sync::atomic::Ordering::Release);
                drop(guard);
                scheduler::exit_current();
            }
            SYNC_RECURSIVE_GUARD_PASSED.store(true, core::sync::atomic::Ordering::Release);
            let capacity_probe = sync::Semaphore::new(1, 1);
            if !matches!(capacity_probe.post(), Err(sync::SyncError::SemaphoreFull)) {
                drop(guard);
                IPC_MESSAGE_SEND_FAILED.store(true, core::sync::atomic::Ordering::Release);
                scheduler::exit_current();
            }
            SYNC_SEMAPHORE_BOUNDS_PASSED.store(true, core::sync::atomic::Ordering::Release);
            SYNC_SHARED_VALUE.store(0x5341_4645_5F4D_5554, core::sync::atomic::Ordering::Release);

            // Publish the one-shot attempt and wake the monitor only after
            // Task B owns the mutex. The monitor must then block on this lock.
            Uart.write_str("[SYNCDBG] Task B sending IPC\n");
            IPC_MESSAGE_SENT.store(true, core::sync::atomic::Ordering::Release);
            if ipc::send(2, IPC_TEST_TAG, &payload).is_err() {
                IPC_MESSAGE_SEND_FAILED.store(true, core::sync::atomic::Ordering::Release);
                drop(guard);
                scheduler::exit_current();
            }

            Uart.write_str("[SYNCDBG] Task B owns mutex; waiting for monitor\n");
            while !SYNC_MUTEX_ATTEMPTED.load(core::sync::atomic::Ordering::Acquire)
                || scheduler::task_state(2) != Some(scheduler::TaskState::Blocked)
            {
                core::hint::spin_loop();
            }
            Uart.write_str("[SYNCDBG] Task B releasing mutex to monitor\n");
            drop(guard);

            // The monitor signals after it owns the mutex, then blocks on
            // the zero-count semaphore. Post only once that block is real.
            while !SYNC_MUTEX_CONFIRMED.load(core::sync::atomic::Ordering::Acquire)
                || scheduler::task_state(2) != Some(scheduler::TaskState::Blocked)
            {
                core::hint::spin_loop();
            }
            Uart.write_str("[SYNCDBG] Task B posting semaphore\n");
            if SYNC_SEMAPHORE.post().is_err() {
                IPC_MESSAGE_SEND_FAILED.store(true, core::sync::atomic::Ordering::Release);
            }
        }
        core::hint::spin_loop();
    }
}

extern "C" fn dynamically_created_task() -> ! {
    DYNAMIC_TASK_RAN.store(true, core::sync::atomic::Ordering::Release);
    DYNAMIC_TASK_RUNS.fetch_add(1, core::sync::atomic::Ordering::AcqRel);
    scheduler::exit_current()
}

extern "C" fn scheduler_monitor() -> ! {
    let uart = Uart;
    uart.write_str("[SYNCDBG] Monitor entered; waiting for IPC\n");
    // Task B waits until this task is BLOCKED, then sends the test message.
    let received = match ipc::receive_blocking() {
        Ok(message) => message,
        Err(_) => {
            uart.write_str("[FAIL] IPC blocking receive failed\n");
            halt();
        }
    };
    const IPC_TEST_TAG: u64 = 0x5041_5241_474F_4E31;
    let ipc_valid = received.sender == 1
        && received.tag == IPC_TEST_TAG
        && received.len == 2
        && received.data[0] == 0x4950_435F_4F4B
        && received.data[1] == 0x0170_0001
        && IPC_MESSAGE_SENT.load(core::sync::atomic::Ordering::Acquire)
        && !IPC_MESSAGE_SEND_FAILED.load(core::sync::atomic::Ordering::Acquire);
    if !ipc_valid {
        uart.write_str("[FAIL] IPC message validation failed\n");
        halt();
    }
    IPC_TEST_PASSED.store(true, core::sync::atomic::Ordering::Release);
    uart.write_str("[SYNCDBG] Monitor received and validated IPC\n");

    // Task B owns the mutex and waits for this attempt. Acquiring here must
    // block, then resume after Task B releases it.
    SYNC_MUTEX_ATTEMPTED.store(true, core::sync::atomic::Ordering::Release);
    uart.write_str("[SYNCDBG] Monitor attempting mutex\n");
    let mutex_guard = match SYNC_MUTEX.lock() {
        Ok(guard) => guard,
        Err(_) => {
            uart.write_str("[FAIL] Synchronization mutex acquisition failed\n");
            halt();
        }
    };
    uart.write_str("[SYNCDBG] Monitor acquired mutex\n");
    let protected_value = SYNC_SHARED_VALUE.load(core::sync::atomic::Ordering::Acquire);
    if protected_value != 0x5341_4645_5F4D_5554 {
        uart.write_str("[FAIL] Synchronization mutex protected data mismatch\n");
        halt();
    }
    drop(mutex_guard);
    SYNC_MUTEX_CONFIRMED.store(true, core::sync::atomic::Ordering::Release);
    uart.write_str("[SYNCDBG] Monitor released mutex; waiting semaphore\n");

    // Task B posts only after this task has entered the semaphore wait queue.
    if SYNC_SEMAPHORE.wait().is_err() {
        uart.write_str("[FAIL] Synchronization semaphore wait failed\n");
        halt();
    }
    SYNC_SEMAPHORE_PASSED.store(true, core::sync::atomic::Ordering::Release);
    uart.write_str("[SYNCDBG] Monitor semaphore wait completed\n");

    // Task 0 is the original Task A. Capture its final accounting value
    // BEFORE create_task() can reclaim its Exited slot and reset its counter.
    // No other task creates tasks, so the slot remains stable while we wait.
    let mut last_task_a_report = timer::ticks();
    loop {
        let task_a_state = scheduler::task_state(0);
        let task_a_woken = TASK_A_WAKE_SUCCEEDED.load(core::sync::atomic::Ordering::Acquire);
        let task_a_resumed = TASK_A_RESUMED.load(core::sync::atomic::Ordering::Acquire);
        if task_a_state == Some(scheduler::TaskState::Exited) && task_a_resumed {
            break;
        }
        let now = timer::ticks();
        if now >= last_task_a_report.saturating_add(100) {
            last_task_a_report = now;
            uart.write_str("[SYNCDBG] waiting Task A: state=");
            uart.write_dec(match task_a_state {
                Some(scheduler::TaskState::Ready) => 0,
                Some(scheduler::TaskState::Running) => 1,
                Some(scheduler::TaskState::Blocked) => 2,
                Some(scheduler::TaskState::Exited) => 3,
                _ => 4,
            });
            uart.write_str(" wake="); uart.write_dec(task_a_woken as usize);
            uart.write_str(" resumed="); uart.write_dec(task_a_resumed as usize);
            uart.write_str(" task_ticks="); uart.write_dec(scheduler::task_ticks(0).unwrap_or(0) as usize);
            uart.write_str(" current="); uart.write_dec(scheduler::current_task_id());
            uart.write_str("\n");
        }
        core::hint::spin_loop();
    }
    let task_a_final_ticks = scheduler::task_ticks(0).unwrap_or(0);
    TASK0_QUANTA_AT_EXIT.store(task_a_final_ticks, core::sync::atomic::Ordering::Release);
    TASK_LIFECYCLE_PASSED.store(task_a_final_ticks > 0, core::sync::atomic::Ordering::Release);
    uart.write_str("[SYNCDBG] Task A final quanta captured before slot reuse: ");
    uart.write_dec(task_a_final_ticks as usize);
    uart.write_str("\n");
    if task_a_final_ticks == 0 {
        uart.write_str("[FAIL] Task A exited without recorded scheduler quanta\n");
        halt();
    }

    uart.write_str("[SYNCDBG] Semaphore test complete; creating dynamic task\n");
    match scheduler::create_task(dynamically_created_task) {
        Some(task_id) => {
            DYNAMIC_TASK_ID.store(task_id, core::sync::atomic::Ordering::Release);
            uart.write_str("[SYNCDBG] Dynamic task allocated id=");
            uart.write_dec(task_id);
            uart.write_str("\n");
        },
        None => {
            uart.write_str("[FAIL] Runtime task creation failed\n");
            halt();
        }
    }
    let mut last_gate_report = 0u64;
    loop {
        let ticks = timer::ticks();
        let a = TASK_A_ITERATIONS.load(core::sync::atomic::Ordering::Acquire);
        let b = TASK_B_ITERATIONS.load(core::sync::atomic::Ordering::Acquire);
        let task0_ticks = scheduler::task_ticks(0).unwrap_or(0);
        let task1_ticks = scheduler::task_ticks(1).unwrap_or(0);
        let task2_ticks = scheduler::task_ticks(2).unwrap_or(0);
        let task0_state = scheduler::task_state(0);
        let lifecycle_passed = task0_state == Some(scheduler::TaskState::Exited)
            && TASK_A_RESUMED.load(core::sync::atomic::Ordering::Acquire);
        if lifecycle_passed
            && !TASK_LIFECYCLE_PASSED.load(core::sync::atomic::Ordering::Acquire)
        {
            // Capture Task A's final scheduled quanta exactly once. The task
            // slot may later be reused, which resets its live tick counter.
            // Never overwrite this snapshot after reclamation.
            TASK0_QUANTA_AT_EXIT.store(task0_ticks, core::sync::atomic::Ordering::Release);
            TASK_LIFECYCLE_PASSED.store(true, core::sync::atomic::Ordering::Release);
        }
        if ticks >= 30 && a > 0 && b > 0 && scheduler::switch_count() >= 6
            // Task 0's live tick counter is reset when its exited slot is
            // reused. Use the latched pre-reclamation count instead.
            && TASK0_QUANTA_AT_EXIT.load(core::sync::atomic::Ordering::Acquire) > 0
            && task1_ticks > 0 && task2_ticks > 0
        {
            SCHEDULER_BASELINE_PASSED.store(true, core::sync::atomic::Ordering::Release);
        }
        let dynamic_id = DYNAMIC_TASK_ID.load(core::sync::atomic::Ordering::Acquire);
        let dynamic_task_exited = dynamic_id != usize::MAX
            && scheduler::task_state(dynamic_id) == Some(scheduler::TaskState::Exited)
            && DYNAMIC_TASK_RAN.load(core::sync::atomic::Ordering::Acquire);
        let user_pid_raw = SCHEDULED_USER_PID.load(core::sync::atomic::Ordering::Acquire);
        let user_pid = process::ProcessId(user_pid_raw);
        let user_process_exited = user_pid_raw != 0
            && process::state(user_pid) == Some(process::ProcessState::Exited);
        let user_status_ok = user_process_exited
            && process::wait_status(user_pid) == Ok(42);
        let user_preempted = scheduler::el0_preemption_count() > 0;
        let scheduled_user_passed = user_status_ok && user_preempted;
        let second_pid_raw = SCHEDULED_USER_PID_SECOND.load(core::sync::atomic::Ordering::Acquire);
        let second_pid = process::ProcessId(second_pid_raw);
        let parent_pid_raw = SCHEDULED_PARENT_PID.load(core::sync::atomic::Ordering::Acquire);
        let second_user_passed = second_pid_raw != 0
            && process::state(second_pid) == Some(process::ProcessState::Exited)
            && process::wait_status(second_pid) == Ok(42)
            && process::parent(second_pid) == Some(process::ProcessId(parent_pid_raw));
        let spawned_child_passed = syscall::spawned_child_reaped()
            && syscall::spawned_child_blocked()
            && syscall::spawned_child_status() == 42;

        // Reuse an exited task slot only after this monitor task is running
        // again, proving the exited task has been switched off its own stack.
        if lifecycle_passed && dynamic_task_exited
            && !REUSE_TASK_STARTED.swap(true, core::sync::atomic::Ordering::AcqRel)
        {
            let before = scheduler::task_count();
            if scheduler::create_task(dynamically_created_task).is_some() {
                if scheduler::reused_task_slots() > 0 && scheduler::task_count() == before {
                    REUSE_TASK_PASSED.store(true, core::sync::atomic::Ordering::Release);
                }
            } else {
                uart.write_str("[FAIL] Exited task slot reuse failed\n");
                halt();
            }
        }
        let reuse_passed = REUSE_TASK_PASSED.load(core::sync::atomic::Ordering::Acquire)
            && DYNAMIC_TASK_RUNS.load(core::sync::atomic::Ordering::Acquire) >= 2;

        if ticks >= last_gate_report + 10 {
            last_gate_report = ticks;
            // Report every predicate in the final boot gate. This makes a
            // missing desktop-start marker actionable instead of ambiguous.
            let gate_baseline = SCHEDULER_BASELINE_PASSED.load(core::sync::atomic::Ordering::Acquire);
            let gate_lifecycle = TASK_LIFECYCLE_PASSED.load(core::sync::atomic::Ordering::Acquire);
            let gate_ipc = IPC_TEST_PASSED.load(core::sync::atomic::Ordering::Acquire);
            let gate_semaphore = SYNC_SEMAPHORE_PASSED.load(core::sync::atomic::Ordering::Acquire);
            let gate_recursive = SYNC_RECURSIVE_GUARD_PASSED.load(core::sync::atomic::Ordering::Acquire);
            let gate_sem_bounds = SYNC_SEMAPHORE_BOUNDS_PASSED.load(core::sync::atomic::Ordering::Acquire);
            let gate_binding = SCHEDULED_PROCESS_BINDING_PASSED.load(core::sync::atomic::Ordering::Acquire);
            let gate_root_a = SCHEDULED_ROOT_A_OBSERVED.load(core::sync::atomic::Ordering::Acquire);
            let gate_root_b = SCHEDULED_ROOT_B_OBSERVED.load(core::sync::atomic::Ordering::Acquire);
            let gate_init = syscall::init_process_completed();
            let gate_service_reaped = syscall::service_process_reaped();
            let gate_service_status = syscall::service_process_status() == 0;
            uart.write_str("[BOOT-GATES] ticks="); uart.write_dec(ticks as usize);
            uart.write_str(" baseline="); uart.write_dec(gate_baseline as usize);
            uart.write_str(" lifecycle="); uart.write_dec(gate_lifecycle as usize);
            uart.write_str(" dynamic_exit="); uart.write_dec(dynamic_task_exited as usize);
            uart.write_str(" reuse="); uart.write_dec(reuse_passed as usize);
            uart.write_str(" ipc="); uart.write_dec(gate_ipc as usize);
            uart.write_str(" semaphore="); uart.write_dec(gate_semaphore as usize);
            uart.write_str(" recursive_mutex="); uart.write_dec(gate_recursive as usize);
            uart.write_str(" semaphore_bounds="); uart.write_dec(gate_sem_bounds as usize);
            uart.write_str(" process_binding="); uart.write_dec(gate_binding as usize);
            uart.write_str(" root_a="); uart.write_dec(gate_root_a as usize);
            uart.write_str(" root_b="); uart.write_dec(gate_root_b as usize);
            uart.write_str(" user_exit_status_preempt="); uart.write_dec(scheduled_user_passed as usize);
            uart.write_str(" second_user="); uart.write_dec(second_user_passed as usize);
            uart.write_str(" spawned_child="); uart.write_dec(spawned_child_passed as usize);
            uart.write_str(" init="); uart.write_dec(gate_init as usize);
            uart.write_str(" service_reaped="); uart.write_dec(gate_service_reaped as usize);
            uart.write_str(" service_status_zero="); uart.write_dec(gate_service_status as usize);
            uart.write_str(" dyn_id="); uart.write_dec(dynamic_id);
            uart.write_str(" dyn_state="); uart.write_dec(match scheduler::task_state(dynamic_id) { Some(scheduler::TaskState::Ready) => 0, Some(scheduler::TaskState::Running) => 1, Some(scheduler::TaskState::Blocked) => 2, Some(scheduler::TaskState::Exited) => 3, _ => 4 });
            uart.write_str(" dyn_runs="); uart.write_dec(DYNAMIC_TASK_RUNS.load(core::sync::atomic::Ordering::Acquire));
            uart.write_str(" task_quanta(A/B/M)="); uart.write_dec(task0_ticks as usize); uart.write_str("/"); uart.write_dec(task1_ticks as usize); uart.write_str("/"); uart.write_dec(task2_ticks as usize);
            uart.write_str("\n");
        }

        if SCHEDULER_BASELINE_PASSED.load(core::sync::atomic::Ordering::Acquire)
            && TASK_LIFECYCLE_PASSED.load(core::sync::atomic::Ordering::Acquire)
            && dynamic_task_exited && reuse_passed
            && IPC_TEST_PASSED.load(core::sync::atomic::Ordering::Acquire)
            && SYNC_SEMAPHORE_PASSED.load(core::sync::atomic::Ordering::Acquire)
            && SYNC_RECURSIVE_GUARD_PASSED.load(core::sync::atomic::Ordering::Acquire)
            && SYNC_SEMAPHORE_BOUNDS_PASSED.load(core::sync::atomic::Ordering::Acquire)
            && SCHEDULED_PROCESS_BINDING_PASSED.load(core::sync::atomic::Ordering::Acquire)
            && SCHEDULED_ROOT_A_OBSERVED.load(core::sync::atomic::Ordering::Acquire)
            && SCHEDULED_ROOT_B_OBSERVED.load(core::sync::atomic::Ordering::Acquire)
            && scheduled_user_passed
            && second_user_passed
            && spawned_child_passed
            && syscall::init_process_completed()
            && syscall::service_process_reaped()
            && syscall::service_process_status() == 0
        {
            timer::stop();
            uart.write_str("[ OK ] User process entered EL0 through scheduler\n");
            uart.write_str("[ OK ] Timer IRQ preempted EL0 execution\n");
            uart.write_str("[ OK ] EL0 register context and SP_EL0 preserved\n");
            uart.write_str("[ OK ] User process resumed after preemption\n");
            uart.write_str("[ OK ] User process exited through SYS_EXIT with status 42\n");
            uart.write_str("[ OK ] Multiple EL0 processes executed independently\n");
            uart.write_str("[ OK ] Child process exit status and parent identity verified\n");
            uart.write_str("[ OK ] SYS_SPAWN created an independently scheduled child\n");
            uart.write_str("[ OK ] SYS_WAIT blocked parent until child exit and returned status 42\n");
            uart.write_str("[ OK ] Parent resumed after child-exit wakeup\n");
            uart.write_str("[ OK ] Spawned child address-space pages reclaimed\n");
            uart.write_str("[ OK ] Init process executed in EL0 and exited successfully\n");
            uart.write_str("[ OK ] Init launched the independently compiled service ELF\n");
            uart.write_str("[ OK ] Service process received a valid parent PID\n");
            uart.write_str("[ OK ] SYS_WAIT reaped the service and returned status 0\n");
            uart.write_str("[ OK ] Userland service launch lifecycle passed\n");
            uart.write_str("[ OK ] Userland shell ELF loaded and scheduled in EL0\n");
            uart.write_str("[ OK ] EL0 console syscall pointer validation passed\n");
            uart.write_str("[ OK ] Interactive userland shell command sequence passed\n");
            uart.write_str("[ OK ] Process lifecycle synchronized with scheduler\n");
            uart.write_str("[ OK ] Kernel tasks continued after user process exit\n");
            uart.write_str("[ OK ] Timer IRQ preempted running kernel tasks\n");
            uart.write_str("[ OK ] Round-robin context switching passed\n");
            uart.write_str("[ OK ] Process-specific address spaces followed scheduler context switches\n");
            uart.write_str("[ OK ] Per-task scheduler accounting passed\n");
            uart.write_str("[ OK ] Task BLOCKED state entered\n");
            uart.write_str("[ OK ] Blocked task successfully awakened\n");
            uart.write_str("[ OK ] Task resumed after wakeup\n");
            uart.write_str("[ OK ] EXITED task removed from scheduling\n");
            uart.write_str("[ OK ] Runtime task creation allocated a task slot\n");
            uart.write_str("[ OK ] Dynamically created task executed\n");
            uart.write_str("[ OK ] Dynamically created task exited cleanly\n");
            uart.write_str("[ OK ] Exited task slot safely reclaimed and reused\n");
            uart.write_str("[ OK ] Reused task stack reinitialized\n");
            uart.write_str("[ OK ] IPC message queued for blocked task\n");
            uart.write_str("[ OK ] Blocking IPC receive woke successfully\n");
            uart.write_str("[ OK ] IPC message payload validated\n");
            uart.write_str("[ OK ] Mutex contention blocked and resumed waiter\n");
            uart.write_str("[ OK ] Mutex protected shared data\n");
            uart.write_str("[ OK ] Recursive mutex acquisition rejected\n");
            uart.write_str("[ OK ] Semaphore blocked and woke waiting task\n");
            uart.write_str("[ OK ] Semaphore maximum count enforced\n");
            uart.write_str("[ OK ] Wait queue wakeup path passed\n");
            uart.write_str("Allocated task slots: ");
            uart.write_dec(scheduler::task_count());
            uart.write_str(" / ");
            uart.write_dec(scheduler::MAX_TASKS);
            uart.write_str("\nTask 0 scheduled quanta: ");
            uart.write_dec(TASK0_QUANTA_AT_EXIT.load(core::sync::atomic::Ordering::Acquire) as usize);
            uart.write_str("\nTask 1 scheduled quanta: ");
            uart.write_dec(task1_ticks as usize);
            uart.write_str("\nTask 2 scheduled quanta: ");
            uart.write_dec(task2_ticks as usize);
            uart.write_str("\n");
            uart.write_str("Task A iterations: ");
            uart.write_dec(a as usize);
            uart.write_str("\nTask B iterations: ");
            uart.write_dec(b as usize);
            uart.write_str("\nTimer ticks received: ");
            uart.write_dec(ticks as usize);
            uart.write_str("\nScheduler context switches: ");
            uart.write_dec(scheduler::switch_count() as usize);
            uart.write_str("[ OK ] Desktop keyboard and mouse event loop started\n");
            uart.write_str("\n\nPARAGONOS KERNEL INITIALIZED\nSystem is running.\n");
            desktop_input_loop();
        }
        core::hint::spin_loop();
    }
}

#[no_mangle]
static IRQ_DEBUG_COUNT: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);

/// Poll VirtIO input after boot diagnostics complete. The scheduler test tasks
/// have exited by this point, so this single-core desktop loop owns the UI state.
fn desktop_input_loop() -> ! {
    use graphics::desktop::{Desktop, PointerEvent};
    use drivers::virtio_input::InputEvent;

    let mut desktop = Desktop::new();
    desktop.load_preferences();
    let mut cursor_x = 320usize;
    let mut cursor_y = 240usize;
    let mut left_button_down = false;
    let mut events = [InputEvent::PointerButton { pressed: false }; 16];
    let mut last_animation_tick = timer::ticks();
    let _ = drivers::ramfb::present_desktop(&desktop, cursor_x, cursor_y);

    loop {
        let count = drivers::virtio_input::poll(&mut events);
        let mut changed = false;
        for event in events.iter().take(count) {
            match *event {
                InputEvent::Key { code, pressed } => {
                    let handled = desktop.handle_key(code, pressed);
                    if handled { changed = true; }
                    if pressed && !handled {
                        match code {
                            103 => { cursor_y = cursor_y.saturating_sub(8); changed = true; }
                            108 => { cursor_y = (cursor_y + 8).min(479); changed = true; }
                            105 => { cursor_x = cursor_x.saturating_sub(8); changed = true; }
                            106 => { cursor_x = (cursor_x + 8).min(639); changed = true; }
                            28 => {
                                changed |= desktop.handle_pointer(
                                    PointerEvent::press(cursor_x, cursor_y), 640, 480,
                                );
                            }
                            _ => {}
                        }
                    }
                }
                InputEvent::PointerMove { dx, dy } => {
                    cursor_x = (cursor_x as i32 + dx).clamp(0, 639) as usize;
                    cursor_y = (cursor_y as i32 + dy).clamp(0, 479) as usize;
                    changed |= desktop.pointer_move(cursor_x, cursor_y, 640, 480, left_button_down);
                    changed |= desktop.pointer_hover(cursor_x, cursor_y, 640, 480);
                    changed = true;
                }
                InputEvent::PointerScroll { delta } => {
                    changed |= desktop.pointer_scroll(delta);
                }
                InputEvent::PointerButton { pressed: true } => {
                    left_button_down = true;
                    changed |= desktop.handle_pointer(
                        PointerEvent::press(cursor_x, cursor_y), 640, 480,
                    );
                }
                InputEvent::PointerButton { pressed: false } => {
                    left_button_down = false;
                    desktop.pointer_release();
                }
            }
        }
        let now = timer::ticks();
        let elapsed_ticks = now.wrapping_sub(last_animation_tick).min(5) as u32;
        last_animation_tick = now;
        if desktop.advance_animations(elapsed_ticks.saturating_mul(10)) {
            changed = true;
        }
        if changed {
            let _ = drivers::ramfb::present_desktop(&desktop, cursor_x, cursor_y);
        }
        core::hint::spin_loop();
    }
}

#[no_mangle]
pub extern "C" fn irq_handler(
    context: *mut scheduler::InterruptContext,
) -> *mut scheduler::InterruptContext {
    if timer::handle_irq() {
        let irq_no = IRQ_DEBUG_COUNT.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
        if irq_no < 8 {
            Uart.write_str("[SYNCDBG] Timer IRQ observed\n");
        }
        let next_context = scheduler::on_timer_tick(context);
        if irq_no < 8 {
            Uart.write_str("[CTXDBG] irq_handler returned context=");
            Uart.write_hex(next_context as usize as u64);
            Uart.write_str("\n");
        }
        next_context
    } else {
        context
    }
}

#[no_mangle]
pub extern "C" fn exception_handler(vector: u64) -> ! {
    let uart = Uart;
    let esr: u64;
    let elr: u64;
    let far: u64;
    let cpacr: u64;
    unsafe {
        core::arch::asm!("mrs {0}, ESR_EL1", out(reg) esr, options(nomem, nostack, preserves_flags));
        core::arch::asm!("mrs {0}, ELR_EL1", out(reg) elr, options(nomem, nostack, preserves_flags));
        core::arch::asm!("mrs {0}, FAR_EL1", out(reg) far, options(nomem, nostack, preserves_flags));
        core::arch::asm!("mrs {0}, CPACR_EL1", out(reg) cpacr, options(nomem, nostack, preserves_flags));
    }
    let instruction = unsafe { read_volatile(elr as *const u32) } as u64;
    uart.write_str("\n[ EXCEPTION ] AArch64 vector index: ");
    uart.write_hex(vector);
    uart.write_str("\nESR_EL1: ");
    uart.write_hex(esr);
    uart.write_str("\nELR_EL1: ");
    uart.write_hex(elr);
    uart.write_str("\nFAR_EL1: ");
    uart.write_hex(far);
    uart.write_str("\nCPACR_EL1: ");
    uart.write_hex(cpacr);
    uart.write_str("\nInstruction at ELR: ");
    uart.write_hex(instruction);
    uart.write_str("\nKernel halted.\n");
    halt()
}

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    let uart = Uart;
    uart.write_str("\n[ PANIC ] ParagonOS kernel panic\n");
    halt()
}

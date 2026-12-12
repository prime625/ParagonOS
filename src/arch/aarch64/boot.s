/*
 * AArch64 entry point for QEMU virt direct-kernel boot.
 * This milestone expects EL1 with the MMU disabled, as in the tested setup.
 */

.section .text.boot, "ax"
.global _start
.type _start, %function

_start:
    msr daifset, #0xf

    /* Preserve the FDT handoff when supplied by a bootloader. The CI direct-ELF
       path explicitly loads the generated QEMU virt DTB at RAM_BASE and uses
       that documented location when QEMU starts the ELF with x0 == 0. */
    mov  x19, x0
    cbnz x19, 0f
    movz x19, #0x5ff0, lsl #16  /* 0x5ff00000: reserved top-of-RAM FDT window */
0:

    adrp x0, boot_stack_top
    add  x0, x0, :lo12:boot_stack_top
    mov  sp, x0

    /* Permit EL0/EL1 FP and Advanced SIMD. Task context switching preserves
       Q0-Q31, FPCR and FPSR in each scheduler context frame. */
    mrs  x9, CPACR_EL1
    mov  x10, #3
    lsl  x10, x10, #20
    orr  x9, x9, x10
    msr  CPACR_EL1, x9
    isb

    /* Capture SYNC_MUTEX.owner before touching BSS. These probes live in .data. */
    adrp x9, SYNC_MUTEX
    add  x9, x9, :lo12:SYNC_MUTEX
    ldr  x10, [x9]
    adrp x11, SYNC_MUTEX_BOOT_OWNER_PRE_BSS
    add  x11, x11, :lo12:SYNC_MUTEX_BOOT_OWNER_PRE_BSS
    str  x10, [x11]

    adrp x1, __bss_start
    add  x1, x1, :lo12:__bss_start
    adrp x2, __bss_end
    add  x2, x2, :lo12:__bss_end

1:
    cmp  x1, x2
    b.hs 2f
    str  xzr, [x1], #8
    b    1b

2:
    /* Capture again after BSS initialization, immediately before Rust entry. */
    adrp x9, SYNC_MUTEX
    add  x9, x9, :lo12:SYNC_MUTEX
    ldr  x10, [x9]
    adrp x11, SYNC_MUTEX_BOOT_OWNER_POST_BSS
    add  x11, x11, :lo12:SYNC_MUTEX_BOOT_OWNER_POST_BSS
    str  x10, [x11]

    mov  x0, x19
    bl kernel_main

3:
    wfe
    b    3b

.size _start, . - _start

.section .bss.stack, "aw", %nobits
.align 12
boot_stack:
    .skip 16384
boot_stack_top:

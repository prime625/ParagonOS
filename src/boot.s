/*
 * AArch64 entry point for QEMU virt.
 * This milestone assumes the emulator enters the kernel in a state where
 * normal AArch64 instructions are available. It establishes a private stack
 * and transfers control to Rust.
 */

.section .text.boot, "ax"
.global _start
.type _start, %function

_start:
    msr daifset, #0xf

    /* Set up a 16-byte-aligned stack. */
    adrp x0, boot_stack_top
    add  x0, x0, :lo12:boot_stack_top
    mov  sp, x0

    /* Clear the BSS section before entering Rust. */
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
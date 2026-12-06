/*
 * AArch64 entry point for QEMU virt direct-kernel boot.
 * This milestone expects EL1 with the MMU disabled, as in the tested setup.
 */

.section .text.boot, "ax"
.global _start
.type _start, %function

_start:
    msr daifset, #0xf

    adrp x0, boot_stack_top
    add  x0, x0, :lo12:boot_stack_top
    mov  sp, x0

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

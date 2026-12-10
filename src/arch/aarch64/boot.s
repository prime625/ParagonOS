/*
 * AArch64 entry point for QEMU virt direct-kernel boot.
 * This milestone expects EL1 with the MMU disabled, as in the tested setup.
 */

.section .text.boot, "ax"
.global _start
.type _start, %function

_start:
    msr daifset, #0xf

    /* QEMU virt passes the flattened device tree address in x0. Preserve it
       before using x0 to establish the boot stack. */
    mov  x19, x0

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

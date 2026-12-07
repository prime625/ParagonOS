/*
 * AArch64 EL1 exception vectors.
 * Each vector slot is exactly 128 bytes and the table is 2 KiB aligned.
 * Current-EL SPx IRQ vector saves the complete caller context, calls Rust,
 * restores registers, and returns with eret. Other vectors still halt.
 */

.section .text.vectors, "ax"
.balign 2048
.global exception_vectors
.type exception_vectors, %function

.macro VECTOR number
    mov x0, #\number
    b exception_handler
    .space 120
.endm

.macro IRQ_VECTOR
    b irq_entry
    .space 124
.endm

exception_vectors:
    /* Current EL using SP0: Sync, IRQ, FIQ, SError */
    VECTOR 0
    VECTOR 1
    VECTOR 2
    VECTOR 3

    /* Current EL using SPx: Sync, IRQ, FIQ, SError */
    VECTOR 4
    IRQ_VECTOR
    VECTOR 6
    VECTOR 7

    /* Lower EL using AArch64: Sync, IRQ, FIQ, SError */
    VECTOR 8
    VECTOR 9
    VECTOR 10
    VECTOR 11

    /* Lower EL using AArch32: Sync, IRQ, FIQ, SError */
    VECTOR 12
    VECTOR 13
    VECTOR 14
    VECTOR 15

.size exception_vectors, . - exception_vectors

/* 256-byte stack frame keeps SP 16-byte aligned at the Rust call boundary. */
.global irq_entry
.type irq_entry, %function
irq_entry:
    sub sp, sp, #256
    stp x0,  x1,  [sp, #0]
    stp x2,  x3,  [sp, #16]
    stp x4,  x5,  [sp, #32]
    stp x6,  x7,  [sp, #48]
    stp x8,  x9,  [sp, #64]
    stp x10, x11, [sp, #80]
    stp x12, x13, [sp, #96]
    stp x14, x15, [sp, #112]
    stp x16, x17, [sp, #128]
    stp x18, x19, [sp, #144]
    stp x20, x21, [sp, #160]
    stp x22, x23, [sp, #176]
    stp x24, x25, [sp, #192]
    stp x26, x27, [sp, #208]
    stp x28, x29, [sp, #224]
    str x30, [sp, #240]

    bl irq_handler

    ldp x0,  x1,  [sp, #0]
    ldp x2,  x3,  [sp, #16]
    ldp x4,  x5,  [sp, #32]
    ldp x6,  x7,  [sp, #48]
    ldp x8,  x9,  [sp, #64]
    ldp x10, x11, [sp, #80]
    ldp x12, x13, [sp, #96]
    ldp x14, x15, [sp, #112]
    ldp x16, x17, [sp, #128]
    ldp x18, x19, [sp, #144]
    ldp x20, x21, [sp, #160]
    ldp x22, x23, [sp, #176]
    ldp x24, x25, [sp, #192]
    ldp x26, x27, [sp, #208]
    ldp x28, x29, [sp, #224]
    ldr x30, [sp, #240]
    add sp, sp, #256
    eret
.size irq_entry, . - irq_entry

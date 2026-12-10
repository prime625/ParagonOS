.arch armv8-a+simd

/*
 * AArch64 EL1 exception vectors.
 * Every vector slot is exactly 128 bytes and the table is 2 KiB aligned.
 * IRQ and lower-EL synchronous entries save the complete integer and
 * FP/ASIMD register context before calling Rust. Each scheduled task owns
 * Q0-Q31, FPCR and FPSR in its saved context frame.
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

.macro SYNC_VECTOR
    b sync_entry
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
    SYNC_VECTOR
    IRQ_VECTOR
    VECTOR 10
    VECTOR 11

    /* Lower EL using AArch32: Sync, IRQ, FIQ, SError */
    VECTOR 12
    VECTOR 13
    VECTOR 14
    VECTOR 15

.size exception_vectors, . - exception_vectors

/* Context layout: x0..x30 at 0..240, ELR 248, SPSR 256, SP_EL0 264,
 * padding 272..280, Q0-Q31 at 288..784, FPCR 800, FPSR 808; total 816. */
/* Save/restore the complete SIMD register bank and FP control state. */
.macro SAVE_FP_SIMD
    stp q0,  q1,  [sp, #288]
    stp q2,  q3,  [sp, #320]
    stp q4,  q5,  [sp, #352]
    stp q6,  q7,  [sp, #384]
    stp q8,  q9,  [sp, #416]
    stp q10, q11, [sp, #448]
    stp q12, q13, [sp, #480]
    stp q14, q15, [sp, #512]
    stp q16, q17, [sp, #544]
    stp q18, q19, [sp, #576]
    stp q20, q21, [sp, #608]
    stp q22, q23, [sp, #640]
    stp q24, q25, [sp, #672]
    stp q26, q27, [sp, #704]
    stp q28, q29, [sp, #736]
    stp q30, q31, [sp, #768]
    mrs x9, FPCR
    str x9, [sp, #800]
    mrs x9, FPSR
    str x9, [sp, #808]
.endm

.macro RESTORE_FP_SIMD
    ldr x9, [sp, #800]
    msr FPCR, x9
    ldr x9, [sp, #808]
    msr FPSR, x9
    ldp q0,  q1,  [sp, #288]
    ldp q2,  q3,  [sp, #320]
    ldp q4,  q5,  [sp, #352]
    ldp q6,  q7,  [sp, #384]
    ldp q8,  q9,  [sp, #416]
    ldp q10, q11, [sp, #448]
    ldp q12, q13, [sp, #480]
    ldp q14, q15, [sp, #512]
    ldp q16, q17, [sp, #544]
    ldp q18, q19, [sp, #576]
    ldp q20, q21, [sp, #608]
    ldp q22, q23, [sp, #640]
    ldp q24, q25, [sp, #672]
    ldp q26, q27, [sp, #704]
    ldp q28, q29, [sp, #736]
    ldp q30, q31, [sp, #768]
.endm

.global irq_entry
.type irq_entry, %function
irq_entry:
    sub sp, sp, #816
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
    mrs x9, ELR_EL1
    str x9, [sp, #248]
    mrs x9, SPSR_EL1
    str x9, [sp, #256]
    mrs x9, SP_EL0
    str x9, [sp, #264]
    stp xzr, xzr, [sp, #272]
    SAVE_FP_SIMD

    mov x0, sp
    bl irq_handler

    /* Rust returns the next task's context pointer in x0. */
    mov sp, x0
    ldr x9, [sp, #248]
    msr ELR_EL1, x9
    ldr x9, [sp, #256]
    msr SPSR_EL1, x9
    ldr x9, [sp, #264]
    msr SP_EL0, x9
    RESTORE_FP_SIMD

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
    add sp, sp, #816
    eret
.size irq_entry, . - irq_entry

/* Restore a freshly-created task context and begin execution at its ELR. */
.global start_task_context
.type start_task_context, %function
start_task_context:
    mov sp, x0
    ldr x9, [sp, #248]
    msr ELR_EL1, x9
    ldr x9, [sp, #256]
    msr SPSR_EL1, x9
    ldr x9, [sp, #264]
    msr SP_EL0, x9
    RESTORE_FP_SIMD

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
    add sp, sp, #816
    /* eret restores the task's SPSR_EL1, which enables IRQ for EL1h. */
    eret
.size start_task_context, . - start_task_context


/* Lower-EL synchronous exception entry for AArch64 SVC calls. */
.global sync_entry
.type sync_entry, %function
sync_entry:
    sub sp, sp, #816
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
    mrs x9, ELR_EL1
    str x9, [sp, #248]
    mrs x9, SPSR_EL1
    str x9, [sp, #256]
    mrs x9, SP_EL0
    str x9, [sp, #264]
    stp xzr, xzr, [sp, #272]
    SAVE_FP_SIMD
    mov x0, sp
    bl sync_handler
    mov sp, x0
    ldr x9, [sp, #248]
    msr ELR_EL1, x9
    ldr x9, [sp, #256]
    msr SPSR_EL1, x9
    ldr x9, [sp, #264]
    msr SP_EL0, x9
    RESTORE_FP_SIMD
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
    add sp, sp, #816
    eret
.size sync_entry, . - sync_entry

/* x0 = EL0 entry, x1 = EL0 stack top. Save the EL1 continuation. */
.global enter_user_mode
.type enter_user_mode, %function
enter_user_mode:
    mov x9, sp
    adrp x10, USER_RETURN_SP
    add x10, x10, :lo12:USER_RETURN_SP
    str x9, [x10]
    adrp x10, USER_RETURN_LR
    add x10, x10, :lo12:USER_RETURN_LR
    str x30, [x10]
    msr SP_EL0, x1
    msr ELR_EL1, x0
    mov x9, #0x3C0
    msr SPSR_EL1, x9
    isb
    eret
.size enter_user_mode, . - enter_user_mode

/* SYS_EXIT returns here at EL1h and resumes the saved Rust caller. */
.global user_return_trampoline
.type user_return_trampoline, %function
user_return_trampoline:
    adrp x9, USER_RETURN_SP
    add x9, x9, :lo12:USER_RETURN_SP
    ldr x10, [x9]
    adrp x9, USER_RETURN_LR
    add x9, x9, :lo12:USER_RETURN_LR
    ldr x11, [x9]
    mov sp, x10
    br x11
.size user_return_trampoline, . - user_return_trampoline

/* EL0 test: SYS_PING (0), verify "PARA", then SYS_EXIT (1). */
.global user_test_entry
.type user_test_entry, %function
user_test_entry:
    mov x8, #0
    svc #0
    movz x9, #0x5241
    movk x9, #0x5041, lsl #16
    cmp x0, x9
    b.ne 1f
    mov x0, #1
    mov x8, #1
    svc #0
    b .
1:
    mov x0, #0
    mov x8, #1
    svc #0
    b .
.size user_test_entry, . - user_test_entry

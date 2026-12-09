# ParagonOS userland

The first 0.3.0 userland executable is `paragon-init`, built from
`user/src/init.rs` as a standalone AArch64 ELF. The existing
`user_program` binary remains the kernel regression workload. Both images are
compiled independently and staged into the kernel image by `build.rs`.

Current init behavior: call `SYS_GETPID`, validate that a process identity is
available, then terminate with `SYS_EXIT`. It is a real EL0 process scheduled
independently from the kernel tasks. It is not yet a service manager or shell.

# ParagonOS 0.7.2 — Userland program launching

## Scope

- Adds a separately compiled `paragon-hello` AArch64 EL0 executable.
- Embeds that executable as a launchable image in the kernel build.
- Adds the `run hello` shell command.
- Launches the application as a separate child process with its own address space and stack.
- Waits for child termination, reaps the process, and reports its exit status.
- Adds a QEMU smoke-test assertion for the application output and successful exit.

## Current boundary

This milestone provides a first end-to-end application launch path using a built-in executable registry. It does not yet load arbitrary ELF files from the persistent filesystem; the current filesystem has a small bounded file payload and the kernel only embeds registered images. General path-based executable loading, arguments, and environment blocks remain future work.

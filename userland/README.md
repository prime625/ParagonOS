# ParagonOS userland

The independently compiled AArch64 EL0 executables are in `user/src/`:

- `init.rs`: launches the built-in service image, waits for it, and exits with
  success/failure status.
- `service.rs`: validates its process identity and parent relationship, then
  exits.
- `main.rs`: retained scheduler/process regression workload.

The current image catalog is embedded into the kernel at build time. There is
not yet a filesystem-backed executable store, persistent service manager,
console input API, or interactive shell.


## 0.3.2 shell

`paragon-shell` is a separately linked `no_std` AArch64 ELF that executes in
EL0. It uses syscall numbers 8 and 9 for bounded console write/read operations;
input is polled non-blockingly from the PL011 receive FIFO so timer preemption
remains enabled. The current command set is `help`, `about`, `pid`, `clear`,
`services`, and `exit`.

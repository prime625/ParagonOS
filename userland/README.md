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

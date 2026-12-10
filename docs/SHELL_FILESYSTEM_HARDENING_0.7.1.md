# ParagonOS 0.7.1 — Shell and filesystem hardening

## Shell changes

- Rejects overlong input lines instead of executing a silently truncated command.
- Validates required command arguments and reports usage errors.
- Reports negative syscall results as errors instead of treating them as large unsigned lengths.
- Writes file contents as bytes; `cat` no longer assumes arbitrary file data is valid UTF-8.
- Adds explicit shell regression checks for duplicate names, invalid path characters, and overlong commands.
- Updates the `about` output to identify version 0.7.1.

## Filesystem changes

- Refuses operations before the persistent VFS has mounted successfully.
- Rejects `.` and `..` as names.
- Validates directory metadata and rejects duplicate names while mounting.
- Refuses to format a nonblank disk with an unknown signature or unsupported ParagonFS version. This prevents an incompatible or damaged volume from being silently overwritten.
- Preserves the existing 0.7.0 on-disk format; no migration is required.

## Syscall boundary changes

- Rejects oversized filesystem buffers instead of silently truncating requests to 512 bytes.
- Returns `-EINVAL` for invalid lengths and `-EFAULT` for invalid user pointers.
- Supports a zero-byte write as a file truncate operation after validating the filename.

## Remaining limitations

The filesystem remains a bounded, flat-root filesystem. It is not journaled or crash-consistent, has no nested directories, permissions, file descriptors, or general-purpose allocation. Directory removal remains unsupported. These are intentionally deferred to later milestones.

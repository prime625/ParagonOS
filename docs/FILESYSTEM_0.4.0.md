# ParagonOS 0.4.0 filesystem ABI

The first RAM filesystem is intentionally bounded and root-only.

| x8 | Call | Arguments | Result |
|---:|---|---|---|
| 10 | `SYS_FS_MKDIR` | x0=name pointer, x1=name length | 0 or negative errno |
| 11 | `SYS_FS_CREATE` | x0=name pointer, x1=name length | 0 or negative errno |
| 12 | `SYS_FS_WRITE` | x0=name, x1=name length, x2=data, x3=data length | bytes written or negative errno |
| 13 | `SYS_FS_READ` | x0=name, x1=name length, x2=output, x3=capacity | bytes read or negative errno |
| 14 | `SYS_FS_LIST` | x0=output, x1=capacity | bytes written or negative errno |
| 15 | `SYS_FS_REMOVE` | x0=name pointer, x1=name length | 0 or negative errno |

Names are 1–31 ASCII letters, digits, dots, underscores, or hyphens.
Each file stores at most 512 bytes. The filesystem supports at most 31
non-root entries. Directories are represented, but this initial version
does not yet support nested paths or directory removal. The implementation
is RAM-only and resets on reboot.

All user buffers are range-checked against the calling process address space
before kernel copies are performed. This check is a boundary validation
step, not a complete capability or filesystem-permission model.

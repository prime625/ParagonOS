# ParagonOS 0.7.0 — Persistent VFS

## What changed

The VFS now mounts a bounded on-disk filesystem through the registered block
device (`virtio-blk0`) instead of keeping all file contents only in RAM.

- The filesystem uses a fixed disk region beginning at sector 128.
- Sector 128 contains the `PARAFS01` format signature and version.
- The volume stores up to 31 root entries (the root directory is implicit).
- Names are limited to 31 bytes; files are limited to 512 bytes.
- Each entry has one metadata sector and one data sector.
- File create, write and remove operations update the disk before reporting
  success; reads and directory listings use the mounted in-memory index.
- A blank disk is formatted automatically on first mount.
- The CI boot test writes `reboot.txt`, reboots QEMU with the same image, and
  verifies that the file contents are available after remount.

## Current limitations

This is an intentionally small first persistent filesystem, not a production
filesystem. It has no nested directories, long filenames, larger files,
allocation bitmap, free-space allocator, journaling, crash-consistent atomic
updates, caching policy, file descriptors, permissions, timestamps, or
multi-device mount table. It currently uses a fixed region and fixed entry
layout. Do not treat it as safe against power loss during metadata updates.

The separate raw block-device sector test remains in place. Its marker uses
sector 7; the filesystem starts at sector 128 to avoid overlap.

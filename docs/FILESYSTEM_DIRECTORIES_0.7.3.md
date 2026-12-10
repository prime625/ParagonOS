# ParagonOS 0.7.3 — Filesystem directories and navigation

This milestone extends the persistent flat-root filesystem into a bounded
hierarchical filesystem.

## Features

- Each filesystem node stores a parent-directory index.
- Nested directories and files can be addressed by paths such as
  `/documents/projects/hello.txt`.
- Relative paths are resolved by the EL0 shell against its current directory.
- `cd <path>` changes the shell's current directory; `pwd` prints it.
- `ls [path]` lists the current directory or a selected directory. Directory
  entries are displayed with a trailing `/`.
- `mkdir`, `touch`, `write`, `cat`, and `rm` accept relative or absolute paths.
- Directories can only be removed when empty; the root directory cannot be
  removed.
- The shell normalizes `.` and `..` before making filesystem syscalls.
- The kernel validates path components and parent-directory types.
- CI creates and navigates a nested tree, reads a nested file, and verifies a
  nested persistent file after a second QEMU boot.

## On-disk compatibility

ParagonFS metadata version 2 stores the parent node index in metadata bytes
36–37. Existing version-1 volumes are loaded with every existing entry assigned
to the root directory, then migrated by writing version-2 node metadata and
updating the volume header last. Unsupported format versions remain rejected;
blank disks are formatted as version 2.

## Limits

The filesystem still has 32 total nodes including the root, names are limited
to 31 bytes per component, shell paths to 127 bytes and 16 components, and
file contents to 512 bytes.
There is no journaling, crash-consistent transaction protocol, permissions,
symlinks, mount table, or concurrent multi-core filesystem support. Directory
metadata migration is ordered to reduce risk but is not power-failure atomic.

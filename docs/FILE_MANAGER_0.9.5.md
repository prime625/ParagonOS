# ParagonOS 0.9.5 — Filesystem-backed File Manager

The desktop Files application now uses the mounted persistent ParagonFS volume.

## Features

- Lists real directory entries, including directory markers.
- Navigates into folders and back to parent directories.
- Supports mouse selection and keyboard Up/Down/Enter/Backspace navigation.
- Reads selected files into a bounded preview buffer.
- Displays the current path and basic empty/error/preview status.
- Uses fixed-capacity storage and does not allocate from the kernel heap.

## Current limits

The filesystem currently has fixed node, name, and file-data capacities. The
file manager previews text only and does not yet provide create, rename, copy,
move, or delete controls. Those operations can be added in a later milestone
with explicit confirmation UI.

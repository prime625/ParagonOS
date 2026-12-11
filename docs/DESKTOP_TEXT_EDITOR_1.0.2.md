# ParagonOS 1.0.2 — Advanced Desktop Text Editor

ParagonOS 1.0.2 upgrades the bounded desktop text editor from append-only input to cursor-based editing.

## Keyboard controls

- **Arrow keys:** move the insertion point.
- **Home / End:** move to the beginning or end of the current line.
- **Up / Down:** move between lines using the current column, clamped to the target line length.
- **Backspace:** delete the byte before the cursor.
- **Delete:** delete the byte at the cursor.
- **Enter:** insert a newline.
- **Ctrl+S:** save the complete buffer to persistent ParagonFS storage.
- **Escape:** close only when there are no unsaved changes.

The editor automatically scrolls vertically and horizontally to keep the cursor visible. Text is still ASCII-only and the file limit remains 512 bytes. Mouse selection, clipboard, Unicode, rich text, and larger files are not included.

## Verification

The file-manager model self-test now exercises insertion in the middle of a buffer, cursor movement, forward deletion, Home/End, and vertical navigation. The existing filesystem integration test continues to verify opening, editing, saving, previewing, and deleting a temporary file.

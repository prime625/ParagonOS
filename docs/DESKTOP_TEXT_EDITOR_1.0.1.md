# ParagonOS 1.0.1 — Desktop Text Editor

ParagonOS 1.0.1 adds a small, allocation-free text editor to the Files application.

## Use

1. Open **Files** from the launcher or press F2.
2. Select a regular file with the arrow keys or mouse.
3. Press **E** to open the editor.
4. Type ASCII text. Enter inserts a newline and Backspace removes the previous byte.
5. Press **Ctrl+S** to write the complete buffer to persistent ParagonFS storage.
6. Press **Escape** to close the editor.

The editor uses a fixed 512-byte buffer, matching the current ParagonFS file data limit. It supports a bounded US keyboard ASCII subset; unsupported keys are ignored. Saving uses the filesystem's existing write operation, which restores the in-memory node if persistence fails. The editor is intentionally not a rich-text editor and does not yet support cursor positioning, selection, clipboard, Unicode, or files larger than 512 bytes.

## Verification

Boot-time integration tests create a temporary file, open it in the editor, append a character through the keyboard mapping, save it, verify the updated contents, and clean up the test files.

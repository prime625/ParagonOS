# ParagonOS 0.9.9 — Desktop Integration

## Integrated shell

The desktop now presents one Control Center for the existing theme, wallpaper, and adaptive identity systems. The application launcher and Control Center are mutually exclusive overlays. The top bar shows the focused application, while dock indicators reflect the active window.

## Persistent appearance preferences

The desktop stores a compact, versioned record at `/system/desktop.cfg`. It contains the theme, wallpaper, and identity mode. The record includes a checksum; malformed, unsupported, or truncated records are ignored and defaults are restored. Preferences are loaded after the persistent filesystem has mounted.

## Task switching

`Alt+Tab` switches focus between the two built-in application windows when both are visible. Hidden or minimized windows are not selected. Existing window focus and adaptive identity context are updated together.

## Shortcuts

- `F3`: cycle theme
- `F4`: open application launcher
- `F5`: cycle wallpaper
- `F6`: cycle identity mode
- `F7`: toggle Control Center
- `Alt+Tab`: switch visible application window
- `Escape`: dismiss the active overlay or close the active application window; clicking outside Control Center also dismisses it

The settings record uses the existing persistent ParagonOS filesystem and fixed-size buffers; no heap allocation is introduced.

# ParagonOS 1.1.5 — Orbit Deck Pointer Selection

This release improves the Orbit Deck's mouse interaction and aligns it with
keyboard navigation.

## Changes

- Hovering the Welcome or Files card updates the active launcher selection.
- Mouse hover and keyboard selection use the same `launcher_selection` state.
- Pointer hit regions match the rendered application-card bounds.
- Clicking a card explicitly selects and launches that application.
- Existing selected-card motion and launcher open/close transitions are kept.

## Validation

The desktop self-test opens the launcher, hovers the Files card, then the
Welcome card, and verifies both the selected index and hover target. The boot
smoke test requires a dedicated success marker.

The implementation remains fixed-capacity and allocation-free. Rust
compilation and QEMU boot validation must be confirmed by GitHub Actions.

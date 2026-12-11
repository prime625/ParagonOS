# ParagonOS 1.1.4 — Butterfly Launcher Motion

ParagonOS 1.1.4 gives the Orbit Deck launcher a visual entrance and exit.

## Butterfly-to-launcher transition

- Opening expands the supplied ParagonOS butterfly mark into the Orbit Deck.
- The rounded deck grows from the center while the butterfly travels from the
  shell brand position into the deck header and scales to its full size.
- Launcher content appears as the expansion progresses; orbit markers and the
  selected application card continue their existing motion.
- Dismissing the launcher reverses the transition, contracting the deck and
  returning the butterfly toward its shell position.
- Selecting an application starts its existing window-opening transition
  underneath the contracting launcher, creating a continuous hand-off.

The transition uses bounded integer arithmetic and the existing desktop frame
clock. It does not allocate memory or introduce a browser/runtime dependency.

## Validation

The desktop self-test checks intermediate opening progress, rendering, closing
progress, completion, and the absence of a lingering launcher animation. The
GitHub Actions smoke test requires the dedicated success marker. Rust/QEMU
validation must be confirmed by the repository CI run.

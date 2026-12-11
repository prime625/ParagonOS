# ParagonOS 0.9.7 — Adaptive Identity Engine

## Overview

The adaptive identity engine is a small, allocation-free visual-context
subsystem. It is independent of the desktop renderer and can be reused by
other ParagonOS front ends, including a future mobile shell.

## Automatic context rules

- Welcome / desktop exploration selects the **Explore** profile.
- The Files application selects the **Focus** profile.
- Fifteen seconds without keyboard or pointer activity selects **Calm**.
- New input resets the idle timer and restores the profile implied by the
  active application context.

The engine animates red, green, and blue accent channels over 900 ms using the
shared tween and easing implementation. Its accent is blended with the
selected 0.9.6 theme accent so theme choice remains visible.

## Manual modes

Press **F6** to cycle through:

1. Adaptive
2. Calm
3. Focus
4. Creative

The desktop rail shows the currently selected automatic profile. The mode
selection and active context currently last only for the running session.

## Scope and limitations

This milestone is deterministic and context-driven. It does not infer emotion,
collect personal data, use biometrics, run an AI model, or persist a user
profile. Persistent preferences, user-defined rules, richer context providers,
and integration with a mobile interface are future work.

## Self-tests

The boot self-test covers automatic context selection, inactivity transition,
manual mode cycling, accent interpolation, and returning from Calm after new
input.

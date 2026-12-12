# ParagonOS 2.3.0 — Notification Environment

## Native notification queue

The notification subsystem is a fixed-capacity, allocation-free component. It retains the four newest notifications and exposes Info, Success, Warning, and Alert kinds. When the queue is full, posting a new item drops the oldest item.

Desktop subsystems post notifications through `Desktop::post_notification(title, message, kind)`. Titles and messages are static strings in this milestone; dynamic text ownership and persistence are intentionally deferred.

## Presentation and interaction

- The top-bar ALERT control opens the Notification Center.
- F9 toggles the center; Escape closes it.
- An unread badge appears while unread items exist. Opening the center marks the queue read.
- New items appear as a timed toast; the existing animation tick advances the toast lifetime.
- Selecting a notification card dismisses that item. Clear All empties the queue.

## Scope boundaries

This milestone provides the native queue and desktop presentation only. It does not claim network push delivery, persistence across reboot, notification sound, background delivery services, or arbitrary dynamically allocated message content.

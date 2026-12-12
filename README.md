# ParagonOS 2.3.0 — Notification Environment

ParagonOS 2.3.0 builds on Spatial Workspace 2.2.0 with a native, allocation-free notification environment. Kernel and desktop subsystems can post fixed-string notifications through `Desktop::post_notification`. Four recent notifications are retained in a fixed-capacity queue; unread items are reflected by a top-bar badge. New notifications appear as timed toast cards, while the Notification Center presents the recent queue, supports individual dismissal, and provides Clear All.

Open the Notification Center with the top-bar ALERT button or F9. Escape closes it. Select a notification card to dismiss it; use Clear All to empty the queue. Notifications are classified as Info, Success, Warning, or Alert.

The implementation uses fixed-size storage and the existing desktop animation tick. It does not yet provide network push delivery, persistence across reboot, sound, or a background notification service.

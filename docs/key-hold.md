# Give a key an optional two-second hold action

A physical keypad key can have a short action and a separate **Hold 2 seconds** action. They are exclusive: a short press runs the short action on release; a two-second hold runs only the secondary action. Keys without a hold binding still run immediately on key-down.

## Configure a key

1. Select a key and, in step 1 (**What it does**), choose **Start timer** from the **Device** actions. Set the duration. It saves itself.
2. Under the large preview, choose **Hold 2 seconds**, then choose **Cancel timer** in step 1. An action without settings is saved as soon as you choose it; one with settings is saved once they are complete.
3. Release before two seconds to start the timer and show the time left on the key. Another short tap while it is running does nothing: it does not restart the countdown. Hold for at least two seconds to cancel it; releasing afterwards does not restart it. Start a new timer only after cancellation or completion.

The hold action is optional and can be any action, not only cancellation. Selecting an action for the same key keeps the current short/hold choice. Choosing an event or opening a step creates and runs nothing. To edit the short action again, choose **Press**. The large preview marks a key with a hold action with a *hold* badge.

**Remove** clears the whole key, whichever event is shown: the short and the hold action together, with their page-return settings and live information. Its button text and picture stay. **Undo** restores all of it. An explicitly chosen **None** secondary action is still a configured hold binding, so the short action keeps running on release rather than on key-down.

## What stays independent

- Hold actions do not replace the short action's artwork, button text or live-information binding. Cancelling a countdown restores the normal key image.
- Short and hold actions can each have their own page-return setting.
- This applies only to the physical keypad keys (eight on the Stream Deck + and the Neo, 36 on the Stream Deck + XL, 15 on the Classic, 32 on the XL, six on the Mini). Touch-strip hold gestures and dial presses keep their existing behavior, and the Neo's touch buttons have no hold action.
- Swapping keys carries their short actions, hold actions and page-return settings together. Export/import retains both bindings without a configuration migration.

## Verification

Display-backed binary tests configure the timer and cancellation through the real editor, persist and reload the actual layer-store directory, then send press/release reports through the production input channel. They await GTK signals with a bounded timeout to verify short-tap countdown, two-second cancellation, artwork restoration and release suppression. Separate editor coverage checks save/reload/remove/undo and primary live-information preservation.

Library `key_hold` tests cover the two-second boundaries, duplicate snapshots, independent keys, captured actions/returns, cancellation, invalid input, swap/reload/unbind metadata and bundle round trips. Hardware behavior still requires a real device check; these tests do not access HID hardware.

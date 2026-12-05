### Overview

There are several gestures in niri.

Also see the [gestures configuration](./Configuration:-Gestures.md) wiki page.

### Mouse

#### Interactive Move

<sup>Since: 0.1.10</sup>

You can move windows by holding <kbd>Mod</kbd> and the left mouse button.

You can customize the look of the window insertion preview in the [`insert-hint` layout config](./Configuration:-Layout.md#insert-hint).

<sup>Since: 25.01</sup> Right click while moving to toggle between floating and tiling layout to put the window into.

#### Interactive Resize

<sup>Since: 0.1.6</sup>

You can resize windows by holding <kbd>Mod</kbd> and the right mouse button.

When a manual width change reaches 95% of the usable screen width, the window snaps to smart full-width if eligible, or to normal maximize otherwise. A mouse or touchscreen resize snaps when you release it; width commands and touchpad pinches snap immediately. This does not affect the size of newly opened windows.

#### Reset Window Height

<sup>Since: 0.1.6</sup>

If you double-click on a top or bottom tiled window resize edge, the window height will reset to automatic.

This works with both window-initiated resizes (when using client-side decorations), and niri-initiated <kbd>Mod</kbd> + right click resizes.

#### Toggle Full Width

<sup>Since: 0.1.6</sup>

If you double-click on a left or right tiled window resize edge, the column will expand to the full workspace width.

This works with both window-initiated resizes (when using client-side decorations), and niri-initiated <kbd>Mod</kbd> + right click resizes.

#### Horizontal View Movement

<sup>Since: 0.1.6</sup>

Move the view horizontally by holding <kbd>Mod</kbd> and the middle mouse button (or the wheel) and dragging the mouse horizontally.

#### Workspace Switch

<sup>Since: 0.1.7</sup>

Switch workspaces by holding <kbd>Mod</kbd> and the middle mouse button (or the wheel) and dragging the mouse vertically.

### Touchpad

#### Hot Edges

With Wedgewood’s patched libinput, hold one finger for about a quarter of a second within 9 mm of a configured touchpad edge, then slide along it. The `volume` action anchors the current output volume to your starting position. Slide up or right toward 100%, or down or left toward 0%; each direction uses the distance remaining to that end of the edge. Lifting stops adjustment; touch the same edge again within 1.2 seconds to resume at the current volume without another hold. The Wedgewood Quickshell island shows a faint highlight on contact, brightens it when the hold completes, and dims it during the grace period. Unbound edges and two-finger gestures keep their usual behavior.

```kdl
input {
    touchpad {
        hot-edges {
            left "volume"
        }
    }
}
```

You can bind `left`, `right`, `top`, or `bottom`. Remove the binding to disable it. Volume adjustment requires WirePlumber’s `wpctl`.

#### Pinch to Resize

Pinch with two fingers and your thumb to change the focused window's width without changing its height. Spread to widen, or pinch inward to narrow. The width snaps at half the usable screen width; keep pinching to move past the snap.

Spread farther to expand the window. If the window is eligible for [`full-width-to-edges`](./Configuration:-Layout.md#full-width-to-edges), it uses the smart full-width layout. Otherwise, it enters niri's normal maximized state. Both can change the window's height. You can reverse direction without lifting your fingers to restore the window and keep narrowing it. No modifier key is needed.

If you lift your thumb while two fingers stay down, resizing pauses. It resumes when the touchpad recognizes another three-finger pinch. Two-finger scrolling and app zoom still work during the pause.

The gesture works with floating and tiled windows, within their normal layout and size constraints. It requires a touchpad that reports three-finger pinches. Two-finger pinch-to-zoom in apps is unchanged. See [`pinch-resize`](./Configuration:-Gestures.md#pinch-resize) to turn it off.

#### Workspace Switch

Switch workspaces with three-finger vertical swipes.

#### Horizontal View Movement

Move the view horizontally with three-finger horizontal swipes.

#### Open and Close the Overview

<sup>Since: 25.05</sup>

Open and close the overview with a four-finger vertical swipe.

### All Pointing Devices

#### Drag-and-Drop Edge View Scroll

<sup>Since: 25.02</sup>

Scroll the tiling view when moving the mouse cursor against a monitor edge during drag-and-drop (DnD).
Also works on a touchscreen.

#### Drag-and-Drop Edge Workspace Switch

<sup>Since: 25.05</sup>

Scroll the workspaces up/down when moving the mouse cursor against a monitor edge during drag-and-drop (DnD) while in the overview.
Also works on a touchscreen.

#### Drag-and-Drop Hold to Activate

<sup>Since: 25.05</sup>

While drag-and-dropping, hold your mouse over a window to activate it.
This will bring a floating window to the top for example.

In the overview, you can also hold the mouse over a workspace to switch to it.

#### Hot Corner to Toggle the Overview

<sup>Since: 25.05</sup>

Put your mouse at the very top-left corner of a monitor to toggle the overview.
Also works during drag-and-dropping something.

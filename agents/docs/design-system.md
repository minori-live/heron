# Heron Design System

Heron is a dense professional audio workstation. Its interface should feel precise, calm, and
signal-led: large surfaces remain neutral, while color is reserved for focus, primary action,
feedback, recording, MIDI, audio, meters, and other data-bearing states.

The application and the product website (`docs/.vitepress/theme/components/home/`) share one
visual language. The website's product windows are drawings of the application, so a change to
either side should keep the two recognizably the same product.

The NSH desktop uses the Rust controls in `crates/native-ui`. The TSX entry in
`crates/native-desktop/ui/App.tsx` composes panes registered by the host.
Use the shared primitives for common interactions. Domain-specific controls
belong with the feature that owns their behavior.

This document governs visual language, shared components, and accessibility.
[Product interaction design](interaction-design.md) governs workflow, control exposure, Logic
behavioral parity, and feedback placement. Passing token and component checks does not justify
hiding a frequently adjusted parameter in a menu.

## Visual thesis

Heron is built for musicians, editors, and audio engineers who may keep the same workspace open
for hours. The interface's single job is to keep musical position, editable scope, and audio state
legible without competing with the material being edited.

The core palette is intentionally small:

- **Graphite** `#1d2029` (dark) / **Paper** `#ffffff` on `#f3f3f4` (light) — panels, strips, and
  the musical workspace; the dark neutrals lean slightly blue so glass panels read as one material;
- **Ink** `#eceae4` (dark) / `#1b1d23` (light) — text and the solid committing action;
- **Wave cyan** `#72c3c7` (light theme `#17777c`) — "on", selection, continuous values, and the
  audio domain;
- **Violet** `#a98ade` / `#c2abff` (light theme `#7353c4`) — focus and wayfinding: eyebrows and
  inline links;
- **Take red** `#ff6f86` — recording and destructive live state;
- **Meter green** `#5cc27c` and **amber** `#f2b45a` — healthy level and thresholds that need
  attention.

The desktop bundles Inter Variable for interface text and Cascadia Mono
Variable for musical measurements. Use the interface family for names,
sentences and controls, with weight and tracking to distinguish headings.
Use the data family for time, dB, BPM, ticks, channels and aligned tables.
Check Chinese glyph coverage and fallback metrics on each platform.

Shape and material follow hierarchy. Dense DAW controls keep a tight radius (`--ui-radius-sm`);
generic controls are soft (`--ui-radius-md`) and standard-density buttons are pills; cards and
panels use `--ui-radius-lg`; dialogs and hero cards use `--ui-radius-xl`. Floating chrome — menus,
popovers, toolbar islands, title bars — is translucent glass (`--ui-color-glass` with
`--ui-backdrop-glass`) with a hairline `--ui-color-glass-edge`. Command groups are recessed
`--ui-color-fill` islands rather than bordered boxes, and a selected segment or list row is a
raised surface with `--ui-shadow-raised`. Elevation is long and soft; it explains layering, never
decorates a flat region.

The signature element is the **signal rail**: a narrow channel-derived edge marks the active clip,
track, route, or editable scope while the surrounding surface remains neutral. It always appears
with a text, shape, or programmatic state, so color is never the only carrier.

## Principles

1. **Signal over decoration.** Color, motion, and elevation explain state or hierarchy.
2. **Dense, not tiny.** Professional density is valuable; illegible text and inaccessible targets
   are not. Generic controls use 32–48 px heights. Specialized DAW controls may use the WCAG
   24×24 px minimum.
3. **Semantic first.** Components consume semantic color, spacing, typography, focus, motion,
   elevation, and layer tokens.
4. **Composition stays in the product.** Views and hosts own stores, routing, and workflows.
   `crates/native-ui` owns shared visual behavior and accessibility.
5. **Accessibility is behavior.** Keyboard operation, focus restoration, live regions, reflow,
   contrast, and reduced motion are tested rather than inferred from appearance.
6. **One interaction, one primitive.** Actions, modes, navigation, selection, and numeric values
   are different behaviors and must not share an improvised button style.
7. **The canvas is exceptional, its chrome is not.** Notes, clips, waveforms, faders, rulers, and
   meters may use domain geometry, but their focus, keyboard, pointer, drag/drop, resize, and visible
   interaction states still belong to the shared controls.

## Component boundary

Pass values, display state and user intent through typed NSH components.
Keep gesture tracking, pointer capture, keyboard operation, cancellation and
focus in shared controls. The product host resolves targets, enforces command
eligibility and applies previews and commits. Keep persistence, native handles
and audio services outside presentation controls.

## Tokens

`crates/native-ui/build.rs` reads `assets/styles/` at build time and generates
both NSH palettes. The core definitions in `tokens.css` cover

- dark and light primitive palettes;
- canvas, surface, text, border, action, feedback, and signal semantics;
- spacing, radius, control size, typography, elevation, focus, motion and layering.

Every `var(--ui-...)` reference must resolve to a declaration in `tokens.css` or
`domain-palette.css`. Local runtime variables
use a feature name without the `--ui-` prefix (for example `--clip-color`); the `--ui-` namespace
is reserved for the shared system.

`domain-palette.css` defines colors for mixer chrome, tracks, clips, waveforms, meters and
plug-in state.
Mixer, control-face, clip, and waveform chrome follow the application theme (graphite in dark,
paper in light, as the website's windows do); lane identities, record hues, and theme-preview
swatches are theme-independent.
Ordinary forms, overlays, loading states, settings, and navigation use semantic tokens.

Raw colors and numeric z-index values are forbidden outside token sources. Ordinary UI shadows
use the elevation or focus tokens. Domain visualizations may compose a local glow from a semantic
or runtime signal color. Preserve text or shape indicators for every state
communicated by color.

Preferences and tutorial persistence belong to the application. See
[application preferences](application-preferences.md).

## Component selection

### Actions

- Use one primary button per decision area. Choose a secondary style for
  normal actions, `ghost` for low-emphasis chrome, and `danger` for destructive commitment.
  Primary is solid ink (`--ui-color-emphasis`), not a hue, so cyan keeps meaning "on"; secondary
  is a translucent fill with a hairline edge. Standard-density buttons are pills; compact buttons
  keep the dense radius.
- An icon button requires a non-empty label. A tooltip supplements the
  accessible name.
- Loading disables the action, exposes its busy state and retains the original label so layout and
  intent do not jump.

### Forms

Associate labels, descriptions, specific validation errors and required state
with their fields. Delay validation until the user can provide a complete
value. Disabled controls remain named.

For bounded musical and technical values, use spinbutton semantics and
Arrow, Page, Home and End keyboard controls. Prevent accidental changes
while the workspace scrolls. Use inline layouts only in narrow inspectors.
Normal settings and dialogs keep stacked fields.

Use a shared rotary control for Pan, Send level and equivalent bounded
continuous parameters. It owns vertical drag, keyboard adjustment, direct numeric editing,
double-click reset, value text, and focus behavior. Product wrappers translate domain values and
emit project preview/commit intent; they must not reimplement the knob geometry or gesture. Pointer
drag is scaled against the parameter's complete range rather than its step count, so fractional dB
steps do not require impractically long travel. Emphasized rings are reserved for compact
controls whose colored progress would otherwise be illegible.

Vertical faders, dB scales and level meters share a channel-strip geometry and
accessibility contract. The fader prevents track clicks from jumping a value, previews continuously,
commits once, supports Escape cancellation and double-click reset, and exposes formatted value text.
The scale and meter accept plain marks and normalized display values; they do not calculate product
telemetry, read settings, or write project state. Mixer hosts own dB conversion, peak hold and return
behavior, clipping reset, and project command orchestration.

Use shared Mixer state buttons for Mute, Solo, Record,
Input Monitoring and equivalent compact states. They own tone, active, disabled, joined and
focus presentation. The product host decides whether a state exists, whether it is available, and
which project command a press emits. Plug-in slots remain product components because their identity,
drag payload, runtime status, and commands depend on plug-in contracts.

### Overlays

- Modal dialogs own placement, focus trapping and restoration, Escape, outside
  dismissal, reflow, and modal behavior.
- Reserve alert dialogs for decisions that interrupt the workflow. Destructive actions name
  the object and consequence.
- Dialog hierarchy is always eyebrow (optional category), short stable action title, contextual
  description, then body content. File names, project names, plug-in names, paths, counts, and
  changing progress phases do not become the dialog title.
- A body section that names the current phase or result uses a real heading at normal reading
  size. Eyebrows label categories or states; they never substitute for the content heading.
- Popovers contain non-modal contextual controls.
- Tooltips contain supplemental text or a shortcut. Keep essential actions
  reachable independently of hover.

### Feedback

Use determinate progress when the size of the work is known. Keep
indeterminate work visibly busy. Announce meaningful status changes politely
and reserve alerts for urgent decisions. Provide a complete loading, empty or
error state at the affected scope.

### Workspace commands and selection

Group editor commands in a named toolbar. Exclusive tools such as Select,
Draw and Erase use a single selection and arrow-key navigation. A peer object
such as the current editable clip exposes its selected state by label and
programmatic state. Use [menu design](menu-design.md) for command groups,
search, collision handling and focus.

## Density and spatial composition

There are two density contexts:

- **Standard** is the default for welcome, settings, dialogs, onboarding, and long-running
  workflows. Controls are 32–48 logical pixels high and use the interface type scale.
- **Compact** is reserved for persistent DAW chrome inside a musical workspace. Controls remain at
  least 24×24 logical pixels, use dense role typography and expose their full accessible name.

Do not make a standard workflow compact merely to fit more content. Do not make clips, mixer
strips, or rulers standard-density when that would reduce visible musical context.

The application shell follows one spatial grammar:

```text
┌ application menu / project identity ─────────────────────────┐
├ global transport and monitoring commands ────────────────────┤
├ track inspector ┆ primary musical canvas ┆ notes or media ───┤
├─────────┴ optional editor or mixer dock ┴─────────────────────┤
└ engine, device, position, and operation status ───────────────┘
```

In Studio, the left panel contains the contextual track inspector, including track properties and the
complete track-specific MIDI input route. Notes and the project Media Browser are mutually
exclusive views of the resizable right panel. Mixer controls and plug-in selection remain in the
Mixer.

Live shares the top bar, status bar and Mixer controls with Studio. Its
left column contains project navigation, the center holds the performance
stage and the right column contains the Mixer. Keep device and MIDI settings
in a separate dialog. Resolve runtime meters in the meter control. Document
capabilities determine which actions are available.

Only the musical canvas, Mixer, and dock may scroll in two dimensions. Toolbars, inspectors, modal
content, and global status never rely on horizontal page scrolling. Resizers are separators with
an accessible name and keyboard equivalent; a pointer gesture cannot be the only way to restore
or close a region.

## Interaction states

Every interactive component defines the applicable states in this order: default, hover, focus,
pressed, selected, disabled, busy, invalid. Focus is never replaced by selected styling. Selected
means the object or mode remains current after activation; pressed means the pointer or key is
currently actuating the control. Busy disables duplicate commitment but preserves the action
label. Invalid names the recovery beside the field.

The NSH controls in `native-ui` share the 120 ms, 200 ms and 350 ms motion
tokens. Apply a transition to the resting control so leaving hover and
interrupting a press animate back from the current state. Keyboard focus
reveals the same insert actions as pointer hover. Reduced motion keeps the
state changes immediate and stops the welcome waveform and activity loops.
Tooltips have their own surface and never intercept pointer input.

## Product patterns

### Loading and long-running operations

Keep the operation title stable, describe the current phase, show determinate progress when
known, and expose cancellation only when the operation is actually cancellable. A completed or
failed operation may be dismissed; a non-cancellable running operation may not.

### Empty and error states

An empty state explains what is absent and offers the most likely next action. An error explains
what failed, whether data is safe, and a recovery action. Avoid error codes as the primary copy.

### Destructive confirmation

The title names the action (“Delete channel?”). The description names the object and states the
irreversible consequence. The destructive button repeats the verb; the safe action is plainly
“Cancel”.

### Two-dimensional workspaces

Arrangement and mixer canvases may scroll locally in two dimensions. Their heading, description,
toolbars, context controls, and overlays still reflow at 320 CSS px and remain operable at 200%
text zoom. Scrolling the canvas must not hide the only way to leave or configure it.

## Content

Use sentence case. Prefer a concrete verb (“Import four tracks”) to a generic label (“OK”).
Status copy states the object and outcome. Short labels may use DAW-standard terms such as dB,
BPM, MIDI, ASIO, and VST3; unfamiliar technical details belong in supporting text.

## Accessibility

WCAG 2.2 AA is the release floor:

- visible focus for every operable element;
- programmatic name, role, value, and state;
- at least 24×24 CSS px targets for dense specialized controls;
- text and UI contrast that meets AA in dark and light themes;
- full keyboard operation without a pointer-only gesture;
- focus trap and restoration for modal overlays;
- 320 CSS px reflow for non-canvas content and 200% text zoom;
- reduced-motion support;
- no information conveyed by color alone.
- exclusive mode groups support arrow-key roving focus;
- numeric fields expose min, max, current value, and keyboard stepping.

## Contribution checklist

- Check applicable states in dark and light themes, including narrow layouts,
  long translations and unavailable actions.
- Verify the keyboard path, active target, focus restoration and accessible
  names with the actual controls.
- Keep shared color references resolvable and maintain equivalent non-color
  cues for recording, signal level and errors.
- Use `mise run check:native-ui` for the typed view and an NSH interaction
  test for Heron-owned behavior. Review platform-specific drawing and focus
  on the target system. See [testing policy](testing.md).

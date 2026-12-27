# Desktop localization

The NSH desktop uses English (`en-US`) and
Simplified Chinese (`zh-cmn-Hans-CN`) catalogs in `assets/locales/`. Both catalogs must
contain the same keys and interpolation parameters, including messages selected
by command ID or runtime state.

The native host embeds both catalogs at compile time. Its additional Chinese
messages live in `crates/native-desktop/locales/`. `HeronSession` resolves TSX
labels through the same Rust `message` function used by native controls.

## Rendering messages

- Use `message` for static English copy and `formatted` for complete phrases
  with named values. Avoid building sentences from translated fragments.
  Register TSX labels with `HeronSession` and refresh them on locale changes.
- Include accessible names, tooltips, empty states, validation messages, and
  failure fallbacks in the catalog. Shared UI primitives receive translated
  labels from their desktop callers.
- Keep device names, project and user-defined profile names, plug-in metadata,
  aliases, parameter keys and protocol identifiers intact. Rust `Label::Name` carries user data.
- Generated track, channel, and recording names use the language at creation time.
  Once saved they are user data and are not renamed when the language changes.
- Cached plug-in compatibility reports retain their diagnostics. The host maps
  known Heron fallback reasons to translations and preserves unknown vendor details.
- Key signature display names translate the complete major/minor phrase while
  retaining pitch spelling and stable selection values.
- Shared curve editors receive localized instructions, hints, and value text as
  well as axis labels. Loading buttons and dialogs must override English default
  spinner and close-button labels.
- Localize visible titles and accessible names in auxiliary windows.
- Compiled effect graphs translate known native labels, node kinds, plug-in states,
  and signal widths while retaining channel and port identifiers.
- Benchmark views translate known scenario IDs and retain supplied descriptions
  for unknown scenarios. The native report and protocol remain unchanged.

## Startup progress language

[Application preferences](application-preferences.md) owns the persisted
`language` setting. On launch `i18n::restore` reads it from NSH storage and
defaults to English. Translate the persisted Chinese identifier to `zh-Hans-CN`
for the NSH locale. Keep the public catalog identifiers unchanged.

## Validation

Check key and placeholder parity across shared catalogs. Exercise both locales
with isolated preferences, including the start page, confirmation prompts,
computed labels, menus and keyboard-accessible names. Check that user text
matching a translated source phrase keeps its original spelling. Preserve
standard units, protocol identifiers, product names and trademark notices.

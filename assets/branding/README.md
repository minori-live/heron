# Heron brand assets

`heron-logo.png` is the canonical, unmodified source artwork. Generated app,
website, and UI assets keep the artwork intact and only apply resizing, safe
area, and rounded-corner masks appropriate to their destination.

| Destination        | Asset                            | Treatment                              |
| ------------------ | -------------------------------- | -------------------------------------- |
| macOS bundle       | `assets/branding/icon.icns`      | 9.8% safe area, 22.5% corner radius    |
| Windows bundle     | `assets/branding/icon.ico`       | 3.1% safe area, 18.3% corner radius    |
| Linux bundle       | `assets/branding/icons/*.png`    | Full-size artwork, 17.6% corner radius |
| NSH desktop        | `assets/branding/heron-mark.png` | Full-size artwork, 20% corner radius   |
| Documentation site | `docs/content/public/logo.png`   | Matches the shared UI mark             |

The original artwork is RGB. Derived PNG assets use alpha only outside their
rounded masks. Colors and internal logo geometry stay unchanged.

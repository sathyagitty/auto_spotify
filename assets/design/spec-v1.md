# UI redesign spec v1 (from user mockup, 2026-12-04)

Replicate this as closely as possible ("pixel by pixel"). The mockup has 5 screens, each a ~400×860 window.
The labels above the frames in the mockup ("Home", "PLAY", download/reload icons) are design-tool chrome, NOT part of the app.

## Global look
- Window bg: near-black green (#0b1310 → #0e1813) with a soft green radial glow from bottom-right (~#2f5e40, low opacity). Frame corners ~24px.
- Font: system UI (SF Pro / -apple-system). Big page titles are LARGE and LIGHT weight (300–400): "Focus" ~46px, "Paired apps"/"Desktops" ~34px, "Settings" ~32px.
- Text: primary #eef3ef; muted #9aa69f; small labels 12px muted.
- Accent green #5fd07f (logo, checkboxes, dots, progress, "Refresh list" link). Power/amber accent #e8b04f.
- Cards: bg rgba(255,255,255,0.04), border 1px rgba(255,255,255,0.08), radius 16px, padding 16px. Inner inputs: bg rgba(0,0,0,0.25), border rgba(255,255,255,0.10), radius 10–12px, height 44px.
- Checkboxes (not iOS switches!): 20px square radius 4; checked = solid green with dark check; unchecked = 1.5px white-ish outline.
- Pill buttons: radius 999, glass bg, 1px border, 14px semibold. Primary CTA ("Save pair"): full width, height 52, light fill #e6f2ea, dark text.
- Chips: pill, 12px semibold, padding 3px 10px. Green chip = green text on rgba(95,208,127,0.15). Amber chip = amber text on rgba(232,176,79,0.12) with amber-ish border.

## Shared header + tabs (Home, Pairs, Windows; NOT on Settings / sheet)
- Header card (height ~58, radius 16): left green circle-pulse logo (existing svg, green), "Auto Spotify" 19px semibold; right gear outline icon → Settings.
- Tabs: segmented pill container (height ~50, radius 999, border, faint bg) with 3 equal segments Home | Pairs | Windows. Active = filled near-black (#0c110f) pill, white bold 14px; inactive = muted 14px.

## Home
- Orb ~210px centered: dark radial disc with 3 thin concentric rings and a solid green center dot (~44px) with glow. (Existing orb.js canvas can be restyled to this.)
- Level title "Focus" (46px light) + small chip "via pace" next to it (says who decides: "via pace" / "via app pair" / "via desktop").
- "Now playing" card: left 40px rounded-square icon tile with green music note; text: "Now playing" (12 muted) over playlist name (14 bold).
- Two tiles side by side:
  - "Pace score" label, big value "24" (30px), "Power at 30" (12 muted) = threshold of the next level.
  - "Hold to switch" label, big value "62 s" (seconds left before the level change takes effect), green progress bar (5px, full radius) on dark track showing hold progress. When nothing pending: show "—" and empty bar.
- Footer pinned to bottom: green dot + "Spotify connected" (14 semibold) over "Client ID 3f9a...c21e" (12 muted, first4...last4); right "Pause" pill button. Not logged in: grey dot + "Spotify not connected" + "Log in" button instead (flow: not connected → connect Spotify → Home).

## Pairs
- Title row: "Paired apps" (34px light) + under it "Open apps pick the music. Overrides pace." (13 muted); right: checkbox + "On".
- One card per pair: name (16 semibold, e.g. "Coding"); right side: "Active" green chip (only on the active pair) + target dropdown chip ("Power ⌄" amber style, "Focus ⌄" green style, playlist name neutral style) — changing it updates the pair's target.
- App tiles inside the card: 52px rounded squares (radius 12, bg rgba(255,255,255,0.08)) with 2-letter abbreviation ("Co", "Te", "Ob", bold 15) and app name under it (12px).
- Remove pair: keep possible (e.g. small × on card hover or in the dropdown), unobtrusive.
- "+ Add pair" full-width pill button (height 52), opens the sheet.
- Footer hint centered at bottom: "The most specific pair wins · 10 s debounce" (12 muted).

## Add pair (bottom sheet)
- Sheet slides over the page, starting ~60px from top, radius 24 top corners, grabber bar (36×4) centered on top. Page behind dims.
- "Add pair" title (26px) + circular close × button (40px glass).
- "Pair name" label + input placeholder "e.g. Coding".
- Search input "Search running apps" with magnifier icon on the right (filters list).
- Row: "Running now" (12 muted) left, "Refresh list" (12 semibold green link) right.
- List of running apps: each row = checkbox + app name (15px), thin dividers between rows. Scrolls if long.
- "Play" label + segmented control Focus | Power | Playlist (active = dark pill). "Playlist" reveals a playlist select.
- "Save pair" primary CTA pinned at bottom. Disabled until a name and ≥1 app are given.
- Flow: Search apps → Select apps → Name pair, pick playlist → Pair saved to list.

## Windows (Desktops)
- Title row: "Desktops" (34px light) + "Each workspace can set the music." (13 muted); right checkbox + "On". On macOS also show the "Experimental" chip (small) next to the title.
- Horizontal scroll-snap row of desktop cards, each ~85% width so the next card peeks at the right edge.
- Desktop card (radius 16): header = monitor icon + "Desktop 1" (15 semibold) + "You are here" green chip on the current one (current card has a green-tinted border). Thumbnail: rounded 12 area (~170px tall) with subtle diagonal hatch stripes; centered caption "Current desktop" on the current one, else empty or "Desktop N". Then "Plays" label (12 muted) + full-width select ("Power", "Focus", playlists, "(no rule)").
- Under the row, right-aligned: "Next desktop, scroll →" (12 muted) — scrolls to the next card on click.
- "Who decides" card: label (12 muted) + chain of chips "Desktop › App pair › Pace"; the source currently deciding is highlighted (brighter chip).

## Settings (gear)
- No header card / tabs. Top row: square back button (40px, radius 12, glass, "‹") + "Settings" (32px light).
- Section labels: uppercase 11px, letter-spacing .08em, muted: "SPOTIFY", "PACE", "PLAYLISTS · AUTO LOFI".
- Spotify group card with divider rows:
  - green dot + "Logged in" … right "Log out" pill. (Logged out: "Not connected" + "Log in".)
  - "Client ID" over masked mono "3f9a••••••••c21e" (12px mono muted) … right "Change" pill (opens the existing edit field + hint inline).
- Pace group card: "Auto pace" + checkbox; "Sensitivity" with value right-aligned and a slider (thin light track, round grey thumb w/ white border); divider; "Switch sensitivity" + value + slider whose filled part (left of thumb) is amber.
- Playlists: two cards side by side. "Focus" (green bold 13) / "Power" (amber bold 13); input = auto lofi search query ("lofi focus", "upbeat lofi"); link "or pick a playlist ›" (12 muted) toggles the playlist select.

## Status / errors
- Status messages (e.g. Accessibility permission missing) show as a card toast at the bottom in amber text, same card style.

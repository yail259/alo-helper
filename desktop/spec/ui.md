# Alo desktop UI spec (Tauri + Svelte 5 port)

Source of truth: the PySide6 helper at `helper/` (ui.py, mascot.py, tray.py, tour.py, settings_window.py,
scam_cover.py, voice_setup.py, words.py, plus the wiring in main.py) and `docs/BRAND.md`, as of 14 Dec 2026.
You should be able to rebuild every window from this file without reading the Python again. Python names
are given in `code` so you can trace them if you need to.

Conventions:
- **px** means Qt logical pixels, which are the same as CSS px in a webview at the same DPI scale.
- **fs** is the user's text size, `cfg.font_size` (default **22**; the Settings slider allows **14–40**; the
  family's server can send any int). Many windows clamp it first; each section gives its own clamp.
- `int()` in formulas means truncate toward zero (Python `int`).
- Every window is frameless, transparent around its card, always on top and hidden from the taskbar (Qt
  `Tool`), except the Settings window and the first-run WaitingWindow, which are normal framed windows.

---

## 1. Design tokens

### 1.1 Colours (ui.py)

| Token | Hex | Use |
|---|---|---|
| `CREAM` | `#fffdf9` | card background; text on ink |
| `PAPER` | `#f6f1ea` | Settings sidebar, dropdowns, typing box, "screen" picker |
| `PAPER2` | `#f3ede4` | quiet pill buttons, hover on soft buttons, tip boxes, spoken-sentence highlight |
| `LINE` | `#efe7dc` | hairlines, empty rings and tracks |
| `INK` | `#1f1a16` | titles, the main button, the listening pill |
| `BODY` | `#4a423b` | reading text |
| `INK2` | `#6e655c` | notes, heard text, soft buttons |
| `INK3` | `#8a7f74` | eyebrows, small-caps labels, focus rings |
| `AMBER` | `#f2a33a` | Alo's own colour: rings, level line, pill dot and bars. Never a button (except the scam cover) |
| `AMBER_DOWN` | `#e8961a` | amber button hover/pressed |
| `SAGE` / `SAGE_BG` | `#4f8a62` / `#e3efe6` | heard, worked, switched on, "Done" label |
| `CLAY` / `CLAY_BG` | `#b9664d` / `#f6e6df` | missed (soft, never alarm red) |
| `CARE` | `#b8432a` | scam warnings; "Stop" label; care button |
| `CARE_BG` | `#fff3ec` | scam warning card background |
| `CARE_LINE` | `#e9b9a6` | defined, unused |
| `WHITE` (settings) | `#ffffff` | settings cards, nav selection, switch knob, focused input |

Values that appear in code but are not tokens:
- `#3a322b`: main button hover. `#ebe3d8`: quiet button hover. `#9c3820`: care button hover.
- `#ddd3c6`: switch track when off. `#d9cfc2`: slider handle border. `#ddd0bf`: combo hover border.
- Menus (right-click and tray): background `#fffaf2`, text `#2b2520`, border/separator `#e6dccd`, hover `#ede5d8`.
- Scam cover sheet: `rgb(140,52,33)` at alpha 235/255 (`#8c3421`, about 92 %).
- Card edge: `rgba(31,26,22,0.06)`. Card shadow: `rgba(31,26,22,0.18)` (46/255).
- Disabled button text: `rgba(31,26,22,0.32)`.
- Hover "darker(115)" (Qt divides HSV value by 1.15): INK → ~`#1b1713`, CARE → ~`#a03a25`, SAGE → ~`#457855`,
  LINE → ~`#d0c9bf`.

### 1.2 Fonts

All shipped in `helper/fonts/` (SIL OFL, licence files alongside). Load them with `@font-face` from the app
bundle. Do not load them from the network.

| File | CSS family | Notes |
|---|---|---|
| `YoungSerif-Regular.ttf` | `Young Serif` | display face (titles, the phrase, an answer's first sentence). Weight 400 only; never bold it |
| `AtkinsonHyperlegible-Regular.ttf` | `Atkinson Hyperlegible` 400 | reading face |
| `AtkinsonHyperlegible-Bold.ttf` | `Atkinson Hyperlegible` 700 | eyebrows, buttons, labels |
| `NotoSerifSC-Bold.otf` | `Noto Serif SC` | Chinese display face. Only the Bold file ships: declare it as weight 400 **and** 700 so display text (400) picks it up |

Stacks (copy as written):
- `FONTS` (reading): `'Atkinson Hyperlegible', 'Segoe UI', 'Microsoft YaHei UI', 'Microsoft YaHei', 'PingFang SC', 'Noto Sans CJK SC'`
  (Chinese body text falls back to the system's Microsoft YaHei UI).
- `DISPLAY` (serif): `'Young Serif', 'Noto Serif SC', 'Georgia', 'SimSun'`.
- Settings nav icons: `Segoe Fluent Icons`, fallback `Segoe MDL2 Assets` (system fonts; see the bugs list: no glyphs are set).

No italics anywhere (Chinese has none). Only eyebrows and buttons are bold.

### 1.3 Type scale: `type_size(role, fs)`

| Role | Size | Face, weight, colour |
|---|---|---|
| `display` | int(fs × 3.2) | DISPLAY 400 INK |
| `title` | int(fs × 2.0) | DISPLAY 400 INK |
| `headline` | int(fs × 1.45) | DISPLAY 400 INK |
| `body` | fs | FONTS 400 BODY |
| `note` | fs − 3 | FONTS 400 INK2 |
| `eyebrow` | fs − 4 | FONTS 700 INK3 |

The same scale worked out:

| fs | display | title | headline | body | note | eyebrow | button h (fs×2.5) | HelpButton face |
|---|---|---|---|---|---|---|---|---|
| 14 | 44 | 28 | 20 | 14 | 11 | 10 | 35 | 104 |
| 18 | 57 | 36 | 26 | 18 | 15 | 14 | 45 | 104 |
| 22 (default) | 70 | 44 | 31 | 22 | 19 | 18 | 55 | 110 |
| 26 | 83 | 52 | 37 | 26 | 23 | 22 | 65 | 130 |
| 30 | 96 | 60 | 43 | 30 | 27 | 26 | 75 | 150 |
| 40 | 128 | 80 | 58 | 40 | 37 | 36 | 100 | 200 |

Per-window clamps of fs:

| Window | fs used |
|---|---|
| HelpButton, AnswerPanel, ConfirmWindow, ScamWarning, PointerOverlay, ScamCover | raw fs |
| ListeningPill, Tour, VoiceSetup | clamp(fs, 18, 30) |
| Settings window | clamp(fs, 17, 28) |
| Right-click menu, tray menu | clamp(fs, 18, 28) |
| WaitingWindow | 22 (constructor default; main passes cfg.font_size) |

### 1.4 Space, radii, shadows

| Token | Value | Use |
|---|---|---|
| `PAD` | 40 | inside a card: padding 36 top, 40 right/bottom/left (`lay_out_card`) |
| `GAP` | 16 | between blocks of a card; face-to-title gap in a header |
| `BTN_GAP` | 8 | between buttons in a row |
| `FACE` | 64 | Alo's face beside a card title |
| `FACE_BIG` | 88 | defined (welcome/success), not used by any current window |
| `FACE_SMALL` | 40 | defined, not used (the settings sidebar uses a literal 40) |
| `TEXT_W` | 480 | width the words run; a card built with `lay_out_card` is 480 + 2 × 40 = **560 wide** |

**Card** (every floating window except Settings, ScamCover, pill, overlay, button):
- Card: background CREAM (or a given bg), border 1 px `rgba(31,26,22,0.06)` (or a given edge), **radius 20**.
- Shadow: blur radius 48 (CSS `box-shadow: 0 14px 48px rgba(31,26,22,0.18)`; Qt's blur radius is roughly
  CSS blur, use 48 px and judge by eye).
- The transparent window has a margin around the card for the shadow: **26 left/right, 16 top, 36 bottom**
  (`MARGIN = 26`, card sits 10 px high in its shadow).
- The card background can be dragged (cursor `move`); buttons keep a pointer cursor.
- Esc hides it (if `closable`; each card overrides as listed).

**Card header** (`card_header(face, title)`): a row with spacing 16: the face (fixed square), then a column
whose title is vertically centred on the face (stretch above and below, spacing 2 if a sub-line exists).

**Button row** (`button_row`): spacing 8. Quiet buttons (kinds other than main/care/amber) go first at the
left, then a stretch, then the loud ones at the right. Buttons keep their natural width.

### 1.5 Buttons: `_button(text, kind, size)`

- Height: **int(size × 2.5)** (minimum). Radius: height ÷ 2 (pill).
- Horizontal padding: **14 px** for `soft`, **int(size × 1.4)** for every other kind.
- Font: FONTS, `size` px, weight **400** for soft, **700** for the rest.
- Minimum width: text advance (in that weight) + 2 × padding + 6.
- No border, no focus outline. Pointer cursor when enabled, arrow when disabled.
- Disabled: background transparent, text `rgba(31,26,22,0.32)`.

| Kind | Background | Text | Hover/pressed bg | Hover text |
|---|---|---|---|---|
| `main` | INK | CREAM | `#3a322b` | CREAM |
| `soft` | transparent | INK2 | PAPER2 | INK |
| `quiet` (alias `dark`) | PAPER2 | INK | `#ebe3d8` | INK |
| `care` | CARE | `#ffffff` | `#9c3820` | `#ffffff` |
| `amber` | AMBER | INK | AMBER_DOWN | INK |

### 1.6 Motion

| Name | What | Timing |
|---|---|---|
| `fade_in` | window opacity 0 → 1 | 180 ms, ease-out cubic; every Card on a non-spontaneous show; the pill uses 160 ms |
| `soften` | element opacity 0.35 → 1 | 200 ms, ease-out cubic; used for a changed title in VoiceSetup |
| nod | face moves down 4, 8, 4, 0 px | steps at 60, 120, 180, 240 ms (VoiceSetup success) |
| Alo flight | window position | ease-in-out cubic, duration clamp(manhattan distance × 0.6, 250, 900) ms |
| Switch slide | knob + track colour | 140 ms linear |
| Pill breathing dot | sine | period about 1 s (phase += 0.033 every 33 ms) |
| Thinking arc | rotation | 12° every 50 ms (240°/s, 1.5 s a turn) |
| Blink | open eyes shut | every 4300 ms, for 160 ms |

No bouncing, shaking or flashing.

### 1.7 Scrollbars (Settings)

Vertical: 14 px wide, transparent track, margin 6 px top/bottom, 3 px right; handle `rgba(43,37,32,0.20)`,
radius 5, min height 48, inset 2 px left/right; hover handle `rgba(43,37,32,0.38)` with no inset; pressed
handle AMBER. Horizontal: the same rotated (14 px high, margin 0 6 3 6, min width 48). No arrow buttons.

---

## 2. Alo's face (mascot.py)

One drawing: a matte knitted marigold ball with an embroidered face. **viewBox `0 0 120 120`**. Ball centre
(62, 62), radius 44 (the ball is slightly right of and below centre, leaving room for the listening arcs on
the left). Faces: `idle`, `listening`, `talking`, `worried`.

### 2.1 Colours

| Name | Hex | Use |
|---|---|---|
| `YARN` | `#eda23f` | ball base, knit Vs |
| `YARN_LIGHT` | `#f7c574` | knit highlights |
| `YARN_DARK` | `#d68a2a` | knit background between Vs; dashed sound arcs |
| `THREAD` | `#2b2520` | embroidery (eyes, mouth, brows) |
| `TWIST` | `#6b5a4f` | lighter twist dashed over each thread |
| `FELT` | `#e66f66` | cheeks, tongue |
| `FELT_EDGE` | `#c4504a` | dashed stitch round the cheeks |

### 2.2 Defs (copy verbatim)

```svg
<defs>
  <!-- stocking stitch: rows of little Vs -->
  <pattern id="alo-k" width="7" height="6" patternUnits="userSpaceOnUse">
    <rect width="7" height="6" fill="#d68a2a"/>
    <ellipse cx="1.9" cy="3" rx="1.75" ry="3.3" transform="rotate(-28 1.9 3)" fill="#eda23f"/>
    <ellipse cx="5.1" cy="3" rx="1.75" ry="3.3" transform="rotate(28 5.1 3)" fill="#eda23f"/>
    <ellipse cx="1.6" cy="2.2" rx=".6" ry="1.6" transform="rotate(-28 1.6 2.2)" fill="#f7c574"/>
    <ellipse cx="4.8" cy="2.2" rx=".6" ry="1.6" transform="rotate(28 4.8 2.2)" fill="#f7c574"/>
  </pattern>
  <!-- soft shade toward the bottom right, in warm ink -->
  <radialGradient id="alo-sh" cx=".4" cy=".34" r=".72">
    <stop offset=".55" stop-color="#2b2520" stop-opacity="0"/>
    <stop offset="1" stop-color="#2b2520" stop-opacity=".26"/>
  </radialGradient>
  <!-- faint glow, top left -->
  <radialGradient id="alo-gl" cx=".5" cy=".5" r=".5">
    <stop offset="0" stop-color="#fffaf2" stop-opacity=".16"/>
    <stop offset="1" stop-color="#fffaf2" stop-opacity="0"/>
  </radialGradient>
</defs>
```

If several SVGs share a page, give the ids a per-instance prefix, or define them once.

### 2.3 Layers, bottom to top

**Ball** (`_ball(textured)`):
```svg
<!-- bobbly edge: round dots of yarn along the rim (r 44 ± 2.6) -->
<circle class="m-body" cx="62" cy="62" r="44" fill="#eda23f" stroke="#eda23f" stroke-width="5.2"
        stroke-linecap="round" stroke-dasharray=".01 4.4"/>
<circle cx="62" cy="62" r="44" fill="url(#alo-k)"/>   <!-- fill="#eda23f" when textured=false (favicons, tiny sizes) -->
<circle cx="62" cy="62" r="44" fill="url(#alo-sh)"/>
<ellipse cx="47" cy="40" rx="22" ry="14" fill="url(#alo-gl)"/>
```

**Thread helper** (`_thread(d, w)`): every embroidered line is two paths with the same `d`:
```svg
<path d="{d}" fill="none" stroke="#2b2520" stroke-width="{w}" stroke-linecap="round" stroke-linejoin="round"/>
<path d="{d}" fill="none" stroke="#6b5a4f" stroke-width="{w*0.28, 2 decimals}" stroke-linecap="round"
      stroke-dasharray="1.6 2.2" opacity=".8"/>
```
Widths used: 3.8 (twist 1.06), 3.6 (twist 1.01), 3.2 (twist 0.90), 3 (twist 0.84).

Eye centres: x = **47** and **77**, y = **60**.

**Eyes shut** (`SHUT`, the smiling closed eyes; idle, talking, and the blink frame), thread w 3.8:
- `M40 61.5q7-8.5 14 0`
- `M70 61.5q7-8.5 14 0`

**Eyes open** (`OPEN`; listening and worried), for each x in (47, 77):
```svg
<g class="m-eye">
  <ellipse cx="{x}" cy="59" rx="4.8" ry="6" fill="#2b2520"/>
  <path d="M{x+1.2} 55.6l1.4 1.6" stroke="#fff" stroke-width="1.8" stroke-linecap="round"/>  <!-- 48.2 / 78.2 -->
</g>
```

**Cheeks** (every face), for each x in (34, 90):
```svg
<ellipse cx="{x}" cy="71" rx="6.6" ry="4.6" fill="#e66f66"/>
<ellipse cx="{x}" cy="71" rx="5" ry="3.1" fill="none" stroke="#c4504a" stroke-width=".9" stroke-dasharray="1.4 1.4"/>
```

**Mouths:**
- `SMILE` (idle): thread w 3.6, `M54.5 73q7.5 6.5 15 0`.
- `LISTEN` (listening, a small "o"): `<ellipse cx="62" cy="75.5" rx="3.4" ry="4" fill="#2b2520"/>`, plus `ARCS`.
- `TALK` (talking, open mouth with tongue):
  ```svg
  <path d="M53.5 71h17q0 11.5-8.5 11.5t-8.5-11.5z" fill="#2b2520" stroke="#2b2520" stroke-width="1.6" stroke-linejoin="round"/>
  <path d="M57 79.9q5-3.4 10 0q-1.8 2.6-5 2.6t-5-2.6z" fill="#e66f66"/>
  ```
- `BROWS` + `WOBBLE` (worried: brows lifted in the middle, a small wavy mouth):
  - brows, thread w 3: `M40 51q6-1.5 11-6` and `M84 51q-6-1.5-11-6`
  - wobble, thread w 3.2: `M54 76q2.7-3 5.3 0t5.3 0t5.4 0`

**Sound arcs** (`ARCS`, listening only, left of the ball):
```svg
<g class="m-arcs" fill="none" stroke-linecap="round">
  <g stroke="#fffdf5" stroke-width="6"><path d="M11 55q-3.5 7 0 14"/><path d="M5 49q-5.5 13 0 26"/></g>
  <g stroke="#d68a2a" stroke-width="3" stroke-dasharray="3.2 1.6"><path d="M11 55q-3.5 7 0 14"/><path d="M5 49q-5.5 13 0 26"/></g>
</g>
```

### 2.4 Composition per face (`parts(face, blink)`)

`ball + eyes + cheeks + mouth`, where:

| face | eyes | mouth |
|---|---|---|
| idle | SHUT | SMILE |
| listening | OPEN (SHUT while blinking) | LISTEN + ARCS |
| talking | SHUT | TALK |
| worried | OPEN (SHUT while blinking) | BROWS + WOBBLE |

Blinking only changes faces with open eyes.

**Crop** (`crop()`): small faces on cards, the tray and window icons use **viewBox `14 14 96 96`** instead of
`0 0 120 120`. This crops the arcs out completely (they sit at x < 14). `face_pixmap(px, face)` = cropped SVG
drawn into a px × px square at device pixel ratio. The HelpButton draws the **full uncropped** viewBox.

`HAND_TIP = (0.78, 0.26)`: the point of the drawing (fraction of width, height) that sits beside the spot Alo is
about to click. The `hand` parameter is legacy and ignored.

For a web page that switches faces with CSS, `web_parts()` stacks every layer with classes
(`m-body m-shut m-open m-eye m-smile m-o m-talk m-arcs m-brows m-wobble`; note `web_parts` leaves out
BROWS and WOBBLE, so the website has no worried face). Recommended for Svelte: one `<AloFace face blink size crop>`
component that renders the layers above conditionally.

---

## 3. HelpButton: Alo in the corner (ui.py `HelpButton`)

A transparent, frameless, always-on-top window: the ball, with a coloured pill label tucked under it.

### 3.1 Geometry

- `face_px = max(104, fs × 5)`.
- Label font: Atkinson **bold, fs + 2** px.
- `pill_h = int(lineHeight(label font) × 1.75)` (Qt `fm.height()`: ascent + descent, about 1.2 × font size, so
  about 50 px at fs 22).
- `pill_w_max` = widest of all four labels (Ask Alo, Stop, Done) in **both languages**, + pill_h.
- `pill_top = 4 + int(face_px × 0.86)` (the pill overlaps the bottom of the drawing, just under the ball).
- **Window size (fixed):** width `max(face_px, pill_w_max) + 8`, height `pill_top + pill_h + 8`.
- **Face rect:** centred horizontally, top 4, size face_px. While the mouse is down it shrinks to
  `face_px × 0.93`, still centred on the same point.
- **Pill:** width = advance of the *current* text + pill_h, centred horizontally at y = pill_top, height
  pill_h, radius pill_h ÷ 2. Text white (`#ffffff`), centred.

### 3.2 Labels (`LABELS`, `_label()`)

| Label state | Text key | Pill colour | When |
|---|---|---|---|
| `idle` | `ask_alo` "Ask Alo" | INK | nothing going on |
| `busy` | `stop` "Stop" | CARE | a help session is running (`set_busy(True)`); takes priority |
| `done` | `done_talking` "Done" | SAGE | she is talking (listening, not hold-to-talk); a click sends it |
| `speaking` | `stop` "Stop" | CARE | Alo is speaking; a click stops it |

Hover: the pill colour is `darker(115)` (see 1.1). The accessible name follows the label. Tooltip: `tooltip`.
main.py works out the mode every **150 ms**: listening and not holding → `done`; speaker busy → `speaking`;
else `idle`.

### 3.3 States (what the face and ring show)

`state` is set by main.py every **80 ms**, in this priority:
1. `listening`: Alo is listening for her. (Also feeds `set_level(ear.level)`.)
2. `missed`: for 2 s after nothing was heard.
3. `talking`: the speaker is not idle.
4. `thinking`: a help session is running.
5. `idle`.

Face shown (`face` property):
- `missed` → **worried**
- acting (flying over to click) or `talking` → **talking**
- busy, `listening` or `thinking` → **listening**
- otherwise **idle**

Ring drawn behind the face:
- **listening**: an AMBER circle outline. `level` is smoothed (`level = level × 0.5 + new × 0.5`). Pen width
  `3 + level × 5`. The circle's rect is the face rect expanded by `grow − 6` on each side, where
  `grow = 3 + level × 14` (so at silence it is inset 3 px inside the face square; at full voice 11 px outside).
- **thinking**: a 90° AMBER arc, 4 px, round caps, on the face rect expanded 2 px. It turns clockwise 12° every
  50 ms. (Qt: start angle `-spin`, span +90°, Qt angles count counter-clockwise from 3 o'clock.)
- other states: no ring.

When the state leaves listening/thinking, level resets to 0 and the spinner stops.

### 3.4 The hide × (`hide_rect`, `_hide_shown`)

- Shown only when: not busy, mode `idle`, not acting, state `idle`.
- `side = max(32, face_px × 0.3)`; `right = (window_width + face_px) / 2` (right edge of the face square).
  Hit rect: `x = right − side + 4, y = 0, w = h = side`.
- Drawn: the hit rect inset 4 px on every side → a circle filled CREAM, 1.5 px border LINE.darker(115)
  (~`#d0c9bf`); an × in INK2, 2.4 px, round caps, half-length `0.2 × (side − 8)` from the centre on each diagonal.
- Left-click inside it: `hide_wanted` → pause for an hour (§13.3).

### 3.5 Mouse

- `DRAG_START = 8` px (Manhattan distance). Below it a press is a click, even with a shaky hand.
- `HOLD_MS = 450`.
- **Right press**: open the menu (§4) at the cursor. Nothing else.
- **Left press on the ×** (when shown): hide for an hour.
- **Left press elsewhere**: `down = true` (face shrinks to 93 %), start the 450 ms hold timer.
  - Held 450 ms without dragging: `holding = true`, emit `hold_start` → hold-to-talk begins (§5.6 flow).
  - Moved ≥ 8 px before the hold fires: dragging starts (hold cancelled); the window follows the cursor.
  - Release after holding: emit `hold_end` (she is done talking). No click.
  - Release after a drag: forget the temporary home and emit `moved_by_hand` (position is saved 1.5 s later).
  - Release without drag, inside the window: emit `pressed` (a click).
- Middle button: may drag (press records drag start), never clicks.
- Leaving the window clears hover and `down`.
- Cursor: pointer over the whole window.

What a click does (main.py `on_help`), in order:
1. a session is running (label Stop) → stop everything (§5.6 "stop_now");
2. listening (label Done) → finish talking, send what she said;
3. Alo is speaking (label Stop) → stop speaking, cancel follow-up listening;
4. otherwise → clear the heard line, show `listening_now` in the answer panel beside Alo, start listening.

### 3.6 Where Alo lives

- **Named spots** (`spot(where)`), on the available area (work area, without the taskbar) of the screen Alo is on,
  24 px in from the edges: `bottom-right` (default), `bottom-left`, `top-right`, `top-left`, `right`, `left`
  (vertically centred), `bottom`, `top` (horizontally centred). Unknown names → bottom-right.
- `move_home(where)`: fly there, it becomes home; position saved 1.5 s later.
- **Saved position** (`remembered`): `{x, y}` as fractions (4 decimals) of `(available width − window width)` and
  `(available height − window height)`, measured from the screen's available top-left. If Alo is away acting, the
  home position is saved, not the current one. Saved under logbook state `alo_spot` 1.5 s after any hand move.
- **Restore** at start: fractions applied to the **primary** screen's available area, clamped 0..1; then rescue.
- **Rescue**: every 30 s, and 1.5 s after a screen is added/removed or the primary screen changes. If no flight
  is running and less than 60 % of Alo's area is on any screen's available area, jump (no animation) to the
  primary screen's bottom-right spot and save.
- **Flying to act** (`fly_to(x, y)`, from the AI worker): remember home (if not already away), set acting (face
  talking, × hidden), set `target` = (x, y) ÷ device pixel ratio (screenshot pixels are physical), fly to
  `spot_beside(x, y)`: top-left = `(x − window_width − 2, y + 20 − hand_tip.y)` (just below-left of the spot); if
  that is off the left edge, `x + 12` instead; y clamped to the available area. `hand_tip` =
  `((width − face_px)/2 + face_px × 0.78, 4 + face_px × 0.26)`. With no point (typing), it flies "home"
  (stays put) but still looks busy. The worker waits up to 1.5 s for `arrived`.
- `fly_home()`: acting off, target cleared, fly back to home; on landing home is forgotten.
- Cards beside Alo (panel, confirm, warning) follow every move (`moved` → `follow()`).

### 3.7 Paused / hidden

Hidden instantly (no fade) when paused (§13.3) or when the PC is unpaired by the family (`revoked`). Shown again
instantly. During a screenshot on old Windows without capture exclusion it is hidden briefly (§11).

---

## 4. Right-click menu on Alo (main.py `show_menu`)

A popup menu at the cursor. fs = clamp(fs, 18, 28). Frameless, transparent, no native shadow.

Style: background `#fffaf2`, text `#2b2520`, FONTS at fs px, border 1 px `#e6dccd`, **radius 14**, padding 8.
Items: padding 10 px top/bottom, 30 right, 18 left; radius 9; hover background `#ede5d8`. Separator 1 px
`#e6dccd`, margin 6 px vertical, 10 px horizontal. Submenu arrow 10 px wide.

Items:
1. `settings` + "…" → "Settings…" / "设置…" → open Settings (§15).
2. `move_alo` "Move Alo" ▸ submenu (same style), items are bare arrows:
   `↖` top-left, `↗` top-right, `↙` bottom-left, `↘` bottom-right → `move_home(where)`, save 1.5 s later.
3. separator
4. `hide_hour` "Hide for an hour" → pause (§13.3).

---

## 5. Answer panel (ui.py `AnswerPanel`)

The bubble beside Alo: what Alo is doing, what she said, Alo's words, and a few actions. It is a Card
(CREAM, default edge, radius 20, shadow, window margins 26/16/26/36), but **does not use `lay_out_card`**.

### 5.1 Layout, top to bottom

Card padding: **28 left, 18 top, 16 right, 16 bottom**; block spacing **12**.

1. **Top row** (spacing 8):
   - Left column (spacing 2, stretches):
     - **Status** line: FONTS, fs px, INK2. Hidden when empty.
     - **Heard** line: FONTS, fs px, INK2, wraps. Text: `you_said` with the words (curly quotes) + `" ✎"`, as a
       link with no underline. Clicking it puts the raw words (leading "…" and spaces stripped) in the typing box,
       focuses it and selects all (to fix a mishearing). Pointer cursor. Hidden when empty.
       Width: `clamp(advance(text) + 12, 340, 520)` measured in its own font.
   - **Close ×** button, top-aligned: square `int(fs × 1.7)`, round, transparent, INK2, glyph "×" at fs + 6 px,
     3 px bottom padding; hover PAPER2 background and INK. Tooltip and accessible name `close`.
2. **Answer text** (in a row with 12 px right padding): rich text, FONTS fs + 1 px BODY, wraps.
   - **Width:** widest line of the plain text measured in Atkinson at **fs + 2** px, + 6, clamped to
     **380 … 520** (`MIN_TEXT`, `MAX_TEXT`). Height fixed to the wrapped height at that width (at least one line).
     Hidden when empty.
   - **Lead sentence:** if the first sentence ends within the first 90 characters and more text follows, it is
     drawn in DISPLAY at **fs + 7** px, INK, followed by a line break (a space right after the break is dropped).
     Sentence end = first `.`, `!`, `?`, `。`, `！`, `？` followed by whitespace or the end, or any of `。！？`
     anywhere (regex `[.!?。！？](?=\s|$)|[。！？]`).
   - **Spoken-sentence highlight** (captions): when the speaker starts a sentence, its first occurrence in the
     plain text gets a PAPER2 background (no padding, no radius). Not found → no highlight.
   - Newlines become line breaks. All text is HTML-escaped.
3. **Typing row** (hidden until "Ask another"; spacing 8):
   - Input: stretches; min height `int(fs × 2.4)`; background PAPER; text INK FONTS fs; border 2 px PAPER;
     radius `int(fs × 1.2)`; padding 0 16 px. Focus: border LINE, background `#ffffff`. Placeholder `type_here`.
     Enter submits.
   - **Ask** button: `main`, fs. Submits the trimmed text (if any), clears the box, emits `asked`.
4. 4 px extra space, then a **1 px LINE rule** (full width).
5. **Action row** (spacing 2, 12 px right padding): `again` "Say it again" (soft) · `ask_another` "Ask another"
   (soft) · stretch · `call` "Call {helper}" (quiet). All fs.
   - Say it again → repeat the last answer aloud (only if there is one).
   - Ask another → show the typing row, focus the input, re-place the panel.
   - Call {helper} → send the family a "would like your help" message, then show and say `sent_helper` or `send_failed`.

The whole panel's size follows its contents (see bugs, §21): the text width, the heard line, the status line and
the typing row all change its size; after each change it re-places itself beside Alo.

### 5.2 Closing

- × or Esc: hide the typing row, forget the dragged spot, hide.
- The panel is also hidden when Alo pauses or the PC is unpaired.

### 5.3 Placement

`show_near(alo)`: place (§12), show, raise. Not activated (it doesn't take focus unless she clicks the input).
Dragging the card remembers an offset from Alo; the next placements use that offset (clamped to the screen)
unless the result would come within 50 px of the spot Alo is about to click, in which case it goes beside Alo
for that time only. Closing forgets the offset.

### 5.4 What it shows when (main.py, ai.py)

| Moment | Status line | Heard line | Answer text |
|---|---|---|---|
| Click / hold to talk | (unchanged) | cleared | `listening_now` |
| While she talks | | live partial words | |
| Microphone problems | `mic_unmuted`, `mic_muted`, `no_mic`, `mic_silent` | | |
| Heard nothing | `didnt_catch` | | (unchanged) |
| Unsure it heard right | `did_you_say` with the words | | |
| Question asked | | her words | `you_asked` with the words |
| Looking at the screen | `looking` | | |
| Sound was off | `sound_fixed` or `sound_off` | | |
| Doing an action | `doing` with a description | | |
| Reply streaming | | | the reply so far (grows) |
| Reply done | cleared | | the answer (or an error string, see words) |
| Follow-up listening (60 s after a spoken answer) | `still_listening`, then cleared | live words | |
| Stopped | `stopped` | | |
| Family message / announcement | | | `msg_from` / the text |
| Call helper | | | `sent_helper` / `send_failed` |

Any status update also shows the panel beside Alo (`show_near`), except `notice` (the "doing" line), which
only sets the text.

### 5.5 Hold to talk, on the button or the help key

The help key (default Right Ctrl) works like the button: a tap = click; holding = hold-to-talk. While holding,
the label stays "Ask Alo" (mode logic: listening **and not holding** → Done) and the pill says `pill_hold`
with no chip. Letting go (button release or key release) ends the recording and sends it.

### 5.6 Flow summary (for wiring the Svelte state machine)

```
idle --click/tap--> [chime or say "greet"] --> listening (pill listen, label Done, face listening, ring)
idle --hold 450ms--> listening (pill hold, label Ask Alo)
listening --heard--> pill think --> ask(): label Stop (busy), face listening + thinking arc,
                     panel "You asked: …", Alo says "Let me have a look."
listening --nothing--> pill off, state missed (worried face) for 2 s, status didnt_catch
session --answer--> pill off, panel shows answer, label Stop while speaking, face talking
speaking ends --> idle; if asked by voice, follow-up listening for up to 60 s (status still_listening)
any --Stop (button, pill chip, "stop" said)--> session cancelled, pill off, speech stops, pointers cleared, status "Stopped."
```
"Still working" lines (`working_1..3`) are spoken during long jobs; they are not shown.

---

## 6. Listening pill (ui.py `ListeningPill`)

A dark pill at the bottom centre of the screen Alo is on while Alo listens or thinks.

Window: frameless, always on top, tool, **does not accept focus**, shown without activating, transparent.
fs = clamp(fs, 18, 30). Font: Atkinson **bold fs + 2**.

### 6.1 States (`set_state`)

| State | Word | Right side | Chip |
|---|---|---|---|
| `listen` | `pill_listen` "Listening" | voice bars | `done_talking` "Done" |
| `hold` | `pill_hold` "Listening · let go when done" | voice bars | none |
| `think` | `pill_think` "Thinking" | three dots | `stop` "Stop" |
| `off` | hidden | | |

A 60 s safety timer turns it off if nobody else does. Shown with a 160 ms fade the first time; changing state
while visible doesn't fade.

### 6.2 Geometry

- `h = int(fs × 3)` (pill height). `textW` = advance of the word.
- `bars_w = 18 × 7 + 16 = 142` (listen/hold); think uses 56 in its place.
- `chip_w = advance(chip) + int(fs × 1.6)` (0 without a chip).
- Pill width `w = h/2 + 28 + textW + 24 + (bars_w or 56) + (chip ? chip_w + 14 − h/4 : 0) + h/2` (integer division
  for the `h//2`, `h//4` terms).
- Window = `(w + 40) × (h + 40)`; pill rect = window inset 20 left/right, 14 top, 26 bottom (so the pill is
  `w × h`).
- Position: horizontally centred on the available area of Alo's screen; window bottom 36 px above the available
  bottom. Re-placed on every state change (width changes between states).

### 6.3 Drawing (every 33 ms)

- Shadow: 6 rounded rects, colour `rgba(0,0,0,10/255)`, the pill rect grown by i (i = 0..5) on each side and moved
  down 4 px, radius `h/2 + i`. (CSS: `box-shadow: 0 4px 6px rgba(0,0,0,.2)` or similar.)
- Pill: INK, radius h/2.
- Dot: centre `(left + h/2, centre y)`. `pulse = 0.5 + 0.5 sin(2π phase)`, phase += 0.033 per tick (about 1 s
  period). Glow: AMBER at alpha `0.25 + 0.25 × pulse`, radius `11 + 4 × pulse`. Dot: AMBER radius 9.
- Word: CREAM, starting 28 px right of the dot centre, vertically centred.
- Then 24 px gap, then:
  - **Bars** (listen/hold): 18 bars, 4 px wide, every 7 px, radius 2, AMBER, vertically centred, height
    `max(4, 0.55 h × v)`. Each tick the bars shift left and a new value enters at the right:
    `v = clamp((20·log10(max(rms, 1e-6)) + 55) / 40, 0, 1)`, then `max(v, last × 0.6)` (falls gently).
  - **Dots** (think): 3 circles radius 5 at `x + 8 + i × 18`, CREAM at alpha
    `0.35 + 0.65 × max(0, sin((3·phase − 0.33 i)·π))`.
- **Chip**: height `h − 16`, width chip_w, right edge 8 px inside the pill's right edge, vertically centred,
  CREAM, radius height/2, text INK same font, centred.

### 6.4 Clicks

Pointer cursor. A left press **anywhere on the window** in `listen` → Done (send what she said); in `think` →
Stop. In `hold` nothing. It never takes keyboard focus.

### 6.5 When it shows

`listen`/`hold` once listening actually begins (after the chime); `think` when something was heard (or "Hey Alo,
how do I …" in one go); `off` when the answer appears, on a miss, Stop, a spoken setting change, pause.

---

## 7. Confirm card: "Shall I do this?" (ui.py `ConfirmWindow`)

Card with an **AMBER 2 px edge**, CREAM. `lay_out_card` (560 wide; padding 40, 36 top; spacing 16).

1. Header: face **64, talking** + title `shall_i_title` in headline (DISPLAY int(fs × 1.45) INK, no wrap).
2. Words column (spacing 6): **label** = the description from the AI (body, fixed width 480, fixed height = its
   wrapped height); **hint** (note) is always hidden. (Its text would be `say_yes` or `press`.)
3. Button row: `no` "No, thanks" (soft, left) · stretch · `yes` "Yes, do it" (main, right).

Behaviour: placed beside Alo (§12), shown, raised **and activated** (takes focus). Esc = No. 90 s timeout = No.
If voice is allowed, after Alo stops talking it listens up to 3 times (8 s each, 5 s phrase) for a yes/no.
The worker waits up to 100 s for an answer; no answer = No. Hidden on answer.

---

## 8. Scam warning card (ui.py `ScamWarning`)

Card: background **CARE_BG `#fff3ec`**, edge **CARE 3 px**. `lay_out_card` with text width 520 (card **600**
wide).
1. Header: face **64, worried** + title `scam_title` in headline, colour **CARE** (wraps).
2. Message (body, fixed width 520, min height = wrapped height): `"{advice}\n\n" + scam_rules`.
3. Button row: `ok_understand` "OK, I understand" (care, right). Click or Esc hides.

Placed beside Alo. At the same time Alo says `scam_say`. If a full-screen cover is shown instead, the card is hidden.

---

## 9. Pointer overlay (ui.py `PointerOverlay`)

A full-screen (primary screen geometry), transparent, click-through window that rings the button Alo means.
Points arrive in physical pixels; divide by the device pixel ratio.

For each point:
- Ring: circle of diameter 76 centred on the point, stroked three times: cream halo `rgba(255,250,242,200/255)`
  16 px, then INK 11 px, then AMBER 7 px (amber with thin ink edges and a soft cream halo).
- Label (optional): a pill INK with CREAM text, Atkinson DemiBold (600) fs px, width text + 32, height line + 16,
  radius height/2. Centred under the point at `y + 50`; above (`y − 50 − h`) if it would run off the bottom;
  x clamped 4 px inside the screen.

Cleared automatically after 30 s, and on Stop.

---

## 10. Full-screen scam cover (scam_cover.py, visual part)

For a sure fake virus page. Covers **every monitor** (virtual desktop geometry) with
`rgb(140,52,33)` at alpha 235/255. Window: frameless, top, tool, no focus, shown without activating (the fake
page keeps the keyboard so "Close this page for me" can send it keys). Ignores every key and refuses to close
(Alt+F4); only its buttons dismiss it. Alo's button is raised above it.

Content panel: the primary screen's rect (in cover coordinates), inset `max(40, width/8)` left and right and 40
top and bottom. Vertical layout, centred with stretches top and bottom, spacing `int(fs × 1.1)`:
1. Face **worried**, `int(fs × 6)` px square (cropped), centred.
2. Headline: Atkinson **700**, `int(fs × 2.2)` px, CREAM, centred, wraps.
3. Line: Atkinson 400, fs + 6 px, CREAM, centred, wraps.
4. Extra space fs.
5. Button row, centred, spacing fs: `close` (kind **amber**, size fs + 6) and `call` (kind dark = quiet: PAPER2
   bg, INK text, size fs + 6). No keyboard focus on any button.
6. Dismiss link, centred: transparent, CREAM, FONTS fs px, underlined, padding 10 px 18 px; hover text
   `#ffffff`, background `rgba(255,250,242,0.12)`, radius 10.

Strings: `scam_cover.WORDS` (§22.3). Buttons: Close page → hide cover, then (off the UI thread, after 0.4 s) Esc,
Esc and, only if the front window is a browser, Ctrl+W. Call → call-helper flow. Dismiss → hide.
When the cover shows, Alo says `scam_say`.

---

## 11. The UI bridge and screenshots (ui.py `Bridge`, `protect_windows`)

The AI worker runs off the UI thread and drives the windows through these calls (in Tauri: Rust → events to the
Svelte windows; replies via commands):

| Call | Effect | Worker waits |
|---|---|---|
| `status(text)` | panel status line = text (hidden if empty), show the panel beside Alo | no |
| `answer_so_far(text)` | panel answer text = text (streaming) | no |
| `notice(text)` | panel status line only, no re-show | no |
| `show_pointers(points)` / `clear_pointers()` | overlay rings | no |
| `confirm(description, allow_voice)` | open the confirm card | up to **100 s**; no answer = false |
| `acting(x, y)` | Alo flies beside (x, y) (or looks busy if None) | up to **1.5 s** for arrival |
| `done_acting()` | fly home | no |
| `move_alo(where)` | move_home(where) | no |
| `before_capture()` / `after_capture()` | see below | up to 2 s |

**Keeping Alo out of screenshots:** at start, every Alo window that can show during a capture is marked
`SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE = 0x11)` (Windows 10 2004+): the HelpButton, the answer
panel, the pointer overlay, the confirm card, the scam warning and the scam cover. If **all** succeed, captures
need nothing else. If any fails (older Windows), `before_capture` hides the panel and the button (only those
that are visible), waits 120 ms for the screen to repaint, then lets the capture run (the worker waits at most 2 s);
`after_capture` shows them again. In Tauri, call the same API on each webview window's HWND right after creation
(and again if a window is recreated). The listening pill, Tour, Settings and VoiceSetup are **not** excluded (see §21).

A screenshot is also grabbed early while she is still saying "Hey Alo, …" and reused if under 30 s old.

---

## 12. Placing a card beside Alo (ui.py `place_beside`, `Card.place`)

Work in the coordinates of the visible card, not the shadowed window: visible rect = window rect inset
26 left/right, 16 top, 36 bottom. Gap from Alo: **8 px**. `a` = Alo's window rect; `area` = available area of
the screen Alo's centre is on. Try these spots in order (visible card positions):

1. above Alo, right edges aligned
2. left of Alo, bottoms aligned
3. below Alo, right edges aligned
4. right of Alo, bottoms aligned
5. above Alo, left edges aligned
6. below Alo, left edges aligned
7. right of Alo, tops aligned
8. left of Alo, tops aligned

Take the first that is fully inside `area` **and** whose rect grown by 50 px doesn't contain Alo's click target.
If none, the first that is inside `area` and doesn't overlap Alo. If none, spot 1. Finally nudge it fully onto
the screen. With no Alo, centre it horizontally on the primary screen, 60 px from the top.

---

## 13. Tray icon (tray.py)

- Icon: the cropped idle face, 64 px. Tooltip `tip`.
- **Left click or double click**: if paused, unpause; then "Ask" (same as clicking Alo).
- Context menu (fs = clamp(fs, 18, 28)): background `#fffaf2`, text `#2b2520`, FONTS fs, border 1 px `#e6dccd`,
  radius 10, padding 6; items padding 8 26 8 16, radius 6, hover `#ede5d8`; separator 1 px `#e6dccd`, margin 5 8.
  A native Tauri tray menu can't be styled; use plain native items, or open a small custom webview menu if the
  look matters.
- Items, in order: `ask` "Ask Alo" · `settings` "Settings…" · `voice` "Set up my voice…" · `test` "Check that Alo is
  working" (opens Settings on About and starts the self-test after 200 ms) · `tour` "Show me how Alo works" ·
  separator · `pause` "Pause for an hour" (changes to `resume` "Come back now" while paused).
- There is deliberately **no Quit**.
- Relabels on language change.

### 13.3 Pause

On: Alo says `paused` ("I'll take a break for an hour…"), hides the button and panel at once, turns the pill
off, stops listening for "Hey Alo" for 3600 s. Off (tray, or expiry checked every minute): shows the button.
The tray item text follows.

---

## 14. Tour: first-run cards (tour.py)

A Card centred on the primary screen's available area; shown 6 s after the first start (if `tour_done` is
false), and from the tray. fs = clamp(fs, 18, 30). `lay_out_card` (560 wide).

1. Header: face 64 (cropped, the step's expression) + title in **headline**, fixed width **400**
   (480 − 64 − 16), fixed height = the tallest of the four titles in the current language at that width.
2. Text: body, fixed width 480, fixed height = tallest of the four texts.
3. Dots: four "●" in FONTS at fs − 6 px, letter-spacing 6 px; the current one AMBER, the others LINE.
4. Button row: `skip` "Skip" (soft, left) · `next` "Next" (main, right). On the last step: `later` "Maybe later"
   and `voice` "Yes, set up my voice".

Steps (face, title, text): see `tour.STEPS` in §22.3 (idle → listening → talking → idle).
Keys: Enter, Return, Right arrow = Next; Esc = Skip. Next on the last step → hide and open voice setup; Skip or
Maybe later → hide. Either way `tour_done` is saved. Each step re-centres the card; size is constant.

---

## 15. Settings window (settings_window.py)

A normal framed window (title bar, resizable), **min 820 × 600, opens at 1000 × 780**, window title `title`
"Alo settings", window icon = face. Esc closes. fs = clamp(fs, 17, 28). One instance; opening again raises it.
Every change applies and saves at once (`changed({key: value})`); there is no Save button.

### 15.1 Frame

- Root background CREAM. All text FONTS fs INK unless stated.
- **Sidebar**: width `clamp(int(fs × 12.5), 230, 320)`; background PAPER; right border 1 px LINE; padding 16 left/
  right, 24 top, 20 bottom; spacing 4.
  - Brand row (spacing 12): face 40 px (idle, cropped) + "Alo"/"阿洛" in DISPLAY fs + 6 px.
  - 18 px space, then five nav buttons, then stretch.
- **Nav button** (height `int(fs × 2.7)`, full width), drawn in a rect inset 2 px:
  - selected: white fill, 1 px border `rgba(31,26,22,0.055)`, radius 10; text bold INK.
  - hover (not selected): PAPER2 fill, radius 10.
  - normal: text INK2 regular.
  - Icon slot at `left + 16`, width fs × 1.6, icon font at `int(fs × 1.05)` px, INK if selected else INK3. **All
    glyphs are empty strings**, so nothing is drawn when the icon font exists; without the icon font a 10 px dot
    is drawn at `left + 24`, AMBER if selected else LINE.
  - Label at `left + 16 + fs × 1.9`, fs px, vertically centred.
- Pages (sidebar order, index): **Hearing 0, Speaking 1, Looks 2, Family 3, About 4**.

### 15.2 Page frame

- Each page scrolls vertically (no horizontal scroll); custom scrollbar (§1.7).
- Page padding 48 left/right, 40 top, 48 bottom; spacing 10.
- Header row: page title in DISPLAY `int(fs × 2)` px INK; on Hearing, Speaking and Looks a "Reset this page" link at
  the right, bottom-aligned (transparent, INK2, underlined, fs − 2 px) that sets that page's keys back to the
  defaults (§15.8) and redraws.
- The page subtitle (`*_sub`) exists but is hidden. 12 px space.
- **Cards**: white, 1 px LINE border, radius 16, padding 22 left/right, 4 top/bottom; 14 px extra space between
  cards (plus the 10 px spacing). Section names (`sec_*`) are passed but **not drawn**.
- **Rows** in a card: 1 px LINE rule between rows (not above the first), row padding 14 top/bottom, spacing 8.
- Label styles: `value` bold INK; `note` INK2 fs − 3; `ends` INK2 fs − 2; `chip` PAPER2 background, radius 12,
  padding 10 14.

### 15.3 Controls

- **Switch** (60 × 34): track rect (2, 3, 56 × 28), radius 14; off `#ddd3c6`, on SAGE, colour blended with the
  knob position; knob white circle 22 px at x = 5 + 28 × pos, y = 6, 1 px border `rgba(0,0,0,0.12)`. Focus ring:
  INK3 2 px, rect grown 2 px, radius 16. Disabled: whole switch at 45 % opacity. Slides in 140 ms. The whole
  60 × 34 box is clickable, and **clicking the row's label toggles it too** (when enabled).
  Row layout: label (wraps, stretches) · 16 px · switch.
- **Slider** row: top line = label (stretches) + current value right-aligned (bold INK); then the slider; then
  optional end words left and right (INK2 fs − 2). Slider: min height fs + 14; groove 6 px LINE radius 3; filled
  part INK; handle white, 1 px `#d9cfc2`, size fs + 4, radius fs/2 + 3, hover/focus border INK3. Page step =
  max(1, steps/8). Value emitted on every move, rounded to 2 decimals (whole numbers stay ints). Sliders marked
  *preview* say `test_hello` when released.
- **Combo** row: label (no wrap, stretches) · 16 px · dropdown right-aligned. Dropdown: PAPER, 1 px LINE, radius
  12, padding 6 40 6 14, min height `int(fs × 1.4)`; hover border `#ddd0bf`; focus border INK3; max width
  `fs × 22`, min width = its content width (capped); chevron 18 × 18 at the right in a 42 px zone, drawn as an INK2
  3.4 px round polyline (8,12)→(16,20)→(24,12) on a 32 px canvas. Popup list: white, 1 px LINE, radius 10, padding 6;
  rows min height `int(fs × 2.1)`, padding 2 10, radius 8; selected PAPER2 / INK.
- **The mouse wheel never changes a slider or dropdown unless it has focus** (she clicked it first); otherwise the
  page scrolls.
- In-card buttons use `_button` at **fs − 2**.

### 15.4 Hearing (index 0)

Card 1, microphone:
- Combo `mic` "Microphone": `auto` → `auto_mic` "Automatic (recommended)", then each device name → `mic_device`.
  The list refreshes by itself when a microphone is plugged in or out (not while the popup is open).
- Row: status dot 10 px round (ok SAGE, silent AMBER, no_microphone CARE, otherwise INK2) · 8 px · state text
  (bold): `state_ok` / `state_silent` / `state_no_microphone` / `state_starting` · `find` "Find again" (soft,
  tooltip `find_mic`, re-scans microphones) · `test` "Test" (soft, tooltip `test_hear`). Below: a LevelLine 6 px
  (§17.4) showing the live level (updated every 50 ms; state and device every 500 ms). Below that a `chip` label,
  hidden until Test: `listening` "Listening… say something now." → live partial words prefixed "… " → `heard`
  "I heard: “…”" or `heard_nothing`. (Listens 6 s, phrase limit 10 s.)
Card 2, your voice: label `sec_voice` "Your voice" (stretches) · button (main) `setup_voice` "Set up my voice", or
`setup_again` "Set up again" if a past setup is recorded (`voice_setup_last` like `3/3 2026-12-13`). Opens voice setup.
Card 3, listening:
- Switch `wake_word` — `wake` "Listen for “Hey Alo”".
- Slider `end_pause` — `end_pause` "Wait after I stop talking": **0.5 – 2.0, step 0.1**, value "`{n:.1f} s`"
  (`seconds`), ends `quick` / `patient`. Default 0.8.
- Combo `help_key` — `help_key` "Help key": `HELP_KEYS` (off, rctrl, f9, f8, pause, media). Default `rctrl`.
- Switch `interrupt` — `interrupt` "Let me interrupt Alo". Default on.
- Quiet hours: label `quiet_hours` + switch; when on, a second line "From [time] to [time]" with two dropdowns
  (stretching) of every half hour 00:00 … 23:30. Value `"HH:MM-HH:MM"` or `"off"`; turning on starts at
  22:00-07:00. Emits on every change.

### 15.5 Speaking (index 1)

Card 1: combo `speaker` "Speaker": `auto` → `auto_speaker` "Automatic (follows headphones)", then output names →
`speaker_device`. Then a right-aligned button row: `test_sound` "Play a test sound" (quiet) → says `test_hello`.
Card 2:
- `speech_speed` — `speed` "Speed": **0.6 – 1.4, step 0.05**, shown as percent ("90%"), ends `slower`/`faster`,
  preview. Default 0.9.
- `alo_volume` — `volume` "Volume": **0.3 – 1.5, step 0.05**, percent, ends `quieter`/`louder`, preview. Default 1.0.
- `sentence_gap` — `gap` "Pause between sentences": **0.0 – 1.0, step 0.05**, seconds, ends `short`/`long`.
  Default 0.25.
Card 3: switches `chimes` (`chimes`), `auto_volume` (`auto_volume`), `night_quieter` (`night`). All default on.

### 15.6 Looks (index 2)

Card 1:
- Combo `language` — `LANGUAGES`: en "English", zh "中文 (普通话)", auto "Whichever I speak" (Chinese labels in zh).
  Picking one redraws the window in that language straight away.
- Slider `font_size` — `text_size` "Text size": **14 – 40, step 1**, value shown as the integer, ends
  `smaller`/`bigger`. Default 22. The window redraws itself at the new size 450 ms after the slider settles (it
  waits while the mouse button is down). The other windows pick up the size when Alo restarts.
- Row: `restart` "Restart Alo now" (quiet, left-aligned) → restart the app.
Card 2, where Alo sits: label `move` "Where Alo sits", then a "screen" box: PAPER, 2 px LINE border, radius 14,
height `int(fs × 11)`, padding 12, a 3 × 3 grid. Eight round arrow buttons (size `int(fs × 2.6)`, white, 1 px
LINE, radius half, INK2 glyph at fs + 4 px; hover AMBER background, INK glyph, AMBER border), each aligned to its
cell's corner/edge; the centre is empty:
`↖` top-left, `↑` top, `↗` top-right, `←` left, `→` right, `↙` bottom-left, `↓` bottom, `↘` bottom-right.
Press → Alo flies to that spot and lives there.

### 15.7 Family (index 3)

Card: **disabled** switches (45 % opacity, not clickable) showing the family's choices:
`ask_before_acting` (`ask_first`), `voice_yes_for_low_risk` (`voice_yes`), `scan_enabled` (`scan`), `scam_cover`
(`cover`), `share_questions` (`share`). Under the card: "🔒  " + `family_note` "Only {helper} can change these."

### 15.8 About (index 4) and the self-test

Card 1, updates: `version` "Version {v}" (bold) · button `check` "Check for updates now" (quiet, left) → text
becomes `checking` "Checking...", and 4 s later back to the version line.
Card 2, check-up: button `self_test` "Check that Alo is working" (**main**, left). Under it a list (spacing 6):
first `testing` "Checking…", then one line per result: a mark (`✓` SAGE or `✗` CARE, bold), two spaces, the check
name in bold. **Failed checks only** get a second line with the plain-text detail, indented 30 px, 4 px below.
Checks, in order (names and details in `selftest.W`, §22.3): Microphone, Hearing (room noise), Speaker, Computer
sound, Internet, Family link, Voice recognition, Alo version (always ✓, detail = version). No AI calls.
Card 3, help from afar: `copy` "Copy details for the family" (quiet) → copies a plain-text report (version,
Windows, language and text size, microphone and inputs, speaker, speed and volume, wake word, help key, interrupt,
chimes, wait) and shows `copied` beside it.

**Reset defaults** (per page): Hearing → `mic_device auto, wake_word true, end_pause 0.8, help_key rctrl,
interrupt true, quiet_hours off`; Speaking → `speaker_device auto, speech_speed 0.9, alo_volume 1.0,
sentence_gap 0.25, chimes true, auto_volume true, night_quieter true`; Looks → `font_size 22`.

Fields the PC may change: `language, wake_word, speech_speed, font_size, chimes, alo_volume, end_pause,
interrupt, auto_volume, help_key, sentence_gap, mic_device, speaker_device, quiet_hours, night_quieter`.

---

## 16. Self-test

Described with the About page in §15.8 (it has no window of its own). The tray's "Check that Alo is working" opens
Settings on About (index 4) and starts it after 200 ms. The family can also start it remotely; then the results go
to their app and nothing is shown.

---

## 17. Voice setup (voice_setup.py, visual part)

A Card, centred on the screen Alo is on when shown. fs = clamp(fs, 18, 30). `lay_out_card(TEXT_W)` → 560 wide.
Window title `title`. Esc or Close closes it (stopping any run).

### 17.1 Layout, top to bottom

1. **Face**: 64 px (cropped) in a 64 × 72 box, top-left aligned, 8 px bottom margin. (Not beside the title: on
   its own row above it.) The nod moves it down 4, 8, 4, 0 px over 240 ms.
2. **Head** (spacing 6): eyebrow (eyebrow role; **always hidden**) and **title** in the **title** role (DISPLAY
   int(fs × 2)), fixed width 480, fixed height = the tallest of all titles it can show. A changed title softens in.
3. **Stage**: a fixed-height block (the tallest screen it ever needs), spacing 16, stretch at the bottom. Children,
   any subset visible:
   - `line`: body, width 480.
   - `phrase`: display role (int(fs × 3.2) serif), no wrap: `phrase` "“Hey Alo”" / "“嘿，阿洛”".
   - `alt`: note, width 480 (zh only text; never shown).
   - `quiet_bar`: LevelLine 6 px, fills over 3 s of room listening (value = i/60).
   - `meter`: LevelLine 8 px, her voice live (every 50 ms).
   - `rings`: TryRings (§17.3).
   - `heard`: rich text, note size, INK2, line-height 150 %, width 480 (see bugs: never ends up visible).
   - `tips`: body, BODY on PAPER2, radius 14, padding 12 16, width 480.
4. 8 px space, then the **button row**: `close` "Close" (soft) · `again` "Try again" (soft) · `stop` "Stop" (quiet)
   · stretch · `go` "Start" (main) · `try_b` "Try it now" (main). An `esc` "Esc to stop" note exists but is always
   hidden. Which are visible:

| Button state | Visible |
|---|---|
| ready | Close, Start |
| busy | Stop (alone, at the left) |
| done (failed) | Close, go relabelled "Try again" (main) |
| done_ok | Close, Try again (soft), Try it now (main) |

The main one gets default/focus (Enter presses it).

### 17.2 Screens

| Screen | Face | Title | Stage shows |
|---|---|---|---|
| ready | idle | `hello` | line `intro`, rings (all waiting, numbered 1–3) |
| room (3 s) | listening | `quiet` | line `quiet_show`, quiet_bar filling (updates every 150 ms) |
| countdown, per try | (unchanged) | `get_ready` 3, 2, 1 (0.5 s each) | phrase, meter, rings |
| listening, per try | listening | `say_now` | phrase, meter, rings (this try pulsing); chime |
| heard / missed | idle + nod / worried | `t_hit` / `t_miss` (0.8 s) | phrase, meter, rings (✓ / ✗) |
| result | idle + nod if ok, else worried | `t_ok` / `t_no` | line = `all` / `some` / `learned` / `none`; rings (if any try ran); tips (if any) |
| no microphone | worried | `t_no` | line `no_mic`, tips `tip_mic` |
| try it now | listening | `say_now` | phrase, meter |
| try result | idle + nod / worried | `try_yes` / `try_no` | nothing if heard; tips `tip_closer` if missed |

Spoken alongside: `quiet_say`, then `noisy_early` if the room is loud, `how_say`, and the result line. Tip choice:
`tip_noisy` if her voice was under 3 × the room; else `tip_closer` if not every try was heard; if nothing worked
and no fix applies, `tip_mic`. At most one tip.

### 17.3 TryRings

Three rings, size 40, gap 14, starting x = 3, y = 5; widget height 50, min width `3 × 60 + 6`.
Ring i rect: `(3 + i × 54, 5, 40, 40)`.
- **wait**: circle inset 2, CREAM fill, 2 px LINE edge; the try number (1-based) centred, bold, INK3, `int(40 × 0.36)` = 14 px.
- **listen**: `glow = 0.5 + 0.5 × |1 − 2·phase|` (phase += 0.06 every 40 ms, a 0.67 s triangle wave). Halo: AMBER
  at alpha `0.28 × glow`, rect grown by `5 × glow`. Then a circle inset 2, CREAM fill, 3 px AMBER edge.
- **hit**: circle inset 2, SAGE_BG fill and edge (2 px); tick SAGE 3 px round: with `k = 40 × 0.16 = 6.4`, points
  centre + (−1.1k, 0), (−0.25k, 0.85k), (1.2k, −0.8k).
- **miss**: CLAY_BG fill and edge; × in CLAY 3 px: centre ± (k, k) both diagonals.

### 17.4 LevelLine (shared)

A rounded bar, height 6 or 8, full width: track LINE (radius h/2); fill AMBER from the left, width
`max(h, width × value)`, drawn only when value > 0.01. Level input is RMS:
`value = max(clamp((20·log10(max(rms, 1e-6)) + 60) / 50, 0, 1), previous × 0.85)` (−60 dB empty, −10 dB full;
rises at once, falls gently). `set_fraction(v)` sets it directly.

---

## 18. First-run waiting window (ui.py `WaitingWindow`)

A normal framed window (always on top), title `setup_title`, icon = face. Background CREAM, FONTS, padding 40,
spacing 16, fixed width 560.
1. Header: face 64 idle + `almost` "Almost ready!" in title role (no wrap).
2. Info (body, width 480): `getting_ready`, then `add_pc` once a code arrives, or `no_internet_yet` on errors.
3. Code box: centred, selectable, Atkinson 700 64 px, letter-spacing 12 px, white background, padding 18,
   radius 22. Before a code: text "··· ···", colour LINE, border 2 px LINE. With a code: "123 456" (space after 3
   digits), colour INK, border 3 px AMBER.
4. `nothing_else` note exists but is hidden.
Polls the server every 3 s; closes itself when the PC is active.

---

## 19. Timings at a glance

| What | Value |
|---|---|
| Hold to talk | 450 ms |
| Drag threshold | 8 px |
| Button face pressed | 93 % |
| Face/state update | 80 ms; label update 150 ms |
| Missed (worried) face | 2 s |
| Blink | every 4.3 s for 160 ms |
| Thinking arc | 50 ms ticks, 12° each |
| Flight | 250–900 ms, 0.6 ms per px |
| Save position | 1.5 s after a move |
| Rescue | every 30 s; 1.5 s after screen changes |
| Card fade in | 180 ms; pill 160 ms; soften 200 ms |
| Pill frame | 33 ms; pill safety off 60 s |
| Confirm timeout | 90 s (worker 100 s) |
| Pointer rings | cleared after 30 s |
| Capture hide | 120 ms settle, max 2 s |
| Follow-up listening | up to 60 s after a spoken answer |
| Settings meter | 50 ms; state 500 ms; redraw after text size 450 ms |
| Tour first show | 6 s after start |
| Pause | 1 h |

---

## 20. Assets to reuse

- `helper/fonts/YoungSerif-Regular.ttf`, `AtkinsonHyperlegible-Regular.ttf`, `AtkinsonHyperlegible-Bold.ttf`,
  `NotoSerifSC-Bold.otf`, and the licences `OFL-YoungSerif.txt`, `OFL-AtkinsonHyperlegible.txt`,
  `OFL-NotoSerifCJK.txt` (ship them with the app).
- `installer/art/alo.ico`: the app/installer icon (use for the Tauri bundle icon).
- `installer/art/wizard-0..3.bmp` (164×314, 205×392, 246×471, 328×628) and `small-0..3.bmp` (55, 69, 83, 110 px
  square): Inno Setup wizard art at 100/125/150/200 % (made by `scripts/installer_art.py`).
- `worker/public/favicon.svg` (flat face), `worker/public/img/alo.svg`, `alo-talking.svg`, `alo-worried.svg`,
  `icon.svg`: generated from mascot.py by `scripts/brand_assets.py`; usable as static references, but the face
  component should be built from §2 so states can switch.
- No other images: the face is the only mascot art. Menu arrows and the × are text glyphs.

---

## 21. Known bugs, jank and TODOs seen in the Python

Fix these in the port rather than copying them (BRAND §4: a window never changes size while open; memory rules:
no jank, no label swaps, rows never grow).

1. **HelpButton label swaps and pill width jumps.** "Ask Alo" → "Done" → "Stop" changes text, colour and pill
   width (the pill is sized to the current text, not the widest). The window size is fixed, so only the pill
   jumps. Suggest a fixed pill width (the widest label) with a cross-fade.
2. **Answer panel resizes all the time.** Width follows the text (380–520), height follows the text, the heard
   line, the status line and the typing row; it grows as a streamed reply arrives and re-places itself each time.
   This breaks the BRAND "never changes size" rule. Also the width is measured at fs + 2 while the text is drawn
   at fs + 1 and the lead at fs + 7 serif, so the measurement is only approximate.
3. **Listening ring barely moves.** `set_level` is fed raw RMS (`ear.level`, typically 0.001–0.1), not the dB
   mapping the pill and LevelLine use. Normalise with the same dB formula.
4. **Sound arcs never show on cards.** The cropped viewBox (14 14 96 96) cuts off ARCS (x < 14), so the listening
   face on every card, the tray and window icons has no arcs. Only the corner button shows them.
5. **Settings nav icons missing.** `PAGES` glyphs are all empty strings: on Windows (icon font present) no icon is
   drawn; elsewhere a dot. The label is still offset as if an icon were there.
6. **Settings dead copy.** Section names (`sec_*`), page subtitles (`*_sub`), switch notes (`wake_note`,
   `interrupt_note`), `setup_note`, `last_setup`, `restart_note`, `preview_note`, `move_note`, `saved`,
   `screen`, `find_mic`/`test_hear` (tooltips only) are defined but never shown. The `section` label style is unused.
7. **Settings full rebuild.** Changing language, text size or Reset tears down and rebuilds the whole window:
   a visible flash and the scroll position resets (the page is kept).
8. **Voice setup: heard lines never visible.** `_show_heard` shows the list, but the step that follows
   immediately calls `_show_only(phrase, meter, rings)`, and the result screen doesn't include `heard`, so the
   "✓ Heard: …" lines never appear. The `alt` line and the eyebrow are never shown; the `esc` hint is always
   hidden. The stage height is measured at width 560, but the labels are 480 wide.
9. **Pill clickable everywhere, and not click-through.** BRAND says clicks pass through the pill; in code the whole
   pill acts as Done/Stop. It also changes width between listen/think (re-centred, so it jumps), and it is not
   excluded from screen capture, so the AI may see "Thinking".
10. **Amber on buttons.** The Settings "where Alo sits" arrows turn AMBER on hover, against BRAND §1.
11. **Off-token menu colours.** Both menus use `#fffaf2`, `#2b2520`, `#e6dccd`, `#ede5d8` instead of CREAM/INK/LINE/PAPER2.
12. **Scam cover headline** is Atkinson bold, not the display serif BRAND asks for titles; it uses the legacy
    `dark` kind name.
13. **ScamWarning dead code**: the `what` argument and the computed `stop` punctuation are discarded; `CARE_LINE` unused.
14. **ConfirmWindow hint** text is set but the hint is always hidden.
15. **`ear_on`** (listening for "Hey Alo") is tracked on the button but never drawn: no visible sign that Alo is
    listening for its name. `style_label`'s line-height variable is dead.
16. **Pause/unpause has no fade**; the button and panel vanish and reappear abruptly.
17. **Tour** steps swap face, title and text with no soften.
18. **Menu vs Settings spots differ**: the right-click "Move Alo" offers 4 corners, Settings offers 8 spots.
19. **Blink is mechanical**: exactly every 4.3 s. Consider jitter (e.g. 3–6 s).
20. **Panel status line has no explicit font family** (inherits FONTS from the card style); fine, but make it explicit.
21. `FACE_BIG` and `FACE_SMALL` tokens are unused.

---

## 22. Strings

### 22.1 Helpers (words.py)

- `LANGS = ("en", "zh")`. Current language starts `"en"`.
- `set_language(lang)`: current = lang if it is in LANGS, else `"en"`. `current()` returns it.
- `t(key, lang=None, **values)`: pick the zh string if `(lang or current) == "zh"`, else en; if values were given,
  fill `{name}` placeholders with Python `str.format` (so `{q}`, `{helper}`, `{what}`, `{who}`, `{text}`, `{advice}`).
  Unknown key = error. Note `pardon_words` is a regex (alternation), not display text.
- `setting(value)`: the family's language choice → `"zh"` for `zh, zh-cn, chinese, mandarin, 中文, 普通话`
  (case-insensitive, trimmed); `"auto"` for `auto`; otherwise `"en"` (older settings said "English").
- `has_chinese(text)`: true if any character is in U+3400–U+9FFF or U+F900–U+FAFF (regex `[㐀-鿿豈-﫿]`).
- `windows_language()`: `"zh"` if the Windows UI language's primary id (`GetUserDefaultUILanguage() & 0x3FF`) is
  0x04 (Chinese), else `"en"`.
- Language policy: the family picks `en`, `zh` or `auto`. On `auto`, Alo's own words follow the language she last
  spoke (a typed question with Chinese characters switches to zh); before she has spoken, the Windows language.
  A language change relabels every window at once (panel, confirm, warning, cover, button tooltip, tray).

The other modules keep their own small two-language tables with a local `w(key, lang, **values)` helper of the
same shape (index 1 for zh, else 0; `str.format` when values are given). `scam_cover.cover_text(key, lang, **kw)`
falls back to English for an unknown language or key.

### 22.2 words.py `WORDS`, complete (88 keys)

Generated from the Python with `json.dumps(ensure_ascii=False)`; strings are exact.

```json
{
  "en": {
    "alo": "Alo",
    "ask_alo": "Ask Alo",
    "stop": "Stop",
    "done_talking": "Done",
    "tooltip": "Click Alo, or say “Hey Alo”, to ask for help",
    "type_here": "Or type your question here...",
    "ask": "Ask",
    "again": "Say it again",
    "call": "Call {helper}",
    "close": "Close",
    "greet": "Yes? What can I help with?",
    "greet_panel": "Yes? What can I help with?\nTell me, or type below.",
    "listening": "Listening...",
    "looking": "Looking at your screen...",
    "stopped": "Stopped.",
    "stopped_say": "Okay, I've stopped.",
    "still_listening": "Still listening, if there's anything else...",
    "listening_now": "Listening... go ahead.",
    "you_said": "“{q}”",
    "ask_another": "Ask another",
    "pill_listen": "Listening",
    "pill_hold": "Listening · let go when done",
    "pill_think": "Thinking",
    "did_you_say": "I'm not sure I heard that right. Did you say: {q}?",
    "say_again": "Sorry. Please tell me again.",
    "pardon_words": "pardon|what|sorry\\?|say (?:that|it) again|come again|repeat that|i didn't (?:hear|catch) (?:that|you)",
    "working_1": "Still working on it.",
    "working_2": "Nearly there.",
    "working_3": "Just a moment more.",
    "mic_silent": "I can't hear anything from the microphone. Is it plugged in and switched on?",
    "no_mic": "I can't find a microphone. You can still type to me below.",
    "mic_unmuted": "Your microphone was muted, so I turned it on.",
    "mic_muted": "Your microphone is muted, so I can't hear you.",
    "sound_fixed": "Your sound was off, so I turned it up so you can hear me.",
    "sound_off": "Your computer's sound is off, so you won't hear me. Click the speaker by the clock to turn it on.",
    "settings": "Settings",
    "msg_from": "A message from {who}: {text}",
    "slower_ok": "Okay, I'll talk more slowly.",
    "faster_ok": "Okay, I'll talk a bit faster.",
    "louder_ok": "Okay, is this better?",
    "quieter_ok": "Okay, I'll speak more softly.",
    "paused": "I'll take a break for an hour. Click the little face by the clock if you need me.",
    "self_test_bad": "Something isn't right: {what}. I've let {helper} know.",
    "move_alo": "Move Alo",
    "hide_hour": "Hide for an hour",
    "test_sound": "Play a test sound",
    "test_hello": "Hello! This is how I sound.",
    "didnt_catch": "I didn't catch that. Type it below, or click me and try again.",
    "you_asked": "You asked: “{q}”",
    "doing": "Doing this now: {what}",
    "here": "Here",
    "shall_i_title": "Shall I do this for you?",
    "shall_i": "Shall I {what}? Say yes, or press Yes.",
    "shall_i_press": "Shall I {what}? Press Yes or No.",
    "now_ill": "Now I'll {what}.",
    "looking_say": "Let me have a look.",
    "yes": "Yes, do it",
    "no": "No, thanks",
    "say_yes": "You can also just say \"yes\" or \"no\".",
    "press": "Please press a button.",
    "scam_title": "Careful: this looks like a scam",
    "scam_rules": "Don't call or pay anyone. I've told {helper}.",
    "scam_say": "Careful. This looks like a scam. {advice} Don't call any numbers. I've told {helper}.",
    "ok_understand": "OK, I understand",
    "cant_help": "I'm sorry, I can't help with that one. I've let {helper} know.",
    "no_idea": "Sorry, I didn't manage to work that out.",
    "too_many": "This is taking me too many steps. I've asked {helper} to take a look.",
    "offline": "I can't reach the internet right now. Please check the Wi-Fi, or call {helper}.",
    "disconnected": "I've been disconnected. Please tell {helper}.",
    "offline_back": "The internet had dropped for a moment, but it's back now. Please ask me again.",
    "offline_wifi_off": "The internet isn't working because the Wi-Fi is turned off. Click the Wi-Fi symbol at the bottom right, next to the clock, then click Wi-Fi so it turns blue. I'll carry on when it's back.",
    "offline_not_connected": "The computer isn't joined to your Wi-Fi. Click the Wi-Fi symbol at the bottom right, next to the clock, and choose your home network. I'll carry on when it's back.",
    "offline_no_internet": "The computer is on the Wi-Fi, but the internet isn't coming through. Please switch the internet box off at the wall, wait ten seconds, and switch it back on. It takes a couple of minutes. I'll carry on when it's back.",
    "offline_cable": "I can't reach the internet. Please check the cable going into the computer, or switch the internet box off and on again. I'll carry on when it's back.",
    "offline_resumed": "The internet is back. Now, about your question.",
    "daily_cap": "I've done a lot of helping today. Please call {helper} for now.",
    "busy": "I'm a bit busy. Please try again in a minute.",
    "error_mine": "Something went wrong on my side. Please try again, or call {helper}.",
    "error": "Something went wrong. Please try again, or call {helper}.",
    "sent_helper": "I've sent {helper} a message. They'll be in touch soon.",
    "send_failed": "I couldn't send a message. Please phone {helper}.",
    "hello_first": "All set! I'm Alo. I'll be down here in the corner. Click me, or say hey Alo, any time you'd like a hand.",
    "setup_title": "Alo setup",
    "almost": "Almost ready!",
    "getting_ready": "Getting ready...",
    "no_internet_yet": "I can't reach the internet yet. Please check the Wi-Fi is on. I'll keep trying.",
    "add_pc": "Ask your family helper to open the Alo app, press “Add a PC” and type in this number:",
    "nothing_else": "You don't need to do anything else. This window closes by itself."
  },
  "zh": {
    "alo": "阿洛",
    "ask_alo": "问阿洛",
    "stop": "停下",
    "done_talking": "说完了",
    "tooltip": "点一下阿洛，或者说“嘿，阿洛”，就可以提问",
    "type_here": "也可以在这里打字提问...",
    "ask": "提问",
    "again": "再说一遍",
    "call": "找{helper}",
    "close": "关闭",
    "greet": "我在。要帮你做什么？",
    "greet_panel": "我在。要帮你做什么？\n直接说，或者在下面打字。",
    "listening": "在听...",
    "looking": "正在看你的屏幕...",
    "stopped": "停下了。",
    "stopped_say": "好的，我停下了。",
    "still_listening": "我还在听，还有别的吗……",
    "listening_now": "我在听，您说吧……",
    "you_said": "“{q}”",
    "ask_another": "再问一个",
    "pill_listen": "在听",
    "pill_hold": "在听 · 说完松开",
    "pill_think": "想一想",
    "did_you_say": "我不太确定听清了。您是说：{q}？",
    "say_again": "不好意思，请再说一遍。",
    "pardon_words": "什么|再说一遍|没听清|你说什么|啥",
    "working_1": "还在弄，请稍等。",
    "working_2": "快好了。",
    "working_3": "再等一下下。",
    "mic_silent": "我听不到麦克风的声音。请看看麦克风有没有插好、打开。",
    "no_mic": "我找不到麦克风。您还可以在下面打字问我。",
    "mic_unmuted": "您的麦克风被静音了，我把它打开了。",
    "mic_muted": "您的麦克风静音了，我听不到您说话。",
    "sound_fixed": "电脑的声音关了，我把它调大了，这样您能听到我。",
    "sound_off": "电脑的声音关了，您听不到我说话。请点时钟旁边的小喇叭打开声音。",
    "settings": "设置",
    "msg_from": "{who}发来一条消息：{text}",
    "slower_ok": "好的，我说慢一点。",
    "faster_ok": "好的，我说快一点。",
    "louder_ok": "好的，这样好些吗？",
    "quieter_ok": "好的，我小声一点。",
    "paused": "我休息一个小时。需要我的话，点时钟旁边的小脸。",
    "self_test_bad": "有点问题：{what}。我已经告诉{helper}了。",
    "move_alo": "移动阿洛",
    "hide_hour": "隐藏一小时",
    "test_sound": "播放测试声音",
    "test_hello": "您好！这是我的声音。",
    "didnt_catch": "我没听清楚。可以在下面打字，或者点我再说一次。",
    "you_asked": "你问：“{q}”",
    "doing": "正在做：{what}",
    "here": "这里",
    "shall_i_title": "要我帮你做吗？",
    "shall_i": "要我帮你{what}吗？说“好”，或者按“好，帮我做”。",
    "shall_i_press": "要我帮你{what}吗？请按“好”或“不用”。",
    "now_ill": "现在我来{what}。",
    "looking_say": "我看一下。",
    "yes": "好，帮我做",
    "no": "不用了",
    "say_yes": "也可以直接说“好”或者“不要”。",
    "press": "请按一个按钮。",
    "scam_title": "小心：这看起来是骗局",
    "scam_rules": "不要打电话，不要付钱。我已经告诉{helper}了。",
    "scam_say": "小心，这看起来是骗局。{advice}不要打上面的电话。我已经告诉{helper}了。",
    "ok_understand": "好的，我知道了",
    "cant_help": "对不起，这个我帮不了。我已经告诉{helper}了。",
    "no_idea": "对不起，这个我没弄明白。",
    "too_many": "这件事步骤太多了。我已经请{helper}来看看。",
    "offline": "我现在连不上网。请看看无线网，或者打电话给{helper}。",
    "disconnected": "我的连接断了。请告诉{helper}。",
    "offline_back": "刚才断了一下网，现在好了。请再问我一次。",
    "offline_wifi_off": "连不上网，因为无线网关掉了。请点右下角时钟旁边的无线网图标，再点一下“WLAN”，让它变成蓝色。网好了我就接着帮您。",
    "offline_not_connected": "电脑没有连上您家的无线网。请点右下角时钟旁边的无线网图标，选您家的网络。网好了我就接着帮您。",
    "offline_no_internet": "电脑连着无线网，但是网络不通。请把路由器（上网的小盒子）的电源拔掉，等十秒钟再插上。要等两三分钟。网好了我就接着帮您。",
    "offline_cable": "我连不上网。请看看电脑后面的网线有没有插好，或者把路由器关掉再打开。网好了我就接着帮您。",
    "offline_resumed": "网好了。我们接着说您刚才的问题。",
    "daily_cap": "今天我已经帮了很多忙了。现在请先打电话给{helper}。",
    "busy": "我有点忙。请过一分钟再试。",
    "error_mine": "我这边出了点问题。请再试一次，或者打电话给{helper}。",
    "error": "出了点问题。请再试一次，或者打电话给{helper}。",
    "sent_helper": "我已经给{helper}发了消息，他们很快会联系你。",
    "send_failed": "消息发不出去。请打电话给{helper}。",
    "hello_first": "好了！我是阿洛，我就在屏幕右下角。需要帮忙的时候，点我一下，或者说“嘿，阿洛”。",
    "setup_title": "阿洛设置",
    "almost": "马上就好！",
    "getting_ready": "正在准备...",
    "no_internet_yet": "我还连不上网。请看看无线网有没有打开，我会一直再试。",
    "add_pc": "请你的家人打开阿洛的应用，按“添加电脑”，然后输入这个号码：",
    "nothing_else": "你什么都不用做。这个窗口会自己关掉。"
  }
}
```

### 22.3 The other modules' tables, complete

Keys are used as given in the sections above. `tour.STEPS` is a list of `[face, [title_en, title_zh], [text_en, text_zh]]`; `HELP_KEYS` and `LANGUAGES` are `[value, en_label, zh_label]`.

#### `tray.W`

```json
{
  "en": {
    "tip": "Alo: click to ask for help",
    "ask": "Ask Alo",
    "settings": "Settings…",
    "voice": "Set up my voice…",
    "test": "Check that Alo is working",
    "pause": "Pause for an hour",
    "resume": "Come back now",
    "tour": "Show me how Alo works"
  },
  "zh": {
    "tip": "阿洛：点一下就可以提问",
    "ask": "问阿洛",
    "settings": "设置……",
    "voice": "设置我的声音……",
    "test": "检查阿洛是否正常",
    "pause": "暂停一小时",
    "resume": "现在回来",
    "tour": "告诉我怎么用阿洛"
  }
}
```

#### `tour.STEPS`

```json
[
  [
    "idle",
    [
      "Hello! I'm Alo.",
      "您好！我是阿洛。"
    ],
    [
      "I live in the corner of your screen. I can see what's on it, explain it, and help you do things.",
      "我住在屏幕的角落里。我能看到屏幕上的东西，给您讲解，还能帮您做事。"
    ]
  ],
  [
    "listening",
    [
      "Ask me anything",
      "有问题就问我"
    ],
    [
      "Click me, or say “Hey Alo”, then ask. For example: “How do I make the writing bigger?”",
      "点一下我，或者说“嘿，阿洛”，然后提问。比如：“怎么把字变大？”"
    ]
  ],
  [
    "talking",
    [
      "I always ask first",
      "我做事前一定先问"
    ],
    [
      "Before I click or type anything for you, I'll ask. Say “stop” any time and I'll stop.",
      "帮您点或打字之前，我都会先问您。随时说“停”，我就停下来。"
    ]
  ],
  [
    "idle",
    [
      "Right-click me for settings",
      "右键点我可以打开设置"
    ],
    [
      "You can move me, make the text bigger, or change how I sound. Shall we check I can hear you?",
      "可以移动我、把字变大，或者改我的声音。要不要试试我能不能听到您？"
    ]
  ]
]
```

#### `tour.W`

```json
{
  "en": {
    "next": "Next",
    "skip": "Skip",
    "voice": "Yes, set up my voice",
    "later": "Maybe later"
  },
  "zh": {
    "next": "下一步",
    "skip": "跳过",
    "voice": "好，设置我的声音",
    "later": "以后再说"
  }
}
```

#### `settings_window.HELP_KEYS`

```json
[
  [
    "off",
    "Off",
    "关闭"
  ],
  [
    "rctrl",
    "Right Ctrl (hold to talk)",
    "右边的 Ctrl（按住说话）"
  ],
  [
    "f9",
    "F9",
    "F9"
  ],
  [
    "f8",
    "F8",
    "F8"
  ],
  [
    "pause",
    "Pause key",
    "Pause 键"
  ],
  [
    "media",
    "Play/Pause button (or a Bluetooth help button)",
    "播放/暂停键（或蓝牙求助按钮）"
  ]
]
```

#### `settings_window.LANGUAGES`

```json
[
  [
    "en",
    "English",
    "English"
  ],
  [
    "zh",
    "中文 (普通话)",
    "中文（普通话）"
  ],
  [
    "auto",
    "Whichever I speak",
    "我说哪种就用哪种"
  ]
]
```

#### `settings_window.PAGE_KEYS`

```json
{
  "hearing": [
    "mic_device",
    "wake_word",
    "end_pause",
    "help_key",
    "interrupt",
    "quiet_hours"
  ],
  "speaking": [
    "speaker_device",
    "speech_speed",
    "alo_volume",
    "sentence_gap",
    "chimes",
    "auto_volume",
    "night_quieter"
  ],
  "looks": [
    "font_size"
  ]
}
```

#### `settings_window.L`

```json
{
  "en": {
    "title": "Alo settings",
    "settings": "Settings",
    "hearing": "Hearing",
    "speaking": "Speaking",
    "looks": "Looks",
    "family": "Family",
    "about": "About",
    "hearing_sub": "How Alo hears you, and when it listens.",
    "speaking_sub": "How Alo sounds when it talks to you.",
    "looks_sub": "Language, text size, and where Alo sits.",
    "family_sub": "Safety settings, looked after by your family.",
    "about_sub": "This copy of Alo, and help for your family.",
    "saved": "Saved as you go",
    "sec_mic": "Microphone",
    "sec_voice": "Your voice",
    "sec_listen": "Listening",
    "sec_speaker": "Speaker",
    "sec_sound": "How Alo sounds",
    "sec_extras": "Sounds",
    "sec_text": "Language and text",
    "sec_place": "Where Alo sits",
    "sec_safety": "Safety · family only",
    "sec_updates": "Updates",
    "sec_check": "Check-up",
    "sec_help": "Help from afar",
    "test": "Test",
    "find": "Find again",
    "mic": "Microphone",
    "auto_mic": "Automatic (recommended)",
    "using": "Now using: {d}",
    "none": "no microphone found",
    "input_n": "input {n}",
    "state_ok": "Hearing you fine",
    "state_silent": "No sound coming in",
    "state_no_microphone": "No microphone found",
    "state_starting": "Starting…",
    "level": "Speak and watch the bar move",
    "find_mic": "Find the best microphone again",
    "test_hear": "Say something to test",
    "heard": "I heard: “{q}”",
    "heard_nothing": "I didn't hear anything. Try speaking a little louder.",
    "listening": "Listening… say something now.",
    "wake": "Listen for “Hey Alo”",
    "wake_note": "Alo only listens for its name. Nothing leaves the computer until you call it.",
    "end_pause": "Wait after I stop talking",
    "quick": "Quick",
    "patient": "Patient",
    "help_key": "Help key",
    "interrupt": "Let me interrupt Alo",
    "interrupt_note": "Say “stop”, or just ask something else.",
    "speaker": "Speaker",
    "auto_speaker": "Automatic (follows headphones)",
    "speed": "Speed",
    "slower": "Slower",
    "faster": "Faster",
    "volume": "Volume",
    "quieter": "Quieter",
    "louder": "Louder",
    "gap": "Pause between sentences",
    "short": "Short",
    "long": "Long",
    "chimes": "Little sounds when Alo listens",
    "auto_volume": "Alo may turn the sound on",
    "preview_note": "Let go of a slider to hear how it sounds.",
    "text_size": "Text size",
    "smaller": "Smaller",
    "bigger": "Bigger",
    "language": "Language",
    "move": "Where Alo sits",
    "move_note": "Press a spot and Alo flies there.",
    "screen": "Your screen",
    "restart_note": "This window changes size now. The bubble changes when Alo restarts.",
    "restart": "Restart Alo now",
    "family_note": "Only {helper} can change these.",
    "ask_first": "Ask before doing things on the computer",
    "voice_yes": "A spoken “yes” is enough for small things",
    "scan": "Watch the screen for scams",
    "share": "Share questions with the family",
    "version": "Version {v}",
    "check": "Check for updates now",
    "checking": "Checking...",
    "seconds": "{n} s",
    "updates_note": "Alo updates itself quietly when the computer is idle.",
    "copy": "Copy details for the family",
    "copied": "Copied. Paste it into a message.",
    "copy_note": "Version, microphone and speaker details, to paste into a message if something isn't working. No passwords or personal details.",
    "on": "On",
    "off": "Off",
    "setup_voice": "Set up my voice",
    "setup_again": "Set up again",
    "setup_note": "Say “Hey Alo” three times so Alo learns your voice and your room.",
    "quiet_hours": "Quiet hours",
    "from": "From",
    "to": "to",
    "night": "Softer at night",
    "cover": "Cover fake virus warnings",
    "reset": "Reset this page",
    "self_test": "Check that Alo is working",
    "testing": "Checking…"
  },
  "zh": {
    "title": "阿洛设置",
    "settings": "设置",
    "hearing": "听",
    "speaking": "说话",
    "looks": "外观",
    "family": "家人",
    "about": "关于",
    "hearing_sub": "阿洛怎么听您说话，什么时候听。",
    "speaking_sub": "阿洛跟您说话时的声音。",
    "looks_sub": "语言、字的大小和阿洛的位置。",
    "family_sub": "安全设置，由家人管理。",
    "about_sub": "这台电脑上的阿洛，以及给家人的帮助。",
    "saved": "改动会马上保存",
    "sec_mic": "麦克风",
    "sec_voice": "您的声音",
    "sec_listen": "听",
    "sec_speaker": "扬声器",
    "sec_sound": "阿洛的声音",
    "sec_extras": "提示音",
    "sec_text": "语言和文字",
    "sec_place": "阿洛的位置",
    "sec_safety": "安全 · 只有家人能改",
    "sec_updates": "更新",
    "sec_check": "检查",
    "sec_help": "远程帮忙",
    "test": "试一试",
    "find": "重新找",
    "mic": "麦克风",
    "auto_mic": "自动（推荐）",
    "using": "正在使用：{d}",
    "none": "没有找到麦克风",
    "input_n": "第 {n} 路输入",
    "state_ok": "听得到",
    "state_silent": "没有声音进来",
    "state_no_microphone": "没有找到麦克风",
    "state_starting": "正在启动……",
    "level": "说句话，看这条会不会动",
    "find_mic": "重新找最好的麦克风",
    "test_hear": "说句话试一试",
    "heard": "我听到：“{q}”",
    "heard_nothing": "我什么都没听到。请大声一点再试试。",
    "listening": "在听……请现在说话。",
    "wake": "听“嘿，阿洛”",
    "wake_note": "阿洛只听自己的名字。您叫它之前，什么都不会传出电脑。",
    "end_pause": "我说完后等多久",
    "quick": "快",
    "patient": "耐心",
    "help_key": "求助键",
    "interrupt": "允许我打断阿洛",
    "interrupt_note": "说“停”，或者直接问别的。",
    "speaker": "扬声器",
    "auto_speaker": "自动（跟随耳机）",
    "speed": "语速",
    "slower": "慢",
    "faster": "快",
    "volume": "音量",
    "quieter": "小声",
    "louder": "大声",
    "gap": "句间停顿",
    "short": "短",
    "long": "长",
    "chimes": "听的时候有提示音",
    "auto_volume": "阿洛可以把声音打开",
    "preview_note": "松开滑块，就能听到效果。",
    "text_size": "字的大小",
    "smaller": "小",
    "bigger": "大",
    "language": "语言",
    "move": "阿洛的位置",
    "move_note": "点一个位置，阿洛就会飞过去。",
    "screen": "您的屏幕",
    "restart_note": "这个窗口马上会变。对话框在阿洛重启后才会变。",
    "restart": "现在重启阿洛",
    "family_note": "只有{helper}能改这些。",
    "ask_first": "在电脑上做事之前先问",
    "voice_yes": "小事说“好”就可以",
    "scan": "帮忙留意屏幕上的骗局",
    "share": "把问题分享给家人",
    "version": "版本 {v}",
    "check": "现在检查更新",
    "checking": "正在检查……",
    "seconds": "{n} 秒",
    "updates_note": "电脑空闲时，阿洛会悄悄自动更新。",
    "copy": "复制详细信息给家人",
    "copied": "已复制，可以粘贴到消息里。",
    "copy_note": "版本、麦克风和扬声器的信息，出问题时可以粘贴给家人。不含密码或个人信息。",
    "on": "开",
    "off": "关",
    "setup_voice": "设置我的声音",
    "setup_again": "重新设置",
    "setup_note": "说三次“嘿，阿洛”，让阿洛熟悉您的声音和房间。",
    "quiet_hours": "安静时段",
    "from": "从",
    "to": "到",
    "night": "晚上小声一点",
    "cover": "挡住假的病毒警告",
    "reset": "恢复这一页的默认设置",
    "self_test": "检查阿洛是否正常",
    "testing": "正在检查……"
  }
}
```

#### `voice_setup.W`

```json
{
  "en": {
    "title": "Set up my voice",
    "eyebrow": "Voice setup · about a minute",
    "hello": "Let’s make sure I can hear you.",
    "intro": "You’ll say my name three times.",
    "room": "First, the room",
    "listening": "listening",
    "t_hit": "Heard it",
    "t_miss": "Missed that one",
    "t_ok": "Got it.",
    "t_no": "Not quite yet.",
    "t_try": "Your turn",
    "esc": "Esc to stop",
    "start": "Start",
    "again": "Try again",
    "close": "Close",
    "stop": "Stop",
    "try_now": "Try it now",
    "quiet": "Please stay quiet…",
    "quiet_say": "Please stay quiet for a few seconds.",
    "quiet_show": "Just a moment.",
    "noisy_early": "It's a little noisy in here. Turning the TV down will help.",
    "get_ready": "Get ready… {n}",
    "get_ready_note": "Wait for the ding.",
    "say_now": "Say it now",
    "how_say": "When you hear the ding, say my name.",
    "try_n": "Try {n} of {total}",
    "phrase": "“Hey Alo”",
    "alt": "",
    "heard_q": "Heard: “{q}”",
    "nothing": "Didn't hear anything",
    "all": "I heard you every time.",
    "some": "I heard you {n} of {total} times.",
    "learned": "I’ve learned how you say my name.",
    "none": "I couldn’t hear my name.",
    "tip_closer": "Sit a little closer and say it a bit louder.",
    "tip_mic": "Ask your family to check the microphone.",
    "tip_noisy": "Turn the TV down, then try again.",
    "tip_try": "Now try it for real: press “Try it now” and say its name.",
    "no_mic": "No microphone is working, so Alo can't hear you yet.",
    "try_listen": "Say “Hey Alo” now",
    "try_yes": "I heard you!",
    "try_no": "I missed that one.",
    "last": "Last setup: heard {hits} of {total}, {day}"
  },
  "zh": {
    "title": "设置我的声音",
    "eyebrow": "设置声音 · 大约一分钟",
    "hello": "我们来确认我能听到您。",
    "intro": "请您叫我的名字三次。",
    "room": "先听听房间",
    "listening": "正在听",
    "t_hit": "听到了",
    "t_miss": "这次没听到",
    "t_ok": "记住了。",
    "t_no": "还没听清。",
    "t_try": "试一试",
    "esc": "按 Esc 停止",
    "start": "开始",
    "again": "再试一次",
    "close": "关闭",
    "stop": "停止",
    "try_now": "现在试试",
    "quiet": "请保持安静……",
    "quiet_say": "请安静几秒钟。",
    "quiet_show": "稍等一下。",
    "noisy_early": "房间有点吵，把电视关小一点会更好。",
    "get_ready": "准备……{n}",
    "get_ready_note": "等叮的一声。",
    "say_now": "现在请说",
    "how_say": "听到叮的一声，就叫我的名字。",
    "try_n": "第 {n} 次，共 {total} 次",
    "phrase": "“嘿，阿洛”",
    "alt": "也可以说 “Hey Alo”",
    "heard_q": "听到：“{q}”",
    "nothing": "没听到声音",
    "all": "每次都听到了。",
    "some": "听到了 {n} 次，共 {total} 次。",
    "learned": "我记住您是怎么叫我的了。",
    "none": "我没听到自己的名字。",
    "tip_closer": "坐近一点，大声一点。",
    "tip_mic": "请家人帮忙看看麦克风。",
    "tip_noisy": "把电视关小一点，再试一次。",
    "tip_try": "现在来真的试一次：按“现在试试”，然后叫它的名字。",
    "no_mic": "麦克风不能用，阿洛还听不到您。",
    "try_listen": "现在请说“嘿，阿洛”",
    "try_yes": "我听到了！",
    "try_no": "这次没听到。",
    "last": "上次设置：听到 {hits}/{total}，{day}"
  }
}
```

#### `scam_cover.WORDS`

```json
{
  "en": {
    "headline": "This is a fake warning. Your computer is fine.",
    "line": "Don't call any number on it, and don't let anyone into your computer.",
    "close": "Close this page for me",
    "call": "Call {helper}",
    "dismiss": "It's fine, show me the screen"
  },
  "zh": {
    "headline": "这是假的警告，您的电脑没事。",
    "line": "上面的电话一个都别打，也别让任何人远程进您的电脑。",
    "close": "帮我关掉这个网页",
    "call": "给{helper}打电话",
    "dismiss": "没事，让我看看屏幕"
  }
}
```

#### `selftest.W`

```json
{
  "en": {
    "mic": "Microphone",
    "hearing": "Hearing",
    "speaker": "Speaker",
    "sound": "Computer sound",
    "internet": "Internet",
    "server": "Family link",
    "voice": "Voice recognition",
    "version": "Alo version",
    "mic_ok": "Using {d}.",
    "mic_none": "No microphone found. Plug one in.",
    "mic_silent": "{d} sends no sound. Is it switched on?",
    "quiet_room": "The room is quiet enough to hear you.",
    "noisy_room": "The room is noisy (TV or music?). Alo may miss its name.",
    "spk_ok": "{n} speaker(s) found.",
    "spk_none": "No speaker found.",
    "sound_ok": "Sound is on ({v}%).",
    "sound_muted": "Sound is muted.",
    "sound_low": "Sound is very low ({v}%).",
    "sound_unknown": "Couldn't check.",
    "net_ok": "Connected.",
    "net_down": "No internet connection.",
    "srv_ok": "Connected to the family.",
    "srv_down": "Can't reach the family's server.",
    "srv_unpaired": "Not set up with a family yet.",
    "voice_ok": "Ready.",
    "voice_off": "Not loaded. Typing still works."
  },
  "zh": {
    "mic": "麦克风",
    "hearing": "听力",
    "speaker": "扬声器",
    "sound": "电脑声音",
    "internet": "网络",
    "server": "家人连接",
    "voice": "语音识别",
    "version": "阿洛版本",
    "mic_ok": "正在用 {d}。",
    "mic_none": "没有找到麦克风，请插上一个。",
    "mic_silent": "{d} 没有声音进来。开了吗？",
    "quiet_room": "房间够安静，听得清。",
    "noisy_room": "房间有点吵（电视或音乐？），阿洛可能听不到名字。",
    "spk_ok": "找到 {n} 个扬声器。",
    "spk_none": "没有找到扬声器。",
    "sound_ok": "声音开着（{v}%）。",
    "sound_muted": "声音被静音了。",
    "sound_low": "声音很小（{v}%）。",
    "sound_unknown": "没法检查。",
    "net_ok": "已连接。",
    "net_down": "没有网络连接。",
    "srv_ok": "已经和家人连上了。",
    "srv_down": "连不上家人的服务器。",
    "srv_unpaired": "还没有和家人连接。",
    "voice_ok": "准备好了。",
    "voice_off": "没有加载，打字还可以用。"
  }
}
```

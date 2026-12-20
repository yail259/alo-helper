# Alo brand and layout guide

Alo's users are older people, often reading Chinese or English at a large text size, sometimes
anxious about the computer. Every window should feel like a note from a friend: warm, calm, one
clear thing to do. This guide is the rule book for every window the PC app draws. The tokens below
live in `helper/ui.py`; use them rather than typing numbers.

Re-render every screen in both languages with `scripts/screens.py` (see the end) and look at the
contact sheets before shipping any UI change.

## 1. Colour

| Token | Hex | Use |
|---|---|---|
| `CREAM` | `#fffdf9` | every card's background |
| `PAPER` | `#f6f1ea` | the Settings sidebar, dropdowns, the typing box |
| `PAPER2` | `#f3ede4` | quiet pill buttons, tip boxes |
| `LINE` | `#efe7dc` | hairlines, empty rings and tracks |
| `INK` | `#1f1a16` | titles; **the one button to press** |
| `BODY` | `#4a423b` | reading text |
| `INK2` / `INK3` | `#6e655c` / `#8a7f74` | notes / small-caps labels and eyebrows |
| `AMBER` | `#f2a33a` | **Alo's own colour**: its face, listening, the level line. Not buttons |
| `SAGE` on `SAGE_BG` | `#4f8a62` on `#e3efe6` | heard, worked, switched on |
| `CLAY` on `CLAY_BG` | `#b9664d` on `#f6e6df` | missed (soft, never alarm red) |
| `CARE` | `#b8432a` | scam warnings only |

- **One ink button per card.** Everything else is words (`soft`) or a calm paper pill (`quiet`).
- Amber means "Alo is here / listening". Keeping it off buttons is what makes it feel special.
  The only amber button is on the dark scam cover, where ink wouldn't show.

## 2. Type

Two faces, both shipped with Alo in `helper/fonts` (SIL Open Font License), loaded by `load_fonts()`:

- **Young Serif** (`DISPLAY`): thick, bookish, warm. Titles, the phrase to say, an answer's first
  sentence. Chinese: **Noto Serif SC Bold**.
- **Atkinson Hyperlegible** (`FONTS`): drawn by the Braille Institute for low vision. Everything she
  reads. Chinese falls back to Microsoft YaHei UI.

Not the "premium" thin serifs (Instrument Serif and friends): they read as generic and thin out at
small sizes. One base size, `fs` = her chosen text size, steps through `type_size(role, fs)`:

| Role | Size | Face | Use |
|---|---|---|---|
| `display` | fs × 3.2 | serif | the one thing to say aloud ("Hey Alo") |
| `title` | fs × 2 | serif | a card's title; Settings page names |
| `headline` | fs × 1.45 | serif | confirm and warning titles |
| `body` | fs | reading, `BODY` | everything she reads |
| `note` | fs − 3 | reading, `INK2` | hints, what Alo heard |
| `eyebrow` | fs − 4 | reading bold, `INK3` | "Try 2 of 3 · listening", section names |

- Only eyebrows and buttons are bold. Serif is never bold-ified; it is heavy already.
- No italics (Chinese has none).

**The minimum rule.** Nothing on screen is smaller than her text size (Settings controls: one step
smaller, never less). No explanations under things, no subtitles, no footers, no hints Alo also
says out loud. If a line only explains, cut it. One short sentence beats two.

## 3. Space

An 8 px grid. The tokens:

| Token | Value | Use |
|---|---|---|
| `PAD` | 40 | inside every card, all round (36 at the top) |
| `GAP` | 16 | between blocks of a card (header, words, meter, buttons) |
| `BTN_GAP` | 8 | between buttons in a row |
| `FACE` | 64 | Alo's face beside a card's title |
| `TEXT_W` | 480 | how wide the words run (about 36 Chinese characters) |

`lay_out_card(card, width)` applies `PAD`, `GAP` and the width to any `Card` in one call.

## 4. The card

Every window except Settings and the full-screen scam cover is a `Card`: cream, 20 px corners, a wide soft
shadow, fading in over 180 ms, draggable by its background. Laid out top to bottom:

1. **Header**: `card_header(face, title)`: Alo's face (64 px, its expression matching the moment)
   beside the title, centred on the face.
2. **Words**: body text on the same left edge as the face. Never indented under the title, never
   centred. A wrapped label gets a fixed width so it gets its full height (otherwise Qt clips it).
3. **Live things**: meters, rings, progress, under the words, same left edge.
4. **Buttons**: `button_row(...)`: one row at the bottom. Quiet choices (words) on the left, the one
   ink pill alone on the right, each at its natural width (`_button(text, kind, fs)`, height fs × 2.5).

**A window never changes size while it is open.** Work out its tallest state (the longest result,
every tip showing) when it is built, fix that height, and let shorter states leave space at the
bottom of the middle area, above the buttons. Buttons never move. A window that grows and shrinks
as she uses it looks cheap and makes the button she was about to press jump away.

One alignment: **everything starts at the left edge.** The only centred screen is the full-screen
scam cover, which is a poster, not a card.

## 5. Buttons

| Kind | Look | Use |
|---|---|---|
| `main` | ink pill, cream words | the one thing to do next |
| `soft` | words only, paper on hover | Close, Skip, Try again, Say it again |
| `quiet` | paper pill | Stop; Call Sam; small actions in Settings |
| `care` | terracotta pill | "OK, I understand" on a scam warning |
| `amber` | amber pill | the main button on the dark scam cover only |

- A button that can't be pressed looks switched off (faded paper, arrow pointer). Prefer hiding it.
- While something is happening there is **one** button: Stop. Never leave a Start button showing.
- Labels are verbs she would say: "Try it now", "Close", not "OK" / "Done" / "Submit".

## 6. Alo's face

| Expression | When |
|---|---|
| `idle` (smile) | resting, success, welcome |
| `listening` (eyes open) | listening, waiting for her |
| `talking` | asking or explaining |
| `worried` | a miss, a problem, a scam |

A little nod (the face dips 8 px and back) marks success. The face is the only mascot art; no
other illustrations.

## 7. Words

- Short sentences. One idea each. Say what to do, not what went wrong inside the computer.
- Chinese: polite 您, full-width punctuation, the Chinese ellipsis "……", no mixed half-width commas.
- Every string exists in English and Chinese, side by side in the module's word table.
- Never repeat the same advice twice on one card.

## 8. Motion

Small and slow. Cards fade in (`fade_in`), a changed title or face softens in (`soften`), a pulse
for "listening" (1 s cycle), a nod for success, the level line falling gently.
No bouncing windows, no shaking, no flashing.

### The listening pill

While Alo listens or thinks, a dark pill sits at the bottom centre of the screen Alo is on: the amber
dot breathing, one word ("Listening", or "Listening · let go when done" while the help key is held,
"Thinking"), and her voice as amber bars. Clicks pass through it. It goes the moment the answer shows.

The help key (Right Ctrl by default: on every keyboard, and it does nothing on its own) works like a
walkie-talkie: hold it and talk, let go to send; a quick tap listens until
she stops talking.

## 9. Checklist before shipping a window

- [ ] Uses `lay_out_card`, `card_header`, `button_row`, `text_label`; no hand-typed sizes or margins
- [ ] One left edge; nothing centred inside a card
- [ ] Same size in every state: buttons never move
- [ ] One ink button on the right; quiet choices as words on the left; amber only for Alo
- [ ] Renders in English and Chinese at text size 18 and 30 without clipping
- [ ] Esc closes or cancels it safely
- [ ] Checked on the contact sheet next to every other screen

## Rendering every screen

```
cd ~/code/alo
QT_QPA_PLATFORM=offscreen QT_QPA_OFFSCREEN_SCREEN_SIZE=1920x1080 \
  ~/.cache/alo-ui/bin/python scripts/screens.py /tmp/alo-screens
```

It writes one PNG per screen and language plus `sheet_<lang>_<group>.png` contact sheets. For real
Windows fonts under WSL, copy `segoeui*.ttf` and `msyh*.ttc` from `C:\Windows\Fonts` into
`~/.local/share/fonts` and run `fc-cache -f`.

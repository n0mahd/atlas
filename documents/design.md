# Design

Direction (2026-11-30): **Mixtape**. The product is called Mixtape. The brand is an 80s
cassette: one flat emblem drawn in parallel outline strokes, a heavy slab wordmark, and five
coloured stripes, one for each thing Mixtape carries. The retro look stays in the logo, the
Home banner and the landing page. The working app is quiet, crisp and easy to scan.

Refinement (2026-12-04): **Tactile Studio**. The working app keeps its layout but feels like a
piece of studio hardware in both themes: an anodized dark chassis or warm paper with a
micro-grain, beveled sheets, recessed wells, keys that press, and a Live / Locked LED. All of it
is CSS gradients and shadows: no images, no `data:` URLs, no inline styles.

## The five stripes

Each stripe is one thing Mixtape syncs and protects. They always appear in this order, top to
bottom, and these colours mean these things everywhere: logo, rail, tiles, page titles.

| Stripe | Colour | Thing |
|---|---|---|
| 1 | `#FF4436` red | Skills |
| 2 | `#FF8A1F` orange | Instructions |
| 3 | `#FFB800` amber | Memory |
| 4 | `#3DBE7A` green | Hooks |
| 5 | `#3EC6E0` cyan | MCP servers |

In the app a stripe shows as a short 12×4 px dash beside its section in the rail, a 28×4 px bar
on top of its count tile, a 16×5 px dash before the page title, and a 3px bar down the left edge
of an open row on its section's pages. All five run as a 3px trim along the top edge of every
page. Stripes are decoration only:
never the only way something is told apart, and never text colour.

## Tokens

| Token | Light | Dark | Use |
|---|---|---|---|
| ground | `#F5F2EB` | `#0D0C10` | page canvas, under a 4px micro-dot grain |
| grain | ink 2.8% | cream 3.2% | the 1px dots of the ground's grain |
| surface | `#FFFFFF` | `#18171D` | sheets, inputs, cards |
| surface-head | `#FAF7F0` | `#1F1E25` | sheet header bars |
| bevel | white 90% | cream 8.5% | the 1px top highlight of a sheet, header and key |
| sheet-shadow | bevel + `0 2px 8px` ink 6% | bevel + `0 6px 18px` black 48% | raised sheets |
| well | `#EAE5DA` | `#09080C` | recessed: switch tracks, segmented controls, tabs, count pills |
| well-shadow | `inset 0 1.5px 3px` ink 10% | `inset 0 1.5px 4px` black 70% | the well's inner shade and lower lip |
| rail | `#121114` | `#0A0A0C` | left navigation |
| ink | `#17171A` | `#EDEAE4` | primary text |
| muted | `#5C5866` | `#A29DAA` | secondary text |
| hair | `#E4E0D7` | `#2B2930` | 1px borders and dividers |
| button | `#17171A` fill, `#FFF4DC` text | `#FFF4DC` fill, `#0A0A0C` text | primary buttons |
| accent | `#1A6F82` | `#3EC6E0` | links, on switches, focus |
| problem | `#BA2A20` | `#FF6B60` | conflicts, drift, destructive actions |
| cream | `#FFF4DC` | `#FFF4DC` | the cassette label, wordmark on dark |
| live, locked | `#3DBE7A`, `#FFB800` | same | the sync LED: emerald while Live, amber while Locked, always beside its word |
| tape | `#0A0A0C` | `#0A0A0C` | the brand banner and logo ground |
| tape-text | `#D6D2DC` | `#D6D2DC` | the Home banner's line on tape |
| diff-add, diff-del, diff-hunk | `#8FDCEB`, `#FF9C94`, `#A29DAA` | same | diff line text on `code-bg` (dark in both themes) |
| diff-add-bg, diff-del-bg | cyan 18%, red 22% | same | added and removed line fills in a diff |

Type: Inter (`--ui`, self-hosted variable) for everything in the working UI, IBM Plex Mono
(`--mono`) for paths, counts and code. Alfa Slab One (`--display`) only for the wordmark
`MIXTAPE`, which is always set in capitals, and the Home banner. Italics only to stress a word
inside a sentence. No all-caps outside the wordmark and the landing page's tagline.

Logo: `assets/logo/` holds `mixtape-emblem.svg` (full emblem: cassette in a cyan and yellow
double outline), `mixtape-mark.svg` (the cassette alone, for the rail) and `mixtape-icon.svg`
(cassette on a black rounded square, for favicons and app icons), plus PNG renders. `mixtape-web`
serves them as `/static/emblem.svg`, `/static/mark.svg`, `/static/logo.png`,
`/static/favicon.png` and `/static/icon-*.png`; the 192 and 512 px icons are also the installed
app's icons (`/static/manifest.webmanifest`, theme `#121114`).

## Working principles
Treat reading and attention as currency: show only what is needed to scan at a glance and tuck
extra text behind an intentional expand or click.
- Rail 168px, collapsible to 52px (remembered per browser), with the mark, the `MIXTAPE`
  wordmark, sentence-case labels with their stripe dash, and the System / Light / Dark switch.
  Phones get a top bar.
- Home opens with one dark brand banner (tape ground, faint scanlines, emblem, wordmark, one
  line of what Mixtape does) in both themes. No other page has a banner, glow or scanlines
  (the cassette trim is a 3px edge, not a banner).
  Below it: on a new hub only, a Get started sheet (four numbered steps, done ones ticked
  and muted, one solid button); then five count tiles in stripe order; then To review.
- Masthead is one clean row: optional back button on sub-pages, 22px `h1`, quiet count, scope
  picker.
- Sections sit in rounded sheets (`8px` radius, `1px` borders, a bevel and soft depth, subtle
  header bar) with pill switches, solid primary buttons, bordered secondary ones and segmented
  controls for grouped filters. Counts on a sheet header sit in a recessed mono pill.
- Hardware, not clutter: keys have a lit top rim, a 2px bottom edge and press down 1px; a
  switch's thumb has a grip notch and moves on a 140 ms spring
  (`cubic-bezier(.2,.8,.2,1)`). `prefers-reduced-motion: reduce` turns motion off.
- Explanations live behind a round **(i)** button beside a setting's name, not in sentences
  under every row: one popover open at a time, Escape or a click elsewhere closes it, and on a
  phone it docks to the bottom of the screen.
- Sync mode reads **Live** or **Locked**, with an LED in the rail footer, on Home and on
  Settings. The buttons are **Go live** and **Lock**.
- One word for bringing something into Mixtape: **Import** (and **Import all**), with the
  item named in the button's accessible name. Sensitive MCP values are **Secrets**.
- Conflicts and problems use a red circle-exclamation icon (`!`) and terse copy.
- Red means "needs your attention". On Machines, a card's red lines are only faults the
  owner has to fix on that machine (decision 0089). Things to bring in, such as Claude Code
  notes not in Mixtape yet, go to Home's To review; a choice working as meant (a hook
  skipped where its script isn't, skills outside Mixtape) is never red.
- Words for non-technical owners: changes reach machines as "updates", never "releases"; Save
  sends them with one passkey tap (decision 0022).

## Desktop app
The tray app (`desktop/ui/`) is one ~480×680 window in the same Tactile Studio look: the 3px
trim, the mark and `MIXTAPE` wordmark in its header, sheets, wells and keys, the System /
Light / Dark switch, and the hub's tokens (repeated in `desktop/ui/app.css`). Its light is
about this machine, not the hub's sync mode, so it never says Live or Locked: **Synced**
(emerald), **Syncing** (cyan, blinking), **Waiting** (amber: paired, no update yet),
**Attention** (red: a fault to fix here) and **Not paired** (grey), always beside its word.
The tray menu leads with the same line ("Synced · Update 14"). The Attention card follows
decision 0089: faults in red with `!`, notes such as Claude Code notes to bring in muted
with `i`. Anything that needs a passkey opens in the system browser.

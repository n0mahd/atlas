# Design

Direction (2026-11-30): **Mixtape**. The product is called Mixtape. The brand is an 80s
cassette: one flat emblem drawn in parallel outline strokes, a heavy slab wordmark, and five
coloured stripes, one for each thing Mixtape carries. The retro look stays in the logo, the
Home banner and the landing page. The working app is quiet, crisp and easy to scan.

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
on top of its count tile, and a 16×5 px dash before the page title. Stripes are decoration only:
never the only way something is told apart, and never text colour.

## Tokens

| Token | Light | Dark | Use |
|---|---|---|---|
| ground | `#F6F4EF` | `#0F0E11` | page canvas |
| surface | `#FFFFFF` | `#18171B` | sheets, inputs, cards |
| surface-head | `#FAF8F4` | `#1D1C21` | sheet header bars |
| rail | `#121114` | `#0A0A0C` | left navigation |
| ink | `#17171A` | `#EDEAE4` | primary text |
| muted | `#5C5866` | `#A29DAA` | secondary text |
| hair | `#E4E0D7` | `#2A282E` | 1px borders and dividers |
| button | `#17171A` fill, `#FFF4DC` text | `#FFF4DC` fill, `#0A0A0C` text | primary buttons |
| accent | `#1A6F82` | `#3EC6E0` | links, on switches, focus |
| problem | `#BA2A20` | `#FF6B60` | conflicts, drift, destructive actions |
| cream | `#FFF4DC` | `#FFF4DC` | the cassette label, wordmark on dark |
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
`/static/favicon.png` and `/static/icon-*.png`.

## Working principles
Treat reading and attention as currency: show only what is needed to scan at a glance and tuck
extra text behind an intentional expand or click.
- Rail 168px, collapsible to 52px (remembered per browser), with the mark, the `MIXTAPE`
  wordmark, sentence-case labels with their stripe dash, and the System / Light / Dark switch.
  Phones get a top bar.
- Home opens with one dark brand banner (tape ground, faint scanlines, emblem, wordmark, one
  line of what Mixtape does) in both themes. No other page has a banner, glow or scanlines.
  Below it: on a new hub only, a Get started sheet (four numbered steps, done ones ticked
  and muted, one solid button); then five count tiles in stripe order; then To review.
- Masthead is one clean row: optional back button on sub-pages, 22px `h1`, quiet count, scope
  picker.
- Sections sit in rounded sheets (`8px` radius, `1px` borders, subtle header bar) with pill
  switches, solid primary buttons, bordered secondary ones and segmented controls for grouped
  filters.
- Conflicts and problems use a red circle-exclamation icon (`!`) and terse copy.
- Red means "needs your attention". On Machines, a card's red lines are only faults the
  owner has to fix on that machine (decision 0089). Things to bring in, such as Claude Code
  notes not in Mixtape yet, go to Home's To review; a choice working as meant (a hook
  skipped where its script isn't, skills outside Mixtape) is never red.
- Words for non-technical owners: changes reach machines as "updates", never "releases"; Save
  sends them with one passkey tap (decision 0022).

# Design

Direction (2026-11-28): **Stone & Instrument** — subtle, quiet modern utility anchored by the
ornate Atlas medallion logo. Maximalist brand character belongs to the engraved logo and the
Home frontispiece wordmark; the working app itself stays restrained, crisp, and low-fatigue.

| Token | Light | Dark | Use |
|---|---|---|---|
| ground | `#F6F5F0` | `#131416` | page canvas (warm stone / calm graphite) |
| surface | `#FFFFFF` | `#1A1C1F` | elevated sheets, inputs, cards |
| rail | `#1A1B1E` | `#0F1012` | left navigation sidebar |
| ink | `#18191C` | `#E8E7E3` | primary text |
| hair | `#E5E3DC` | `#26282E` | subtle 1px borders and dividers |
| verdigris | `#2A6558` | `#56A392` | primary actions, links, active switches |
| gilt | `#A6833E` | `#C4A25E` | subtle ornament (medallion rim, all-agents mark, notice bar) |
| oxblood | `#C93B47` | `#E0636D` | conflicts, drift, destructive actions |

Type: system sans-serif (`--ui`) for the working UI (headers, nav, rows, buttons, filters,
prose), IBM Plex Mono (`--mono`) for paths, counts, and code blocks, and Cinzel (`--display`)
reserved strictly for the Home landing wordmark. Italics are reserved for emphasizing a word
or short phrase within a sentence, never whole sentences or notices. All-caps are avoided in
body, labels, and buttons. Logo: flat 2D engraved medallion of the crouching verdigris Atlas
statue bearing a gilt armillary sphere (`assets/logo/`, served in `atlas-web` as
`/static/logo.png` and `/static/favicon.png`).

## Working principles
Treat reading and attention as currency: avoid reader fatigue by surfacing only what is
needed to scan at a glance and tucking extra text behind an intentional expand or click.
- Rail 152px, collapsible to 52px (remembered per browser), showing icons + sentence-case
  labels (no Roman numerals). Phones get a top bar. Active sections (including Settings)
  highlight cleanly in the rail, alongside a System / Light / Dark appearance switcher.
- Masthead is one clean row: optional back button on sub-pages, 22px `h1`, quiet count, and
  scope picker. No duplicate running head, Greek key, subtitles, or explanatory paragraphs.
- Sections sit inside clean rounded sheets (`8px` radius, `1px` borders, subtle header bar)
  with pill toggle switches, solid verdigris primary buttons and bordered secondary ones,
  and unified segmented controls for grouped filters.
- Conflicts and problems use a red circle-exclamation icon (`!`) and terse copy.
- Words for non-technical owners: changes reach machines as "updates", never "releases";
  Save sends them with one passkey tap (decision 0022).

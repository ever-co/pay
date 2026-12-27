# The Ever logo lockup

Every Ever product draws its logo the same way: **the turning Ever figure, then "ever®", then the product's word**.
This note holds the facts, as used in the headers, footers and docs sites of [ever.co](https://ever.co),
[ever.works](https://ever.works), [ever.team](https://ever.team) and [ever.tech](https://ever.tech). The same
lockup is used in every Ever product; keep them in step.

## In five lines

1. **Figure:** Ever's seven-pointed star, one path in a 40 × 42 box, pink-to-cyan gradient over white, drawn in a
   32 × 32 px box. It turns once in 9 s.
2. **"ever®":** Ever's own heavy italic letters, 15.72 units tall, with the ® ring at their foot. One fill, the
   text colour.
3. **Product word:** lowercase, Fira Sans Light Italic, outlined, 21 units, 4 to 5 units after the ®, in the same
   fill.
4. **Size:** 1 unit = 1 CSS px. Figure, 8 px, wordmark, centred on one line in a 64 px bar.
5. **Elsewhere:** the footer shows the figure and "ever®" alone, linked to ever.co; the favicon and app icon are
   a rounded tile with the figure in white.

## The parts

| Part | Facts |
|---|---|
| Figure | The `FIGURE` path of `packages/kit/src/logo.tsx`, `fill-rule: evenodd`, box 40 × 42, centre (20, 21). Two copies: white `#fff` below, then a linear gradient `#FF1CF7` → `#00F0FF` from (0.807175, 7.04867) to (40.6148, 7.78312), user space. No blend mode. The white copy matters: the strokes are under 1 px wide at this size, and without it they read darker. |
| "ever" | Custom letters (not a font), 65.2 × 15.72 units. Kept as a path; never retyped in a typeface. |
| ® | A ring 7.04 units across, x 64.35 to 71.39 where the letters end at 66.2, its foot 0.35 below the letters' foot. Part of the same path. |
| Product word | Fira Sans Light Italic (weight 300, italic; SIL OFL 1.1), outlined so no font loads. Font size 21 units: x-height 11.2, 71 % of the "ever" letters. Baseline 1.46 units above the letters' foot (Ever Teams and Ever Demand: 1.48; the family runs from 0.86, Ever Works, to 2.13, Ever Gauzy). The first letter's ink starts at x 75 to 76.5 (Tech 75.4, Works 75.6, Teams 76.4). Lowercase, one word. |

## Size and spacing

- Header: figure in a 32 × 32 px box (the star itself is 30.5 × 32), an 8 px gap, the wordmark at 1 unit = 1 px, so
  the "ever" letters are 15.7 px tall (ever.works 128 × 17, ever.tech 113 × 18, ever.team 0.97). Both are centred
  on the bar's middle line; the bar is 64 px high.
- The wordmark is not scaled up or down per product. A longer word makes the logo wider, never smaller.
- Footer: the same figure, 8 px, then "ever®" alone from ever.co's own drawing (viewBox 111 × 25, drawn 18 px
  high, so about 80 × 18 px).

## Colours, light and dark

- Figure: the gradient, the same on light and dark ground.
- Wordmark: the page's text colour (`currentColor`): near black on light (`#2a2c39` in static files), white on
  dark. There is no separate dark artwork.
- Tile (favicon, app icon, a row of the app switcher): 24 × 24.857, corner radius 3, filled with the product's
  ground, the figure in white at `translate(2.25 1.5465) scale(0.50754)`. Grounds in use: Ever Platform and Ever
  Demand `#040D22`, Ever Tech `#101010`, Ever Gauzy `#171791`, Ever Rec `#362E72`, Ever Works and Ever Teams a
  gradient `#D24F39` → `#791EEC`. A product with no ground of its own uses Ever's `#040D22`.

## Motion

- The figure turns clockwise, 360° in 9 s, linear, without end, around its own centre.
- It turns where the Ever sites turn it: in the header (where it is also the button that opens the app
  switcher), in the footer's brand row, and in a docs site's header.
- It stands still under `prefers-reduced-motion: reduce`, and in every still form: favicon, tile, share image,
  e-mail.

## Where each form goes

| Place | Form |
|---|---|
| Site, app and docs header | Figure + "ever® word". The wordmark links to the product's home. |
| Footer | Figure + "ever®", linked to `https://ever.co`. Never the product's word. |
| Sign-in, loading and error screens | Figure + "ever® word", the header's size. |
| Favicon, app icon, switcher row | The tile. |
| Share image and e-mail header | The Ever sites set no rule here (ever.works' share image names the product in plain text). Where a product draws a logo, it is the still lockup: figure + "ever® word". |

## Words drawn so far

`works`, `teams`, `gauzy`, `demand`, `rec`, `tech` (Ever's designer); `labs`, `one`, `zero`, `pay`, `fire`,
`ops` (outlined from Fira Sans Light Italic at the size, baseline and pen of Ever's "ever apps" logo; the
outline of "ops" made that way matches the designer's letters to 0.01 units).

## In this repository

| Form | File |
|---|---|
| `Logo`: the figure, 8 px, "ever® pay", one size | `packages/kit/src/logo.tsx` |
| The turn and its reduced-motion rule (`ever-turn`) | `packages/kit/src/tokens.css` |
| Where it is drawn | the dashboard's and the staff app's side bar (`apps/dashboard/src/Shell.tsx`, `apps/admin/src/App.tsx`), sign-in, the payee portal and the hosted pages (`apps/dashboard/src/pages/`) |
| Docs site bar | `apps/docs/static/img/ever-pay-logo.svg` and `ever-pay-logo-dark.svg` (the still lockup; the figure turns inside the file), set in `apps/docs/docusaurus.config.mjs` |
| Favicon | `apps/dashboard/public/favicon.svg`, `apps/admin/public/favicon.svg`, `apps/docs/static/img/favicon.svg` (Ever's tile, ground `#040D22`) |
| Tests | `packages/kit/test/components.test.tsx` ("Logo") |

The apps have no footer logo, no share image and no web manifest, and send no e-mail with a logo.

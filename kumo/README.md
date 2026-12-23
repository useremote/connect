# kumo-rs

All 54 components of [Kumo](https://kumo-ui.com/) (`@cloudflare/kumo` 2.22.0), Cloudflare's design system, ported to Rust builders. Each component builds a tree that keeps Kumo's own Tailwind class strings, and that one tree renders to:

| Output | For | What you get |
| --- | --- | --- |
| **SVG** | anything that shows an image: docs, Figma, slides, native image views, games | Self-contained vector SVG. Real flex/grid layout, exact token colors, text as glyph outlines (or live text), Phosphor icons as paths. No bitmaps, no fonts, no CSS. |
| **HTML + CSS + JS** | any web stack: React, Vue, Svelte, Django templates, plain HTML | Semantic markup with Kumo's class names, Kumo's own stylesheet, and a small `kumo-elements.js` for behavior (switches, tabs, dialogs, copy, reveal). |
| **Paint tree (JSON)** | SwiftUI, Jetpack Compose, Flutter, Unity, Godot, canvas, GPU UIs | Every box, text run, icon and vector already positioned in px with resolved colors. A reference Canvas 2D renderer is included. |
| **Design tokens** | every platform | Kumo's semantic colors (light and dark), palette, radii, shadows and type scale as CSS, SCSS, JSON (DTCG), TypeScript, Swift, Kotlin, Dart, Rust or CSV. |

Light and dark mode come from Kumo's own theme in every output.

## Quick start

```sh
cargo run -p kumo-cli -- export exports      # everything below, plus a gallery page
cargo run -p kumo-cli -- list                # components and examples
cargo run -p kumo-cli -- svg Button primary --dark > button.svg
cargo run -p kumo-cli -- html Dialog default
cargo run -p kumo-cli -- paint Switch states --outlines > switch.json
cargo run -p kumo-cli -- tokens swift > KumoTokens.swift
```

`export` writes:

```
exports/
  index.html                      gallery: SVG light, SVG dark, HTML side by side
  svg/{light,dark}/<component>/<example>.svg      outlined text
  svg-live-text/light/...                         live <text>, smaller, needs fonts
  html/<component>/<example>.html
  paint/{light,dark}/<component>/<example>.json   + kumo-paint-canvas.js
  css/kumo.css  css/kumo-elements.js
  tokens/  kumo-tokens.{css,json,ts,csv}  _kumo-tokens.scss  KumoTokens.{swift,kt}  kumo_tokens.{dart,rs}
```

## Rust

```rust
use kumo::prelude::*;

let dialog = Dialog::new("Delete Worker")
    .description("This permanently removes the Worker and its routes.")
    .action(Button::new("Cancel"))
    .action(Button::new("Delete").variant(ButtonVariant::Destructive))
    .render();

let svg = kumo::to_svg(&dialog, Mode::Dark);          // vector image
let html = kumo::to_html(&dialog);                    // markup for kumo.css
let json = kumo::to_paint_json(&dialog, Mode::Light); // native renderers
let laid = kumo::layout(&dialog, &kumo::Opts::default()); // same tree in Rust
```

Every builder implements `Component::render() -> Node`. Builders compose: `Field`, `LayerCard`, `Dialog` and `Grid` take any `Node`, and `div()`, `span()`, `el(tag)` and `icon(name)` build custom content with Tailwind classes. The layout engine understands the utilities Kumo uses: spacing, sizing, flex, grid, position, borders, rings, radii, shadows, gradients, opacity, transforms, typography, states and variants (`hover:`, `data-*:`, `aria-*:`, `group-*:`, `has-*:`, `dark:`, breakpoints), arbitrary values and `!important`.

Static states for previews and screenshots: `.states(States::HOVER | States::FOCUS_VISIBLE)`, `.checked(true)`, `.open(true)` (popovers, menus, selects and tooltips render in place under their trigger).

Fonts: SVG text is outlined with Inter and JetBrains Mono, which are bundled for measuring and outlining, so the files render the same everywhere. Use `TextMode::Live` for selectable `<text>` instead.

Icons: all 1,512 Phosphor icons in regular, fill and bold (`icon("rocket-launch").fill()`). Turn off the default `all-icons` feature to keep only the 77 icons Kumo itself uses (about 1.8 MB less).

## Web (any framework)

```html
<link rel="stylesheet" href="css/kumo.css">
<!-- output of kumo::to_html / `kumo html` -->
<script src="css/kumo-elements.js"></script>
```

`kumo.css` is Kumo's prebuilt standalone stylesheet followed by a 4 KB supplement with the few utilities these builders use that Kumo's prebuilt CSS lacks (chart colors, some arbitrary values). Class strings go through the same conflict merge Kumo's `cn` (tailwind-merge) performs, so the DOM matches what Kumo's React components produce. Dark mode: put `data-mode="dark"` on any ancestor. `kumo-elements.js` needs no framework. It toggles switches, checkboxes and radios, switches tabs (with arrow keys), opens `<dialog>` from `[data-kumo-open]`, copies `[data-kumo-copy]` and reveals sensitive inputs. Popovers and menus use the native `popover` attribute.

If you add your own Tailwind classes that Kumo's CSS doesn't include, compile them with Tailwind v4 against `vendor/kumo/theme-kumo.css`, or run `tools/extra-css.mjs` (below).

## Native and game engines

`exports/paint/**.json` (or `kumo paint`, or `kumo::render::paint`) is a positioned tree:

```json
{ "format": "kumo-paint", "version": 1, "mode": "light", "width": 68, "height": 36,
  "root": { "type": "box", "rect": [0, 0, 68, 36], "children": [
    { "type": "box", "rect": [0, 0, 68, 36], "background": "#619eff", "radius": [8, 8, 8, 8],
      "ring": { "width": 1, "color": "#045ede", "inset": false }, "shadows": [ ... ], "children": [ ... ] },
    { "type": "text", "rect": [12, 8, 44, 20], "runs": [ { "text": "Button", "x": 12, "baseline": 23.09,
      "size": 14, "weight": 500, "family": "sans", "color": "#ffffff" } ] } ] } }
```

Node types are `box` (background, gradient, per-side border, per-corner radius, ring, outline, shadows, opacity, clip, transform), `text` (positioned runs, plus glyph outline paths with `--outlines` so no fonts are needed), `icon` (Phosphor path in a 256 box) and `vector` (an SVG fragment for charts, maps and logos). Paint parents before children, in array order. `kumo-paint-canvas.js` is a 145-line reference renderer: every operation maps to a rounded rect, a path, text or an SVG image, so porting it to another graphics API is direct.

## Components

Action: Button (and LinkButton), RefreshButton, ButtonGroup, ClipboardText, InlineCopyText.
Input: Input, InputArea, InputGroup, SensitiveInput, TagInput, Checkbox, Radio, Switch, Select, Combobox, Autocomplete, Slider, DatePicker, DateRangePicker, Label, Field.
Display: Badge, Banner, Text, Code, Link, Loader, Meter, Empty, Surface, LayerCard, Collapsible, Table, Grid, CloudflareLogo, Flow.
Overlay: Tooltip, Popover, Dialog, LayerDialog, DropdownMenu, CommandPalette, Toasty (Toast items in a viewport).
Navigation: Tabs, Breadcrumbs, Pagination, MenuBar, Toolbar, TableOfContents, Sidebar.
Charts: Chart (bar, horizontal bar, donut), ChartLegend, TimeseriesChart (line, area gradient, stacked bars, thresholds), SankeyChart, BubbleMap, ChoroplethMap, GlobeMap, with Kumo's `ChartPalette` (categorical, semantic, sequential, map colors).

`cargo test` renders every example in both modes and checks the output is well formed, vector-only and fully resolved. It also checks that every component in Kumo's component registry has an example.

## How faithful it is

- Class strings, variants, sizes and token values come from the Kumo package itself: its registry, its compiled class literals and its theme CSS (`vendor/kumo`). Colors are computed from Kumo's oklch tokens, including `color-mix()` and `light-dark()`.
- Charts and maps reproduce Kumo's ECharts and d3-geo setup: the same palette, the dashed value grid at 20% of the axis text color, gradient areas from 40% to 0%, Sankey node width 8 with gap 10, bubble radius 6–26 by square root, the 5-step map scale, and GlobeMap's orthographic projection, 640 viewBox and hatched Natural Earth land mask.
- Kumo's maps take your GeoJSON. `regions_from_geojson()` parses a FeatureCollection. Without one, BubbleMap uses the bundled 1° land mask, and the ChoroplethMap example shades 30° sample tiles.

Known differences:

- Interactive behavior (hover animations, drag, keyboard navigation inside menus, chart tooltips, globe rotation) is static in SVG and the paint tree. In HTML, `kumo-elements.js` covers the basics, not everything Base UI does in Kumo's React components.
- Text is measured with Inter without kerning tables, so strings run about 1% wider than in a browser. Kumo's CSS uses the system font stack, so HTML text follows the platform.
- `Chart` covers the documented categorical forms. Kumo's `Chart` accepts any ECharts option, and arbitrary options are not interpreted.
- Kumo's prebuilt `dark:` variant follows the OS color scheme while its tokens follow `data-mode`. Both outputs keep that, as Kumo does.
- The four Kumo *blocks* (PageHeader, ResourceListPage, DeleteResource, Artifacts) are page templates, not components, and are not ported. They compose from the components above.

## Regenerating

```sh
# Tokens and icons from vendored Kumo CSS and @phosphor-icons/core; with the Kumo
# package, also the Cloudflare logo paths and the globe land mask.
node tools/gen.mjs <phosphor-core>/assets <@cloudflare/kumo>/dist/chunks

# Supplementary CSS for classes Kumo's prebuilt stylesheet lacks
# (needs @tailwindcss/cli 4 installed in <dir>; run after `kumo export`).
node tools/extra-css.mjs <dir>

# Side-by-side check page: SVG light / SVG dark / HTML (add --stack for wide components)
node tools/preview.mjs exports preview.html [--stack] [component-slug...]
```

## Licenses

This project: MIT. Bundled third-party material keeps its license:

- Kumo styles, class strings, tokens and logo paths: MIT, Cloudflare (`vendor/kumo/LICENSE`). The Cloudflare logo is a Cloudflare trademark; use it under Cloudflare's brand guidelines.
- Phosphor icons: MIT (`vendor/PHOSPHOR-LICENSE`).
- Inter and JetBrains Mono: SIL Open Font License 1.1 (`crates/kumo/assets/fonts/OFL-*.txt`).
- Land mask: derived from Natural Earth (public domain), as shipped in Kumo.

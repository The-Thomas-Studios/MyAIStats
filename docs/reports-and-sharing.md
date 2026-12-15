# Weekly reports and sharing

Everything on this page is built on your machine from the local database. Nothing is uploaded.

## Weekly report

Once a week MyAIStats builds a report for the week that just finished and compares it with the week
before.

### When it runs

- **Default:** Sunday at 20:00 local time. You can change the day and hour under
  *Settings → Weekly report*.
- **Week start:** the week follows your week-start setting. With Monday weeks, the Sunday report
  covers Monday to Sunday, including the day it runs on. With Sunday weeks, the week ends on
  Saturday, so the next report day after that is the trigger.
- **Due weeks:** a week is due once its first report day on or after its last day has reached the
  report hour.
- **Missed reports:** if the app was not running at that time, it builds the missed reports on the
  next launch, but only for the last **four** due weeks.
  - Weeks that end before your first recorded usage are skipped.
  - Weeks that already have a report are never rebuilt automatically.
  - *Reports → Build last week now* rebuilds last week on demand.
- **Notification:** a finished report is announced once and respects quiet hours, like the other
  alerts.

### Contents

| Section | Source |
|---|---|
| Tokens, cost, sessions, active time vs. the week before | daily rollups and sessions; cost uses your cost mode |
| Tokens per day | both weeks side by side, as a bar chart |
| Top tools and top models | with the change against the week before |
| Biggest session | the session with the most tokens |
| Most expensive feature | the top PR or branch from the git link (only when the git link is on) |
| Savings | possible monthly saving from the savings analysis of that week |
| Month forecast | expected month total as of the week's last day, with its range |
| New achievements | badges unlocked during the week |

The *hide project names* privacy switch (Settings → Data) also applies here. Projects, repos and
branches then show as "Project A", "Project B" and so on.

### Files

Reports are stored in the database and shown on the *Reports* screen. To also get files, choose a
folder under *Settings → Weekly report*. Each report then writes two files there, in the app
language (en, ru, de or es):

- `MyAIStats-week-YYYY-Www.md`: plain Markdown tables.
- `MyAIStats-week-YYYY-Www.html`: a self-contained page.
  - CSS is inline and the charts are inline SVG.
  - It has no scripts and loads no external resources.
  - It follows the reader's light or dark preference.

Week ids are ISO weeks (`2026-W50`), named after the Thursday inside the seven days. You can also
save any report as `.md` or `.html` from the *Reports* screen.

## README card

*Settings → README card* makes a small SVG for a GitHub profile or project README.

### Contents

- Total tokens.
- Cost at API prices. You can hide it.
- Top tool and top model.
- Current and longest streak.
- A heatmap of the last 53 weeks.

Totals, tops and streaks are all-time. Project names never appear on the card.

### Options

- **Theme:** `auto`, `light` or `dark`. `auto` follows the reader's `prefers-color-scheme`. On
  GitHub this is the viewer's system setting.
- **Language:** the app language (en, ru, de or es).
- **Currency:** your display currency.

### GitHub-safe

Tests check every theme and language for these rules:

- The file parses as XML.
- It stays under 50 KB (about 26 KB in practice).
- It has no `<script>`, `<foreignObject>`, `<image>`, `<use>` or links.
- It loads no fonts or other external resources.
- It uses the system font stack.
- Light and dark use presentation attributes only.
- `auto` adds a single `<style>` element. It holds the colour classes and the
  `prefers-color-scheme` media query, which cannot be expressed in attributes.

### Saving

- *Save to…* asks for a file and writes the card there. In the browser dev mode it downloads
  `myaistats.svg`.
- *Regenerate daily* rewrites that file once a day while the app runs. The card is also
  rewritten soon after you change its options.
- MyAIStats never commits or pushes. Put the file in your README repository and commit it
  yourself.

Settings shows the Markdown to paste next to the file:

```markdown
![MyAIStats](myaistats.svg)
```

## City (3D year)

The *City* screen shows a year as a city at night:

- **Layout:** 12 districts, one per month, 4 across and 3 deep, with avenues and a ring road
  between them. Inside a district the days stand like a wall-calendar page: columns are weekdays
  (following your week start), rows are the weeks of the month, and a narrow street separates the
  weekend.
- **Buildings:** one per active day. The height is that day's tokens or cost (cost uses your cost
  mode), on a linear or logarithmic scale. Past days without usage are parks; days still to come
  are empty lots.
- **Windows:** the share of lit windows follows the other metric (cost when the height is tokens,
  and the other way round), so a tall but cheap day has darker facades.
- **Colour:** the day's dominant tool, the one with the most tokens that day, tints the facade and
  the roof.
- **Details:** month names on the pavement, antennas with blinking beacons on the tallest
  buildings, and on medium or high quality street lamps, trees, traffic and stars.
- **Controls:**
  - Drag to orbit and scroll to zoom.
  - Hovering a building shows the date, the tool, exact tokens and cost.
  - Switch the year, metric, scale and quality above the view.
- **Quality:** *Auto* picks low, medium or high from what the device reports (WebGL renderer,
  CPU cores, memory, touch screen): software rendering and weak machines get low, integrated and
  mobile graphics medium. If the frame rate then stays under about 28 fps, Auto steps down once
  more. A manual choice is remembered on this device. Low draws only when something changes;
  *prefers-reduced-motion* turns off traffic, blinking and the growth animation.
- **Rendering:** three.js through `@react-three/fiber` and `@react-three/drei`, with one instanced
  mesh for all buildings. The lit windows are drawn by a shader, not geometry, and month names
  use a canvas texture, so no fonts are downloaded.

### PNG

*PNG* renders the current camera view once and saves it.

### STL for 3D printing

*STL* writes a binary STL that is built and tested in Rust (`crates/core/src/city.rs`). The
print keeps the compact strip layout (53 weeks by 7 weekdays) rather than the districts, so it fits
a print bed.

- **Size:** the plate is 180 mm long by default. You can change it under *Settings → City and 3D
  print*. Depth, plate thickness (3 %) and maximum building height (22 %) scale with the length.
- **Base plate:** buildings stand on it. Days with any usage are at least 0.6 mm tall.
- **Year:** optional, raised 0.8 mm as seven-segment digits on a strip at the plate's front.
- **Watertight:**
  - Every part is a closed box with outward normals.
  - Parts never share an edge.
  - Tests assert that every edge belongs to exactly two triangles, used in opposite directions.
  - Tests also check the normals, a positive volume and the expected bounding box.
  - Buildings and digits sink 0.4 mm into the plate, so slicers fuse them into one solid.
- **Example:** the demo year at default settings is about 180 × 38 × 45 mm and 4,400 triangles.

### Frame rate

After the intro animation the scene does no per-frame JavaScript work: one instanced draw call plus
the plate. In headless Chromium with software WebGL (SwiftShader, no GPU) it ran at about 22 fps
at 1166 × 670 and 29 fps at 526 × 460. A GPU-backed WebView should reach 60 fps, but that has not
been measured yet.

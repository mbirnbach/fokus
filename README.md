<p align="center">
  <img alt="Fokus app icon: two laser beams meeting in one cyan focal point" src="assets/brand/icon/fokus-256.png" width="128">
</p>

<h1 align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/brand/wordmark/fokus-wordmark-dark.svg">
    <img alt="Fokus" src="assets/brand/wordmark/fokus-wordmark-light.svg" width="220">
  </picture>
</h1>

<p align="center">
  <b>Laser cutting and engraving, made simple.</b><br>
  For CO2 lasers with a Ruida controller: pick your material, draw or open a design,<br>
  frame it and start. Fokus takes care of speeds and powers and walks you through the rest.
</p>

<p align="center">
  <img alt="100% Rust" src="https://img.shields.io/badge/100%25-Rust-b7410e?style=flat-square&logo=rust">
  <img alt="Windows · macOS · Linux" src="https://img.shields.io/badge/Windows%20%C2%B7%20macOS%20%C2%B7%20Linux-native-1F2937?style=flat-square">
  <img alt="Ruida RDC644x" src="https://img.shields.io/badge/Ruida-RDC644x-00D7FF?style=flat-square&labelColor=0B0F14">
  <img alt="English · Deutsch" src="https://img.shields.io/badge/English%20%C2%B7%20Deutsch-1F2937?style=flat-square">
</p>

<p align="center">
  <a href="#features">Features</a> ·
  <a href="#download">Download</a> ·
  <a href="#your-first-job">Your first job</a> ·
  <a href="#drawing-and-editing">Drawing and editing</a> ·
  <a href="#when-something-doesnt-work">Help</a> ·
  <a href="#how-it-works">How it works</a> ·
  <a href="#development">Development</a> ·
  <a href="#credits">Credits</a> ·
  <a href="#licence">Licence</a>
</p>

<br>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/fokus-dark.png">
    <img src="docs/images/fokus-light.png" alt="Fokus with a key tag on the canvas: the outline is cut, the lettering engraved; on the right the material, one card per colour with Cut, Mark, Engrave or Skip, the laser time, the start point and the Frame and Start job buttons" width="100%">
  </picture>
  <br>
  <sub>A key tag ready to go: the black outline is cut, the red lettering engraved, with the settings for 4 mm poplar plywood.</sub>
</p>

Fokus was made for the shared laser in our workshop (a Lasermaxx Plott 100 with a Ruida
RDC6445G) so that anyone can go from an idea to a finished piece, even without laser
experience. It replaces LightBurn and LotusCut for everyday jobs.

## Features

- **Choose a material, not numbers.** Pick *Pappelsperrholz 4 mm* or *Acryl 5 mm* and every
  colour in your design is cut, marked or engraved with the settings for it. The material
  library comes with the values for our machine, and you can add your own.
- **A guided start.** *Frame* drives the head once around your design with the laser off, so you
  see where it will land. Before every job a short checklist asks for the things people forget:
  material flat, focus set, head in place, lid closed, exhaust on.
- **Starts where the head is.** Move the head over your material and pick which point of the
  design sits under it, like in LotusCut. No need to line anything up on screen.
- **Draw right in the app.** Rectangles, ellipses, polygons, a pen for curves, and text in any
  font on your computer, typed straight onto the canvas. Every shape can be edited point by point.
- **Opens your designs.** SVG files from Inkscape, Illustrator or Affinity and DXF files from CAD
  programs, with every colour becoming a layer. In a DXF, loose lines are joined into closed
  outlines, lines drawn twice only count once and hatched shapes get a layer of their own, ready
  to engrave. Letters that overlap in a font still engrave
  solid.
- **Engraves photos and logos.** Open a PNG, JPEG, BMP, GIF or WebP and it becomes a *Photo*
  layer: greys turn into fine dots, or pick *Black & white* for logos. Brightness, contrast and
  *Invert* (for dark materials) show right on the canvas.
- **Runs the job and watches it.** Fokus sends the job over USB and shows progress, time left,
  *Pause* and *Stop*. If the USB connection drops for a moment, it reconnects by itself and
  keeps following the job.
- **No laser at hand?** Save the job as an `.rd` file and run it from a USB stick.
- **Feels at home.** Light and dark mode, English and German, on Windows, macOS and Linux.
- **Finds the settings for a new material.** *⋮ → Test grid* burns a field for each combination of
  speed and power. Run it on a scrap piece, then save the best field's settings to the material
  with one click.
- **Parts that fit.** Set a material's kerf, the width of the line the beam burns away, and parts
  and holes come out at their drawn size, for press fits and finger joints.
- **Keeps itself up to date.** New versions download in the background and are there the next
  time you start Fokus.

<table>
  <tr>
    <td width="50%"><img src="docs/images/text.png" alt="Text being edited on the canvas: the word Makerspace, with the font list open and Futura picked"></td>
    <td width="50%"><img src="docs/images/points.png" alt="A heart shape in the point editor, with its points shown and the curve handles of one point"></td>
  </tr>
  <tr>
    <td align="center"><sub>Text in any font on your computer, typed straight onto the canvas.</sub></td>
    <td align="center"><sub>Every shape can be edited point by point.</sub></td>
  </tr>
</table>

<table>
  <tr>
    <td width="58%"><img src="docs/images/materials.png" alt="The Materials window: a list of materials on the left, and for Pappelsperrholz 4 mm the cut and engrave settings with speed, power, passes and air assist"></td>
    <td width="42%"><img src="docs/images/checklist.png" alt="The Before you start checklist: material in place, focus set, laser head at the start point, lid closed with exhaust and air on"></td>
  </tr>
  <tr>
    <td align="center"><sub>The material library, with the settings for our machine.</sub></td>
    <td align="center"><sub>The checklist before every job.</sub></td>
  </tr>
</table>

## Download

Get the latest version from the [releases page](https://github.com/mbirnbach/fokus/releases):

| System | Download | Then |
|---|---|---|
| macOS, Apple chip (M1 or newer) | `fokus-<version>-mac-apple-silicon.dmg` | Open it and drag Fokus into Applications. |
| macOS, Intel chip | `fokus-<version>-mac-intel.dmg` | Open it and drag Fokus into Applications. |
| Windows 10/11 | `fokus-<version>-windows-setup.exe` | Run it. Fokus is then in the Start menu and opens `.fokus` projects. |
| Linux x86_64 | `fokus-<version>-linux-x86_64.AppImage` | Make it executable (`chmod +x`) and start it. |

Without installing: the Windows `.zip` (unzip it and start `fokus.exe`) and the Linux `.tar.gz`
(unpack it and start `fokus`) hold the same app. Every one of them updates itself: when a new
version is out, Fokus installs it in the background and shows **Restart to update**. Settings →
Updates turns that off.

<p align="center">
  <img src="docs/images/installer-macos.jpg" alt="The Fokus disk image on macOS: the app icon on the left, an arrow, and the Applications folder on the right" width="480">
</p>

> [!NOTE]
> The Mac app is signed and notarised by Apple and opens right away. Elsewhere:
>
> - **Windows** isn't signed yet. SmartScreen says *"Windows protected your PC"* when you start
>   the installer: choose **More info → Run anyway**.
> - **Linux:** to use the USB connection, your user may need to be in the `dialout` group
>   (`sudo usermod -aG dialout $USER`, then log out and in again).

Fokus keeps its settings and your material library here:

| System | Folder |
|---|---|
| macOS | `~/Library/Application Support/fokus` |
| Windows | `%APPDATA%\fokus` |
| Linux | `~/.config/fokus` |

## Your first job

1. **Connect the laser.** Switch it on and plug its USB cable into your computer. Fokus finds it
   by itself; the top right then shows *Idle*. Close LightBurn or LotusCut
   first: only one program can use the laser at a time.
2. **Choose the material** at the top of the right panel. It decides how fast and how strong the
   laser works, so you never have to type speeds or powers yourself.
3. **Make your design.** Draw with the tools on the left, or open an SVG file.
4. **Say what each colour does.** Every colour is a layer. In the right panel pick *Cut*, *Mark*
   (a fine line on the surface), *Engrave* (filled areas, line by line) or *Skip* for each one.
   To change an object's colour, select it and click a colour at the bottom.
5. **Place the head.** Use the arrow keys on the laser to move the head over the spot on your
   material where the design should go. The 3 × 3 picker above *Start job* says which point of
   the design sits under the head (normally the middle).
6. **Frame.** Click *Frame*: the head drives once around your design with the laser off. Move the
   head and frame again until it fits.
7. **Start.** Click *Start job…*, go through the checklist and start. The right panel shows the
   progress, with *Pause* and *Stop*.

> [!WARNING]
> **Never leave the laser alone while it runs.** Stay at the machine until the job is finished.
> *Stop* in Fokus stops the job; the red emergency stop on the machine always works too.

## Drawing and editing

| Tool | Key | How |
|---|---|---|
| Select | `V` | Click to select, drag to move, drag the corners to resize, drag the round handle above to rotate (Shift: 15° steps). Double-click to edit text or points. |
| Points | `A` | Move single points and their curve handles. Double-click the outline to add a point; right-click a point to make it sharp or smooth or to delete it. |
| Rectangle | `R` | Drag. Shift: square. Rounded corners in the bar at the top. |
| Ellipse | `E` | Drag. Shift: circle. |
| Polygon | `Y` | Drag. Number of sides in the bar at the top. |
| Pen | `P` | Click for corners, drag for curves. Click the first point to close the shape, Enter to finish. |
| Text | `T` | Click and type right on the canvas. Font, size, bold and italic are in the bar at the top. |

- The bar at the top shows position and size in millimetres; type exact values there. The lock
  keeps the proportions.
- **Right-click** anything for more: copy, paste, duplicate, bring to front, rotate, flip, group,
  convert to path, colour.
- Mouse wheel to zoom, Space + drag (or the right mouse button) to pan. The buttons at the bottom
  right fit the design or the whole bed into view.
- Arrow keys nudge the selection by 1 mm (Shift: 10 mm).
- **Lock** an object (the lock in the bar at the top, or right-click → *Lock*) so it can't be
  picked, moved or deleted by accident, like the outline of your board. Right-click it to unlock.
- **Text on a circle or curve:** select a text together with a circle, a line drawn with the pen or
  any other shape, and choose *Put text on shape* in the bar at the top or in the right-click menu
  (with a locked shape: select the text, right-click the shape). Text lying in a shape goes inside
  its edge. The button with the A on an arc has the settings: a circle of any diameter without a
  shape, inside or outside, position, distance. The text can still be edited.
- **Fill a shape with copies:** select what to copy (a star, or a group), then right-click the
  locked board → *Fill shape with selection…*. Fokus places as many copies as fit, with the spacing
  you choose, around whatever already lies in the board. Allow turning and it finds the angles
  itself, also pairs turned against each other, like stars point to notch. It searches for up to
  30 seconds, showing the best count so far; *Done* takes it whenever you like. Without a lock,
  select the board together with what to copy. Set the board's layer to *Skip* if it's only there
  to show the material.

| Shortcut (⌘ on Mac, Ctrl elsewhere) | |
|---|---|
| ⌘Z / ⇧⌘Z | Undo / redo |
| ⌘C / ⌘X / ⌘V / ⌘D | Copy / cut / paste / duplicate |
| ⌘A | Select all |
| ⌘G / ⇧⌘G | Group / ungroup |
| ⌘] / ⌘[ | Bring to front / send to back |
| ⌘N / ⌘O / ⌘S / ⇧⌘S | New / open / save / save as |
| Delete or Backspace | Delete |

### Projects, materials and settings

- **Save** keeps your work as a `.fokus` project: the design, what every colour does, the
  material and the start point. Text is stored with its letter shapes, so a project looks the
  same on a computer without that font, and images are stored inside the project. **Open** reads
  `.fokus` projects, `.svg` and `.dxf` designs, images and `.rd` job files (as a preview). The **⋮** menu has *Save as* and *Export job file (.rd)*.
- **Materials** (top right) opens the material library. It comes with the settings for the
  materials in our workshop, taken from the machine's reference sheet; those marked *untested*
  haven't been tried on our laser yet. Adjust them, add your own or copy existing ones; a value
  changed from what Fokus shipped with gets a ↶ button that puts the original back. To change speed
  or power for one job only, say for denser wood, click the small triangle under a layer: the
  library stays as it is, the layer is marked *adjusted*, and each changed value has its own ↶ back
  to the material's value.
- **Settings** (the gear) has the laser connection, which corner is the machine's origin, the
  language (follows your system unless you choose) and light or dark mode.

## When something doesn't work

- **"Laser offline", or the laser isn't found:** check the laser is on and the USB cable is
  plugged in, and close LightBurn or LotusCut. In *Settings* you can pick the port by hand and
  click *Connect*.
- **"Connection problem" while a job runs:** USB connections next to a laser sometimes drop out
  for a moment. The laser has the whole job and carries on; Fokus reconnects by itself and tells
  you to check the piece afterwards.
- **The design ended up in the wrong place:** the job starts where the head is, with the design's
  green start point under it. Where the design sits on the screen doesn't matter, and the screen
  doesn't show where the head is. Use *Frame* before every job.
- **Engraving too light or too dark, or a cut doesn't go through:** check the focus first (set it
  with the focus gauge for your material's thickness), then adjust the layer's speed and power.

### Asking for help

*Settings → Help → Copy diagnostics* puts what someone needs to help you on the clipboard: the
version, the laser's state, this design's settings and the end of the log. Fokus keeps that log,
`fokus.log`, in its settings folder. It records connections, jobs, opened files, updates and
crashes, and never your drawings.

### What has been tested

On our laser: cutting and engraving (also text set in Fokus), sending over USB, start points,
framing, pause and resume, stop, and reconnecting after the USB cable was pulled. Not yet tried
on our laser: photo engraving, test grids and kerf compensation. Not yet tried with a laser: the
Windows and Linux builds.

## How it works

```
fokus/          the desktop app (Rust and egui): canvas, layers, materials, jobs
  locales/      the English and German texts (Fluent files)
ruida/          the Ruida protocol: .rd job files, the USB connection, status and job sending
assets/brand/   the app icon, wordmark and DMG background, generated from scripts
packaging/      what goes into the downloads (DMG, Windows installer, AppImage) and how updates work
tools/          fokus-sign, which signs the downloads for the updater
```

A design is a set of shapes, each with a colour. When you start a job, Fokus turns every colour
into a layer with the material's settings for its operation: cut and mark layers become
toolpaths, engrave layers are filled line by line. The [`ruida`](ruida/) crate writes that as a
Ruida job file, the same format LightBurn writes, and sends it to the controller over USB,
watching its status until the job is done. The protocol is based on the community's reverse
engineering, mainly [MeerK40t](https://github.com/meerk40t/meerk40t)'s Ruida driver, and checked
against real LightBurn jobs for our controller.

## Development

```bash
cargo run -p fokus                                  # run the app
cargo test --workspace                              # all tests
cargo run -p fokus -- design.svg --export job.rd --material "Pappelsperrholz 4 mm"   # a job file without the window
cargo run -p ruida --bin rd-dump -- job.rd --svg preview.svg                         # decode a job file
cargo run -p ruida --bin rd-status -- --watch                                        # read-only machine status
```

Linux needs `libudev-dev libgtk-3-dev libxkbcommon-dev pkg-config` to build.

Nothing runs on a push. *Actions → CI → Run workflow* runs the tests on Windows, macOS and
Linux; *Actions → Release builds → Run workflow* builds the downloads for all platforms as
workflow artifacts; publishing a GitHub release (with a tag like `v0.1.0`) runs the same workflow and
attaches them to the release. [`scripts/package.sh`](scripts/package.sh) packages one platform
locally (the DMG needs `dmgbuild`, which it installs on first use). The brand art is generated;
see [`assets/brand/README.md`](assets/brand/README.md) to change or rebuild it. More about the
app's structure is in [`fokus/README.md`](fokus/README.md), about the protocol in
[`ruida/README.md`](ruida/README.md).

## Credits

- [Inter](https://rsms.me/inter/) by Rasmus Andersson, the typeface of the app and the wordmark,
  under the SIL Open Font License ([`fokus/fonts/LICENSE.inter`](fokus/fonts/LICENSE.inter)).
- [Lucide](https://lucide.dev) icons, under the ISC License
  ([`fokus/icons/LICENSE.lucide`](fokus/icons/LICENSE.lucide)).
- [MeerK40t](https://github.com/meerk40t/meerk40t) (MIT License), whose Ruida driver much of
  the protocol work is based on.
- Built with [egui](https://github.com/emilk/egui), [usvg / resvg](https://github.com/linebender/resvg)
  and [serialport](https://github.com/serialport/serialport-rs).

## Licence

Fokus is free software under your choice of the [MIT License](LICENSE-MIT) or the
[Apache License 2.0](LICENSE-APACHE). Use it, change it and pass it on; keep the copyright notice.
Contributions are accepted under the same terms.

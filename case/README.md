# slate case

a back shell that screws onto the screen, plus a desk stand. everything is in `slate-case.scad` (openscad, parametric); ready-made STLs are in `stl/`.

| front | back | inside |
|---|---|---|
| ![](preview-front.png) | ![](preview-rear.png) | ![](preview-inside.png) |

## parts

| file | what | print |
|---|---|---|
| `stl/fit.stl` | 1.2 mm test plate: outline + every hole | print this first, ~10 min |
| `stl/back.stl` | back shell, holds the ESP32-P4-Pico + usb-c breakout | back face down (as exported), no supports |
| `stl/stand.stl` | stand, leans the screen back at 60° | flat side down (as exported), no supports |

0.2 mm layers, 3 walls, 15–20 % infill is plenty. PETG or PLA. the back shell's outer chamfer and the stand's ramps stay at or under 45°, and the vent slots, label and screw counterbores are on the bed side, so nothing needs supports.

## hardware

- 4× **M2.5×16** screws into the screen's standoffs (socket or pan head, head ≤ 4.6 mm)
- 4× **M2×6** self-tapping screws for the P4-Pico
- 2× **M2.5×5** self-tapping screws for the usb-c breakout
- optional: 4× 8 mm rubber feet (the stand has 1 mm recesses for them)

## parts this was designed around

- screen: waveshare **5-DSI-TOUCH-A** (sku 31669): 129 × 72.8 mm, R4 corners, 5.6 mm thick at the edge, M2.5 standoffs sticking out 5 mm
- board: waveshare **ESP32-P4-Pico** (sku 32101): 57.3 × 21 mm
- breakout: adafruit usb-c breakout (the drawing in this folder): 12.7 × 21.59 mm, holes 16.51 mm apart

## layout (looking at the screen from the front)

- **left side:** the main usb-c port (the breakout). this is the cable to the computer
- **right side:** the P4-Pico's own usb-c, for flashing and serial logs
- the P4-Pico sits right under the screen's connector window, so the DSI ribbon only has to fold once
- vents behind the P4-Pico, "slate" on the back

## wiring

breakout → P4-Pico's 4-pin "USB" connector:

| breakout | P4-Pico |
|---|---|
| VBUS | V (VCC) |
| GND | G |
| D− | D− |
| D+ | D+ |

leave CC1/CC2 alone: the breakout already has the 5.1 k pull-downs that make a usb-c charger/host give it 5 V. the screen's DSI ribbon goes to the P4-Pico's DISPLAY connector the same way it does now.

## assembly

1. screw the breakout (connector against the left wall) and the P4-Pico (usb-c against the right wall) onto their bosses
2. wire the breakout to the P4-Pico, plug in the DSI ribbon (and the screen's power lead if you use it)
3. put the shell on the screen's back and screw the M2.5s in from the outside

the shell has screw bosses for **both** of the screen's standoff patterns: the 4 corner ones (117 × 61 mm) and the 4 inner raspberry-pi-pattern ones (58 × 49 mm). waveshare's drawing only labels the inner ones as M2.5, so use whichever 4 are actually threaded on yours. all 8 is fine too.

## before you print the big part

these numbers came from waveshare's drawings, not from measuring real parts. print `fit.stl` and check:

- **the 8 standoff holes** line up with the screen's standoffs. lay the plate on the screen's back with the side that was facing up on the printer touching the screen
- **the P4-Pico's 4 holes** line up with the board. waveshare's drawing doesn't give the hole spacing along the length; it's measured from the image as 54.08 × 17.78 mm, ±0.3 mm or so
- **the breakout's 2 holes**

if something's off, change it in `slate-case.scad` (or in openscad's customizer panel) and re-export.

## changing things

the useful parameters:

| parameter | default | what |
|---|---|---|
| `depth` | 20 | shell depth. the P4-Pico + connectors need about 11 mm, and the screen's standoffs reach 5 mm in |
| `fit` | 0.2 | how much smaller than the screen the shell is per side, so it doesn't stick out |
| `scr_standoff` | 5 | standoff length. the screw bosses stop just short of it |
| `pico_holes` | [54.08, 17.78] | P4-Pico hole spacing |
| `pico_standoff` | 3 | raise this if your P4-Pico has pin headers soldered on |
| `tilt` | 60 | screen angle on the stand, from the desk |
| `stand_w` | 96 | stand width |
| `label` | "slate" | text on the back (empty = none) |
| `vents` | true | vent slots |

export from the command line:

```sh
nix shell nixpkgs#openscad -c openscad -D 'part="back"'  -o stl/back.stl  slate-case.scad
nix shell nixpkgs#openscad -c openscad -D 'part="stand"' -o stl/stand.stl slate-case.scad
nix shell nixpkgs#openscad -c openscad -D 'part="fit"'   -o stl/fit.stl   slate-case.scad
```

`part="assembly"` (the default) shows everything together, with stand-ins for the screen and boards.

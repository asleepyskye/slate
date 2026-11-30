# slate case

a back shell that screws onto the screen, plus a desk stand. the usb-c cable plugs into a pocket in the back, so the plug sits flush and the cable runs down behind the stand, like a stream deck. everything is in `slate-case.scad` (openscad, parametric); ready-made STLs are in `stl/`.

| front | back | inside |
|---|---|---|
| ![](preview-front.png) | ![](preview-rear.png) | ![](preview-inside.png) |

## parts

| file | what | print |
|---|---|---|
| `stl/fit.stl` | 1.2 mm test plate: outline + every hole | print this first, ~10 min |
| `stl/back.stl` | back shell, holds the ESP32-P4-Pico + usb-c breakout | back face down (as exported), no supports |
| `stl/stand.stl` | stand, leans the screen back at 60° | flat side down (as exported), no supports |

0.2 mm layers, 3 walls, 15–20 % infill is plenty. PETG or PLA. the back shell's outer chamfer and the stand's ramps stay at or under 45°, and the vent slots, label, cable pocket and screw counterbores are on the bed side, so nothing needs supports. the pocket's roof is a 15 mm bridge, which any printer handles. the back edge is a 4.5 mm round that starts as a 45° bevel at the bed, so it prints without supports too.

## hardware

- 4× **M2.5×10** screws into the screen's 4 corner standoffs (socket or pan head, head ≤ 4.6 mm)
- 4× **M1.6×4** self-tapping screws for the P4-Pico (M2 doesn't fit through its holes)
- 2× **M2.5×5** self-tapping screws for the usb-c breakout
- optional: 4× 8 mm rubber feet (the stand has 1 mm recesses for them)

## parts this was designed around

- screen: waveshare **5-DSI-TOUCH-A** (sku 31669): 129 × 72.8 mm, R4 corners, 5.6 mm thick at the edge, M2.5 standoffs sticking out 5 mm
- board: waveshare **ESP32-P4-Pico** (sku 32101): 57.3 × 21 mm
- breakout: adafruit usb-c breakout (the drawing in this folder): 12.7 × 21.59 mm, holes 16.51 mm apart
- cable: a usb-c plug whose moulded part is at most about 14.5 × 8.5 mm (most are 12 × 6.5)

## layout (looking at the screen from the front)

- **back, left of centre:** the cable pocket. the breakout is mounted **upside down** above the pocket's top end, with its usb-c facing down into the pocket. the plug lies flat in the pocket, flush with the back, and the cable leaves at the bottom edge (or out the back) and through a slot in the stand
- the P4-Pico's own usb-c (flashing, serial logs) faces the right wall but has no hole; take the back off to reach it
- the P4-Pico lies component side up under the screen, and its DSI ribbon goes straight up from its DISPLAY connector to the screen's connector, which is just left of it (seen from the front)
- vents behind the P4-Pico, "slate" on the back
- the shell is 14 mm deep (19.6 mm with the screen), down from 20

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

1. desolder the P4-Pico's white 2-pin speaker plug (on its underside, at the 4-pin usb end). the board sits low to give the display ribbon room, and that plug is too tall for it
2. screw the breakout on **upside down** (components towards the back of the case) onto its 2 bosses, so its usb-c pokes through the opening at the top of the pocket. then the P4-Pico, usb-c against the right wall
3. wire the breakout to the P4-Pico, plug in the DSI ribbon (and the screen's power lead if you use it)
4. put the shell on the screen's back and screw the M2.5s in from the outside

the shell screws to the screen's 4 corner standoffs (117 × 61 mm). the 4 inner raspberry-pi-pattern standoffs (58 × 49 mm) just rest on solid pads inside, so the back has no holes there. `inner_screws = true` puts those holes back.

## before you print the big part

these numbers came from waveshare's drawings, not from measuring real parts. print `fit.stl` and check:

- **the 8 standoff holes** line up with the screen's standoffs. lay the plate on the screen's back with the side that was facing up on the printer touching the screen
- **the P4-Pico's 4 holes** line up with the board. waveshare's drawing doesn't give the hole spacing along the length; it's measured from the image as 54.08 × 17.78 mm, ±0.3 mm or so
- **the breakout's 2 holes** (on the plate it's drawn the way it sits in the case, connector edge towards the bottom)

if something's off, change it in `slate-case.scad` (or in openscad's customizer panel) and re-export.

## changing things

the useful parameters:

| parameter | default | what |
|---|---|---|
| `depth` | 14 | shell depth. the P4-Pico + connectors reach about 8.4 mm, the screen's back board comes 2.2 mm in from the other side, and its standoffs 5 mm |
| `fit` | 0.2 | how much smaller than the screen the shell is per side, so it doesn't stick out |
| `scr_standoff` | 5 | standoff length. the screw bosses stop just short of it |
| `pico_holes` | [54.08, 17.78] | P4-Pico hole spacing |
| `pico_standoff` | 1.4 | how far the P4-Pico sits above the floor. low so the display ribbon has room to bend; needs the speaker plug removed |
| `sd_from`, `sd_to`, `sd_w`, `sd_pocket` | 7, 19, 15, 0.75 | pocket in the floor under the P4-Pico's sd card slot (mm from its usb-c end, width, depth) |
| `pocket_x` | 39.5 | where the cable pocket sits, left to right (seen from the front) |
| `pocket_len` | 34 | how far up the back the usb-c sits, i.e. how long a plug fits flat in the pocket |
| `plug_w`, `plug_t` | 15, 8.6 | pocket size; widen it if your cable's plug is chunkier |
| `round_r` | 4.5 | radius of the rounded back edge. much bigger and the corner screw counterbores cut into it |
| `inner_screws` | false | holes for the 4 inner standoffs as well |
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

`part="assembly"` (the default) shows everything together, with stand-ins for the screen, the boards and a plugged-in cable.

the screen's connector position and the P4-Pico's connector layout come from waveshare's drawings (the 5-DSI-TOUCH-A dimension pdf and the P4-Pico size image). component heights on the P4-Pico aren't in any drawing; the 8.4 mm figure assumes its tallest part on top (the 4-pin usb socket) is about 3.4 mm, and the sd pocket assumes the slot underneath is at most 1.9 mm tall and sits 9.6–16.5 mm from the usb-c end (read off waveshare's board photo).

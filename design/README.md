# The screen's design

`demo/` is the meter's screen as a live page: the design the firmware's UI (`src/app/meter/ui`) is built from, on a
simulated meter. It is where a change to the screen is tried, looked at and agreed before it is built in Slint, and
where the next screens are drawn first.

## Running it

From the repository's root (the page takes its fonts from `src/app/meter/ui/fonts`):

```sh
python3 -m http.server 8858 --bind 127.0.0.1
```

then open <http://127.0.0.1:8858/design/demo/>. Nothing is installed and nothing is fetched from the network.

- Tap the screen like the meter. Pull the handle in the middle of the rail down for the curtain.
- On the trend: drag to look back, scroll or pinch to change the span, double-tap for now.
- *Palette* shows the screen in each of the firmware's themes; *Signal* changes what the simulated meter reads; *Hard
  cases* pins the states that are hard to lay out (the widest values, a remote user in control, many messages); *A
  program* plays one connected over SCPI (REMOTE, a lockout, the display off, asking where the meter is), and *SHIFT
  key* is the panel's LOCAL then.
- The limit test is the section's Limits tab: its lamp fills once a verdict has held for the steady time, which counts
  a part. Its sounds (Settings > Sound) play in the browser as the meter plays them on its buzzer, once the page
  has had a first click; the side panel lists what was heard. *Signal: Probing* moves the reading in and out of the
  limits as probes on parts do.
- *Signal: Flicker at 8 Hz* is a load whose power changes where the power functions cannot follow it: DC and AC power
  read OL and say why.
- `#pal=light&sig=steady` in the address opens it in a palette and a signal; `#set=cal` opens a settings section, and
  `#set=cal:cal-dcv-0` a page in it (the calibration of DC volts' 100 mV range).

## The files

| File | What |
|---|---|
| `palettes.js` | the palettes: each a set of colours by what they are for |
| `sim.js` | the simulated meter: functions, ranges, a signal, readings at the rate's pace, statistics, a 2ND measurement, power's volts and amps and its energy |
| `screen.js` | the screen's markup from the meter's state: the rail, the reading card, the section with its tabs, the function keys, the lists, the curtain, the settings with Help's words and the keyboards, the power menu |
| `live.js` | the loop: fills the screen's hooks every frame, draws the charts, handles the buttons, the curtain and the gestures |
| `qr.js` | the QR code of the curtain's Network pane |
| `cal.js` | the settings' Calibration section: each range's values with the factory's points and the user's measurements, the popup that measures one, power's steps, the export |
| `caldata.js` | the factory calibration it shows: the points of the files in `src/kernel/sunxi/caldata` (made by the snippet below) |
| `usens.js` | the user's sensors: their pages, the curve, a point's popup |
| `helpdraw.js` | Help's circuits for current and power |
| `files.js` | the USB stick's files: the list, its order, a file's menu |
| `pickers.js` | the date's and the time's pickers |
| `demo.css`, `index.html` | the styles and the page |
| `icons/` | the status, curtain, settings and file icons, each in one colour |
| `../help/binding-posts.svg` | the meter's binding posts - the sense pair over the current jack and the input - for help pages; each post an id to light |

## The design, in short

- **One grid:** 4 px at the screen's edges, 8 px between things, twelve key columns; cards with 16 px of padding and
  8 px corners. A button is 34 px on the rail and 44 px in the content, and takes a finger on 44 px either way.
- **Flat:** fills and lines, no gradients, no glow, no shadows.
- **Values never jump:** fixed places, a number right-aligned to its unit, labels centred on what they label with
  their units and minus signs hung outside the centring.
- **Words:** sentence case for names and tabs, capitals for commands (CLEAR, the rail).
- **Colour is a palette's, never a component's:** `palettes.js` names each colour by what it is for.

## The demo and the firmware

The firmware's themes are these palettes: `src/app/meter/src/theme.rs` holds the same table, and its tests compare the
two and hold every pair that must be read to a contrast. A colour changed here is changed there in the same commit.

The numbers are the firmware's own, not the demo's. The simulated meter is there to move the screen; how a reading
is rounded, which places it has and what its specification is come from the measurement core (`docs/resolution.md`,
`docs/accuracy.md`). Where the two differ, the firmware is right:

- the bar graph starts at the left for the functions that read one way; the demo's always starts at its centre;
- the specification's lines say what the firmware adds at the faster rates, and why there is no figure when there is
  none;
- looking back in the trend, the firmware's tab row offers LIVE and its plot shows what the cursors read; while REL is
  on the row names the reference;
- the trend's value scale takes three to six round steps, and its times share one unit;
- a frequency and a period have no bar graph: their duty cycle and pulse width stand in its place.

## The calibration data

`demo/caldata.js` holds the points of `src/kernel/sunxi/caldata/cali_*_*.cal` (records of 24 bytes: u32 function, u32
range, f64 count, f64 reference, little-endian). From the repository's root

```sh
python3 - <<'EOF'
import glob, json, os, re, struct
out = {}
numbers = lambda p: re.findall(r"\d+", os.path.basename(p))
for p in sorted(glob.glob("src/kernel/sunxi/caldata/cali_*_*.cal"), key=lambda p: [int(x) for x in numbers(p)]):
    f, r = numbers(p)
    b = open(p, "rb").read()
    points = (struct.unpack_from("<IIdd", b, o)[2:] for o in range(0, len(b) - 23, 24))
    out[f"{f}_{r}"] = [[round(c, 3), v] for c, v in points]
print("\n".join(f"  '{k}': {json.dumps(v, separators=(',', ':'))}," for k, v in out.items()))
EOF
```

prints the lines that go between `const CALDATA = {` and `};`.

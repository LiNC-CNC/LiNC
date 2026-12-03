**LiNC 0.4.0** — a modelled cycle time, a program that has to pass a syntax check, and a coordinate matrix beside the toolpath.

LiNC is a control station for LinuxCNC machines, written in Rust with `egui`.
It is built around a physical CNC control panel: the panel owns E-stop, jog,
feed and mode, and the HMI shows machine state, the program, the toolpath and
the probing workflows. Every action has a keyboard path.

It is already running on the author's physical mill, **in trial use**. Treat
this release as trial software on a real machine: read the safety disclaimer in
the README, keep the machine's own safety circuits in place, and verify your
profile on your machine before running production work.

## Highlights

- **A modelled cycle time.** The bottom bar's remaining time is planned from the
  program instead of extrapolated from the average line rate: each block's own
  feed word (`F` under G94, `F*S` under G95, the whole block under G93), arcs by
  their sweep, rapids at the INI's `MAX_VELOCITY`, dwells as holds. Rapid, feed
  and hold are stored apart and the overrides are applied where the figure is
  read, so a knob turned mid-run moves it on the frame that reads it, and an
  `M49` reads as 100%. Each finished stretch is measured against the plan at the
  overrides it ran at — the machine's own ramping and cornering, not the knob —
  and kept per move, keyed by line and ordinal, in `<profile>.cycletime.toml`
  under a hash of the program text, so a second run starts calibrated and a loop
  body's next pass plans where it actually stands. A ratio outside 0.3–4.0 is an
  event, not a rate, and is dropped. The clock reads elapsed over the estimate,
  `CYCLE 0:01:12 / ~0:04:52`; the tilde stays, because the run is measured and
  the rest is modelled.

- **A program has to pass a syntax check before the interpreter gets it.** Three
  layers, because the preview parser caught 6 of 28 common error classes:
  `linc-core::lint` reads every block on its own and reports all faults at once,
  each with the byte span of the offending word, and cannot invent an error from
  the program's history; the preview parser still reports the one fault that
  stops the drawing; `linc-core::verify` runs `rs274 -g` with the machine INI on
  a temporary copy and matches the echoed block back to a line, killed at
  `program.verify_timeout_ms` and serialised, because two instances started
  together crash with `SIGBUS`. Every fault is marked in the editor — red line
  wash, red gutter number, the word underlined — with the full message in an
  opaque box under the block, and `Ctrl+PgUp`/`Ctrl+PgDn` walk them. The gate is
  the load, not the key: a refused file still opens with its faults marked and
  the interpreter never gets it. A toolpath that leaves the INI's travel box is
  a fault on the same list, and `linc.program-ok` closes the HAL side of the
  gate through `and2.cycle_permit`/`and2.resume_permit`.

- **Cycle start belongs to the HMI.** It reached `halui.program.run` as a HAL
  edge, which nothing could refuse and nothing could explain. It is a
  `MachineCommand` now, checked against the machine and the program, sent as
  `EMC_TASK_PLAN_RUN` — or as `EMC_TASK_PLAN_RESUME` when the program is held —
  and refused with the one thing to fix named in the bar. `linc-panel` holds
  `cnc_panel.cycle_start` for 200 ms per press, so a tap shorter than the HMI's
  20 Hz snapshot still arrives. A program that dies mid-run now holds the
  machine (`EMC_TASK_PLAN_PAUSE`) instead of running out the moves the planner
  already held, and the controller's own words reach the log. The top bar
  carries `PROG OK` beside the program it is about.

- **A coordinate matrix as MAIN's second face.** `MAIN` pressed on the page it
  already opened walks between the dashboard and four cards: WORK COORDINATES
  named with the active WCS, MACHINE COORDINATES, DISTANCE TO GO and TOOL
  OFFSETS. It is offered in AUTO and MDI and, since this release, on the manual
  screens, which keep a column of toolpath beside it. The active WCS edits in
  place — click a row or its letter, type an expression, Enter writes it back
  through `SetWorkPosition` — and the choice of face is `main_view`, a
  preference that survives a restart. The card is called TOOL OFFSETS because
  the rows are the offsets the tool table carries, not just the length.

- **Tool offsets in X and Y.** The offset words in a tool-table row are what
  `G43` adds per axis, not only Z. The INI's tool-table schema declares them
  (the mills `TXYZDR`), `linc-core` reads what it names, and the pages show the
  offset axes the file declares instead of a fixed set. The radius cutter
  compensation is the last row, half the diameter on a mill and the nose radius
  on a lathe; an offset the row does not carry shows a dash rather than a zero
  the controller would add anyway.

- **Work offsets written in absolute machine units.** `G10 L2` and `G10 L20` are
  read in the interpreter's modal units and add in G91, so a machine left in G20
  stored every millimetre value times 25.4: a typed `Z-100` became `-2540`, and
  a row write carried every axis with it. Every offset block now opens with
  `G90` and the units code matching `[TRAJ] LINEAR_UNITS`, and the modal units
  are put back afterwards, so a loaded inch program keeps its own units across
  an offset edit.

- **Machine fixes from the mill.** `E-STOP ?` now appears only on a machine
  whose chain loses its power with the cabinet (`[ui]
  estop_unknown_when_cabinet_off`), so a mushroom hardwired to a live rail is
  not hidden behind a question mark; the session survives the machine-on drop
  E-stop causes; the limits override is armed from MANUAL, where task accepts
  it, and the joint's own bit is polled instead of trusting the echo; every
  interlock gate these files create is added to a thread (`addf`, or it never
  evaluates and holds `halui.program.run` low for ever) and `linc.program-ok` is
  published by the backend loop; flood and lube stay gated on machine-on; the
  panel link resyncs on a late reply instead of closing the port, and the jog
  cross and direction LEDs follow the reference driver.

## Commits since 0.3.0

- `feat(core)`: plan the cycle time from the program's own words
- `feat(program)`: gate the load on three layers of syntax check
- `feat(core)`: send cycle start as a command instead of sampling the key
- `feat(linuxcnc)`: hold the program on a fault, and run it on a command
- `feat(ui)`: an alternate MAIN dashboard and a TLO card
- `feat(ui)`: edit the active WCS from the coordinate matrix
- `feat(ui)`: refuse a program the machine cannot reach
- `feat(core)`: X and Y tool offsets from the tool table
- `fix(core)`: follow the interpreter on G53 and on rounded arc radii
- `fix(linuxcnc)`: write work offsets in absolute machine units
- `fix(hal)`: publish `linc.program-ok` from the loop
- `fix(hal)`: put the interlock gates in a thread
- `fix(recovery)`: arm the limits override from manual mode
- `fix(panel)`: resync the reply and keep the link up
- `feat(panel)`: jog cross and direction LEDs
- `fix(ui)`: only ask about E-stop where the chain loses power
- `fix(ui)`: hand the keyboard back when an in-place DRO edit closes
- `build(deb)`: rebuild a dirty tree instead of trusting mtimes

## Assets

- `LiNC-0.4.0-x86_64.AppImage` — demo build with the HMI and the simulated CNC
  panel. It needs glibc 2.35 or newer (measured: `GLIBC_2.35`) and no LinuxCNC,
  HAL or serial port; run it on a desktop to explore the screens. It starts the
  way a cabinet is found: emergency stop latched and power off.

  SHA256: `cc3f4384ea712aae8ff933d6e4e25b8c66fe3edbd0be5629f795de01ab2372c2`

- `linc_0.4.0_amd64-bookworm.deb` — machine package for Debian 12 (bookworm),
  `amd64`, built inside the bookworm image so it links that release's glibc
  (`libc6 >= 2.35`) and `linuxcnc-uspace` 2.9. The HMI and panel binaries are
  installed under `/usr/bin` and the example profile under `/usr/share/linc`.

  SHA256: `ab711f19b22133425eb37154a271576ebe05baafdf443fd513a8fb8032b3e4e2`

- `linc_0.4.0_amd64-trixie.deb` — machine package for Debian 13 (trixie),
  `amd64`, with the same contents built against that release (`libc6 >= 2.39`,
  `linuxcnc-uspace 1:2.9.4`).

  SHA256: `2d05d0424f72045c72aa89dd6a4ef74f1e7432c943adfd88257144ede41967c6`

Both packages carry the same file name inside the archive; the release renames
them by Debian release. Installing on a machine still means building or
installing the package for that machine's own LinuxCNC tree and supplying its
profile. See the README and `CONFIGURATION.md`; the LinuxCNC INI stays
authoritative for travel, units, spindle and tool data.

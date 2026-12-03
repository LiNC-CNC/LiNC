**LiNC 0.2.0** — clickable sidebar shortcuts, tool-table search, per-axis servo load.

LiNC is a control station for LinuxCNC machines, written in Rust with `egui`.
It is built around a physical CNC control panel: the panel owns E-stop, jog,
feed and mode, and the HMI shows machine state, the program, the toolpath and
the probing workflows. Every action has a keyboard path.

It is already running on the author's physical mill, **in trial use**. Treat
this release as trial software on a real machine: read the safety disclaimer in
the README, keep the machine's own safety circuits in place, and verify your
profile on your machine before running production work.

## Highlights

- **Clickable sidebar shortcuts.** Every row in the `SHORTCUTS` pane that names
  a single command now runs it with the mouse: view toggles, `FIT`,
  `CLEAR TRAIL`, `BOUNDS`, `REMAINING`, the following-error pane, the lathe
  toggles, `SAVE`/`UNDO`/`REDO`/`UNLOAD`, `BROWSER`, `MESSAGES`, and the
  page-local commands (`COPY`, `RENAME`, `LOAD + G43`, `RUN PROBE`,
  `APPLY RESULT`, `SEARCH`, `FASTER`, `ACTIVATE`, `ZERO ALL`, …). A click and a
  key run the same dispatch, so they cannot disagree; clickable rows highlight
  on hover and show the pointer cursor. Rows that name a gesture (`PAN`,
  `ZOOM`, the arrow keys, the multi-key log filters) stay legends.
- **Tool-table search** that filters like the G-code help index, on tool
  number, pocket, description and type, and keeps `T`, `Z` and the editor on
  the row under the cursor.
- **Per-axis servo load** in the `JOG` and `MPG` readouts, read from HAL pins.
- **Hard-limit recovery** from a tripped axis: a dialog that arms the override
  and issues at most four 5 mm increments away from the limit.
- **Spindle inhibited for the whole tool change**, on every panel profile.
- **The tool in the spindle survives a reboot**: the remembered tool is
  restored with `M61` and `G43` once the machine is on, homed and idle.
- **Clickable probe category tabs**, and a move bar that starts from empty at
  every block.

## Commits since 0.1.0

- `feat(ui)`: make the sidebar shortcuts clickable
- `fix(ui)`: reset the move bar at every block
- `fix(hal)`: thread the tool-change inhibit
- `feat(ui)`: stack the servo load under the coordinates in JOG and MPG
- `feat(tools)`: search the tool table like the G-code help index
- `fix(tools)`: bound and name the tool restore after a reboot
- `feat(hal)`: hold the spindle off during a tool change
- `feat(hal)`: read per-axis load from HAL pins
- `feat(recovery)`: recover a joint from a tripped hard limit
- `docs`: add a photo of LiNC on the mill's control panel
- `feat(probe)`: make the category tabs clickable

## Assets

- `LiNC-0.2.0-x86_64.AppImage` — demo build with the HMI and the simulated CNC
  panel. It needs glibc 2.35 or newer and no LinuxCNC, HAL or serial port; run
  it on a desktop to explore the screens. It starts the way a cabinet is
  found: emergency stop latched and power off.

SHA256: `949fca3ea8feebcf8e3de57f08a47c6cc6b5dbed91d751bf5fa7203e6785b5c3`

Installing on a machine is built from source with that machine's own profile.
See the README and `CONFIGURATION.md`; the LinuxCNC INI stays authoritative for
travel, units, spindle and tool data.

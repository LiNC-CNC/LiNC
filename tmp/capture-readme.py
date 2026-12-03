#!/usr/bin/env python3
"""Re-capture the README screenshots (and the panel) under Xvfb.

    python3 tmp/capture-readme.py [section ...] [--keep] [--face dashboard]

Sections: machine matrix program tools offsets diagnostics help probe files panel mdi
Without sections every one runs. Runtime state goes to tmp/, never to the
operator's ~/.config, through tmp/profiles/readme.toml.
"""

from __future__ import annotations

import base64
import importlib.util
import json
import os
import subprocess
import sys
import time
import types
from pathlib import Path
from typing import Any

ROOT = Path("/home/jack/CNC/LiNC")
OUT = ROOT / "tmp/shots"
OUT.mkdir(parents=True, exist_ok=True)
PROFILE = ROOT / "tmp/profiles/readme.toml"
PREFS = ROOT / "tmp/readme-preferences.toml"

spec = importlib.util.spec_from_file_location("smoke", ROOT / "scripts/mcp-smoke.py")
assert spec is not None and spec.loader is not None
smoke = importlib.util.module_from_spec(spec)
spec.loader.exec_module(smoke)
smoke.ARGS = types.SimpleNamespace(keep=False)  # type: ignore[attr-defined]

binaries = ROOT / "target/release"
sandbox = smoke.Sandbox(keep=False)
xvfb = panel = hmi = None
mcp: Any = None

SECTIONS = [
    "machine", "matrix", "program", "tools", "offsets",
    "diagnostics", "help", "probe", "files", "mdi", "panel",
]


def start_xvfb(width: int = 1600, height: int = 1000):
    """A 1600x1000 Xvfb: the capture size, and large enough that the panel
    window can be grown to it (smoke's own helper is 1280x720)."""
    read_fd, write_fd = os.pipe()
    process = subprocess.Popen(
        ["Xvfb", "-displayfd", str(write_fd), "-screen", "0",
         f"{width}x{height}x24", "-nolisten", "tcp"],
        pass_fds=(write_fd,),
        stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
    )
    os.close(write_fd)
    with os.fdopen(read_fd, "r") as reader:
        number = reader.read().strip()
    if not number:
        process.kill()
        raise RuntimeError("Xvfb did not report a display")
    return process, f":{number}"


def xdo(*args: str, env: dict) -> None:
    subprocess.run(["xdotool", *args], env=env, check=False)
    time.sleep(0.3)


def window_id(env: dict, needle: str) -> str:
    tree = subprocess.run(
        ["xwininfo", "-display", env["DISPLAY"], "-root", "-tree"],
        capture_output=True, text=True, env=env,
    ).stdout
    for line in tree.splitlines():
        if needle in line and line.strip().startswith("0x"):
            return line.strip().split()[0]
    raise RuntimeError(f"window {needle!r} not found")


def shot(name: str) -> None:
    result = mcp.call("linc_screenshot")
    image = next((part for part in result["content"] if part["type"] == "image"), None)
    if image is None:
        raise RuntimeError(f"no image in screenshot reply: {result}")
    try:
        meta = json.loads(result["content"][-1]["text"])["data"]
    except (KeyError, IndexError, ValueError):
        meta = {"width": "?", "height": "?"}
    path = OUT / f"{name}.png"
    path.write_bytes(base64.b64decode(image["data"]))
    print(f"saved {path} ({meta['width']}x{meta['height']}, {path.stat().st_size} bytes)")


def page(name: str, delay: float = 1.2) -> None:
    mcp.call("linc_ui_action", {"action": "page", "page": name})
    time.sleep(delay)


def focus_hmi(env: dict) -> None:
    xdo("windowfocus", window_id(env, "LiNC - "), env=env)
    time.sleep(0.2)


FILE = "3D_Chips.ngc"
LOAD_ROW: int | None = None


def is_target() -> bool:
    return mcp.data("linc_get_program").get("name") == FILE


def dump_state(label: str) -> None:
    current = mcp.data("linc_get_program")
    print(
        f"{label}: name={current.get('name')!r} "
        f"error={current.get('syntax_error')!r} lines={current.get('line_count')}"
    )
    logs = mcp.data("linc_get_logs", {"limit": 25}).get("records") or []
    for record in logs[-12:]:
        print(f"  {record.get('level')} {record.get('target')}: {record.get('message')}")


def load_target(env: dict) -> None:
    """Walk the Files listing (directories first, then names) until the wanted
    program is loaded. With LOAD_ROW set, press that row and stop there: the
    file may be refused, and the screen still has to be captured."""
    page("FILES", 1.6)
    focus_hmi(env)
    if LOAD_ROW is not None:
        for _ in range(LOAD_ROW):
            xdo("key", "Down", env=env)
            time.sleep(0.2)
        xdo("key", "Return", env=env)
        time.sleep(2.5)
        dump_state(f"row {LOAD_ROW}")
        return
    for step in range(12):
        xdo("key", "Down", env=env)
        time.sleep(0.2)
        xdo("key", "Return", env=env)
        time.sleep(2.2)
        if is_target():
            print(f"loaded {FILE} after {step + 1} row(s)")
            return
        dump_state(f"row {step + 1}")
        page("FILES", 1.2)
        focus_hmi(env)
    raise RuntimeError(f"{FILE} never loaded")


def set_face(face: str) -> None:
    """Write the operator's dashboard choice before the HMI reads it."""
    lines = []
    if PREFS.exists():
        lines = [
            line for line in PREFS.read_text().splitlines()
            if not line.startswith("main_view")
        ]
    lines.append(f'main_view = "{face}"')
    PREFS.write_text("\n".join(lines) + "\n")


def start(face: str):
    global xvfb, panel, hmi, mcp
    set_face(face)
    xvfb, display = start_xvfb()
    env = sandbox.env(DISPLAY=display)
    env.pop("WAYLAND_DISPLAY", None)
    env.pop("XDG_CONFIG_HOME", None)

    panel = subprocess.Popen(
        [str(binaries / "linc-panel"), "--config", str(PROFILE),
         "--sim", "--no-hal", "--allow-sim-control", "--window"],
        cwd=ROOT, env=dict(env, LINC_SIM_READY="power", LINC_CONFIG=str(PROFILE)),
        stdout=subprocess.DEVNULL, stderr=subprocess.STDOUT,
    )
    if not smoke.wait_for(sandbox.diag / "panel.sock"):
        raise RuntimeError("panel socket never appeared")

    hmi = subprocess.Popen(
        [str(binaries / "linc"), "--config", str(PROFILE), "--sim", "--no-hal"],
        cwd=ROOT, env=dict(env, LINC_CONFIG=str(PROFILE)),
        stdout=subprocess.DEVNULL, stderr=subprocess.STDOUT,
    )
    if not smoke.wait_for(sandbox.diag / "hmi.sock"):
        raise RuntimeError("HMI socket never appeared")
    time.sleep(3.5)

    xdo("windowsize", window_id(env, "LiNC - "), "1600", "1000", env=env)
    xdo("windowsize", window_id(env, "CNC Control Panel"), "1600", "1000", env=env)
    focus_hmi(env)
    xdo("mousemove", "800", "500", env=env)
    time.sleep(1.2)

    mcp = smoke.Mcp(
        binaries / "linc-mcp", env,
        "--socket", str(sandbox.diag / "hmi.sock"),
        "--panel-socket", str(sandbox.diag / "panel.sock"),
        "--allow-sim-control", "--sim",
    )
    return env


def stop() -> None:
    global xvfb, panel, hmi, mcp
    if mcp:
        mcp.close()
        mcp = None
    for process in (hmi, panel, xvfb):
        if process is not None:
            process.terminate()
            try:
                process.wait(timeout=5)
            except subprocess.TimeoutExpired:
                process.kill()
    hmi = panel = xvfb = None
    sandbox.cleanup()
    time.sleep(1.0)


def apply_offsets() -> None:
    """The simulator's travel is the mill's: all negative. Each example is
    written around its own zero, so the work offset that puts it inside the
    envelope is part of loading it."""
    # 3D_Chips is centred on a 100 mm block, so the work zero has to sit inside
    # the sim's negative-quadrant travel for the path to be reachable.
    values = {"X": -100.0, "Y": -120.0, "Z": 0.0}
    for axis, value in values.items():
        mcp.call("linc_set_offset", {"system": "G54", "axis": axis, "value": value})
        time.sleep(0.4)
    offsets = mcp.data("linc_get_offsets")
    g54 = next((row for row in offsets.get("systems") or [] if row.get("name") == "G54"), None)
    print("G54:", json.dumps(g54.get("values")) if g54 else "missing")
    # The writes toast for five seconds and would land in the next capture.
    time.sleep(6.0)


def image_size(path: Path) -> tuple[int, int]:
    out = subprocess.run(
        ["identify", "-format", "%w %h", str(path)],
        capture_output=True, text=True,
    ).stdout.split()
    try:
        return int(out[0]), int(out[1])
    except (IndexError, ValueError):
        return (0, 0)


def capture_panel(env: dict) -> None:
    """Grab the panel window at 1600x1000. It maps at its 1280x720 design size
    and only swaps its GL surface for the larger one once the resize is applied,
    so the grab is retried until the PNG comes back at the capture size."""
    # The MDI section leaves the panel in MDI; the dial should read AUTO.
    mcp.call("linc_sim_set_panel", {"mode": "AUTO"})
    time.sleep(1.0)
    panel_wid = window_id(env, "CNC Control Panel")
    target = OUT / "panel.png"
    for attempt in range(1, 5):
        xdo("windowsize", panel_wid, "1600", "1000", env=env)
        # An obscured window captures black, so the panel comes to the front for
        # its own frame and the HMI is raised again afterwards.
        xdo("windowraise", panel_wid, env=env)
        xdo("windowfocus", panel_wid, env=env)
        time.sleep(4.0)
        subprocess.run(
            ["import", "-display", env["DISPLAY"], "-window", panel_wid, str(target)],
            env=env, check=False,
        )
        width, height = image_size(target)
        print(f"panel attempt {attempt}: {width}x{height}")
        if (width, height) == (1600, 1000):
            print(f"saved {target}")
            focus_hmi(env)
            return
    raise RuntimeError("panel never captured at 1600x1000")


def capture_all(env: dict, sections: list[str]) -> None:
    load_target(env)
    apply_offsets()

    if "machine" in sections or "matrix" in sections:
        # The narrow PROGRAM card wraps a long line, so leave it on the header
        # comment that names the part.
        mcp.call("linc_ui_action", {"action": "select_line", "line": 1})
        time.sleep(0.6)
        page("MACHINE", 1.5)
        focus_hmi(env)
        if "machine" in sections:
            shot("machine")
        if "matrix" in sections:
            shot("matrix")

    if "program" in sections:
        page("PROGRAM", 1.2)
        mcp.call("linc_ui_action", {"action": "select_line", "line": 15})
        time.sleep(0.8)
        focus_hmi(env)
        shot("program")

    if "tools" in sections:
        page("TOOLS", 1.2)
        focus_hmi(env)
        shot("tools")

    if "offsets" in sections:
        page("OFFSETS", 1.2)
        focus_hmi(env)
        shot("offsets")

    if "diagnostics" in sections:
        page("DIAGNOSTICS", 1.2)
        focus_hmi(env)
        shot("diagnostics")

    if "help" in sections:
        page("HELP", 1.2)
        focus_hmi(env)
        shot("help")

    if "probe" in sections:
        page("PROBE", 1.2)
        focus_hmi(env)
        shot("probe")

    if "files" in sections:
        page("FILES", 1.2)
        focus_hmi(env)
        shot("files")

    if "mdi" in sections:
        page("MACHINE", 1.2)
        mcp.call("linc_sim_set_panel", {"mode": "MDI"})
        time.sleep(1.0)
        focus_hmi(env)
        for block in ("G21", "G54", "G0 X-160 Y-58 Z5", "G1 X-190 Y-70 F300"):
            xdo("type", "--delay", "40", block, env=env)
            xdo("key", "Return", env=env)
            time.sleep(0.6)
        time.sleep(0.8)
        shot("mdi")

    if "panel" in sections:
        capture_panel(env)


def main() -> int:
    global FILE, OUT, LOAD_ROW
    argv = sys.argv[1:]
    if "--file" in argv:
        index = argv.index("--file")
        FILE = argv[index + 1]
        del argv[index:index + 2]
    if "--row" in argv:
        index = argv.index("--row")
        LOAD_ROW = int(argv[index + 1])
        del argv[index:index + 2]
    if "--out" in argv:
        index = argv.index("--out")
        OUT = ROOT / argv[index + 1]
        del argv[index:index + 2]
    OUT.mkdir(parents=True, exist_ok=True)
    args = [a for a in argv if not a.startswith("--")]
    sections = [s for s in args if s in SECTIONS] or list(SECTIONS)
    faces = {"machine": "dashboard", "matrix": "coordinates"}
    initial = faces[sections[0]] if sections[0] in faces else "dashboard"

    try:
        env = start(initial)
        # The face is a startup preference: capture the dashboard run first,
        # then restart on the matrix face for the screens that show one.
        first = [s for s in sections if faces.get(s, "dashboard") == "dashboard"]
        second = [s for s in sections if faces.get(s) == "coordinates"]
        if first:
            capture_all(env, first)
        if second:
            stop()
            env = start("coordinates")
            capture_all(env, second)
    finally:
        stop()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

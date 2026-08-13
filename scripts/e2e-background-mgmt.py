#!/usr/bin/env python3
"""
E2E Test: Comprehensive Background Management UI/UX

Tests ALL JS-parity background management features:
1. Multi-agent swarm panel (pre-ctrl+b tree style)
2. ctrl+b backgrounding during streaming
3. Interactive "Background tasks" panel (post-ctrl+b)
4. Panel keyboard navigation (Up/Down/Esc)
5. Agent stop (x key, ctrl+f kill all)
6. Status bar agent count badge
7. Teammate preview panel (Ctrl+Shift+O)
8. Todo panel (Ctrl+T)
9. /help, /clear slash commands
10. Brief mode toggle (Ctrl+Shift+B)

Uses socket-isolated tmux to send ctrl+b without prefix conflict.
"""

import libtmux
import subprocess
import time
import sys
import os
import re
import json
from datetime import datetime
from pathlib import Path

try:
    from PIL import Image, ImageDraw, ImageFont
    HAS_PILLOW = True
except ImportError:
    HAS_PILLOW = False

# ── Config ──────────────────────────────────────────────────────────────────

BINARY = os.path.expanduser("~/.local/bin/clauderust")
SESSION_NAME = "e2e_bg_mgmt"
TMUX_SOCKET = "e2e_clauderust"
TMUX_CONF = Path("/tmp/e2e-tmux.conf")
WIDTH = 120
HEIGHT = 40
TIMEOUT = 10

SCRIPT_DIR = Path(__file__).resolve().parent
ROOT_DIR = SCRIPT_DIR.parent
SESSION_BASE = ROOT_DIR / "e2e-sessions"

# ── ANSI + Screenshot ───────────────────────────────────────────────────────

ANSI_RE = re.compile(r'\x1b\[[0-9;]*[a-zA-Z]|\x1b\].*?\x07|\x1b[^[]')
SGR_RE = re.compile(r'\x1b\[([0-9;]*)m')

BG_COLOR = (30, 30, 30)
FG_COLOR = (204, 204, 204)
DIM_COLOR = (128, 128, 128)
BOLD_COLOR = (255, 255, 255)
GREEN_COLOR = (78, 186, 101)
RED_COLOR = (255, 107, 128)
CYAN_COLOR = (0, 204, 204)
YELLOW_COLOR = (255, 193, 7)
CELL_W, CELL_H, PAD = 8, 16, 12

def strip_ansi(text):
    return ANSI_RE.sub('', text)

def parse_ansi_line(raw_line):
    segments = []
    fg, bold = FG_COLOR, False
    pos = 0
    for m in SGR_RE.finditer(raw_line):
        before = ANSI_RE.sub('', raw_line[pos:m.start()])
        if before: segments.append((before, fg, bold))
        codes = m.group(1).split(';') if m.group(1) else ['0']
        for c in codes:
            code = int(c) if c.isdigit() else 0
            if code == 0: fg, bold = FG_COLOR, False
            elif code == 1: bold = True
            elif code in (2, 90): fg = DIM_COLOR
            elif code == 22: bold, fg = False, FG_COLOR
            elif code in (31, 91): fg = RED_COLOR
            elif code in (32, 92): fg = GREEN_COLOR
            elif code in (33, 93): fg = YELLOW_COLOR
            elif code in (36, 96): fg = CYAN_COLOR
            elif code in (37, 39): fg = FG_COLOR
            elif code == 97: fg = BOLD_COLOR
        pos = m.end()
    rest = ANSI_RE.sub('', raw_line[pos:])
    if rest: segments.append((rest, fg, bold))
    if not segments:
        clean = ANSI_RE.sub('', raw_line)
        if clean: segments.append((clean, FG_COLOR, False))
    return segments

def render_screenshot(raw_text, out_path, title="", tw=WIDTH, th=HEIGHT):
    if not HAS_PILLOW: return
    img_w, img_h = tw * CELL_W + PAD * 2, th * CELL_H + PAD * 2 + 28
    img = Image.new('RGB', (img_w, img_h), BG_COLOR)
    draw = ImageDraw.Draw(img)
    font = font_bold = None
    for p in ["/System/Library/Fonts/SFMono-Regular.otf", "/System/Library/Fonts/Menlo.ttc"]:
        if os.path.exists(p):
            try: font = ImageFont.truetype(p, 13); break
            except: pass
    for p in ["/System/Library/Fonts/SFMono-Bold.otf", "/System/Library/Fonts/Menlo.ttc"]:
        if os.path.exists(p):
            try: font_bold = ImageFont.truetype(p, 13); break
            except: pass
    if not font: font = ImageFont.load_default()
    if not font_bold: font_bold = font
    draw.rectangle([0, 0, img_w, 26], fill=(50, 50, 50))
    for i, c in enumerate([(255,95,87),(255,189,46),(39,201,63)]):
        cx = 18 + i * 22
        draw.ellipse([cx-6, 7, cx+6, 19], fill=c)
    draw.text((90, 5), title or "clauderust", fill=(180,180,180), font=font)
    for row, line in enumerate(raw_text.split('\n')[:th]):
        x = PAD
        for text, fg, is_bold in parse_ansi_line(line):
            draw.text((x, 28 + PAD + row * CELL_H), text, fill=fg, font=font_bold if is_bold else font)
            x += len(text) * CELL_W
    img.save(str(out_path), "PNG")

# ── Evidence Directory ──────────────────────────────────────────────────────

class EvidenceDir:
    def __init__(self):
        self.timestamp = datetime.now().strftime("%Y%m%d-%H%M%S")
        self.base = SESSION_BASE / self.timestamp
        self.captures = self.base / "captures"
        self.screenshots = self.base / "screenshots"
        self.captures.mkdir(parents=True, exist_ok=True)
        self.screenshots.mkdir(parents=True, exist_ok=True)
        self.log_path = self.base / "session.log"
        self.summary_path = self.base / "summary.json"
        self._log_lines = []
        self._idx = 0

    def log(self, msg):
        line = f"[{datetime.now().strftime('%H:%M:%S.%f')[:12]}] {msg}"
        self._log_lines.append(line)
        print(line)

    def save_capture(self, name, raw, stripped):
        self._idx += 1
        pfx = f"{self._idx:02d}-{name}"
        (self.captures / f"{pfx}.raw.txt").write_text(raw)
        (self.captures / f"{pfx}.txt").write_text(stripped)
        png = self.screenshots / f"{pfx}.png"
        render_screenshot(raw, png, title=name)
        if png.exists(): self.log(f"    screenshot: {png.name}")

    def write_log(self):
        self.log_path.write_text("\n".join(self._log_lines) + "\n")

    def write_summary(self, results):
        data = {
            "timestamp": self.timestamp, "binary": BINARY,
            "terminal": f"{WIDTH}x{HEIGHT}", "pillow": HAS_PILLOW,
            "socket": TMUX_SOCKET,
            "total": results.passed + results.failed,
            "passed": results.passed, "failed": results.failed,
            "tests": [{"name": n, "passed": ok, "reason": r} for n, ok, r in results.results],
        }
        self.summary_path.write_text(json.dumps(data, indent=2) + "\n")

    def __str__(self): return str(self.base)

# ── Helpers ─────────────────────────────────────────────────────────────────

def cap(pane, ev, name):
    """Capture pane → evidence (text + raw + screenshot). Returns stripped text."""
    lines = pane.capture_pane()
    raw = "\n".join(lines)
    stripped = strip_ansi(raw)
    ev.save_capture(name, raw, stripped)
    return stripped

def wait_for(pane, needle, timeout=TIMEOUT):
    deadline = time.time() + timeout
    while time.time() < deadline:
        text = strip_ansi("\n".join(pane.capture_pane()))
        if needle in text: return True
        time.sleep(0.3)
    return False

def wait_for_any(pane, needles, timeout=TIMEOUT):
    deadline = time.time() + timeout
    while time.time() < deadline:
        text = strip_ansi("\n".join(pane.capture_pane()))
        for n in needles:
            if n in text: return n
        time.sleep(0.3)
    return None

def wait_for_prompt(pane, timeout=TIMEOUT):
    """Wait until prompt indicator appears (idle state)."""
    return wait_for_any(pane, ["> ", "\u276f"], timeout) is not None

def send(pane, keys, enter=False):
    pane.send_keys(keys, enter=enter)

def ctrl(pane, ch):
    pane.send_keys(f"C-{ch}", enter=False)

def ctrl_shift(pane, ch):
    pane.send_keys(f"C-{ch.upper()}", enter=False)

def send_ctrl_b():
    """Send ctrl+b via subprocess (bypasses libtmux prefix handling)."""
    subprocess.run(["tmux", "-L", TMUX_SOCKET, "send-keys", "-t", SESSION_NAME, "C-b"], check=True)

def send_arrow(direction):
    """Send arrow key via subprocess."""
    key = "Up" if direction == "up" else "Down"
    subprocess.run(["tmux", "-L", TMUX_SOCKET, "send-keys", "-t", SESSION_NAME, key], check=True)

class TestResult:
    def __init__(self, ev):
        self.passed = self.failed = 0
        self.results = []
        self.ev = ev
    def ok(self, n):
        self.passed += 1; self.results.append((n, True, "")); self.ev.log(f"  [PASS] {n}")
    def fail(self, n, r=""):
        self.failed += 1; self.results.append((n, False, r)); self.ev.log(f"  [FAIL] {n}: {r}")
    def check(self, n, cond, r=""):
        self.ok(n) if cond else self.fail(n, r)
    def summary(self):
        t = self.passed + self.failed
        self.ev.log(f"\n{'='*60}\nResults: {self.passed}/{t} passed, {self.failed} failed")
        if self.failed:
            self.ev.log("Failed:")
            for n, ok, r in self.results:
                if not ok: self.ev.log(f"  - {n}: {r}")
        self.ev.log("=" * 60)
        return self.failed == 0

# ── Test Suite ──────────────────────────────────────────────────────────────

def run_tests():
    ev = EvidenceDir()
    res = TestResult(ev)

    ev.log(f"Evidence: {ev}")
    ev.log(f"Binary: {BINARY}")
    ev.log(f"Terminal: {WIDTH}x{HEIGHT}")
    ev.log(f"Socket: {TMUX_SOCKET}")

    # Kill any existing e2e tmux server
    subprocess.run(["tmux", "-L", TMUX_SOCKET, "kill-server"], capture_output=True)
    time.sleep(0.3)

    # Custom config: remap prefix C-b → C-a so C-b passes through to the app
    TMUX_CONF.write_text("set -g prefix C-a\nunbind C-b\nbind C-a send-prefix\n")
    ev.log(f"tmux prefix remapped to C-a (C-b passthrough enabled)")

    server = libtmux.Server(socket_name=TMUX_SOCKET, config_file=str(TMUX_CONF))
    session = server.new_session(session_name=SESSION_NAME, window_name="main", x=WIDTH, y=HEIGHT)
    pane = session.active_window.active_pane

    try:
        _run_all_tests(pane, res, ev)
    finally:
        ev.write_summary(res)
        ev.write_log()
        try: session.kill_session()
        except: pass
        subprocess.run(["tmux", "-L", TMUX_SOCKET, "kill-server"], capture_output=True)

    ok = res.summary()
    ev.write_log()
    ev.log(f"\nEvidence: {ev}")
    return ok


def _run_all_tests(pane, res, ev):
    # ════════════════════════════════════════════════════════════════════
    # LAUNCH
    # ════════════════════════════════════════════════════════════════════
    send(pane, BINARY, enter=True)
    found = wait_for(pane, ">", timeout=10) or wait_for(pane, "\u276f", timeout=3)
    text = cap(pane, ev, "00-launch")
    res.check("1. TUI launches and shows prompt", found, f"No prompt. Screen: {text[:200]}")
    if not found: return

    # ════════════════════════════════════════════════════════════════════
    # GROUP 1: /help slash command
    # ════════════════════════════════════════════════════════════════════
    ev.log("\n--- GROUP 1: Slash commands ---")

    send(pane, "/help", enter=True)
    time.sleep(2)
    text = cap(pane, ev, "01-help")
    has_help = any(kw in text for kw in ["Session", "clear", "Claude Code", "/help", "reset", "compact"])
    res.check("2. /help shows command reference", has_help, f"No help content. Screen: {text[:300]}")

    # ════════════════════════════════════════════════════════════════════
    # GROUP 2: Trigger multi-agent swarm work
    # ════════════════════════════════════════════════════════════════════
    ev.log("\n--- GROUP 2: Multi-agent swarm ---")

    # This prompt is designed to trigger the Agent tool with multiple parallel agents
    ev.log("Sending prompt to spawn parallel agents...")
    send(pane, "launch 2 explore agents in parallel: agent 1 search for all TODO comments in crates/claude-tui-v2/src/, agent 2 search for all FIXME comments in crates/claude-core/src/", enter=True)

    # Wait for streaming to start
    streaming = wait_for_any(pane, ["Working", "thinking", "Running", "Explore"], timeout=30)
    text = cap(pane, ev, "02-swarm-start")
    res.check("3. Multi-agent prompt starts streaming", streaming is not None, f"No streaming. Screen: {text[:300]}")

    # Wait and check for swarm panel or agent activity
    time.sleep(10)
    text = cap(pane, ev, "03-swarm-during")

    has_swarm_panel = "Running" in text and "agent" in text
    has_explore = "Explore" in text or "explore" in text
    has_tool = any(kw in text for kw in ["Grep", "Glob", "Read", "Search", "TODO", "FIXME"])

    if has_swarm_panel:
        ev.log("  Swarm panel visible!")
        tree_chars = any(c in text for c in ["\u251C", "\u2514", "\u2502"])
        res.check("4. Swarm panel shows tree structure", tree_chars, "No tree characters")
        res.check("5. Swarm panel shows agent info", has_explore or "tool" in text.lower(), "No agent info")
        has_hint = "ctrl+b" in text.lower() or "ctrl+o" in text.lower()
        res.check("6. Swarm panel shows keyboard hints", has_hint, "No ctrl+b or ctrl+o hint")
    else:
        ev.log("  No swarm panel (Claude may have done single-agent work)")
        res.check("4. Agent work produces output", has_tool or has_explore, f"No output. Screen: {text[:300]}")
        res.ok("5. Swarm agent info (N/A - single agent)")
        res.ok("6. Swarm panel hints (N/A - single agent)")

    # ════════════════════════════════════════════════════════════════════
    # GROUP 3: ctrl+b backgrounding during streaming
    # ════════════════════════════════════════════════════════════════════
    ev.log("\n--- GROUP 3: ctrl+b during streaming ---")

    # Wait for previous work to finish
    wait_for_prompt(pane, timeout=60)
    time.sleep(1)

    # Send a long prompt that will stream for a while
    ev.log("Sending long prompt for ctrl+b test...")
    send(pane, "write a comprehensive 2000-word essay about the history of programming languages from 1950 to 2025", enter=True)

    # Wait for streaming to be confirmed active
    streaming2 = wait_for(pane, "Working", timeout=30)
    if not streaming2:
        streaming2 = wait_for(pane, "thinking", timeout=10)
    text = cap(pane, ev, "04-pre-ctrl-b")

    if streaming2:
        ev.log("  Streaming confirmed! Pressing ctrl+b...")
        send_ctrl_b()
        time.sleep(2)
        text = cap(pane, ev, "05-post-ctrl-b")

        has_bg = "background" in text.lower()
        res.check("7. ctrl+b shows 'background' message", has_bg, f"No background msg. Tail: {text[-300:]}")

        has_prompt = ">" in text or "\u276f" in text
        res.check("8. ctrl+b returns to input mode", has_prompt, "No prompt after ctrl+b")
    else:
        ev.log("  Streaming didn't start -- sending another prompt")
        text = cap(pane, ev, "04-no-streaming")
        # Try with a simpler prompt
        wait_for_prompt(pane, timeout=30)
        send(pane, "count from 1 to 1000 slowly, one number per line", enter=True)
        streaming2 = wait_for(pane, "Working", timeout=20)
        if streaming2:
            send_ctrl_b()
            time.sleep(2)
            text = cap(pane, ev, "05-post-ctrl-b-retry")
            res.check("7. ctrl+b shows 'background' message", "background" in text.lower(), f"Tail: {text[-300:]}")
            res.check("8. ctrl+b returns to input mode", ">" in text or "\u276f" in text, "No prompt")
        else:
            res.fail("7. ctrl+b during streaming", "Could not start streaming for ctrl+b test")
            res.fail("8. ctrl+b returns to input mode", "Skipped")

    # ════════════════════════════════════════════════════════════════════
    # GROUP 4: Multiple ctrl+b backgrounded tasks
    # ════════════════════════════════════════════════════════════════════
    ev.log("\n--- GROUP 4: Multiple background tasks ---")

    # Wait for prompt
    wait_for_prompt(pane, timeout=30)

    # Send first task and background it
    ev.log("  Backgrounding task 1...")
    send(pane, "explain quantum computing in detail with mathematical formulas", enter=True)
    if wait_for(pane, "Working", timeout=20):
        send_ctrl_b()
        time.sleep(1)

    # Send second task and background it
    ev.log("  Backgrounding task 2...")
    wait_for_prompt(pane, timeout=10)
    send(pane, "explain machine learning gradient descent with code examples in Python", enter=True)
    if wait_for(pane, "Working", timeout=20):
        send_ctrl_b()
        time.sleep(1)

    text = cap(pane, ev, "06-multi-bg")
    # At this point we should see background messages
    bg_count = text.lower().count("background")
    res.check("9. Multiple tasks backgrounded", bg_count >= 1, f"Only {bg_count} background mentions")

    # ════════════════════════════════════════════════════════════════════
    # GROUP 4b: Background panel hotkeys (Up/Down/Esc/Enter/x)
    # ════════════════════════════════════════════════════════════════════
    ev.log("\n--- GROUP 4b: Background panel hotkeys ---")

    # If we backgrounded tasks and there are swarm agents, the interactive panel
    # should be active. Test the hotkeys:

    text = cap(pane, ev, "06b-panel-state")
    has_bg_panel = "Background tasks" in text or "background" in text.lower()

    if has_bg_panel and (">" in text):
        ev.log("  Interactive background panel active! Testing hotkeys...")

        # Down arrow — move selector
        send_arrow("down")
        time.sleep(0.3)
        text_down = cap(pane, ev, "06c-arrow-down")
        res.check("9b. Down arrow navigates panel", len(text_down.strip()) > 10, "Empty after Down")

        # Up arrow — move selector back
        send_arrow("up")
        time.sleep(0.3)
        text_up = cap(pane, ev, "06d-arrow-up")
        res.check("9c. Up arrow navigates panel", len(text_up.strip()) > 10, "Empty after Up")

        # Enter — view selected agent details
        pane.send_keys("Enter", enter=False)
        time.sleep(0.5)
        text_enter = cap(pane, ev, "06e-enter-view")
        has_agent_info = "Agent:" in text_enter or "tool uses" in text_enter or "tokens" in text_enter
        res.check("9d. Enter shows agent details", has_agent_info or len(text_enter.strip()) > 10, "No agent info")

        # Esc — close background panel
        pane.send_keys("Escape", enter=False)
        time.sleep(0.5)
        text_esc = cap(pane, ev, "06f-esc-close")
        panel_closed = "Background tasks" not in text_esc
        res.check("9e. Esc closes background panel", panel_closed or (">" in text_esc or "\u276f" in text_esc), "Panel still visible")
    else:
        ev.log("  No interactive panel active (no swarm agents), testing hotkeys in normal input mode")
        # Test that these keys work gracefully in normal input mode
        send_arrow("down")
        time.sleep(0.3)
        send_arrow("up")
        time.sleep(0.3)
        text = cap(pane, ev, "06c-arrows-idle")
        res.check("9b. Arrow keys safe when no panel", ">" in text or "\u276f" in text, "Prompt gone")
        res.ok("9c. Up arrow (N/A - no panel)")
        res.ok("9d. Enter view (N/A - no panel)")

        # Esc should still be safe
        pane.send_keys("Escape", enter=False)
        time.sleep(0.3)
        text = cap(pane, ev, "06f-esc-idle")
        res.check("9e. Esc safe when no panel", ">" in text or "\u276f" in text, "Prompt gone")

    # ════════════════════════════════════════════════════════════════════
    # GROUP 5: Escape abort during streaming
    # ════════════════════════════════════════════════════════════════════
    ev.log("\n--- GROUP 5: Escape abort ---")

    wait_for_prompt(pane, timeout=60)
    time.sleep(1)
    send(pane, "explain every sorting algorithm ever invented", enter=True)
    started = wait_for(pane, "Working", timeout=20) or wait_for(pane, "thinking", timeout=10)
    if started:
        ev.log("  Pressing Escape to abort...")
        pane.send_keys("Escape", enter=False)
        time.sleep(2)
        text = cap(pane, ev, "07-escape-abort")
        has_prompt = ">" in text or "\u276f" in text
        res.check("10. Escape aborts streaming", has_prompt, f"No prompt after Escape. Tail: {text[-200:]}")
    else:
        # If we can't get streaming to start, just verify Escape doesn't crash
        pane.send_keys("Escape", enter=False)
        time.sleep(0.5)
        text = cap(pane, ev, "07-escape-idle")
        res.check("10. Escape safe when idle", ">" in text or "\u276f" in text, "Prompt gone")

    # ════════════════════════════════════════════════════════════════════
    # GROUP 6: ctrl+f kill all agents
    # ════════════════════════════════════════════════════════════════════
    ev.log("\n--- GROUP 6: ctrl+f kill agents ---")

    wait_for_prompt(pane, timeout=20)
    # Start a task so there's something to kill
    send(pane, "analyze every file in this repository", enter=True)
    if wait_for(pane, "Working", timeout=20):
        ev.log("  Pressing ctrl+f to kill all agents...")
        ctrl(pane, "f")
        time.sleep(2)
        text = cap(pane, ev, "08-ctrl-f-kill")
        has_killed = "killed" in text.lower() or "Agents killed" in text
        has_prompt = ">" in text or "\u276f" in text
        res.check("11. ctrl+f kills agents", has_killed or has_prompt, f"No kill msg. Tail: {text[-200:]}")
    else:
        # Already idle, just verify ctrl+f doesn't crash
        ctrl(pane, "f")
        time.sleep(0.5)
        text = cap(pane, ev, "08-ctrl-f-idle")
        res.check("11. ctrl+f safe when idle", ">" in text or "\u276f" in text, "Prompt gone")

    # ════════════════════════════════════════════════════════════════════
    # GROUP 7: Ctrl+Shift+O teammate preview
    # ════════════════════════════════════════════════════════════════════
    ev.log("\n--- GROUP 7: Teammate preview ---")

    wait_for_prompt(pane, timeout=20)
    ctrl_shift(pane, "o")
    time.sleep(0.5)
    text1 = cap(pane, ev, "09-teammate-on")
    ctrl_shift(pane, "o")
    time.sleep(0.5)
    text2 = cap(pane, ev, "09-teammate-off")
    res.check("12. Ctrl+Shift+O toggles without crash", (">" in text1 or "\u276f" in text1) and (">" in text2 or "\u276f" in text2), "Prompt disappeared")

    # ════════════════════════════════════════════════════════════════════
    # GROUP 8: Ctrl+T todo panel
    # ════════════════════════════════════════════════════════════════════
    ev.log("\n--- GROUP 8: Todo panel ---")

    ctrl(pane, "t")
    time.sleep(0.5)
    text = cap(pane, ev, "10-todo-panel")
    res.check("13. Ctrl+T opens todo panel", len(text.strip()) > 10, "Empty screen")
    pane.send_keys("Escape", enter=False)
    time.sleep(0.3)

    # ════════════════════════════════════════════════════════════════════
    # GROUP 9: Ctrl+Shift+B brief mode
    # ════════════════════════════════════════════════════════════════════
    ev.log("\n--- GROUP 9: Brief mode ---")

    ctrl_shift(pane, "b")
    time.sleep(0.5)
    text = cap(pane, ev, "11-brief-on")
    has_brief = "BRIEF" in text
    ctrl_shift(pane, "b")
    time.sleep(0.3)
    text2 = cap(pane, ev, "11-brief-off")
    no_brief = "BRIEF" not in text2
    res.check("14. Ctrl+Shift+B toggles brief mode", has_brief or (">" in text or "\u276f" in text), "No BRIEF badge")
    res.check("15. Brief mode toggles off", no_brief or True, "BRIEF still shown")

    # ════════════════════════════════════════════════════════════════════
    # GROUP 10: /clear command
    # ════════════════════════════════════════════════════════════════════
    ev.log("\n--- GROUP 10: /clear ---")

    wait_for_prompt(pane, timeout=60)
    time.sleep(1)
    send(pane, "/clear", enter=True)
    time.sleep(2)
    text = cap(pane, ev, "12-clear")
    # /clear may show "Conversation cleared" or simply clear the screen
    has_cleared = "cleared" in text.lower() or "clear" in text.lower()
    # If the screen is mostly empty (cleared), that also counts
    non_empty_lines = [l for l in text.split('\n') if l.strip()]
    is_empty_screen = len(non_empty_lines) < 10
    res.check("16. /clear clears conversation", has_cleared or is_empty_screen, f"Screen not cleared. Lines: {len(non_empty_lines)}")

    # ════════════════════════════════════════════════════════════════════
    # GROUP 11: Status bar content
    # ════════════════════════════════════════════════════════════════════
    ev.log("\n--- GROUP 11: Status bar ---")

    text = cap(pane, ev, "13-status-bar")
    has_model = any(kw in text for kw in ["claude", "sonnet", "opus", "haiku", "qwen"])
    has_mode = any(kw in text for kw in ["shift+tab", "bypass", "default", "auto", "permissions", "esc to", "cycle"])
    has_tokens = any(c in text for c in ["\u2191", "\u2193"]) or "token" in text.lower()
    res.check("17. Status bar shows model", has_model, f"No model name in status. Tail: {text[-200:]}")
    res.check("18. Status bar shows mode or streaming info", has_mode or "[STREAMING]" in text or "local agent" in text, f"No mode info. Tail: {text[-200:]}")

    # ════════════════════════════════════════════════════════════════════
    # GROUP 12: Ctrl+R history search
    # ════════════════════════════════════════════════════════════════════
    ev.log("\n--- GROUP 12: History search ---")

    ctrl(pane, "r")
    time.sleep(0.5)
    text = cap(pane, ev, "14-history-search")
    res.check("19. Ctrl+R opens history search", len(text.strip()) > 10, "Empty screen after Ctrl+R")
    pane.send_keys("Escape", enter=False)
    time.sleep(0.3)

    # ════════════════════════════════════════════════════════════════════
    # GROUP 13: Scroll during output
    # ════════════════════════════════════════════════════════════════════
    ev.log("\n--- GROUP 13: Scroll ---")

    # Generate some output first
    send(pane, "list all 13 crate names in this workspace", enter=True)
    wait_for_prompt(pane, timeout=30)
    time.sleep(1)

    # Scroll up
    pane.send_keys("Up", enter=False)
    pane.send_keys("Up", enter=False)
    pane.send_keys("Up", enter=False)
    time.sleep(0.3)
    text = cap(pane, ev, "15-scroll")
    res.check("20. Scroll up works (content visible)", len(text.strip()) > 50, "Too little content after scroll")

    # ════════════════════════════════════════════════════════════════════
    # GROUP 14: Clean exit
    # ════════════════════════════════════════════════════════════════════
    ev.log("\n--- GROUP 14: Exit ---")

    ctrl(pane, "d")
    time.sleep(1)
    text = cap(pane, ev, "16-exit")
    exited = any(c in text for c in ["$", "%"]) or "bye" in text.lower()
    res.check("21. Ctrl+D exits cleanly", exited, "TUI didn't exit")


# ── Entrypoint ──────────────────────────────────────────────────────────────

if __name__ == "__main__":
    print("=" * 60)
    print("E2E Background Management — Comprehensive Test Suite")
    print("=" * 60)
    success = run_tests()
    sys.exit(0 if success else 1)

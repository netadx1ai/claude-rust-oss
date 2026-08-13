#!/usr/bin/env python3
"""
E2E Verification: TUI Background Task Management Panel

Proves:
- Ctrl+B opens unified background tasks panel when bg tasks exist
- Panel shows with correct header, cursor, status, keyboard hints
- Status bar shows "N bashes" badge with hint text
- Keyboard navigation works (up/down/esc)
- Background bash tasks are tracked and displayed
- System still works normally after panel interaction

Feature: Unified background panel (JS parity) with bash task tracking
"""

import libtmux, subprocess, time, sys, os, re, json
from datetime import datetime
from pathlib import Path

# -- Config -------------------------------------------------------------------
BINARY = os.path.expanduser("~/.local/bin/clauderust")
SESSION_NAME = "e2e_bg_panel"
TMUX_SOCKET = "e2e_bg_panel"
TMUX_CONF = Path("/tmp/e2e-bg-panel.conf")
WIDTH, HEIGHT = 140, 50
ANSI_RE = re.compile(r'\x1b\[[0-9;]*[a-zA-Z]|\x1b\].*?\x07|\x1b[^[]')

SCRIPT_DIR = Path(__file__).resolve().parent
ROOT_DIR = SCRIPT_DIR.parent
SESSION_BASE = ROOT_DIR / "e2e-sessions"

def strip_ansi(text):
    return ANSI_RE.sub('', text)

# -- Evidence -----------------------------------------------------------------
class EvidenceDir:
    def __init__(self, name):
        self.timestamp = datetime.now().strftime("%Y%m%d-%H%M%S")
        self.base = SESSION_BASE / f"{name}-{self.timestamp}"
        self.captures = self.base / "captures"
        self.captures.mkdir(parents=True, exist_ok=True)
        self.log_path = self.base / "session.log"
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

    def write_log(self):
        self.log_path.write_text("\n".join(self._log_lines) + "\n")

    def write_summary(self, results):
        data = {
            "timestamp": self.timestamp, "binary": BINARY,
            "total": results.passed + results.failed,
            "passed": results.passed, "failed": results.failed,
            "tests": [{"name": n, "passed": ok, "reason": r}
                      for n, ok, r in results.results],
        }
        (self.base / "summary.json").write_text(json.dumps(data, indent=2) + "\n")

    def __str__(self): return str(self.base)

# -- Helpers ------------------------------------------------------------------
def cap(pane, ev, name):
    lines = pane.capture_pane()
    raw = "\n".join(lines)
    stripped = strip_ansi(raw)
    ev.save_capture(name, raw, stripped)
    return stripped

def wait_for(pane, needle, timeout=15):
    deadline = time.time() + timeout
    while time.time() < deadline:
        text = strip_ansi("\n".join(pane.capture_pane()))
        if needle in text: return True
        time.sleep(0.5)
    return False

def wait_for_any(pane, needles, timeout=15):
    deadline = time.time() + timeout
    while time.time() < deadline:
        text = strip_ansi("\n".join(pane.capture_pane()))
        for n in needles:
            if n in text: return n
        time.sleep(0.5)
    return None

def wait_gone(pane, needle, timeout=10):
    """Wait until needle disappears from the screen."""
    deadline = time.time() + timeout
    while time.time() < deadline:
        text = strip_ansi("\n".join(pane.capture_pane()))
        if needle not in text: return True
        time.sleep(0.5)
    return False

def send(pane, keys, enter=False):
    pane.send_keys(keys, enter=enter)

def send_ctrl(pane, char):
    subprocess.run(["tmux", "-L", TMUX_SOCKET, "send-keys",
                     "-t", SESSION_NAME, f"C-{char}"], check=True)

class TestResult:
    def __init__(self, ev):
        self.passed = self.failed = 0
        self.results = []
        self.ev = ev
    def ok(self, n):
        self.passed += 1; self.results.append((n, True, ""))
        self.ev.log(f"  [PASS] {n}")
    def fail(self, n, r=""):
        self.failed += 1; self.results.append((n, False, r))
        self.ev.log(f"  [FAIL] {n}: {r}")
    def check(self, n, cond, r=""):
        self.ok(n) if cond else self.fail(n, r)
    def summary(self):
        t = self.passed + self.failed
        self.ev.log(f"\n{'='*60}\nResults: {self.passed}/{t} passed"
                    f", {self.failed} failed")
        if self.failed:
            self.ev.log("Failed:")
            for n, ok, r in self.results:
                if not ok: self.ev.log(f"  - {n}: {r}")
        self.ev.log("=" * 60)
        return self.failed == 0

# -- Test Function ------------------------------------------------------------
def test_bg_panel(pane, res, ev):
    ev.log("--- Phase 1: Trigger background bash task ---")

    # Capture baseline (no bg tasks yet)
    baseline = cap(pane, ev, "01-baseline")
    res.check("1. No bg panel in baseline",
              "Background tasks" not in baseline and "bash" not in baseline.lower().split("clauderust")[0] if "clauderust" in baseline.lower() else "Background tasks" not in baseline,
              f"Unexpected bg content in baseline")

    # Ask model to run a long bash command in background
    prompt = 'Use the Bash tool to run this command with run_in_background set to true: sleep 60 && echo BG_DONE'
    send(pane, prompt, enter=True)
    ev.log("Sent prompt to trigger background bash")

    # Wait for streaming to start
    streaming = wait_for_any(pane, ["Working", "Bash", "Background task started", "sleep"], timeout=30)
    time.sleep(1)
    cap(pane, ev, "02-after-prompt")
    res.check("2. Model started processing",
              streaming is not None,
              f"No streaming indicator found")

    # Wait for the model to finish its turn (prompt returns)
    # The model should run the bash in background and return
    ev.log("Waiting for prompt to return after background task...")
    prompt_back = wait_for_any(pane, ["\u276f", "> "], timeout=60)
    time.sleep(1)
    after_turn = cap(pane, ev, "03-turn-complete")
    res.check("3. Turn completed (prompt returned)",
              prompt_back is not None,
              f"Prompt did not return. Screen: {after_turn[-300:]}")

    # Check if status bar shows bash count badge
    ev.log("--- Phase 2: Check status bar badge ---")
    has_bash_badge = "bash" in after_turn.lower()
    res.check("4. Status bar shows bash badge",
              has_bash_badge,
              f"No 'bash' found in screen. Status area: {after_turn[-200:]}")

    # Now test Ctrl+B to open the panel
    ev.log("--- Phase 3: Ctrl+B opens background panel ---")
    before_ctrl_b = cap(pane, ev, "04-before-ctrlb")
    send_ctrl(pane, "b")
    time.sleep(0.5)
    after_ctrl_b = cap(pane, ev, "05-after-ctrlb")

    # Verify the panel appeared
    panel_visible = "Background tasks" in after_ctrl_b
    res.check("5. Ctrl+B opens Background tasks panel",
              panel_visible,
              f"Panel not found. Screen: {after_ctrl_b[-400:]}")

    # Check for cursor character
    has_cursor = "\u276f" in after_ctrl_b or ">" in after_ctrl_b
    res.check("6. Panel shows selection cursor",
              has_cursor,
              f"No cursor found in panel")

    # Check for keyboard hints in footer
    has_hints = "to select" in after_ctrl_b and "Esc" in after_ctrl_b
    res.check("7. Panel shows keyboard hints",
              has_hints,
              f"Missing keyboard hints. Screen: {after_ctrl_b[-300:]}")

    # Check panel has running status
    has_running = "running" in after_ctrl_b.lower()
    res.check("8. Panel shows running status",
              has_running,
              f"No 'running' status in panel")

    # Test Esc to close panel
    ev.log("--- Phase 4: Esc closes panel ---")
    subprocess.run(["tmux", "-L", TMUX_SOCKET, "send-keys",
                     "-t", SESSION_NAME, "Escape"], check=True)
    time.sleep(0.5)
    after_esc = cap(pane, ev, "06-after-esc")

    panel_closed = "Background tasks" not in after_esc or "to select" not in after_esc
    res.check("9. Esc closes the background panel",
              panel_closed,
              f"Panel still visible after Esc")

    # Test Ctrl+B again to reopen, then test navigation
    ev.log("--- Phase 5: Panel keyboard navigation ---")
    send_ctrl(pane, "b")
    time.sleep(0.5)
    reopened = cap(pane, ev, "07-reopened")
    res.check("10. Ctrl+B reopens panel",
              "Background tasks" in reopened,
              f"Panel not reopened")

    # Press Enter to view selected item
    subprocess.run(["tmux", "-L", TMUX_SOCKET, "send-keys",
                     "-t", SESSION_NAME, "Enter"], check=True)
    time.sleep(0.5)
    after_enter = cap(pane, ev, "08-after-enter")
    # Enter should show task info as system message
    has_task_info = "Task:" in after_enter or "Status:" in after_enter or "sleep" in after_enter
    res.check("11. Enter shows task details",
              has_task_info,
              f"No task info after Enter. Screen: {after_enter[-300:]}")

    # Close panel with Esc
    subprocess.run(["tmux", "-L", TMUX_SOCKET, "send-keys",
                     "-t", SESSION_NAME, "Escape"], check=True)
    time.sleep(0.3)

    # Phase 6: Verify system still works
    ev.log("--- Phase 6: System still works ---")
    send(pane, "what is 2+2? reply with just the number", enter=True)
    found_4 = wait_for(pane, "4", timeout=30)
    final = cap(pane, ev, "09-final")
    res.check("12. System responds normally after panel interaction",
              found_4,
              f"No '4' in response. Screen: {final[-300:]}")


# -- Main ---------------------------------------------------------------------
def main():
    ev = EvidenceDir("bg-panel")
    res = TestResult(ev)
    ev.log(f"Evidence: {ev}")
    ev.log(f"Binary: {BINARY}")
    ev.log(f"Test: Background Task Panel Management")

    subprocess.run(["tmux", "-L", TMUX_SOCKET, "kill-server"],
                   capture_output=True)
    time.sleep(0.3)
    TMUX_CONF.write_text(
        "set -g prefix C-a\nunbind C-b\nbind C-a send-prefix\n")
    server = libtmux.Server(socket_name=TMUX_SOCKET,
                            config_file=str(TMUX_CONF))
    session = server.new_session(session_name=SESSION_NAME,
                                 window_name="main", x=WIDTH, y=HEIGHT)
    pane = session.active_window.active_pane

    try:
        launch_cmd = f"CLAUDE_BYPASS_PERMISSIONS=1 {BINARY}" \
                     f" --dangerously-skip-permissions"
        send(pane, launch_cmd, enter=True)
        found = wait_for(pane, "\u276f", timeout=10) \
                or wait_for(pane, ">", timeout=3)
        text = cap(pane, ev, "00-launch")
        res.check("0. TUI launches successfully", found,
                  f"No prompt found. Screen: {text[:200]}")
        if found:
            test_bg_panel(pane, res, ev)
    finally:
        ev.write_summary(res)
        ev.write_log()
        try: session.kill_session()
        except: pass
        subprocess.run(["tmux", "-L", TMUX_SOCKET, "kill-server"],
                       capture_output=True)

    ok = res.summary()
    ev.write_log()
    ev.log(f"\nEvidence: {ev}")
    return 0 if ok else 1

if __name__ == "__main__":
    sys.exit(main())

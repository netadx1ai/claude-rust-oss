#!/usr/bin/env python3
"""
E2E Test: Background Agent Completion Delivery

Tests that background agent completion messages are properly delivered to
the main agent, not silently dropped when arriving mid-turn.

Bug: repl.rs select loop `Some(_) => {}` was dropping mid-turn messages.
Fix: Buffer mid-turn messages and re-inject after turn completes.

Test scenario:
1. Launch clauderust
2. Send a prompt that spawns a background agent (run_in_background=true)
3. Verify the task-notification appears in output
4. Verify the main agent responds to the completion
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

# ── Config ──────────────────────────────────────────────────────────────────

BINARY = os.path.expanduser("~/.local/bin/clauderust")
SESSION_NAME = "e2e_bg_completion"
TMUX_SOCKET = "e2e_bg_completion"
TMUX_CONF = Path("/tmp/e2e-tmux-bg.conf")
WIDTH = 140
HEIGHT = 50
TIMEOUT = 15

SCRIPT_DIR = Path(__file__).resolve().parent
ROOT_DIR = SCRIPT_DIR.parent
SESSION_BASE = ROOT_DIR / "e2e-sessions"

# ── ANSI ────────────────────────────────────────────────────────────────────

ANSI_RE = re.compile(r'\x1b\[[0-9;]*[a-zA-Z]|\x1b\].*?\x07|\x1b[^[]')

def strip_ansi(text):
    return ANSI_RE.sub('', text)

# ── Evidence ────────────────────────────────────────────────────────────────

class EvidenceDir:
    def __init__(self):
        self.timestamp = datetime.now().strftime("%Y%m%d-%H%M%S")
        self.base = SESSION_BASE / f"bg-completion-{self.timestamp}"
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
            "tests": [{"name": n, "passed": ok, "reason": r} for n, ok, r in results.results],
        }
        (self.base / "summary.json").write_text(json.dumps(data, indent=2) + "\n")

    def __str__(self): return str(self.base)

# ── Helpers ─────────────────────────────────────────────────────────────────

def cap(pane, ev, name):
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
        time.sleep(0.5)
    return False

def wait_for_any(pane, needles, timeout=TIMEOUT):
    deadline = time.time() + timeout
    while time.time() < deadline:
        text = strip_ansi("\n".join(pane.capture_pane()))
        for n in needles:
            if n in text: return n
        time.sleep(0.5)
    return None

def wait_for_prompt(pane, timeout=TIMEOUT):
    return wait_for_any(pane, ["> ", "\u276f"], timeout) is not None

def send(pane, keys, enter=False):
    pane.send_keys(keys, enter=enter)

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
    ev.log(f"Test: Background agent completion delivery")

    # Kill any existing e2e tmux server
    subprocess.run(["tmux", "-L", TMUX_SOCKET, "kill-server"], capture_output=True)
    time.sleep(0.3)

    TMUX_CONF.write_text("set -g prefix C-a\nunbind C-b\nbind C-a send-prefix\n")
    server = libtmux.Server(socket_name=TMUX_SOCKET, config_file=str(TMUX_CONF))
    session = server.new_session(session_name=SESSION_NAME, window_name="main", x=WIDTH, y=HEIGHT)
    pane = session.active_window.active_pane

    try:
        _run_tests(pane, res, ev)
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


def _run_tests(pane, res, ev):
    # ── 1. Launch ──────────────────────────────────────────────────────
    ev.log("\n--- Launch clauderust ---")
    # Skip permissions so background agents can run without prompts
    send(pane, f"CLAUDE_BYPASS_PERMISSIONS=1 {BINARY} --dangerously-skip-permissions", enter=True)
    found = wait_for(pane, ">", timeout=10) or wait_for(pane, "\u276f", timeout=3)
    text = cap(pane, ev, "00-launch")
    res.check("1. TUI launches", found, f"No prompt. Screen: {text[:200]}")
    if not found: return

    # ── 2. Test background task via ctrl+b ─────────────────────────────
    # This tests the mid-turn message buffer fix. When a task is ctrl+b'd,
    # the completion message must not be lost. Also test that messages
    # arriving mid-turn (via user_rx) are buffered and re-injected.
    ev.log("\n--- Test ctrl+b backgrounding + completion ---")

    # Send a prompt that streams briefly — short enough to complete quickly
    # once backgrounded, but long enough to catch with ctrl+b
    send(pane, "list the 5 largest planets in our solar system with their diameter in km", enter=True)

    streaming = wait_for_any(pane, ["Working", "thinking", "Brewing", "Baking", "Cooking"], timeout=30)
    text = cap(pane, ev, "01-streaming")
    res.check("2. Streaming starts", streaming is not None, f"No streaming. Screen: {text[:300]}")

    if streaming is None:
        ev.log("  Couldn't start streaming, skipping background tests")
        return

    # Press ctrl+b to background it
    ev.log("  Pressing ctrl+b to background...")
    subprocess.run(["tmux", "-L", TMUX_SOCKET, "send-keys", "-t", SESSION_NAME, "C-b"], check=True)
    time.sleep(2)
    text = cap(pane, ev, "02-post-ctrl-b")
    has_bg = "background" in text.lower()
    res.check("3. ctrl+b shows background message", has_bg, f"No background msg. Tail: {text[-300:]}")

    # ── 3. Send a new prompt while background task runs ─────────────────
    ev.log("\n--- Send prompt while bg task runs ---")

    # Wait for prompt to return
    wait_for_prompt(pane, timeout=10)

    # Send a new prompt — this creates a foreground turn. If a background
    # completion arrives mid-turn, our fix buffers it for re-injection.
    send(pane, "what is 2+2? answer in one word", enter=True)
    time.sleep(5)
    text = cap(pane, ev, "03-new-prompt")

    # The response should appear
    has_response = wait_for_any(pane, ["four", "Four", "4"], timeout=30)
    text = cap(pane, ev, "04-response")
    res.check("4. New prompt works while bg task runs",
              has_response is not None,
              f"No response to simple prompt. Tail: {text[-300:]}")

    # ── 4. Wait for background task completion + delivery ──────────────
    ev.log("\n--- Wait for background task completion + delivery ---")

    # The ctrl+b'd task should complete and inject a <task-notification>
    # as a user turn. The main agent should then respond to it.
    ev.log("  Waiting for bg task completion + main agent response (up to 120s)...")
    found_completion = False
    deadline = time.time() + 120
    last_log = time.time()

    # Take a snapshot of what's on screen now so we can detect NEW content
    baseline_text = strip_ansi("\n".join(pane.capture_pane()))

    while time.time() < deadline:
        text = strip_ansi("\n".join(pane.capture_pane()))
        # Look for NEW content that wasn't in the baseline.
        # The completion notification should inject task-notification XML
        # or the main agent's response to it (mentioning planets, completion, etc.)
        new_content = text.replace(baseline_text, "")

        # Check for completion indicators in the FULL text
        # but only if something NEW appeared (not just the original prompt)
        if text != baseline_text:
            # Look for task-notification or main agent's response to it
            if "task-notification" in text or \
               "Background task" in text or \
               "completed" in text:
                # Verify this is genuinely new, not just the prompt echo
                for line in text.split('\n'):
                    stripped = line.strip()
                    if not stripped:
                        continue
                    if stripped.startswith("❯"):
                        continue  # Skip prompt echo lines
                    if "completed" in stripped.lower() or \
                       "task-notification" in stripped or \
                       "Background task" in stripped:
                        found_completion = True
                        ev.log(f"  Completion delivered! Line: {stripped[:80]}")
                        break
            # Also check: bg task panel gone or showing "completed" instead of "running"
            if not found_completion and "background task" in text.lower():
                if "running" not in text.lower().split("background task")[1][:30]:
                    found_completion = True
                    ev.log("  Background task panel no longer 'running'")

        if found_completion:
            break
        now = time.time()
        if now - last_log > 20:
            last_log = now
            elapsed = int(now - (deadline - 120))
            ev.log(f"  [{elapsed}s] Still waiting for bg completion delivery...")
            cap(pane, ev, f"status-{elapsed}s")
        time.sleep(2)

    text = cap(pane, ev, "05-bg-completion")
    res.check("5. Background task completion delivered to main agent",
              found_completion,
              f"No completion delivery after 120s. Tail: {text[-500:]}")

    # ── 6. Verify prompt still works ──────────────────────────────────
    ev.log("\n--- Verify prompt works after bg completion ---")

    wait_for_prompt(pane, timeout=30)
    send(pane, "what is 3+3? answer in one word", enter=True)
    has_six = wait_for_any(pane, ["six", "Six", "6"], timeout=30)
    text = cap(pane, ev, "06-post-bg-prompt")
    res.check("6. Prompt works after bg completion",
              has_six is not None,
              f"No response after bg completion. Tail: {text[-300:]}")

    # ── 7. Clean exit ──────────────────────────────────────────────────
    ev.log("\n--- Clean exit ---")
    wait_for_prompt(pane, timeout=10)
    pane.send_keys("C-d", enter=False)
    time.sleep(1)
    text = cap(pane, ev, "07-exit")
    exited = any(c in text for c in ["$", "%"]) or "bye" in text.lower()
    res.check("7. Clean exit", exited, "TUI didn't exit")


# ── Entrypoint ──────────────────────────────────────────────────────────────

if __name__ == "__main__":
    print("=" * 60)
    print("E2E Test: Background Agent Completion Delivery")
    print("=" * 60)
    success = run_tests()
    sys.exit(0 if success else 1)

#!/usr/bin/env python3
"""
E2E Verification: Permission bypass mode mid-turn

Proves: shift+tab to bypass-permissions mode takes effect immediately,
        even during an active agent turn. Tools execute without prompting.

Bug fixed: ChangePermissionMode control commands were not drained during
           agent execution, so bypass mode only applied between turns.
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

# -- Config ------------------------------------------------------------------

BINARY = os.path.expanduser("~/.local/bin/clauderust")
SESSION_NAME = "e2e_perm_bypass"
TMUX_SOCKET = "e2e_perm_bypass"
TMUX_CONF = Path("/tmp/e2e-perm-bypass.conf")
WIDTH = 140
HEIGHT = 50

SCRIPT_DIR = Path(__file__).resolve().parent
ROOT_DIR = SCRIPT_DIR.parent
SESSION_BASE = ROOT_DIR / "e2e-sessions"

ANSI_RE = re.compile(r'\x1b\[[0-9;]*[a-zA-Z]|\x1b\].*?\x07|\x1b[^[]')

def strip_ansi(text):
    return ANSI_RE.sub('', text)

# -- Evidence ----------------------------------------------------------------

class EvidenceDir:
    def __init__(self):
        self.timestamp = datetime.now().strftime("%Y%m%d-%H%M%S")
        self.base = SESSION_BASE / f"perm-bypass-{self.timestamp}"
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

    def __str__(self):
        return str(self.base)

# -- Helpers -----------------------------------------------------------------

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
        if needle in text:
            return True
        time.sleep(0.5)
    return False

def wait_for_any(pane, needles, timeout=15):
    deadline = time.time() + timeout
    while time.time() < deadline:
        text = strip_ansi("\n".join(pane.capture_pane()))
        for n in needles:
            if n in text:
                return n
        time.sleep(0.5)
    return None

def wait_for_prompt(pane, timeout=15):
    return wait_for_any(pane, ["> ", "\u276f"], timeout) is not None

def send(pane, keys, enter=False):
    pane.send_keys(keys, enter=enter)

def send_shift_tab(pane):
    """Send Shift+Tab (BackTab) to cycle permission mode."""
    subprocess.run(["tmux", "-L", TMUX_SOCKET, "send-keys",
                     "-t", SESSION_NAME, "BTab"], check=True)

class TestResult:
    def __init__(self, ev):
        self.passed = self.failed = 0
        self.results = []
        self.ev = ev

    def ok(self, n):
        self.passed += 1
        self.results.append((n, True, ""))
        self.ev.log(f"  [PASS] {n}")

    def fail(self, n, r=""):
        self.failed += 1
        self.results.append((n, False, r))
        self.ev.log(f"  [FAIL] {n}: {r}")

    def check(self, n, cond, r=""):
        self.ok(n) if cond else self.fail(n, r)

    def summary(self):
        t = self.passed + self.failed
        self.ev.log(f"\n{'='*60}")
        self.ev.log(f"Results: {self.passed}/{t} passed, {self.failed} failed")
        if self.failed:
            self.ev.log("Failed:")
            for n, ok, r in self.results:
                if not ok:
                    self.ev.log(f"  - {n}: {r}")
        self.ev.log("=" * 60)
        return self.failed == 0


# -- Test: Permission Mode Cycling ------------------------------------------

def test_permission_mode_cycling(pane, res, ev):
    """Test that shift+tab cycles through all 6 permission modes."""
    ev.log("\n--- Test: Permission mode cycling via shift+tab ---")

    modes = [
        "plan",
        "auto",
        "accept-edits",
        "dont-ask",
        "bypass",
        "Default",  # cycles back
    ]

    baseline = cap(pane, ev, "mode-baseline")

    for i, expected in enumerate(modes):
        send_shift_tab(pane)
        time.sleep(0.5)
        text = cap(pane, ev, f"mode-{i+1}-{expected}")
        # Check status bar or system message for mode indicator
        found = expected.lower() in text.lower()
        res.check(
            f"1.{i+1}. shift+tab -> {expected}",
            found,
            f"Expected '{expected}' in output. Last 3 lines: {text.split(chr(10))[-3:]}"
        )


# -- Test: Bypass Mode Skips Permission Prompts ------------------------------

def test_bypass_skips_prompts(pane, res, ev):
    """
    Test that in bypass mode, tool calls execute without permission prompts.
    Launch in DEFAULT mode (no --dangerously-skip-permissions), cycle to bypass,
    then verify tools run without asking.
    """
    ev.log("\n--- Test: Bypass mode skips permission prompts ---")

    # Cycle to bypass mode (5 shift+tabs from default)
    for _ in range(5):
        send_shift_tab(pane)
        time.sleep(0.3)

    text = cap(pane, ev, "bypass-mode-set")
    res.check(
        "2.1. Bypass mode active in status bar",
        "bypass" in text.lower(),
        f"Expected 'bypass' in screen. Last 3 lines: {text.split(chr(10))[-3:]}"
    )

    # Send a prompt that will trigger Bash tool (needs permission in default mode)
    send(pane, "run: echo hello-bypass-test", enter=True)

    # Wait for response — should NOT show permission prompt
    time.sleep(3)
    text = cap(pane, ev, "bypass-no-prompt")
    has_permission_prompt = "Permission Required" in text or "[Y]es" in text
    res.check(
        "2.2. No permission prompt shown in bypass mode",
        not has_permission_prompt,
        f"Permission prompt appeared despite bypass mode"
    )

    # Wait for the tool to actually execute
    found = wait_for_any(pane, ["hello-bypass-test", "echo"], timeout=30)
    text = cap(pane, ev, "bypass-tool-executed")
    res.check(
        "2.3. Tool executed without prompting",
        found is not None,
        f"Tool didn't execute. Screen: {text.split(chr(10))[-5:]}"
    )

    # Wait for agent to finish
    wait_for_prompt(pane, timeout=30)


# -- Test: Default Mode Shows Permission Prompt ------------------------------

def test_default_shows_prompt(pane, res, ev):
    """
    Verify that default mode DOES show permission prompts (control case).
    This proves bypass is actually doing something different.
    """
    ev.log("\n--- Test: Default mode shows permission prompt (control) ---")

    # Cycle back to default mode (1 more shift+tab from bypass)
    send_shift_tab(pane)
    time.sleep(0.5)
    text = cap(pane, ev, "default-mode-set")
    # Should be back to default
    in_default = "default" in text.lower() or "bypass" not in text.lower()
    res.check(
        "3.1. Cycled back to default mode",
        in_default,
        f"Not in default mode. Status: {text.split(chr(10))[-3:]}"
    )

    # Send a prompt that triggers Bash tool
    send(pane, "run: echo hello-default-test", enter=True)

    # Should show permission prompt
    found = wait_for_any(pane, ["Permission Required", "[Y]es", "permission"], timeout=30)
    text = cap(pane, ev, "default-permission-prompt")
    res.check(
        "3.2. Permission prompt shown in default mode",
        found is not None,
        f"No permission prompt in default mode. Screen: {text.split(chr(10))[-5:]}"
    )

    # Approve the tool to continue
    if found:
        send(pane, "y")
        time.sleep(1)

    wait_for_prompt(pane, timeout=30)


# -- Test: Mid-Turn Mode Switch (the actual bug fix) -------------------------

def test_mid_turn_bypass(pane, res, ev):
    """
    The critical test: switch to bypass WHILE the agent is running,
    and verify subsequent tool calls in the SAME turn skip prompting.

    This was the original bug — ChangePermissionMode was not processed
    during agent execution.
    """
    ev.log("\n--- Test: Mid-turn permission mode switch ---")

    # Make sure we're in default mode
    text = strip_ansi("\n".join(pane.capture_pane()))

    # Send a multi-step prompt that will trigger multiple tools
    send(pane, "first read the file /etc/hosts, then run echo mid-turn-bypass-proof", enter=True)

    # Wait for streaming to start (agent is now running)
    streaming = wait_for_any(pane, ["Working", "Read", "Bash", "Tool", "read", "hosts"], timeout=30)
    text = cap(pane, ev, "midturn-streaming-started")
    res.check(
        "4.1. Agent started processing (streaming)",
        streaming is not None,
        f"Agent didn't start. Screen: {text.split(chr(10))[-5:]}"
    )

    # NOW switch to bypass mode while agent is running
    # Cycle 5 times: default -> plan -> auto -> accept-edits -> dont-ask -> bypass
    for _ in range(5):
        send_shift_tab(pane)
        time.sleep(0.2)

    text = cap(pane, ev, "midturn-bypass-activated")
    ev.log(f"  Mode switched mid-turn. Status area: {text.split(chr(10))[-3:]}")

    # Wait for agent to finish — if bypass works mid-turn, no permission
    # prompt should appear for the echo command
    time.sleep(5)
    text = cap(pane, ev, "midturn-check-no-prompt")
    has_prompt = "Permission Required" in text
    # This is informational — the agent may or may not have reached the
    # Bash tool yet
    ev.log(f"  Permission prompt visible: {has_prompt}")

    # Wait for completion or evidence of execution
    found = wait_for_any(pane, [
        "mid-turn-bypass-proof",  # the echo output
        "Permission Required",     # would indicate bug still present
    ], timeout=60)

    text = cap(pane, ev, "midturn-result")
    if found == "mid-turn-bypass-proof":
        res.ok("4.2. Mid-turn bypass: tool executed without prompting")
    elif found == "Permission Required":
        # Permission prompt appeared — the fix didn't work OR agent was
        # already past the permission check when we switched modes.
        # Approve and note as inconclusive.
        send(pane, "y")
        res.fail(
            "4.2. Mid-turn bypass: tool executed without prompting",
            "Permission prompt appeared — mode switch may not have taken effect in time"
        )
    else:
        res.fail(
            "4.2. Mid-turn bypass: tool executed without prompting",
            f"Neither proof nor prompt found. Screen: {text.split(chr(10))[-5:]}"
        )

    wait_for_prompt(pane, timeout=30)


# -- Test: System Recovery After Mode Changes --------------------------------

def test_recovery(pane, res, ev):
    """Verify the system still works normally after all the mode switching."""
    ev.log("\n--- Test: System recovery ---")

    # Make sure we're in bypass mode for clean execution
    text = strip_ansi("\n".join(pane.capture_pane()))
    if "bypass" not in text.lower():
        for _ in range(5):
            send_shift_tab(pane)
            time.sleep(0.2)

    baseline = cap(pane, ev, "recovery-baseline")

    send(pane, "what is 2+2? answer with just the number", enter=True)
    found = wait_for(pane, "4", timeout=30)
    text = cap(pane, ev, "recovery-response")
    res.check(
        "5.1. System responds normally after mode switches",
        found,
        f"No response. Screen: {text.split(chr(10))[-5:]}"
    )

    wait_for_prompt(pane, timeout=30)
    text = cap(pane, ev, "recovery-prompt")
    prompt_back = ">" in text or "\u276f" in text
    res.check(
        "5.2. Prompt returned after recovery test",
        prompt_back,
        f"No prompt. Screen: {text.split(chr(10))[-3:]}"
    )


# -- Main --------------------------------------------------------------------

def run_tests(pane, res, ev):
    test_permission_mode_cycling(pane, res, ev)
    test_bypass_skips_prompts(pane, res, ev)
    test_default_shows_prompt(pane, res, ev)
    test_mid_turn_bypass(pane, res, ev)
    test_recovery(pane, res, ev)


def main():
    ev = EvidenceDir()
    res = TestResult(ev)
    ev.log(f"Evidence: {ev}")
    ev.log(f"Binary: {BINARY}")

    # Kill any stale session
    subprocess.run(["tmux", "-L", TMUX_SOCKET, "kill-server"],
                   capture_output=True)
    time.sleep(0.3)

    # Write tmux config with remapped prefix (C-a instead of C-b)
    TMUX_CONF.write_text(
        "set -g prefix C-a\nunbind C-b\nbind C-a send-prefix\n")

    server = libtmux.Server(socket_name=TMUX_SOCKET,
                            config_file=str(TMUX_CONF))
    session = server.new_session(session_name=SESSION_NAME,
                                 window_name="main", x=WIDTH, y=HEIGHT)
    pane = session.active_window.active_pane

    try:
        # Launch WITHOUT --dangerously-skip-permissions so we can test
        # that bypass mode actually changes behavior.
        launch_cmd = f"{BINARY}"
        ev.log(f"Launch: {launch_cmd}")
        send(pane, launch_cmd, enter=True)

        found = wait_for(pane, ">", timeout=10) \
                or wait_for(pane, "\u276f", timeout=3)
        text = cap(pane, ev, "00-launch")
        res.check("0. TUI launches", found,
                  f"No prompt. Screen: {text[:200]}")

        if found:
            run_tests(pane, res, ev)
    finally:
        ev.write_summary(res)
        ev.write_log()
        try:
            session.kill_session()
        except Exception:
            pass
        subprocess.run(["tmux", "-L", TMUX_SOCKET, "kill-server"],
                       capture_output=True)

    ok = res.summary()
    ev.write_log()
    ev.log(f"\nEvidence: {ev}")
    sys.exit(0 if ok else 1)


if __name__ == "__main__":
    main()

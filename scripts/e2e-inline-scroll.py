#!/usr/bin/env python3
"""
E2E Verification: Inline rendering with native terminal scrollback

Proves:
- No alternate screen mode (conversation content goes into terminal scrollback)
- Completed messages are flushed as plain text above the TUI block
- Input bar stays at the bottom of the terminal
- Multi-screen output doesn't clip -- older content is in scrollback
- System still responds normally after long output

Bug fixed: Alternate screen mode created a fixed-height buffer that clipped
conversation text. Users couldn't scroll up with mouse/scrollbar.
Fix: Removed alternate screen, flush completed messages to stdout, use inline_draw.
"""

import libtmux, subprocess, time, sys, os, re, json
from datetime import datetime
from pathlib import Path

# ── Config ──────────────────────────────────────────────────────────────
BINARY = os.path.expanduser("~/.local/bin/clauderust")
SESSION_NAME = "e2e_verify"
TMUX_SOCKET = "e2e_verify"
TMUX_CONF = Path("/tmp/e2e-verify.conf")
WIDTH, HEIGHT = 140, 50
ANSI_RE = re.compile(r'\x1b\[[0-9;]*[a-zA-Z]|\x1b\].*?\x07|\x1b[^[]')

SCRIPT_DIR = Path(__file__).resolve().parent
ROOT_DIR = SCRIPT_DIR.parent
SESSION_BASE = ROOT_DIR / "e2e-sessions"

def strip_ansi(text):
    return ANSI_RE.sub('', text)

# ── Evidence ────────────────────────────────────────────────────────────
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

# ── Helpers ─────────────────────────────────────────────────────────────
def cap(pane, ev, name):
    lines = pane.capture_pane()
    raw = "\n".join(lines)
    stripped = strip_ansi(raw)
    ev.save_capture(name, raw, stripped)
    return stripped

def cap_scrollback(pane, ev, name):
    """Capture the FULL scrollback buffer, not just the visible pane."""
    lines = pane.capture_pane(start="-")
    raw = "\n".join(lines)
    stripped = strip_ansi(raw)
    ev.save_capture(name + "-scrollback", raw, stripped)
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

def wait_for_prompt(pane, timeout=30):
    return wait_for_any(pane, ["\u276f"], timeout) is not None

def wait_for_new_content(pane, baseline, needles, timeout=120):
    """Wait for content matching needles that wasn't in the baseline."""
    deadline = time.time() + timeout
    baseline_lines = set(baseline.split('\n'))
    while time.time() < deadline:
        current = strip_ansi("\n".join(pane.capture_pane()))
        for line in current.split('\n'):
            if line in baseline_lines:
                continue
            stripped_line = line.strip()
            if not stripped_line or stripped_line.startswith("\u276f"):
                continue
            for needle in needles:
                if needle.lower() in stripped_line.lower():
                    return stripped_line
        time.sleep(1)
    return None

def send(pane, keys, enter=False):
    pane.send_keys(keys, enter=enter)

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

# ── Test ────────────────────────────────────────────────────────────────
def test_inline_scroll(pane, res, ev):
    ev.log("=== Test: Inline rendering with native scrollback ===")

    # ── 1. Baseline: verify no alternate screen artifacts ──
    # In alternate screen mode, tmux scrollback is empty (only visible pane).
    # Without alternate screen, scrollback accumulates.
    baseline = cap(pane, ev, "01-baseline")
    baseline_scrollback = cap_scrollback(pane, ev, "01-baseline-scrollback")
    ev.log(f"Baseline visible lines: {len(baseline.splitlines())}")
    ev.log(f"Baseline scrollback lines: {len(baseline_scrollback.splitlines())}")

    # The prompt should be visible at the bottom
    has_prompt = "\u276f" in baseline or ">" in baseline
    res.check("1. Prompt visible at launch", has_prompt,
              f"No prompt found. Screen: {baseline[-200:]}")

    # ── 2. Send a prompt that generates multi-screen output ──
    ev.log("Sending long-output prompt...")
    prompt = "Write a numbered list from 1 to 30, one number per line, with a brief word next to each number. Just the list, nothing else."
    send(pane, prompt, enter=True)

    # Wait for response: either streaming in progress OR already completed.
    # The response may finish very fast and get flushed to scrollback.
    ev.log("Waiting for response (streaming or completion)...")
    found = wait_for_any(pane, ["1.", "1 ", "Crunched", "\u2736", "\u2737",
                                "\u2738", "\u2739", "\u273A", "\u273B",
                                "\u273C", "\u273D"], timeout=30)
    res.check("2. Response started or completed", found is not None,
              f"No response detected. Screen: {cap(pane, ev, '02-no-response')[-300:]}")
    if not found:
        return

    # Wait for completion (prompt returns)
    ev.log("Waiting for prompt to return...")
    prompt_back = wait_for_prompt(pane, timeout=60)
    time.sleep(1)  # let flush settle
    after_response = cap(pane, ev, "03-after-response")
    res.check("3. Response completed (prompt returned)", prompt_back,
              f"Prompt didn't return. Screen tail: {after_response[-300:]}")

    # ── 3. Verify content is in terminal scrollback ──
    # This is the KEY test: without alternate screen, completed messages
    # should be flushed to scrollback. Scrollback should contain early numbers.
    scrollback = cap_scrollback(pane, ev, "04-scrollback-after-response")
    scrollback_lines = len(scrollback.splitlines())
    ev.log(f"Scrollback lines after response: {scrollback_lines}")

    # Scrollback should have grown beyond the visible pane height
    res.check("4. Scrollback has content beyond visible pane",
              scrollback_lines > HEIGHT,
              f"Scrollback only {scrollback_lines} lines (pane height={HEIGHT})")

    # ── 4. Verify early content is in scrollback ──
    # The list should contain early numbers (1-5) in the scrollback
    has_early = any(f"{n}." in scrollback or f"{n} " in scrollback
                    for n in range(1, 6))
    res.check("5. Early content (1-5) preserved in scrollback",
              has_early,
              f"Numbers 1-5 not found in scrollback. First 500 chars: {scrollback[:500]}")

    # ── 5. Verify late content is visible on screen ──
    # The visible pane should show later numbers or the prompt
    visible = cap(pane, ev, "05-visible-after-response")
    has_late_or_prompt = "\u276f" in visible
    res.check("6. Prompt visible on screen after long response",
              has_late_or_prompt,
              f"No prompt on visible screen. Tail: {visible[-200:]}")

    # ── 6. Verify input bar stays at bottom ──
    visible_lines = visible.splitlines()
    # Find prompt line position -- should be near the bottom
    prompt_line_idx = None
    for i, line in enumerate(visible_lines):
        if "\u276f" in line:
            prompt_line_idx = i
    if prompt_line_idx is not None:
        bottom_distance = len(visible_lines) - prompt_line_idx
        res.check("7. Input bar near bottom of screen",
                  bottom_distance <= 5,
                  f"Prompt at line {prompt_line_idx}/{len(visible_lines)} "
                  f"({bottom_distance} from bottom)")
    else:
        res.fail("7. Input bar near bottom of screen", "Prompt line not found")

    # ── 7. Verify system still works -- send a follow-up prompt ──
    ev.log("Sending follow-up prompt to verify system works...")
    scrollback_before = cap_scrollback(pane, ev, "06-before-followup")
    send(pane, "what is 7 times 8?", enter=True)

    # Wait for "Crunched" or a new prompt cycle indicating completion
    ev.log("Waiting for follow-up response to complete...")
    time.sleep(3)  # let it start
    # Poll for completion: look for "Crunched" or "56" in scrollback
    deadline = time.time() + 45
    has_56 = False
    while time.time() < deadline:
        sb = strip_ansi("\n".join(pane.capture_pane(start="-")))
        new_part = sb[len(scrollback_before):]
        if "56" in new_part:
            has_56 = True
            break
        time.sleep(1)
    time.sleep(1)
    cap_scrollback(pane, ev, "07-followup-scrollback")
    res.check("8. Follow-up prompt works (got 56)",
              has_56,
              f"Didn't find '56' in new scrollback content")

    # ── 8. Verify scrollback grew after follow-up ──
    time.sleep(1)
    final_scrollback = cap_scrollback(pane, ev, "08-final-scrollback")
    final_lines = len(final_scrollback.splitlines())
    ev.log(f"Final scrollback lines: {final_lines}")
    res.check("9. Scrollback grew after follow-up",
              final_lines > scrollback_lines,
              f"Scrollback didn't grow: {final_lines} <= {scrollback_lines}")

    ev.log("=== Test complete ===")


# ── Main ────────────────────────────────────────────────────────────────
def main():
    ev = EvidenceDir("inline-scroll")
    res = TestResult(ev)
    ev.log(f"Evidence: {ev}")
    ev.log(f"Binary: {BINARY}")
    ev.log("Test: Inline rendering with native terminal scrollback")

    subprocess.run(["tmux", "-L", TMUX_SOCKET, "kill-server"],
                   capture_output=True)
    time.sleep(0.3)
    TMUX_CONF.write_text(
        "set -g prefix C-a\nunbind C-b\nbind C-a send-prefix\n"
        "set -g history-limit 10000\n")
    server = libtmux.Server(socket_name=TMUX_SOCKET,
                            config_file=str(TMUX_CONF))
    session = server.new_session(session_name=SESSION_NAME,
                                 window_name="main", x=WIDTH, y=HEIGHT)
    pane = session.active_window.active_pane

    try:
        launch_cmd = (f"CLAUDE_BYPASS_PERMISSIONS=1 {BINARY}"
                      f" --dangerously-skip-permissions")
        send(pane, launch_cmd, enter=True)
        found = wait_for(pane, "\u276f", timeout=10) \
                or wait_for(pane, ">", timeout=3)
        text = cap(pane, ev, "00-launch")
        res.check("0. TUI launches", found,
                  f"No prompt. Screen: {text[:200]}")
        if found:
            test_inline_scroll(pane, res, ev)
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
    sys.exit(0 if ok else 1)


if __name__ == "__main__":
    main()

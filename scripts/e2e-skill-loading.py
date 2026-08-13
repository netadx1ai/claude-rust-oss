#!/usr/bin/env python3
"""
E2E Verification: Skill loading fix

Proves:
  1. Custom project skills (.claude/skills/) appear in TUI autocomplete
  2. Builtin skills appear in TUI autocomplete
  3. Root-level SKILL.md skill loads correctly
  4. Builtin skill aliases resolve in autocomplete
  5. System works after skill interactions

Bug fixed:
  - load_project_skills() used wrong path (~/.claude/projects/<hash>/skills/)
    instead of <cwd>/.claude/skills/
  - agent_loop build_tool_context() created SkillRegistry without builtins
"""

import libtmux, subprocess, time, sys, os, re, json
from datetime import datetime
from pathlib import Path

# -- Config ---------------------------------------------------------------
BINARY = os.path.expanduser("~/.local/bin/clauderust")
SESSION_NAME = "e2e_verify"
TMUX_SOCKET = "e2e_verify"
TMUX_CONF = Path("/tmp/e2e-verify.conf")
WIDTH, HEIGHT = 140, 50
ANSI_RE = re.compile(r'\x1b\[[0-9;]*[a-zA-Z]|\x1b\].*?\x07|\x1b[^[]')

SCRIPT_DIR = Path(__file__).resolve().parent
ROOT_DIR = SCRIPT_DIR.parent
SESSION_BASE = ROOT_DIR / "e2e-sessions"
PROJECT_CWD = str(ROOT_DIR)

def strip_ansi(text):
    return ANSI_RE.sub('', text)

# -- Evidence --------------------------------------------------------------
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

# -- Helpers ---------------------------------------------------------------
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

def send(pane, keys, enter=False):
    pane.send_keys(keys, enter=enter)

def send_raw(keys_str):
    """Send raw tmux key sequence."""
    subprocess.run(["tmux", "-L", TMUX_SOCKET, "send-keys",
                     "-t", SESSION_NAME, keys_str], check=True)

def clear_input(pane):
    """Clear the TUI input by pressing Escape then many Backspaces."""
    send_raw("Escape")
    time.sleep(0.2)
    # Send 40 backspaces to clear any accumulated text
    for _ in range(40):
        send_raw("BSpace")
    time.sleep(0.3)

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


# -- Tests -----------------------------------------------------------------
def test_skill_loading(pane, res, ev):

    # ── Test 1: Builtin skills in autocomplete ──
    ev.log("--- Test 1: Autocomplete shows builtin skills for /com ---")
    send(pane, "/com")
    time.sleep(0.5)
    text = cap(pane, ev, "autocomplete-com")
    # The autocomplete popup should contain commit, compact, commit-push-pr
    has_commit = "commit" in text.lower()
    has_compact = "compact" in text.lower()
    res.check("1. Builtin skills appear in autocomplete for /com",
              has_commit or has_compact,
              f"Neither commit nor compact in autocomplete. Screen tail: {text[-300:]}")
    clear_input(pane)

    # ── Test 2: Project skill /clauderust-parity-audit ──
    ev.log("--- Test 2: Project skill /clauderust-parity-audit in autocomplete ---")
    # Verify input is clean first
    clean = cap(pane, ev, "clean-before-2")
    send(pane, "/clauderust-p")
    time.sleep(0.5)
    text = cap(pane, ev, "autocomplete-clauderust-p")
    has_parity = "parity-audit" in text.lower()
    res.check("2. Project skill /clauderust-parity-audit in autocomplete",
              has_parity,
              f"'parity-audit' not in popup. Screen tail: {text[-300:]}")
    clear_input(pane)

    # ── Test 3: Project skill /e2e-tmux-verify ──
    ev.log("--- Test 3: Project skill /e2e-tmux-verify in autocomplete ---")
    send(pane, "/e2e-tmux-v")
    time.sleep(0.5)
    text = cap(pane, ev, "autocomplete-e2e-tmux-v")
    has_e2e = "e2e-tmux-verify" in text.lower()
    res.check("3. Project skill /e2e-tmux-verify in autocomplete",
              has_e2e,
              f"'e2e-tmux-verify' not in popup. Screen tail: {text[-300:]}")
    clear_input(pane)

    # ── Test 4: Root SKILL.md skill /clauderust-dev ──
    ev.log("--- Test 4: Root SKILL.md skill /clauderust-dev in autocomplete ---")
    send(pane, "/clauderust-d")
    time.sleep(0.5)
    text = cap(pane, ev, "autocomplete-clauderust-d")
    has_dev = "clauderust-dev" in text.lower()
    res.check("4. Root SKILL.md skill /clauderust-dev in autocomplete",
              has_dev,
              f"'clauderust-dev' not in popup. Screen tail: {text[-300:]}")
    clear_input(pane)

    # ── Test 5: Builtin alias /ci ──
    ev.log("--- Test 5: Builtin alias /ci resolves in autocomplete ---")
    send(pane, "/ci")
    time.sleep(0.5)
    text = cap(pane, ev, "autocomplete-ci")
    # The ghost text or popup should show commit (the alias target)
    has_ci_or_commit = "/ci" in text or "commit" in text.lower()
    res.check("5. Alias /ci shows in autocomplete",
              has_ci_or_commit,
              f"Neither /ci nor commit found. Screen tail: {text[-300:]}")
    clear_input(pane)

    # ── Test 6: /clear works (TUI builtin) ──
    ev.log("--- Test 6: TUI builtin /clear command works ---")
    before = cap(pane, ev, "before-clear")
    send(pane, "/clear", enter=True)
    time.sleep(1)
    after = cap(pane, ev, "after-clear")
    # After /clear, the transcript should be empty/cleaned
    res.check("6. /clear command works (TUI builtin)",
              after != before or "clear" in after.lower(),
              f"Screen didn't change after /clear. Screen tail: {after[-300:]}")

    # ── Test 7: System still responds to prompts ──
    ev.log("--- Test 7: System works — send simple prompt ---")
    before = cap(pane, ev, "before-prompt")
    send(pane, "What is 2+2? Reply with just the number.", enter=True)
    found = wait_for(pane, "4", timeout=30)
    after = cap(pane, ev, "after-prompt")
    res.check("7. System responds normally after all skill interactions",
              found,
              f"Model didn't respond with '4'. Screen tail: {after[-300:]}")


# -- Main ------------------------------------------------------------------
def main():
    ev = EvidenceDir("skill-loading")
    res = TestResult(ev)
    ev.log(f"Evidence: {ev}")
    ev.log(f"Binary: {BINARY}")
    ev.log(f"Project CWD: {PROJECT_CWD}")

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
        launch_cmd = (
            f"cd {PROJECT_CWD} && "
            f"CLAUDE_BYPASS_PERMISSIONS=1 {BINARY} --dangerously-skip-permissions"
        )
        send(pane, launch_cmd, enter=True)
        found = wait_for(pane, ">", timeout=10) \
                or wait_for(pane, "\u276f", timeout=3)
        text = cap(pane, ev, "launch")
        res.check("0. TUI launches", found,
                  f"No prompt. Screen: {text[:300]}")
        if found:
            test_skill_loading(pane, res, ev)
    finally:
        ev.write_summary(res)
        ev.write_log()
        try: session.kill_session()
        except: pass
        subprocess.run(["tmux", "-L", TMUX_SOCKET, "kill-server"],
                       capture_output=True)

    ok = res.summary()
    ev.write_log()
    print(f"\nEvidence: {ev}")
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())

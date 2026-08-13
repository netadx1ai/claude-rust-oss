#!/usr/bin/env python3
"""
E2E Verification: Bash background task completion delivery

Proves: When a Bash command runs with run_in_background=true, the main
conversation receives a <task-notification> and the agent responds to it.

Bug fixed: Bash execute_background() never sent completion to
background_completion_tx, so the main agent was never notified.
"""

import libtmux, subprocess, time, sys, os, re, json
from datetime import datetime
from pathlib import Path

# -- Config -------------------------------------------------------------------
BINARY = os.path.expanduser("~/.local/bin/clauderust")
SESSION_NAME = "e2e_verify"
TMUX_SOCKET = "e2e_verify"
TMUX_CONF = Path("/tmp/e2e-verify.conf")
WIDTH, HEIGHT = 160, 55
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
            "timestamp": self.timestamp,
            "binary": BINARY,
            "total": results.passed + results.failed,
            "passed": results.passed,
            "failed": results.failed,
            "tests": [
                {"name": n, "passed": ok, "reason": r}
                for n, ok, r in results.results
            ],
        }
        (self.base / "summary.json").write_text(
            json.dumps(data, indent=2) + "\n"
        )

    def __str__(self):
        return str(self.base)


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


def wait_for_new_content(pane, baseline, needles, timeout=120):
    """Wait for content matching needles that wasn't in the baseline."""
    deadline = time.time() + timeout
    baseline_lines = set(baseline.split("\n"))
    while time.time() < deadline:
        current = strip_ansi("\n".join(pane.capture_pane()))
        for line in current.split("\n"):
            if line in baseline_lines:
                continue
            stripped = line.strip()
            if not stripped:
                continue
            for needle in needles:
                if needle.lower() in stripped.lower():
                    return stripped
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
        self.ev.log(
            f"\n{'='*60}\nResults: {self.passed}/{t} passed"
            f", {self.failed} failed"
        )
        if self.failed:
            self.ev.log("Failed:")
            for n, ok, r in self.results:
                if not ok:
                    self.ev.log(f"  - {n}: {r}")
        self.ev.log("=" * 60)
        return self.failed == 0


# -- Test ---------------------------------------------------------------------
def test_bash_bg_completion(pane, res, ev):
    """
    Test flow:
    1. Ask clauderust to run a short bash command in the background
    2. Verify the background task starts (task ID returned)
    3. Verify the agent acknowledges the background task
    4. Wait for the task-notification to arrive (the fix)
    5. Verify the agent responds to the completion
    6. Verify system still works with a follow-up prompt
    """

    ev.log("--- Test: Bash background task completion delivery ---")

    # Capture baseline before sending prompt
    baseline = cap(pane, ev, "01-baseline")
    ev.log(f"Baseline captured ({len(baseline)} chars)")

    # Step 1: Send a prompt that triggers a background bash command.
    # We explicitly instruct it to use run_in_background=true with a
    # fast command (sleep 3 && echo done) so we don't wait forever.
    prompt = (
        'Run this exact bash command with run_in_background set to true: '
        'sleep 3 && echo "BG_TASK_SENTINEL_DONE"'
    )
    ev.log(f"Sending prompt: {prompt[:80]}...")
    send(pane, prompt, enter=True)

    # Step 2: Wait for agent to acknowledge the background task.
    # The Bash tool returns "Background task started with ID: <uuid>"
    ev.log("Waiting for background task acknowledgement...")
    found_bg = wait_for(pane, "Background task started", timeout=45)
    text_after_submit = cap(pane, ev, "02-after-submit")
    res.check(
        "1. Agent acknowledges background task",
        found_bg,
        f"No background task acknowledgement. Screen tail: {text_after_submit[-300:]}",
    )

    # Step 3: Verify a task ID was returned (proves run_in_background was used)
    has_task_id = bool(
        re.search(r"[0-9a-f]{8}-[0-9a-f]{4}", text_after_submit)
    )
    res.check(
        "2. Task ID present in response",
        has_task_id,
        f"No UUID task ID found in screen",
    )

    # Step 4: Wait for the first turn to fully complete.
    # Look for "Worked for" or "Churned for" in the status area.
    ev.log("Waiting for first agent turn to complete...")
    first_turn_done = wait_for_any(
        pane, ["Worked for", "Churned for"], timeout=30
    )
    time.sleep(1)  # Let TUI settle
    mid_state = cap(pane, ev, "03-mid-state")
    ev.log(f"First turn completed: {first_turn_done}")

    # Extract the token counts from the status bar to track later.
    token_match = re.search(r"↑(\d+)", mid_state)
    initial_tokens = int(token_match.group(1)) if token_match else 0
    ev.log(f"Initial input tokens: {initial_tokens}")

    # Step 5: THE KEY TEST -- wait for the task-notification to trigger
    # a SECOND agent turn. After the fix, the bash bg task sends a
    # <task-notification> via completion_tx, which gets injected as a
    # user turn. The agent then processes it, creating a new turn.
    #
    # Detection strategy: The status bar shows "Working..." or
    # "Churned/Worked for Ns" when a new turn starts/completes.
    # We look for a SECOND such indicator after the first one.
    # Also: token count increases prove the model processed the notification.
    ev.log("Waiting for completion turn to trigger (up to 60s)...")

    # The bg command is `sleep 3 && echo ...`, so it finishes ~3s after start.
    # The completion notification should arrive shortly after and trigger
    # a new turn. We poll for token count increase or new status indicator.
    deadline = time.time() + 60
    completion_detected = False
    while time.time() < deadline:
        current = strip_ansi("\n".join(pane.capture_pane()))
        # Check if token count increased (proves a new API call was made)
        tok_match = re.search(r"↑(\d+)\+(\d+)", current)
        if tok_match:
            total = int(tok_match.group(1))
            delta = int(tok_match.group(2))
            if total > initial_tokens and delta > 0 and delta < total:
                ev.log(f"Token delta detected: {total}+{delta} (was {initial_tokens})")
                completion_detected = True
                break
        # Also check for streaming indicator (new turn in progress)
        if "[STREAMING]" in current and "Working" in current:
            ev.log("New streaming turn detected")
            # Wait for it to finish
            wait_for_any(pane, ["Worked for", "Churned for"], timeout=30)
            completion_detected = True
            break
        time.sleep(1)

    post_completion = cap(pane, ev, "04-post-completion")
    res.check(
        "3. Completion notification triggered new agent turn",
        completion_detected,
        f"No token delta or new turn detected after 60s. "
        f"Screen tail: {post_completion[-400:]}",
    )

    # Step 6: Verify the token count actually increased (proves the model
    # received and processed the task-notification).
    tok_match2 = re.search(r"↑(\d+)", post_completion)
    final_tokens = int(tok_match2.group(1)) if tok_match2 else 0
    ev.log(f"Final input tokens: {final_tokens} (initial: {initial_tokens})")
    res.check(
        "4. Model processed completion (token count increased)",
        final_tokens > initial_tokens,
        f"Tokens did not increase: {initial_tokens} -> {final_tokens}",
    )

    # Step 7: Wait for the completion turn to finish, then verify system
    # still works by sending a simple follow-up prompt.
    ev.log("Waiting for completion turn to finish...")
    wait_for_any(pane, ["Worked for", "Churned for"], timeout=15)
    time.sleep(2)

    pre_followup = cap(pane, ev, "05-pre-followup")
    ev.log("Sending follow-up prompt to verify system still works...")
    send(pane, "What is 7 times 8?", enter=True)

    found_answer = wait_for_any(
        pane,
        ["56", "fifty-six", "fifty six"],
        timeout=45,
    )
    post_followup = cap(pane, ev, "06-post-followup")
    res.check(
        "5. System responds normally after bg completion",
        found_answer is not None,
        f"No answer to 7*8. Screen tail: {post_followup[-300:]}",
    )


# -- Main ---------------------------------------------------------------------
def main():
    ev = EvidenceDir("bash-bg-completion")
    res = TestResult(ev)
    ev.log(f"Evidence: {ev}")
    ev.log(f"Binary: {BINARY}")
    ev.log("Test: bash background task completion delivery")

    subprocess.run(
        ["tmux", "-L", TMUX_SOCKET, "kill-server"], capture_output=True
    )
    time.sleep(0.3)
    TMUX_CONF.write_text(
        "set -g prefix C-a\nunbind C-b\nbind C-a send-prefix\n"
    )
    server = libtmux.Server(
        socket_name=TMUX_SOCKET, config_file=str(TMUX_CONF)
    )
    session = server.new_session(
        session_name=SESSION_NAME, window_name="main", x=WIDTH, y=HEIGHT
    )
    pane = session.active_window.active_pane

    try:
        launch_cmd = (
            f"CLAUDE_BYPASS_PERMISSIONS=1 {BINARY}"
            f" --dangerously-skip-permissions"
        )
        ev.log(f"Launching: {launch_cmd}")
        send(pane, launch_cmd, enter=True)
        found = wait_for(pane, ">", timeout=10) or wait_for(
            pane, "\u276f", timeout=3
        )
        text = cap(pane, ev, "00-launch")
        res.check(
            "0. TUI launches",
            found,
            f"No prompt. Screen: {text[:200]}",
        )
        if found:
            test_bash_bg_completion(pane, res, ev)
    finally:
        ev.write_summary(res)
        ev.write_log()
        try:
            session.kill_session()
        except Exception:
            pass
        subprocess.run(
            ["tmux", "-L", TMUX_SOCKET, "kill-server"], capture_output=True
        )

    ok = res.summary()
    ev.write_log()
    ev.log(f"\nEvidence: {ev}")
    sys.exit(0 if ok else 1)


if __name__ == "__main__":
    main()

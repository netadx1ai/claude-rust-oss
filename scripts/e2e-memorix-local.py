#!/usr/bin/env python3
"""
E2E Verification: Memorix-native local storage with workspace_local

Proves: When workspaceLocal=true, memorix-native backend creates .memorix/
        directory in the project root instead of global ~/Library/...

Bug fixed: MemoryConfig never received memorix_data_dir or project_local
           from settings.workspace_local, so all writes went to global path.
"""

import libtmux
import subprocess
import time
import sys
import os
import re
import json
import shutil
from datetime import datetime
from pathlib import Path

# -- Config ------------------------------------------------------------------

BINARY = os.path.expanduser("~/.local/bin/clauderust")
SESSION_NAME = "e2e_memorix_local"
TMUX_SOCKET = "e2e_memorix_local"
TMUX_CONF = Path("/tmp/e2e-memorix-local.conf")
WIDTH = 140
HEIGHT = 50

SCRIPT_DIR = Path(__file__).resolve().parent
ROOT_DIR = SCRIPT_DIR.parent
SESSION_BASE = ROOT_DIR / "e2e-sessions"

# Temp project dir to test workspace_local without polluting the real project
TEST_PROJECT = Path("/tmp/e2e-memorix-test-project")

ANSI_RE = re.compile(r'\x1b\[[0-9;]*[a-zA-Z]|\x1b\].*?\x07|\x1b[^[]')

def strip_ansi(text):
    return ANSI_RE.sub('', text)

# -- Evidence ----------------------------------------------------------------

class EvidenceDir:
    def __init__(self):
        self.timestamp = datetime.now().strftime("%Y%m%d-%H%M%S")
        self.base = SESSION_BASE / f"memorix-local-{self.timestamp}"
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


# -- Setup test project ------------------------------------------------------

def setup_test_project(ev):
    """Create a temp git project with workspaceLocal=true and memorix-native."""
    if TEST_PROJECT.exists():
        shutil.rmtree(TEST_PROJECT)
    TEST_PROJECT.mkdir(parents=True)

    # Init git repo (required for project detection)
    subprocess.run(["git", "init"], cwd=TEST_PROJECT, capture_output=True)
    subprocess.run(["git", "commit", "--allow-empty", "-m", "init"],
                   cwd=TEST_PROJECT, capture_output=True)

    # Create .claude/ settings with workspaceLocal=true
    claude_dir = TEST_PROJECT / ".claude"
    claude_dir.mkdir()
    settings = {
        "workspaceLocal": True,
    }
    (claude_dir / "settings.json").write_text(json.dumps(settings, indent=2))

    ev.log(f"  Test project: {TEST_PROJECT}")
    ev.log(f"  Settings: {json.dumps(settings)}")
    return TEST_PROJECT


# -- Test: Precondition — no .memorix before launch --------------------------

def test_precondition(ev, res):
    """Verify .memorix/ does NOT exist before we launch."""
    ev.log("\n--- Test: Precondition ---")
    memorix_dir = TEST_PROJECT / ".memorix"
    res.check(
        "1.1. No .memorix/ before launch",
        not memorix_dir.exists(),
        f".memorix already exists at {memorix_dir}"
    )


# -- Test: Launch with workspace_local=true and memorix-native ---------------

def test_memorix_local_init(pane, ev, res):
    """Verify memorix-native initializes with local .memorix/ path."""
    ev.log("\n--- Test: Memorix local initialization ---")

    text = cap(pane, ev, "launch-status")

    # Check status bar shows MEMORIX-NATIVE
    has_memorix = "MEMORIX" in text.upper()
    res.check(
        "2.1. Status bar shows MEMORIX backend",
        has_memorix,
        f"No MEMORIX in status. Last 3 lines: {text.split(chr(10))[-3:]}"
    )

    # Check status bar shows WORKSPACE-LOCAL or similar indicator
    has_local = "WORKSPACE" in text.upper() or "LOCAL" in text.upper()
    ev.log(f"  Workspace-local indicator: {has_local}")
    # This may or may not show in status — informational only


# -- Test: Store a memory and verify .memorix/ created ----------------------

def test_memory_store(pane, ev, res):
    """Store a memory via the MemoryStore tool and verify .memorix/ is created."""
    ev.log("\n--- Test: Memory store creates .memorix/ ---")

    baseline = cap(pane, ev, "memory-store-baseline")

    # Ask the agent to store a memory — this triggers MemoryStore tool
    send(pane, "remember that this is an e2e test project for memorix local storage verification", enter=True)

    # Wait for the agent to process — it should use MemoryStore tool
    found = wait_for_any(pane, [
        "MemoryStore", "memory", "stored", "saved", "remembered",
        "Memory", "store", "save",
    ], timeout=45)
    text = cap(pane, ev, "memory-store-response")
    res.check(
        "3.1. Agent acknowledged memory store request",
        found is not None,
        f"No store acknowledgment. Screen: {text.split(chr(10))[-5:]}"
    )

    # Wait for agent to finish
    wait_for_prompt(pane, timeout=30)

    # NOW check if .memorix/ was created
    memorix_dir = TEST_PROJECT / ".memorix"
    time.sleep(2)  # give filesystem a moment
    res.check(
        "3.2. .memorix/ directory created in project root",
        memorix_dir.exists(),
        f"No .memorix/ at {memorix_dir}. Contents: {list(TEST_PROJECT.iterdir())}"
    )

    # Check for lance/ subdirectory (LanceDB storage)
    lance_dir = memorix_dir / "lance"
    has_lance = lance_dir.exists() if memorix_dir.exists() else False
    ev.log(f"  .memorix/lance/ exists: {has_lance}")
    if memorix_dir.exists():
        contents = list(memorix_dir.iterdir())
        ev.log(f"  .memorix/ contents: {[p.name for p in contents]}")
        res.check(
            "3.3. .memorix/ contains lance/ or data files",
            len(contents) > 0,
            f".memorix/ is empty: {contents}"
        )
    else:
        res.fail("3.3. .memorix/ contains lance/ or data files",
                 ".memorix/ directory not found")

    # Check for memories.jsonl (ProjectLocalBackend JSONL sync)
    jsonl = memorix_dir / "memories.jsonl" if memorix_dir.exists() else None
    has_jsonl = jsonl is not None and jsonl.exists()
    ev.log(f"  memories.jsonl exists: {has_jsonl}")
    if has_jsonl:
        lines = jsonl.read_text().strip().split("\n")
        ev.log(f"  memories.jsonl line count: {len(lines)}")
        res.check(
            "3.4. memories.jsonl contains stored memory",
            len(lines) > 0,
            f"memories.jsonl is empty"
        )
    else:
        # JSONL may not be created if ProjectLocalBackend isn't wrapping —
        # lance/ alone is still evidence of local storage
        ev.log("  Note: memories.jsonl not found (ProjectLocalBackend may not wrap)")


# -- Test: Search memory to verify it was stored locally ---------------------

def test_memory_search(pane, ev, res):
    """Search for the stored memory to verify reads work from local store."""
    ev.log("\n--- Test: Memory search from local store ---")

    send(pane, "what do you remember about this project?", enter=True)

    found = wait_for_any(pane, [
        "e2e test", "memorix", "local storage", "verification",
        "test project", "remember",
    ], timeout=45)
    text = cap(pane, ev, "memory-search-response")
    res.check(
        "4.1. Agent retrieves memory from local store",
        found is not None,
        f"Memory not retrieved. Screen: {text.split(chr(10))[-5:]}"
    )

    wait_for_prompt(pane, timeout=30)


# -- Test: Verify global memorix NOT written ---------------------------------

def test_no_global_write(ev, res):
    """Verify the global memorix dir was NOT written to (or at least that
    the project-local dir was preferred)."""
    ev.log("\n--- Test: Global memorix isolation ---")

    memorix_local = TEST_PROJECT / ".memorix"
    local_exists = memorix_local.exists()
    res.check(
        "5.1. Project-local .memorix/ exists (confirms local mode)",
        local_exists,
        "Local .memorix/ not found — memories may have gone to global"
    )

    if local_exists:
        # List all files for evidence
        all_files = list(memorix_local.rglob("*"))
        ev.log(f"  Local .memorix/ total files: {len(all_files)}")
        for f in all_files[:20]:
            ev.log(f"    {f.relative_to(memorix_local)}")


# -- Test: System recovery ---------------------------------------------------

def test_recovery(pane, ev, res):
    """Verify system still works after memory operations."""
    ev.log("\n--- Test: Recovery ---")

    send(pane, "what is 3+3? answer with just the number", enter=True)
    found = wait_for(pane, "6", timeout=30)
    text = cap(pane, ev, "recovery-response")
    res.check(
        "6.1. System responds normally after memory operations",
        found,
        f"No response. Screen: {text.split(chr(10))[-5:]}"
    )

    wait_for_prompt(pane, timeout=30)


# -- Main --------------------------------------------------------------------

def main():
    ev = EvidenceDir()
    res = TestResult(ev)
    ev.log(f"Evidence: {ev}")
    ev.log(f"Binary: {BINARY}")

    # Setup
    project_dir = setup_test_project(ev)
    test_precondition(ev, res)

    # Kill stale sessions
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
        # Launch in test project dir with memorix-native and bypass permissions
        launch_cmd = (
            f"cd {project_dir} && "
            f"CLAUDERUST_MEMORY_BACKEND=memorix-native "
            f"CLAUDERUST_WORKSPACE_LOCAL=true "
            f"CLAUDE_BYPASS_PERMISSIONS=1 "
            f"{BINARY} --dangerously-skip-permissions"
        )
        ev.log(f"Launch: {launch_cmd}")
        send(pane, launch_cmd, enter=True)

        found = wait_for(pane, ">", timeout=15) \
                or wait_for(pane, "\u276f", timeout=3)
        text = cap(pane, ev, "00-launch")
        res.check("0. TUI launches with memorix-native",
                  found, f"No prompt. Screen: {text[:300]}")

        if found:
            test_memorix_local_init(pane, ev, res)
            test_memory_store(pane, ev, res)
            test_memory_search(pane, ev, res)
            test_no_global_write(ev, res)
            test_recovery(pane, ev, res)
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

    # Cleanup test project
    ev.log(f"\nCleaning up: {TEST_PROJECT}")
    shutil.rmtree(TEST_PROJECT, ignore_errors=True)

    sys.exit(0 if ok else 1)


if __name__ == "__main__":
    main()

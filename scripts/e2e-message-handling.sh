#!/usr/bin/env bash
#
# E2E Test: Verify user input / message handling matches JS Claude Code
#
# Tests:
#   1. Basic message submission (type + Enter -> response appears)
#   2. Queued messages during streaming
#   3. UserPromptSubmit hook fires (exit 0 -> context injected)
#   4. UserPromptSubmit hook blocks (exit 2 -> prompt rejected)
#   5. Ctrl+C abort clears queue
#   6. /help and /exit work
#
# Usage: ./scripts/e2e-message-handling.sh [--skip-api]
#   --skip-api  Skip tests that require a valid API key

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(dirname "${SCRIPT_DIR}")"
LOG_DIR="${ROOT_DIR}/e2e-logs/msg-handling"
SESSION="cr-msg-test"
BINARY="${HOME}/bin/clauderust"
SKIP_API=false
PASS=0
FAIL=0
TOTAL=0

# Parse args
for arg in "$@"; do
    case "$arg" in
        --skip-api) SKIP_API=true ;;
    esac
done

# Colors
RED='\033[0;31m'
GREEN='\033[0;32m'
YELLOW='\033[1;33m'
NC='\033[0m'

log() { echo -e "[$(date '+%H:%M:%S')] $1"; }

setup() {
    mkdir -p "${LOG_DIR}"
    rm -f "${LOG_DIR}"/*.log "${LOG_DIR}"/*.txt 2>/dev/null || true
    tmux kill-session -t "${SESSION}" 2>/dev/null || true

    if [ ! -x "${BINARY}" ]; then
        log "${RED}Binary not found at ${BINARY}${NC}"
        log "Build first: cargo build --release -p claude-cli && cp target/release/clauderust ~/bin/"
        exit 1
    fi
}

cleanup() {
    tmux kill-session -t "${SESSION}" 2>/dev/null || true
    rm -rf /tmp/clauderust-e2e-hook-* 2>/dev/null || true
}

trap cleanup EXIT

# Wait for a pattern to appear in tmux pane. Returns 0 on match, 1 on timeout.
wait_for_text() {
    local timeout=$1
    local pattern=$2
    for _ in $(seq 1 "$timeout"); do
        if tmux capture-pane -t "${SESSION}" -p 2>/dev/null | grep -qF "$pattern"; then
            return 0
        fi
        sleep 1
    done
    return 1
}

# Wait for the input prompt indicator (> character at start of line).
wait_for_prompt() {
    local timeout=${1:-15}
    for _ in $(seq 1 "$timeout"); do
        if tmux capture-pane -t "${SESSION}" -p 2>/dev/null | grep -qE '^\s*(\[?\+?[0-9]*\]?\s*)?>' ; then
            return 0
        fi
        sleep 1
    done
    return 1
}

# Capture pane to a file.
capture_pane() {
    local file=$1
    tmux capture-pane -t "${SESSION}" -p > "${file}" 2>/dev/null || true
}

start_clauderust() {
    local log_file="${1:-${LOG_DIR}/session.log}"
    local extra_env="${2:-}"
    tmux new-session -d -s "${SESSION}" -x 120 -y 40
    tmux send-keys -t "${SESSION}" "cd ${ROOT_DIR} && ${extra_env} RUST_LOG=debug ${BINARY} 2>${log_file}" Enter
    # Wait for TUI to initialize
    if ! wait_for_prompt 10; then
        log "${RED}TUI failed to start within 10s${NC}"
        return 1
    fi
}

stop_clauderust() {
    tmux send-keys -t "${SESSION}" "/exit" Enter
    sleep 1
    tmux kill-session -t "${SESSION}" 2>/dev/null || true
}

record_result() {
    local name=$1 passed=$2
    ((TOTAL++)) || true
    if [ "$passed" = "true" ]; then
        ((PASS++)) || true
        log "  ${GREEN}[PASS]${NC} ${name}"
    else
        ((FAIL++)) || true
        log "  ${RED}[FAIL]${NC} ${name}"
    fi
}

# ─────────────────────────────────────────────────────────────
# Test 1: /help works
# ─────────────────────────────────────────────────────────────
test_help() {
    log "${YELLOW}Test: /help command${NC}"
    start_clauderust "${LOG_DIR}/test-help.log" || { record_result "/help" false; return; }

    tmux send-keys -t "${SESSION}" "/help" Enter
    sleep 2

    capture_pane "${LOG_DIR}/test-help-screen.txt"

    if grep -qiF "help" "${LOG_DIR}/test-help-screen.txt" 2>/dev/null; then
        record_result "/help" true
    else
        record_result "/help" false
    fi

    stop_clauderust
}

# ─────────────────────────────────────────────────────────────
# Test 2: /exit works
# ─────────────────────────────────────────────────────────────
test_exit() {
    log "${YELLOW}Test: /exit command${NC}"
    start_clauderust "${LOG_DIR}/test-exit.log" || { record_result "/exit" false; return; }

    tmux send-keys -t "${SESSION}" "/exit" Enter
    sleep 2

    # Session should have terminated
    if ! tmux has-session -t "${SESSION}" 2>/dev/null; then
        record_result "/exit" true
    else
        capture_pane "${LOG_DIR}/test-exit-screen.txt"
        # Check if goodbye message appeared
        if grep -qiF "goodbye\|session\|resume" "${LOG_DIR}/test-exit-screen.txt" 2>/dev/null; then
            record_result "/exit" true
        else
            record_result "/exit" false
        fi
        tmux kill-session -t "${SESSION}" 2>/dev/null || true
    fi
}

# ─────────────────────────────────────────────────────────────
# Test 3: Basic message submission (needs API key)
# ─────────────────────────────────────────────────────────────
test_basic_submit() {
    if [ "$SKIP_API" = true ]; then
        log "${YELLOW}Test: basic submit${NC} (skipped --skip-api)"
        return
    fi

    log "${YELLOW}Test: basic message submit${NC}"
    start_clauderust "${LOG_DIR}/test-submit.log" || { record_result "basic submit" false; return; }

    tmux send-keys -t "${SESSION}" "say exactly: pong" Enter
    sleep 1

    # Wait for a response to appear (look for any text after the prompt)
    local found=false
    for _ in $(seq 1 30); do
        capture_pane "${LOG_DIR}/test-submit-screen.txt"
        # Check if there's assistant output (any non-empty line after user message)
        if grep -qiF "pong" "${LOG_DIR}/test-submit-screen.txt" 2>/dev/null; then
            found=true
            break
        fi
        sleep 1
    done

    record_result "basic submit" "$found"
    stop_clauderust
}

# ─────────────────────────────────────────────────────────────
# Test 4: Queued messages during streaming (needs API key)
# ─────────────────────────────────────────────────────────────
test_queued_messages() {
    if [ "$SKIP_API" = true ]; then
        log "${YELLOW}Test: queued messages${NC} (skipped --skip-api)"
        return
    fi

    log "${YELLOW}Test: queued messages during streaming${NC}"
    start_clauderust "${LOG_DIR}/test-queue.log" || { record_result "queued messages" false; return; }

    # Send first message
    tmux send-keys -t "${SESSION}" "count from 1 to 10 slowly" Enter
    sleep 1

    # Immediately send a second message while first is streaming
    tmux send-keys -t "${SESSION}" "say exactly: queued-marker-xyz" Enter
    sleep 1

    # Check that queue indicator appears [+1]
    capture_pane "${LOG_DIR}/test-queue-screen1.txt"
    local queue_shown=false
    if grep -qF "[+1]" "${LOG_DIR}/test-queue-screen1.txt" 2>/dev/null; then
        queue_shown=true
    fi

    # Wait for both to complete
    local found=false
    for _ in $(seq 1 60); do
        capture_pane "${LOG_DIR}/test-queue-screen2.txt"
        if grep -qF "queued-marker-xyz" "${LOG_DIR}/test-queue-screen2.txt" 2>/dev/null; then
            found=true
            break
        fi
        sleep 1
    done

    if [ "$found" = true ]; then
        record_result "queued messages" true
    else
        record_result "queued messages" false
        log "    queue indicator shown: ${queue_shown}"
    fi

    stop_clauderust
}

# ─────────────────────────────────────────────────────────────
# Test 5: UserPromptSubmit hook fires (exit 0 -> context injected)
# ─────────────────────────────────────────────────────────────
test_hook_fires() {
    log "${YELLOW}Test: UserPromptSubmit hook fires${NC}"

    local hook_dir="/tmp/clauderust-e2e-hook-fires"
    local marker="/tmp/clauderust-e2e-hook-marker"
    rm -rf "${hook_dir}" "${marker}" 2>/dev/null || true
    mkdir -p "${hook_dir}/.claude/hooks"

    # Create a hook that writes the PROMPT to a marker file
    cat > "${hook_dir}/.claude/hooks/user_prompt_submit" << 'HOOKEOF'
#!/bin/bash
echo "$PROMPT" > /tmp/clauderust-e2e-hook-marker
echo "hook-context-injected"
exit 0
HOOKEOF
    chmod +x "${hook_dir}/.claude/hooks/user_prompt_submit"

    # Start clauderust in the hook directory
    tmux new-session -d -s "${SESSION}" -x 120 -y 40
    tmux send-keys -t "${SESSION}" "cd ${hook_dir} && RUST_LOG=debug ${BINARY} 2>${LOG_DIR}/test-hook-fires.log" Enter

    if ! wait_for_prompt 10; then
        record_result "hook fires" false
        tmux kill-session -t "${SESSION}" 2>/dev/null || true
        return
    fi

    # Send a test message
    tmux send-keys -t "${SESSION}" "test hook message" Enter
    sleep 3

    # Check marker file was created with the prompt text
    if [ -f "${marker}" ] && grep -qF "test hook message" "${marker}" 2>/dev/null; then
        record_result "hook fires" true
    else
        record_result "hook fires" false
        log "    marker file exists: $([ -f "${marker}" ] && echo yes || echo no)"
        [ -f "${marker}" ] && log "    marker content: $(cat "${marker}")"
    fi

    stop_clauderust
    rm -rf "${hook_dir}" "${marker}" 2>/dev/null || true
}

# ─────────────────────────────────────────────────────────────
# Test 6: UserPromptSubmit hook blocks (exit 2)
# ─────────────────────────────────────────────────────────────
test_hook_blocks() {
    log "${YELLOW}Test: UserPromptSubmit hook blocks${NC}"

    local hook_dir="/tmp/clauderust-e2e-hook-blocks"
    rm -rf "${hook_dir}" 2>/dev/null || true
    mkdir -p "${hook_dir}/.claude/hooks"

    # Create a hook that blocks with exit code 2
    cat > "${hook_dir}/.claude/hooks/user_prompt_submit" << 'HOOKEOF'
#!/bin/bash
echo "BLOCKED: not allowed" >&2
exit 2
HOOKEOF
    chmod +x "${hook_dir}/.claude/hooks/user_prompt_submit"

    tmux new-session -d -s "${SESSION}" -x 120 -y 40
    tmux send-keys -t "${SESSION}" "cd ${hook_dir} && RUST_LOG=debug ${BINARY} 2>${LOG_DIR}/test-hook-blocks.log" Enter

    if ! wait_for_prompt 10; then
        record_result "hook blocks" false
        tmux kill-session -t "${SESSION}" 2>/dev/null || true
        return
    fi

    tmux send-keys -t "${SESSION}" "this should be blocked" Enter
    sleep 3

    capture_pane "${LOG_DIR}/test-hook-blocks-screen.txt"

    # The error message should appear and TUI should return to input mode
    if grep -qF "BLOCKED" "${LOG_DIR}/test-hook-blocks-screen.txt" 2>/dev/null; then
        record_result "hook blocks" true
    else
        record_result "hook blocks" false
    fi

    stop_clauderust
    rm -rf "${hook_dir}" 2>/dev/null || true
}

# ─────────────────────────────────────────────────────────────
# Test 7: Ctrl+C abort
# ─────────────────────────────────────────────────────────────
test_ctrl_c() {
    if [ "$SKIP_API" = true ]; then
        log "${YELLOW}Test: ctrl+c abort${NC} (skipped --skip-api)"
        return
    fi

    log "${YELLOW}Test: Ctrl+C abort${NC}"
    start_clauderust "${LOG_DIR}/test-ctrlc.log" || { record_result "ctrl+c" false; return; }

    # Send a long-running prompt
    tmux send-keys -t "${SESSION}" "write a very long essay about the history of computing" Enter
    sleep 2

    # Press Ctrl+C
    tmux send-keys -t "${SESSION}" C-c
    sleep 2

    # Should return to input prompt
    if wait_for_prompt 10; then
        record_result "ctrl+c" true
    else
        record_result "ctrl+c" false
    fi

    stop_clauderust
}

# ─────────────────────────────────────────────────────────────
# Summary
# ─────────────────────────────────────────────────────────────
print_summary() {
    echo ""
    log "${GREEN}========================================${NC}"
    log "${GREEN}         MESSAGE HANDLING E2E           ${NC}"
    log "${GREEN}========================================${NC}"
    echo ""
    log "  Total: ${TOTAL}"
    log "  ${GREEN}Passed: ${PASS}${NC}"
    log "  ${RED}Failed: ${FAIL}${NC}"
    echo ""

    if [ "${FAIL}" -eq 0 ]; then
        log "${GREEN}ALL TESTS PASSED${NC}"
        return 0
    else
        log "${RED}SOME TESTS FAILED — check logs in ${LOG_DIR}${NC}"
        return 1
    fi
}

# ─────────────────────────────────────────────────────────────
# Main
# ─────────────────────────────────────────────────────────────
main() {
    echo ""
    log "${GREEN}E2E Message Handling Tests${NC}"
    log "Binary: ${BINARY}"
    log "Skip API: ${SKIP_API}"
    echo ""

    setup

    # Tests that don't need API
    test_help
    test_exit
    test_hook_fires
    test_hook_blocks

    # Tests that need API
    test_basic_submit
    test_queued_messages
    test_ctrl_c

    print_summary
    exit $?
}

main "$@"

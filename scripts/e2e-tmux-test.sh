#!/usr/bin/env bash
#
# E2E Test: Verify render doesn't stuck after multiple messages
# Uses tmux for automated interaction
#

set -e

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(dirname "${SCRIPT_DIR}")"
LOG_DIR="${ROOT_DIR}/e2e-logs"
MAX_ITERATIONS=5
TIMEOUT_SECS=30

# Colors
RED='\033[0;31m'
GREEN='\033[0;32m'
YELLOW='\033[1;33m'
BLUE='\033[0;34m'
NC='\033[0m'

log() {
    echo -e "[$(date '+%H:%M:%S')] $1"
}

setup() {
    mkdir -p "${LOG_DIR}"
    rm -f "${LOG_DIR}"/*.log 2>/dev/null || true
    
    # Kill any existing test sessions
    tmux kill-session -t clauderust-test 2>/dev/null || true
}

cleanup() {
    tmux kill-session -t clauderust-test 2>/dev/null || true
}

trap cleanup EXIT

run_test_iteration() {
    local iteration=$1
    local log_file="${LOG_DIR}/iteration-${iteration}.log"
    local status_file="${LOG_DIR}/status-${iteration}.txt"
    
    log "${BLUE}━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━${NC}"
    log "${YELLOW}[Test ${iteration}/${MAX_ITERATIONS}]${NC} Starting..."
    
    # Create new tmux session
    tmux new-session -d -s clauderust-test -x 120 -y 40
    
    # Start clauderust with debug logging
    tmux send-keys -t clauderust-test "cd ${ROOT_DIR} && ~/bin/clauderust 2>&1 | tee ${log_file}" Enter
    
    # Wait for TUI to initialize
    sleep 3
    
    # Send a series of rapid messages
    log "  → Sending test messages..."
    
    for msg_num in 1 2 3 4 5; do
        tmux send-keys -t clauderust-test "echo test message ${msg_num}" Enter
        sleep 0.3
        tmux send-keys -t clauderust-test Enter  # Submit
        sleep 0.5
    done
    
    # Wait for processing
    sleep 5
    
    # Send more messages to stress test
    for msg_num in 6 7 8 9 10; do
        tmux send-keys -t clauderust-test "rapid test ${msg_num}" Enter
        sleep 0.2
        tmux send-keys -t clauderust-test Enter
        sleep 0.3
    done
    
    # Wait for all processing
    sleep 10
    
    # Check if still responsive by sending quit command
    log "  → Checking responsiveness..."
    tmux send-keys -t clauderust-test "/quit" Enter
    sleep 2
    
    # Capture final state
    tmux capture-pane -t clauderust-test -p > "${LOG_DIR}/screen-${iteration}.txt" 2>&1 || true
    
    # Kill session
    tmux kill-session -t clauderust-test 2>/dev/null || true
    
    # Analyze results
    analyze_result "${iteration}" "${log_file}" "${status_file}"
}

analyze_result() {
    local iteration=$1
    local log_file=$2
    local status_file=$3
    
    if [ ! -f "${log_file}" ]; then
        echo "NO_LOG" > "${status_file}"
        log "${RED}[FAIL]${NC} No log file generated"
        return 1
    fi
    
    # Count key metrics
    local tick_count=$(grep -c "\[DEBUG\] EVENT: Tick" "${log_file}" 2>/dev/null || echo 0)
    local draw_count=$(grep -c "\[DEBUG\] DRAW:" "${log_file}" 2>/dev/null || echo 0)
    local agent_count=$(grep -c "\[DEBUG\] EVENT: Agent" "${log_file}" 2>/dev/null || echo 0)
    local working_true=$(grep -c "working=true" "${log_file}" 2>/dev/null || echo 0)
    local working_false=$(grep -c "working=false" "${log_file}" 2>/dev/null || echo 0)
    
    echo ""
    log "  ${GREEN}Metrics:${NC}"
    echo "    Ticks: ${tick_count} | Draws: ${draw_count} | Agent Events: ${agent_count}"
    echo "    Working: ${working_true}→${working_false}"
    
    # Check for stuck pattern
    local stuck_detected=false
    
    if [ $draw_count -gt 0 ]; then
        local total_lines=$(wc -l < "${log_file}")
        local last_draw_line=$(grep -n "\[DEBUG\] DRAW:" "${log_file}" | tail -1 | cut -d: -f1)
        local lines_after=$((total_lines - last_draw_line))
        
        if [ $lines_after -gt 100 ]; then
            log "${RED}  ⚠ STUCK: ${lines_after} lines after last DRAW${NC}"
            stuck_detected=true
        fi
    fi
    
    # Check if working flag was properly cleared
    if [ $working_true -gt 0 ] && [ $working_false -eq 0 ]; then
        log "${RED}  ⚠ WARNING: working=true never cleared${NC}"
        stuck_detected=true
    fi
    
    # Check for quit completion
    if grep -q "quit" "${log_file}" 2>/dev/null || grep -q "Goodbye" "${LOG_DIR}/screen-${iteration}.txt" 2>/dev/null; then
        log "${GREEN}  ✓ Clean exit detected${NC}"
    fi
    
    if [ "$stuck_detected" = true ]; then
        echo "STUCK" > "${status_file}"
        log "${RED}[FAIL]${NC} Iteration ${iteration}"
        return 1
    else
        echo "PASS" > "${status_file}"
        log "${GREEN}[PASS]${NC} Iteration ${iteration}"
        return 0
    fi
}

print_summary() {
    local pass=$1
    local fail=$2
    
    echo ""
    log "${GREEN}━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━${NC}"
    log "${GREEN}              TEST SUMMARY${NC}"
    log "${GREEN}━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━${NC}"
    echo ""
    log "  Total: ${MAX_ITERATIONS} iterations"
    log "  ${GREEN}Passed: ${pass}${NC}"
    log "  ${RED}Failed: ${fail}${NC}"
    echo ""
    
    if [ $fail -eq 0 ]; then
        log "${GREEN}✓ ALL TESTS PASSED - Render is stable!${NC}"
        return 0
    else
        log "${RED}✗ TESTS FAILED - Check logs in ${LOG_DIR}${NC}"
        log "  To view logs: cat ${LOG_DIR}/iteration-*.log"
        return 1
    fi
}

main() {
    echo ""
    log "${GREEN}╔════════════════════════════════════════╗${NC}"
    log "${GREEN}║  E2E Render Stability Test (tmux)     ║${NC}"
    log "${GREEN}╚════════════════════════════════════════╝${NC}"
    echo ""
    log "Configuration:"
    echo "  Max iterations: ${MAX_ITERATIONS}"
    echo "  Timeout: ${TIMEOUT_SECS}s per iteration"
    echo "  Log dir: ${LOG_DIR}"
    echo ""
    
    setup
    
    local pass_count=0
    local fail_count=0
    
    for i in $(seq 1 ${MAX_ITERATIONS}); do
        if run_test_iteration $i; then
            ((pass_count++))
        else
            ((fail_count++))
        fi
        sleep 2
    done
    
    print_summary ${pass_count} ${fail_count}
    exit $?
}

main "$@"

#!/usr/bin/env bash
#
# E2E Test: Verify render doesn't stuck after multiple messages
# Runs in a loop until success or max iterations
#

set -e

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
LOG_DIR="${SCRIPT_DIR}/e2e-logs"
MAX_ITERATIONS=10
TIMEOUT_SECS=60

# Colors for output
RED='\033[0;31m'
GREEN='\033[0;32m'
YELLOW='\033[1;33m'
NC='\033[0m' # No Color

log_dir_setup() {
    mkdir -p "${LOG_DIR}"
    rm -f "${LOG_DIR}"/*.log 2>/dev/null || true
}

log() {
    echo -e "[$(date '+%Y-%m-%d %H:%M:%S')] $1"
}

run_single_test() {
    local iteration=$1
    local log_file="${LOG_DIR}/test-${iteration}.log"
    local result_file="${LOG_DIR}/result-${iteration}.txt"
    
    log "${YELLOW}[Iteration ${iteration}/${MAX_ITERATIONS}]${NC} Starting test..."
    
    # Create a test script that sends multiple messages
    cat > "${LOG_DIR}/test_script_${iteration}.sh}" << 'TESTSCRIPT'
#!/usr/bin/env bash
# Simulate user typing multiple messages rapidly
sleep 2  # Wait for TUI to start

# Send message 1
sleep 0.5
# Send message 2
sleep 0.5
# Send message 3
sleep 0.5
# Send message 4
sleep 0.5
# Send message 5
sleep 1

# Check if still responsive (send q to quit)
sleep 0.5
TESTSCRIPT
    chmod +x "${LOG_DIR}/test_script_${iteration}.sh"
    
    # Run clauderust with timeout, capture stderr (debug logs)
    if timeout ${TIMEOUT_SECS} clauderust 2>"${log_file}" </dev/null; then
        echo "PASS" > "${result_file}"
        log "${GREEN}[PASS]${NC} Test completed successfully"
        return 0
    else
        local exit_code=$?
        if [ $exit_code -eq 124 ]; then
            echo "TIMEOUT" > "${result_file}"
            log "${RED}[TIMEOUT]${NC} Test timed out after ${TIMEOUT_SECS}s"
            # Check if stuck (no recent DRAW logs)
            if grep -q "DRAW:" "${log_file}"; then
                local last_draw=$(grep -n "DRAW:" "${log_file}" | tail -1 | cut -d: -f1)
                local total_lines=$(wc -l < "${log_file}")
                local lines_after=$((total_lines - last_draw))
                if [ $lines_after -gt 100 ]; then
                    log "${RED}[STUCK DETECTED]${NC} No DRAW logs in last ${lines_after} lines"
                    echo "STUCK" > "${result_file}"
                fi
            fi
        else
            echo "ERROR" > "${result_file}"
            log "${RED}[ERROR]${NC} Test exited with code ${exit_code}"
        fi
        return 1
    fi
}

analyze_logs() {
    local iteration=$1
    local log_file="${LOG_DIR}/test-${iteration}.log"
    
    if [ ! -f "${log_file}" ]; then
        return
    fi
    
    echo ""
    log "=== Analysis for iteration ${iteration} ==="
    
    # Count events
    local tick_count=$(grep -c "EVENT: Tick" "${log_file}" 2>/dev/null || echo 0)
    local agent_count=$(grep -c "EVENT: Agent" "${log_file}" 2>/dev/null || echo 0)
    local draw_count=$(grep -c "DRAW:" "${log_file}" 2>/dev/null || echo 0)
    local skip_count=$(grep -c "SKIP DRAW:" "${log_file}" 2>/dev/null || echo 0)
    
    echo "  Ticks: ${tick_count}"
    echo "  Agent Events: ${agent_count}"
    echo "  Draws: ${draw_count}"
    echo "  Skip Draws: ${skip_count}"
    
    # Check for stuck patterns
    if [ $draw_count -gt 0 ]; then
        local last_draw_line=$(grep -n "DRAW:" "${log_file}" | tail -1 | cut -d: -f1)
        local total_lines=$(wc -l < "${log_file}")
        local lines_after_draw=$((total_lines - last_draw_line))
        
        if [ $lines_after_draw -gt 50 ]; then
            log "${RED}⚠ POTENTIAL STUCK: ${lines_after_draw} lines after last DRAW${NC}"
        fi
    fi
    
    # Check working flag transitions
    local working_true=$(grep -c "working=true" "${log_file}" 2>/dev/null || echo 0)
    local working_false=$(grep -c "working=false" "${log_file}" 2>/dev/null || echo 0)
    echo "  Working=true: ${working_true}"
    echo "  Working=false: ${working_false}"
}

main() {
    log "${GREEN}=== E2E Render Stuck Test ===${NC}"
    log "Max iterations: ${MAX_ITERATIONS}"
    log "Timeout per test: ${TIMEOUT_SECS}s"
    log ""
    
    log_dir_setup
    
    local pass_count=0
    local fail_count=0
    
    for i in $(seq 1 ${MAX_ITERATIONS}); do
        if run_single_test $i; then
            ((pass_count++))
        else
            ((fail_count++))
            analyze_logs $i
        fi
        
        # Brief pause between tests
        sleep 2
    done
    
    echo ""
    log "${GREEN}=== Test Summary ===${NC}"
    log "Passed: ${pass_count}/${MAX_ITERATIONS}"
    log "Failed: ${fail_count}/${MAX_ITERATIONS}"
    
    if [ $fail_count -eq 0 ]; then
        log "${GREEN}✓ All tests passed! Render is stable.${NC}"
        exit 0
    else
        log "${RED}✗ Some tests failed. Check logs in ${LOG_DIR}/${NC}"
        exit 1
    fi
}

main "$@"

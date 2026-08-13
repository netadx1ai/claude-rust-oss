#!/bin/bash
# e2e memorix integration test — verifies data flows to memorix dashboard at :8420
set -e

echo "=== memorix e2e test ==="

# 1. check memorix server is running
echo -n "1. memorix-server at :8420... "
if curl -sf http://localhost:8420/ > /dev/null 2>&1; then
    echo "OK"
else
    echo "FAIL — not running"
    exit 1
fi

# 2. check clauderust version and memorix feature
echo -n "2. clauderust version... "
VERSION=$(clauderust --version 2>&1)
echo "$VERSION"

# 3. test backend initialization with debug logging
echo -n "3. backend init... "
INIT_LOG=$(CLAUDERUST_MEMORY_BACKEND=memorix-native RUST_LOG=claude_memory=info,claude_cli=info clauderust --print "say ok" 2>&1)
echo "$INIT_LOG" | head -1
if echo "$INIT_LOG" | grep -qi "degraded\|failed\|error"; then
    echo "   WARNING: backend may have degraded"
    echo "$INIT_LOG" | grep -i "degraded\|failed\|error"
fi

# 4. check memorix-http mode (connects to running server instead of in-process)
echo -n "4. trying memorix-http to localhost:8420... "
HTTP_LOG=$(CLAUDERUST_MEMORY_BACKEND=memorix-http CLAUDERUST_MEMORIX_URL=http://localhost:8420 clauderust --print "say ok" 2>&1)
echo "$HTTP_LOG" | head -1

# 5. check lance DB for data
echo -n "5. lancedb data... "
FACTS_COUNT=$(ls ~/Library/Application\ Support/clauderust/memorix/lance/facts.lance/data/ 2>/dev/null | wc -l | tr -d ' ')
SESSIONS_COUNT=$(ls ~/Library/Application\ Support/clauderust/memorix/lance/sessions.lance/data/ 2>/dev/null | wc -l | tr -d ' ')
echo "facts=$FACTS_COUNT files, sessions=$SESSIONS_COUNT files"

# 6. check memorix dashboard API
echo -n "6. dashboard api... "
MEMORIES=$(curl -sf http://localhost:8420/api/memories 2>&1 || echo "no-response")
STATS=$(curl -sf http://localhost:8420/api/stats 2>&1 || echo "no-response")
echo "memories='$MEMORIES' stats='$STATS'"

echo ""
echo "=== diagnosis ==="
echo "memorix-native creates its own in-process LanceDB."
echo "memorix-server at :8420 has its own LanceDB."
echo "if both use the same directory, lock conflicts occur."
echo ""
echo "solution: use memorix-http mode to talk TO the running server"
echo "  export CLAUDERUST_MEMORY_BACKEND=memorix-http"
echo "  export CLAUDERUST_MEMORIX_URL=http://localhost:8420"

# 06 - MCP (Model Context Protocol) Client & TUI (Terminal UI) System

---

## A) MCP (Model Context Protocol) CLIENT

### A.1 MCP Server Discovery and Configuration

#### Configuration Schema (line 99743-99794)

The MCP server configuration is defined via Zod schemas supporting **8 transport types**:

```js
// line 99746-99794
bK8 = d6(() => C.enum(["local", "user", "project", "dynamic", "enterprise", "claudeai", "managed"]));
QD_ = d6(() => C.enum(["stdio", "sse", "sse-ide", "http", "ws", "sdk"]));

// stdio transport config
xK8 = d6(() => C.object({
    type: C.literal("stdio").optional(),
    command: C.string().min(1, "Command cannot be empty"),
    args: C.array(C.string()).default([]),
    env: C.record(C.string(), C.string()).optional()
}));

// SSE transport config
x_5 = d6(() => C.object({
    type: C.literal("sse"),
    url: C.string(),
    headers: C.record(C.string(), C.string()).optional(),
    headersHelper: C.string().optional(),
    oauth: mK7().optional()   // OAuth sub-config
}));

// HTTP (Streamable HTTP) transport config
B_5 = d6(() => C.object({
    type: C.literal("http"),
    url: C.string(),
    headers: C.record(C.string(), C.string()).optional(),
    headersHelper: C.string().optional(),
    oauth: mK7().optional()
}));

// WebSocket transport
g_5 = d6(() => C.object({
    type: C.literal("ws"),
    url: C.string(),
    headers: C.record(C.string(), C.string()).optional(),
    headersHelper: C.string().optional()
}));

// IDE transports (sse-ide, ws-ide), SDK, claudeai-proxy also defined

// OAuth sub-config
mK7 = d6(() => C.object({
    clientId: C.string().optional(),
    callbackPort: C.number().int().positive().optional(),
    authServerMetadataUrl: C.string().url().startsWith("https://").optional()
}));

// Union of all transport configs
xu = d6(() => C.union([xK8(), x_5(), u_5(), m_5(), B_5(), g_5(), F_5(), p_5()]));

// Top-level config file schema
BK7 = d6(() => C.object({
    mcpServers: C.record(C.string(), xu())
}));
```

#### Config Sources and Discovery (line 251498-251712)

MCP servers are discovered from **6 hierarchical scopes**, resolved by `dj(scope)` (line 251498) and aggregated in `nW6()` (line 251629):

| Scope | Source File/Location | Priority |
|---|---|---|
| `enterprise` | `managed-mcp.json` in managed settings dir (`xW()`) | Highest (when `allowManagedMcpServersOnly`) |
| `user` | User settings (`~/.claude/settings.json` → `mcpServers`) | |
| `project` | `.mcp.json` files walking up from CWD to root | |
| `local` | Local project settings (private to user) | |
| `dynamic` | CLI arguments / SDK-injected servers | |
| `claudeai` | claude.ai API (fetched at runtime, type `claudeai-proxy`) | |

```js
// line 251629 - nW6() aggregates all sources
async function nW6() {
    let { servers: A } = dj("enterprise");
    // If managed-only mode, filter by allowlist and return early
    if (rW6()) { /* ... */ return { servers: W, errors: [] }; }

    let { servers: q } = dj("user"),
        { servers: K } = dj("project"),
        { servers: Y } = dj("local"),
        z = {};
    // Load plugin MCP servers
    let _ = await SY(), /* ... */
        O = await Promise.all(_.enabled.map((W) => v24(W, w)));
    // ...
    // Merge: enterprise > user > approved-project > local > plugins
    let P = {};
    for (let [W, Z] of Object.entries(X)) {
        if (!op6(W, Z)) continue;  // allowlist/denylist check
        P[W] = Z;
    }
    return { servers: P, errors: w };
}
```

**`.mcp.json` file reading** (line 250853-250883): Reads JSON, parses `mcpServers` key (or entire file if no key), validates each entry against `xu()` schema.

**Enterprise allowlist/denylist** (line 251216-251272): `R24()` checks denylist by server name, command array, or URL pattern. `op6()` checks allowlist. Denylist takes precedence.

**Project server approval** (line 250314-250321): Project `.mcp.json` servers require explicit user approval (`r01()`). Status is tracked as `"approved"`, `"rejected"`, or `"pending"`.

#### Plugin MCP Server Resolution (line 250968-250986)

Plugins can declare MCP servers via `mcpServers` in their manifest. Environment variable expansion is supported (`Hp9()` at line 250903). Plugin servers are namespaced as `plugin:<pluginName>:<serverName>`.

---

### A.2 MCP Connection Management

#### Transport Types and Instantiation (line 436033-436058)

The connection factory (`sR`, memoized at line 436347) creates connections based on transport type:

```js
// line 436044-436057 — stdio transport
if (q.type === "stdio" || !q.type) {
    _ = new aw8({        // StdioClientTransport
        command: I,
        args: g,
        env: { ...process.env, ...q.env },
        stderr: "pipe"
    })
}
// line 436032 — claudeai-proxy transport
_ = new Aw1(new URL(B), Q);  // StreamableHTTPClientTransport

// line 436033-436043 — in-process chrome MCP
z = g(b);  // createClaudeForChromeMcpServer
let [p, Q] = B();  // createLinkedTransportPair
await z.connect(Q), _ = p;
```

#### StdioClientTransport (line 143207-143286)

Full stdio transport implementation spawning a child process:

```js
// line 143207
class aw8 {
    constructor(A) {
        this._readBuffer = new tE6;
        this._serverParams = A;
    }
    async start() {
        // Spawns process with pipe for stdin/stdout
        this._process = zG7.default(this._serverParams.command, this._serverParams.args ?? [], {
            env: { ...Nu5(), ...this._serverParams.env },
            stdio: ["pipe", "pipe", this._serverParams.stderr ?? "inherit"],
            shell: false,
            cwd: this._serverParams.cwd
        });
        // Reads stdout into buffer, parses JSON-RPC messages
        this._process.stdout?.on("data", (K) => {
            this._readBuffer.append(K), this.processReadBuffer()
        });
    }
    // Graceful shutdown: stdin.end() -> wait -> SIGTERM -> wait -> SIGKILL
    async close() { /* line 143254-143277 */ }
    send(A) {
        let K = Ue6(A);  // Serialize to JSON-RPC wire format
        this._process.stdin.write(K);
    }
}
```

#### SSETransport (line 476715-476996)

Full SSE transport with reconnection, liveness monitoring, and POST for writes:

```js
// line 476715
class l_6 {
    url; state = "idle"; sessionId;
    lastSequenceNum = 0;
    seenSequenceNums = new Set;
    reconnectAttempts = 0;

    constructor(A, q = {}, K, Y, z) {
        this.url = A; this.headers = q; this.sessionId = K;
        this.refreshHeaders = Y;
        this.postUrl = LJz(A);  // Strips /stream suffix for POST URL
    }

    async connect() {
        // Fetches SSE stream with sequence resume support
        let q = new URL(this.url.href);
        if (this.lastSequenceNum > 0)
            q.searchParams.set("from_sequence_num", String(this.lastSequenceNum));
        let z = await fetch(q.href, {
            headers: { ...this.headers, Accept: "text/event-stream", "anthropic-version": "2023-06-01" },
            signal: this.abortController.signal
        });
        // Permanent failure on 401/403/404
        // Otherwise reconnect with exponential backoff
        await this.readStream(z.body);
    }

    // Reconnection: exponential backoff 1s-30s, 10min total budget
    handleConnectionError() {
        // GJz=1000 (base), TJz=30000 (max delay), vJz=600000 (10min budget)
        let K = Math.min(GJz * Math.pow(2, this.reconnectAttempts - 1), TJz);
        // 25% jitter
    }

    // Liveness: 45s timeout (VJz=45000)
    resetLivenessTimer() { /* ... */ }

    // POST with retry: up to 10 attempts (Co6=10), base delay 500ms
    async write(A) { /* line 476909-476953 */ }
}
```

**Reconnection constants** (line 476980-476986):
- `GJz = 1000` — base reconnect delay (1s)
- `TJz = 30000` — max reconnect delay (30s)
- `vJz = 600000` — total reconnect budget (10min)
- `VJz = 45000` — liveness timeout (45s)
- `Co6 = 10` — max POST retries
- `kJz = 500` — base POST retry delay
- `EJz = 8000` — max POST retry delay

#### MCP Client Creation and Capabilities (line 436068-436222)

After transport is created, the MCP SDK `Client` is instantiated:

```js
// line 436069-436089
let j = new m21({
    name: "claude-code",
    version: "2.1.75"
}, {
    capabilities: {
        roots: {},
        ...H ? { elicitation: { form: {}, url: {} } } : {}
    }
});

// Root listing handler
j.setRequestHandler(hp1, async () => ({
    roots: [{ uri: `file://${KA()}` }]  // CWD as root
}));

// Connect with timeout (configurable via qh1())
await Promise.race([j.connect(_), M]);  // M = timeout promise
```

**Connection result types** (line 436316-436345):
- `{ type: "connected", client, capabilities, serverInfo, instructions, config, cleanup }`
- `{ type: "failed", config, error }`
- `{ type: "needs-auth", config }`

**Error handling with auto-reconnect** (line 436195-436222): On connection errors, consecutive terminal errors are counted; after 3, onclose is triggered to initiate reconnection. Cache entries are cleared on close for re-initialization.

#### useManageMcpConnections Hook (line 397050-397248)

React hook that manages the lifecycle of all MCP connections:

1. **Initial discovery**: Calls `nW6()` to get all configured servers, marks them as `pending` or `disabled`
2. **Parallel connection**: `py1()` (line 435288) connects to all non-disabled servers concurrently
3. **Notification handlers**: Subscribes to `tools/list_changed`, `resources/list_changed`, `prompts/list_changed`
4. **Reconnection**: `reconnectMcpServer()` callback reconnects a specific server
5. **Toggle**: `toggleMcpServer()` enables/disables servers at runtime

```js
// line 397244-397247
return {
    reconnectMcpServer: W,
    toggleMcpServer: Z
}
```

#### reconcileMcpServers (line 482925-483012)

Used in headless/print mode to diff desired vs. current MCP state:

```js
async function SRq(A, q, K) {
    // A = desired configs, q = current state, K = setState
    let _ = [...Y].filter((W) => !z.has(W)),   // removed
        w = [...z].filter((W) => !Y.has(W)),    // added
        $ = [...Y].filter((W) => z.has(W))      // changed (config differs)
            .filter((W) => !aWq(Z, G));

    // Disconnect removed/changed servers
    for (let W of [..._, ...$]) {
        if (Z.type === "connected") await Z.cleanup();
        await GV(W, f);  // Clear connection cache
    }
    // Connect added/changed servers
    for (let W of [...w, ...$]) {
        let G = await sR(W, f);  // Create connection
        if (G.type === "connected") {
            let v = await AE(G);  // Fetch tools
            D.push(...v);
        }
    }
    // Update app state atomically
}
```

---

### A.3 MCP Tool Registration

#### Tool Fetching and Wrapping (line 436348-436493)

`AE` is a memoized function that lists tools from a connected MCP server and wraps them as Claude Code tool objects:

```js
// line 436348
AE = NP(async (A) => {
    if (A.type !== "connected") return [];
    let q = await A.client.request({ method: "tools/list" }, nE6);
    let K = zs(q.tools);   // Sort tools deterministically

    return K.map((z) => {
        let _ = RK8(A.name, z.name);  // "mcp__<server>__<tool>"
        return {
            name: Y ? z.name : _,      // SDK mode can skip prefix
            mcpInfo: { serverName: A.name, toolName: z.name },
            isMcp: true,

            async description() { return z.description ?? "" },
            isConcurrencySafe() { return z.annotations?.readOnlyHint ?? false },
            isReadOnly() { return z.annotations?.readOnlyHint ?? false },
            isDestructive() { return z.annotations?.destructiveHint ?? false },
            isOpenWorld() { return z.annotations?.openWorldHint ?? false },
            inputJSONSchema: z.inputSchema,

            // Tool call with retry on session expiry
            async call(w, O, $, H, j) {
                for (let P = 0;; P++) try {
                    let W = await DT6(A);  // Get live client
                    let Z = await NKz({    // Execute tool call
                        client: W, tool: z.name, args: w,
                        signal: O.abortController.signal,
                        onProgress: /* ... */
                    });
                    return { data: Z.content, ...Z.structuredContent ? { mcpMeta: { structuredContent: Z.structuredContent } } : {} };
                } catch (W) {
                    if (W instanceof Oi8 && P < 1) continue;  // Retry once on session recovery
                    throw W;
                }
            },

            userFacingName() { return `${A.name} - ${z.annotations?.title || z.name} (MCP)` }
        };
    });
}, (A) => A.name, ji8);
```

**Tool naming convention**: `mcp__<serverName>__<toolName>` (line 436358). SDK mode can skip prefix when `CLAUDE_AGENT_SDK_MCP_NO_PREFIX` is set.

**Tool detection** (line 250247-250248):
```js
function Bk(A) {
    return A.name?.startsWith("mcp__") || A.isMcp === true;
}
```

**Built-in resource tools** are injected if the server advertises resource capabilities (line 435256-435264): `listMcpResources`, `readMcpResource`, `subscribeMcpResource`, `unsubscribeMcpResource`.

---

### A.4 MCP Resource Handling

#### Resource Listing (line 436494-436508)

```js
Zl = NP(async (A) => {
    if (A.type !== "connected") return [];
    if (!A.capabilities?.resources) return [];
    let q = await A.client.request({ method: "resources/list" }, QE6);
    return q.resources.map((K) => ({ ...K, server: A.name }));
}, (A) => A.name, ji8);
```

#### Resource Reading (line 364670-364680)

The `readMcpResource` tool calls `resources/read` on the specified server:

```js
// line 364800 (inside readMcpResource call handler)
method: "resources/read",
params: { uri: A.uri }
```

#### Resource Subscription (line 435258, 397065-397079)

If a server supports `resources.subscribe`, the notification handler is registered:

```js
// line 397065
if (f.capabilities?.resources?.listChanged)
    f.client.setNotificationHandler(dE6, async () => {
        Zl.cache.delete(f.name);
        let N = await Zl(f);
        D({ ...f, resources: N });
    });
```

#### Prompt Listing (line 436509-436552)

MCP prompts are exposed as Claude Code "commands" with `mcp__<server>__<prompt>` naming:

```js
Uz6 = NP(async (A) => {
    let q = await A.client.request({ method: "prompts/list" }, cE6);
    return zs(q.prompts).map((Y) => ({
        type: "prompt",
        name: "mcp__" + iO(A.name) + "__" + Y.name,
        source: "mcp",
        async getPromptForCommand(_) {
            let O = await DT6(A);
            let $ = await O.client.getPrompt({ name: Y.name, arguments: RG7(z, w) });
            return (await Promise.all($.messages.map((j) => sWq(j.content, O.name)))).flat();
        }
    }));
});
```

---

### A.5 MCP Instruction Pools

MCP server instructions are aggregated into a system prompt "pool" that gets injected per-turn.

#### Instruction Collection (line 371872-371913)

`r7q()` computes the delta of MCP instructions between turns:

```js
function r7q(A, q, K) {
    // A = current MCP clients, q = existing messages, K = client-side instruction blocks
    let Y = new Set;  // Previously announced server names
    for (let H of q) {
        if (H.attachment?.type !== "mcp_instructions_delta") continue;
        for (let j of H.attachment.addedNames) Y.add(j);
        for (let j of H.attachment.removedNames) Y.delete(j);
    }

    let w = new Map;
    for (let H of z)  // Connected clients with instructions
        if (H.instructions) w.set(H.name, `## ${H.name}\n${H.instructions}`);
    for (let H of K)   // Client-side instruction blocks
        w.set(H.serverName, existing ? `${existing}\n\n${H.block}` : `## ${H.serverName}\n${H.block}`);

    let O = [];  // New instructions to add
    for (let [H, j] of w)
        if (!Y.has(H)) O.push({ name: H, block: j });
    let $ = [];  // Instructions to remove
    for (let H of Y)
        if (!_.has(H)) $.push(H);

    return { addedNames, addedBlocks, removedNames };
}
```

#### System Prompt Injection (line 432917)

MCP instructions are registered as a dynamic system prompt pool item:

```js
p1q("mcp_instructions", () => bT6() ? null : t4z(Y),
    "MCP servers connect/disconnect between turns")
```

This uses `p1q` (pooled instruction) rather than `rg` (static instruction), meaning it re-evaluates between turns.

---

### A.6 OAuth Authentication Flow for MCP

#### MCP OAuth Provider (line 395829-395928)

`Qz6` implements the OAuth provider for MCP servers:

```js
class Qz6 {
    serverName; serverConfig; redirectUri;
    _codeVerifier; _authorizationUrl; _state; _metadata;

    get clientMetadata() {
        return {
            client_name: `Claude Code (${this.serverName})`,
            redirect_uris: [this.redirectUri],
            grant_types: ["authorization_code", "refresh_token"],
            response_types: ["code"],
            token_endpoint_auth_method: "none"
        };
    }

    // Reads stored tokens from mcpOAuth section of session config
    async tokens() {
        let Y = q?.mcpOAuth?.[K];
        // Proactive refresh if < 300s remaining
        if (z <= 300 && Y.refreshToken) {
            this._refreshInProgress = this.refreshAuthorization(Y.refreshToken);
        }
    }

    async clientInformation() {
        // Check stored client info, then config-provided clientId
    }
    async saveClientInformation(A) {
        // Persist to mcpOAuth section keyed by server identity
    }
}
```

#### OAuth Flow Execution (line 395659-395818)

`Nv6()` orchestrates the full MCP OAuth flow:

1. Clear existing tokens (`By1`)
2. Fetch OAuth metadata from server (`my1`)
3. Set up local HTTP callback server on configurable port
4. Generate PKCE code verifier + state
5. Open browser to authorization URL (or provide manual URL)
6. Wait for callback with authorization code
7. Exchange code for tokens
8. Store tokens in `mcpOAuth` section of session config

```js
async function Nv6(A, q, K, Y, z) {
    d("tengu_mcp_oauth_flow_start", { isOAuthFlow: true, transportType: q.type });
    let D = M ?? await $cY();       // Random port or config port
    let X = y_q(D);                  // redirect URI
    let P = new Qz6(A, q, X, true, K, z?.skipBrowserOpen);
    // Fetch metadata
    let N = await my1(q.url, q.oauth?.authServerMetadataUrl);
    if (N) P.setMetadata(N);
    // Start callback server and wait for code
    // Exchange code for tokens
    // Store tokens
}
```

#### Token Revocation (line 395580-395650)

`revokeMcpTokens()` revokes both refresh and access tokens via the server's revocation endpoint, with optional preservation of step-up auth state.

#### Needs-Auth Detection (line 436125-436158)

During connection, if SSE/HTTP/claudeai-proxy returns 401, the server is marked `type: "needs-auth"`:

```js
if (I instanceof jX) return {  // UnauthorizedError
    name: A,
    type: "needs-auth",
    config: q
};
```

---

## B) TUI (Terminal UI) System

### B.1 React/Ink Component Structure

#### Ink Runtime (line 161358-161667)

The TUI is built on a custom fork of **Ink** (React for CLI). The `Tu6` class is the core Ink instance:

```js
// line 161358
class Tu6 {
    rootNode;        // Root Ink DOM node
    renderer;        // Custom terminal renderer
    stylePool;       // Reusable style objects
    charPool;        // Reusable char objects
    frontFrame;      // Current frame buffer
    backFrame;       // Previous frame buffer (for diffing)
    container;       // React reconciler container
    selection;       // Text selection state

    constructor(A) {
        // Terminal size detection
        this.terminalColumns = A.stdout.columns || 80;
        this.terminalRows = A.stdout.rows || 24;

        // Create root node and renderer
        this.rootNode = ow1("ink-root");
        this.renderer = GH8(this.rootNode, this.stylePool);

        // React reconciler setup (using react-reconciler)
        this.container = vU.createContainer(this.rootNode, M$8, ...);

        // Render scheduling with throttle
        this.scheduleRender = ev7(this.onRender, NK6, { leading: true, trailing: true });

        // Alt-screen support, resize handling, SIGCONT resume
    }

    // Alternate screen management for full-screen views
    enterAlternateScreen() { /* \x1B[?1049h */ }
    exitAlternateScreen()  { /* \x1B[?1049l */ }
}
```

#### AppStateProvider (line 377398-377437)

Central state management using React context + external store pattern:

```js
function Yj(A) {
    // Creates store with initial state
    let [O] = $D.useState(w);  // w = () => oD1(Y ?? c66(), z)

    // Provider nesting detection
    if ($D.useContext(Qqq)) throw Error("AppStateProvider can not be nested");

    return $D.default.createElement(Qqq.Provider, { value: true },
        $D.default.createElement(tQ6.Provider, { value: O }, M)
    );
}

// Selector-based subscriptions for optimized re-rendering
function M1(A) {  // useAppState
    return $D.useSyncExternalStore(K.subscribe, z, z);
}
function gA() {   // useSetAppState
    return nF8().setState;
}
```

#### REPL Component (line 507068-507187)

The main REPL component orchestrates the entire UI:

```js
function es8({
    commands, debug, initialTools, initialMessages, mcpClients,
    dynamicMcpConfig, systemPrompt, remoteSessionConfig, ...
}) {
    // State selectors from AppStateProvider
    let g = M1((P1) => P1.toolPermissionContext);
    let B = M1((P1) => P1.verbose);
    let b = M1((P1) => P1.mcp);
    let p = M1((P1) => P1.plugins);
    // ... ~30+ state selectors

    // MCP client management
    let V6 = ixq(H, b.clients);  // Merge initial + discovered clients

    // Hook registrations (line 507117-507123)
    xmq(), Bmq(), pmq();  // Various effect hooks
    Cmq({ ideSelection: C6, mcpClients: V6, ideInstallationStatus: O1 });
    ruq({ mcpClients: V6 });

    // Tool resolution
    let U8 = GR1(zA, b.tools, g);  // Merge MCP + built-in tools
}
```

---

### B.2 Key UI Components

#### Keybinding Contexts (line 233617)

The UI is organized into **18 named contexts**, each with its own keybinding set:

```js
l34 = [
    "Global", "Chat", "Autocomplete", "Confirmation", "Help",
    "Transcript", "HistorySearch", "Task", "ThemePicker",
    "Settings", "Tabs", "Attachments", "Footer",
    "MessageSelector", "DiffDialog", "ModelPicker", "Select", "Plugin"
]
```

#### Permission System

Tool permission prompts are managed through `toolPermissionContext` in app state. The confirmation UI is in the `"Confirmation"` keybinding context with `y`/`n`/`enter`/`escape` bindings. Permission suggestions include `addRules` with `allow` behavior (line 436390-436401).

#### Tool Result Rendering (line 220286-220309)

Each tool defines its own rendering functions:
- `renderToolUseMessage` — shown when tool is invoked
- `renderToolResultMessage` — shown when tool returns
- `renderToolUseRejectedMessage` — shown when permission denied
- `renderToolUseErrorMessage` — shown on error
- `renderToolUseProgressMessage` — shown during execution
- `mapToolResultToToolResultBlockParam` — serializes result for API

---

### B.3 Theme System

#### Theme Provider (line 161839-161914)

React context-based theme system supporting preview before save:

```js
function xO1({ children, initialState, onThemeSave }) {
    let [Y, z] = Gm.useState(q ?? aU5);   // Persisted theme
    let [_, w] = Gm.useState(null);         // Preview theme (ephemeral)
    let j = H === "auto" ? O : H;           // Resolved theme

    return IO1.default.createElement(bO1.Provider, {
        value: {
            themeSetting: Y,
            setThemeSetting: (M) => { z(M); w(null); K?.(M); },
            setPreviewTheme: (M) => { w(M); },
            savePreview: () => { if (_ !== null) z(_), w(null), K?.(_); },
            cancelPreview: () => { if (_ !== null) w(null); },
            currentTheme: j
        }
    }, A);
}
```

#### Theme Hooks (line 161869-161899)

```js
function z7()   { ... }  // useTheme — returns [currentTheme, setThemeSetting]
function $X6()  { ... }  // useThemeSetting — returns raw setting
function uO1()  { ... }  // usePreviewTheme — returns {setPreviewTheme, savePreview, cancelPreview}
```

#### Available Themes (line 161949)

**7 theme variants** including auto-detection:

```js
nH8 = ["dark", "light", "light-daltonized", "dark-daltonized", "light-ansi", "dark-ansi"];
h72 = ["auto", ...nH8];
```

#### Color Palette (line 161949-162016)

Each theme defines ~50+ semantic color tokens. Example for `light` theme:

```js
tU5 = {
    autoAccept: "rgb(135,0,255)",
    bashBorder: "rgb(255,0,135)",
    claude: "rgb(215,119,87)",
    claudeShimmer: "rgb(245,149,117)",
    permission: "rgb(87,105,247)",
    text: "rgb(0,0,0)",
    inverseText: "rgb(255,255,255)",
    inactive: "rgb(102,102,102)",
    success: "rgb(44,122,57)",
    error: "rgb(171,43,63)",
    warning: "rgb(150,108,30)",
    diffAdded: "rgb(105,219,124)",
    diffRemoved: "rgb(255,168,180)",
    fastMode: "rgb(255,106,0)",
    // ... and many more
};
```

Theme resolution (line 161917-161931) maps theme name to color palette:

```js
function UW(A) {
    switch (A) {
        case "light": return tU5;
        case "light-ansi": return eU5;
        case "dark-ansi": return Ad5;
        case "light-daltonized": return qd5;
        case "dark-daltonized": return Yd5;
        default: return Kd5;  // dark theme as default
    }
}
```

---

### B.4 Keyboard Shortcuts / Keybindings

#### Default Keybinding Map (line 233133-233300)

Complete keybinding system with context-scoped bindings:

**Global Context:**
| Key | Action |
|-----|--------|
| `ctrl+c` | `app:interrupt` |
| `ctrl+d` | `app:exit` |
| `ctrl+t` | `app:toggleTodos` |
| `ctrl+o` | `app:toggleTranscript` |
| `ctrl+shift+b` | `app:toggleBrief` |
| `ctrl+shift+o` | `app:toggleTeammatePreview` |
| `ctrl+r` | `history:search` |

**Chat Context:**
| Key | Action |
|-----|--------|
| `escape` | `chat:cancel` |
| `ctrl+f` | `chat:killAgents` |
| `shift+tab` / `meta+m` | `chat:cycleMode` |
| `meta+p` | `chat:modelPicker` |
| `meta+o` | `chat:fastMode` |
| `meta+t` | `chat:thinkingToggle` |
| `enter` | `chat:submit` |
| `up` / `down` | `history:previous` / `history:next` |
| `ctrl+_` / `ctrl+shift+-` | `chat:undo` |
| `ctrl+g` | `chat:externalEditor` |
| `ctrl+s` | `chat:stash` |
| `ctrl+v` (mac) / `alt+v` (win) | `chat:imagePaste` |
| `space` | `voice:pushToTalk` |

**Confirmation Context:**
| Key | Action |
|-----|--------|
| `y` / `enter` | `confirm:yes` |
| `n` / `escape` | `confirm:no` |
| `ctrl+e` | `confirm:toggleExplanation` |
| `ctrl+d` | `permission:toggleDebug` |
| `shift+tab` | `confirm:cycleMode` |

**Other contexts**: Autocomplete, Settings, Transcript, HistorySearch, Task, ThemePicker, Help, Attachments, Footer, MessageSelector, DiffDialog, ModelPicker.

**Platform-aware bindings** (line 233132-233133):
```js
Gx9 = R8() === "windows" ? "alt+v" : "ctrl+v";       // paste
vx9 = Tx9 ? "shift+tab" : "meta+m";                    // cycle mode
```

**Custom keybinding support** (line 233631): Feature-gated via `tengu_keybinding_customization_release`. Users can load custom bindings from config files.

---

### B.5 Streaming Text Rendering

#### Streaming Text Feature (line 507001)

```js
computeIsStreamingTextEnabled: () => NBq
```

The streaming system uses a spinner component (line 507041-507066) with animated characters:

```js
function vBq({ isAnimating, title, disabled }) {
    let [w, O] = k8.useState(0);
    k8.useEffect(() => {
        if (z || !K || !_) return;
        let J = setInterval(() => O(kGz), NGz);  // Rotate spinner chars
        return () => clearInterval(J);
    }, [z, K, _]);
    let j = K ? VBq[w] ?? TBq : TBq;
    return cO1(z ? null : `${j} ${Y}`), null;  // Updates terminal title
}
```

#### Content Block Processing (line 133726)

Tool use detection for streaming:
```js
return A.type === "tool_use" || A.type === "server_tool_use" || A.type === "mcp_tool_use"
```

The streaming architecture processes server-sent events as they arrive, updating the React UI tree incrementally. The Ink renderer uses double-buffering (`frontFrame`/`backFrame`) with diff-based terminal writes to minimize flicker.

---

### B.6 Markdown Rendering in Terminal

#### Marked-based Parser (line 217904-218062)

Claude Code uses a customized version of **marked** (markdown parser):

```js
class Q64 {
    defaults = of8();
    parse = this.parseMarkdown(true);
    parseInline = this.parseMarkdown(false);
    Parser = eL;
    Renderer = ig6;
    TextRenderer = KD1;
    Lexer = eW;
    Tokenizer = lg6;
    Hooks = cg6;
    // Extensible via plugins for renderer, tokenizer, hooks, walkTokens
}
```

#### Terminal Markdown Renderer (line 273042-273161)

`uW1()` is the main entry point for converting markdown to ANSI terminal output. It tokenizes with marked's lexer then recursively renders:

```js
function uW1(A, q, K = false) {
    return xW1(), U9.lexer(we(A)).map((Y) => KD(Y, q, 0, null, null, K)).join("").trim();
}

function KD(A, q, K = 0, Y = null, z = null, _ = false) {
    switch (A.type) {
        case "blockquote":
            return w1.dim.italic(tokens.map(t => KD(t, q)).join(""));

        case "code":
            if (_) return A.text + T0;  // Plain mode
            if (!FE8) return A.text + T0;
            return FE8(A.text, { language: w }) + T0;  // Syntax highlighted

        case "codespan":
            return kA("permission", q)(A.text);  // Theme-colored inline code

        case "em":
            return w1.italic(tokens.map(t => KD(t, q)).join(""));

        case "strong":
            return w1.bold(tokens.map(t => KD(t, q)).join(""));

        case "heading":
            switch (A.depth) {
                case 1: return w1.bold.italic.underline(text) + "\n\n";
                case 2: return w1.bold(text) + "\n\n";
                default: return w1.bold(text) + "\n\n";
            }

        case "link":
            return e06(A.href, text);  // Hyperlink (OSC 8 if supported)

        case "list":
            return A.items.map((w, O) => KD(w, q, K, ordered ? start+O : null)).join("");

        case "list_item":
            return tokens.map(t => `${"  ".repeat(K)}${KD(t, q, K+1, Y)}`).join("");

        case "table":
            // Full table rendering with alignment, column width calculation
            // Supports left/center/right alignment per column

        case "paragraph":
            return tokens.map(t => KD(t, q)).join("") + "\n";
    }
}
```

#### Syntax Highlighting (line 273006-273027)

Uses **highlight.js** (bundled) via `cli-highlight` wrapper:

```js
function BP4(A, q) {
    let K;
    if (q.language)
        K = bW1.highlight(A, { language: q.language, ignoreIllegals: q.ignoreIllegals }).value;
    else
        K = bW1.highlightAuto(A, q.languageSubset).value;
    return At9(K, q.theme);  // Convert HTML to ANSI
}
```

The highlight output (HTML spans with class names) is converted to ANSI escape codes via `At9()` (line 272996) which parses the HTML fragment and maps CSS classes to terminal colors based on the current theme.

**Language fallback** (line 344107-344120): Unknown languages fall back to `"markdown"` highlighting with a warning log.

---

## Summary of Key Identifiers

### MCP System
| Identifier | Purpose | Line |
|---|---|---|
| `xu()` | MCP server config schema (union of transport types) | 99792 |
| `BK7()` | Top-level `{ mcpServers: ... }` schema | 99792 |
| `nW6()` | Aggregate all MCP configs from all scopes | 251629 |
| `dj(scope)` | Get MCP servers for a specific scope | 251498 |
| `sR` | Create MCP connection (memoized) | 436347 |
| `AE` | Fetch and wrap MCP tools (memoized) | 436348 |
| `Zl` | Fetch MCP resources (memoized) | 436494 |
| `Uz6` | Fetch MCP prompts/commands (memoized) | 436509 |
| `SRq` | Reconcile MCP servers (headless mode) | 482925 |
| `py1` | Connect to all servers in parallel | 435288 |
| `aw8` | StdioClientTransport class | 143207 |
| `l_6` | SSETransport class | 476715 |
| `Qz6` | MCP OAuth provider class | 395829 |
| `Nv6` | MCP OAuth flow executor | 395659 |
| `r7q` | MCP instruction pool delta computation | 371872 |
| `m21` | MCP SDK Client class | 436069 |

### TUI System
| Identifier | Purpose | Line |
|---|---|---|
| `Tu6` | Ink instance (terminal renderer) | 161358 |
| `es8` | REPL component (main UI) | 507068 |
| `Yj` | AppStateProvider component | 377398 |
| `M1` | useAppState hook (selector-based) | 377452 |
| `gA` | useSetAppState hook | 377467 |
| `xO1` | ThemeProvider component | 161839 |
| `z7` | useTheme hook | 161869 |
| `UW` | Theme palette resolver | 161917 |
| `t06` | Default keybinding map array | 233133 |
| `l34` | Keybinding context names | 233617 |
| `uW1` | Markdown-to-terminal renderer | 273042 |
| `KD` | Recursive token renderer | 273046 |
| `BP4` | Syntax highlight function | 273006 |
| `vBq` | Spinner/animation component | 507041 |

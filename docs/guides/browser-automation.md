# Host Integration: Browser Automation

> **Status**: Host-integration guide. No kernel ABI is defined here —
> browser automation is a host concern, not a Liteclaw trait. The host
> wraps whichever browser-automation framework it chooses
> (`playwright-rs`, `fantoccini`, `headless_chrome`, `chromiumoxide`,
> or a remote browser service like Browserbase or Browser Use) as a
> `Tool` trait impl and registers the tool with the runtime. The
> kernel dispatches the tool call; the host does the browser work.
>
> **Source of truth**: `docs/decisions/ADR-08-MediaOutOfScope.md`
> (browser automation is a host concern) and
> `docs/specs/core/tools.md` (the `Tool` trait surface).

---

## 1. Purpose

This guide shows a host how to integrate browser automation with
Liteclaw. The host picks the browser framework, owns the browser
instance, owns the page state, owns screenshots, owns cookies and
storage, and owns browser profiles. Liteclaw owns the agent loop,
the `Tool` trait surface, the concurrent dispatch pipeline
(`docs/specs/core/tools.md:135-146`), the security policy gate
(`docs/specs/core/tools.md:108-114`), and the iteration cap
(`docs/architecture.md:441`).

The host registers a `BrowserTool` — a `Tool` impl — that exposes
operations (`navigate`, `click`, `type_text`, `screenshot`,
`extract_text`, `evaluate_js`, `wait_for_selector`) behind a
single function call. The agent invokes the tool by emitting a
`ToolCall { name: "browser", arguments: { "operation": ... } }`
during a turn; the runtime dispatches it through
`futures::future::join_all` (`docs/architecture.md:457-475`); the
host does the actual browser driving. Hermes follows the same
pattern: eleven separate tools
(`hermes-agent/website/docs/user-guide/features/browser.md:427-592`)
and five backends — Browserbase, Browser Use, Firecrawl, Camofox,
local Chrome/Brave/Chromium/Edge via CDP
(`hermes-agent/website/docs/user-guide/features/browser.md:10-17`).
Hermes also runs a persistent CDP supervisor for native dialogs
and OOPIF interaction
(`hermes-agent/website/docs/developer-guide/browser-supervisor.md:9-22`).
The Liteclaw host can follow the same shape or fold everything
into one `BrowserTool` with a dispatch field, as in §6.

---

## 2. When to Use This Pattern

| Use when | Do NOT use when |
|----------|-----------------|
| The host has a desktop or server-side browser available (Chromium, Chrome, Edge, Brave) | The host is a CLI tool with no browser binary available |
| The host wants the agent to interact with web pages — form filling, scraping, web-app testing, captcha solving | The host wants simple HTTP requests without JavaScript rendering — use the `HttpRequestTool` default impl (`docs/architecture.md:603-609`) |
| The host can run a browser locally (headless or headed) or via a remote browser service (Browserbase, Browser Use) | The host is a mobile app — mobile webviews are a separate integration (WKWebView on iOS, Android `WebView`) |
| The host wants to gate sensitive browser actions (payments, account deletion) through `SecurityPolicy::require_approval` (`docs/architecture.md:693-711`) | The host wants the browser tool to bypass Liteclaw's security and audit hooks |
| The host can carry a 300+ MB browser binary or a network hop to a cloud browser | The host wants pixel-perfect visual interaction — text-based accessibility trees (`hermes-agent/website/docs/user-guide/features/browser.md:21-23`) are the canonical LLM surface |

Per `docs/decisions/ADR-08-MediaOutOfScope.md:46-65`, browser
automation is a **host concern**. The kernel defines no
`BrowserEngine`, no `MediaProvider`, no browser-related surface in
`liteclaw-api`. Hosts provide whichever subset they want by
implementing `Tool` and registering the tool with the kernel.

---

## 3. Architecture

| Concern | Owner | Why |
|---------|-------|-----|
| Browser instance (`Browser` handle, lifetime, shutdown) | **Host** | Process-local resource; the kernel owns no process resources |
| Browser framework (`playwright-rs`, `fantoccini`, `chromiumoxide`, `headless_chrome`) | **Host** | Framework choice is a deployment concern; Liteclaw does not pin a framework |
| Page state (DOM, navigation history, current URL) | **Host** | Page state is bound to the browser instance, not to the agent loop |
| Screenshots (PNG bytes, on-disk cache, expiry) | **Host** | Hermes stores screenshots in `~/.hermes/browser_screenshots/` (`hermes-agent/tools/browser_tool.py:3103-3104`); host picks its own path |
| Cookies, localStorage, indexedDB | **Host** | `BrowserContext`-scoped state; the host decides per-session isolation |
| Browser profiles (Chrome user-data-dir, Firefox profile dir) | **Host** | Profile lifecycle is the host's; see Hermes' `managed_persistence: true` at `hermes-agent/website/docs/user-guide/features/browser.md:213-221` |
| CDP / WebDriver connections, dialog supervision, OOPIF routing | **Host** | Mirrors Hermes' `CDPSupervisor` at `hermes-agent/website/docs/developer-guide/browser-supervisor.md:50-92` |
| Agent loop (turn assembly, tool call dispatch, history append) | **Liteclaw** | `docs/architecture.md:362-407` |
| `Provider` selection (which LLM the agent uses) | **Liteclaw** | `docs/architecture.md:121-158` |
| `Tool` dispatch (concurrent, hook-gated, security-checked) | **Liteclaw** | `docs/architecture.md:457-475` |
| Iteration cap (default 10) | **Liteclaw** | `docs/architecture.md:441-455` |
| Security policy (deny / allow / require_approval) | **Liteclaw** | `docs/architecture.md:693-711`; host configures the policy at build time |
| Multimodal vision analysis on screenshots | **Liteclaw** + Host | Host captures the screenshot; `ProviderCapabilities.vision` (`docs/architecture.md:171`) gates whether the model can see the image |

The `BrowserTool` is a regular `Tool` impl. The runtime doesn't
know it's a browser tool — it just sees a registered
`Box<dyn Tool>` whose `name()` returns `"browser"` and whose
`parameters_schema()` describes the input shape
(`docs/specs/core/tools.md:49-65`).

---

## 4. Browser Automation Frameworks

| Framework | Protocol | Notable features |
|-----------|----------|------------------|
| **`playwright-rs`** | CDP / WebDriver | Async, supports Chromium / Firefox / WebKit. Mature API, auto-wait. **Recommended for most hosts.** |
| **`fantoccini`** | WebDriver | Async, requires a WebDriver server. Cross-browser. |
| **`headless_chrome`** | CDP | Sync API. Chromium only. |
| **`chromiumoxide`** | CDP | Async, idiomatic Rust, full Chrome DevTools Protocol coverage. |
| **Remote: Browserbase** | Cloud CDP | Managed cloud browsers, residential proxies, CAPTCHA solving (`hermes-agent/website/docs/user-guide/features/browser.md:28-32`) |
| **Remote: Browser Use** | Cloud REST | Cloud browser optimized for AI agents |
| **Remote: Firecrawl** | Cloud REST | Cloud browser with built-in scraping |
| **Local: Camofox** | Local REST | Firefox-based fingerprint spoofing, no cloud dependency |
| **Local: Chrome/Brave/Chromium/Edge via CDP** | CDP | Attach to a user-launched browser via `--remote-debugging-port=9222` (`hermes-agent/website/docs/user-guide/features/browser.md:307-362`) |

Hermes supports 5 backends through the same shape
(`hermes-agent/website/docs/user-guide/features/browser.md:10-17`).
The Liteclaw host should pick one or two — `playwright-rs` for
local async use, plus an HTTP-based remote-service client for cloud
fallback — and bake the choice into the `BrowserTool` constructor.
The kernel has no opinion on the framework.

---

## 5. Step-by-Step Integration

1. **Add the browser framework dependency.** Use `playwright-rs`
   for the local async case, or whichever framework the host picks:
   ```toml
   [dependencies]
   playwright-rs = "0.1"
   tokio = { version = "1", features = ["full"] }
   serde_json = "1"
   ```

2. **Build the Liteclaw Runtime once per process**
   (`docs/architecture.md:283-301`):
   ```rust
   let runtime = Runtime::builder()
       .provider(my_openai_provider)
       .system_prompt("You are a helpful assistant with browser access.")
       .max_iterations(15).build()?;
   ```

3. **Launch a browser and open a page** (one page per logical
   task — share across calls or open fresh):
   ```rust
   let browser = Browser::launch(BrowserType::Chromium, playwright_rs::LaunchOptions {
       headless: true, ..Default::default()
   }).await?;
   let page = browser.new_page().await?;
   ```

4. **Implement the `BrowserTool`** with the four methods from
   `docs/specs/core/tools.md:49-65`: `name()` → `"browser"`;
   `description()` describing the supported operations;
   `parameters_schema()` exposing `operation` (enum), `args`
   (object), and optional `session_id`; and `execute(args)` that
   dispatches on `operation` to the framework call and returns
   a `ToolResult`.

5. **Register the tool** via the runtime builder
   (`docs/architecture.md:289-301`). The runtime stores the tool
   in `HashMap<String, Box<dyn Tool>>` keyed by `name()`
   (`docs/specs/core/tools.md:97-98`):
   ```rust
   let runtime = Runtime::builder()
       .tool(Box::new(BrowserTool::new(browser.clone(), "./screenshots")))
       .build()?;
   ```

6. **Track multiple browser sessions (optional).** A
   `HashMap<String, Page>` indexed by `session_id` lets the
   agent drive several pages in parallel. Hermes isolates
   sessions per task ID and auto-cleans after inactivity
   (`hermes-agent/website/docs/user-guide/features/browser.md:646-654`).
   The host's `BrowserTool` looks up the session, dispatches
   the operation, returns the result.

7. **Handle the agent's tool calls.** Parse `args["operation"]`
   and `args["args"]`, call the browser framework, format the
   result as a `ToolResult`. The runtime converts any
   `Result::Err` into `ToolResult { success: false, error:
   Some(...) }` and feeds it back to the model so it can
   self-correct (`docs/specs/core/tools.md:208-213`).

8. **Cleanup.** On `Runtime` drop, the host's `Drop` impl closes
   all open pages, terminates the browser, flushes cached
   screenshots. Mirrors Hermes' emergency cleanup at
   `hermes-agent/website/docs/user-guide/features/browser.md:652-654`.

9. **Optional: support a "browser supervisor" pattern.** Hermes
   runs a persistent CDP supervisor per task
   (`hermes-agent/website/docs/developer-guide/browser-supervisor.md:50-92`)
   that intercepts native JS dialogs, surfaces pending dialogs
   in the snapshot, and routes them to the agent for explicit
   accept/dismiss
   (`hermes-agent/website/docs/developer-guide/browser-supervisor.md:80-93`).
   Replicate by running a background tokio task that
   subscribes to the browser's CDP events, storing pending
   dialogs in `Mutex<Vec<Dialog>>`, and appending them to the
   `screenshot` / `extract_text` output. Dialog policy
   (`must_respond` / `auto_dismiss` / `auto_accept`) is a host
   config, mirroring
   `hermes-agent/website/docs/developer-guide/browser-supervisor.md:82-93`.

---

## 6. Full Working Example

A complete Rust example wrapping `playwright-rs` as a Liteclaw
`Tool`. Drop into a host crate that depends on `liteclaw`,
`liteclaw-api`, `playwright-rs`, `tokio`, and `serde_json`.
Copy-pasteable modulo the provider setup. The `playwright_rs::*`
calls sketch the standard Playwright Rust surface; for a
different framework, swap the method bodies — the `Tool` shape
stays the same. Mirrors Hermes' per-operation surface at
`hermes-agent/website/docs/user-guide/features/browser.md:427-562`,
folded into one dispatch table.

```rust
use anyhow::{anyhow, Context, Result};
use liteclaw_api::{Tool, ToolResult};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::Mutex;

pub struct BrowserTool {
    browser: Arc<playwright_rs::Browser>,
    pages: Arc<Mutex<HashMap<String, playwright_rs::Page>>>,
    screenshot_dir: String,
}

impl BrowserTool {
    pub fn new(browser: Arc<playwright_rs::Browser>, dir: impl Into<String>) -> Self {
        Self { browser, pages: Arc::new(Mutex::new(HashMap::new())),
               screenshot_dir: dir.into() }
    }

    async fn page_for(&self, id: &str) -> Result<playwright_rs::Page> {
        let mut g = self.pages.lock().await;
        if let Some(p) = g.get(id) { return Ok(p.clone()); }
        let page = self.browser.new_page().await.context("new_page")?;
        g.insert(id.to_string(), page.clone());
        Ok(page)
    }
}

impl Tool for BrowserTool {
    fn name(&self) -> &str { "browser" }
    fn description(&self) -> &str {
        "Interact with a web browser. Operations: navigate, click, \
         type_text, screenshot, extract_text, evaluate_js, \
         wait_for_selector. Session identified by session_id \
         (default 'default')."
    }
    fn parameters_schema(&self) -> Value {
        json!({ "type": "object", "required": ["operation", "args"],
            "properties": {
                "operation":  { "type": "string",
                    "enum": ["navigate","click","type_text","screenshot",
                             "extract_text","evaluate_js","wait_for_selector"],
                    "description": "Which browser operation to perform." },
                "args":       { "type": "object",
                    "description": "Operation-specific arguments." },
                "session_id": { "type": "string",
                    "description": "Logical session id. Defaults to 'default'." }
            }
        })
    }
    async fn execute(&self, args: Value) -> Result<ToolResult> {
        let op  = args["operation"].as_str().ok_or_else(|| anyhow!("missing operation"))?;
        let a   = &args["args"];
        let sid = args["session_id"].as_str().unwrap_or("default");
        let page = self.page_for(sid).await?;
        let s = |k: &str| a[k].as_str().ok_or_else(|| anyhow!("{op} needs args.{k}"));
        let out: Result<String> = match op {
            "navigate" => { let u = s("url")?;
                page.goto(u).await.context("page.goto")?; Ok(format!("navigated to {u}")) }
            "click"    => { let sel = s("selector")?;
                page.click(sel).await.context("page.click")?; Ok(format!("clicked {sel}")) }
            "type_text"=> { let sel = s("selector")?; let text = s("text")?;
                page.fill(sel, text).await.context("page.fill")?; Ok(format!("typed into {sel}")) }
            "screenshot" => {
                let full = a["full_page"].as_bool().unwrap_or(false);
                let bytes = page.screenshot(playwright_rs::ScreenshotOptions {
                    full_page: full, ..Default::default()
                }).await.context("page.screenshot")?;
                let dir = std::path::Path::new(&self.screenshot_dir);
                tokio::fs::create_dir_all(dir).await.context("create screenshot dir")?;
                let path = dir.join(format!("screenshot_{}.png", std::process::id()));
                tokio::fs::write(&path, &bytes).await.context("write screenshot")?;
                Ok(format!("screenshot saved to {}", path.display())) }
            "extract_text" => { let sel = s("selector")?;
                let text = page.text_content(sel).await.context("page.text_content")?;
                Ok(text.unwrap_or_default()) }
            "evaluate_js" => { let e = s("expression")?;
                let v = page.evaluate(e).await.context("page.evaluate")?;
                Ok(format!("{v}")) }
            "wait_for_selector" => { let sel = s("selector")?;
                let t = a["timeout_ms"].as_u64().unwrap_or(30_000);
                page.wait_for_selector(sel, playwright_rs::WaitOptions {
                    timeout_ms: t, ..Default::default()
                }).await.context("page.wait_for_selector")?;
                Ok(format!("{sel} appeared within {t}ms")) }
            other => Err(anyhow!("unknown operation: {other}")),
        };
        Ok(match out {
            Ok(output) => ToolResult { success: true,  output, error: None },
            Err(e)     => ToolResult { success: false, output: String::new(), error: Some(e.to_string()) },
        })
    }
}
```

### 6.1 Registration

Register the `BrowserTool` with the standard `Runtime::builder()`
chain (`docs/architecture.md:289-301`): build a `Browser` via
`Browser::launch(BrowserType::Chromium, LaunchOptions { headless:
true, ..Default::default() }).await?`, then
`.tool(Box::new(BrowserTool::new(browser.clone(), "./browser_screenshots")))`.
A complete `main()` is in the image-generation guide's §6.1 pattern
(`docs/guides/image-generation.md:409-437`).

User prompt: `"Go to https://example.com and tell me the page title"`. The runtime builds a `Vec<ToolSpec>` (`docs/specs/core/tools.md:99-102`); the LLM sees `browser` and emits `ToolCall { name: "browser", arguments: { "operation": "navigate", "args": { "url": "https://example.com" } } }`. The runtime looks up `browser` in its `HashMap<String, Box<dyn Tool>>` (`docs/specs/core/tools.md:107-114`), calls `execute()` concurrently via `join_all` (`docs/architecture.md:457-475`), and `execute()` calls `page.goto("https://example.com")`, returning `ToolResult { success: true, output: "navigated to https://example.com" }`. The runtime appends a `ToolResultMessage` to the session history (`docs/specs/core/tools.md:150-153`); the model emits a follow-up `extract_text` on the `h1` selector, then a final text response with the page title. If the model emitted a `screenshot` call, the host wrote a PNG to disk that the channel adapter can attach (Telegram photo, Discord embed, markdown `![](path)` for CLI).

---

## 7. Edge Cases and Pitfalls

1. **JavaScript-heavy SPAs / page load timeout.** Default 30s.
   `page.goto` returns before JS-driven content is in the DOM.
   Per Hermes: "**Text-based interaction — relies on
   accessibility tree, not pixel coordinates**"
   (`hermes-agent/website/docs/user-guide/features/browser.md:657`).
   Rely on `wait_for_selector` then `extract_text` / `click` /
   `type_text`; vision (`browser_vision` in Hermes) is the
   escape hatch
   (`hermes-agent/website/docs/user-guide/features/browser.md:491-500`).
2. **Cookie / session management.** Use a `BrowserContext` per
   logical session for cookie / localStorage / indexedDB
   isolation. The `BrowserTool` example uses one `Page` per
   session; a host that needs persistence should use
   `browser.new_context()`. See Hermes' `managed_persistence:
   true` at
   `hermes-agent/website/docs/user-guide/features/browser.md:213-221`.
3. **CAPTCHAs and anti-bot detection.** Local browsers hit by
   reCAPTCHA / Cloudflare / DataDome need (a) a stealth plugin
   (`playwright-rs-stealth` or similar), (b) a remote service
   with built-in anti-detect (Browserbase, Camofox), or (c) an
   out-of-band handoff to a human. Host responsibility; the
   kernel has no opinion
   (`hermes-agent/website/docs/user-guide/features/browser.md:642-645`).
4. **Screenshots.** Return the path (or URL) in
   `ToolResult.output`; the model never sees the raw bytes.
   For vision-capable providers
   (`ProviderCapabilities.vision`,
   `docs/architecture.md:171`) the host can attach the PNG to
   the next `ChatMessage` as a multimodal content block. See
   Hermes' `browser_vision` flow at
   `hermes-agent/tools/browser_tool.py:3073-3104`.
5. **Multi-tab, crashes, leaks.** Track one `Page` per tab in
   `HashMap<String, Page>` (`browser.new_page()` creates a
   tab). The browser process can die (OOM, segfault, machine
   sleep); `page_for()` detects a dead `Page` and respawns it
   lazily. Pages accumulate if the agent calls `navigate`
   without closing the previous page — close them aggressively
   on session end and on Hermes' 2-minute inactivity timeout
   (`hermes-agent/website/docs/user-guide/features/browser.md:403,650`).
   On `Runtime` drop, `BrowserTool::Drop` walks the `pages`
   map, closes each page, terminates the browser.

---

## 8. Liteclaw Adaptation

The host keeps the integration portable across kernel versions:

- **Host owns the browser framework.** A new `playwright-rs`
  minor version? Update the dep, fix the API, ship. No Liteclaw
  change. Swap `playwright-rs` for `chromiumoxide` by changing
  `BrowserTool::execute()` and the constructor — no Liteclaw
  change.
- **Host owns the browser instance.** The `Browser` handle
  lives in the host's `BrowserTool` struct. Liteclaw's
  `Runtime` holds no browser state. Per
  `docs/architecture.md:316-328`, the runtime struct is
  intentionally minimal: `provider`, `tools`, `memory`,
  `channel`, `security`, `system_prompt`, `max_iterations`,
  `cancel_token`. No browser slot.
- **Host owns page state, cookies, storage, profiles.** A
  Chrome user-data-dir, a Firefox profile dir, a Browserbase
  `userId` — the `BrowserTool` constructor takes the profile
  id (or path); the runtime sees only `Box<dyn Tool>`. See
  Hermes' Camofox persistence flow at
  `hermes-agent/website/docs/user-guide/features/browser.md:211-256`.
- **Host owns screenshots.** Hermes caches them under
  `~/.hermes/browser_screenshots/`
  (`hermes-agent/tools/browser_tool.py:3103-3104`); the host
  picks its own path. The kernel does not know screenshots
  exist.
- **Host owns the supervisor.** A host that wants CDP-native
  dialog detection / OOPIF routing / frame-tree population
  replicates Hermes' `CDPSupervisor` at
  `hermes-agent/website/docs/developer-guide/browser-supervisor.md:50-92`.
  The supervisor is a tokio task inside the host's
  `BrowserTool` struct. The runtime never sees it.
- **Host can swap backends.** Switch local → remote
  (Browserbase, Browser Use) by changing the `BrowserTool`
  constructor and the `execute()` body. Hermes supports 5
  backends through the same shape
  (`hermes-agent/website/docs/user-guide/features/browser.md:10-17`).
- **Host can add custom operations.** Login, payment, multi-
  factor auth — extend the `parameters_schema` `enum` and
  add a match arm in `execute()`. No Liteclaw change.

The `BrowserTool` is a regular `Tool` impl
(`docs/specs/core/tools.md:49-65`); the host registers it, the
agent invokes it, the host does the browser work. The kernel
changes only when the **Tool dispatch** needs a new capability:
a metadata field on `ToolResult` (`docs/specs/core/tools.md:443-449`),
a `Tool::setup()` hook for lazy credential loading, a
`ContentBlock` variant for in-turn image attachment, etc.
Those are ADR-grade changes, not host recipes.

---

## 9. Cross-References

- **Spec**: `docs/specs/core/tools.md` — the `Tool` trait
  surface, registration pattern, per-turn toolset filter,
  concurrent dispatch, and `SecurityPolicy` integration.
- **Spec**: `docs/architecture.md` §1 (Design Philosophy —
  library, not platform), §3 (Kernel ABI), §4.2 (Agent Loop),
  §4.4 (Security Policy).
- **Spec**: `docs/specs/core/security.md` (when it lands) —
  the `SecurityPolicy` allow/deny/require_approval surface.
  Useful for gating payment / login operations behind an
  approval prompt.
- **ADR**: `docs/decisions/ADR-08-MediaOutOfScope.md` — the
  decision that browser automation is a host concern, not a
  kernel trait.
- **Code standards**: `docs/code-standards.md` §1 (Type
  Safety — no `unwrap` in production), §2 (Error Handling —
  `anyhow`), §5 (Documentation).
- **Source**: `hermes-agent/website/docs/user-guide/features/browser.md` —
  the Hermes user-facing browser feature (5 backends, 11
  tools, session recording, hybrid cloud/local routing,
  Camofox persistence).
- **Source**: `hermes-agent/website/docs/developer-guide/browser-supervisor.md` —
  the Hermes CDP supervisor design (native dialog detection,
  cross-origin iframe interaction, dialog policy).
- **Source**: `hermes-agent/tools/browser_tool.py:3073-3104` —
  Hermes' `browser_vision` screenshot analysis flow.
- **Source**: `hermes-agent/agent/auxiliary_client.py:1-41` —
  the shared auxiliary client router for vision,
  browser-vision, and other side tasks. The Liteclaw host
  doesn't need this file; it's a reference for how Hermes
  wires provider fallback into a single call.
- **ZeroClaw**: `zeroclaw/crates/zeroclaw-api/src/tool.rs:44-89` —
  the `Tool` trait shape that `docs/architecture.md:222-242`
  adapts from.

---

## 10. Open Questions

1. **Auto-attach screenshots to the agent's context?**
   Recommended: **yes, but only on demand**. Today the host
   returns the path in `ToolResult.output`; the model never
   sees the PNG bytes. For vision-capable providers
   (`ProviderCapabilities.vision`, `docs/architecture.md:171`)
   a future `ContentBlock::ImageBase64` variant would let the
   model see the screenshot in the same turn. Workaround
   today: a follow-up `provider.chat_with_image(path)` call.
2. **Human-in-the-loop approval gate for sensitive operations?**
   Recommended: **yes, via `SecurityPolicy::require_approval`**
   (`docs/architecture.md:693-711`). Configure the runtime
   with `.require_approval("browser")`. When the agent emits
   a `browser` tool call, the runtime consults the channel's
   `request_approval()` method (`docs/architecture.md:199-201`)
   and the human operator approves or denies. Mirrors Hermes'
   `browser_supervisor` at
   `hermes-agent/website/docs/developer-guide/browser-supervisor.md:80-93`.
3. **Browser session recording (WebM video)?** Recommended:
   **optional, host's choice**. Hermes supports it via
   `browser.record_sessions: true`
   (`hermes-agent/website/docs/user-guide/features/browser.md:621-630`)
   saving to `~/.hermes/browser_recordings/`. Recording cost
   is real; value is only for post-hoc debugging. Default
   off; opt in per host.
4. **Single browser instance per Runtime, or one per session?**
   Recommended: **one browser process per Runtime, one
   `BrowserContext` per session**. A single browser process
   is cheaper (one Chromium in memory) and matches Hermes'
   default
   (`hermes-agent/website/docs/user-guide/features/browser.md:646-654`).
   Per-session `Browser` is fine for stronger isolation but
   consumes ~300 MB per active session.
5. **Headless mode toggle at runtime?** Recommended: **yes,
   via `BrowserTool::headless: bool`**. Default `true` (no
   display required; works on servers and CI). For local
   debugging set `headless: false`. The toggle is a
   constructor arg, not a per-call arg, because changing it
   requires a browser restart.
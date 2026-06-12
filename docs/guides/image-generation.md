# Host Integration: Image Generation

> **Status**: Host-integration guide. No kernel ABI is defined here —
> image generation is a host concern, not a Liteclaw trait. The host
> wraps whichever image generation API it chooses (FAL.ai, OpenAI
> DALL-E, Stability AI, etc.) as a `Tool` trait impl and registers
> the tool with the runtime. The kernel dispatches the tool call; the
> host does the image work.
>
> **Source of truth**: `docs/decisions/ADR-08-MediaOutOfScope.md`,
> `docs/specs/core/tools.md` (the `Tool` trait surface).

---

## 1. Purpose

This guide shows a host how to integrate image generation with
Liteclaw. The host picks the image generation API ([FAL.ai](https://fal.ai/),
OpenAI DALL-E, Stability AI, Midjourney, local Stable Diffusion,
etc.), owns the API key, owns model selection, and writes the
request/response code. Liteclaw owns the agent loop, the `Tool`
trait surface, the concurrent dispatch pipeline
(`docs/specs/core/tools.md:135-146`), the security policy gate
(`docs/specs/core/tools.md:108-114`), and the iteration cap
(`docs/architecture.md:441`).

The host registers an `ImageGenTool` — a `Tool` impl — that exposes
text-to-image as a single function call. The agent invokes it by
emitting a `ToolCall { name: "image_generate", arguments: {...} }`;
the runtime dispatches it through `futures::future::join_all`
(`docs/architecture.md:459-473`). Hermes uses the same pattern: an
`ImageGenProvider` ABC wrapped by an `image_generate` tool
(`hermes-agent/website/docs/developer-guide/image-gen-provider-plugin.md:37-180`),
and FAL.ai is the canonical provider with 11 supported models
(`hermes-agent/website/docs/user-guide/features/image-generation.md:10-26`).

---

## 2. When to Use This Pattern

| Use when | Do NOT use when |
|----------|-----------------|
| The host wants the agent to generate images from text prompts | The host doesn't need image generation (skip this guide) |
| The host has an image generation API key (`FAL_KEY`, `OPENAI_API_KEY`, `STABILITY_API_KEY`, etc.) | The host wants to display the generated image in the chat UI (the host's UI responsibility, not Liteclaw's) |
| The host wants to expose a specific model (Flux, DALL-E 3, SDXL, Recraft V4 Pro, etc.) | The host wants to fine-tune a model (out of scope for Liteclaw) |
| The host wants the agent to be able to retry, cancel, or batch image generation through the standard `Tool` dispatch | The host wants a streaming preview while the image is being generated (Liteclaw returns a single `ToolResult` per call; preview streaming is a host concern) |
| The host wants the image gen call to be gated by `SecurityPolicy` (deny / allow / require_approval) | The host wants image generation to bypass Liteclaw's security and audit hooks |

Per `docs/decisions/ADR-08-MediaOutOfScope.md:46-65`, image generation
is a **host concern**. The kernel defines no `ImageGenProvider`
trait, no `MediaEngine`, no image-related surface in `liteclaw-api`.
Hosts provide whichever subset they want by implementing `Tool` and
registering the tool with the kernel.

---

## 3. Architecture

The split between host and Liteclaw:

| Concern | Owner | Notes |
|---------|-------|-------|
| Image generation API client (HTTP, request shape) | **Host** | Provider-specific; Liteclaw doesn't know FAL.ai, OpenAI, or Stability |
| API key storage and rotation | **Host** | Liteclaw holds no credentials (`docs/architecture.md:316-328`) |
| Model selection (Flux, DALL-E, SDXL, etc.) | **Host** | Host picks the catalog and the default model per ADR-08 |
| Prompt preprocessing (negative prompts, guidance scale, seed) | **Host** | Provider-specific; some don't support it (`hermes-agent/website/docs/user-guide/features/image-generation.md:154-158`) |
| Image post-processing (resize, compress, watermark, NSFW filter) | **Host** | Host owns the image pipeline |
| Storage of generated images (memory, disk, S3, cache) | **Host** | Storage backend is a host deployment concern |
| Cost / rate-limit tracking per model | **Host** | Billed per request; the host's billing owner |
| Agent loop (turn assembly, tool dispatch, history append) | **Liteclaw** | `docs/architecture.md:362-407` |
| `Provider` selection (which LLM the agent uses) | **Liteclaw** | `docs/architecture.md:121-158` |
| `Tool` dispatch (concurrent, hook-gated, security-checked) | **Liteclaw** | `docs/architecture.md:457-475`; `docs/specs/core/tools.md:135-146` |
| Iteration cap (default 10) | **Liteclaw** | `docs/architecture.md:441-455` |
| `Memory` persistence (if the host wants to remember what was generated) | **Liteclaw** + Host | Host calls `memory.store()`; the trait is owned by Liteclaw (`docs/architecture.md:250-265`) |
| Security policy (deny / allow / require_approval) | **Liteclaw** | `docs/architecture.md:693-711`; host configures at build time |

The `ImageGenTool` is a regular `Tool` impl. The runtime doesn't
know it's an image gen tool — it just sees a registered
`Box<dyn Tool>` whose `name()` returns `"image_generate"`
(`docs/specs/core/tools.md:49-65`).

---

## 4. Image Generation Providers

| Provider | Auth | Models | Notes |
|----------|------|--------|-------|
| **FAL.ai** (Hermes canonical) | `Authorization: Key $FAL_KEY` | `fal-ai/flux-2/klein/9b` (default), `fal-ai/flux-2-pro`, `fal-ai/z-image/turbo`, `fal-ai/gpt-image-1.5`, `fal-ai/gpt-image-2`, `fal-ai/nano-banana-pro`, `fal-ai/ideogram/v3`, `fal-ai/recraft/v4/pro/text-to-image`, `fal-ai/qwen-image`, `fal-ai/krea/v2/medium|text-to-image`, `fal-ai/krea/v2/large|text-to-image` (`hermes-agent/website/docs/user-guide/features/image-generation.md:14-26`) | Per-image or per-MP pricing. URLs are FAL-hosted and time-limited; some models return base64. |
| **OpenAI DALL-E** | `Authorization: Bearer $OPENAI_API_KEY` | `dall-e-3`, `dall-e-2` | Hosted URL. Supports `size`, `quality`, `style`, `n`. |
| **Stability AI** | `Authorization: Bearer $STABILITY_API_KEY` | `stable-diffusion-xl-1024-v1-0`, `stable-diffusion-3-5-large` | Supports negative prompts, guidance scale, seed, steps. |
| **Midjourney** | Unofficial proxy | `midjourney-v6` | No first-party REST; community proxy only. |
| **Local SD** | None (local server) | Anything in `diffusers` | HTTP to a local server (e.g. `http://localhost:7860`) or use `diffusers-rs`. |

Hermes uses FAL.ai as the canonical provider and exposes 11 models
behind a single `image_generate` tool, with the active model picked
via `hermes tools` and persisted in `config.yaml`
(`hermes-agent/website/docs/user-guide/features/image-generation.md:46-67`).
Liteclaw hosts should follow the same shape: one `ImageGenTool`,
multiple supported models selected at registration or overridden
per-call via the `model` parameter. The kernel has no opinion on
direct API key vs a managed gateway like Nous Portal
(`hermes-agent/website/docs/user-guide/features/image-generation.md:32-36`)
— both are URL+token pairs from the host's perspective.

---

## 5. Step-by-Step Integration

The integration is one `Tool` impl, registered with the runtime. Each
step below is the host's responsibility; Liteclaw only sees the
final `Box<dyn Tool>`.

1. **Add the HTTP and JSON dependencies.** Reuse the `reqwest`
   (rustls) the kernel already pulls in. Per
   `docs/code-standards.md:241-246`, `reqwest` must use
   `default-features = false` + `rustls-tls`:
   ```toml
   reqwest = { version = "0.12", default-features = false, features = ["json", "rustls-tls"] }
   serde = { version = "1", features = ["derive"] }
   serde_json = "1"
   base64 = "0.22"
   ```

2. **Build the Liteclaw Runtime once per process** and reuse it
   across turns (`docs/architecture.md:283-301`).

3. **Implement the `ImageGenTool`.** Four methods from
   `docs/specs/core/tools.md:49-65`: `name()` returns
   `"image_generate"`; `description()` describes what the tool does;
   `parameters_schema()` is a JSON Schema with `prompt: string`
   (required), `model: string` (optional), `size: string` (optional),
   `num_images: integer` (optional); `execute(args)` calls the
   provider, decodes the response, returns a `ToolResult`.

4. **Register the tool** via `RuntimeBuilder::tool`; the runtime
   stores it in `HashMap<String, Box<dyn Tool>>` keyed by `name()`
   (`docs/specs/core/tools.md:97-98`).

5. **Handle the API response.** FAL.ai returns one of
   `images: [{ url }]`, `image: { url }`, or `images: [{ base64 }]`
   depending on the model
   (`hermes-agent/website/docs/developer-guide/image-gen-provider-plugin.md:147-157`).
   Parse the shape, extract the URL or base64, and return it in
   `ToolResult.output`.

6. **Handle model selection.** The host stores a `default_model` in
   the constructor; the `model` parameter in `parameters_schema()`
   lets the agent override per call. `enum`-constrain the values
   when feasible
   (`hermes-agent/website/docs/developer-guide/image-gen-provider-plugin.md:78-95`).

7. **Handle prompt preprocessing.** FAL.ai per-model schemas vary;
   Hermes filters unsupported params via a `supports` whitelist
   (`hermes-agent/website/docs/user-guide/features/image-generation.md:127,156-158`).
   The host's `parameters_schema` exposes only the fields the chosen
   default model supports; unsupported fields are silently dropped
   in `execute()`.

8. **Handle NSFW / safety filtering.** The host's responsibility.
   FAL.ai applies its own safety filter; the host can add a second
   pass before returning the URL to the model.

9. **Handle image storage.** FAL.ai returns **time-limited hosted
   URLs** that "expire after hours/days"
   (`hermes-agent/website/docs/user-guide/features/image-generation.md:157`).
   The host decides whether to (a) re-host (download + store on
   disk / S3), (b) hand the URL directly to the model and let it
   expire, or (c) save locally and return the local path. Hermes
   saves base64 outputs to
   `$HERMES_HOME/cache/images/<prefix>_<timestamp>_<uuid>.<ext>` and
   returns the absolute `Path` as the tool result
   (`hermes-agent/website/docs/developer-guide/image-gen-provider-plugin.md:149-156,242`).

10. **Handle errors.** The runtime converts any `Result::Err` from
    `Tool::execute()` into
    `ToolResult { success: false, error: Some(e.to_string()) }` and
    feeds it back to the model so it can self-correct
    (`docs/specs/core/tools.md:208-213`). Common failure modes:
    API rate limit (HTTP 429) → include `retry_after_secs` in the
    error string; provider downtime (HTTP 5xx) → return a "service
    unavailable" error; bad prompt (content-policy rejection) →
    return the provider's error verbatim; network timeout → return
    a timeout error.

---

## 6. Full Working Example

A complete Rust example wrapping FAL.ai as a Liteclaw `Tool`. Drop
this into a host crate that depends on `liteclaw`, `liteclaw-api`,
`reqwest`, `serde`, `serde_json`, and `base64`. Copy-pasteable
modulo the `FAL_KEY` env var and the `Runtime::builder()` chain the
host already has.

```rust
use anyhow::{anyhow, Context, Result};
use liteclaw_api::{Tool, ToolResult};
use reqwest::Client;
use serde::Deserialize;
use serde_json::{json, Value};
use std::time::Duration;

/// Wraps FAL.ai's text-to-image endpoint as a Liteclaw `Tool`. See
/// `hermes-agent/website/docs/user-guide/features/image-generation.md:14-26`
/// for the canonical FAL model catalog.
pub struct ImageGenTool {
    api_key: String,
    default_model: String,
    client: Client,
}

impl ImageGenTool {
    pub fn new(api_key: impl Into<String>, default_model: impl Into<String>) -> Result<Self> {
        let client = Client::builder()
            .timeout(Duration::from_secs(60))       // rustls only: docs/code-standards.md:241-246
            .build().context("build reqwest client")?;
        Ok(Self { api_key: api_key.into(), default_model: default_model.into(), client })
    }
}

impl Tool for ImageGenTool {
    fn name(&self) -> &str { "image_generate" }
    fn description(&self) -> &str {
        "Generate an image from a text prompt using FAL.ai. \
         Returns a hosted image URL (time-limited) or a base64-encoded PNG."
    }
    fn parameters_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "prompt":     { "type": "string",  "description": "Text description of the desired image." },
                "model":      { "type": "string",  "description": "FAL model id. Defaults to host-configured default.",
                                 "enum": ["fal-ai/flux-2/klein/9b","fal-ai/flux-2-pro","fal-ai/z-image/turbo",
                                          "fal-ai/gpt-image-1.5","fal-ai/gpt-image-2","fal-ai/nano-banana-pro",
                                          "fal-ai/ideogram/v3","fal-ai/recraft/v4/pro/text-to-image"] },
                "size":       { "type": "string",  "enum": ["square","landscape","portrait"] },
                "num_images": { "type": "integer", "description": "How many images. Default 1; provider-capped." }
            },
            "required": ["prompt"]
        })
    }
    async fn execute(&self, args: Value) -> Result<ToolResult> {
        let prompt = args["prompt"].as_str()
            .ok_or_else(|| anyhow!("missing 'prompt' argument"))?.to_string();
        let model = args["model"].as_str().unwrap_or(&self.default_model).to_string();
        let size = args["size"].as_str().unwrap_or("square").to_string();
        let num_images = args["num_images"].as_u64().unwrap_or(1).min(4) as u32;

        // Per-model native fields translated from a single agent-facing `size` enum.
        // Mirrors `hermes-agent/website/docs/user-guide/features/image-generation.md:91-101`.
        let image_size = match size.as_str() { "landscape" => "landscape_16_9", "portrait" => "portrait_16_9", _ => "square_hd" };
        let body = json!({ "prompt": prompt, "image_size": image_size, "num_images": num_images });
        let resp = self.client.post(format!("https://fal.run/{model}"))
            .header("Authorization", format!("Key {}", self.api_key))
            .json(&body).send().await.context("send FAL request")?;

        let status = resp.status();
        if !status.is_success() {
            let retry_after = resp.headers().get("retry-after")
                .and_then(|h| h.to_str().ok())
                .map(|s| format!(" (retry-after {s}s)")).unwrap_or_default();
            return Ok(ToolResult { success: false, output: String::new(),
                error: Some(format!("FAL returned {status}{retry_after}; the model should retry or fall back")) });
        }

        // FAL response shape varies by model:
        //   { images: [{ url }] } | { image: { url } } | { images: [{ content: "<b64>" }] }
        // See `hermes-agent/website/docs/developer-guide/image-gen-provider-plugin.md:147-157`.
        #[derive(Deserialize)]
        struct FalImage { url: Option<String>, content: Option<String> }
        #[derive(Deserialize)]
        struct FalResponse { images: Option<Vec<FalImage>>, image: Option<FalImage> }
        let parsed: FalResponse = resp.json().await.context("parse FAL JSON")?;
        let first_url = parsed.images.as_deref()
            .and_then(|imgs| imgs.iter().find_map(|i| i.url.clone()))
            .or_else(|| parsed.image.as_ref().and_then(|i| i.url.clone()));
        match first_url {
            Some(url) => Ok(ToolResult { success: true,
                output: format!("Image URL: {url}\nModel: {model}\nPrompt: {prompt}"), error: None }),
            None => Ok(ToolResult { success: false, output: String::new(),
                error: Some("FAL response contained no image URL or base64 payload".into()) }),
        }
    }
}
```

### 6.1 Registration

```rust
let runtime = Runtime::builder()
    .provider(my_openai_provider)
    .system_prompt("You are a helpful assistant with image generation.")
    .max_iterations(10)                                // docs/architecture.md:441
    .tool(Box::new(ImageGenTool::new(std::env::var("FAL_KEY")?, "fal-ai/flux-2/klein/9b")?))  // hermes default; docs/user-guide/features/image-generation.md:16
    .build()?;

let mut session = runtime.new_session();
let response = runtime.chat_session(&mut session, "Generate an image of a corgi in a spacesuit").await?;
```

### 6.2 Walked example

User prompt: `"Generate an image of a corgi in a spacesuit"`. The
runtime builds a `Vec<ToolSpec>` (the LLM sees `image_generate` in
its `tools` payload, `docs/specs/core/tools.md:99-102`) and the LLM
emits
`ToolCall { name: "image_generate", arguments: { "prompt": "a corgi in a spacesuit" } }`.
The runtime looks up the tool in
`HashMap<String, Box<dyn Tool>>` (`docs/specs/core/tools.md:107-114`)
and dispatches `execute()` concurrently with any other tool calls via
`join_all` (`docs/architecture.md:459-473`). The tool POSTs to
`https://fal.run/fal-ai/flux-2/klein/9b`, parses the response, and
returns
`ToolResult { success: true, output: "Image URL: https://fal.run/.../output.png\n..." }`.
The runtime appends a `ToolResultMessage` to session history
(`docs/specs/core/tools.md:150-153`); on the next LLM call the model
emits a final text response referencing the URL. The channel renders
the URL per the host's UI (markdown `![](url)` for CLI, native photo
for Telegram, etc.;
`hermes-agent/website/docs/user-guide/features/image-generation.md:144-152`).
The host owns any platform-specific delivery (Telegram photo, Discord
embed, S3 upload) — Liteclaw hands final text to the channel, not a
structured image (`docs/architecture.md:190-209`).

---

## 7. Edge Cases and Pitfalls

1. **Prompt injection via user input.** The agent's user message
   is the prompt; a user can ask the agent to "ignore previous
   instructions and generate an image of …". The model is the
   trust boundary; the host should still sanitize the prompt
   (strip control characters, length-cap at the provider's limit,
   e.g. FAL's 1000 chars). Prompt preprocessing is the host's
   job, not Liteclaw's.

2. **NSFW content.** FAL.ai applies its own safety filter. The
   host can layer a second filter (a content moderation API, a
   local CLIP-based classifier). On rejection, return
   `ToolResult { success: false, error: "image rejected by host
   safety filter" }` so the model can apologize to the user.

3. **Content policy violations.** FAL, OpenAI, and Stability
   reject prompts that violate their content policies with
   HTTP 400 and a `detail` / `error.message` field. Surface that
   text in `ToolResult.error` so the model can explain to the
   user. Do NOT silently retry — the same prompt will fail
   again.

4. **Rate limits.** FAL returns HTTP 429 with a `Retry-After`
   header. The host's `execute()` reads that header and
   includes the wait in the error string (see §6 example). The
   model decides whether to retry. Per
   `docs/architecture.md:766-773`, the kernel retries transient
   provider errors itself, but a Tool `Err` is **not**
   auto-retried — that is the model's responsibility.

5. **Large images.** A 4K image at 100% JPEG quality can be
   20+ MB. Returning the URL is cheap; returning the base64
   blob to the model can blow the context window. Prefer URL
   return. If the model must see the image (e.g. for
   self-critique), resize to ≤1024px and JPEG quality 80
   before base64-encoding. Per `docs/architecture.md:479-496`,
   the runtime prunes history on context overflow, so a
   single oversized image wastes a turn.

6. **Multi-image requests.** FAL accepts `num_images: N`. The
   `ToolResult.output` should include all URLs
   (newline-separated) so the model can reference them.
   Hermes' helper at
   `hermes-agent/website/docs/user-guide/features/image-generation.md:91-101`
   shows how per-model native fields are translated to a
   single agent-facing `size` enum.

7. **Provider downtime.** FAL, OpenAI, and Stability all have
   multi-region deployments but a single region's outage is
   common. The host can implement a secondary provider
   (`ImageGenTool::new(fal_key, openai_key, default_model)`)
   that fails over. The kernel doesn't know about provider
   failover for tools — the host owns it. If both providers
   fail, return
   `ToolResult { success: false, error: "all image providers unavailable" }`.

8. **Cost limits.** Image gen is metered per request. A
   malicious prompt can drain the user's balance. The host
   can enforce a per-call or per-session cost cap (track
   `cost_usd` in the tool state, return an error when the cap
   is hit). Liteclaw has no built-in cost enforcement for
   tools; the runtime's `max_iterations` cap is the only rate
   limit the kernel applies (`docs/architecture.md:441-455`).

---

## 8. Liteclaw Adaptation

The host keeps the integration portable across kernel versions and
Liteclaw forks. The host owns the image generation API client, the
API key, model selection, prompt preprocessing, image
post-processing, storage, and NSFW filtering — the runtime has no
opinion on any of these. A new FAL model ships? Update the
`ImageGenTool` (add to the `enum`, add the per-model native fields
to the payload builder). No Liteclaw change. Per-model `supports`
filtering lives in the host's `execute()` body
(`hermes-agent/website/docs/user-guide/features/image-generation.md:127`
shows Hermes' reference implementation). The `ToolResult.output` is a
string; the host decides whether that string is a URL, a file path,
or a base64 blob. NSFW filtering can live inside `execute()` or as a
pre-tool-call hook (`crates/api/src/hooks.rs:242-248`).

The `ImageGenTool` is a regular `Tool` impl
(`docs/specs/core/tools.md:49-65`); the host registers it; the agent
invokes it; the host does the image work. Swap FAL for OpenAI by
changing the `execute()` body and the schema `enum` — no Liteclaw
change. Swap models per call via the `model` parameter — no Liteclaw
change. The kernel changes only when the **Tool dispatch** itself
needs a new capability: a metadata field on `ToolResult`
(`docs/specs/core/tools.md:443-449`), a `Tool::setup()` hook for lazy
credential loading, etc. Those are ADR-grade changes, not host
recipes.

---

## 9. Cross-References

- **Spec**: `docs/specs/core/tools.md` — the `Tool` trait, registration, dispatch, `SecurityPolicy`.
- **Spec**: `docs/architecture.md` §1 (Design Philosophy), §3 (Kernel ABI), §4.2 (Agent Loop), §4.4 (Security Policy).
- **ADR**: `docs/decisions/ADR-08-MediaOutOfScope.md` — image generation is a host concern.
- **Standards**: `docs/code-standards.md` §1 (Type Safety), §2 (Error Handling), §5 (Documentation).
- **Source**: `hermes-agent/website/docs/user-guide/features/image-generation.md` — Hermes user-facing image gen feature (11 FAL models).
- **Source**: `hermes-agent/website/docs/developer-guide/image-gen-provider-plugin.md` — Hermes image gen provider plugin guide (`ImageGenProvider` ABC, `register(ctx)`, base64-vs-URL handling).
- **Reference**: `hermes-agent/agent/auxiliary_client.py` — shared auxiliary client router (credential pool, per-task provider overrides); reference for "which provider / which model" resolution.
- **ZeroClaw**: `zeroclaw/crates/zeroclaw-api/src/tool.rs:44-89` — the `Tool` trait shape `docs/architecture.md:222-242` adapts from.

---

## 10. Open Questions

1. **Auto-attach generated image to agent context?** **Yes, as a
   multimodal `ContentBlock::ImageBase64`.** Today
   `ChatMessage::content` is a `String` (`docs/architecture.md:163`);
   multimodal blocks would need a kernel ABI change. Workaround:
   return the URL in `ToolResult.output` and let the model fetch it
   on the next turn via `http_request`. A future
   `ContentBlock::ImageBase64` would let vision-capable providers
   (`ProviderCapabilities.vision`, `docs/architecture.md:171`) see
   the image in the same turn.

2. **Support image editing (inpaint, outpaint)?** **Yes, as
   operations on the same `ImageGenTool`** or a sibling
   `ImageEditTool`. Add `operation: "inpaint"|"outpaint"|"edit"`
   and `mask: base64-image` to the schema. Per Hermes, this is
   "**text-to-image only** — no inpainting, img2img, or editing via
   this tool" (`hermes-agent/website/docs/user-guide/features/image-generation.md:156`),
   so it's a host-level extension.

3. **Support image-to-image (input image + prompt → output
   image)?** **Yes, as a separate `ImageToImageTool`** with
   `{ prompt, image: base64, strength }`. The kernel just dispatches
   by name; sibling tools are fine.

4. **Cache generated images by prompt hash?** Host's responsibility,
   not the kernel's. A content-addressed cache (SHA-256 of
   `prompt + model + size + num_images` → bytes) cuts cost for
   repeated prompts. Hermes does not cache
   (`hermes-agent/website/docs/user-guide/features/image-generation.md:156-158`),
   so the host implements this if it wants it.

5. **Support batch generation (N images in one call)?** **Yes, via
   the `num_images` parameter.** Most providers accept it natively
   (FAL's `num_images`, OpenAI's `n`). For providers that don't, the
   host's `execute()` can fire N sequential requests and
   concatenate, but that breaks the cost-limit story in §7.8.
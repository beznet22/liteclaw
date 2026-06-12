# Media: Vision / Image Paste

> **Status**: Ready for implementation
> **Module**: `crates/core/src/providers/multimodal.rs` (new), `crates/api/src/provider.rs` (edit)
> **ABI Surface**: extends `ChatMessage` to carry `Vec<ContentBlock>`; new `ContentBlock` and `ImageDetail` enums; no new trait.
> **Liteclaw Adaptation of**: Hermes "Vision & Image Paste" (`hermes-agent/website/docs/user-guide/features/vision.md`) and ZeroClaw multimodal (`zeroclaw/crates/zeroclaw-providers/src/multimodal.rs`).

---

## 1. Purpose

Vision support lets the agent accept images (paste, upload, or reference by
URL) in user messages. The runtime detects whether the provider supports
vision via `Provider::capabilities().vision: bool`
(`docs/architecture.md:121-158`, capability declared at
`zeroclaw/crates/zeroclaw-api/src/model_provider.rs:320-329`); if so, the
runtime formats the user message as a multimodal array of content blocks
(text + image). The default `OpenAiCompatibleProvider` advertises
`vision: true` for known vision-capable models (gpt-4o, claude-3-5-sonnet,
gemini-2.0-flash) and `vision: false` otherwise. Other media — voice, TTS,
image generation, browser — are host concerns per ADR-08
(`docs/decisions/ADR-08-MediaOutOfScope.md:31-72`).

This spec ports the user-facing behavior documented at
`hermes-agent/website/docs/user-guide/features/vision.md:10-50` (paste,
upload, or URL reference), the routing decision in
`hermes-agent/agent/image_routing.py:1-60` (native vs text fallback), and
the wire-format normalization in
`zeroclaw/crates/zeroclaw-providers/src/multimodal.rs:1-15` (allowed MIME
types) and `:911-930` (source kinds: `data:`, `http(s)://`, local path) —
stripped to the minimum surface Liteclaw needs. Per
`docs/decisions/ADR-08-MediaOutOfScope.md:67-72`, vision is the only media
feature in the kernel because it is a `Provider` capability flag, not a
platform I/O concern.

---

## 2. Source of Truth

| Path | Lines | What it provides |
|------|-------|------------------|
| `zeroclaw/crates/zeroclaw-api/src/model_provider.rs` | 20-55 | Existing `ChatMessage` (role + `content: String`) and the `system` / `user` / `assistant` / `tool` constructors that the new `From<String>` back-compat shim must keep working |
| `zeroclaw/crates/zeroclaw-api/src/model_provider.rs` | 314-329 | `ProviderCapabilities` struct with `native_tool_calling`, `vision`, `prompt_caching`, `extended_thinking` — the field this spec expands on |
| `zeroclaw/crates/zeroclaw-api/src/model_provider.rs` | 532-535 | `ModelProvider::supports_vision()` — already delegates to `capabilities().vision`; no new method required |
| `zeroclaw/crates/zeroclaw-providers/src/multimodal.rs` | 8-15 | `ALLOWED_IMAGE_MIME_TYPES = ["image/png", "image/jpeg", "image/webp", "image/gif", "image/bmp"]` — the canonical MIME allowlist |
| `zeroclaw/crates/zeroclaw-providers/src/multimodal.rs` | 86-117 | `MultimodalError` variants: `TooManyImages`, `ImageTooLarge`, `UnsupportedMime`, `RemoteFetchDisabled`, `ImageSourceNotFound`, `InvalidMarker`, `RemoteFetchFailed`, `LocalReadFailed` |
| `zeroclaw/crates/zeroclaw-providers/src/multimodal.rs` | 911-930 | `normalize_image_reference` — source kinds accepted: `data:`, `http(s)://`, local path |
| `zeroclaw/crates/zeroclaw-providers/src/multimodal.rs` | 1144-1155 | `validate_size` — `(size_bytes, max_bytes)` rejection with the source path in the error message |
| `zeroclaw/crates/zeroclaw-providers/src/multimodal.rs` | 1157-1167 | `validate_mime` — gates on `ALLOWED_IMAGE_MIME_TYPES` |
| `hermes-agent/website/docs/user-guide/features/vision.md` | 10-50 | User-facing behavior: paste, upload, URL reference, multiple images per turn |
| `hermes-agent/website/docs/user-guide/features/vision.md` | 184-193 | OpenAI vision wire format: `{type: "image_url", image_url: {url: "data:image/png;base64,..."}}` |
| `hermes-agent/website/docs/user-guide/features/vision.md` | 197-214 | Image routing table: vision-capable models get pixels; text-only models route through `vision_analyze` (host concern) |
| `hermes-agent/agent/image_routing.py` | 1-60 | `decide_image_input_mode` — `auto` / `native` / `text` modes and the capability lookup |
| `my_research/vision.md` | 1-194 | Prior Liteclaw vision research (typed `ContentPart` recommendation, URL resolution table, wire-format examples) |
| `docs/architecture.md` | 121-174 | `Provider` trait; `ChatRequest`; `ProviderCapabilities`; `ChatMessage` |
| `docs/architecture.md` | 362-548 | Agent loop — the consumer that reads `supports_vision()` before dispatching a multimodal message |
| `docs/architecture.md` | 553-580 | `OpenAiCompatibleProvider` — the default vision-capable provider |
| `docs/decisions/ADR-08-MediaOutOfScope.md` | 31-72 | Rationale for vision being the only in-kernel media feature |
| `docs/code-standards.md` | 18-50, 142-166, 286-332 | Type safety, error handling, doc-comment requirements |

---

## 3. Kernel ABI Surface

Vision support is a **wire-format extension to the existing `ChatMessage`**.
No new trait. The existing `Provider::capabilities()` already carries
`vision: bool` (`zeroclaw/crates/zeroclaw-api/src/model_provider.rs:320-329`).

```rust
// Existing — docs/architecture.md:121-174, declared at
// zeroclaw/crates/zeroclaw-api/src/model_provider.rs:320-329:
pub struct ProviderCapabilities {
    pub native_tool_calling: bool,
    pub vision: bool,           // <-- the field this spec expands on
    pub streaming: bool,
    pub prompt_caching: bool,
    pub extended_thinking: bool,
}

// New: a multimodal content block. One block = one wire-format entry.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ContentBlock {
    /// Plain text — the legacy path; a Vec with a single Text is
    /// wire-compatible with the old `String` content.
    Text { text: String },
    /// Image by URL (https://, data:, or local file path). The runtime
    /// resolves the URL to base64 before dispatch; see §4 step 7.
    ImageUrl { url: String, detail: ImageDetail },
    /// Image already encoded as base64 (skips the fetch step).
    ImageBase64 {
        media_type: String,   // e.g. "image/png"
        data: String,         // base64-encoded payload
        detail: ImageDetail,
    },
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ImageDetail {
    /// Provider picks the resolution (cheapest default).
    #[default]
    Auto,
    /// Lower resolution, faster, cheaper. OpenAI: "low".
    Low,
    /// Higher resolution, slower, more expensive. OpenAI: "high".
    High,
}

// ChatMessage is updated to carry a Vec<ContentBlock> instead of a String.
// This is the ONLY shape change to the existing struct. The role, tool_call_id,
// tool_calls, and name fields are unchanged from the ZeroClaw definition.
pub struct ChatMessage {
    pub role: String,                       // "user" | "assistant" | "system" | "tool"
    pub content: Vec<ContentBlock>,         // <-- was String; now Vec<ContentBlock>
    pub tool_call_id: Option<String>,
    pub tool_calls: Option<Vec<serde_json::Value>>,
    pub name: Option<String>,              // for tool messages
}
```

Back-compat for legacy text-only code (the `From<String>` shim):

```rust
impl From<String> for Vec<ContentBlock> {
    fn from(s: String) -> Self {
        vec![ContentBlock::Text { text: s }]
    }
}
impl From<&str> for Vec<ContentBlock> {
    fn from(s: &str) -> Self {
        vec![ContentBlock::Text { text: s.to_string() }]
    }
}
```

The existing `ChatMessage::user("hello")` constructor
(`zeroclaw/crates/zeroclaw-api/src/model_provider.rs:35-40`) is updated to
return `content: "hello".into()` — every existing call site that uses
`ChatMessage::user(s)` keeps compiling without changes. Call sites that
construct `ChatMessage { content: "x".to_string(), .. }` directly are
rewritten to use the `Into` shim or to construct `vec![ContentBlock::Text { text: "x".into() }]`
explicitly.

NO new traits. NO new methods on `Provider` — `supports_vision()` already
delegates to `capabilities().vision`
(`zeroclaw/crates/zeroclaw-api/src/model_provider.rs:532-535`).

---

## 4. Execution Flow

1. **User attaches an image** — the host's UI constructs a `ChatMessage`
   with `content: Vec<ContentBlock>` containing a `Text` block plus one or
   more `ImageBase64` or `ImageUrl` blocks. The host is responsible for
   clipboard read / file open / URL paste — Liteclaw does not ship an
   image-paste UI (see §9).
2. **Capability check** — the runtime inspects
   `provider.capabilities().vision`
   (`zeroclaw/crates/zeroclaw-api/src/model_provider.rs:320-329`) before
   the agent loop dispatches. If `false`, the runtime returns
   `Err(VisionUnsupported)` with a clear message ("this model doesn't
   support images"). Mirrors Hermes's routing table at
   `hermes-agent/website/docs/user-guide/features/vision.md:197-214`.
3. **Per-block validation** — for every `ImageBase64` / `ImageUrl` block,
   the runtime runs four checks in order:
   - **MIME type** — must be in `ALLOWED_IMAGE_MIME_TYPES` (png, jpeg,
     webp, gif, bmp — `zeroclaw/crates/zeroclaw-providers/src/multimodal.rs:8-15`).
     Anything else → `Err(UnsupportedMediaType)`.
   - **Size** — decoded bytes must be ≤ the provider's per-model limit
     (20 MiB for OpenAI, 5 MiB for Anthropic, 20 MiB for Gemini — see
     `zeroclaw/crates/zeroclaw-providers/src/multimodal.rs:1144-1155`).
     Oversized → `Err(ImageTooLarge { size_bytes, max_bytes })`.
   - **Decodability** — base64 must round-trip via the standard alphabet.
     Invalid → `Err(ImageCorrupt)`.
   - **Non-empty** — 0 decoded bytes → `Err(EmptyImage)`.
4. **URL resolution** — for `ImageUrl { url }`, the runtime branches on
   scheme (`zeroclaw/crates/zeroclaw-providers/src/multimodal.rs:915-930`):
   - `data:` → strip the prefix, validate base64, reuse step 3.
   - `http(s)://` → fetch via `reqwest::get(url).timeout(10s)`. Non-2xx
     → `Err(ImageFetchFailed { url, reason: "HTTP 404" })`. Body > 20 MiB
     → `Err(ImageTooLarge)`. Timeout → `Err(ImageFetchFailed { url,
     reason: "timeout (>10s)" })`. The fetched bytes are then base64-
     encoded and replace the `ImageUrl` with an `ImageBase64` for the wire
     step. Mirrors the size + MIME check in
     `zeroclaw/crates/zeroclaw-providers/src/multimodal.rs:995-1026`.
   - Absolute local path — NOT supported in Liteclaw v1. Per
     `my_research/vision.md:147-156`, local file access must be gated
     behind an explicit host config flag; Liteclaw leaves that to the
     host (a host that wants local files implements a custom `Provider`
     that resolves them before constructing `ContentBlock::ImageBase64`).
   - Relative path or unknown scheme → `Err(InvalidUrl)`.
5. **Wire-format conversion** — the provider's `chat` implementation maps
   the `Vec<ContentBlock>` to its vendor's wire format. The
   `OpenAiCompatibleProvider` produces the OpenAI multimodal shape from
   `hermes-agent/website/docs/user-guide/features/vision.md:184-193`:

   ```json
   { "role": "user", "content": [
     { "type": "text", "text": "What's in this image?" },
     { "type": "image_url", "image_url": {
         "url": "data:image/png;base64,iVBORw0KGgo...",
         "detail": "auto"
     }}
   ]}
   ```

   For Anthropic (provider-specific implementation):

   ```json
   { "role": "user", "content": [
     { "type": "text", "text": "What's in this image?" },
     { "type": "image", "source": {
         "type": "base64",
         "media_type": "image/png",
         "data": "iVBORw0KGgo..."
     }}
   ]}
   ```
6. **Provider call** — the formatted request is sent through the existing
   `Provider::chat` path (`docs/architecture.md:121-158`). Streaming
   works as before — image bytes are sent in the initial request body, and
   only text deltas arrive on the stream
   (`hermes-agent/website/docs/user-guide/features/vision.md` + Hermes's
   `image_routing.py:1-60`).
7. **Response handling** — the model returns a text response (no image
   generation in v1). The runtime extracts `response.text` and returns it
   as a normal `ChatResponse` (`docs/architecture.md:121-174`). Vision is
   **input-only**; the runtime does not support output image generation —
   that is a host concern, see §9.
8. **History round-trip** — the same `Vec<ContentBlock>` is sent back on
   every subsequent turn. The runtime does not re-fetch or re-validate
   images that have already been validated for this request; the provider
   is responsible for accepting its own previously-sent bytes. The
   `ContentBlock` `serde` round-trip preserves all fields (text, URL,
   detail) so a session replay reconstructs the same wire shape
   (`docs/code-standards.md:286-332`, round-trip serialization is a
   required test category).

---

## 5. State Machine

```mermaid
stateDiagram-v2
    [*] --> TextOnly
    TextOnly --> Multimodal: user attaches image
    TextOnly --> Sent: text-only message dispatched
    Multimodal --> Validated: MIME + size + decode checks pass
    Multimodal --> Rejected: size > limit OR unsupported mime
    Multimodal --> Rejected: URL fetch fails OR corrupt OR empty
    Rejected --> [*]: Err returned to agent loop
    Validated --> UrlResolving: ImageUrl block
    Validated --> WireFormatted: all ImageBase64 blocks
    UrlResolving --> WireFormatted: fetch OK + base64
    UrlResolving --> Rejected: fetch fails (HTTP / timeout / size)
    WireFormatted --> Sent: provider.chat() succeeds
    Sent --> TextResponse: model returns text only
    Sent --> Rejected: provider returns image-related error
    TextResponse --> [*]: ChatResponse delivered to caller
```

`TextOnly` is the legacy path — the new `From<String>` shim (see §3) keeps
every existing text-only call site in this state. `Multimodal` enters
when at least one block is `ImageUrl` or `ImageBase64`. `Rejected` covers
all six error variants in §6. `WireFormatted` and `UrlResolving` are
internal transitions; the externally observable states are
`TextOnly`, `Multimodal`, `Validated`, `Rejected`, `Sent`, `TextResponse`.

---

## 6. Error Paths

All errors are returned as `anyhow::Result::Err`. Vision-specific variants
live in a new `thiserror` enum so the agent loop can match on them
(per `docs/code-standards.md:142-166`, structured errors use `thiserror`):

| Trigger | Error variant | Source-of-truth precedent |
|---------|---------------|---------------------------|
| `Provider::capabilities().vision == false` and a multimodal block is in the message | `Err(VisionUnsupported { provider: String, model: String })` | `hermes-agent/website/docs/user-guide/features/vision.md:197-214` (vision-capable vs text-only routing) |
| Decoded image > 20 MiB (OpenAI) / 5 MiB (Anthropic) / 20 MiB (Gemini) | `Err(ImageTooLarge { size_bytes: usize, max_bytes: usize })` | `zeroclaw/crates/zeroclaw-providers/src/multimodal.rs:88-98` |
| MIME type not in `["image/png", "image/jpeg", "image/webp", "image/gif", "image/bmp"]` | `Err(UnsupportedMediaType { mime: String })` | `zeroclaw/crates/zeroclaw-providers/src/multimodal.rs:8-15`, `:1157-1167` |
| `reqwest` returns non-2xx, timeout (>10 s), or connection error for an `https://` URL | `Err(ImageFetchFailed { url: String, reason: String })` | `zeroclaw/crates/zeroclaw-providers/src/multimodal.rs:112-117`, `:975-1026` |
| URL is missing scheme, has an unknown scheme, or is a relative path | `Err(InvalidUrl { url: String })` | `zeroclaw/crates/zeroclaw-providers/src/multimodal.rs:911-930` |
| Provider returns a 4xx / 5xx whose body mentions "image" / "vision" / "multimodal" | `Err(ProviderImageError { provider: String, message: String })` — propagated | Provider-specific (Anthropic "image too large", OpenAI "invalid image_url") |
| Base64 payload fails to decode | `Err(ImageCorrupt { reason: String })` | `zeroclaw/crates/zeroclaw-providers/src/multimodal.rs:962-967` |
| Decoded bytes are 0 | `Err(EmptyImage)` | New — Liteclaw-specific |
| Base64 data URI has no `;base64` marker (only URL-safe base64 is supported) | `Err(InvalidDataUri { reason: String })` | `zeroclaw/crates/zeroclaw-providers/src/multimodal.rs:944-950` |
| Image count per message > provider limit (default 1 for v1, 8 for OpenAI / Anthropic) | `Err(TooManyImages { count: usize, max: usize })` | `zeroclaw/crates/zeroclaw-providers/src/multimodal.rs:88-89` |

Every `Err` is logged via `tracing::warn!` with the variant name, the
provider name, and the message index in the conversation history (per
`docs/code-standards.md:142-166` and the ZeroClaw logging pattern at
`zeroclaw/crates/zeroclaw-providers/src/multimodal.rs:805-820`). Bare
`let _ = …` is forbidden (`docs/code-standards.md:186-197`).

---

## 7. Concrete Examples

### 7.1 Multimodal user message with a base64 image

```rust
let msg = ChatMessage {
    role: "user".to_string(),
    content: vec![
        ContentBlock::Text {
            text: "What's in this image?".to_string(),
        },
        ContentBlock::ImageBase64 {
            media_type: "image/png".to_string(),
            data: base64::engine::general_purpose::STANDARD.encode(&png_bytes),
            detail: ImageDetail::Auto,
        },
    ],
    tool_call_id: None,
    tool_calls: None,
    name: None,
};
```

### 7.2 URL-based image (the runtime fetches it)

```rust
let msg = ChatMessage {
    role: "user".to_string(),
    content: vec![
        ContentBlock::Text { text: "Describe this URL".to_string() },
        ContentBlock::ImageUrl {
            url: "https://example.com/image.jpg".to_string(),
            detail: ImageDetail::High,
        },
    ],
    ..Default::default()
};
```

### 7.3 OpenAI wire-format conversion

In `OpenAiCompatibleProvider::build_request`
(`docs/architecture.md:553-580`):

```rust
let content_json: Vec<serde_json::Value> = msg.content.iter().map(|block| match block {
    ContentBlock::Text { text } => json!({ "type": "text", "text": text }),
    ContentBlock::ImageUrl { url, detail } => json!({
        "type": "image_url",
        "image_url": {
            "url": url,
            "detail": match detail {
                ImageDetail::Auto => "auto",
                ImageDetail::Low  => "low",
                ImageDetail::High => "high",
            },
        }
    }),
    ContentBlock::ImageBase64 { media_type, data, detail } => json!({
        "type": "image_url",
        "image_url": {
            "url": format!("data:{};base64,{}", media_type, data),
            "detail": match detail {
                ImageDetail::Auto => "auto",
                ImageDetail::Low  => "low",
                ImageDetail::High => "high",
            },
        }
    }),
}).collect();
```

### 7.4 Anthropic wire-format conversion

```rust
let content_json: Vec<serde_json::Value> = msg.content.iter().map(|block| match block {
    ContentBlock::Text { text } => json!({ "type": "text", "text": text }),
    ContentBlock::ImageBase64 { media_type, data, .. } => json!({
        "type": "image",
        "source": { "type": "base64", "media_type": media_type, "data": data }
    }),
    ContentBlock::ImageUrl { url, .. } => {
        // fetch + base64 inline — same code path as the OpenAI example
        // (no separate Anthropic-specific fetch helper required)
    }
}).collect();
```

### 7.5 Capability check (runtime guard)

```rust
if !self.provider.supports_vision() {
    return Err(anyhow::anyhow!(
        "provider {provider} does not support vision; use a vision-capable \
         model like gpt-4o, claude-3-5-sonnet, or gemini-2.0-flash"
    ));
}
```

### 7.6 URL image fetch

```rust
async fn fetch_image_url(url: &str) -> anyhow::Result<(String, Vec<u8>)> {
    let resp = reqwest::Client::new()
        .get(url)
        .timeout(std::time::Duration::from_secs(10))
        .send()
        .await
        .map_err(|e| anyhow::anyhow!("HTTP {e}"))?;
    if !resp.status().is_success() {
        return Err(anyhow::anyhow!("HTTP {}", resp.status()));
    }
    let media_type = resp.headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("image/jpeg")
        .to_string();
    let bytes = resp.bytes().await?;
    Ok((media_type, bytes.to_vec()))
}
```

### 7.7 Per-provider size limit

```rust
const OPENAI_MAX_IMAGE_BYTES: usize = 20 * 1024 * 1024;   // 20 MiB
const ANTHROPIC_MAX_IMAGE_BYTES: usize = 5 * 1024 * 1024;  // 5 MiB
const GEMINI_MAX_IMAGE_BYTES: usize = 20 * 1024 * 1024;    // 20 MiB

fn check_image_size(media_type: &str, decoded_bytes: usize, provider: &str) -> anyhow::Result<()> {
    let max = match provider {
        "openai"    => OPENAI_MAX_IMAGE_BYTES,
        "anthropic" => ANTHROPIC_MAX_IMAGE_BYTES,
        "gemini"    => GEMINI_MAX_IMAGE_BYTES,
        _ => 5 * 1024 * 1024,
    };
    if decoded_bytes > max {
        return Err(anyhow::anyhow!(
            "image too large: {decoded_bytes} bytes (max {max})"
        ));
    }
    Ok(())
}
```

### 7.8 MIME allowlist

```rust
const ALLOWED_IMAGE_MIME_TYPES: &[&str] = &[
    "image/png", "image/jpeg", "image/webp", "image/gif", "image/bmp",
];
```

Mirrors `zeroclaw/crates/zeroclaw-providers/src/multimodal.rs:8-15`. `.tiff`,
`.heic`, `.avif`, and `.svg` are not in the allowlist and produce
`Err(UnsupportedMediaType)`.

---

## 8. Cross-References

- **ABI** — `docs/architecture.md:121-158` (existing `Provider` trait +
  `ProviderCapabilities`). The `vision: bool` field is declared at
  `zeroclaw/crates/zeroclaw-api/src/model_provider.rs:320-329`.
- **ABI** — `zeroclaw/crates/zeroclaw-api/src/model_provider.rs:20-55` for
  the existing `ChatMessage` shape and constructors.
- **ABI** — `zeroclaw/crates/zeroclaw-api/src/model_provider.rs:532-535` for
  the existing `supports_vision()` method (no new method required).
- **ADR** — `docs/decisions/ADR-08-MediaOutOfScope.md:31-72` for the
  rationale that vision is the only in-kernel media feature.
- **Source** — `hermes-agent/website/docs/user-guide/features/vision.md`
  (paste flow, platform matrix, routing table, wire format).
- **Source** — `hermes-agent/agent/image_routing.py:1-60` for the
  `auto` / `native` / `text` routing decision.
- **Source** — `zeroclaw/crates/zeroclaw-providers/src/multimodal.rs`
  (marker parsing, MIME allowlist, size validation, error variants).
- **Source** — `my_research/vision.md` (typed `ContentPart`
  recommendation, URL resolution table).
- **Architecture** — `docs/architecture.md` §1 (library-not-platform),
  §3 (Provider trait + capabilities), §4.2 (agent loop, the consumer of
  `supports_vision()`), §4.3 (`OpenAiCompatibleProvider`).
- **Standards** — `docs/code-standards.md` §1 (type safety), §2 (error
  handling), §5 (doc-comment requirements and inline-citation rule).

---

## 9. Liteclaw Adaptation

Vision is the only media feature that lives in the kernel. The
justification is captured at `docs/decisions/ADR-08-MediaOutOfScope.md:31-72`:
vision is a `Provider` capability flag, not a media I/O concern. The
`OpenAiCompatibleProvider` is vision-capable by default
(`docs/architecture.md:553-580`); a custom `Provider` implementation sets
`capabilities().vision = false` to opt out.

The other media features — voice, TTS, image generation, browser
automation — are host concerns. They each require a different runtime
dependency (microphone library, TTS engine, image-gen API, browser
framework) that not every host wants or can satisfy
(`docs/decisions/ADR-08-MediaOutOfScope.md:74-89`). Hosts that need them
implement them as `Tool` instances and register them with the kernel via
`RuntimeBuilder::tool(...)` (the same pattern that
`docs/architecture.md:589-619` documents for `ShellTool`, `HttpRequestTool`,
and the memory tools). A host that wants voice mode wires in `cpal` (or
`getUserMedia`, or `AVAudioSession`); a host that wants TTS wires in
ElevenLabs (or `SpeechSynthesis`, or a local model); a host that wants
image generation wires in DALL-E (or Stability, or a local Stable
Diffusion). The kernel stays out of the way.

The runtime does **not** include an image-paste UI — the host builds the
UI (the Hermes CLI's `/paste` command and clipboard tools at
`hermes-agent/website/docs/user-guide/features/vision.md:33-50` are
host-specific). The runtime does **not** include image fetching outside
of the `ImageUrl` flow (the host can add its own image preprocessing
before constructing `ContentBlock::ImageBase64` if it needs to
downscale, transcode, or otherwise transform the image first). The wire
format is per-provider: the runtime handles OpenAI, Anthropic, and Gemini
as built-in defaults; hosts can add custom providers for other formats
through the existing `Provider` trait (no new trait required, per
`docs/architecture.md:121-158`). Local filesystem access is **not** in
v1 — `my_research/vision.md:147-156` recommends gating it behind an
explicit host config flag, and Liteclaw defers that gate to the host
rather than imposing it. The image-paste feature is therefore a thin
in-kernel wire-format extension with all platform concerns kept
explicitly outside the kernel boundary.

---

## 10. Test Strategy

Every test below is a behavioral assertion on the public surface (no
dummy tests, per `docs/code-standards.md:369-393`). Tests #1–#3 are
capability-flag tests; #4–#6 are wire-format tests; #7–#16 are error-path
tests; #17–#20 are integration / concurrency / behavior tests.

1. `vision_capability_flag_reflects_provider` — `OpenAiCompatibleProvider`
   configured with `model = "gpt-4o"` reports
   `capabilities().vision == true`; configured with
   `model = "gpt-3.5-turbo"` reports `capabilities().vision == false`.
2. `vision_capability_flag_for_known_vision_models` — the
   `OpenAiCompatibleProvider` capability table maps `claude-3-5-sonnet`,
   `gemini-2.0-flash`, and `gpt-4o` to `vision: true`; maps
   `gpt-3.5-turbo` and `text-embedding-3-small` to `vision: false`.
3. `vision_unsupported_provider_returns_error` — calling
   `provider.chat(multimodal_request)` on a provider with
   `vision: false` returns `Err(VisionUnsupported)` and the error message
   names the model.
4. `vision_text_only_message_still_works` — the legacy `String` content
   path still works after the migration: `ChatMessage::user("hello")`
   produces a message whose `content` is a `Vec<ContentBlock>` containing
   exactly one `Text` block, and serializing that message to the OpenAI
   wire format produces `{ "role": "user", "content": "hello" }` (the
   `From<String>` shim and the JSON serializer preserve wire
   compatibility for single-text messages).
5. `vision_text_plus_image_message_sent` — a message with one `Text` and
   one `ImageBase64` block, sent to a mock `OpenAiCompatibleProvider`,
   produces a request body whose `content` is the OpenAI two-element
   array shape from `hermes-agent/website/docs/user-guide/features/vision.md:184-193`.
6. `vision_openai_wire_format_image_url_passthrough` — an `ImageUrl`
   block with `url: "https://..."` is serialized to
   `{"type":"image_url","image_url":{"url":"https://...","detail":"auto"}}`
   when the host has opted out of URL fetching (or after the runtime
   has already resolved it to base64 and the host kept the URL form for
   a custom provider).
7. `vision_image_too_large_openai_returns_error` — a 25 MiB PNG on
   `OpenAiCompatibleProvider` returns `Err(ImageTooLarge { size_bytes:
   26214400, max_bytes: 20971520 })`.
8. `vision_image_too_large_anthropic_5mb_limit` — a 10 MiB PNG on the
   Anthropic provider returns `Err(ImageTooLarge { size_bytes: 10485760,
   max_bytes: 5242880 })`.
9. `vision_unsupported_media_type_returns_error` — a block with
   `media_type: "image/tiff"` (or `.heic`, `.avif`, `.svg`) returns
   `Err(UnsupportedMediaType)`.
10. `vision_url_fetch_succeeds` — given a mock HTTP server returning
    `200 OK` with a `image/png` body, an `ImageUrl` block is fetched,
    base64-encoded, and embedded in the request (the body reaches the
    mock server as a `data:image/png;base64,...` URL).
11. `vision_url_fetch_404_returns_error` — given a mock HTTP server
    returning `404`, the fetch returns
    `Err(ImageFetchFailed { url, reason: "HTTP 404" })`.
12. `vision_url_fetch_timeout_returns_error` — given a mock HTTP server
    that delays > 10 s, the fetch returns
    `Err(ImageFetchFailed { url, reason: "timeout" })`.
13. `vision_image_detail_low_serializes_correctly` — an `ImageBase64`
    block with `detail: ImageDetail::Low` produces `"detail": "low"` in
    the OpenAI wire format.
14. `vision_image_detail_high_serializes_correctly` — an `ImageBase64`
    block with `detail: ImageDetail::High` produces `"detail": "high"`
    in the OpenAI wire format.
15. `vision_image_detail_auto_default` — an `ImageBase64` block
    constructed without an explicit `detail` field defaults to
    `ImageDetail::Auto` and produces `"detail": "auto"` (or omits the
    field, per the OpenAI spec).
16. `vision_invalid_base64_returns_error` — a block with a non-base64
    `data` string returns `Err(ImageCorrupt)`.
17. `vision_empty_image_returns_error` — a block whose decoded payload is
    0 bytes returns `Err(EmptyImage)`.
18. `vision_multiple_images_in_message` — a message with three
    `ImageBase64` blocks is sent; the model receives a request whose
    `content` array has length 4 (1 text + 3 images).
19. `vision_concurrent_calls_safe` — 5 concurrent multimodal calls on
    the same `Runtime` all succeed; no shared-state corruption (e.g.
    base64 buffer overlap, request-body interleaving).
20. `vision_response_text_only` — the model returns a `ChatResponse`
    whose `text` is the assistant's description; the response does
    **not** carry image data, confirming vision is input-only in v1.
21. `vision_history_round_trip` — a multimodal message serialized to
    JSON, then deserialized back, produces an equal `ChatMessage` (all
    `ContentBlock` variants, all `ImageDetail` values).
22. `vision_no_image_generation` — the `Provider` trait and the runtime
    do not expose any method, field, or capability flag for output
    image generation; the `ChatResponse::text` field is the only
    response surface (verifies the §9 Liteclaw-adaptation boundary).

---

## 11. Open Questions

1. **Should the runtime auto-resize oversize images (downscale to fit)?**
   Proposed answer: no. Auto-resizing is a host concern; the runtime
   should reject with `Err(ImageTooLarge)` and let the host preprocess
   the image (downscale, transcode to JPEG, strip EXIF) before
   constructing `ContentBlock::ImageBase64`. This keeps the kernel
   surface minimal and gives the host full control over the resize
   algorithm and quality tradeoffs.
2. **Should the `ImageUrl` flow cache the fetched image across calls?**
   Proposed answer: no in v1. Each call fetches fresh; hosts that want
   caching implement it as a pre-processing step (download once,
   construct `ContentBlock::ImageBase64` from the cached bytes). A
   kernel-side cache would need a TTL strategy and a key (URL? hash?)
   that the host would still have to plumb.
3. **Should the runtime support video inputs (mp4, mov, webm)?**
   Out of scope for v1. Most providers do not accept video in the
   `image_url` slot; some (Gemini) accept a separate `video` part that
   is a different wire format. Adding video requires a new
   `ContentBlock::Video { ... }` variant and a per-provider video
   serializer. Track as a follow-up issue.
4. **Should the runtime support PDF inputs?** Out of scope for v1.
   Some providers (Anthropic, Gemini) accept PDFs as a base64 document
   part, but the wire format is not uniform across providers and
   Liteclaw's principle is to ship the smallest useful surface. Hosts
   that need PDF support can implement a custom `Provider` that
   transforms the message before dispatch.
5. **Should the `From<String>` back-compat be a permanent compat shim
   or a v1-only deprecation?** Proposed answer: permanent. The shim is
   a one-line `From` impl with zero runtime cost and represents a real
   back-compat path for legacy text-only code (and for tests that
   construct `ChatMessage::user("hi")` directly). Deprecating it would
   force a churn migration across every existing call site with no
   benefit. The same reasoning justifies
   `zeroclaw/crates/zeroclaw-api/src/model_provider.rs:35-40`'s
   `ChatMessage::user` constructor staying as a one-liner around
   `content: "x".into()`.

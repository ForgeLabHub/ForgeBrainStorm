# ADR-0006: AI Crate Extraction

## Status

Accepted

## Context

The server crate contained all AI-related code mixed with HTTP/WS handlers. This created several problems:

1. **Tight coupling** - AI logic was coupled to HTTP handlers
2. **Testing difficulty** - Hard to test AI providers without full server
3. **Reusability** - AI providers couldn't be used in other contexts (CLI, background jobs)
4. **Clear boundaries** - No clear separation between AI logic and application logic

## Decision

Extract all AI-related code into a separate crate: `crates/ai` (package name: `forgebrain-ai`).

### Structure

```
crates/ai/
├── Cargo.toml
└── src/
    ├── lib.rs              # Public API with strict lints
    ├── error.rs            # AiError types
    ├── types.rs            # AiCapability, ProviderConfig, AiQuestion, etc.
    ├── provider.rs         # AiProvider trait
    ├── router.rs           # AI router with circuit breaker
    ├── cache.rs            # In-memory cache
    └── providers/          # Provider implementations
        ├── mod.rs
        ├── gigachat.rs     # Yandex GigaChat
        ├── openai.rs       # OpenAI GPT
        └── ollama.rs       # Local Ollama
```

### Key Components

**1. Provider Trait**
```rust
#[async_trait]
pub trait AiProvider: Send + Sync {
    fn name(&self) -> &str;
    fn capabilities(&self) -> &[AiCapability];
    async fn generate_questions(&self, request: &GenerationRequest) -> Result<GenerationResponse, AiError>;
    async fn generate_hint(&self, question: &str) -> Result<String, AiError>;
    async fn generate_explanation(&self, question: &str, correct_answer: &str) -> Result<String, AiError>;
}
```

**2. AI Router**
- Automatic failover between providers
- Circuit breaker pattern for failing providers
- Load balancing across multiple providers
- Provider priority based on cost and latency

**3. Cache**
- In-memory cache with TTL
- Reduces API calls and costs
- Automatic cleanup of expired entries

**4. Providers**
- GigaChat (Yandex)
- OpenAI (GPT-4, GPT-3.5)
- Ollama (local models)

### Strict Rules for AI Crate

- **No HTTP/WS dependencies** - No axum, tower, or HTTP types
- **Provider agnostic** - All providers implement common trait
- **Proper error handling** - All operations return `AiResult<T>`
- **Type safety** - All models are strongly typed with serde
- **Async first** - All provider operations are async

### Error Handling

The AI crate defines its own error types:

```rust
pub enum AiError {
    Unavailable(String),
    RateLimited(String),
    InvalidResponse(String),
    NoProvidersAvailable,
    Timeout,
    HttpError(String),
    SerializationError(String),
    Internal(String),
}
```

### Migration Strategy

The server crate now depends on `forgebrain-ai`:

```toml
# crates/server/Cargo.toml
forgebrain-ai = { path = "../ai" }
```

Existing code can continue using the same patterns, but new code should import from `forgebrain_ai`:

```rust
use forgebrain_ai::{AiRouter, ProviderConfig, AiProvider};
```

## Consequences

### Positive

- **Separation of concerns** - AI logic is separate from HTTP/WS logic
- **Testability** - Providers can be tested independently
- **Reusability** - AI can be used in CLI, background jobs, other services
- **Clear boundaries** - Compiler enforces separation
- **Better error handling** - AI-specific errors with clear semantics
- **Type safety** - All models are strongly typed
- **Easy to add providers** - Just implement the trait

### Negative

- **Refactoring overhead** - Need to migrate existing code gradually
- **Two-step compilation** - Changes to AI require recompiling both crates
- **Dependency management** - Need to keep provider configs in sync

### Neutral

- **Backward compatibility** - Server can continue using existing patterns
- **Future work** - Additional providers (Anthropic, etc.) will follow same pattern

## Implementation

### Provider Configuration

```rust
use forgebrain_ai::{ProviderConfig, ProviderType, AiCapability};

let config = ProviderConfig {
    name: "openai".to_string(),
    provider_type: ProviderType::OpenAI,
    api_key: Some("sk-...".to_string()),
    api_endpoint: None,
    model: "gpt-4".to_string(),
    max_concurrent: 10,
    timeout_secs: 30,
    capabilities: vec![AiCapability::QuestionGeneration],
    cost_per_1k_tokens: 0.03,
    enabled: true,
};
```

### Router Usage

```rust
use forgebrain_ai::{AiRouter, GenerationRequest};

let router = AiRouter::new(vec![config]).await?;

let request = GenerationRequest {
    topic: "History".to_string(),
    count: 10,
    difficulty: "medium".to_string(),
    num_options: 4,
    capabilities: vec![AiCapability::QuestionGeneration],
    exclude_hashes: vec![],
    bypass_cache: false,
};

let response = router.generate_questions(&request).await?;
```

### Adding a New Provider

```rust
use forgebrain_ai::{AiProvider, GenerationRequest, GenerationResponse, AiError};
use async_trait::async_trait;

pub struct MyProvider {
    // provider-specific fields
}

#[async_trait]
impl AiProvider for MyProvider {
    fn name(&self) -> &str {
        "my-provider"
    }

    fn capabilities(&self) -> &[AiCapability] {
        &[AiCapability::QuestionGeneration]
    }

    async fn generate_questions(
        &self,
        request: &GenerationRequest,
    ) -> Result<GenerationResponse, AiError> {
        // implementation
    }

    async fn generate_hint(&self, question: &str) -> Result<String, AiError> {
        // implementation
    }

    async fn generate_explanation(
        &self,
        question: &str,
        correct_answer: &str,
    ) -> Result<String, AiError> {
        // implementation
    }
}
```

## Verification

- [ ] AI crate compiles: `cargo build -p forgebrain-ai`
- [ ] All tests pass: `cargo test -p forgebrain-ai`
- [ ] Server compiles with AI dependency
- [ ] No HTTP/WS dependencies in AI crate
- [ ] All providers implement AiProvider trait
- [ ] Documentation is complete

## References

- [ARCHITECTURE.md](../ARCHITECTURE.md) - Overall architecture plan
- [AI Crate Source](../../crates/ai/) - Implementation

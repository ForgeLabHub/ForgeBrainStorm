# ForgeBrain AI

Multi-provider AI backend with fallback and load balancing for ForgeBrain.

## Overview

This crate provides AI capabilities for ForgeBrain:
- **Multi-provider support** - GigaChat, OpenAI, Ollama
- **Automatic failover** - Falls back to next provider on failure
- **Circuit breaker** - Protects against failing providers
- **Response caching** - Reduces API calls and costs
- **Load balancing** - Distributes requests across providers

## Architecture

```
┌─────────────────────────────────────────────────────────┐
│                      AiRouter                            │
│  ┌──────────────┐  ┌──────────────┐  ┌──────────────┐  │
│  │  GigaChat    │  │   OpenAI     │  │   Ollama     │  │
│  │  Provider    │  │  Provider    │  │  Provider    │  │
│  └──────────────┘  └──────────────┘  └──────────────┘  │
└─────────────────────────────────────────────────────────┘
                            │
                            ▼
                    ┌──────────────┐
                    │  AiCache     │
                    │  (in-memory) │
                    └──────────────┘
```

## Features

### Provider Trait

All AI providers implement the `AiProvider` trait:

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

### Supported Providers

- **GigaChat** - Yandex GigaChat API
- **OpenAI** - OpenAI GPT-4, GPT-3.5
- **Ollama** - Local models (llama2, mistral, etc.)

### Capabilities

```rust
pub enum AiCapability {
    QuestionGeneration,
    HintGeneration,
    ExplanationGeneration,
    AnswerEvaluation,
    DynamicDifficulty,
}
```

## Usage

### Basic Example

```rust
use forgebrain_ai::{AiRouter, ProviderConfig, ProviderType, AiCapability};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Configure provider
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

    // Create router
    let router = AiRouter::new(vec![config]).await?;

    // Generate questions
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
    
    println!("Generated {} questions", response.questions.len());
    println!("Provider used: {}", response.provider_used);
    println!("Tokens used: {}", response.tokens_used);

    Ok(())
}
```

### Multiple Providers

```rust
use forgebrain_ai::{AiRouter, ProviderConfig, ProviderType};

let providers = vec![
    ProviderConfig {
        name: "openai".to_string(),
        provider_type: ProviderType::OpenAI,
        api_key: Some("sk-...".to_string()),
        // ... other fields
    },
    ProviderConfig {
        name: "gigachat".to_string(),
        provider_type: ProviderType::GigaChat,
        api_key: Some("...".to_string()),
        // ... other fields
    },
];

let router = AiRouter::new(providers).await?;
// Router will automatically failover between providers
```

### Adding a Custom Provider

```rust
use forgebrain_ai::{AiProvider, GenerationRequest, GenerationResponse, AiError};
use async_trait::async_trait;

pub struct MyCustomProvider {
    // your fields
}

#[async_trait]
impl AiProvider for MyCustomProvider {
    fn name(&self) -> &str {
        "my-custom-provider"
    }

    fn capabilities(&self) -> &[AiCapability] {
        &[AiCapability::QuestionGeneration]
    }

    async fn generate_questions(
        &self,
        request: &GenerationRequest,
    ) -> Result<GenerationResponse, AiError> {
        // Your implementation
        Ok(GenerationResponse {
            questions: vec![],
            provider_used: self.name().to_string(),
            tokens_used: 0,
            latency_ms: 0,
        })
    }

    async fn generate_hint(&self, question: &str) -> Result<String, AiError> {
        // Your implementation
        Ok("Hint".to_string())
    }

    async fn generate_explanation(
        &self,
        question: &str,
        correct_answer: &str,
    ) -> Result<String, AiError> {
        // Your implementation
        Ok("Explanation".to_string())
    }
}
```

## Configuration

### Provider Config

```rust
pub struct ProviderConfig {
    /// Provider name (unique identifier)
    pub name: String,
    /// Provider type
    pub provider_type: ProviderType,
    /// API key (if required)
    pub api_key: Option<String>,
    /// Custom API endpoint (optional)
    pub api_endpoint: Option<String>,
    /// Model name to use
    pub model: String,
    /// Maximum concurrent requests
    pub max_concurrent: usize,
    /// Request timeout in seconds
    pub timeout_secs: u64,
    /// Supported capabilities
    pub capabilities: Vec<AiCapability>,
    /// Cost per 1k tokens (for provider selection)
    pub cost_per_1k_tokens: f64,
    /// Whether this provider is enabled
    pub enabled: bool,
}
```

## Circuit Breaker

The router implements a circuit breaker pattern to protect against failing providers:

- **Closed** - Normal operation, requests flow through
- **Open** - Provider is failing, requests are blocked
- **Half-Open** - Testing if provider has recovered

When a provider fails 5 times in a row, the circuit opens for 60 seconds. After that, it enters half-open state and tests with 3 successful requests before closing again.

## Caching

The AI cache stores generated questions to reduce API calls:

```rust
use forgebrain_ai::AiCache;
use std::time::Duration;

let cache = AiCache::new(Duration::from_secs(3600)); // 1 hour TTL
```

Cache features:
- In-memory storage (DashMap)
- Automatic expiration
- Background cleanup every 60 seconds
- Thread-safe

## Error Handling

All operations return `AiResult<T>`:

```rust
pub type AiResult<T> = Result<T, AiError>;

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

## Testing

```bash
cargo test -p forgebrain-ai
```

## Documentation

```bash
cargo doc -p forgebrain-ai --open
```

## License

MIT

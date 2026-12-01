//! AI provider implementations.

pub mod gigachat;
pub mod ollama;
pub mod openai;

use async_trait::async_trait;

pub use super::{AiCapability, AiQuestion, ProviderConfig};
use super::{AiError, AiProvider, GenerationRequest, GenerationResponse};

/// Re-export provider structs.
pub use gigachat::GigaChatProvider;
pub use ollama::OllamaProvider;
pub use openai::OpenAIProvider;

/// Provider wrapper for dynamic dispatch.
pub struct ProviderBox {
    inner: Box<dyn AiProvider>,
}

impl ProviderBox {
    pub fn new<P: AiProvider + 'static>(provider: P) -> Self {
        Self {
            inner: Box::new(provider),
        }
    }
}

#[async_trait]
impl AiProvider for ProviderBox {
    fn name(&self) -> &str {
        self.inner.name()
    }

    fn capabilities(&self) -> &[super::AiCapability] {
        self.inner.capabilities()
    }

    async fn generate_questions(
        &self,
        request: &GenerationRequest,
    ) -> Result<GenerationResponse, AiError> {
        self.inner.generate_questions(request).await
    }

    async fn generate_hint(&self, question: &str) -> Result<String, AiError> {
        self.inner.generate_hint(question).await
    }

    async fn generate_explanation(
        &self,
        question: &str,
        correct_answer: &str,
    ) -> Result<String, AiError> {
        self.inner
            .generate_explanation(question, correct_answer)
            .await
    }

    async fn complete(
        &self,
        system: &str,
        user: &str,
        max_tokens: usize,
    ) -> Result<String, AiError> {
        self.inner.complete(system, user, max_tokens).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Echo;

    #[async_trait]
    impl AiProvider for Echo {
        fn name(&self) -> &str {
            "echo"
        }

        fn capabilities(&self) -> &[AiCapability] {
            &[]
        }

        async fn generate_questions(
            &self,
            _request: &GenerationRequest,
        ) -> Result<GenerationResponse, AiError> {
            Err(AiError::Unavailable("unused".into()))
        }

        async fn generate_hint(&self, _question: &str) -> Result<String, AiError> {
            Err(AiError::Unavailable("unused".into()))
        }

        async fn generate_explanation(
            &self,
            _question: &str,
            _correct_answer: &str,
        ) -> Result<String, AiError> {
            Err(AiError::Unavailable("unused".into()))
        }

        async fn complete(
            &self,
            system: &str,
            user: &str,
            max_tokens: usize,
        ) -> Result<String, AiError> {
            Ok(format!("{system}|{user}|{max_tokens}"))
        }
    }

    #[tokio::test]
    async fn provider_box_forwards_free_form_completions() {
        let boxed = ProviderBox::new(Echo);
        let answer = boxed.complete("sys", "usr", 42).await.unwrap();
        assert_eq!(answer, "sys|usr|42");
    }
}

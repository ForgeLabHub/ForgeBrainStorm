//! AI provider trait and dynamic dispatch wrapper.
//!
//! This module defines the [`AiProvider`] trait that all AI providers must implement,
//! and the [`ProviderBox`] wrapper for dynamic dispatch.

use async_trait::async_trait;

use crate::error::AiError;
use crate::types::{AiCapability, AiQuestion, GenerationRequest, GenerationResponse};

/// AI provider trait — all providers must implement this.
#[async_trait]
pub trait AiProvider: Send + Sync {
    /// Get provider name.
    fn name(&self) -> &str;

    /// Get provider capabilities.
    fn capabilities(&self) -> &[AiCapability];

    /// Generate questions.
    async fn generate_questions(
        &self,
        request: &GenerationRequest,
    ) -> Result<GenerationResponse, AiError>;

    /// Generate hint for a question.
    async fn generate_hint(&self, question: &str) -> Result<String, AiError>;

    /// Generate explanation for an answer.
    async fn generate_explanation(
        &self,
        question: &str,
        correct_answer: &str,
    ) -> Result<String, AiError>;
}

/// Provider wrapper for dynamic dispatch.
///
/// This allows storing different provider types in a collection and calling
/// them through a common interface.
pub struct ProviderBox {
    inner: Box<dyn AiProvider>,
}

impl ProviderBox {
    /// Create a new provider box.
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

    fn capabilities(&self) -> &[AiCapability] {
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{AiCapability, AiQuestion, GenerationResponse};
    use async_trait::async_trait;

    struct MockProvider;

    #[async_trait]
    impl AiProvider for MockProvider {
        fn name(&self) -> &str {
            "mock"
        }

        fn capabilities(&self) -> &[AiCapability] {
            &[AiCapability::QuestionGeneration]
        }

        async fn generate_questions(
            &self,
            _request: &GenerationRequest,
        ) -> Result<GenerationResponse, AiError> {
            Ok(GenerationResponse {
                questions: vec![AiQuestion {
                    question: "Test?".to_string(),
                    options: vec!["A".to_string(), "B".to_string()],
                    correct_index: 0,
                    explanation: "Test".to_string(),
                    hint: "Test".to_string(),
                    difficulty: "easy".to_string(),
                    category: None,
                }],
                provider_used: "mock".to_string(),
                tokens_used: 100,
                latency_ms: 50,
            })
        }

        async fn generate_hint(&self, _question: &str) -> Result<String, AiError> {
            Ok("Hint".to_string())
        }

        async fn generate_explanation(
            &self,
            _question: &str,
            _correct_answer: &str,
        ) -> Result<String, AiError> {
            Ok("Explanation".to_string())
        }
    }

    #[tokio::test]
    async fn test_provider_box() {
        let provider = ProviderBox::new(MockProvider);
        assert_eq!(provider.name(), "mock");

        let request = GenerationRequest {
            topic: "test".to_string(),
            count: 1,
            difficulty: "easy".to_string(),
            num_options: 2,
            capabilities: vec![AiCapability::QuestionGeneration],
            exclude_hashes: vec![],
            bypass_cache: false,
        };

        let response = provider.generate_questions(&request).await.unwrap();
        assert_eq!(response.questions.len(), 1);
        assert_eq!(response.provider_used, "mock");
    }
}

//! Assembling the question set for a round.
//!
//! Both "host pressed start" and "an admin swapped the topic mid-game" need the
//! same pipeline: serve what the question bank already holds, generate the
//! shortfall with the chosen provider, and fall back to the offline bank when
//! no provider answers.

use std::collections::HashSet;
use std::time::Instant;

use serde_json::Value;
use tokio::sync::broadcast;
use tracing::{info, warn};

use crate::services::ai::router::AiRouter;
use crate::services::ai::{AiCapability, GenerationRequest};
use crate::services::question_bank;
use crate::services::questions::fallback_questions;

/// A ready-to-play question set plus the provenance the caller reports.
pub struct RoundQuestions {
    pub questions: Vec<Value>,
    /// `bank`, `ai:<provider>`, `bank+ai:<provider>` or `fallback`.
    pub source: String,
    /// Provider label for metrics (`bank`/`fallback` when no AI ran).
    pub provider: String,
    /// `ok` when an AI answered, `fallback` otherwise.
    pub status: &'static str,
    pub elapsed_secs: f64,
}

/// The knobs of one question-set build.
pub struct RoundRequest<'a> {
    pub topic: &'a str,
    pub difficulty: &'a str,
    pub num_options: usize,
    pub count: usize,
    /// Provider the room asked for; `None` lets the router pick.
    pub provider: Option<&'a str>,
    /// Where to report `game_preparing` while a slow AI call runs.
    pub progress: Option<&'a broadcast::Sender<String>>,
}

/// Build `count` questions for `topic`.
///
/// `progress` receives a `game_preparing` event before a slow AI call so the
/// room can show a spinner instead of a frozen lobby.
pub async fn prepare(
    pool: &sqlx::PgPool,
    ai: &AiRouter,
    request: RoundRequest<'_>,
) -> RoundQuestions {
    let RoundRequest {
        topic,
        difficulty,
        num_options,
        count,
        provider: requested_provider,
        progress,
    } = request;
    let started = Instant::now();
    let mut banked = question_bank::take(pool, topic, difficulty, num_options, count).await;
    let shortfall = count.saturating_sub(banked.len());

    let mut provider = "bank".to_string();
    let mut status = "ok";

    let source = if shortfall == 0 {
        info!(topic = %topic, questions = banked.len(), "questions served from the bank");
        "bank".to_string()
    } else {
        let request = GenerationRequest {
            topic: topic.to_string(),
            count: shortfall,
            difficulty: difficulty.to_string(),
            num_options,
            capabilities: vec![AiCapability::QuestionGeneration],
            exclude_hashes: Vec::new(),
            bypass_cache: true,
        };

        if let Some(tx) = progress {
            let _ = tx.send(
                serde_json::json!({
                    "type": "game_preparing",
                    "data": { "topic": topic, "count": shortfall }
                })
                .to_string(),
            );
        }

        match ai
            .generate_questions_with_provider(&request, requested_provider)
            .await
        {
            Ok(response) => {
                provider = response.provider_used.clone();
                let generated = response.questions;
                let stored = question_bank::save(
                    pool,
                    topic,
                    difficulty,
                    num_options,
                    &provider,
                    &generated,
                )
                .await;
                info!(
                    provider = %provider,
                    generated = generated.len(),
                    stored,
                    "questions added to the bank"
                );
                let reused = !banked.is_empty();
                banked.extend(generated);
                if reused {
                    format!("bank+ai:{provider}")
                } else {
                    format!("ai:{provider}")
                }
            }
            Err(error) => {
                warn!(
                    error = %error,
                    topic = %topic,
                    "AI generation failed, using offline fallback bank"
                );
                if banked.is_empty() {
                    banked = fallback_questions(topic, count);
                }
                provider = "fallback".to_string();
                status = "fallback";
                "fallback".to_string()
            }
        }
    };

    let questions: Vec<Value> = banked
        .into_iter()
        .filter_map(|question| serde_json::to_value(question).ok())
        .collect();

    RoundQuestions {
        questions: fit_count(questions, count, topic),
        source,
        provider,
        status,
        elapsed_secs: started.elapsed().as_secs_f64(),
    }
}

/// A provider answers with as many questions as it likes; the room plays the
/// number the host asked for. Trimming here keeps the round count and the
/// "question 3 of 5" label honest even when a provider ignores `count`.
pub fn fit_count(mut questions: Vec<Value>, count: usize, topic: &str) -> Vec<Value> {
    let count = count.max(1);
    questions.truncate(count);

    // Providers sometimes return fewer questions than asked. Modes like the
    // marathon promise a fixed length, so top the set up from the offline bank
    // instead of silently playing a shorter game.
    if questions.len() < count {
        let seen: HashSet<String> = questions
            .iter()
            .filter_map(|question| question["question"].as_str().map(str::to_owned))
            .collect();
        let missing = count - questions.len();
        let padding: Vec<Value> = fallback_questions(topic, count)
            .into_iter()
            .filter_map(|question| serde_json::to_value(question).ok())
            .filter(|question| {
                question["question"]
                    .as_str()
                    .map(|text| !seen.contains(text))
                    .unwrap_or(false)
            })
            .take(missing)
            .collect();
        questions.extend(padding);
    }

    // Last resort when the bank has no new material left: repeat the set.
    let base = questions.len();
    let mut index = 0;
    while base > 0 && questions.len() < count {
        let extra = questions[index % base].clone();
        questions.push(extra);
        index += 1;
    }
    questions
}

#[cfg(test)]
mod tests {
    use super::*;

    fn questions(count: usize) -> Vec<Value> {
        (0..count)
            .map(|i| serde_json::json!({"question": format!("q{i}"), "options": ["a", "b"]}))
            .collect()
    }

    #[test]
    fn provider_overdelivery_is_trimmed_to_the_requested_count() {
        assert_eq!(fit_count(questions(10), 5, "тема").len(), 5);
    }

    #[test]
    fn a_short_set_is_padded_up_to_the_requested_count() {
        let padded = fit_count(questions(3), 5, "тема");
        assert_eq!(padded.len(), 5);
        assert_eq!(padded[0]["question"].as_str().unwrap(), "q0");
        for question in &padded[3..] {
            assert!(question["correct_index"].is_number(), "{question}");
        }
    }

    #[test]
    fn an_empty_set_is_filled_from_the_offline_bank() {
        let filled = fit_count(Vec::new(), 4, "тема");
        assert_eq!(filled.len(), 4);
        assert!(filled.iter().all(|q| q["question"].is_string()));
    }

    #[test]
    fn trimming_keeps_the_first_questions() {
        let trimmed = fit_count(questions(4), 2, "тема");
        assert_eq!(trimmed[0]["question"].as_str().unwrap(), "q0");
    }
}

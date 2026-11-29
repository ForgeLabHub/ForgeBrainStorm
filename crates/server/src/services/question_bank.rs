//! Persistent question bank.
//!
//! Live games ask for fresh questions on every start, so they bypass the
//! in-memory AI cache and pay the provider's latency each time. This bank keeps
//! what was generated and serves the least recently used questions first: a
//! topic played before starts instantly, and repeats only appear once the pool
//! for that topic is used up.

use serde_json::Value;
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use tracing::warn;

use super::ai::AiQuestion;

/// Take up to `count` questions, marking them as used.
pub async fn take(
    pool: &PgPool,
    topic: &str,
    difficulty: &str,
    num_options: usize,
    count: usize,
) -> Vec<AiQuestion> {
    if count == 0 {
        return Vec::new();
    }

    let rows: Vec<(String, Value, i16, String, String)> = match sqlx::query_as(
        "UPDATE question_bank SET last_used_at = NOW()
         WHERE id IN (
             SELECT id FROM question_bank
             WHERE topic = $1 AND difficulty = $2 AND num_options = $3
             ORDER BY last_used_at ASC NULLS FIRST, random()
             LIMIT $4
         )
         RETURNING question, options, correct_index, explanation, hint",
    )
    .bind(topic.trim())
    .bind(difficulty)
    .bind(num_options as i16)
    .bind(count as i64)
    .fetch_all(pool)
    .await
    {
        Ok(rows) => rows,
        Err(error) => {
            warn!(error = %error, "question bank lookup failed");
            return Vec::new();
        }
    };

    rows.into_iter()
        .filter_map(|(question, options, correct_index, explanation, hint)| {
            let options: Vec<String> = serde_json::from_value(options).ok()?;
            Some(AiQuestion {
                question,
                options,
                correct_index: correct_index.max(0) as usize,
                explanation,
                hint,
                difficulty: difficulty.to_string(),
                category: None,
            })
        })
        .collect()
}

/// Store freshly generated questions. Duplicates are ignored.
pub async fn save(
    pool: &PgPool,
    topic: &str,
    difficulty: &str,
    num_options: usize,
    provider: &str,
    questions: &[AiQuestion],
) -> usize {
    let topic = topic.trim();
    let mut stored = 0;

    for question in questions {
        let fingerprint = fingerprint(topic, difficulty, num_options, &question.question);
        let options = match serde_json::to_value(&question.options) {
            Ok(options) => options,
            Err(error) => {
                warn!(error = %error, "question bank: options are not serialisable");
                continue;
            }
        };

        let result = sqlx::query(
            "INSERT INTO question_bank
                 (fingerprint, topic, difficulty, num_options, question, options,
                  correct_index, explanation, hint, provider)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
             ON CONFLICT (fingerprint) DO NOTHING",
        )
        .bind(fingerprint)
        .bind(topic)
        .bind(difficulty)
        .bind(num_options as i16)
        .bind(&question.question)
        .bind(options)
        .bind(question.correct_index as i16)
        .bind(&question.explanation)
        .bind(&question.hint)
        .bind(provider)
        .execute(pool)
        .await;

        match result {
            Ok(done) => stored += done.rows_affected() as usize,
            Err(error) => warn!(error = %error, "question bank insert failed"),
        }
    }

    stored
}

fn fingerprint(topic: &str, difficulty: &str, num_options: usize, question: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(topic.to_lowercase().as_bytes());
    hasher.update(b"|");
    hasher.update(difficulty.as_bytes());
    hasher.update(b"|");
    hasher.update(num_options.to_string().as_bytes());
    hasher.update(b"|");
    hasher.update(question.trim().to_lowercase().as_bytes());
    format!("{:x}", hasher.finalize())
}

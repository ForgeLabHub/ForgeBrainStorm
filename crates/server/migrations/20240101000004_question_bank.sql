-- ── Question bank ───────────────────────────────────────────
-- Every question the AI generates is kept here, so a repeat topic starts
-- immediately instead of paying the provider's 7-15 second latency again.
-- Rows are picked least-recently-used first, which keeps repeats rare until
-- the pool for a topic is exhausted.
CREATE TABLE IF NOT EXISTS question_bank (
    id            BIGSERIAL PRIMARY KEY,
    fingerprint   TEXT NOT NULL UNIQUE,        -- sha256(topic|difficulty|num_options|question)
    topic         CITEXT NOT NULL,
    difficulty    TEXT NOT NULL,
    num_options   SMALLINT NOT NULL,
    question      TEXT NOT NULL,
    options       JSONB NOT NULL,
    correct_index SMALLINT NOT NULL,
    explanation   TEXT NOT NULL DEFAULT '',
    hint          TEXT NOT NULL DEFAULT '',
    provider      TEXT NOT NULL,
    created_at    TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    last_used_at  TIMESTAMPTZ
);

CREATE INDEX IF NOT EXISTS idx_qbank_pick
    ON question_bank (topic, difficulty, num_options, last_used_at);

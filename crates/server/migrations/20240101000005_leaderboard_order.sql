-- Sequential ranks: shared scores used to produce gaps (1,1,1,1,5) that read
-- like a bug in the table. Wins, then fewer games, then user_id break ties.
CREATE OR REPLACE VIEW leaderboard_ranked AS
SELECT
    user_id,
    username,
    total_score,
    games_played,
    wins,
    total_time,
    last_seen,
    ROW_NUMBER() OVER (
        ORDER BY total_score DESC, wins DESC, games_played ASC, user_id ASC
    ) AS rank
FROM leaderboard;

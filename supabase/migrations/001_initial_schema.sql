-- ForgeBrainStorm Database Schema for Supabase PostgreSQL
-- Migration: 001_initial_schema

-- Users table
CREATE TABLE IF NOT EXISTS users (
    id BIGSERIAL PRIMARY KEY,
    username VARCHAR(20) UNIQUE NOT NULL,
    password_hash TEXT NOT NULL,
    role VARCHAR(20) NOT NULL DEFAULT 'player',
    xp INTEGER NOT NULL DEFAULT 0,
    coins INTEGER NOT NULL DEFAULT 0,
    games_played INTEGER NOT NULL DEFAULT 0,
    wins INTEGER NOT NULL DEFAULT 0,
    theme VARCHAR(20) DEFAULT 'dark',
    avatar TEXT,
    bio TEXT,
    country VARCHAR(10),
    created_at TIMESTAMP WITH TIME ZONE DEFAULT CURRENT_TIMESTAMP,
    last_seen TIMESTAMP WITH TIME ZONE
);

-- Create indexes for users
CREATE INDEX IF NOT EXISTS idx_users_username ON users(username);
CREATE INDEX IF NOT EXISTS idx_users_role ON users(role);

-- Role ladder: player < cheater < admin < owner.
ALTER TABLE users
    ADD CONSTRAINT users_role_check
    CHECK (role IN ('player', 'cheater', 'admin', 'owner'));
CREATE INDEX IF NOT EXISTS idx_users_xp ON users(xp DESC);

-- Rooms table
CREATE TABLE IF NOT EXISTS rooms (
    id BIGSERIAL PRIMARY KEY,
    code VARCHAR(10) UNIQUE NOT NULL,
    topic VARCHAR(100) NOT NULL DEFAULT 'Без темы',
    mode VARCHAR(20) NOT NULL DEFAULT 'classic',
    host_id BIGINT REFERENCES users(id) ON DELETE SET NULL,
    host_name VARCHAR(50) NOT NULL,
    max_players INTEGER NOT NULL DEFAULT 8,
    state VARCHAR(20) NOT NULL DEFAULT 'waiting',
    ai_provider VARCHAR(50),
    settings JSONB DEFAULT '{}',
    created_at TIMESTAMP WITH TIME ZONE DEFAULT CURRENT_TIMESTAMP,
    updated_at TIMESTAMP WITH TIME ZONE DEFAULT CURRENT_TIMESTAMP
);

-- Create indexes for rooms
CREATE INDEX IF NOT EXISTS idx_rooms_code ON rooms(code);
CREATE INDEX IF NOT EXISTS idx_rooms_state ON rooms(state);
CREATE INDEX IF NOT EXISTS idx_rooms_host ON rooms(host_id);

-- Leaderboard table
CREATE TABLE IF NOT EXISTS leaderboard (
    id BIGSERIAL PRIMARY KEY,
    user_id BIGINT REFERENCES users(id) ON DELETE CASCADE,
    username VARCHAR(50) NOT NULL,
    total_score BIGINT NOT NULL DEFAULT 0,
    games_played INTEGER NOT NULL DEFAULT 0,
    wins INTEGER NOT NULL DEFAULT 0,
    win_rate DECIMAL(5,2) NOT NULL DEFAULT 0.00,
    avg_score DECIMAL(10,2) NOT NULL DEFAULT 0.00,
    best_streak INTEGER NOT NULL DEFAULT 0,
    last_updated TIMESTAMP WITH TIME ZONE DEFAULT CURRENT_TIMESTAMP,
    UNIQUE(user_id)
);

-- Create indexes for leaderboard
CREATE INDEX IF NOT EXISTS idx_leaderboard_score ON leaderboard(total_score DESC);
CREATE INDEX IF NOT EXISTS idx_leaderboard_wins ON leaderboard(wins DESC);
CREATE INDEX IF NOT EXISTS idx_leaderboard_user ON leaderboard(user_id);

-- Sessions table
CREATE TABLE IF NOT EXISTS sessions (
    id BIGSERIAL PRIMARY KEY,
    user_id BIGINT REFERENCES users(id) ON DELETE CASCADE,
    token VARCHAR(255) UNIQUE NOT NULL,
    expires_at TIMESTAMP WITH TIME ZONE NOT NULL,
    created_at TIMESTAMP WITH TIME ZONE DEFAULT CURRENT_TIMESTAMP,
    ip_address VARCHAR(45),
    user_agent TEXT
);

-- Create indexes for sessions
CREATE INDEX IF NOT EXISTS idx_sessions_token ON sessions(token);
CREATE INDEX IF NOT EXISTS idx_sessions_user ON sessions(user_id);
CREATE INDEX IF NOT EXISTS idx_sessions_expires ON sessions(expires_at);

-- Game history table
CREATE TABLE IF NOT EXISTS game_history (
    id BIGSERIAL PRIMARY KEY,
    room_code VARCHAR(10) NOT NULL,
    user_id BIGINT REFERENCES users(id) ON DELETE CASCADE,
    username VARCHAR(50) NOT NULL,
    score INTEGER NOT NULL DEFAULT 0,
    correct_answers INTEGER NOT NULL DEFAULT 0,
    total_questions INTEGER NOT NULL DEFAULT 0,
    best_streak INTEGER NOT NULL DEFAULT 0,
    won BOOLEAN NOT NULL DEFAULT false,
    played_at TIMESTAMP WITH TIME ZONE DEFAULT CURRENT_TIMESTAMP
);

-- Create indexes for game history
CREATE INDEX IF NOT EXISTS idx_game_history_room ON game_history(room_code);
CREATE INDEX IF NOT EXISTS idx_game_history_user ON game_history(user_id);
CREATE INDEX IF NOT EXISTS idx_game_history_date ON game_history(played_at DESC);

-- Admin audit log
CREATE TABLE IF NOT EXISTS admin_audit_log (
    id BIGSERIAL PRIMARY KEY,
    admin_id BIGINT REFERENCES users(id) ON DELETE SET NULL,
    admin_username VARCHAR(50),
    action VARCHAR(50) NOT NULL,
    target_type VARCHAR(50),
    target_id BIGINT,
    target_name VARCHAR(100),
    details JSONB,
    ip_address VARCHAR(45),
    created_at TIMESTAMP WITH TIME ZONE DEFAULT CURRENT_TIMESTAMP
);

-- Create indexes for audit log
CREATE INDEX IF NOT EXISTS idx_audit_admin ON admin_audit_log(admin_id);
CREATE INDEX IF NOT EXISTS idx_audit_action ON admin_audit_log(action);
CREATE INDEX IF NOT EXISTS idx_audit_date ON admin_audit_log(created_at DESC);

-- Insert demo data
INSERT INTO users (username, password_hash, role, xp, coins, games_played, wins, theme, avatar, bio)
VALUES 
    ('demo', '$2b$10$demo_hash_placeholder_123456789', 'player', 1500, 250, 25, 10, 'dark', 'https://api.dicebear.com/7.0/bottts/demo.svg', 'Демо пользователь'),
    ('admin', '$2b$10$admin_hash_placeholder_123456789', 'admin', 5000, 1000, 100, 75, 'midnight', 'https://api.dicebear.com/7.0/bottts/admin.svg', 'Администратор системы'),
    ('pro_gamer', '$2b$10$pro_hash_placeholder_123456789', 'player', 3500, 500, 50, 35, 'ocean', 'https://api.dicebear.com/7.0/bottts/pro.svg', 'Профессиональный игрок'),
    ('quiz_master', '$2b$10$quiz_hash_placeholder_123456789', 'player', 2800, 400, 40, 28, 'forest', 'https://api.dicebear.com/7.0/bottts/quiz.svg', 'Мастер викторин')
ON CONFLICT (username) DO NOTHING;

-- Insert leaderboard data
INSERT INTO leaderboard (user_id, username, total_score, games_played, wins, win_rate, avg_score, best_streak)
SELECT 
    u.id,
    u.username,
    (u.wins * 1000 + u.games_played * 50) as total_score,
    u.games_played,
    u.wins,
    CASE WHEN u.games_played > 0 THEN (u.wins::DECIMAL / u.games_played * 100) ELSE 0 END as win_rate,
    CASE WHEN u.games_played > 0 THEN (u.wins * 1000 + u.games_played * 50)::DECIMAL / u.games_played ELSE 0 END as avg_score,
    GREATEST(1, u.wins / 5) as best_streak
FROM users u
WHERE u.games_played > 0
ON CONFLICT (user_id) DO UPDATE SET
    total_score = EXCLUDED.total_score,
    games_played = EXCLUDED.games_played,
    wins = EXCLUDED.wins,
    win_rate = EXCLUDED.win_rate,
    avg_score = EXCLUDED.avg_score,
    best_streak = EXCLUDED.best_streak;

-- Create function to update user stats
CREATE OR REPLACE FUNCTION update_user_stats(
    p_user_id BIGINT,
    p_score INTEGER,
    p_correct INTEGER,
    p_total INTEGER,
    p_won BOOLEAN
) RETURNS VOID AS $$
BEGIN
    -- Update user stats
    UPDATE users SET
        xp = xp + (p_score / 10),
        coins = coins + (p_score / 20),
        games_played = games_played + 1,
        wins = wins + CASE WHEN p_won THEN 1 ELSE 0 END,
        last_seen = CURRENT_TIMESTAMP
    WHERE id = p_user_id;
    
    -- Update leaderboard
    INSERT INTO leaderboard (user_id, username, total_score, games_played, wins, win_rate)
    SELECT 
        u.id,
        u.username,
        p_score,
        1,
        CASE WHEN p_won THEN 1 ELSE 0 END,
        CASE WHEN p_won THEN 100.00 ELSE 0.00 END
    FROM users u WHERE u.id = p_user_id
    ON CONFLICT (user_id) DO UPDATE SET
        total_score = leaderboard.total_score + p_score,
        games_played = leaderboard.games_played + 1,
        wins = leaderboard.wins + CASE WHEN p_won THEN 1 ELSE 0 END,
        win_rate = ((leaderboard.wins + CASE WHEN p_won THEN 1 ELSE 0 END)::DECIMAL / 
                   (leaderboard.games_played + 1) * 100),
        avg_score = ((leaderboard.total_score + p_score)::DECIMAL / 
                    (leaderboard.games_played + 1)),
        last_updated = CURRENT_TIMESTAMP;
    
    -- Insert game history
    INSERT INTO game_history (room_code, user_id, username, score, correct_answers, total_questions, won)
    VALUES ('UNKNOWN', p_user_id, (SELECT username FROM users WHERE id = p_user_id), 
            p_score, p_correct, p_total, p_won);
END;
$$ LANGUAGE plpgsql;

-- Create function to clean expired sessions
CREATE OR REPLACE FUNCTION clean_expired_sessions() RETURNS INTEGER AS $$
DECLARE
    deleted_count INTEGER;
BEGIN
    DELETE FROM sessions WHERE expires_at < CURRENT_TIMESTAMP;
    GET DIAGNOSTICS deleted_count = ROW_COUNT;
    RETURN deleted_count;
END;
$$ LANGUAGE plpgsql;

-- Create view for top players
CREATE OR REPLACE VIEW top_players AS
SELECT 
    l.username,
    l.total_score,
    l.games_played,
    l.wins,
    l.win_rate,
    l.avg_score,
    l.best_streak,
    u.theme,
    u.avatar
FROM leaderboard l
JOIN users u ON u.id = l.user_id
ORDER BY l.total_score DESC
LIMIT 100;

-- Create view for active rooms
CREATE OR REPLACE VIEW active_rooms AS
SELECT 
    r.code,
    r.topic,
    r.mode,
    r.host_name,
    r.max_players,
    r.state,
    r.ai_provider,
    r.created_at,
    COUNT(DISTINCT s.user_id) as player_count
FROM rooms r
LEFT JOIN sessions s ON s.expires_at > CURRENT_TIMESTAMP
WHERE r.state IN ('waiting', 'playing')
GROUP BY r.id, r.code, r.topic, r.mode, r.host_name, r.max_players, r.state, r.ai_provider, r.created_at
ORDER BY r.created_at DESC;

-- Grant permissions (adjust as needed for your Supabase setup)
-- GRANT SELECT, INSERT, UPDATE, DELETE ON ALL TABLES IN SCHEMA public TO postgres;
-- GRANT USAGE, SELECT ON ALL SEQUENCES IN SCHEMA public TO postgres;

-- Add comment for documentation
COMMENT ON DATABASE postgres IS 'ForgeBrainStorm - Multiplayer Quiz Game Database';
COMMENT ON TABLE users IS 'User accounts and profiles';
COMMENT ON TABLE rooms IS 'Game rooms and their state';
COMMENT ON TABLE leaderboard IS 'Player rankings and statistics';
COMMENT ON TABLE sessions IS 'Active user sessions';
COMMENT ON TABLE game_history IS 'Historical game records';
COMMENT ON TABLE admin_audit_log IS 'Admin actions audit trail';

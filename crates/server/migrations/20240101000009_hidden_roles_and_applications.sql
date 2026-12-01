-- Migration: Hidden Roles and Applications System
-- Date: 2026-12-01
-- Description: Add support for hidden roles (Cheater, Admin, Owner),
--              application system for role requests, and Ghost Mode.

-- ============================================
-- ENUM: Role types
-- ============================================
-- Note: PostgreSQL doesn't allow adding values to existing ENUM in all cases,
-- so we use TEXT with CHECK constraint for flexibility.

-- ============================================
-- TABLE: applications
-- ============================================
CREATE TABLE IF NOT EXISTS applications (
    id TEXT PRIMARY KEY,
    applicant_id BIGINT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    applicant_username TEXT NOT NULL,
    application_type TEXT NOT NULL CHECK (application_type IN ('cheater', 'admin')),
    status TEXT NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'approved', 'rejected', 'withdrawn', 'revoked')),
    reason TEXT NOT NULL,
    reviewer_notes TEXT,
    reviewer_id BIGINT REFERENCES users(id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    reviewed_at TIMESTAMPTZ,
    revoked_at TIMESTAMPTZ
);

-- Indexes for applications
CREATE INDEX IF NOT EXISTS idx_applications_applicant_id ON applications(applicant_id);
CREATE INDEX IF NOT EXISTS idx_applications_status ON applications(status);
CREATE INDEX IF NOT EXISTS idx_applications_type ON applications(application_type);
CREATE INDEX IF NOT EXISTS idx_applications_created_at ON applications(created_at DESC);
CREATE INDEX IF NOT EXISTS idx_applications_reviewer_id ON applications(reviewer_id);

-- ============================================
-- TABLE: audit_log (enhanced)
-- ============================================
-- Add columns for tracking role changes and hidden actions
ALTER TABLE audit_log ADD COLUMN IF NOT EXISTS from_role TEXT;
ALTER TABLE audit_log ADD COLUMN IF NOT EXISTS to_role TEXT;
ALTER TABLE audit_log ADD COLUMN IF NOT EXISTS application_id TEXT REFERENCES applications(id) ON DELETE SET NULL;
ALTER TABLE audit_log ADD COLUMN IF NOT EXISTS ghost_mode BOOLEAN DEFAULT FALSE;

-- Indexes for enhanced audit log
CREATE INDEX IF NOT EXISTS idx_audit_log_roles ON audit_log(from_role, to_role) WHERE from_role IS NOT NULL;
CREATE INDEX IF NOT EXISTS idx_audit_log_application_id ON audit_log(application_id) WHERE application_id IS NOT NULL;
CREATE INDEX IF NOT EXISTS idx_audit_log_ghost_mode ON audit_log(ghost_mode) WHERE ghost_mode = TRUE;

-- ============================================
-- TABLE: ghost_sessions
-- ============================================
-- Track Owner ghost mode sessions
CREATE TABLE IF NOT EXISTS ghost_sessions (
    id TEXT PRIMARY KEY,
    owner_id BIGINT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    room_code TEXT NOT NULL,
    started_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    ended_at TIMESTAMPTZ,
    actions JSONB NOT NULL DEFAULT '[]'::jsonb,
    is_active BOOLEAN NOT NULL DEFAULT TRUE
);

-- Indexes for ghost sessions
CREATE INDEX IF NOT EXISTS idx_ghost_sessions_owner_id ON ghost_sessions(owner_id);
CREATE INDEX IF NOT EXISTS idx_ghost_sessions_room_code ON ghost_sessions(room_code);
CREATE INDEX IF NOT EXISTS idx_ghost_sessions_is_active ON ghost_sessions(is_active) WHERE is_active = TRUE;

-- ============================================
-- TABLE: owner_actions
-- ============================================
-- Track Owner-specific actions for audit
CREATE TABLE IF NOT EXISTS owner_actions (
    id TEXT PRIMARY KEY,
    owner_id BIGINT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    action_type TEXT NOT NULL,
    target_type TEXT,
    target_id TEXT,
    parameters JSONB NOT NULL DEFAULT '{}'::jsonb,
    result JSONB,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

-- Indexes for owner actions
CREATE INDEX IF NOT EXISTS idx_owner_actions_owner_id ON owner_actions(owner_id);
CREATE INDEX IF NOT EXISTS idx_owner_actions_action_type ON owner_actions(action_type);
CREATE INDEX IF NOT EXISTS idx_owner_actions_created_at ON owner_actions(created_at DESC);

-- ============================================
-- TABLE: role_applications_history
-- ============================================
-- Track all role changes for users
CREATE TABLE IF NOT EXISTS role_history (
    id BIGSERIAL PRIMARY KEY,
    user_id BIGINT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    from_role TEXT NOT NULL,
    to_role TEXT NOT NULL,
    changed_by BIGINT REFERENCES users(id) ON DELETE SET NULL,
    application_id TEXT REFERENCES applications(id) ON DELETE SET NULL,
    reason TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

-- Indexes for role history
CREATE INDEX IF NOT EXISTS idx_role_history_user_id ON role_history(user_id);
CREATE INDEX IF NOT EXISTS idx_role_history_created_at ON role_history(created_at DESC);
CREATE INDEX IF NOT EXISTS idx_role_history_changed_by ON role_history(changed_by);

-- ============================================
-- FUNCTION: Update updated_at timestamp
-- ============================================
CREATE OR REPLACE FUNCTION update_applications_updated_at()
RETURNS TRIGGER AS $$
BEGIN
    NEW.updated_at = NOW();
    RETURN NEW;
END;
$$ LANGUAGE plpgsql;

DROP TRIGGER IF EXISTS trigger_applications_updated_at ON applications;

CREATE TRIGGER trigger_applications_updated_at
    BEFORE UPDATE ON applications
    FOR EACH ROW
    EXECUTE FUNCTION update_applications_updated_at();

-- ============================================
-- COMMENTS
-- ============================================
COMMENT ON TABLE applications IS 'Applications for hidden roles (Cheater, Admin). Only Owner can approve.';
COMMENT ON TABLE ghost_sessions IS 'Owner ghost mode sessions for hidden observation.';
COMMENT ON TABLE owner_actions IS 'Audit log for Owner-specific actions.';
COMMENT ON TABLE role_history IS 'History of all role changes for users.';

COMMENT ON COLUMN applications.application_type IS 'Type of role being requested: cheater or admin';
COMMENT ON COLUMN applications.status IS 'Current status: pending, approved, rejected, withdrawn, revoked';
COMMENT ON COLUMN applications.reviewer_id IS 'Owner who reviewed the application';
COMMENT ON COLUMN applications.reviewer_notes IS 'Internal notes from reviewer (not visible to applicant)';

COMMENT ON COLUMN ghost_sessions.is_active IS 'Whether the ghost session is currently active';
COMMENT ON COLUMN ghost_sessions.actions IS 'JSON array of actions taken during ghost session';

COMMENT ON COLUMN owner_actions.action_type IS 'Type of Owner action (e.g., assign_role, manage_room, etc.)';
COMMENT ON COLUMN owner_actions.parameters IS 'JSON object with action parameters';

COMMENT ON COLUMN role_history.from_role IS 'Previous role of the user';
COMMENT ON COLUMN role_history.to_role IS 'New role of the user';
COMMENT ON COLUMN role_history.changed_by IS 'User who made the change (Owner or system)';

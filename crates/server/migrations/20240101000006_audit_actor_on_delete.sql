-- The audit trail is denormalised on purpose (actor_name is stored alongside),
-- but the foreign key never said so: deleting an account that had ever acted
-- failed on the constraint. Keep the row, forget the id.
ALTER TABLE audit_log DROP CONSTRAINT IF EXISTS audit_log_actor_id_fkey;
ALTER TABLE audit_log
    ADD CONSTRAINT audit_log_actor_id_fkey
    FOREIGN KEY (actor_id) REFERENCES users(id) ON DELETE SET NULL;

-- Owner: the account that runs the deployment.
--
-- Owner sits above admin on the role ladder: every admin route, every cheater
-- power, plus the owner console. The check constraint is rebuilt rather than
-- patched, because it is the only place the allowed role names are listed.

ALTER TABLE users DROP CONSTRAINT IF EXISTS users_role_check;

ALTER TABLE users
    ADD CONSTRAINT users_role_check
    CHECK (role IN ('player', 'cheater', 'admin', 'owner'));

COMMENT ON COLUMN users.role IS
    'player < cheater < admin < owner; owner may grant owner, admin may not';

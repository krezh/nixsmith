ALTER TABLE webhooks ADD COLUMN previous_rotation integer;
COMMENT ON COLUMN webhooks.previous_rotation IS 'Still accepted for a day after rotated_at, for events on their way';
ALTER TABLE webhooks ADD COLUMN secret_fingerprint text;
COMMENT ON COLUMN webhooks.secret_fingerprint IS 'SHA-256 of the secret that the git host has. The secret itself is not stored';
ALTER TABLE webhooks ADD COLUMN host_url text;
COMMENT ON COLUMN webhooks.host_url IS 'The server that host_id belongs to, in case the git host is moved';

ALTER TABLE repos ADD COLUMN check_at timestamptz NOT NULL DEFAULT now();
COMMENT ON COLUMN repos.check_at IS 'When to compare the webhook and the branches with the git host again';

ALTER TABLE build_refs ADD COLUMN moved_at timestamptz NOT NULL DEFAULT now();
COMMENT ON COLUMN build_refs.moved_at IS 'When the ref last started or stopped pointing to this build';

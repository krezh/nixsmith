ALTER TABLE repos ADD COLUMN accept_flake_config boolean NOT NULL DEFAULT false;

-- Caches that the flakes of trusted builds name in their nixConfig.
CREATE TABLE flake_caches (
    repo_id bigint NOT NULL REFERENCES repos ON DELETE CASCADE,
    url text NOT NULL,
    public_keys text[] NOT NULL,
    named_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (repo_id, url)
);
COMMENT ON COLUMN flake_caches.named_at IS 'Used for a week after this, for builds that rely on it';

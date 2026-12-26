CREATE DOMAIN store_path AS text
    CHECK (VALUE ~ '^[0-9abcdfghijklmnpqrsvwxyz]{32}-[0-9a-zA-Z+._?=-]{1,211}$');
COMMENT ON DOMAIN store_path IS 'Without the leading /nix/store/';

CREATE TABLE caches (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    name text NOT NULL UNIQUE,
    public boolean NOT NULL
);

CREATE TABLE repos (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    resource_name text NOT NULL UNIQUE,
    git_host text NOT NULL,
    owner text NOT NULL,
    name text NOT NULL,
    cache_id bigint NOT NULL REFERENCES caches,
    public_read boolean NOT NULL,
    UNIQUE (git_host, owner, name)
);
CREATE INDEX ON repos (cache_id);

-- One row without a pull request for a cache's trusted builds, and one per untrusted pull request.
CREATE TABLE scopes (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    cache_id bigint NOT NULL REFERENCES caches ON DELETE CASCADE,
    repo_id bigint REFERENCES repos ON DELETE CASCADE,
    pull_request bigint CHECK (pull_request > 0),
    CHECK ((repo_id IS NULL) = (pull_request IS NULL)),
    UNIQUE NULLS NOT DISTINCT (cache_id, repo_id, pull_request)
);
CREATE INDEX ON scopes (repo_id);

CREATE TABLE webhooks (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    git_host text NOT NULL,
    repo_id bigint REFERENCES repos ON DELETE CASCADE,
    host_id text,
    rotation integer NOT NULL DEFAULT 0,
    rotated_at timestamptz,
    state text NOT NULL DEFAULT 'pending' CHECK (state IN ('pending', 'ready', 'failed')),
    reason text,
    checked_at timestamptz,
    UNIQUE NULLS NOT DISTINCT (git_host, repo_id)
);
CREATE INDEX ON webhooks (repo_id);

CREATE TABLE events (
    git_host text NOT NULL,
    delivery_id text NOT NULL,
    received_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (git_host, delivery_id)
);
CREATE INDEX ON events (received_at);

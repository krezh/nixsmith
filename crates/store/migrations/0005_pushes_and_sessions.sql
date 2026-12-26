CREATE TABLE pushes (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    cache_id bigint NOT NULL REFERENCES caches ON DELETE CASCADE,
    name text CHECK (name <> ''),
    pushed_by_kind text NOT NULL CHECK (pushed_by_kind IN ('user', 'push_token')),
    pushed_by text NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    completed_at timestamptz
);
CREATE INDEX ON pushes (cache_id, name, completed_at DESC);

CREATE TABLE push_paths (
    push_id bigint NOT NULL REFERENCES pushes ON DELETE CASCADE,
    path store_path NOT NULL,
    PRIMARY KEY (push_id, path)
);

CREATE TABLE roots (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    scope_id bigint NOT NULL REFERENCES scopes ON DELETE CASCADE,
    path store_path NOT NULL,
    build_id bigint REFERENCES builds ON DELETE CASCADE,
    push_id bigint REFERENCES pushes ON DELETE CASCADE,
    CHECK (num_nonnulls(build_id, push_id) = 1),
    UNIQUE NULLS NOT DISTINCT (scope_id, path, build_id, push_id)
);
COMMENT ON TABLE roots IS 'What clean-up must keep, with everything it refers to';
CREATE INDEX ON roots (build_id);
CREATE INDEX ON roots (push_id);

CREATE TABLE sessions (
    token_hash bytea PRIMARY KEY CHECK (octet_length(token_hash) = 32),
    subject text NOT NULL,
    display_name text NOT NULL,
    may_act boolean NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    expires_at timestamptz NOT NULL
);
COMMENT ON COLUMN sessions.may_act IS 'In the OIDC group that may start builds and push';
CREATE INDEX ON sessions (expires_at);

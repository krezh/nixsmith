CREATE TABLE objects (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    state text NOT NULL DEFAULT 'uploading' CHECK (state IN ('uploading', 'ready', 'deleting')),
    nar_hash text,
    nar_size bigint CHECK (nar_size >= 0),
    file_hash text,
    file_size bigint CHECK (file_size >= 0),
    created_at timestamptz NOT NULL DEFAULT now(),
    last_needed_at timestamptz NOT NULL DEFAULT now(),
    CHECK (state <> 'ready' OR num_nulls(nar_hash, nar_size, file_hash, file_size) = 0)
);
CREATE UNIQUE INDEX one_ready_object_per_nar ON objects (nar_hash) WHERE state = 'ready';
CREATE INDEX ON objects (last_needed_at);

-- Kept after the file is deleted, so that old revisions can still be compared.
-- Without a scope, the path comes from an upstream cache.
CREATE TABLE path_info (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    scope_id bigint REFERENCES scopes ON DELETE CASCADE,
    path store_path NOT NULL,
    nar_size bigint NOT NULL CHECK (nar_size >= 0),
    refs text[] NOT NULL,
    UNIQUE NULLS NOT DISTINCT (scope_id, path)
);
COMMENT ON COLUMN path_info.refs IS 'Store paths this one refers to, without /nix/store/';

CREATE TABLE cache_paths (
    scope_id bigint NOT NULL,
    path store_path NOT NULL,
    object_id uuid NOT NULL REFERENCES objects,
    added_by_kind text NOT NULL CHECK (added_by_kind IN ('attempt', 'user', 'push_token')),
    added_by text NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (scope_id, path),
    FOREIGN KEY (scope_id, path) REFERENCES path_info (scope_id, path) ON DELETE CASCADE
);
CREATE INDEX ON cache_paths (object_id);
CREATE INDEX ON cache_paths (added_by_kind, added_by);

CREATE TABLE upstream_paths (
    upstream text NOT NULL,
    path store_path NOT NULL,
    is_present boolean NOT NULL,
    checked_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (upstream, path)
);
CREATE INDEX ON upstream_paths (checked_at);

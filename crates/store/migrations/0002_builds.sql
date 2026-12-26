CREATE TABLE derivations (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    path store_path NOT NULL UNIQUE CHECK (path LIKE '%.drv'),
    name text NOT NULL,
    system text NOT NULL,
    required_features text[] NOT NULL DEFAULT '{}'
);

CREATE TABLE derivation_outputs (
    derivation_id bigint NOT NULL REFERENCES derivations ON DELETE CASCADE,
    name text NOT NULL,
    path store_path NOT NULL,
    fixed_hash text,
    PRIMARY KEY (derivation_id, name)
);
CREATE INDEX ON derivation_outputs (path);

CREATE TABLE derivation_inputs (
    derivation_id bigint NOT NULL REFERENCES derivations ON DELETE CASCADE,
    input_id bigint NOT NULL REFERENCES derivations,
    outputs text[] NOT NULL,
    PRIMARY KEY (derivation_id, input_id),
    CHECK (derivation_id <> input_id)
);
CREATE INDEX ON derivation_inputs (input_id);

CREATE TABLE builds (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    repo_id bigint NOT NULL REFERENCES repos ON DELETE CASCADE,
    scope_id bigint NOT NULL REFERENCES scopes ON DELETE CASCADE,
    commit_id text NOT NULL CHECK (commit_id ~ '^([0-9a-f]{40}|[0-9a-f]{64})$'),
    state text NOT NULL DEFAULT 'queued' CHECK (
        state IN ('queued', 'evaluating', 'building', 'succeeded', 'failed', 'cancelled', 'not_allowed')
    ),
    reason text,
    created_at timestamptz NOT NULL DEFAULT now(),
    finished_at timestamptz,
    UNIQUE (repo_id, commit_id, scope_id),
    UNIQUE (id, repo_id),
    CHECK ((finished_at IS NULL) = (state IN ('queued', 'evaluating', 'building')))
);
CREATE INDEX ON builds (scope_id);
CREATE INDEX ON builds (created_at) WHERE finished_at IS NULL;

CREATE TABLE build_refs (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    build_id bigint NOT NULL,
    repo_id bigint NOT NULL,
    kind text NOT NULL CHECK (kind IN ('branch', 'pull_request')),
    name text NOT NULL,
    target_branch text,
    author text,
    is_current boolean NOT NULL DEFAULT true,
    created_at timestamptz NOT NULL DEFAULT now(),
    FOREIGN KEY (build_id, repo_id) REFERENCES builds (id, repo_id) ON DELETE CASCADE,
    UNIQUE (build_id, kind, name),
    CHECK ((kind = 'pull_request') = (target_branch IS NOT NULL))
);
COMMENT ON COLUMN build_refs.is_current IS 'Whether the ref still points to this build';
CREATE UNIQUE INDEX one_current_build_per_ref ON build_refs (repo_id, kind, name) WHERE is_current;

CREATE TABLE outputs (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    build_id bigint NOT NULL REFERENCES builds ON DELETE CASCADE,
    attribute text NOT NULL,
    system text NOT NULL,
    derivation_id bigint REFERENCES derivations,
    state text NOT NULL DEFAULT 'waiting' CHECK (
        state IN ('waiting', 'building', 'succeeded', 'failed', 'dependency_failed', 'cancelled', 'skipped')
    ),
    reason text,
    UNIQUE (build_id, attribute),
    CHECK (derivation_id IS NOT NULL OR state IN ('failed', 'skipped'))
);
CREATE INDEX ON outputs (derivation_id);

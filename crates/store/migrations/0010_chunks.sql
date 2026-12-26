-- NARs are stored in chunks from now on. Nothing was released before this, so whole files are not converted.
TRUNCATE objects CASCADE;

-- Files in S3. The row is written before the file.
CREATE TABLE chunks (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    state text NOT NULL DEFAULT 'uploading' CHECK (state IN ('uploading', 'ready', 'deleting')),
    hash bytea CHECK (octet_length(hash) = 32),
    file_size bigint CHECK (file_size >= 0),
    created_at timestamptz NOT NULL DEFAULT now(),
    last_needed_at timestamptz NOT NULL DEFAULT now(),
    CHECK (state <> 'ready' OR num_nulls(hash, file_size) = 0)
);
COMMENT ON COLUMN chunks.hash IS 'SHA-256 of the contents before compression';
CREATE UNIQUE INDEX one_ready_chunk_per_hash ON chunks (hash) WHERE state = 'ready';
CREATE INDEX ON chunks (last_needed_at);

DROP INDEX one_ready_object_per_nar;
ALTER TABLE objects
    DROP COLUMN state,
    DROP COLUMN file_hash,
    ALTER COLUMN nar_hash SET NOT NULL,
    ALTER COLUMN nar_size SET NOT NULL,
    ALTER COLUMN file_size SET NOT NULL,
    ADD CONSTRAINT one_object_per_nar UNIQUE (nar_hash);
COMMENT ON TABLE objects IS 'NARs, which consist of chunks';

CREATE TABLE object_chunks (
    object_id uuid NOT NULL REFERENCES objects ON DELETE CASCADE,
    position integer NOT NULL,
    chunk_id uuid NOT NULL REFERENCES chunks,
    PRIMARY KEY (object_id, position)
);
CREATE INDEX ON object_chunks (chunk_id);

-- Packages of upstream caches that pods asked for.
CREATE TABLE kept_packages (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    upstream text NOT NULL,
    path store_path NOT NULL,
    nar_hash text NOT NULL,
    nar_size bigint NOT NULL CHECK (nar_size >= 0),
    refs text[] NOT NULL,
    ca text,
    signatures text[] NOT NULL,
    file_url text NOT NULL,
    compression text NOT NULL,
    object_id uuid REFERENCES objects ON DELETE CASCADE,
    last_needed_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (upstream, path)
);
COMMENT ON COLUMN kept_packages.upstream IS 'Its address and the keys it has to sign with';
COMMENT ON COLUMN kept_packages.file_url IS 'Where the upstream cache has the NAR';
COMMENT ON COLUMN kept_packages.object_id IS 'The NAR, once it is stored';
-- Nix asks for paths by their hash alone.
CREATE INDEX kept_packages_by_hash ON kept_packages (left(path::text, 32), upstream);
CREATE INDEX ON kept_packages (object_id);
CREATE INDEX ON kept_packages (last_needed_at);

CREATE TABLE kept_downloads (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    package_id uuid NOT NULL UNIQUE REFERENCES kept_packages ON DELETE CASCADE,
    renewed_at timestamptz NOT NULL DEFAULT now()
);
COMMENT ON COLUMN kept_downloads.renewed_at IS 'When its server last said that it still downloads';

CREATE TABLE download_chunks (
    download_id uuid NOT NULL REFERENCES kept_downloads ON DELETE CASCADE,
    position bigint NOT NULL,
    chunk_id uuid NOT NULL REFERENCES chunks ON DELETE CASCADE,
    PRIMARY KEY (download_id, position)
);
CREATE INDEX ON download_chunks (chunk_id);
COMMENT ON TABLE download_chunks IS 'The parts of unfinished downloads that are stored';

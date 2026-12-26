ALTER TABLE derivations
    ADD COLUMN sources text[] NOT NULL DEFAULT '{}',
    ADD COLUMN input_hash text,
    ADD COLUMN is_fixed boolean NOT NULL DEFAULT false;
COMMENT ON COLUMN derivations.input_hash IS 'What stands for it when Nix calculates the output paths of one that needs it';

-- Files in S3 with the .drv files of one evaluation that had to be built. The row is written before the file.
CREATE TABLE derivation_bundles (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    created_at timestamptz NOT NULL DEFAULT now()
);

-- Which derivations a scope may know about, and where the .drv file is if it was needed.
CREATE TABLE scope_derivations (
    scope_id bigint NOT NULL REFERENCES scopes ON DELETE CASCADE,
    derivation_id bigint NOT NULL REFERENCES derivations ON DELETE CASCADE,
    bundle_id uuid REFERENCES derivation_bundles ON DELETE SET NULL,
    PRIMARY KEY (scope_id, derivation_id)
);
CREATE INDEX ON scope_derivations (derivation_id);
CREATE INDEX ON scope_derivations (bundle_id);

-- The system is unknown when evaluating the output failed.
ALTER TABLE outputs ALTER COLUMN system DROP NOT NULL;

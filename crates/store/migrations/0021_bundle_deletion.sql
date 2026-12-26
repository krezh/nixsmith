ALTER TABLE derivation_bundles ADD COLUMN is_deleted boolean NOT NULL DEFAULT false;
COMMENT ON COLUMN derivation_bundles.is_deleted IS 'No scope uses it any more, and its file in S3 is being deleted';
CREATE INDEX ON derivation_bundles (id) WHERE is_deleted;

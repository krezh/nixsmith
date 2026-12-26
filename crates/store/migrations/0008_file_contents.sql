ALTER TABLE objects ADD COLUMN contents_hash text;
COMMENT ON COLUMN objects.contents_hash IS 'Hash of the contents, if the NAR is a single file';

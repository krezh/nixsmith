ALTER TABLE cache_paths ADD COLUMN ca text;
COMMENT ON COLUMN cache_paths.ca IS 'How the path follows from its contents, if it does';

-- Nix asks for paths by their hash alone.
CREATE INDEX cache_paths_by_hash ON cache_paths (scope_id, left(path::text, 32));

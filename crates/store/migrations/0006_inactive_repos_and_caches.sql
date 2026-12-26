ALTER TABLE caches ADD COLUMN inactive_since timestamptz;
COMMENT ON COLUMN caches.inactive_since IS 'Set while no resource defines the cache. Its contents stay';

ALTER TABLE repos ADD COLUMN inactive_since timestamptz;
COMMENT ON COLUMN repos.inactive_since IS 'Set while no accepted resource defines the repo. Its history stays';

-- A repo keeps its history when its resource is renamed. Git hosts ignore case in names.
ALTER TABLE repos DROP CONSTRAINT repos_git_host_owner_name_key;
CREATE UNIQUE INDEX one_row_per_repo ON repos (git_host, lower(owner), lower(name));
ALTER TABLE repos DROP CONSTRAINT repos_resource_name_key;
CREATE UNIQUE INDEX one_active_repo_per_resource ON repos (resource_name) WHERE inactive_since IS NULL;

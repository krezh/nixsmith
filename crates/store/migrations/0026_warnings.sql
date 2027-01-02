-- What the flake warned about in the newest evaluation of a build.
CREATE TABLE build_warnings (
    build_id bigint NOT NULL REFERENCES builds ON DELETE CASCADE,
    position integer NOT NULL,
    text text NOT NULL,
    times bigint NOT NULL CHECK (times > 0),
    PRIMARY KEY (build_id, position)
);

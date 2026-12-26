CREATE TABLE login_codes (
    code_hash bytea PRIMARY KEY CHECK (octet_length(code_hash) = 32),
    challenge bytea NOT NULL CHECK (octet_length(challenge) = 32),
    subject text NOT NULL,
    display_name text NOT NULL,
    may_act boolean NOT NULL,
    expires_at timestamptz NOT NULL
);
COMMENT ON TABLE login_codes IS 'Logins that the command line program has not picked up yet';
COMMENT ON COLUMN login_codes.challenge IS 'SHA-256 of a secret that only the program knows';

CREATE TABLE outlook_oauth_states (
    state_hash bytea PRIMARY KEY,
    session_hash text NOT NULL REFERENCES sessions(token_hash) ON DELETE CASCADE,
    verifier text NOT NULL,
    used boolean NOT NULL DEFAULT false,
    expires_at timestamptz NOT NULL DEFAULT now() + interval '10 minutes'
);
CREATE INDEX outlook_states_session ON outlook_oauth_states(session_hash);

CREATE TABLE outlook_links (
    id uuid PRIMARY KEY,
    session_hash text NOT NULL UNIQUE REFERENCES sessions(token_hash) ON DELETE CASCADE,
    provider text NOT NULL CHECK (provider IN ('mock','graph')),
    mailbox text NOT NULL,
    credentials bytea,
    CHECK ((provider = 'graph') = (credentials IS NOT NULL))
);

CREATE TABLE outlook_drafts (
    id uuid PRIMARY KEY,
    link_id uuid NOT NULL REFERENCES outlook_links(id) ON DELETE CASCADE,
    state text NOT NULL DEFAULT 'ready' CHECK (state IN ('ready','sending','accepted','failed','unknown')),
    payload bytea,
    expires_at timestamptz NOT NULL DEFAULT now() + interval '30 minutes'
);
CREATE INDEX outlook_drafts_link ON outlook_drafts(link_id);

CREATE TABLE outlook_mock_sent (
    id uuid PRIMARY KEY,
    user_id uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    recipient text NOT NULL,
    subject text NOT NULL,
    body text NOT NULL,
    sent_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX outlook_mock_sent_user ON outlook_mock_sent(user_id,sent_at DESC);

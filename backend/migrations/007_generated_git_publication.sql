ALTER TABLE tasks DROP CONSTRAINT tasks_mode_check;
ALTER TABLE tasks ADD CONSTRAINT tasks_mode_check CHECK (
    (kind = 'generated_app' AND mode IN ('local', 'real')) OR
    (kind <> 'generated_app' AND mode IN ('mock', 'real'))
);
ALTER TABLE tasks ADD COLUMN publication_attempt integer NOT NULL DEFAULT 0 CHECK (publication_attempt >= 0);
